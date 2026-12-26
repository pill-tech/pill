//! A sign-in's return caught on the member's own machine, so nobody pastes
//! an address (feature `oauth_loopback_capture`, hidden).
//!
//! Many OAuth clients send the browser back to a loopback address
//! (`http://127.0.0.1:51180/`, Codex's `http://localhost:1455/auth/callback`):
//! the machine the browser is on, which the hub is often not. Where one
//! starts, of an account ([`crate::oauth`]) or of an integration
//! ([`crate::remote_mcp_oauth`], [`crate::integrations::oauth_pkce`]):
//!
//! 1. [`begin`] sends every machine of the member's own that a person
//!    browses on and that catches (paired by the member who signs in,
//!    [`pill_record::SqliteStore::node_owners`];
//!    [`pill_proto::wire::OAUTH_CAPTURE_FEATURE`]; never a cloud sandbox,
//!    never an Agent-Managed server) one order: the address to listen on
//!    and the `state` its return must name. Nothing else of the sign-in
//!    leaves the hub: no PKCE verifier, no client secret, no token. One
//!    that connects later is given it then ([`node_back`]).
//! 2. Each says how its listener stands ([`heard`]), and one that goes away
//!    listens no longer ([`node_gone`]): the member's devices are told at
//!    once when none can listen, so the paste field shows. A device that
//!    connects (a page loaded again) is told how its member's account
//!    sign-ins stand ([`Captures::greet`]).
//! 3. The first return is taken ([`Captures::catch`]) only from a machine
//!    given that very order, only with its `state` (compared in constant
//!    time), once and in time. Every other listener is called off.
//! 4. It waits with the hub as a return to the hub's own callback does: an
//!    integration's beside its flow ([`RemoteMcpOauthRegistry::stage_callback`]),
//!    an account's here. The member's devices are told `caught`, and the
//!    member's own command finishes the sign-in:
//!    `integration.remote_mcp_oauth_poll` (through each flow's `settle`),
//!    or `account.finish_sign_in` with nothing pasted. Nothing here trades a
//!    code, keeps a token or changes a profile, nor takes a sign-in's lock.
//!    An account's code is with its provider once at a time
//!    ([`Captures::trade`]), pasted or caught, and its finish runs to its
//!    end whatever becomes of the line that sent it
//!    (the feed's `answer_once`).
//!
//! A program's own sign-in that runs on another machine, or in a cloud
//! sandbox (`integration.owner_step_start`), listens on that machine's
//! loopback, which the member's browser is not on. Once its machine says
//! where ([`for_step`]), its return is caught as any other, on the member's
//! machines but that one, and handed to that one alone
//! ([`HubFrame::OauthCaptureDeliver`]), which holds it to what it read
//! itself. One request, once: never a tunnel. That machine says what came of
//! it ([`NodeFrame::OauthCaptureDelivered`]): one its program never had, or
//! refused, ends the sign-in as failed, since the browser was told already
//! that it was received and brings no other. No device is told of it: the
//! sign-in's own poll says how it ends.
//!
//! Kept in memory alone, bounded, never in the record or a log.
//!
//! [`RemoteMcpOauthRegistry::stage_callback`]: crate::remote_mcp_oauth::RemoteMcpOauthRegistry::stage_callback

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pill_proto::client::{FeedFrame, OauthCaptureSaid, OAUTH_CAPTURE_CAUGHT, OAUTH_CAPTURE_NONE, OAUTH_CAPTURE_STARTING, OAUTH_CAPTURE_UNAVAILABLE};
use pill_proto::integrations_exec::OwnerStepCallback;
use pill_proto::wire::{oauth_loopback_of, oauth_state_of, HubFrame, NodeFrame, OauthCaptureCancel, OauthCaptureDeliver, OauthCaptureOrder, OauthCaptureStateFrame, OAUTH_CAPTURE_LISTENING, OAUTH_CAPTURE_PORT_IN_USE, OAUTH_CAPTURE_QUERY_MOST, OAUTH_CAPTURE_TTL_MOST_MS, OAUTH_DELIVERY_NOT_LISTENING, OAUTH_DELIVERY_REFUSED, OAUTH_REDIRECT_PORT_LEAST};
use pill_proto::{Applied, MemberId, NodeId, Output, Rejected};

use crate::integrations::{Lost, OwnerStepRegistry};
use crate::remote_mcp_oauth::same;
use crate::way_in::WayIn;

/// The product feature all of this waits for.
pub const FEATURE: &str = "oauth_loopback_capture";
/// The most returns waited for at once: past it a sign-in is pasted.
const MOST: usize = 64;
/// The least time left worth giving an order for: less, and its listener
/// would close as it opened.
const WORTH: Duration = Duration::from_secs(1);

/// Whose return is waited for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// An account's sign-in, by the account's name.
    Account(String),
    /// An integration's, by its flow id (`rmo_`, `opk_`).
    Flow(String),
    /// A program's own, by its live session (`ostep_`), and the machine it
    /// runs on.
    Step { session: String, node: NodeId },
}

impl Target {
    /// Whether `node` never catches it: the machine whose own program
    /// listens on that very port.
    fn listens_itself(&self, node: &NodeId) -> bool {
        matches!(self, Target::Step { node: runs, .. } if runs == node)
    }
}

/// An order given to a machine.
struct Given {
    /// When it was last given it, by [`Waiting::stamp`].
    at: u64,
    /// What it last said of it.
    said: Option<String>,
}

/// One return waited for.
struct Capture {
    target: Target,
    /// Whose devices are told how it goes.
    members: Vec<MemberId>,
    order: OauthCaptureOrder,
    lapses_at: Instant,
    /// The machines given the order.
    nodes: BTreeMap<NodeId, Given>,
    /// Its machines were looked for: none before then is not none there.
    asked: bool,
    /// It took its one return.
    caught: bool,
    /// An account's return, until its finish takes it. An integration's
    /// waits beside its own flow instead.
    staged: Option<String>,
    /// An account's sign-in went to its provider, with this return or one
    /// pasted: no other is taken.
    spent: bool,
    /// What its members' devices were last told.
    told: Option<&'static str>,
}

