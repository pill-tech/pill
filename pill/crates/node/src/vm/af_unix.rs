//! Unix sockets, on every OS a VM runs on: the node's exec socket, a VM's
//! guest socket (its helper listens there) and its egress proxy's.
//!
//! On Unix these are tokio's and std's own types. Windows has the same
//! sockets (`AF_UNIX`, streams only, Windows 10 1803 and later), which std and
//! tokio do not offer: there a socket is made with `socket2` and, once
//! connected, carried as a TCP stream's type, whose reads, writes, half-close
//! and readiness are the same Winsock calls on any stream socket (nothing
//! asks it for an address, the one thing it could not say). Winsock is
//! started by `socket2`, once for the process.
//!
//! A socket's file on Windows is a reparse point: `Path::exists` and any call
//! that follows it says it is not there. Look with `symlink_metadata`
//! ([`remove_stale`]).
//!
//! Windows gives such a socket no mode of its own to speak of: who may
//! connect is who may write its file, so each is bound in a folder made owner
//! only first ([`private_dir`]).

use std::path::Path;

#[cfg(unix)]
pub use os::listening;
pub use os::{Blocking, Listener, ReadHalf, Stream, bind, connect, connect_blocking};

/// Makes `dir` for sockets, or makes the one there fit for them: owner only,
/// never a link.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    OsStorage.ensure_dir_private(dir)
}

/// Removes what an earlier run left at `path`: a socket, or a link or file in
/// its place, itself and never what it points at. Nothing there is fine.
pub fn remove_stale(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
        Ok(_) => std::fs::remove_file(path),
    }
}

/// Whether whoever is at the other end of `stream` is this process's own
/// user, as the system says it: one that cannot be told is not.
#[cfg(unix)]
pub fn is_own_user(stream: &Stream) -> bool {
    // SAFETY: takes nothing and cannot fail.
    is_user(stream, unsafe { libc::geteuid() })
}

#[cfg(unix)]
fn is_user(stream: &Stream, uid: libc::uid_t) -> bool {
    stream.peer_cred().is_ok_and(|peer| peer.uid() == uid)
}

/// Windows names no peer here: who may connect is who may write the socket's
/// folder, this user alone ([`private_dir`]).
#[cfg(not(unix))]
pub fn is_own_user(_stream: &Stream) -> bool {
    true
}

#[cfg(unix)]
mod os {
    use std::io;
    use std::path::Path;

    pub type Listener = tokio::net::UnixListener;
    pub type Stream = tokio::net::UnixStream;
    /// What `Stream::into_split` reads with.
    pub type ReadHalf = tokio::net::unix::OwnedReadHalf;
    /// A stream for a program with no runtime (`vm-exec`).
    pub type Blocking = std::os::unix::net::UnixStream;

    pub fn bind(path: &Path) -> io::Result<Listener> {
        Listener::bind(path)
    }

    /// `listener`, on this runtime.
    pub fn listening(listener: std::os::unix::net::UnixListener) -> io::Result<Listener> {
        listener.set_nonblocking(true)?;
        Listener::from_std(listener)
    }

    pub async fn connect(path: &Path) -> io::Result<Stream> {
        Stream::connect(path).await
    }

    pub fn connect_blocking(path: &Path) -> io::Result<Blocking> {
        Blocking::connect(path)
    }
}

#[cfg(windows)]
mod os {
    use std::io;
    use std::path::Path;

    use socket2::{Domain, SockAddr, SockRef, Socket, Type};
    use tokio::io::Interest;

    /// Connected: a TCP stream's type around an `AF_UNIX` socket (see the
    /// module).
    pub type Stream = tokio::net::TcpStream;
    /// What `Stream::into_split` reads with.
    pub type ReadHalf = tokio::net::tcp::OwnedReadHalf;
    /// A stream for a program with no runtime (`vm-exec`).
    pub type Blocking = Socket;

