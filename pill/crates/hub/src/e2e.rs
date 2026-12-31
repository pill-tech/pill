//! Screens reaching the hub straight, end to end encrypted (`docs/places.md`,
//! "The local network").
//!
//! On the clients' address, a WebSocket upgrade to exactly [`PATH`] is not
//! the feed's: it is a stream a screen opened straight to the hub, which
//! runs the pill.link end-to-end handshake (`vendor/pill-link/docs/protocol.md`,
//! "End-to-end encryption") with the hub's Ed25519 key, the same key the
//! relay proves, kept sealed in `keys.db`. The screen checks that key
//! against the one it pinned from a welcome over a way it already trusted,
//! before it sends anything of its own. Then the stream is the feed's, as
//! a stream through the relay is ([`crate::relay::bridge`]).
//!
//! So a screen on the local network never sends its token in the clear,
//! and a host on the network posing as the hub cannot answer the hello.
//!
//! As through the relay, a stream that proves nothing is closed: it has
//! [`crate::relay::UNAUTH_TUNNEL_TIMEOUT`] (`PILL_HUB_RELAY_UNAUTH_MS`) in
//! all to upgrade, finish the handshake and send its first frame, and at most
//! [`crate::relay::UNAUTH_TUNNEL_LIMIT`] (`PILL_HUB_RELAY_UNAUTH_LIMIT`)
//! streams from elsewhere may be proving themselves at once, a quarter of them
//! from one address, and as many again from this machine. They are counted as
//! every connection not known yet is ([`crate::knocks`]): with no slot free,
//! one that has had its [`crate::knocks::GRACE`] gives its own to the newcomer
//! and loses its socket, however far it got; while none has, one of an address
//! with more slots than the newcomer's does; and where there is none of those
//! either, the newcomer is turned away before the upgrade (503). A stream is as
//! soon put out when its place among all the screens not signed in is given
//! away. One the feed knows (a device by its hello, a pairing screen by its
//! link) or serves as a secret form, of which it takes few at once, holds no
//! slot from then on, welcomed or not, and is never put out. Nor is a cloud
//! sandbox screen's VNC, known by its ticket ([`crate::screen_vnc`]). One
//! refused is waited for a moment as it leaves, so it hears why, with at most
//! [`crate::relay::LEAVING_LIMIT`] others. A hub demoted by a move takes none.

use std::net::IpAddr;
use std::sync::{Arc, Weak};
use std::time::Duration;

use pill_link_client::{accept_direct, DirectOptions, HubIdentity};
use pill_sync::DirectLine;
use tokio::net::TcpStream;
use tokio::sync::{watch, Semaphore};

use crate::knocks::{Knocks, Place, Room, Turn};
use crate::relay::{handshake_then_bridge, Asked, Bridging, Counts, Limits, LEAVING_LIMIT};

/// The path a screen opens a direct end-to-end stream on, exactly.
pub const PATH: &str = "/e2e";

/// The slots of `limit` streams: one address elsewhere has a quarter of them
/// at most (one at least), and this machine, where a proxy is every screen
/// behind it, has as many of its own.
fn room(limit: usize) -> Room {
    let limit = limit.max(1);
    Room { each: limit.div_ceil(4), elsewhere: limit, here: limit }
}

/// What the feed lets go of once it knows a stream's screen: its slot here,
/// and its place among all those not signed in. Not only as it is welcomed: a
/// pairing screen and a secret form never are, and may wait minutes for a
/// person. The feed asks before it welcomes, so a slot already gone is a stream
/// that ended, or was put out: it is not let in.
struct Proving {
    place: Place,
    slot: Weak<Place>,
}

impl pill_sync::Held for Proving {
    fn let_in(self: Box<Self>) -> bool {
        self.slot.upgrade().is_some_and(|slot| slot.release()) && self.place.let_in()
    }
}