impl Capture {
    /// How it stands over every machine asked.
    fn stands(&self) -> &'static str {
        let mut said = self.nodes.values().map(|given| given.said.as_deref());
        if self.caught {
            OAUTH_CAPTURE_CAUGHT
        } else if self.nodes.is_empty() {
            if self.asked { OAUTH_CAPTURE_NONE } else { OAUTH_CAPTURE_STARTING }
        } else if said.clone().any(|state| state == Some(OAUTH_CAPTURE_LISTENING)) {
            OAUTH_CAPTURE_LISTENING
        } else if said.clone().any(|state| state.is_none()) {
            OAUTH_CAPTURE_STARTING
        } else if said.all(|state| state == Some(OAUTH_CAPTURE_PORT_IN_USE)) {
            OAUTH_CAPTURE_PORT_IN_USE
        } else {
            OAUTH_CAPTURE_UNAVAILABLE
        }
    }

    fn said(&self) -> OauthCaptureSaid {
        let (account, flow_id) = match &self.target {
            Target::Account(name) => (Some(name.clone()), None),
            Target::Flow(id) => (None, Some(id.clone())),
            Target::Step { .. } => (None, None),
        };
        OauthCaptureSaid { account, flow_id, state: self.stands().to_owned(), port: Some(self.order.port) }
    }

    /// Whether one of `owners` is whose sign-in it is.
    fn is_of(&self, owners: &[MemberId]) -> bool {
        self.members.iter().any(|member| owners.contains(member))
    }

    /// Whether it is `account`'s sign-in of that `state`.
    fn is_sign_in(&self, account: &str, state: &str) -> bool {
        matches!(&self.target, Target::Account(name) if name == account) && same(self.order.state.as_bytes(), state.as_bytes())
    }

    fn called_off(&self) -> CalledOff {
        CalledOff { id: self.order.id.clone(), nodes: self.nodes.keys().cloned().collect() }
    }
}

/// What the members' devices are told.
struct Told {
    members: Vec<MemberId>,
    said: OauthCaptureSaid,
}

/// An order called off, and the machines that were given it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CalledOff {
    id: String,
    nodes: Vec<NodeId>,
}

/// A return waited for, its machines yet to be given the order.
struct Opened {
    order: OauthCaptureOrder,
    /// What the same target waited for before.
    before: Option<CalledOff>,
}

/// A return taken.
struct Caught {
    target: Target,
    query: String,
    others: CalledOff,
}

/// What is had of a return as an account's sign-in is finished with it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Taken {
    /// It, its query.
    Return(String),
    /// It went to the provider before, or one pasted did in its place.
    Spent,
    /// None of that sign-in's.
    None,
}

/// The returns waited for, by order id.
#[derive(Default)]
struct Waiting {
    captures: HashMap<String, Capture>,
    /// Counts the times orders were given out: what was given before a look
    /// at a machine is told from what was given it since.
    stamp: u64,
}

impl std::ops::Deref for Waiting {
    type Target = HashMap<String, Capture>;

    fn deref(&self) -> &Self::Target {
        &self.captures
    }
}

impl std::ops::DerefMut for Waiting {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.captures
    }
}

/// The sign-ins with their provider now: each its account's name and the
/// `state` it was started with.
type InTrade = Arc<Mutex<HashSet<(String, String)>>>;

/// The returns waited for: in memory alone.
#[derive(Default)]
pub struct Captures {
    waiting: Mutex<Waiting>,
    /// Held as devices are told how one stands, so what they hear last is
    /// how it stands last. Taken before `waiting`, never while it is held.
    telling: Mutex<()>,
    trading: InTrade,
}

/// An account's sign-in with its provider, until this is dropped.
pub(crate) struct Trading {
    trading: InTrade,
    of: (String, String),
}

impl Drop for Trading {
    fn drop(&mut self) {
        self.trading.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.of);
    }
}

impl std::fmt::Debug for Captures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Captures").field("waiting", &self.lock().len()).finish()
    }
}

