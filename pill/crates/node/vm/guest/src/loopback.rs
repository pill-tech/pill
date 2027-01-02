//! The two ways across the VM's edge that end on the guest's `127.0.0.1`,
//! for a harness that takes neither pipes nor a gateway off loopback.
//!
//! - [`Bridge`] (`wire::LoopbackEgress`): one command's own port on
//!   `127.0.0.1`, each connection to it carried to one port of the machine
//!   ([`Gateway`]). It gives the guest nothing it could not already reach:
//!   the same address is open to it over `eth0`. It is there before the
//!   command starts, and it and all it carries are gone before the command's
//!   exit is told.
//! - [`tunnel`] (`wire::TcpConnect`): the node's connection becomes one to a
//!   port of the guest's `127.0.0.1`. Only the machine asks (the agent
//!   refuses any other CID).
//!
//! No address comes from outside, by name or by number: each side is a
//! constant here, and a request carries a port alone.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::os::fd::AsRawFd;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pill_proto::vm::exec;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, oneshot};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

use crate::{wire, write_frame};

/// The most connections one command's bridge carries at once: another waits
/// in the listener's queue until one ends.
pub const BRIDGE_MOST: usize = 64;
/// How long a bridge's connection may carry nothing either way: over the
/// longest a model is waited on without a byte.
pub const BRIDGE_IDLE: Duration = Duration::from_secs(15 * 60);
/// The most tunnels the agent has open at once: another is refused.
pub const TUNNELS_MOST: usize = 64;
/// How long, once one side of a tunnel ended, the other may carry nothing.
/// While both are open there is no limit: an event stream may say nothing for
/// hours, and the node's end closing is its end.
pub const TUNNEL_LINGER: Duration = Duration::from_secs(30);
/// How long a connection to either end may take.
const CONNECT_WAIT: Duration = Duration::from_secs(10);

/// Where every bridge leads: the machine, at [`wire::EGRESS_GATEWAY`]. No
/// other can be made outside this crate's own tests.
#[derive(Clone, Copy, Debug)]
pub struct Gateway(Ipv4Addr);

impl Default for Gateway {
    fn default() -> Self {
        Self(wire::EGRESS_GATEWAY)
    }
}

#[cfg(test)]
impl Gateway {
    pub(crate) fn here() -> Self {
        Self(Ipv4Addr::LOCALHOST)
    }
}

/// The places for tunnels, shared by every connection to one agent.
#[derive(Clone, Debug)]
pub struct Tunnels(Arc<Semaphore>);

impl Default for Tunnels {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(TUNNELS_MOST)))
    }
}

/// How long a connection may carry nothing, either way.
#[derive(Clone, Copy)]
struct Quiet {
    /// With both sides open. None: as long as it likes.
    open: Option<Duration>,
    /// Once one side ended.
    half: Duration,
}

/// When something last moved, either way.
struct Moved(Mutex<Instant>);

