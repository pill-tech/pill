//! The hub's end of the link.
//!
//! [`HubLink`] is given a hub, any implementation of the six traits of
//! [`crate::hub`], and serves it to the gateway on a Unix socket (on
//! Windows, a named pipe whose name the file at the link's path holds). It
//! answers the gateway's questions from the hub, applies the gateway's
//! notes to the hub in the order they were made and says how far it has
//! got, and carries to the gateway what the hub tells it has changed:
//! [`HubLink::thread_ended`], [`HubLink::accounts_changed`],
//! [`HubLink::bound`].
//!
//! Nothing the hub calls here waits for the gateway. What is to be sent is
//! put on a queue of a fixed length; a gateway that has stopped reading
//! fills it, and is cut off. It connects again when it can, and is told
//! everything again then.
//!
//! Three threads: one owns the socket, one applies the notes (writing
//! records may be slow, and must hold up no answer), and whichever of the
//! hub's own threads call the three methods above.

use std::collections::HashMap;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pill_proto::ThreadId;
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, Notify};

use super::{
    kind_of, line_of, now, read_lines, write_line, BoundListeners, Hidden, Note, ToGateway, ToHub,
    Told, Who, WireCredential, WireError, CLOSED, DRAIN, FEATURES, LISTENING, MIN_VERSION, SIDE_GRACE, VERSION,
};
use crate::credentials::Whose as Holder;
use crate::hub::{Arriving, Binding, Credential, CredentialError, Hub, Whose, Why};

/// How many frames may wait to be written to the gateway. A gateway that
/// lets more than this wait has stopped reading, and is cut off.
const OUT_QUEUE: usize = 1024;
/// How long one frame may take to be written.
const WRITE_WITHIN: Duration = Duration::from_secs(2);
/// A gateway that has said nothing for this long is gone. A gateway that
/// is there asks whether the hub is, far more often than this.
const SILENT: Duration = Duration::from_secs(10);
/// The hub says how far it has got at least this often in a run of notes.
const ACK_EVERY: u64 = 64;

/// What the hub's end of the link says about itself. Counters only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct HubLinkView {
    /// A gateway is connected and has said hello.
    pub connected: bool,
    /// Connections taken since the start.
    pub connections: u64,
    /// Questions answered: whose a token is, a credential, a secret.
    pub asked: u64,
    /// Times the hub said whose a token is, or where its thread is, has
    /// changed ([`HubLink::ask_again`], [`HubLink::bound`],
    /// [`HubLink::thread_ended`]): counted once the change is in what the
    /// hub answers from, so a gateway asking after it sees it.
    pub changes: u64,
    /// Notes applied to the hub.
    pub notes: u64,
    /// Frames of a kind this end did not know.
    pub not_known: u64,
    /// Times a gateway was cut off for not reading.
    pub cut: u64,
    /// The gateway connected now said it drains ([`DRAIN`]): sent
    /// [`super::DRAIN_SIGNAL`], it stops once no request is under way.
    pub drains: bool,
    /// The life of the gateway's process connected now, as its hello said
    /// it: `<pid>-<start>` for a gateway of this crate. Tells which process
    /// [`HubLinkView::drains`] is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Where the gateway last said it listens, and what it could not have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listeners: Option<BoundListeners>,
}

/// Told of where the gateway listens.
type OnListeners = Arc<dyn Fn(BoundListeners) + Send + Sync>;

/// What the hub knows of where its gateway listens.
#[derive(Default)]
struct Heard {
    /// The life of the gateway the rest is about.
    instance: String,
    /// What it said last. A gateway that says it will tell ([`LISTENING`])
    /// is taken to listen nowhere once its connection ends, until it says
    /// again: a gateway that is gone holds no port, and the one that takes
    /// its place may not have it. Of one that does not say it, what it said
    /// is kept until another gateway says hello.
    said: Option<BoundListeners>,
    /// It says [`LISTENING`] and has not said where it listens yet: it
    /// listens nowhere it has said, and is told as listening nowhere.
    awaited: bool,
}

impl Heard {
    /// What whoever is told hears now, if anything.
    fn told(&self) -> Option<BoundListeners> {
        match (&self.said, self.awaited) {
            (Some(bound), _) => Some(bound.clone()),
            (None, true) => Some(BoundListeners::default()),
            (None, false) => None,
        }
    }
}

/// The gateway that is connected now.
struct Conn {
    id: u64,
    /// The life of the gateway's process it said it is.
    instance: String,
    out: mpsc::Sender<ToGateway>,
    cut: Arc<Notify>,
    /// Its hello said it drains ([`DRAIN`]).
    drains: bool,
    /// Its hello said it tells where it listens ([`LISTENING`]).
    listening: bool,
}

/// The account a gateway asked about is gone, or is reached at another
/// address than the one it means to send to.
struct Moved;

/// What a gateway is told then. It names no address.
const MOVED: &str = "the account has just changed at the hub; try again";

struct Served {
    hub: Hub,
    conn: Mutex<Option<Conn>>,
    /// Held while a copy of the accounts is taken and put on the queue, so
    /// that copies reach the gateway in the order they were taken. Held
    /// too while a change to whose a token is, or the answer to that
    /// question, is put on the queue.
    pushing: Mutex<()>,
    /// How many times the hub has said that whose a token is, or where
    /// its thread is, has changed.
    changes: AtomicU64,
    /// The gateway whose notes were last handed on to be applied, and the
    /// number of the last: a note sent again across a reconnection is
    /// handed on once.
    queued: Mutex<(String, u64)>,
    /// The gateway whose notes were last applied, and the number of the last.
    applied: Mutex<(String, u64)>,
    /// The credential last handed out for each account, and which account
    /// that was: one that has moved or been made anew since is another.
    handed: Mutex<HashMap<String, (Holder, Credential)>>,
    stop: AtomicBool,
    stopped: Notify,
    connections: AtomicU64,
    asked: AtomicU64,
    notes: AtomicU64,
    not_known: AtomicU64,
    cut: AtomicU64,
    /// See [`HubLink::listeners`].
    heard: Mutex<Heard>,
    /// See [`HubLink::on_listeners`].
    on_listeners: Mutex<Option<OnListeners>>,
    /// Held while whoever is told of where the gateway listens is told, so
    /// that what is told last is what was heard last.
    telling: Mutex<()>,
}