impl Captures {
    /// Those still in time, the others let go: each machine closes its own
    /// listener when its order's time is up.
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        waiting.retain(|_, capture| now < capture.lapses_at);
        waiting
    }

    fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn telling(&self) -> MutexGuard<'_, ()> {
        self.telling.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for `order`'s return, of no machine yet ([`Self::ask`]): what
    /// the same target waited for before is called off. An error when
    /// [`MOST`] are waited for already.
    fn open(&self, target: Target, members: Vec<MemberId>, order: OauthCaptureOrder) -> Result<Option<CalledOff>, ()> {
        let mut waiting = self.lock();
        let before = waiting.iter().find(|(_, capture)| capture.target == target).map(|(id, _)| id.clone());
        let before = before.and_then(|id| waiting.remove(&id)).map(|capture| capture.called_off());
        if waiting.len() >= MOST {
            return Err(());
        }
        let lapses_at = Instant::now() + Duration::from_millis(order.ttl_ms);
        let capture = Capture { target, members, lapses_at, nodes: BTreeMap::new(), asked: false, caught: false, staged: None, spent: false, told: None, order };
        waiting.insert(capture.order.id.clone(), capture);
        Ok(before)
    }

    /// The machines of `nodes` to send the order `id` to: those not given it
    /// since it was opened ([`Self::again`]). None where it is waited for no
    /// longer.
    fn ask(&self, id: &str, nodes: &[NodeId]) -> Option<Vec<NodeId>> {
        let mut waiting = self.lock();
        waiting.stamp += 1;
        let at = waiting.stamp;
        let capture = waiting.get_mut(id)?;
        capture.asked = true;
        if capture.caught {
            return Some(Vec::new());
        }
        let new: Vec<NodeId> = nodes.iter().filter(|node| !capture.nodes.contains_key(node)).cloned().collect();
        capture.nodes.extend(new.iter().map(|node| (node.clone(), Given { at, said: None })));
        Some(new)
    }

    /// Waits no longer for `target`'s return, caught or not.
    fn close(&self, target: &Target) -> Option<CalledOff> {
        let mut waiting = self.lock();
        let id = waiting.iter().find(|(_, capture)| &capture.target == target).map(|(id, _)| id.clone())?;
        waiting.remove(&id).map(|capture| capture.called_off())
    }

    /// Waits no longer for the return of the order `id` alone: one the same
    /// target waits for since goes on.
    fn close_order(&self, id: &str) -> Option<CalledOff> {
        self.lock().remove(id).map(|capture| capture.called_off())
    }

    /// The orders `node`, a machine of `owners`' that connected (again), is
    /// to listen for: every one of theirs not caught yet, for the time it
    /// has left. One it listens for already it is only asked how it stands,
    /// what it said on the line before this one being no word of it now; one
    /// whose return it caught, that never got here, it gives again.
    fn again(&self, node: &NodeId, owners: &[MemberId]) -> Vec<OauthCaptureOrder> {
        let mut waiting = self.lock();
        waiting.stamp += 1;
        let at = waiting.stamp;
        let now = Instant::now();
        waiting
            .values_mut()
            .filter(|capture| !capture.caught && !capture.spent && capture.is_of(owners) && !capture.target.listens_itself(node) && capture.lapses_at.saturating_duration_since(now) >= WORTH)
            .map(|capture| {
                capture.nodes.insert(node.clone(), Given { at, said: None });
                OauthCaptureOrder { ttl_ms: capture.lapses_at.saturating_duration_since(now).as_millis() as u64, ..capture.order.clone() }
            })
            .collect()
    }

    /// The last time orders were given out, for [`Self::gone`].
    fn stamp(&self) -> u64 {
        self.lock().stamp
    }

    /// `node` listens for none of the orders it was given by `until`
    /// ([`Self::stamp`]), read before it was seen to be away or to catch no
    /// more: one it was given since, connected again meanwhile, it does
    /// listen for. Those orders, to say how they stand without it.
    fn gone(&self, node: &NodeId, until: u64) -> Vec<String> {
        let mut waiting = self.lock();
        let given = |capture: &Capture| !capture.caught && capture.nodes.get(node).is_some_and(|given| given.at <= until);
        waiting
            .iter_mut()
            .filter(|(_, capture)| given(capture))
            .map(|(id, capture)| {
                capture.nodes.remove(node);
                id.clone()
            })
            .collect()
    }

    /// Keeps how `node`'s listener stands. False for an order nobody waits
    /// for any more: its listener is to be called off. One waited for that
    /// `node` is not among the machines of is let be: it was sent before its
    /// line dropped, and `node` is given the order again ([`Self::again`]).
    fn hear(&self, node: &NodeId, said: &OauthCaptureStateFrame) -> bool {
        let mut waiting = self.lock();
        let Some(capture) = waiting.get_mut(&said.id) else { return false };
        if let Some(last) = capture.nodes.get_mut(node) {
            last.said = Some(said.state.clone());
        }
        true
    }

    /// Takes the one return of the order `id` from `node`: only a machine
    /// given that order, in time, once, and only a return that names the
    /// order's `state`, compared in constant time.
    fn catch(&self, node: &NodeId, id: &str, query: &str) -> Option<Caught> {
        if query.len() > OAUTH_CAPTURE_QUERY_MOST {
            return None;
        }
        let state = oauth_state_of(query)?;
        let mut waiting = self.lock();
        let capture = waiting.get_mut(id).filter(|capture| !capture.caught && !capture.spent && capture.nodes.contains_key(node))?;
        if !same(state.as_bytes(), capture.order.state.as_bytes()) {
            return None;
        }
        capture.caught = true;
        if matches!(capture.target, Target::Account(_)) {
            capture.staged = Some(query.to_owned());
        }
        Some(Caught { target: capture.target.clone(), query: query.to_owned(), others: capture.called_off() })
    }

    /// `account`'s sign-in started with `state` goes to its provider, pasted
    /// or caught, until what this gives is dropped. None while it is there
    /// already: a code traded twice may end the sign-in the first trade
    /// made. One started again since has another `state`, and never waits for
    /// the one before it.
    pub(crate) fn trade(&self, account: &str, state: &str) -> Option<Trading> {
        let of = (account.to_owned(), state.to_owned());
        let new = self.trading.lock().unwrap_or_else(PoisonError::into_inner).insert(of.clone());
        new.then(|| Trading { trading: self.trading.clone(), of })
    }

    /// Whether a return of `account`'s sign-in was caught, or its sign-in
    /// went to its provider while one was waited for.
    pub(crate) fn came(&self, account: &str) -> bool {
        self.lock().values().any(|capture| (capture.caught || capture.spent) && matches!(&capture.target, Target::Account(name) if name == account))
    }

    /// The return caught for `account`'s sign-in of that `state` (its
    /// query), once: of two finishes at once, one has it, so its code is
    /// never traded twice.
    pub(crate) fn take(&self, account: &str, state: &str) -> Taken {
        let mut waiting = self.lock();
        let Some(capture) = waiting.values_mut().find(|capture| capture.is_sign_in(account, state)) else { return Taken::None };
        match capture.staged.take() {
            Some(query) => {
                capture.spent = true;
                Taken::Return(query)
            }
            None if capture.spent => Taken::Spent,
            None => Taken::None,
        }
    }

    /// `account`'s sign-in of that `state` was made with a return handed
    /// in: the one caught, or still waited for, is used for nothing.
    pub(crate) fn spend(&self, account: &str, state: &str) {
        if let Some(capture) = self.lock().values_mut().find(|capture| capture.is_sign_in(account, state)) {
            capture.staged = None;
            capture.spent = true;
        }
    }

    /// How the catchers of `target`'s return stand, where `member` waits for
    /// it.
    fn stands(&self, target: &Target, member: &MemberId) -> Option<&'static str> {
        self.lock().values().find(|capture| &capture.target == target && capture.members.contains(member)).map(Capture::stands)
    }

    /// How the order `id` stands, for its members' devices, where that is
    /// not what they were told last. Never of a program's own.
    fn news(&self, id: &str) -> Option<Told> {
        let mut waiting = self.lock();
        let capture = waiting.get_mut(id).filter(|capture| !matches!(capture.target, Target::Step { .. }))?;
        let now = capture.stands();
        if capture.told == Some(now) {
            return None;
        }
        capture.told = Some(now);
        Some(Told { members: capture.members.clone(), said: capture.said() })
    }

    /// How `member`'s account sign-ins stand, `push`ed to a device of theirs
    /// that just connected: what it missed is said nowhere else. An
    /// integration's is read with its poll. One already with its provider is
    /// left out: `caught` is the word to finish it.
    pub(crate) fn greet(&self, member: &MemberId, push: &mut dyn FnMut(&FeedFrame)) {
        let _telling = self.telling();
        let standing: Vec<OauthCaptureSaid> = self.lock().values().filter(|capture| !capture.spent && matches!(capture.target, Target::Account(_)) && capture.members.contains(member)).map(Capture::said).collect();
        for said in standing {
            push(&FeedFrame::OauthCapture(said));
        }
    }
}

/// The loopback port a caller says it listens on itself (`redirect_port`).
pub(crate) fn client_port(port: Option<u16>) -> Result<Option<u16>, Rejected> {
    match port {
        Some(port) if port < OAUTH_REDIRECT_PORT_LEAST => Err(Rejected::invalid(format!("`redirect_port` is a loopback port from {OAUTH_REDIRECT_PORT_LEAST} to 65535"))),
        port => Ok(port),
    }
}

/// [`client_port`], from a command's arguments.
pub(crate) fn client_port_arg(args: &serde_json::Value) -> Result<Option<u16>, Rejected> {
    match args.get("redirect_port") {
        None | Some(serde_json::Value::Null) => Ok(None),
        // A number that is no port at all is refused as one too low is.
        Some(value) => client_port(Some(value.as_u64().and_then(|port| u16::try_from(port).ok()).unwrap_or(0))),
    }
}