    /// How many connections may wait to be accepted.
    const BACKLOG: i32 = 128;

    fn socket() -> io::Result<Socket> {
        // Not inherited by the processes the node starts (`socket2` sees to
        // it), as close on exec on Unix.
        Socket::new(Domain::UNIX, Type::STREAM, None)
    }

    fn carried(socket: Socket) -> io::Result<Stream> {
        socket.set_nonblocking(true)?;
        Stream::from_std(std::net::TcpStream::from(socket))
    }

    /// Listens on a socket at a path.
    pub struct Listener {
        /// The listening socket, for its readiness and its close: never read
        /// from or written to.
        socket: Stream,
    }

    impl Listener {
        /// The next connection, and nothing in place of its address (one that
        /// connects has none).
        pub async fn accept(&self) -> io::Result<(Stream, ())> {
            // Not `accept` of a TCP listener: that reads the other side's
            // address, and refuses one that is not an IP address.
            let (socket, _) = self.socket.async_io(Interest::READABLE, || SockRef::from(&self.socket).accept()).await?;
            Ok((carried(socket)?, ()))
        }
    }

    pub fn bind(path: &Path) -> io::Result<Listener> {
        let socket = socket()?;
        socket.bind(&SockAddr::unix(path)?)?;
        socket.listen(BACKLOG)?;
        Ok(Listener { socket: carried(socket)? })
    }

    pub async fn connect(path: &Path) -> io::Result<Stream> {
        // On this machine and to a listener or none: it answers at once, but
        // is still never waited for on the runtime's own threads.
        let path = path.to_owned();
        let socket = tokio::task::spawn_blocking(move || connect_blocking(&path)).await.map_err(io::Error::other)??;
        carried(socket)
    }

    pub fn connect_blocking(path: &Path) -> io::Result<Blocking> {
        let socket = socket()?;
        socket.connect(&SockAddr::unix(path)?)?;
        Ok(socket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A folder of its own, short enough for a socket, gone with the test.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("pau-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
            private_dir(&dir).unwrap();
            Self(dir)
        }
        fn socket(&self) -> std::path::PathBuf {
            self.0.join("s.sock")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn soon<T>(what: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), what).await.expect("in time")
    }

    #[tokio::test]
    async fn what_one_side_writes_the_other_reads_and_its_end_is_heard() {
        let at = Scratch::new();
        let listener = bind(&at.socket()).unwrap();
        assert!(std::fs::symlink_metadata(at.socket()).is_ok(), "its file is there");
        let answering = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut heard = String::new();
            // To its end: the other side's half-close, with this side open.
            stream.read_to_string(&mut heard).await.unwrap();
            stream.write_all(format!("heard {heard}").as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
        });
        let mut stream = soon(connect(&at.socket())).await.unwrap();
        stream.write_all(b"hello").await.unwrap();
        stream.shutdown().await.unwrap();
        let mut answer = String::new();
        soon(stream.read_to_string(&mut answer)).await.unwrap();
        assert_eq!(answer, "heard hello");
        soon(answering).await.unwrap();
    }

    /// Who calls is told by the system: this user's own process, and no other
    /// user's.
    #[cfg(unix)]
    #[tokio::test]
    async fn another_users_process_is_told_apart() {
        let at = Scratch::new();
        let socket = at.socket();
        let listener = bind(&socket).unwrap();
        let (caller, answered) = tokio::join!(connect(&socket), listener.accept());
        let (_caller, (stream, _)) = (caller.unwrap(), answered.unwrap());
        assert!(is_own_user(&stream));
        // SAFETY: takes nothing and cannot fail.
        let me = unsafe { libc::geteuid() };
        assert!(is_user(&stream, me) && !is_user(&stream, me + 1));
    }