/// What is handed to the thread that applies notes.
enum ForNotes {
    Note {
        instance: Arc<str>,
        seq: u64,
        note: Note,
    },
    Arriving(Arriving),
    Stop,
}

/// The hub's end of the link, serving. Dropping it stops it.
pub struct HubLink {
    served: Arc<Served>,
    notes: Sender<ForNotes>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    path: PathBuf,
    /// The socket's file, as it was made: only that one is removed. On
    /// Windows, the pipe's name the file at `path` was given.
    made: Made,
}

#[cfg(unix)]
type Made = (u64, u64);
#[cfg(windows)]
type Made = String;

impl HubLink {
    /// Serves `hub` to the gateway on a socket at `path`, which only its
    /// owner may open. A socket left there by an earlier run is replaced.
    pub fn serve(path: impl AsRef<Path>, hub: Hub) -> io::Result<HubLink> {
        let path = path.as_ref().to_path_buf();
        let listener = listen(&path)?;
        #[cfg(unix)]
        let made = std::fs::metadata(&path).map(|m| (m.dev(), m.ino()))?;
        #[cfg(windows)]
        let made = listener.name.clone();
        let served = Arc::new(Served {
            hub,
            conn: Mutex::new(None),
            pushing: Mutex::new(()),
            changes: AtomicU64::new(0),
            queued: Mutex::new((String::new(), 0)),
            applied: Mutex::new((String::new(), 0)),
            handed: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
            stopped: Notify::new(),
            connections: AtomicU64::new(0),
            asked: AtomicU64::new(0),
            notes: AtomicU64::new(0),
            not_known: AtomicU64::new(0),
            cut: AtomicU64::new(0),
            heard: Mutex::new(Heard::default()),
            on_listeners: Mutex::new(None),
            telling: Mutex::new(()),
        });
        let (notes, for_notes) = std::sync::mpsc::channel();
        let (accepting, to_notes) = (served.clone(), notes.clone());
        let socket = std::thread::Builder::new()
            .name("pill-hub-link".into())
            .spawn(move || accept(accepting, listener, to_notes))?;
        let applying = served.clone();
        let writer = std::thread::Builder::new()
            .name("pill-hub-notes".into())
            .spawn(move || apply_notes(applying, for_notes))?;
        Ok(HubLink {
            served,
            notes,
            threads: Mutex::new(vec![socket, writer]),
            path,
            made,
        })
    }

    /// The hub ended a thread: its token stops working at the gateway.
    pub fn thread_ended(&self, thread: &ThreadId) {
        self.served.changed(ToGateway::Ended {
            thread: thread.clone(),
        });
    }

    /// What the hub says of a thread's token has changed: its turn is
    /// over, or one has begun. The gateway lets go of what it was told and
    /// asks whose the token is when it next sees it, so a token that is
    /// good only during a turn is refused between turns and served again
    /// in the next. An answer under way is not cut, and the thread stays
    /// on its account.
    ///
    /// Call it once the change is in what [`Threads::whose`] answers
    /// from. An answer to the gateway that was worked out before this call
    /// is not sent after it: it is worked out again.
    ///
    /// [`Threads::whose`]: crate::hub::Threads::whose
    pub fn ask_again(&self, thread: &ThreadId) {
        self.served.changed(ToGateway::Again {
            thread: thread.clone(),
        });
    }

    /// The hub put a thread on an account itself.
    pub fn bound(&self, thread: &ThreadId, account: &str) {
        self.served.changed(ToGateway::Bound {
            thread: thread.clone(),
            account: account.to_owned(),
        });
    }

    /// The hub's accounts changed: the gateway is sent them as they are.
    pub fn accounts_changed(&self) {
        let _order = lock(&self.served.pushing);
        let accounts = now(self.served.hub.accounts.copy());
        // What was handed out for an account that is gone, or has moved,
        // is kept no longer than the account.
        lock(&self.served.handed).retain(|name, (holder, _)| holder.is_in(name, &accounts));
        // With no gateway there is nobody to tell: the next one is told
        // everything when it says hello.
        if lock(&self.served.conn).is_none() {
            return;
        }
        self.served.push(ToGateway::Accounts { accounts: accounts.to_vec() });
    }

    pub fn view(&self) -> HubLinkView {
        let served = &self.served;
        let (connected, drains, instance) = match lock(&served.conn).as_ref() {
            Some(conn) => (true, conn.drains, Some(conn.instance.clone())),
            None => (false, false, None),
        };
        HubLinkView {
            connected,
            drains,
            instance,
            connections: served.connections.load(Ordering::Relaxed),
            asked: served.asked.load(Ordering::Relaxed),
            changes: served.changes.load(Ordering::SeqCst),
            notes: served.notes.load(Ordering::Relaxed),
            not_known: served.not_known.load(Ordering::Relaxed),
            cut: served.cut.load(Ordering::Relaxed),
            listeners: self.listeners(),
        }
    }