/// The address a browser comes back to on a caller's own port.
pub(crate) fn client_redirect(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

/// Whether a caller that listens on `port` itself is who a browser sent to
/// `redirect_uri` comes back to: on a port it asked for, or on the one the
/// provider's own address names (Codex's 1455), which a machine's catcher
/// would only take from it.
pub(crate) fn caller_listens(redirect_uri: &str, port: Option<u16>) -> bool {
    port.is_some_and(|port| oauth_loopback_of(redirect_uri).is_some_and(|(_, at, _)| at == port))
}

fn send(way: &WayIn, node: &NodeId, frame: &HubFrame) {
    if let Some(files) = way.files() {
        files.send_oauth_capture(node, frame);
    }
}

fn call_off(way: &WayIn, off: CalledOff) {
    let frame = HubFrame::OauthCaptureCancel(OauthCaptureCancel { id: off.id });
    for node in &off.nodes {
        send(way, node, &frame);
    }
}

/// Tells the devices of the order `id`'s members how it stands, where that
/// changed.
fn tell(way: &WayIn, id: &str) {
    let _telling = way.oauth_capture.telling();
    let Some(told) = way.oauth_capture.news(id) else { return };
    let frame = FeedFrame::OauthCapture(told.said);
    for member in &told.members {
        way.lines.to_member(member, &frame);
    }
}

/// Has the member's machines catch the return of `target`'s sign-in, which
/// the browser is sent back to `redirect_uri` with `state` for. What an
/// earlier sign-in of the same target waited for is called off. Nothing
/// where the feature is unsaid, or the address is no loopback one.
pub(crate) async fn begin(way: &WayIn, target: Target, members: Vec<MemberId>, redirect_uri: &str, state: &str, ttl: Duration) {
    let opened = if way.offers_feature(FEATURE) { opened(&way.oauth_capture, &target, &members, redirect_uri, state, ttl) } else { None };
    match opened {
        Some(opened) => give_out(way, &target, members, opened).await,
        None => end(way, &target),
    }
}

/// Waits for the return `redirect_uri` names, of no machine yet
/// ([`give_out`]): one welcomed meanwhile is given it by its welcome
/// ([`node_back`]). None, and nothing changed, for an address that is no
/// loopback one, or where [`MOST`] are waited for already.
fn opened(captures: &Captures, target: &Target, members: &[MemberId], redirect_uri: &str, state: &str, ttl: Duration) -> Option<Opened> {
    let (host, port, path) = oauth_loopback_of(redirect_uri).filter(|_| !state.is_empty())?;
    let mut id = [0u8; 18];
    getrandom::fill(&mut id).ok()?;
    let ttl_ms = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX).min(OAUTH_CAPTURE_TTL_MOST_MS);
    let order = OauthCaptureOrder { id: format!("oac_{}", crate::oauth::base64url(&id)), host, port, path, state: state.to_owned(), ttl_ms };
    let before = captures.open(target.clone(), members.to_vec(), order.clone()).ok()?;
    Some(Opened { order, before })
}

/// Gives the member's machines an order just opened, those of the one before
/// it called off.
async fn give_out(way: &WayIn, target: &Target, members: Vec<MemberId>, Opened { order, before }: Opened) {
    let id = order.id.clone();
    if let Some(before) = before {
        call_off(way, before);
    }
    let mut nodes = own_machines(way, members).await;
    nodes.retain(|node| !target.listens_itself(node));
    let Some(nodes) = way.oauth_capture.ask(&id, &nodes) else { return };
    let frame = HubFrame::OauthCapture(order);
    for node in &nodes {
        send(way, node, &frame);
    }
    still_there(way, &nodes);
    tell(way, &id);
}

/// The machines that catch and are one of `members`' own: never another
/// member's, which is told nothing of the sign-in. None where the record
/// does not say whose they are.
async fn own_machines(way: &WayIn, members: Vec<MemberId>) -> Vec<NodeId> {
    let nodes = way.files().map(|files| files.oauth_capture_nodes()).unwrap_or_default();
    if nodes.is_empty() {
        return nodes;
    }
    let own = way.record.read(move |store| {
        let mut own = Vec::new();
        for node in nodes {
            if store.node_owners(&node)?.iter().any(|owner| members.contains(owner)) {
                own.push(node);
            }
        }
        Ok(own)
    });
    own.await.unwrap_or_else(|err| {
        eprintln!("pill-hub: whose machines may catch a sign-in's return could not be read, so its address is pasted: {err}");
        Vec::new()
    })
}

/// Lets go of those of `nodes` that went away as they were given an order:
/// their going may have been heard before it was noted that they had one.
fn still_there(way: &WayIn, nodes: &[NodeId]) {
    for node in nodes {
        still_catches(way, node);
    }
}

/// Whether `node` is connected and catches. One that does not listens for
/// nothing it was given before this looked: what it is given as it connects
/// again meanwhile stays its.
fn still_catches(way: &WayIn, node: &NodeId) -> bool {
    let until = way.oauth_capture.stamp();
    let catches = way.files().is_some_and(|files| files.catches_oauth(node));
    if !catches {
        let_go(way, node, until);
    }
    catches
}

fn let_go(way: &WayIn, node: &NodeId, until: u64) {
    for id in way.oauth_capture.gone(node, until) {
        tell(way, &id);
    }
}

/// `target`'s return is waited for no longer: finished, failed, called off
/// or started again. Its listeners close now.
pub(crate) fn end(way: &WayIn, target: &Target) {
    if let Some(off) = way.oauth_capture.close(target) {
        call_off(way, off);
    }
}

/// `node` connected: it is given each return of its own member's still
/// waited for, where it is one that catches. Where it no longer is (another
/// version of it took the place of a line that never ended), it listens for
/// none it was given before.
pub(crate) async fn node_back(way: &WayIn, node: &NodeId) {
    if way.oauth_capture.is_empty() || !still_catches(way, node) {
        return;
    }
    let of = node.clone();
    let owners = match way.record.read(move |store| store.node_owners(&of)).await {
        Ok(owners) => owners,
        Err(err) => return eprintln!("pill-hub: whose machine {node} is could not be read, so it catches no sign-in's return: {err}"),
    };
    let orders = way.oauth_capture.again(node, &owners);
    for order in &orders {
        send(way, node, &HubFrame::OauthCapture(order.clone()));
    }
    still_there(way, std::slice::from_ref(node));
    for order in &orders {
        tell(way, &order.id);
    }
}

/// `node` went away: it listens for nothing, and where it was the last that
/// did the member's devices are told at once, so the address is pasted
/// rather than waited for. Given its orders again as it connects.
pub(crate) fn node_gone(way: &WayIn, node: &NodeId) {
    // Called before a newer line of its is put: nothing it has was given
    // since.
    let_go(way, node, u64::MAX);
    // Nor is there a program on it to hand a return to.
    for order in way.owner_steps.uncaught_on(node) {
        end_order(way, &order);
    }
}

/// The return of the order `id` alone is waited for no longer.
pub(crate) fn end_order(way: &WayIn, id: &str) {
    if let Some(off) = way.oauth_capture.close_order(id) {
        call_off(way, off);
    }
}

/// A live sign-in's program listens at `callback` on its own machine, as its
/// poll's answer `seq` says: its return is caught on the member's others.
/// Called with every poll that says so; one caught for already, or handed
/// over once, is let be. Nothing where the feature is unsaid, or its machine
/// takes no return.
pub(crate) async fn for_step(way: &WayIn, session: &str, callback: &OwnerStepCallback, seq: u64) {
    if !way.offers_feature(FEATURE) {
        return;
    }
    let takes = |node: &NodeId| way.files().is_some_and(|files| files.takes_oauth_return(node));
    let Some((target, member, opened)) = step_opened(&way.owner_steps, &way.oauth_capture, session, callback, seq, takes) else { return };
    // One whose session ends meanwhile is closed by its order, and given out
    // to nobody or called off again as its listeners say they listen.
    give_out(way, &target, vec![member], opened).await;
}