/// The hub's end of direct end-to-end streams.
pub struct Direct {
    identity: Arc<HubIdentity>,
    slots: Knocks,
    /// Places for refused screens waited for as they leave.
    leaving: Arc<Semaphore>,
    unauth: Duration,
    limits: Limits,
    counts: Arc<Counts>,
    demoted: watch::Receiver<bool>,
}

impl Direct {
    /// With the hub's Ed25519 key; `unauth` and `unauth_limit` as the
    /// relay's streams have them. `demoted` turning true stops it taking
    /// streams.
    pub fn new(identity: Arc<HubIdentity>, unauth: Duration, unauth_limit: usize, demoted: watch::Receiver<bool>) -> Arc<Direct> {
        Arc::new(Direct { identity, slots: Knocks::new("screens proving themselves on /e2e", room(unauth_limit)), leaving: Arc::new(Semaphore::new(LEAVING_LIMIT)), unauth, limits: Limits::default(), counts: Arc::new(Counts::default()), demoted })
    }

    /// The hub's Ed25519 key, as a welcome names it (43 characters of
    /// base64url).
    pub fn key(&self) -> String {
        self.identity.hub_key().to_string()
    }

    /// Takes one connection whose head (still unread) asked to upgrade to
    /// [`PATH`] from `peer`: the handshake, then the feed, or a screen's VNC,
    /// whichever it asked for, through `serve`, which is given what either
    /// holds until it knows the screen. `place` is its place among the screens
    /// not signed in yet, kept for `turn`.
    pub async fn serve(self: Arc<Self>, mut stream: TcpStream, peer: IpAddr, (place, mut turn): (Place, Turn), serve: impl FnOnce(DirectLine, Asked, Box<dyn pill_sync::Held>)) {
        if *self.demoted.borrow() {
            let _ = crate::front::take_head(&mut stream).await;
            return crate::front::respond(&mut stream, 404, "text/plain", &[], b"", false).await;
        }
        let Some((slot, mut slot_turn)) = self.slots.enter(peer) else {
            let _ = crate::front::take_head(&mut stream).await;
            return crate::front::respond(&mut stream, 503, "text/plain", &[("retry-after", "1")], b"too many screens connecting: try again shortly", false).await;
        };
        // The upgrade, the handshake and the first frame, all by one
        // deadline from now, as the slot was just taken; nothing larger
        // than one sealed frame is taken.
        // The inner `handshake_timeout` starts later, so this deadline is
        // the one that fires: a device that never says hello gets a bare
        // close rather than `accept_direct`'s 4008.
        let deadline = crate::relay::deadline_after(self.unauth);
        let options = DirectOptions { handshake_timeout: self.unauth, max_message: self.limits.before };
        let slot = Arc::new(slot);
        let held = Box::new(Proving { place, slot: Arc::downgrade(&slot) });
        let over = Box::pin(async move {
            tokio::select! {
                () = turn.is_over() => {}
                () = slot_turn.is_over() => {}
            }
        });
        let bridging = Bridging { deadline, limits: self.limits, slot: Some(Box::new(slot)), over, counts: self.counts.clone(), leaving: self.leaving.clone(), socket: true };
        handshake_then_bridge(accept_direct(stream, &self.identity, options), move |line, asked| serve(line, asked, held), bridging).await;
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use pill_link_client::{connect_device_url, DeviceOptions, SecureStream};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    use super::*;
    use crate::knocks::{Clock, GRACE, SCREENS};
    use crate::relay::{UNAUTH_TUNNEL_LIMIT, UNAUTH_TUNNEL_TIMEOUT};

    /// Long enough for anything that is due at once, and well short of what a
    /// stream has to prove itself or a close to be taken.
    const SOON: Duration = Duration::from_secs(2);
    const UPGRADE: &[u8] = b"GET /e2e HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";

    type Served = (DirectLine, Box<dyn pill_sync::Held>);

    /// The direct streams of a hub, each taken as if from an address the test
    /// names. A place grows old only as the test lets time pass on `clock`.
    struct Taking {
        direct: Arc<Direct>,
        screens: Knocks,
        clock: Clock,
        listener: TcpListener,
        url: String,
        serve: mpsc::UnboundedSender<Served>,
        served: mpsc::UnboundedReceiver<Served>,
    }

    impl Taking {
        async fn new(limit: usize, screens: Room) -> Taking {
            let (_, demoted) = watch::channel(false);
            let clock = Clock::stopped();
            let mut direct = Direct::new(Arc::new(HubIdentity::generate()), UNAUTH_TUNNEL_TIMEOUT, limit, demoted);
            let own = Arc::get_mut(&mut direct).expect("not shared yet");
            own.slots = own.slots.clone().on(&clock);
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("ws://{}{PATH}", listener.local_addr().unwrap());
            let (serve, served) = mpsc::unbounded_channel();
            Taking { direct, screens: Knocks::new("tests", screens).on(&clock), clock, listener, url, serve, served }
        }

        /// Takes the connection being dialed as one from `from`.
        async fn take(&self, from: IpAddr) {
            let (stream, _) = self.listener.accept().await.unwrap();
            let knock = self.screens.enter(from).expect("a place among the screens");
            let serve = self.serve.clone();
            tokio::spawn(self.direct.clone().serve(stream, from, knock, move |line, _, held| drop(serve.send((line, held)))));
        }

        /// A connection that asks to upgrade and says nothing after, and what
        /// it was answered.
        async fn silent(&self, from: IpAddr) -> (TcpStream, String) {
            let dial = async {
                let mut stream = TcpStream::connect(self.listener.local_addr().unwrap()).await.unwrap();
                stream.write_all(UPGRADE).await.unwrap();
                stream
            };
            let (mut stream, ()) = tokio::join!(dial, self.take(from));
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(tokio::time::timeout(SOON, stream.read_u8()).await.expect("answered").unwrap());
            }
            let status = String::from_utf8_lossy(&head).split(' ').nth(1).unwrap_or_default().to_owned();
            (stream, status)
        }

        /// A screen that knows the hub's key and finishes the handshake.
        async fn screen(&self, from: IpAddr) -> Result<SecureStream, String> {
            let key = self.direct.identity.hub_key();
            let (screen, ()) = tokio::join!(connect_device_url(&self.url, &key, DeviceOptions { handshake_timeout: SOON, ..DeviceOptions::default() }), self.take(from));
            screen.map_err(|err| err.to_string())
        }

        /// One that says its first frame too, which the feed has yet to check.
        async fn said(&mut self, from: IpAddr) -> (SecureStream, Served) {
            let mut screen = self.screen(from).await.unwrap();
            screen.send(b"hello").await.unwrap();
            let mut served = tokio::time::timeout(SOON, self.served.recv()).await.expect("the feed has it").unwrap();
            assert_eq!(served.0.recv().await.as_deref(), Some(&b"hello"[..]));
            (screen, served)
        }
    }