impl Moved {
    fn now(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn last(&self) -> Instant {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Carries bytes both ways, each as it comes, until both sides ended, either
/// fails, or nothing moved for as long as `quiet` allows. The end of one side
/// is passed on to the other. Both are closed once it returns.
async fn splice<A, B>(a: A, b: B, quiet: Quiet)
where
    A: AsyncRead + AsyncWrite,
    B: AsyncRead + AsyncWrite,
{
    async fn one_way(from: impl AsyncRead, to: impl AsyncWrite, moved: &Moved) -> std::io::Result<()> {
        tokio::pin!(from, to);
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            let n = from.read(&mut buf).await?;
            moved.now();
            if n == 0 {
                return to.shutdown().await;
            }
            to.write_all(&buf[..n]).await?;
            to.flush().await?;
            moved.now();
        }
    }
    let (from_a, to_a) = tokio::io::split(a);
    let (from_b, to_b) = tokio::io::split(b);
    let moved = Moved(Mutex::new(Instant::now()));
    let there = one_way(from_a, to_b, &moved);
    let back = one_way(from_b, to_a, &moved);
    tokio::pin!(there, back);
    let (mut there_done, mut back_done) = (false, false);
    while !(there_done && back_done) {
        let most = if there_done || back_done { Some(quiet.half) } else { quiet.open };
        let silent = async {
            match most {
                Some(most) => tokio::time::sleep_until(moved.last() + most).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            done = &mut there, if !there_done => match done {
                Ok(()) => there_done = true,
                Err(_) => return,
            },
            done = &mut back, if !back_done => match done {
                Ok(()) => back_done = true,
                Err(_) => return,
            },
            () = silent => {
                // Something may have moved while it slept.
                if most.is_some_and(|most| moved.last().elapsed() >= most) {
                    return;
                }
            }
        }
    }
}

/// Connects to `port` of `to`, for no longer than [`CONNECT_WAIT`].
async fn connect(to: Ipv4Addr, port: u16) -> std::io::Result<TcpStream> {
    let stream = tokio::time::timeout(CONNECT_WAIT, TcpStream::connect(SocketAddrV4::new(to, port)))
        .await
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
    // Small writes (an event, a header) go at once.
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Stops `listener` for whoever holds it. Closed alone, it would listen on for
/// as long as a copy of it is open: a command that starts at that very moment
/// has one of every descriptor of the agent's, from its fork until its exec.
fn stop_listening(listener: TcpListener) {
    // SAFETY: shutdown(2) of a socket open here. Linux ends the listening with
    // it; a system that does not says so, and it is closed all the same.
    unsafe { libc::shutdown(listener.as_raw_fd(), libc::SHUT_RDWR) };
}

/// One command's port on `127.0.0.1` that leads to the machine. Dropped, it
/// ends by itself a moment later; [`Bridge::close`] waits until it has.
pub(crate) struct Bridge {
    pub port: u16,
    /// Dropped: the task's sign to end.
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl Bridge {
    /// Listens, on a port the system picks. An error is why it does not.
    pub async fn open(ask: wire::LoopbackEgress, gateway: Gateway) -> Result<Self, String> {
        if ask.port == 0 {
            return Err("port 0 is no egress port".to_owned());
        }
        // Close-on-exec, as every descriptor of the agent's: no command
        // inherits it.
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).await.map_err(|err| err.to_string())?;
        let port = listener.local_addr().map_err(|err| err.to_string())?.port();
        let (stop, stopped) = oneshot::channel();
        Ok(Self { port, stop, task: tokio::spawn(Self::serve(listener, gateway, ask.port, stopped)) })
    }

    async fn serve(listener: TcpListener, gateway: Gateway, to: u16, mut stopped: oneshot::Receiver<()>) {
        let mut open = JoinSet::new();
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                Some(_) = open.join_next(), if !open.is_empty() => {}
                taken = listener.accept(), if open.len() < BRIDGE_MOST => match taken {
                    Ok((from, _)) => {
                        open.spawn(async move {
                            let _ = from.set_nodelay(true);
                            match connect(gateway.0, to).await {
                                Ok(there) => splice(from, there, Quiet { open: Some(BRIDGE_IDLE), half: BRIDGE_IDLE }).await,
                                Err(err) => eprintln!("pill-vm-guest: the machine's egress port {to}: {err}"),
                            }
                        });
                    }
                    // Out of descriptors, say: not a loop that spins.
                    Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                },
            }
        }
        stop_listening(listener);
        open.shutdown().await;
    }

    /// Ends it: nothing listens and nothing is carried once this returns.
    pub async fn close(self) {
        let Self { stop, task, .. } = self;
        drop(stop);
        let _ = task.await;
    }
}

/// Answers a connection whose first frame was `wire::TCP_CONNECT`, with
/// `body`: joins it to the guest's own `127.0.0.1`, or says why not.
pub(crate) async fn tunnel<S>(mut stream: S, body: &[u8], tunnels: &Tunnels) -> std::io::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    // Held until the tunnel ends.
    let mut place = None;
    let joined = async {
        let wire::TcpConnect { port } = serde_json::from_slice(body).map_err(|err| format!("the TCP connection asked for: {err}"))?;
        if port == 0 {
            return Err("port 0 is no port to connect to".to_owned());
        }
        place = Some(tunnels.0.clone().try_acquire_owned().map_err(|_| format!("{TUNNELS_MOST} TCP connections into the VM are open already"))?);
        connect(Ipv4Addr::LOCALHOST, port).await.map_err(|err| format!("127.0.0.1:{port} in the VM: {err}"))
    }
    .await;
    match joined {
        Ok(server) => {
            write_frame(&mut stream, wire::TCP_CONNECTED, &[]).await?;
            splice(stream, server, Quiet { open: None, half: TUNNEL_LINGER }).await;
            Ok(())
        }
        Err(why) => {
            write_frame(&mut stream, exec::ERROR, why.as_bytes()).await?;
            stream.shutdown().await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Runner, read_frame, serve};
    use tokio::io::DuplexStream;

    const SOON: Duration = Duration::from_secs(10);

    async fn soon<T>(what: &str, f: impl Future<Output = T>) -> T {
        tokio::time::timeout(SOON, f).await.unwrap_or_else(|_| panic!("not in time: {what}"))
    }

    async fn listener() -> (TcpListener, u16) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = l.local_addr().unwrap().port();
        (l, port)
    }

    /// The machine's egress proxy, as far as a bridge sees it: it greets each
    /// connection with its number and sends back what it is sent.
    async fn machine() -> u16 {
        let (l, port) = listener().await;
        tokio::spawn(async move {
            let mut n = 0;
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    s.write_all(format!("machine {n}\n").as_bytes()).await?;
                    let (mut r, mut w) = s.split();
                    tokio::io::copy(&mut r, &mut w).await
                });
                n += 1;
            }
        });
        port
    }

    fn runner() -> Runner {
        Runner { gateway: Gateway::here(), ..Runner::default() }
    }

    async fn start(via: &wire::LaunchVia, runner: Runner) -> DuplexStream {
        let (mut ours, theirs) = tokio::io::duplex(1 << 16);
        tokio::spawn(serve(theirs, runner));
        write_frame(&mut ours, exec::REQUEST, &serde_json::to_vec(via).unwrap()).await.unwrap();
        ours
    }

    fn asks(script: &str, port: u16, harness: bool) -> wire::LaunchVia {
        let env = [
            ("GATEWAY_URL".to_owned(), format!("http://127.0.0.1:{}/gemini", wire::LOOPBACK_PORT_TOKEN)),
            (wire::LOOPBACK_PORT_VAR.to_owned(), "1".to_owned()),
        ];
        let request = exec::Request { argv: vec!["/bin/sh".into(), "-c".into(), script.into()], env: env.into(), ..Default::default() };
        wire::LaunchVia { launch: wire::Launch { request, pty: None, harness }, loopback_egress: Some(wire::LoopbackEgress { port }), run: None }
    }

    async fn next(s: &mut DuplexStream) -> (u8, Vec<u8>) {
        soon("a frame", read_frame(s)).await.unwrap().expect("a frame, not the end")
    }

    async fn ready(s: &mut DuplexStream) -> u16 {
        let (kind, body) = next(s).await;
        assert_eq!(kind, wire::EGRESS_READY, "before anything else: {}", String::from_utf8_lossy(&body));
        serde_json::from_slice::<wire::EgressReady>(&body).unwrap().port
    }

    /// A line, a byte at a time: nothing past it is taken.
    async fn line(s: &mut (impl AsyncRead + Unpin)) -> String {
        let mut got = Vec::new();
        while !got.ends_with(b"\n") {
            got.push(soon("a line", s.read_u8()).await.unwrap());
        }
        String::from_utf8(got).unwrap()
    }

    #[tokio::test]
    async fn a_command_gets_its_bridges_port_and_the_bridge_carries_both_ways_until_it_exits() {
        for harness in [true, false] {
            let to = machine().await;
            let mut s = start(&asks(&format!("echo $GATEWAY_URL ${}; read go", wire::LOOPBACK_PORT_VAR), to, harness), runner()).await;
            let port = ready(&mut s).await;
            assert!(port != 0 && port != to);
            if harness {
                assert_eq!(next(&mut s).await.0, wire::STARTED);
            }
            assert_eq!(next(&mut s).await, (exec::STDOUT, format!("http://127.0.0.1:{port}/gemini {port}\n").into_bytes()));

            // Two at once, each its own connection to the machine.
            let mut one = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
            assert_eq!(line(&mut one).await, "machine 0\n");
            let mut two = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
            assert_eq!(line(&mut two).await, "machine 1\n");
            one.write_all(b"from one\n").await.unwrap();
            two.write_all(b"from two\n").await.unwrap();
            assert_eq!((line(&mut one).await, line(&mut two).await), ("from one\n".into(), "from two\n".into()));
            // One that is done sending still gets its answer, then the end.
            two.write_all(b"last\n").await.unwrap();
            two.shutdown().await.unwrap();
            let mut rest = Vec::new();
            soon("the answer after a half close", two.read_to_end(&mut rest)).await.unwrap();
            assert_eq!(rest, b"last\n");

            // The exit is told only once the bridge is gone.
            write_frame(&mut s, exec::STDIN, b"go\n").await.unwrap();
            assert_eq!(next(&mut s).await.0, exec::EXIT);
            assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err(), "it listens after the exit");
            let left = soon("what it carried ends", one.read(&mut [0; 8])).await;
            assert!(matches!(left, Ok(0) | Err(_)), "it carried on after the exit: {left:?}");
        }
    }

    #[tokio::test]
    async fn a_caller_that_goes_away_takes_the_bridge_with_it() {
        let mut s = start(&asks("sleep 60", machine().await, true), runner()).await;
        let port = ready(&mut s).await;
        assert_eq!(next(&mut s).await.0, wire::STARTED);
        let mut held = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        assert_eq!(line(&mut held).await, "machine 0\n");
        drop(s);
        let left = soon("the bridge ends", held.read(&mut [0; 8])).await;
        assert!(matches!(left, Ok(0) | Err(_)), "{left:?}");
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err());
    }

    #[tokio::test]
    async fn each_command_has_a_bridge_of_its_own_and_one_that_asked_for_none_has_none() {
        let mut a = start(&asks("read go", machine().await, true), runner()).await;
        let mut b = start(&asks("read go", machine().await, true), runner()).await;
        let (port_a, port_b) = (ready(&mut a).await, ready(&mut b).await);
        assert_ne!(port_a, port_b);
        assert_eq!((next(&mut a).await.0, next(&mut b).await.0), (wire::STARTED, wire::STARTED));
        write_frame(&mut a, exec::STDIN, b"go\n").await.unwrap();
        assert_eq!(next(&mut a).await.0, exec::EXIT);
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port_a)).await.is_err());
        assert_eq!(line(&mut TcpStream::connect((Ipv4Addr::LOCALHOST, port_b)).await.unwrap()).await, "machine 0\n", "the other's still stands");

        // Not asked for: no frame of it, and nothing in the environment is touched.
        let mut none = asks("echo $GATEWAY_URL", 1, true);
        none.loopback_egress = None;
        let mut s = start(&none, runner()).await;
        assert_eq!(next(&mut s).await.0, wire::STARTED);
        assert_eq!(next(&mut s).await, (exec::STDOUT, b"http://127.0.0.1:{{PILL_LOOPBACK_PORT}}/gemini\n".to_vec()));
    }

    #[tokio::test]
    async fn a_bridge_to_port_0_is_refused_with_nothing_run() {
        let ran = std::env::temp_dir().join(format!("pill-guest-port0-{}", std::process::id()));
        let mut s = start(&asks(&format!("touch {}", ran.display()), 0, true), runner()).await;
        let (kind, why) = next(&mut s).await;
        assert_eq!(kind, exec::ERROR);
        assert!(String::from_utf8_lossy(&why).contains("port 0"), "{}", String::from_utf8_lossy(&why));
        assert_eq!(soon("the end", read_frame(&mut s)).await.unwrap(), None);
        assert!(!ran.exists());
    }

    #[test]
    fn a_bridge_leads_to_the_machine_and_nowhere_else() {
        assert_eq!(Runner::default().gateway.0, Ipv4Addr::new(192, 168, 127, 1));
        // What a request cannot say: there is no field for an address.
        let asked: wire::LoopbackEgress = serde_json::from_str(r#"{"port":7422,"host":"10.0.0.1","gateway":"10.0.0.1"}"#).unwrap();
        assert_eq!(asked, wire::LoopbackEgress { port: 7422 });
    }

    /// A command that starts as another's bridge closes has a copy of its
    /// listener until its exec: the port is closed all the same.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_bridge_closed_listens_no_more_though_a_starting_command_holds_a_copy() {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let copy = std::os::fd::AsFd::as_fd(&listener).try_clone_to_owned().unwrap();
        let (stop, stopped) = oneshot::channel();
        let bridge = Bridge { port, stop, task: tokio::spawn(Bridge::serve(listener, Gateway::here(), machine().await, stopped)) };
        assert_eq!(line(&mut TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap()).await, "machine 0\n");
        soon("it closes", bridge.close()).await;
        assert_eq!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap_err().kind(), std::io::ErrorKind::ConnectionRefused);
        drop(copy);
    }

    #[tokio::test]
    async fn a_bridge_takes_no_more_than_its_most_at_once_and_the_next_waits_its_turn() {
        let bridge = Bridge::open(wire::LoopbackEgress { port: machine().await }, Gateway::here()).await.unwrap();
        let mut held = Vec::new();
        for _ in 0..BRIDGE_MOST {
            let mut c = TcpStream::connect((Ipv4Addr::LOCALHOST, bridge.port)).await.unwrap();
            line(&mut c).await;
            held.push(c);
        }
        let mut over = TcpStream::connect((Ipv4Addr::LOCALHOST, bridge.port)).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(300), over.read_u8()).await.is_err(), "carried over the most");
        held.pop();
        assert_eq!(line(&mut over).await, format!("machine {BRIDGE_MOST}\n"));
        soon("it closes with all of them open", bridge.close()).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_carries_nothing_for_too_long_ends_and_one_that_does_goes_on() {
        let (a, mut near) = tokio::io::duplex(64);
        let (b, mut far) = tokio::io::duplex(64);
        let quiet = Quiet { open: Some(Duration::from_secs(60)), half: Duration::from_secs(5) };
        let started = Instant::now();
        let spliced = tokio::spawn(splice(a, b, quiet));
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_secs(50)).await;
            near.write_all(b"x").await.unwrap();
            assert_eq!(far.read_u8().await.unwrap(), b'x');
        }
        spliced.await.unwrap();
        assert_eq!(started.elapsed().as_secs(), 5 * 50 + 60);
        assert_eq!(far.read(&mut [0; 1]).await.unwrap(), 0, "both ends are closed");
    }

    async fn agent(tunnels: &Tunnels) -> (DuplexStream, JoinHandle<anyhow::Result<()>>) {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        (ours, tokio::spawn(serve(theirs, Runner { tunnels: tunnels.clone(), ..Runner::default() })))
    }

    #[tokio::test]
    async fn a_tunnel_streams_events_as_they_come_and_ends_with_the_nodes_end() {
        let (l, port) = listener().await;
        // An HTTP server with an event stream, each event sent only once the
        // one before it was seen: one held back anywhere would stop it.
        let (seen, mut sees) = tokio::sync::mpsc::channel::<()>(1);
        let server = tokio::spawn(async move {
            let (mut s, from) = l.accept().await.unwrap();
            assert_eq!(from.ip(), Ipv4Addr::LOCALHOST);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                head.push(s.read_u8().await.unwrap() as char);
            }
            assert!(head.starts_with("GET /event HTTP/1.1\r\n"), "{head}");
            s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n").await.unwrap();
            for n in 0..20 {
                s.write_all(format!("data: {n}\n").as_bytes()).await.unwrap();
                sees.recv().await.unwrap();
            }
            // The node's end reaches it.
            assert_eq!(s.read(&mut [0; 8]).await.unwrap(), 0);
        });
        let (mut ours, served) = agent(&Tunnels::default()).await;
        soon("connected", wire::tcp_connect(&mut ours, port)).await.unwrap();
        ours.write_all(b"GET /event HTTP/1.1\r\nhost: x\r\n\r\n").await.unwrap();
        while line(&mut ours).await != "\r\n" {}
        for n in 0..20 {
            assert_eq!(line(&mut ours).await, format!("data: {n}\n"));
            seen.send(()).await.unwrap();
        }
        drop(ours);
        soon("the server sees the end", server).await.unwrap();
        soon("the agent lets go", served).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_tunnel_carries_more_than_any_buffer_both_ways_at_once() {
        let (l, port) = listener().await;
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let (mut r, mut w) = s.split();
            tokio::io::copy(&mut r, &mut w).await.unwrap();
        });
        let (mut ours, served) = agent(&Tunnels::default()).await;
        wire::tcp_connect(&mut ours, port).await.unwrap();
        // Bytes that would be frames, were any still read as one.
        let sent: Vec<u8> = (0..4u32 << 20).map(|n| (n % 251) as u8).collect();
        let (mut rx, mut tx) = tokio::io::split(ours);
        let all = sent.clone();
        let writer = tokio::spawn(async move {
            tx.write_all(&all).await.unwrap();
            tx.shutdown().await.unwrap();
        });
        let mut got = Vec::new();
        soon("all of it back, then the end", rx.read_to_end(&mut got)).await.unwrap();
        assert!(got == sent, "{} bytes of {}", got.len(), sent.len());
        writer.await.unwrap();
        soon("the agent lets go", served).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_tunnel_to_port_0_or_to_nothing_or_ill_asked_says_why_and_ends() {
        // The port a held connection was made from: nothing ever listened
        // there, so one more is refused. One only bound refuses on Linux, but
        // macOS says nothing to a dial there. Both ends are held until the
        // last dial is done, so no other test is given the port. Bound by
        // hand: the system may give a port it picks by itself to another
        // connection too.
        let (peer, peer_port) = listener().await;
        let held = tokio::net::TcpSocket::new_v4().unwrap();
        held.bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
        let held = soon("the held connection", held.connect((Ipv4Addr::LOCALHOST, peer_port).into())).await.unwrap();
        let closed = held.local_addr().unwrap().port();
        for (ask, why) in [
            (r#"{"port":0}"#.to_owned(), "port 0"),
            (format!(r#"{{"port":{closed}}}"#), "refused"),
            (r#"{"port":70000}"#.to_owned(), "the TCP connection asked for"),
            ("not json".to_owned(), "the TCP connection asked for"),
        ] {
            let (mut ours, served) = agent(&Tunnels::default()).await;
            write_frame(&mut ours, wire::TCP_CONNECT, ask.as_bytes()).await.unwrap();
            let (kind, body) = next(&mut ours).await;
            let said = String::from_utf8_lossy(&body);
            assert_eq!(kind, exec::ERROR, "{ask}: {said}");
            assert!(said.contains(why), "{ask}: {said}");
            assert_eq!(soon("the end", read_frame(&mut ours)).await.unwrap(), None);
            soon("the agent lets go", served).await.unwrap().unwrap();
        }
        drop((held, peer));
    }

    #[tokio::test]
    async fn tunnels_over_the_most_are_refused_and_an_ended_one_gives_its_place_back() {
        let (l, port) = listener().await;
        let server = tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                held.push(l.accept().await.unwrap());
            }
        });
        let tunnels = Tunnels::default();
        let mut open = Vec::new();
        for _ in 0..TUNNELS_MOST {
            let (mut ours, served) = agent(&tunnels).await;
            wire::tcp_connect(&mut ours, port).await.unwrap();
            open.push((ours, served));
        }
        let (mut ours, _) = agent(&tunnels).await;
        let why = wire::tcp_connect(&mut ours, port).await.unwrap_err().to_string();
        assert!(why.contains("open already"), "{why}");
        // A refused ask took no place, and one that ends gives its own back
        // (its server's end comes with the server's own here).
        server.abort();
        let _ = server.await;
        let (l, port) = listener().await;
        let (ours, served) = open.pop().unwrap();
        drop(ours);
        soon("the agent lets go", served).await.unwrap().unwrap();
        let (mut ours, _) = agent(&tunnels).await;
        wire::tcp_connect(&mut ours, port).await.unwrap();
        drop(l);
    }
}