/// [`for_step`]'s own step, in one with what the session keeps of it: of two
/// polls at once the later answer's stands, in both places, and one that
/// could not be opened is tried again by the next poll.
fn step_opened(steps: &OwnerStepRegistry, captures: &Captures, session: &str, callback: &OwnerStepCallback, seq: u64, takes: impl Fn(&NodeId) -> bool) -> Option<(Target, MemberId, Opened)> {
    let redirect = format!("http://{}:{}{}", callback.host, callback.port, callback.path);
    steps.catch_at(session, callback, seq, takes, |member, node, left| {
        let target = Target::Step { session: session.to_owned(), node: node.clone() };
        let opened = opened(captures, &target, std::slice::from_ref(member), &redirect, &callback.state, left)?;
        Some((opened.order.id.clone(), (target, member.clone(), opened)))
    })
}

/// Hands the return the order `id` caught for a program's own sign-in to the
/// machine that runs it, and to no other: only while its session is live and
/// waits for that very order's, whose address and `state` are its program's
/// last. One caught as the program asked anew is let go, and the new one
/// goes on. One that could not be sent is lost, and its session told so.
fn hand_over(way: &WayIn, id: &str, target: &Target, query: String) {
    way.oauth_capture.close_order(id);
    let Target::Step { session, node } = target else { return };
    let Some(files) = way.files() else { return };
    let Some(callback) = way.owner_steps.hand_over(session, id, files.takes_oauth_return(node), files.acks_oauth_return(node)) else { return };
    let frame = HubFrame::OauthCaptureDeliver(OauthCaptureDeliver { id: session.clone(), host: callback.host, port: callback.port, path: callback.path, query });
    if !files.send_oauth_capture(node, &frame) {
        way.owner_steps.unsent(session);
    }
}

/// What `node` says of a return: how its listener stands, the return, or
/// what came of one it handed to its own program.
pub(crate) fn heard(way: &WayIn, node: &NodeId, frame: NodeFrame) {
    match frame {
        NodeFrame::OauthCaptureState(said) => {
            if way.oauth_capture.hear(node, &said) {
                tell(way, &said.id);
            } else if said.state == OAUTH_CAPTURE_LISTENING {
                // Called off while the order was on its way, or a hub ago.
                send(way, node, &HubFrame::OauthCaptureCancel(OauthCaptureCancel { id: said.id }));
            }
        }
        NodeFrame::OauthCaptureCaught(frame) => {
            let Some(caught) = way.oauth_capture.catch(node, &frame.id, &frame.query) else { return };
            call_off(way, caught.others);
            if matches!(caught.target, Target::Step { .. }) {
                return hand_over(way, &frame.id, &caught.target, caught.query);
            }
            if let Target::Flow(_) = &caught.target {
                // Beside its flow, as the hub's own callback puts one: its
                // `state`, its time and that it came once checked again.
                let state = oauth_state_of(&caught.query).unwrap_or_default();
                if !way.remote_mcp_oauth.stage_callback(&state, &caught.query) {
                    // Finished meanwhile with an address pasted.
                    return end(way, &caught.target);
                }
            }
            tell(way, &frame.id);
        }
        NodeFrame::OauthCaptureDelivered(said) => {
            // Its words are read for which of the hub's own to say, and never
            // said on: a newer node's, not known, is one not taken.
            let lost = match said.reason.as_deref() {
                _ if said.ok => None,
                Some(OAUTH_DELIVERY_NOT_LISTENING) => Some(Lost::NotListening),
                Some(OAUTH_DELIVERY_REFUSED) => Some(Lost::Refused),
                _ => Some(Lost::NotReached),
            };
            way.owner_steps.delivered(&said.id, node, lost);
        }
        _ => {}
    }
}