    fn from(n: u8) -> IpAddr {
        Ipv4Addr::new(192, 0, 2, n).into()
    }

    async fn is_cut(stream: &mut TcpStream) -> bool {
        tokio::time::timeout(SOON, stream.read_to_end(&mut Vec::new())).await.is_ok()
    }

    async fn is_over(screen: &mut SecureStream) -> bool {
        matches!(tokio::time::timeout(SOON, screen.recv()).await, Ok(Ok(None) | Err(_)))
    }

    /// Streams that say nothing, as many as one address may have, keep nobody
    /// at another out, nor a proxy on this machine.
    #[tokio::test]
    async fn one_address_never_has_every_slot() {
        let hub = Taking::new(UNAUTH_TUNNEL_LIMIT, SCREENS).await;
        let mut silent = Vec::new();
        for n in 0..UNAUTH_TUNNEL_LIMIT {
            let (stream, status) = hub.silent(from(1)).await;
            assert_eq!(status, if n < UNAUTH_TUNNEL_LIMIT / 4 { "101" } else { "503" }, "its stream {n}");
            silent.push(stream);
        }
        hub.screen(from(2)).await.expect("another address has room at once");
        hub.screen(Ipv4Addr::LOCALHOST.into()).await.expect("and so has this machine");
    }

    /// One in each room, as a stream has them: what the feed holds, the slot as
    /// the bridge owns it, and how long each may be kept.
    fn proving(slots: &Knocks, screens: &Knocks) -> (Box<Proving>, Arc<Place>, [Turn; 2]) {
        let ((slot, slot_turn), (place, turn)) = (slots.enter(from(1)).unwrap(), screens.enter(from(1)).unwrap());
        let slot = Arc::new(slot);
        (Box::new(Proving { place, slot: Arc::downgrade(&slot) }), slot, [slot_turn, turn])
    }