    /// Both sides send more than any buffer holds at once: neither waits for
    /// the other to stop first.
    #[tokio::test]
    async fn both_directions_flow_at_once() {
        const MANY: usize = 8 << 20;
        let at = Scratch::new();
        let listener = bind(&at.socket()).unwrap();
        async fn both(stream: Stream, fill: u8) -> usize {
            let (mut from, mut to) = tokio::io::split(stream);
            let sending = tokio::spawn(async move {
                to.write_all(&vec![fill; MANY]).await.unwrap();
                to.shutdown().await.unwrap();
            });
            let mut got = Vec::new();
            from.read_to_end(&mut got).await.unwrap();
            sending.await.unwrap();
            assert!(got.iter().all(|b| *b != fill), "the other side's bytes, not its own");
            got.len()
        }
        let there = tokio::spawn(async move { both(listener.accept().await.unwrap().0, 1).await });
        let here = both(soon(connect(&at.socket())).await.unwrap(), 2);
        assert_eq!(soon(here).await, MANY);
        assert_eq!(soon(there).await.unwrap(), MANY);
    }

    #[tokio::test]
    async fn many_connections_are_each_served_and_an_accept_let_go_loses_none() {
        let at = Scratch::new();
        let listener = bind(&at.socket()).unwrap();
        // An accept given up on: the next one still hears the connection.
        assert!(tokio::time::timeout(Duration::from_millis(50), listener.accept()).await.is_err());
        let echoing = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut byte = [0u8; 1];
                    stream.read_exact(&mut byte).await.unwrap();
                    stream.write_all(&byte).await.unwrap();
                });
            }
        });
        let asked: Vec<_> = (0..32u8)
            .map(|n| {
                let path = at.socket();
                tokio::spawn(async move {
                    let mut stream = connect(&path).await.unwrap();
                    stream.write_all(&[n]).await.unwrap();
                    let mut byte = [0u8; 1];
                    stream.read_exact(&mut byte).await.unwrap();
                    assert_eq!(byte[0], n);
                })
            })
            .collect();
        for one in asked {
            soon(one).await.unwrap();
        }
        echoing.abort();
    }

    /// As `vm-exec` uses it: no runtime, one thread writing while another
    /// reads the same connection.
    #[tokio::test]
    async fn a_blocking_stream_reads_and_writes_from_two_threads() {
        let at = Scratch::new();
        let listener = bind(&at.socket()).unwrap();
        let path = at.socket();
        let asking = tokio::task::spawn_blocking(move || {
            let mut stream = connect_blocking(&path).unwrap();
            let mut input = stream.try_clone().unwrap();
            // Reading before anything is written: neither holds the other up.
            let writing = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                input.write_all(b"late").unwrap();
            });
            let mut got = [0u8; 4];
            stream.read_exact(&mut got).unwrap();
            writing.join().unwrap();
            got
        });
        let (mut stream, _) = soon(listener.accept()).await.unwrap();
        let mut heard = [0u8; 4];
        soon(stream.read_exact(&mut heard)).await.unwrap();
        stream.write_all(&heard).await.unwrap();
        assert_eq!(&soon(asking).await.unwrap(), b"late");
    }

    /// A socket a run that ended left is not one to connect to, stands in the
    /// way of the next bind, and is taken away; what a link names is not.
    #[tokio::test]
    async fn a_stale_socket_is_seen_and_removed() {
        let at = Scratch::new();
        remove_stale(&at.socket()).expect("nothing there is fine");
        drop(bind(&at.socket()).unwrap());
        assert!(std::fs::symlink_metadata(at.socket()).is_ok(), "its file outlives it");
        assert!(soon(connect(&at.socket())).await.is_err(), "nothing listens");
        assert!(bind(&at.socket()).is_err(), "the name is taken");
        remove_stale(&at.socket()).unwrap();
        assert!(std::fs::symlink_metadata(at.socket()).is_err());
        let _listener = bind(&at.socket()).unwrap();
        soon(connect(&at.socket())).await.unwrap();
    }
}