    /// Where the gateway last said it listens, and the optional addresses
    /// it could not have, as [`HubLink::on_listeners`] is told it. A gateway
    /// that tells ([`LISTENING`]) and has not said since its hello, or since
    /// its connection ended, listens nowhere: empty. None where no gateway
    /// that tells has said hello (none yet, or one from before it did).
    pub fn listeners(&self) -> Option<BoundListeners> {
        lock(&self.served.heard).told()
    }

    /// `f` is told where the gateway listens each time a gateway says it,
    /// and at once with what was said last, if anything. A gateway that
    /// says it will tell ([`LISTENING`]) is told as listening nowhere from
    /// its hello until it does: it binds only once the hub has welcomed it.
    /// `f` is called one call at a time, in order, with none of the link's
    /// state locked; it must not call `on_listeners` itself.
    pub fn on_listeners(&self, f: impl Fn(BoundListeners) + Send + Sync + 'static) {
        *lock(&self.served.on_listeners) = Some(Arc::new(f));
        self.served.tell_listeners();
    }

    /// Stops serving: the gateway's connection ends, and the socket is
    /// taken away.
    pub fn stop(&self) {
        if self.served.stop.swap(true, Ordering::Relaxed) {
            return;
        }
        self.served.stopped.notify_one();
        let _ = self.notes.send(ForNotes::Stop);
        for thread in lock(&self.threads).drain(..) {
            let _ = thread.join();
        }
        // Only the socket this one made: a later run may have put its own
        // in its place.
        #[cfg(unix)]
        let still_ours = std::fs::metadata(&self.path)
            .map(|m| (m.dev(), m.ino()) == self.made)
            .unwrap_or(false);
        #[cfg(windows)]
        let still_ours =
            super::windows::read_pipe_name(&self.path).is_ok_and(|name| name == self.made);
        if still_ours {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Drop for HubLink {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// A socket at `path` that only its owner may open. It is made in a folder
/// of its own that only its owner may enter, closed to everyone else, and
/// only then given its name, so it is never there for others to open. The
/// folder it is in is made its owner's alone too ([`close_folder`]).
#[cfg(unix)]
fn listen(path: &Path) -> io::Result<std::os::unix::net::UnixListener> {
    if path.file_name().is_none() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "the socket has no name"));
    }
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    close_folder(folder)?;
    // (Short: a socket's whole path has about 100 bytes.)
    let room = private_room(folder, || unguessed() as u32)?;
    let fresh = room.join("s");
    let made = (|| {
        let listener = std::os::unix::net::UnixListener::bind(&fresh)?;
        std::fs::set_permissions(&fresh, std::fs::Permissions::from_mode(0o600))?;
        std::fs::rename(&fresh, path)?;
        listener.set_nonblocking(true)?;
        Ok(listener)
    })();
    if made.is_err() {
        let _ = std::fs::remove_file(&fresh);
    }
    let _ = std::fs::remove_dir(&room);
    made
}

/// A folder made anew in `folder` that only its owner may enter, of a short
/// name `name` gives: another where one is taken, a few times.
#[cfg(unix)]
fn private_room(folder: &Path, mut name: impl FnMut() -> u32) -> io::Result<PathBuf> {
    let mut taken = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..8 {
        let room = folder.join(format!(".l{:08x}", name()));
        match std::fs::DirBuilder::new().mode(0o700).create(&room) {
            Ok(()) => return Ok(room),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => taken = err,
            Err(err) => return Err(err),
        }
    }
    Err(taken)
}

/// A number no one else can tell beforehand.
#[cfg(unix)]
fn unguessed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// Makes the socket's folder this user's alone (`0700`), where it is this
/// user's to close: never one the system shares with everything (the home
/// folder, the temporary one, any whose files are each their owner's alone to
/// remove: `/var/tmp`, `/dev/shm`), which a hub's data may be kept in, nor one
/// of another user's. There the socket's own mode, and who the system says is
/// calling ([`is_own_user`]), keep others out.
#[cfg(unix)]
fn close_folder(folder: &Path) -> io::Result<()> {
    let folder = folder.canonicalize()?;
    let held = std::fs::File::open(&folder)?;
    let is = held.metadata()?;
    let real = |path: std::path::PathBuf| path.canonicalize().unwrap_or(path);
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).map(|home| real(home.into()));
    let sticky = is.mode() & 0o1000 != 0;
    let shared = sticky || folder.parent().is_none() || home.as_ref() == Some(&folder) || real(std::env::temp_dir()) == folder;
    // SAFETY: takes nothing and cannot fail.
    let me = unsafe { libc::geteuid() };
    if shared || is.uid() != me || is.mode() & 0o077 == 0 {
        return Ok(());
    }
    // By what was looked at, never by its name again.
    held.set_permissions(std::fs::Permissions::from_mode(0o700))
}

/// Whether whoever is at the other end of `stream` is this process's own
/// user, as the system says it: one that cannot be told is not.
#[cfg(unix)]
fn is_own_user(stream: &tokio::net::UnixStream) -> bool {
    // SAFETY: takes nothing and cannot fail.
    is_user(stream, unsafe { libc::geteuid() })
}

#[cfg(unix)]
fn is_user(stream: &tokio::net::UnixStream, uid: libc::uid_t) -> bool {
    stream.peer_cred().is_ok_and(|peer| peer.uid() == uid)
}

fn wall_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

// --------------------------------------------------------------- the socket