/// After one of an integration's four sign-in commands, sent by `member`,
/// who may: a start whose browser comes back to a loopback address is caught
/// for, one of theirs that waits no longer is not, and a poll says how its
/// catchers stand. Another member's is left as it is.
pub(crate) async fn after(way: &WayIn, member: &MemberId, flow: Option<String>, args: &serde_json::Value, answered: &mut Result<Applied, Rejected>) {
    let output = answered.as_mut().ok().map(|applied| &mut applied.output);
    if let Some(Output::IntegrationRemoteMcpOauthStarted { flow_id, authorize_url, redirect_uri, callback_mode, expires_in_secs }) = output {
        // The caller may listen there itself.
        let own = caller_listens(redirect_uri, client_port_arg(args).ok().flatten());
        if callback_mode == crate::remote_mcp_oauth::CallbackMode::Paste.as_str() && !own {
            let state = authorize_url.split_once('?').and_then(|(_, query)| oauth_state_of(query)).unwrap_or_default();
            begin(way, Target::Flow(flow_id.clone()), vec![member.clone()], redirect_uri, &state, Duration::from_secs(*expires_in_secs)).await;
        }
        return;
    }
    let Some(flow) = flow else { return };
    let target = Target::Flow(flow.clone());
    let Some(stands) = way.oauth_capture.stands(&target, member) else { return };
    if !way.remote_mcp_oauth.waits(&flow) {
        return end(way, &target);
    }
    if let Some(Output::IntegrationRemoteMcpOauth { state, capture, .. }) = output {
        if state == "pending" {
            *capture = Some(stands.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::{OAUTH_CAPTURE_CLOSED, OAUTH_CAPTURE_ERROR};

    const STATE: &str = "state-0123456789";

    fn nodes(n: i64) -> Vec<NodeId> {
        let mut ids = pill_proto::IdGen::new();
        (0..n).map(|at| ids.id(at + 1)).collect()
    }

    fn order(id: &str) -> OauthCaptureOrder {
        OauthCaptureOrder { id: id.into(), host: "127.0.0.1".into(), port: 51180, path: "/".into(), state: STATE.into(), ttl_ms: 60_000 }
    }

    fn said(id: &str, state: &str) -> OauthCaptureStateFrame {
        OauthCaptureStateFrame { id: id.into(), state: state.into(), ..OauthCaptureStateFrame::default() }
    }

    fn account(name: &str) -> Target {
        Target::Account(name.into())
    }

    fn query(state: &str) -> String {
        format!("code=c&state={state}")
    }

    #[test]
    fn a_callers_own_port_is_an_unprivileged_one() {
        let arg = |value: serde_json::Value| client_port_arg(&serde_json::json!({ "redirect_port": value }));
        assert_eq!(client_port_arg(&serde_json::json!({})).unwrap(), None);
        assert_eq!(arg(serde_json::Value::Null).unwrap(), None);
        for port in [1024u16, 51180, 65535] {
            assert_eq!(arg(port.into()).unwrap(), Some(port));
        }
        for not in [serde_json::json!(0), serde_json::json!(80), serde_json::json!(1023), serde_json::json!(65536), serde_json::json!(-1), serde_json::json!("51180"), serde_json::json!(51180.5)] {
            assert!(arg(not.clone()).is_err(), "{not}");
        }
    }

    fn members(n: i64) -> Vec<MemberId> {
        let mut ids = pill_proto::IdGen::new();
        (0..n).map(|at| ids.id(at + 1)).collect()
    }

    /// Opened, and given to `nodes`.
    fn opened(captures: &Captures, target: Target, members: &[MemberId], order: OauthCaptureOrder, nodes: &[NodeId]) {
        let id = order.id.clone();
        assert_eq!(captures.open(target, members.to_vec(), order), Ok(None));
        assert_eq!(captures.ask(&id, nodes).as_deref(), Some(nodes));
    }

    fn told(captures: &Captures, id: &str) -> Option<String> {
        captures.news(id).map(|told| told.said.state)
    }

    fn greeted(captures: &Captures, member: &MemberId) -> Vec<(Option<String>, String)> {
        let mut said = Vec::new();
        captures.greet(member, &mut |frame| match frame {
            FeedFrame::OauthCapture(one) => said.push((one.account.clone(), one.state.clone())),
            other => panic!("{other:?}"),
        });
        said
    }

    #[test]
    fn how_it_stands_is_told_over_every_machine_asked_and_only_as_it_changes() {
        let captures = Captures::default();
        let nodes = nodes(2);
        assert_eq!(captures.open(account("a"), Vec::new(), order("1")), Ok(None));
        assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_STARTING), "its machines are still looked for");
        captures.ask("1", &nodes).unwrap();
        assert_eq!(told(&captures, "1"), None);
        let hear = |node: usize, state: &str| {
            assert!(captures.hear(&nodes[node], &said("1", state)));
            told(&captures, "1")
        };
        assert_eq!(hear(0, OAUTH_CAPTURE_PORT_IN_USE), None, "the other has not said");
        assert_eq!(hear(1, OAUTH_CAPTURE_PORT_IN_USE).as_deref(), Some(OAUTH_CAPTURE_PORT_IN_USE), "taken on every machine: pasted");
        assert_eq!(hear(1, OAUTH_CAPTURE_LISTENING).as_deref(), Some(OAUTH_CAPTURE_LISTENING), "one that listens is enough");
        assert_eq!(hear(1, OAUTH_CAPTURE_LISTENING), None, "told once");
        assert_eq!(hear(1, OAUTH_CAPTURE_ERROR).as_deref(), Some(OAUTH_CAPTURE_UNAVAILABLE));
        assert_eq!(hear(0, OAUTH_CAPTURE_CLOSED), None);
        opened(&captures, account("b"), &[], order("2"), &[]);
        assert_eq!(told(&captures, "2").as_deref(), Some(OAUTH_CAPTURE_NONE));
    }

    /// The last machine that listens gone, the paste field shows; one that
    /// comes back is asked again.
    #[test]
    fn a_machine_that_goes_away_listens_no_longer() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(2), members(1));
        opened(&captures, account("a"), &who, order("1"), &nodes);
        for node in &nodes {
            captures.hear(node, &said("1", OAUTH_CAPTURE_LISTENING));
        }
        assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_LISTENING));
        assert_eq!(captures.gone(&nodes[0], u64::MAX), ["1"]);
        assert_eq!(told(&captures, "1"), None, "the other still does");
        assert_eq!(captures.gone(&nodes[1], u64::MAX), ["1"]);
        assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_NONE));
        assert!(captures.gone(&nodes[1], u64::MAX).is_empty());
        // What it said before its line dropped, read as it is back: neither
        // taken nor its listener called off.
        assert!(captures.hear(&nodes[1], &said("1", OAUTH_CAPTURE_LISTENING)));
        assert_eq!(told(&captures, "1"), None);
        assert!(captures.catch(&nodes[1], "1", &query(STATE)).is_none());
        assert_eq!(captures.again(&nodes[1], &who).len(), 1);
        assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_STARTING));
        assert!(captures.catch(&nodes[1], "1", &query(STATE)).is_some(), "the return it gives again is taken");
        assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_CAUGHT));
        assert!(captures.gone(&nodes[1], u64::MAX).is_empty(), "one caught stays caught");
        assert_eq!(told(&captures, "1"), None);
    }

    /// Seen away, and connected again before that was acted on: what it was
    /// given since stays its, and what it was given before goes.
    #[test]
    fn a_machine_given_an_order_since_it_was_seen_away_keeps_it() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(2), members(1));
        opened(&captures, account("a"), &who, order("1"), &nodes);
        opened(&captures, account("b"), &[], order("2"), &nodes);
        let seen_away = captures.stamp();
        assert_eq!(captures.again(&nodes[0], &who).len(), 1, "back: its own member's alone");
        captures.hear(&nodes[0], &said("1", OAUTH_CAPTURE_LISTENING));
        assert_eq!(captures.gone(&nodes[0], seen_away), ["2"]);
        assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_LISTENING), "still listens");
        assert!(captures.catch(&nodes[0], "1", &query(STATE)).is_some());
        // A new one, given it for the first time since, too.
        let seen_away = captures.stamp();
        opened(&captures, account("c"), &who, order("3"), &nodes);
        assert_eq!(captures.gone(&nodes[1], seen_away), ["2"], "not the one caught either");
        assert_eq!(captures.gone(&nodes[1], captures.stamp()), ["3"]);
    }

    /// A new line of a machine's in the place of one never seen to end: what
    /// was said on the old one is not taken for how the new one stands.
    #[test]
    fn a_machine_on_a_new_line_has_yet_to_say_how_it_stands() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(1), members(1));
        opened(&captures, account("a"), &who, order("1"), &nodes);
        for said_before in [OAUTH_CAPTURE_LISTENING, OAUTH_CAPTURE_PORT_IN_USE] {
            captures.hear(&nodes[0], &said("1", said_before));
            assert_eq!(told(&captures, "1").as_deref(), Some(said_before));
            assert_eq!(captures.again(&nodes[0], &who).len(), 1);
            assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_STARTING), "after {said_before}");
        }
        captures.hear(&nodes[0], &said("1", OAUTH_CAPTURE_LISTENING));
        assert_eq!(told(&captures, "1").as_deref(), Some(OAUTH_CAPTURE_LISTENING));
    }

    /// A page loaded again hears how its member's account sign-ins stand,
    /// and nothing of another member's, of an integration's (its poll says),
    /// or of one already with its provider.
    #[test]
    fn a_device_that_connects_is_told_how_its_members_sign_ins_stand() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(1), members(2));
        opened(&captures, account("mine"), &who[..1], order("1"), &nodes);
        opened(&captures, account("theirs"), &who[1..], order("2"), &nodes);
        opened(&captures, Target::Flow("rmo_1".into()), &who, order("3"), &nodes);
        let mine = |state: &str| vec![(Some("mine".to_owned()), state.to_owned())];
        for state in [OAUTH_CAPTURE_LISTENING, OAUTH_CAPTURE_PORT_IN_USE] {
            captures.hear(&nodes[0], &said("1", state));
            assert_eq!(greeted(&captures, &who[0]), mine(state));
        }
        captures.catch(&nodes[0], "1", &query(STATE)).unwrap();
        assert_eq!(greeted(&captures, &who[0]), mine(OAUTH_CAPTURE_CAUGHT));
        assert_eq!(greeted(&captures, &who[0]), mine(OAUTH_CAPTURE_CAUGHT), "each time one connects");
        assert_ne!(captures.take("mine", STATE), Taken::None);
        assert!(greeted(&captures, &who[0]).is_empty(), "nothing to finish it with twice");
    }

    #[test]
    fn a_return_is_taken_once_with_its_state_from_a_machine_given_the_order() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(3), members(1));
        opened(&captures, account("a"), &who, order("1"), &nodes[..2]);
        assert!(captures.catch(&nodes[2], "1", &query(STATE)).is_none(), "a machine never given it");
        assert!(captures.catch(&nodes[0], "2", &query(STATE)).is_none(), "no such order");
        for wrong in [query("state-9999999999"), query("state"), "code=c".into(), format!("state={STATE}&state={STATE}"), format!("{}&pad={}", query(STATE), "x".repeat(OAUTH_CAPTURE_QUERY_MOST))] {
            assert!(captures.catch(&nodes[0], "1", &wrong).is_none(), "{}", &wrong[..wrong.len().min(60)]);
        }
        assert!(!captures.came("a") && captures.take("a", STATE) == Taken::None, "none of them used it up");

        let caught = captures.catch(&nodes[1], "1", &query(STATE)).expect("taken");
        assert_eq!((caught.target, told(&captures, "1").as_deref()), (account("a"), Some(OAUTH_CAPTURE_CAUGHT)));
        assert_eq!(caught.others, CalledOff { id: "1".into(), nodes: nodes[..2].to_vec() }, "every listener is called off");
        assert!(captures.catch(&nodes[0], "1", &query(STATE)).is_none(), "once");
        captures.hear(&nodes[0], &said("1", OAUTH_CAPTURE_CLOSED));
        assert_eq!(told(&captures, "1"), None, "still caught");
        assert!(captures.again(&nodes[0], &who).is_empty(), "never listened for again");

        assert!(captures.came("a") && !captures.came("b"));
        assert_eq!(captures.take("a", "another-sign-in"), Taken::None, "a sign-in started since has none of it");
        assert_eq!(captures.take("a", STATE), Taken::Return(query(STATE)));
        assert_eq!(captures.take("a", STATE), Taken::Spent, "one finish has it");
        assert!(captures.came("a"), "and the next is told so");
    }

    /// An account's sign-in is with its provider once at a time; made with
    /// an address pasted, the return caught, or still to come, is no use.
    #[test]
    fn a_sign_in_is_traded_once_whichever_way_its_return_came() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(1), members(1));
        let trading = captures.trade("a", STATE).expect("the first");
        assert!(captures.trade("a", STATE).is_none() && captures.trade("b", STATE).is_some());
        let since = captures.trade("a", "started-again").expect("one started again waits for none before it");
        assert!(captures.trade("a", "started-again").is_none());
        drop(trading);
        assert!(captures.trade("a", STATE).is_some(), "let go as it ends");
        assert!(captures.trade("a", "started-again").is_none(), "and no other with it");
        drop(since);

        opened(&captures, account("a"), &who, order("1"), &nodes);
        captures.catch(&nodes[0], "1", &query(STATE)).unwrap();
        captures.spend("a", "another-sign-in");
        assert!(captures.lock()["1"].staged.is_some());
        captures.spend("a", STATE);
        assert_eq!(captures.take("a", STATE), Taken::Spent);

        opened(&captures, account("b"), &who, order("2"), &nodes);
        captures.spend("b", STATE);
        assert!(captures.catch(&nodes[0], "2", &query(STATE)).is_none() && captures.came("b"));
        assert!(captures.again(&nodes[0], &who).is_empty());
    }

    #[test]
    fn an_integrations_return_is_not_kept_here() {
        let captures = Captures::default();
        let nodes = nodes(1);
        opened(&captures, Target::Flow("rmo_1".into()), &[], order("1"), &nodes);
        assert_eq!(captures.stands(&Target::Flow("rmo_1".into()), &members(1)[0]), None, "no word of it to another member");
        assert_eq!(captures.catch(&nodes[0], "1", &query(STATE)).unwrap().query, query(STATE));
        assert!(captures.lock().values().all(|capture| capture.staged.is_none()), "it waits beside its flow");
    }

    #[test]
    fn a_machine_that_connects_is_given_its_own_members_orders_with_time_left() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(2), members(2));
        opened(&captures, account("a"), &who[..1], order("1"), &nodes[..1]);
        let again = captures.again(&nodes[1], &who[..1]);
        assert_eq!(again.len(), 1);
        assert!(again[0].ttl_ms <= 60_000 && again[0].ttl_ms > 50_000 && again[0].state == STATE);
        assert!(captures.again(&nodes[1], &who[1..]).is_empty(), "another member's machine");
        assert!(captures.again(&nodes[1], &[]).is_empty(), "nobody's");
        // Welcomed as its order was opened: given it once.
        assert_eq!(captures.open(account("b"), who.clone(), order("2")), Ok(None));
        assert_eq!(captures.again(&nodes[0], &who[1..]).len(), 1);
        assert_eq!(captures.ask("2", &nodes), Some(vec![nodes[1].clone()]));
        // No time left to listen in.
        opened(&captures, account("late"), &who, OauthCaptureOrder { ttl_ms: 900, ..order("3") }, &nodes[..1]);
        assert!(captures.again(&nodes[1], &who).iter().all(|order| order.id != "3"));
        assert_eq!(captures.lock()["3"].nodes.len(), 1);
    }

    /// A program's own sign-in is never listened for on the machine it runs
    /// on, that machine connected again included, nor told to a device.
    #[test]
    fn a_programs_own_return_is_caught_on_every_machine_but_its_own() {
        let captures = Captures::default();
        let (nodes, who) = (nodes(3), members(1));
        let step = Target::Step { session: "ostep_a".into(), node: nodes[0].clone() };
        opened(&captures, step.clone(), &who, order("1"), &nodes[1..2]);
        assert!(captures.again(&nodes[0], &who).is_empty(), "its own machine");
        assert_eq!(captures.again(&nodes[2], &who).len(), 1, "another of the member's");
        captures.hear(&nodes[1], &said("1", OAUTH_CAPTURE_LISTENING));
        assert_eq!(told(&captures, "1"), None);
        assert!(greeted(&captures, &who[0]).is_empty());
        assert!(captures.catch(&nodes[0], "1", &query(STATE)).is_none());
        assert!(captures.catch(&nodes[1], "1", &query("another")).is_none());
        let caught = captures.catch(&nodes[1], "1", &query(STATE)).unwrap();
        assert_eq!((caught.target, caught.others.nodes), (step, nodes[1..].to_vec()));
        assert!(captures.catch(&nodes[2], "1", &query(STATE)).is_none(), "once");
        assert!(captures.lock()["1"].staged.is_none(), "not kept here");
    }

    fn at(state: &str) -> OwnerStepCallback {
        OwnerStepCallback { host: "localhost".into(), port: 8085, path: "/cb".into(), state: state.into() }
    }

    /// Too many returns waited for as a program says where it listens: the
    /// next poll that says so tries again, never taken for caught.
    #[test]
    fn a_programs_return_that_could_not_be_waited_for_is_tried_again() {
        let (steps, captures) = (OwnerStepRegistry::default(), Captures::default());
        let (node, member) = (nodes(1).remove(0), members(1).remove(0));
        steps.add_for_tests("ostep_a", &member, &node);
        for n in 0..MOST {
            opened(&captures, account(&format!("n{n}")), &[], order(&format!("n{n}")), &[]);
        }
        for seq in [3, 3, 4] {
            assert!(step_opened(&steps, &captures, "ostep_a", &at("s"), seq, |_| true).is_none(), "no room");
        }
        assert!(captures.close(&account("n0")).is_some());
        let (_, _, now) = step_opened(&steps, &captures, "ostep_a", &at("s"), 4, |_| true).expect("room again");
        assert_eq!(now.order.state, "s");
        assert!(step_opened(&steps, &captures, "ostep_a", &at("s"), 5, |_| true).is_none(), "caught for already");
        assert_eq!(steps.hand_over("ostep_a", &now.order.id, true, true), Some(at("s")));
    }

    /// The program asks anew as its first return is caught: that one is
    /// handed to nobody and uses nothing up, and the new one's is. An older
    /// poll's answer, read late, never takes a newer one's place.
    #[test]
    fn a_programs_newer_sign_in_is_never_lost_to_the_one_before_it() {
        let (steps, captures) = (OwnerStepRegistry::default(), Captures::default());
        let (nodes, member) = (nodes(2), members(1).remove(0));
        steps.add_for_tests("ostep_a", &member, &nodes[0]);
        let open = |state: &str, seq| step_opened(&steps, &captures, "ostep_a", &at(state), seq, |_| true).map(|(_, _, opened)| opened);
        let first = open("first", 2).unwrap();
        captures.ask(&first.order.id, &nodes[1..]).unwrap();
        assert!(captures.catch(&nodes[1], &first.order.id, &query("first")).is_some());
        let second = open("second", 5).unwrap();
        assert_eq!(second.before.map(|before| before.id), Some(first.order.id.clone()), "the one before is called off");
        captures.ask(&second.order.id, &nodes[1..]).unwrap();
        // The first's hand-over goes on only now.
        assert!(captures.close_order(&first.order.id).is_none());
        assert_eq!(steps.hand_over("ostep_a", &first.order.id, true, true), None);
        assert!(open("first", 2).is_none() && open("first", 4).is_none(), "an older answer");
        assert!(captures.catch(&nodes[1], &second.order.id, &query("second")).is_some(), "still waited for");
        assert_eq!(steps.hand_over("ostep_a", &second.order.id, true, true), Some(at("second")));
        assert_eq!(steps.hand_over("ostep_a", &second.order.id, true, true), None, "once");
        assert!(open("third", 9).is_none(), "and none after it");
    }

    /// Polls read at once on many threads: what the session waits for and
    /// what is caught are one order, the latest answer's.
    #[test]
    fn polls_at_once_leave_one_order_the_latest_answers() {
        for _ in 0..200 {
            let (steps, captures) = (OwnerStepRegistry::default(), Captures::default());
            let (node, member) = (nodes(1).remove(0), members(1).remove(0));
            steps.add_for_tests("ostep_a", &member, &node);
            std::thread::scope(|scope| {
                for seq in 1..=4u64 {
                    let (steps, captures) = (&steps, &captures);
                    scope.spawn(move || step_opened(steps, captures, "ostep_a", &at(&format!("s{seq}")), seq, |_| true));
                }
            });
            let left: Vec<(String, String)> = captures.lock().values().map(|capture| (capture.order.id.clone(), capture.order.state.clone())).collect();
            let [(id, state)] = &left[..] else { panic!("one order: {left:?}") };
            assert_eq!(state, "s4");
            assert_eq!(steps.hand_over("ostep_a", id, true, true), Some(at("s4")));
        }
    }

    #[test]
    fn what_is_called_off_or_past_its_time_is_let_go_and_the_rest_bounded() {
        let captures = Captures::default();
        let nodes = nodes(2);
        opened(&captures, account("a"), &[], order("1"), &nodes);
        assert_eq!(captures.close(&account("a")), Some(CalledOff { id: "1".into(), nodes: nodes.clone() }));
        assert_eq!(captures.close(&account("a")), None);
        assert!(!captures.hear(&nodes[0], &said("1", OAUTH_CAPTURE_LISTENING)));
        assert!(captures.catch(&nodes[0], "1", &query(STATE)).is_none());
        assert_eq!(captures.ask("1", &nodes), None, "called off while its machines were looked for");
        // Started again: the one before is called off in the same step.
        opened(&captures, account("a"), &[], order("1"), &nodes);
        assert_eq!(captures.open(account("a"), Vec::new(), order("1b")), Ok(Some(CalledOff { id: "1".into(), nodes: nodes.clone() })));
        captures.close(&account("a"));

        assert_eq!(captures.open(account("late"), Vec::new(), OauthCaptureOrder { ttl_ms: 0, ..order("2") }), Ok(None));
        assert!(captures.ask("2", &nodes).is_none() && captures.catch(&nodes[0], "2", &query(STATE)).is_none(), "past its time");
        for n in 0..MOST {
            opened(&captures, account(&format!("n{n}")), &[], order(&format!("n{n}")), &nodes);
        }
        assert_eq!(captures.open(account("more"), Vec::new(), order("more")), Err(()));
        assert!(matches!(captures.open(account("n0"), Vec::new(), order("again")), Ok(Some(_))), "one started again takes its own place");
    }

    #[test]
    fn a_caller_listens_itself_where_its_port_is_the_one_come_back_to() {
        assert!(caller_listens("http://127.0.0.1:49200/", Some(49200)));
        assert!(caller_listens("http://localhost:1455/auth/callback", Some(1455)), "the provider's own address, on the port it has");
        assert!(!caller_listens("http://localhost:1455/auth/callback", Some(49200)), "it was not sent there");
        assert!(!caller_listens("http://localhost:1455/auth/callback", None));
        assert!(!caller_listens("https://console.anthropic.com/oauth/code/callback", Some(443)));
    }
}