    fn one_each(clock: &Clock) -> [Knocks; 2] {
        [(); 2].map(|()| Knocks::new("tests", Room { each: 1, elsewhere: 1, here: 1 }).on(clock))
    }

    /// Put out of either room, or both, with its bridge still there: the feed
    /// is told no.
    #[tokio::test]
    async fn one_put_out_of_either_room_is_not_let_in() {
        for (slot_out, place_out) in [(true, false), (false, true), (true, true), (false, false)] {
            let clock = Clock::stopped();
            let [slots, screens] = one_each(&clock);
            let (held, slot, _turns) = proving(&slots, &screens);
            clock.pass(GRACE);
            let _slot_taken = slot_out.then(|| slots.enter(from(2)).expect("the slot is given away"));
            let _place_taken = place_out.then(|| screens.enter(from(2)).expect("the place is given away"));
            assert_eq!(pill_sync::Held::let_in(held), !slot_out && !place_out, "slot given away: {slot_out}, place: {place_out}");
            drop(slot);
        }
    }

    /// Let in, it holds neither from that moment, whoever still owns the slot,
    /// and is put out of neither.
    #[tokio::test]
    async fn one_let_in_holds_nothing_and_is_never_put_out() {
        let [slots, screens] = one_each(&Clock::stopped());
        let (held, slot, turns) = proving(&slots, &screens);
        assert!(slots.enter(from(1)).is_none() && screens.enter(from(1)).is_none(), "it holds both, in its grace");
        assert!(pill_sync::Held::let_in(held));
        let _next = (slots.enter(from(1)).expect("its slot is free"), screens.enter(from(1)).expect("and its place"));
        for mut turn in turns {
            assert!(tokio::time::timeout(Duration::from_millis(20), turn.is_over()).await.is_err());
        }
        drop(slot);
        assert!(slots.enter(from(1)).is_none(), "the bridge's end lets go of nobody else's");
    }

    /// A pairing screen and a secret form are never welcomed, and may wait
    /// minutes for a person: let in, they keep no other screen out, their own
    /// address's neither.
    #[tokio::test]
    async fn one_let_in_and_never_welcomed_gives_its_slot_back_at_once() {
        let mut hub = Taking::new(4, SCREENS).await;
        let (mut waiting, (mut line, held)) = hub.said(from(1)).await;
        assert_eq!(hub.silent(from(1)).await.1, "503", "its address has the one slot");
        assert!(held.let_in());
        let (_next, status) = hub.silent(from(1)).await;
        assert_eq!(status, "101", "free at once, well within any grace");
        line.send(&b"waiting"[..]).await.unwrap();
        assert_eq!(tokio::time::timeout(SOON, waiting.recv()).await.unwrap().unwrap().as_deref(), Some(&b"waiting"[..]), "its stream goes on");
        waiting.send(b"a secret").await.unwrap();
        assert_eq!(tokio::time::timeout(SOON, line.recv()).await.unwrap().as_deref(), Some(&b"a secret"[..]), "both ways");
    }