#[cfg(unix)]
fn accept(
    served: Arc<Served>,
    listener: std::os::unix::net::UnixListener,
    notes: Sender<ForNotes>,
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async {
        let Ok(listener) = tokio::net::UnixListener::from_std(listener) else {
            return;
        };
        let mut current: Option<tokio::task::JoinHandle<()>> = None;
        let mut taken = 0u64;
        while !served.stop.load(Ordering::Relaxed) {
            tokio::select! {
                _ = served.stopped.notified() => break,
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        // Another user's process is no gateway of this
                        // hub's, and takes no one's place.
                        if !is_own_user(&stream) {
                            continue;
                        }
                        // One gateway at a time: a new connection takes the
                        // place of the one before.
                        if let Some(old) = current.take() {
                            old.abort();
                        }
                        taken += 1;
                        served.connections.fetch_add(1, Ordering::Relaxed);
                        let (read, write) = stream.into_split();
                        let serving = serve_one(served.clone(), read, write, taken, notes.clone());
                        current = Some(tokio::spawn(serving));
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
                },
            }
        }
        if let Some(old) = current.take() {
            old.abort();
        }
        *lock(&served.conn) = None;
    });
}

/// The pipe the hub serves the link on, on Windows, and the runtime its
/// instances are made in: made in `serve`, so a pipe that cannot be had is
/// said there, and served on the link's thread.
#[cfg(windows)]
struct Listener {
    runtime: tokio::runtime::Runtime,
    server: tokio::net::windows::named_pipe::NamedPipeServer,
    name: String,
}

/// One instance of the link's pipe, which only this process's user may
/// open, and only from this machine. The first is made only where no pipe
/// of that name is there, so a name another process took first is never
/// served on. Made in a runtime's context.
#[cfg(windows)]
fn instance(
    name: &str,
    first: bool,
) -> io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
    // Owner-only, or not made at all: never the default DACL.
    let owner_only = super::windows::OwnerOnly::new()?;
    let mut attributes = owner_only.attributes();
    // SAFETY: the attributes, and the descriptor they point to, live for
    // the call, which copies what it needs of them.
    unsafe {
        tokio::net::windows::named_pipe::ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                name,
                (&mut attributes as *mut windows_sys::Win32::Security::SECURITY_ATTRIBUTES).cast(),
            )
    }
}

/// A pipe of a name no other has, which only its owner may open, and the
/// file at `path` that names it: written whole, owner-only, in the place of
/// whatever was there, so a second hub's link takes the place of the first.
#[cfg(windows)]
fn listen(path: &Path) -> io::Result<Listener> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let name = super::windows::pipe_name()?;
    let server = {
        let _entered = runtime.enter();
        instance(&name, true)?
    };
    super::windows::write_private(path, &name)?;
    Ok(Listener {
        runtime,
        server,
        name,
    })
}

#[cfg(windows)]
fn accept(served: Arc<Served>, listener: Listener, notes: Sender<ForNotes>) {
    let Listener {
        runtime,
        server,
        name,
    } = listener;
    runtime.block_on(async {
        let mut current: Option<tokio::task::JoinHandle<()>> = None;
        let mut taken = 0u64;
        // The instance waiting for the next gateway. None only where one
        // could not be made after the last connection: made again, as the
        // first instance of the name, only once no instance of it is left
        // (tried every 100ms, never spinning).
        let mut server = Some(server);
        // Whether a failure to make an instance has been said since one
        // was last made: said once, not every time it is tried again.
        let mut said = false;
        while !served.stop.load(Ordering::Relaxed) {
            let Some(waiting) = server.as_mut() else {
                tokio::select! {
                    _ = served.stopped.notified() => break,
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                }
                // Made again only as the first instance of the name: none
                // of ours is left waiting, so the name may have been let
                // go, and one another account took since is never joined.
                // While the connection served last still holds its own
                // instance, this fails, and is tried again.
                server = made(instance(&name, true), &name, &mut said);
                continue;
            };
            tokio::select! {
                _ = served.stopped.notified() => break,
                connected = waiting.connect() => {
                    // The next instance is there before this one is
                    // handed on: the name is never without one of ours,
                    // unless one cannot be made. Then this connection is
                    // served all the same, and the next made later.
                    let next = made(instance(&name, false), &name, &mut said);
                    let Some(this) = std::mem::replace(&mut server, next) else {
                        continue;
                    };
                    match connected {
                        Ok(()) => {
                            // One gateway at a time: a new connection takes
                            // the place of the one before.
                            if let Some(old) = current.take() {
                                old.abort();
                            }
                            taken += 1;
                            served.connections.fetch_add(1, Ordering::Relaxed);
                            let (read, write) = tokio::io::split(this);
                            let serving = serve_one(served.clone(), read, write, taken, notes.clone());
                            current = Some(tokio::spawn(serving));
                        }
                        // A client that came and went: it is let go, and a
                        // fresh instance waits for the next.
                        Err(_) => {
                            drop(this);
                            tokio::time::sleep(Duration::from_millis(10)).await;
                        }
                    }
                }
            }
        }
        if let Some(old) = current.take() {
            old.abort();
        }
        *lock(&served.conn) = None;
    });
}

/// The instance made, or none: the first failure since one was last made
/// is said, the rest are not.
#[cfg(windows)]
fn made(
    result: io::Result<tokio::net::windows::named_pipe::NamedPipeServer>,
    name: &str,
    said: &mut bool,
) -> Option<tokio::net::windows::named_pipe::NamedPipeServer> {
    match result {
        Ok(server) => {
            *said = false;
            Some(server)
        }
        Err(why) => {
            if !std::mem::replace(said, true) {
                eprintln!("pill-hub: the gateway link's pipe {name}: no instance could be made ({why}); trying again");
            }
            None
        }
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One gateway's connection, for as long as it lasts.
async fn serve_one<R, W>(
    served: Arc<Served>,
    read: R,
    mut write: W,
    id: u64,
    notes: Sender<ForNotes>,
) where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    // However it ends (the gateway goes, falls silent, or another connection
    // takes its place and this one is aborted), it is no longer the one
    // connected.
    let _leaving = Leaving {
        served: served.clone(),
        id,
    };
    let (line_tx, mut lines) = mpsc::channel(64);
    let _reader = AbortOnDrop(tokio::spawn(read_lines(read, line_tx)));
    let (out_tx, mut out) = mpsc::channel::<ToGateway>(OUT_QUEUE);
    let one = One {
        served: served.clone(),
        id,
        out: out_tx,
        cut: Arc::new(Notify::new()),
        notes,
        refused: std::sync::atomic::AtomicBool::new(false),
        closed: std::sync::atomic::AtomicBool::new(false),
        side_grace: std::sync::atomic::AtomicBool::new(false),
    };
    let mut instance: Arc<str> = Arc::from("");
    let mut heard = Instant::now();
    let mut look = tokio::time::interval(Duration::from_secs(1));
    loop {
        let frame = tokio::select! {
            _ = one.cut.notified() => break,
            line = lines.recv() => match line {
                None => break,
                Some(line) => {
                    heard = Instant::now();
                    match one.take(&line, &mut instance).await {
                        Some(reply) => reply,
                        None => continue,
                    }
                }
            },
            frame = out.recv() => match frame {
                Some(frame) => frame,
                None => break,
            },
            _ = look.tick() => {
                if heard.elapsed() > SILENT {
                    break;
                }
                continue;
            }
        };
        let refused = matches!(frame, ToGateway::Refused { .. });
        if !write_line(&mut write, &line_of(&frame), WRITE_WITHIN).await {
            break;
        }
        // Refused: said, and the line is closed. Nothing more it sends is
        // answered, so it is not left open.
        if refused {
            use tokio::io::AsyncWriteExt;
            let _ = tokio::time::timeout(WRITE_WITHIN, write.shutdown()).await;
            break;
        }
    }
}

/// Ends a connection's time as the one connected, when its task ends or is
/// aborted. Only that connection's own: one that took its place meanwhile
/// is left alone.
struct Leaving {
    served: Arc<Served>,
    id: u64,
}

impl Drop for Leaving {
    fn drop(&mut self) {
        let served = &self.served;
        let gone = {
            let mut conn = lock(&served.conn);
            match conn.as_ref().is_some_and(|conn| conn.id == self.id) {
                true => conn.take(),
                false => None,
            }
        };
        // A gateway that tells where it listens is taken to listen nowhere
        // until it says again: the port it held may be free now, and
        // another program may take it before a gateway is back to say.
        // One that never tells is left as it was.
        let Some(gone) = gone.filter(|gone| gone.listening) else {
            return;
        };
        if served.stop.load(Ordering::Relaxed) {
            return;
        }
        let changed = {
            let mut heard = lock(&served.heard);
            let changed = heard.instance == gone.instance && !(heard.said.is_none() && heard.awaited);
            if changed {
                heard.said = None;
                heard.awaited = true;
            }
            changed
        };
        if changed {
            served.tell_listeners();
        }
    }
}

/// One connection, as the frames that arrive on it see it.
struct One {
    served: Arc<Served>,
    id: u64,
    out: mpsc::Sender<ToGateway>,
    cut: Arc<Notify>,
    notes: Sender<ForNotes>,
    /// Its hello was refused: nothing more it says is answered.
    refused: std::sync::atomic::AtomicBool,
    /// Its hello said it reads a token's thread being between turns
    /// ([`CLOSED`]): it is told so, and every other gateway "unknown".
    closed: std::sync::atomic::AtomicBool,
    /// Its hello said it reads a token's thread being in its post-turn
    /// grace ([`SIDE_GRACE`]): it is told so, and every other gateway that
    /// the thread is closed.
    side_grace: std::sync::atomic::AtomicBool,
}

impl One {
    /// Takes one frame from the gateway. Gives what is to be said back at
    /// once, if anything.
    async fn take(&self, line: &[u8], instance: &mut Arc<str>) -> Option<ToGateway> {
        let served = &self.served;
        if self.refused.load(Ordering::Relaxed) {
            return None;
        }
        let frame = serde_json::from_slice::<ToHub>(line).unwrap_or(ToHub::Other);
        match frame {
            ToHub::Hello {
                v,
                min_version,
                max_version,
                features,
                instance: named,
                tokens,
                bindings,
            } => {
                // The highest version of the link both speak; a gateway from
                // before ranges speaks only `v`.
                let picked = pill_proto::version::negotiate(
                    pill_proto::version::Range::new(MIN_VERSION, VERSION),
                    pill_proto::version::Range::of_peer(v, min_version, max_version),
                );
                let version = match picked {
                    Ok(version) => version,
                    Err(why) => {
                        self.refused.store(true, Ordering::Relaxed);
                        return Some(ToGateway::Refused {
                            reason: format!("no version of the link in common: {why}"),
                        });
                    }
                };
                let features = pill_proto::version::intersect_features(FEATURES, &features);
                let closed = features.iter().any(|feature| feature == CLOSED);
                self.closed.store(closed, Ordering::Relaxed);
                let side_grace = features.iter().any(|feature| feature == SIDE_GRACE);
                self.side_grace.store(side_grace, Ordering::Relaxed);
                // Another gateway: what the one before said of where it
                // listens is no longer anyone's word. One that will say it
                // listens nowhere it has said until it does.
                let fresh = {
                    let mut heard = lock(&served.heard);
                    let fresh = heard.instance != named;
                    if fresh {
                        *heard = Heard {
                            instance: named.clone(),
                            said: None,
                            awaited: features.iter().any(|feature| feature == LISTENING),
                        };
                    }
                    fresh
                };
                if fresh {
                    served.tell_listeners();
                }
                *instance = Arc::from(named.as_str());
                // From here on what the hub tells reaches this gateway.
                // What is told while the welcome is being made is on the
                // queue before it: the gateway takes it after the welcome,
                // since it happened after the hub looked.
                *lock(&served.conn) = Some(Conn {
                    id: self.id,
                    instance: named.clone(),
                    out: self.out.clone(),
                    cut: self.cut.clone(),
                    drains: features.iter().any(|feature| feature == DRAIN),
                    listening: features.iter().any(|feature| feature == LISTENING),
                });
                // The hub's word on every token the gateway holds.
                let held: HashMap<ThreadId, String> = bindings
                    .into_iter()
                    .map(|bound| (bound.thread, bound.account))
                    .collect();
                let mut told = Vec::with_capacity(tokens.len());
                for token in &tokens {
                    let mut word = served.told(token.expose(), closed, side_grace).await;
                    // A thread the gateway holds on an account, of which
                    // the hub knows no account: the binding was made, and
                    // the hub has lost it. The thread stays where it is.
                    if let (Who::Thread { thread, .. }, None) = (&word.whose, &word.bound) {
                        if let Some(account) = held.get(thread) {
                            let binding = Binding {
                                thread: thread.clone(),
                                account: account.clone(),
                                from: None,
                                why: Why::Bound,
                                at: wall_now(),
                            };
                            if served.hub.accounts.bind(binding).await.is_ok() {
                                word.bound = Some(account.clone());
                            }
                        }
                    }
                    told.push(word);
                }
                // How far this gateway's notes have been applied. Of a
                // gateway not heard from before, none.
                let acked = {
                    let applied = lock(&served.applied);
                    match applied.0 == named {
                        true => applied.1,
                        false => 0,
                    }
                };
                // The accounts are taken and queued in the one order every
                // copy of them is.
                let _order = lock(&served.pushing);
                let accounts = now(served.hub.accounts.copy()).to_vec();
                self.send(ToGateway::Welcome {
                    v: version,
                    features,
                    accounts,
                    tokens: told,
                    acked,
                });
                None
            }
            // A question is answered on a task of its own: a hub that is
            // slow with one answer holds up nothing else on the link.
            ToHub::Whose { id, token, wake } => {
                served.asked.fetch_add(1, Ordering::Relaxed);
                let (served, out) = (served.clone(), self.out.clone());
                let closed = self.closed.load(Ordering::Relaxed);
                let side_grace = self.side_grace.load(Ordering::Relaxed);
                tokio::spawn(async move {
                    // Waited for once, before the answer is worked out: the
                    // loop below starts again at any thread's change, and
                    // must never start the wait again with it.
                    if wake {
                        let threads = &served.hub.threads;
                        let said = threads.whose(token.expose()).await;
                        // Only a refusal as closed may be a wake not heard
                        // of yet ([`Threads::woken`]).
                        if matches!(said, Whose::Closed(_) | Whose::SideGrace(_)) {
                            threads.woken(token.expose(), said).await;
                        }
                    }
                    loop {
                        let before = served.changes.load(Ordering::SeqCst);
                        let told = served.told(token.expose(), closed, side_grace).await;
                        let Ok(room) = out.reserve().await else {
                            return;
                        };
                        // An answer worked out before the hub said that
                        // something changed is not sent after the change:
                        // the gateway would hold it as the newer of the
                        // two. It is worked out again.
                        let sent = {
                            let _order = lock(&served.pushing);
                            let same = served.changes.load(Ordering::SeqCst) == before;
                            if same {
                                room.send(ToGateway::Told { id, told });
                            }
                            same
                        };
                        if sent {
                            return;
                        }
                    }
                });
                None
            }
            ToHub::Credential { id, account, stale, address } => {
                served.asked.fetch_add(1, Ordering::Relaxed);
                let (served, out) = (served.clone(), self.out.clone());
                tokio::spawn(async move {
                    let got = match served.credential(&account, stale, address.as_deref()).await {
                        Ok(got) => got,
                        Err(Moved) => {
                            // The gateway asks by an older copy of the
                            // accounts. It is sent them as they are before
                            // it is refused, so what it does next, it does
                            // by these.
                            let Ok(room) = out.reserve().await else {
                                return;
                            };
                            let _order = lock(&served.pushing);
                            let accounts = now(served.hub.accounts.copy()).to_vec();
                            room.send(ToGateway::Accounts { accounts });
                            Err(CredentialError::Later(MOVED.into()))
                        }
                    };
                    let (credential, error) = match &got {
                        Ok(credential) => (Some(WireCredential::of(credential)), None),
                        Err(error) => (None, Some(WireError::of(error))),
                    };
                    let _ = out.send(ToGateway::Credential { id, credential, error }).await;
                });
                None
            }
            ToHub::Secret { id, name } => {
                served.asked.fetch_add(1, Ordering::Relaxed);
                let value = served.hub.secrets.get(&name);
                let value = value.map(|secret| Hidden::new(secret.expose()));
                Some(ToGateway::Secret { id, value })
            }
            ToHub::Note { seq, note } => {
                // A note sent a second time, across a reconnection, is
                // handed on once: what waits to be applied is never more
                // than the gateway holds.
                let fresh = {
                    let mut queued = lock(&served.queued);
                    if queued.0 != **instance {
                        *queued = (instance.to_string(), 0);
                    }
                    let fresh = seq > queued.1;
                    if fresh {
                        queued.1 = seq;
                    }
                    fresh
                };
                if fresh {
                    let _ = self.notes.send(ForNotes::Note {
                        instance: instance.clone(),
                        seq,
                        note,
                    });
                }
                None
            }
            ToHub::Arriving { so_far } => {
                let _ = self.notes.send(ForNotes::Arriving(so_far));
                None
            }
            ToHub::Listening {
                addrs,
                failed_optional,
            } => {
                // Only the gateway connected now speaks for where it
                // listens: one cut off since is not heard.
                let current = lock(&served.conn)
                    .as_ref()
                    .is_some_and(|conn| conn.id == self.id);
                if current {
                    *lock(&served.heard) = Heard {
                        instance: instance.to_string(),
                        said: Some(BoundListeners {
                            addrs,
                            failed_optional,
                        }),
                        awaited: false,
                    };
                    served.tell_listeners();
                }
                None
            }
            ToHub::Ping { id } => Some(ToGateway::Pong { id }),
            ToHub::Pong { .. } | ToHub::NotKnown { .. } => None,
            ToHub::Other => {
                // A frame of a kind not known here, or one that cannot be
                // read: said so, by its kind and number, and on it goes.
                served.not_known.fetch_add(1, Ordering::Relaxed);
                let (kind, id) = kind_of(line);
                Some(ToGateway::NotKnown { kind, id })
            }
        }
    }

    /// Puts a frame on this connection's queue.
    fn send(&self, frame: ToGateway) {
        if self.out.try_send(frame).is_err() {
            self.cut.notify_one();
        }
    }
}

impl Served {
    /// Tells whoever is told of where the gateway listens what was heard
    /// last, if anything. One at a time, and each with what is heard as it
    /// is told, so the last told is never older than the last heard.
    fn tell_listeners(&self) {
        let _one = lock(&self.telling);
        let Some(f) = lock(&self.on_listeners).clone() else {
            return;
        };
        let Some(bound) = lock(&self.heard).told() else {
            return;
        };
        f(bound);
    }

    /// The hub's word on one token, and the account its thread is on.
    /// `closed`: the gateway reads [`Who::Closed`]; `side_grace`,
    /// [`Who::SideGrace`].
    async fn told(&self, token: &str, closed: bool, side_grace: bool) -> Told {
        let whose = self.hub.threads.whose(token).await;
        let bound = match &whose {
            Whose::Thread(seat) => self.hub.accounts.bound(&seat.thread).await,
            Whose::SideGrace(seat) if side_grace => self.hub.accounts.bound(&seat.thread).await,
            _ => None,
        };
        Told {
            whose: Who::from_whose(whose, closed, side_grace),
            bound,
        }
    }

    /// An account's credential, to be sent to `address` (a gateway from
    /// before it was said leaves it out). With `stale`, one newer than that
    /// version. [`Moved`]: the account is not, or no longer, the one asked
    /// about, and no credential is given for it.
    async fn credential(
        &self,
        name: &str,
        stale: Option<u64>,
        address: Option<&str>,
    ) -> Result<Result<Credential, CredentialError>, Moved> {
        let accounts = self.hub.accounts.copy().await;
        let account = accounts.iter().find(|account| account.name == name).ok_or(Moved)?;
        if address.is_some_and(|address| address.trim() != account.address.trim()) {
            return Err(Moved);
        }
        let holder = Holder::of(account);
        let credentials = &self.hub.credentials;
        let held = lock(&self.handed)
            .get(name)
            .filter(|(whose, _)| *whose == holder)
            .map(|(_, credential)| credential.clone());
        // The gateway says which version was refused, and never sends the
        // credential back. The one to renew is the one handed out here; or,
        // where that is another version (or this end has since started
        // again), the one the hub has now. What was handed out is never the
        // answer by itself: the hub may have let go of it since.
        let got = match (stale, held) {
            (None, _) => credentials.current(account).await,
            (Some(stale), Some(held)) if held.version == stale => {
                credentials.refresh(account, &held).await
            }
            (Some(stale), _) => match credentials.current(account).await {
                Ok(current) if current.version > stale => Ok(current),
                Ok(current) => credentials.refresh(account, &current).await,
                Err(error) => Err(error),
            },
        };
        // The account may have moved while its credential was had: this one
        // may then be for either address, and is given for neither. Looked
        // at with what is handed out locked, so that it is not noted for an
        // account just let go of ([`HubLink::accounts_changed`]).
        let mut handed = lock(&self.handed);
        if !holder.is_in(name, &now(self.hub.accounts.copy())) {
            return Err(Moved);
        }
        if let Ok(credential) = &got {
            handed.insert(name.to_owned(), (holder, credential.clone()));
        }
        Ok(got)
    }

    /// Tells the gateway of a change to whose a token is or where its
    /// thread is, in order with the answers to that question.
    fn changed(&self, frame: ToGateway) {
        let _order = lock(&self.pushing);
        self.changes.fetch_add(1, Ordering::SeqCst);
        self.push(frame);
    }

    /// Puts a frame on the queue of whichever gateway is connected. Never
    /// waits: a gateway whose queue is full has stopped reading, and is
    /// cut off.
    fn push(&self, frame: ToGateway) {
        let mut conn = lock(&self.conn);
        let Some(to) = conn.as_ref() else {
            return;
        };
        match to.out.try_send(frame) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.cut.fetch_add(1, Ordering::Relaxed);
                to.cut.notify_one();
                *conn = None;
            }
            Err(mpsc::error::TrySendError::Closed(_)) => *conn = None,
        }
    }

    /// The same, to one gateway only, if it is the one connected.
    fn push_for(&self, instance: &str, frame: ToGateway) {
        let it = lock(&self.conn)
            .as_ref()
            .is_some_and(|conn| conn.instance == instance);
        if it {
            self.push(frame);
        }
    }

    fn apply(&self, note: Note) {
        let hub = &self.hub;
        match note {
            Note::Bind { binding } => drop(now(hub.accounts.bind(binding))),
            Note::Learned { account, what, at } => now(hub.accounts.learned(&account, what, at)),
            Note::Usage { records } => hub.usage.write(&records),
            Note::Lost { count } => hub.usage.lost(count),
            Note::State { model, state } => hub.reports.model_state(&model, &state),
            Note::Replaced {
                worker,
                stuck_for_ms,
            } => hub.reports.worker_replaced(worker, stuck_for_ms),
            Note::QuotaStale { account } => hub.reports.quota_stale(&account),
            // A kind of note from a later gateway. It is taken as read, so
            // that the notes after it are not held up for ever.
            Note::Other => {
                self.not_known.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

// ---------------------------------------------------------------- the notes

/// Applies the gateway's notes to the hub, in order, and says how far it
/// has got. On a thread of its own: writing records may take its time.
fn apply_notes(served: Arc<Served>, notes: Receiver<ForNotes>) {
    // The last note applied that the gateway has not been told of.
    let mut untold: Option<(Arc<str>, u64)> = None;
    let mut run = 0u64;
    loop {
        let next = match notes.try_recv() {
            Ok(next) => next,
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {
                // Nothing more waiting: say how far it has got, and wait.
                if let Some((instance, seq)) = untold.take() {
                    served.push_for(&instance, ToGateway::Ack { seq });
                }
                match notes.recv() {
                    Ok(next) => next,
                    Err(_) => return,
                }
            }
        };
        match next {
            ForNotes::Stop => return,
            ForNotes::Arriving(so_far) => served.hub.reports.arriving(&so_far),
            ForNotes::Note {
                instance,
                seq,
                note,
            } => {
                if matches!(note, Note::Other) {
                    let said = ToGateway::NotKnown {
                        kind: "note".into(),
                        id: Some(seq),
                    };
                    served.push_for(&instance, said);
                }
                served.apply(note);
                {
                    let mut applied = lock(&served.applied);
                    if applied.0 != *instance {
                        applied.0 = instance.to_string();
                    }
                    applied.1 = seq;
                }
                served.notes.fetch_add(1, Ordering::Relaxed);
                run += 1;
                if run.is_multiple_of(ACK_EVERY) {
                    served.push_for(&instance, ToGateway::Ack { seq });
                    untold = None;
                } else {
                    untold = Some((instance, seq));
                }
            }
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::{instance, made};

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    /// What the accept loop leans on when it makes an instance again from
    /// none: a first instance is refused while the name has one, and made
    /// once it has none.
    #[test]
    fn a_first_instance_is_made_only_where_the_name_has_none() {
        let runtime = runtime();
        let _entered = runtime.enter();
        let name = super::super::windows::pipe_name().unwrap();
        let first = instance(&name, true).unwrap();
        assert!(instance(&name, true).is_err(), "the name has one already");
        let second = instance(&name, false).unwrap();
        drop(first);
        assert!(instance(&name, true).is_err(), "the name still has one");
        drop(second);
        assert!(instance(&name, true).is_ok(), "the name has none left");
    }

    #[test]
    fn a_failure_to_make_one_is_said_once_until_one_is_made() {
        let runtime = runtime();
        let _entered = runtime.enter();
        let name = super::super::windows::pipe_name().unwrap();
        let mut said = false;
        assert!(made(Err(std::io::Error::other("no room")), &name, &mut said).is_none());
        assert!(said);
        assert!(made(Err(std::io::Error::other("no room")), &name, &mut said).is_none());
        assert!(said);
        assert!(made(instance(&name, true), &name, &mut said).is_some());
        assert!(!said, "made again: the next failure is said");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Who calls is told by the system: this user's own process, and no other
    /// user's.
    #[tokio::test]
    async fn another_users_process_is_told_apart() {
        let (stream, _other) = tokio::net::UnixStream::pair().unwrap();
        assert!(is_own_user(&stream));
        // SAFETY: takes nothing and cannot fail.
        let me = unsafe { libc::geteuid() };
        assert!(is_user(&stream, me) && !is_user(&stream, me + 1));
    }

    /// A socket's folder is closed to others, but one the system shares with
    /// everything is left as it is.
    #[test]
    fn a_folder_the_system_shares_is_not_closed() {
        let mode = |path: &Path| std::fs::metadata(path).unwrap().mode() & 0o7777;
        let shared = std::env::temp_dir();
        let before = mode(&shared);
        close_folder(&shared).unwrap();
        close_folder(Path::new("/")).unwrap();
        assert_eq!(mode(&shared), before);
        let own = shared.join(format!("pill-link-folder-{}", std::process::id()));
        std::fs::create_dir_all(&own).unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
        close_folder(&own).unwrap();
        assert_eq!(mode(&own), 0o700);
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o1777)).unwrap();
        close_folder(&own).unwrap();
        assert_eq!(mode(&own), 0o1777, "one like `/var/tmp`");
        // A name that is taken is not the end of it.
        let mut names = [7, 7, 8].into_iter();
        let first = private_room(&own, || names.next().unwrap()).unwrap();
        let second = private_room(&own, || names.next().unwrap()).unwrap();
        assert!(first != second && mode(&first) == 0o700 && mode(&second) == 0o700);
        assert_eq!(private_room(&own, || 7).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        let _ = std::fs::remove_dir_all(&own);
    }
}