    /// Every slot taken, from as many addresses as it takes: past their grace
    /// they give way to a newcomer, at whatever stage they went quiet, and lose
    /// their sockets at once. One the feed knows is not among them.
    #[tokio::test]
    async fn with_no_slot_free_the_stale_give_way_at_every_stage_but_never_one_known() {
        let mut hub = Taking::new(4, SCREENS).await;
        let (mut known, (mut known_line, held)) = hub.said(from(1)).await;
        assert!(held.let_in());
        let (mut upgraded, status) = hub.silent(from(1)).await;
        assert_eq!(status, "101");
        let mut shaken = hub.screen(from(2)).await.unwrap();
        let (mut said, (mut line, held)) = hub.said(from(3)).await;
        let (mut last, status) = hub.silent(from(4)).await;
        assert_eq!(status, "101");
        assert_eq!(hub.silent(from(5)).await.1, "503", "each has its grace");

        hub.clock.pass(GRACE);
        let first = hub.screen(from(5)).await.expect("the oldest gives way");
        assert!(is_cut(&mut upgraded).await, "one that never said hello");
        let second = hub.screen(from(6)).await.expect("and the next");
        assert!(is_over(&mut shaken).await, "one that never sent its first frame");
        let third = hub.screen(from(7)).await.expect("and the next");
        assert!(is_over(&mut said).await, "one the feed had not checked yet");
        assert!(tokio::time::timeout(SOON, line.recv()).await.expect("the feed's line ends too").is_none());
        assert!(!held.let_in(), "put out, it is not let in");

        let fourth = hub.screen(from(8)).await.expect("and the last");
        assert!(is_cut(&mut last).await);
        assert_eq!(hub.silent(from(9)).await.1, "503", "every one left has its grace, and the one known is not put out for it");
        known_line.send(&b"well"[..]).await.unwrap();
        assert_eq!(tokio::time::timeout(SOON, known.recv()).await.unwrap().unwrap().as_deref(), Some(&b"well"[..]), "and goes on");
        drop((first, second, third, fourth));
    }

    /// Four addresses that dial again and again have every slot, none of them
    /// old: a screen from another gets one all the same, and signs in; one of
    /// theirs loses its socket for it.
    #[tokio::test]
    async fn a_few_addresses_with_every_slot_young_keep_no_other_screen_out() {
        let mut hub = Taking::new(UNAUTH_TUNNEL_LIMIT, SCREENS).await;
        let mut dialed = Vec::new();
        for n in 0..UNAUTH_TUNNEL_LIMIT {
            let (stream, status) = hub.silent(from(1 + (n % 4) as u8)).await;
            assert_eq!(status, "101", "stream {n}");
            dialed.push(stream);
        }
        assert_eq!(hub.silent(from(1)).await.1, "503", "each has as many as one address may");
        let (_screen, (_line, held)) = hub.said(from(5)).await;
        assert!(is_cut(&mut dialed[0]).await, "the first of an address with the most");
        assert_eq!(hub.silent(from(1)).await.1, "503", "which gets none back while its others are young");
        assert!(held.let_in(), "the screen keeps its slot until it is known");
    }

    /// A stream whose place among the screens not signed in is given to another
    /// ends then, at whatever stage, though there are slots to spare.
    #[tokio::test]
    async fn a_stream_put_out_among_the_screens_loses_its_socket_at_every_stage() {
        let mut hub = Taking::new(UNAUTH_TUNNEL_LIMIT, Room { each: 3, elsewhere: 3, here: 3 }).await;
        let (mut upgraded, _) = hub.silent(from(1)).await;
        let mut shaken = hub.screen(from(1)).await.unwrap();
        let (mut said, (_line, held)) = hub.said(from(1)).await;
        hub.clock.pass(GRACE);
        let _taken: Vec<_> = (0..3).map(|_| hub.screens.enter(from(2)).expect("the oldest gives way")).collect();
        assert!(is_cut(&mut upgraded).await, "one that never said hello");
        assert!(is_over(&mut shaken).await, "one that never sent its first frame");
        assert!(is_over(&mut said).await, "one the feed had not checked yet");
        assert!(!held.let_in());
    }
}
