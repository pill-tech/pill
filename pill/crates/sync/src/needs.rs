//! What the feed needs from the hub, as four traits the hub implements.
//!
//! The feed opens neither the record nor the transcripts. It asks for rows,
//! for a thread's pieces, for who a device is, and for a command to be
//! applied, and the hub answers from what it holds.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pill_proto::client::Wanted;
use pill_proto::deliverable::DeliverablesTouched;
use pill_proto::wire::{ActionDetail, EntryFrame, FilePiece, FolderPage};
use pill_proto::{AnyRow, Applied, BoardChannelId, Change, Envelope, MemberId, Note, Page, PageId, ProjectId, Rejected, Revision, SyncCollection, ThreadId};
use tokio::sync::{mpsc, watch};

/// A boxed future, so the traits can be used as objects.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Every row of some collections, as of one revision.
#[derive(Clone, Debug)]
pub struct Whole {
    pub rev: Revision,
    pub rows: Vec<AnyRow>,
}

/// What changed in some collections after a revision.
#[derive(Clone, Debug)]
pub enum Since {
    /// Each row that changed as it is at `rev`, once, and each row that
    /// left its collection.
    Changes { rev: Revision, changes: Vec<Change> },
    /// The record no longer knows what left a collection that long ago.
    /// The reader takes the collections whole instead.
    TooFar,
}

/// The revisions a rollback of the record left dead: those after `restored`
/// and before `floor`. Each was given to a change the record no longer has,
/// or may have been, and is given to none again: a client that has one holds
/// rows of a record that is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RevGap {
    /// The last revision the record kept: as good as ever.
    pub restored: Revision,
    /// Where the record went on from: a client may well be at it.
    pub floor: Revision,
}

impl RevGap {
    pub fn contains(self, rev: Revision) -> bool {
        rev > self.restored && rev < self.floor
    }
}

/// The rows of the record that clients hold.
///
/// Each call is one read of one state of the record: every row it returns
/// is as of the revision it returns. A later call never returns an earlier
/// revision.
/// What changed on a board, as [`Rows::board_changed`] reads it.
#[derive(Clone, Debug, Default)]
pub struct BoardChangedRead {
    pub rev: Revision,
    pub msgs: Vec<pill_proto::BoardPost>,
    /// More changed than were read.
    pub more: bool,
    /// The board's newest seq.
    pub head: u64,
}

pub trait Rows: Send + Sync + 'static {
    /// Every row of the collections named, as of one revision.
    fn whole(&self, collections: Vec<SyncCollection>) -> Fut<'_, Result<Whole, String>>;

    /// The changes to the collections named after `rev`.
    fn since(&self, collections: Vec<SyncCollection>, rev: Revision) -> Fut<'_, Result<Since, String>>;

    /// The workspace revision. The receiver changes each time a commit
    /// moves it.
    fn follow(&self) -> watch::Receiver<Revision>;

    /// The revisions rollbacks of the record left dead, as they are when the
    /// feed starts: none is added while it runs. A record never rolled back
    /// has none.
    fn rev_gaps(&self) -> Fut<'_, Result<Vec<RevGap>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The items of a project that are no longer owed and changed after
    /// `since`. Asked for on demand; no client always holds them.
    fn closed_items(&self, project: ProjectId, since: Revision) -> Fut<'_, Result<Whole, String>>;

    /// The channels of these projects' message boards that were made or
    /// posted in after `since`, each with its project: what the feed tells
    /// the clients watching those boards. A hub that keeps no board says
    /// none changed.
    fn board_touched(&self, projects: Vec<ProjectId>, since: Revision) -> Fut<'_, Result<Vec<(ProjectId, BoardChannelId)>, String>> {
        let _ = (projects, since);
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The projects among these whose board schedules were set, fired or
    /// ended after `since`: no post or channel moves with them, so
    /// [`Self::board_touched`] never names them. A hub that keeps no board
    /// says none changed.
    fn board_schedules_touched(&self, projects: Vec<ProjectId>, since: Revision) -> Fut<'_, Result<Vec<ProjectId>, String>> {
        let _ = (projects, since);
        Box::pin(async { Ok(Vec::new()) })
    }

    /// What changed among deliverables and pages after `since`, by project:
    /// what the feed tells the clients that have a list of them on screen.
    /// Asked for only while one does. A hub that keeps none says none
    /// changed.
    fn deliverables_touched(&self, since: Revision) -> Fut<'_, Result<Vec<DeliverablesTouched>, String>> {
        let _ = since;
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The messages of a project's board that changed after `since` (new,
    /// or whose labels, task, acks or replies moved), at most `most`, with
    /// the revision they were read at and whether more changed than that.
    /// What the feed pushes to the clients that have the board on screen.
    fn board_changed(&self, project: ProjectId, since: Revision, most: usize) -> Fut<'_, Result<BoardChangedRead, String>> {
        let _ = (project, most);
        Box::pin(async move { Ok(BoardChangedRead { rev: since, msgs: Vec::new(), more: false, head: 0 }) })
    }

    /// The messages of a project's board after seq `after`, oldest first,
    /// at most `most`: a client resuming its board.
    fn board_after(&self, project: ProjectId, after: u64, most: usize) -> Fut<'_, Result<BoardChangedRead, String>> {
        let _ = (project, after, most);
        Box::pin(async { Ok(BoardChangedRead { rev: Revision::ZERO, msgs: Vec::new(), more: false, head: 0 }) })
    }

    /// A page's row and one version's content (the latest when `version`
    /// is none), or none when there is no such page or version. A hub that
    /// keeps no pages says so.
    /// A picture an icon names, or none when the hub keeps nothing there.
    /// A hub that keeps no pictures says so.
    fn picture(&self, at: String) -> Fut<'_, Result<Option<PictureData>, String>> {
        let _ = at;
        Box::pin(async { Err("this hub keeps no pictures".to_owned()) })
    }

    fn page(&self, page: PageId, version: Option<u32>) -> Fut<'_, Result<Option<PageText>, String>> {
        let _ = (page, version);
        Box::pin(async { Err("this hub keeps no pages".to_owned()) })
    }

    /// A folder's page or a file's piece on a place ([`Wanted::Folder`],
    /// [`Wanted::File`]), read by the place's node, for `member`: whose
    /// machines' files are read is the hub's to weigh. A hub that serves no
    /// files says so.
    fn files(&self, member: MemberId, wanted: Wanted) -> Fut<'_, Result<Read, String>> {
        let _ = (member, wanted);
        Box::pin(async { Err("this hub does not read files".to_owned()) })
    }

    /// What a member asks of the hub beyond rows, answered as a whole frame
    /// under `req`: what a node's machine has ([`Wanted::Found`]), what a
    /// turn changed ([`Wanted::Changes`]), what moved since the member
    /// looked ([`Wanted::SinceSeen`]), what a thread sent on a channel
    /// ([`Wanted::ChannelSent`]), the subscription providers it knows
    /// ([`Wanted::Providers`]). A hub that answers none says so.
    fn ask(&self, member: MemberId, req: u64, wanted: Wanted) -> Fut<'_, Result<pill_proto::client::FeedFrame, String>> {
        let _ = (member, req, wanted);
        Box::pin(async { Err("this hub does not answer that".to_owned()) })
    }

    /// [`Rows::ask`], asked on the client's line `line`: the feed's own
    /// number for it, never another line's while the feed runs. What is
    /// kept for one line alone (a recording streamed in pieces) is kept by
    /// it, so no other line reaches it. Left as it is, the line is not
    /// told apart.
    fn ask_on(&self, line: u64, member: MemberId, req: u64, wanted: Wanted) -> Fut<'_, Result<pill_proto::client::FeedFrame, String>> {
        let _ = line;
        self.ask(member, req, wanted)
    }

    /// What a member asks on line `line` that is answered at once, on the
    /// line's own task and in the order asked, never waiting its turn among
    /// the line's reads: a terminal's typing, resize and unsubscribe
    /// ([`Wanted::TerminalInput`], [`Wanted::TerminalResize`],
    /// [`Wanted::TerminalUnsubscribe`]), a text read aloud called off
    /// ([`Wanted::TtsCancel`]). None when it is not one of those
    /// (or the hub answers none of them): asked as any other.
    fn ask_now(&self, line: u64, member: &MemberId, req: u64, wanted: &Wanted) -> Option<Result<pill_proto::client::FeedFrame, String>> {
        let _ = (line, member, req, wanted);
        None
    }

    /// What a member asks on line `line`, told as it comes, in the order
    /// asked, before it waits its turn among the line's reads (or is
    /// answered at once, [`Rows::ask_now`]): a terminal's subscribe is
    /// stamped with its place in the line's order, so an unsubscribe asked
    /// after it is never undone by it. Nothing by default.
    fn arrived(&self, line: u64, member: &MemberId, req: u64, wanted: &Wanted) {
        let _ = (line, member, req, wanted);
    }

    /// The answer to a text to read aloud ([`Wanted::TtsSpeak`]) asked on
    /// line `line` under `req` is queued on that line, or (`sent` false) the
    /// line ended first: what the hub pushes of it from here on comes after
    /// its answer. Nothing by default.
    fn answered(&self, line: u64, req: u64, sent: bool) {
        let _ = (line, req, sent);
    }

    /// The client's line `line` has closed: what was kept for it alone goes.
    /// Said once. Where the line ended by itself, every read of it has ended
    /// first. Where its task was aborted, its reads were only told to end: none
    /// is polled again, but one being polled on another thread just then
    /// goes on to its next wait, and may keep something for the line after
    /// this. Whoever keeps it sees to that itself, each in its own way: a
    /// terminal's viewer goes as the next push to it finds the line gone
    /// ([`LinePush::Gone`](crate::LinePush::Gone)), a text to read aloud is
    /// refused where its session is gone, a recording streamed in pieces is
    /// dropped after a while idle (90 s), and a desktop taken over is left
    /// again at once where its line is open no more
    /// ([`Feed::line_open`](crate::Feed::line_open)).
    fn line_closed(&self, line: u64) {
        let _ = line;
    }
}

/// What a place's node read.
#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    Page(FolderPage),
    Piece(FilePiece),
}

/// A picture as it is read: its type and its bytes in base64.
#[derive(Clone, Debug)]
pub struct PictureData {
    pub media_type: String,
    pub data: String,
}

/// A page as it is read.
#[derive(Clone, Debug)]
pub struct PageText {
    pub rev: Revision,
    pub page: Page,
    pub version: u32,
    pub content: String,
    /// Every note on the page, any version, oldest first.
    pub notes: Vec<Note>,
    pub open_notes: usize,
}

/// A thread's pieces.
///
/// `after` and `before` return pieces without what an action was given and
/// returned. They should return every piece the hub has taken, written to
/// disk or not. Where they return only what is written, the feed asks
/// again for a short while until a piece it knows of is there.
pub trait Pieces: Send + Sync + 'static {
    /// The pieces of a thread numbered above `after`, lowest first,
    /// `limit` at most.
    fn after(&self, thread: ThreadId, after: u64, limit: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>>;

    /// The pieces of a thread numbered below `before`: the `limit` with the
    /// highest numbers, lowest first. `u64::MAX` reads from the end.
    fn before(&self, thread: ThreadId, before: u64, limit: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>>;

    /// What the action in piece `seq` was given and what it returned.
    fn detail(&self, thread: ThreadId, seq: u64) -> Fut<'_, Result<Option<ActionDetail>, String>>;

    /// Listens to one thread: every piece from now on as it arrives,
    /// before it is written, in order. The hub must never wait on the
    /// receiver. When the channel has no room for a piece the hub drops
    /// its sender: the feed then listens again and reads what passed in
    /// between. (A hub that drops only the piece is put up with: the feed
    /// reads what is missing when the next piece shows the gap, and not
    /// before.) The hub drops it too when it writes over pieces of the
    /// thread in place (a redaction, a text said again) or drops the
    /// thread, once it has counted that in [`Listening::rewrites`]: the feed
    /// then serves nothing it holds of the thread until it has read it
    /// again. The feed takes pieces off the channel without waiting on any
    /// client. It listens on for a while after the last client let go of the
    /// thread, so whoever comes back finds it current, and drops the
    /// receiver when it lets the thread go itself.
    fn live(&self, thread: &ThreadId) -> Listening;

    /// The highest `EventKind::ChannelSent` `seq` for `thread` right now:
    /// `Some(0)` if the thread has never sent on a channel, `None` if it
    /// cannot be said (a read that failed, or a hub that does not keep it).
    /// The feed stamps it on a turn's end mark, so a client knows which
    /// sends the turn made before it has fetched them.
    fn sent_seq(&self, _thread: &ThreadId) -> Fut<'_, Option<u64>> {
        Box::pin(async { None })
    }
}

/// A thread being listened to.
pub struct Listening {
    /// The number of the last piece the hub had taken of the thread when
    /// the listening began. 0: none yet.
    pub last: u64,
    /// Every piece numbered above `last`.
    pub pieces: mpsc::Receiver<Arc<EntryFrame>>,
    /// The thread's rewrites as the listening began ([`Rewrites::now`]).
    pub rewrites: Rewrites,
}

/// How often pieces of one thread were written over in the hub's store, and
/// how often they had been when this copy was made. The hub keeps one for
/// each thread, for as long as anyone may hold pieces of it, and counts a
/// rewrite once it is on disk and before it tells anyone it is done: so
/// whoever holds pieces read before it knows at once not to serve them.
#[derive(Clone, Debug, Default)]
pub struct Rewrites {
    count: Arc<AtomicU64>,
    seen: u64,
}

impl Rewrites {
    /// Pieces of the thread were written over, or it was dropped.
    pub fn add(&self) {
        self.count.fetch_add(1, Ordering::AcqRel);
    }

    /// The same count, as of now.
    pub fn now(&self) -> Rewrites {
        Rewrites { count: self.count.clone(), seen: self.count.load(Ordering::Acquire) }
    }

    /// Whether there was one since this copy was made.
    pub fn since(&self) -> bool {
        self.count.load(Ordering::Acquire) != self.seen
    }
}

/// Who a connecting device is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    pub member: MemberId,
    /// The device, as the hub names it. Used only in what the feed reports
    /// about itself.
    pub device: Option<String>,
}

/// The paired devices.
pub trait Devices: Send + Sync + 'static {
    /// The member a token belongs to. `Ok(None)`: it is no paired device's,
    /// or the device or its member has been revoked. `Err`: the hub could
    /// not tell just now (its record could not be read), which says nothing
    /// of the token: the device keeps it and dials again.
    fn who(&self, token: String) -> Fut<'_, Result<Option<Who>, String>>;

    /// A challenge for one line's device proof
    /// ([`pill_proto::client::ClientFrame::DeviceProve`]), new each time.
    /// None: this hub takes none.
    fn challenge(&self) -> Option<String> {
        None
    }

    /// The key a client seals the first frames of its next line through a relay
    /// to, said in every welcome ([`pill_proto::client::Welcome::relay_early_key`]).
    /// None: this hub reads none said there.
    fn relay_early_key(&self) -> Option<pill_proto::client::RelayEarlyKey> {
        None
    }

    /// [`Devices::who`], of a device that signed `nonce`, the challenge its
    /// line was given, rather than say its token.
    fn who_proved(&self, proof: pill_proto::client::DeviceProof, nonce: String) -> Fut<'_, Result<Option<Who>, String>> {
        let _ = (proof, nonce);
        Box::pin(async { Ok(None) })
    }

    /// The public half of the key `device` proves itself with from now on,
    /// from a line of its own, with its own token: whoever keeps it checks
    /// that. A hub that keeps none says so.
    fn keep_key(&self, device: Option<String>, key: pill_proto::client::DeviceKeyAdd) -> Fut<'_, pill_proto::client::DeviceKeyKept> {
        let _ = (device, key);
        Box::pin(async { pill_proto::client::DeviceKeyKept { error: Some("this hub keeps no device keys".into()), ..Default::default() } })
    }

    /// Pairs a device with a pairing link's token: the device, with its own
    /// token, or why not. A hub that pairs none by link says so. A hub that
    /// asks a member first says so through `waits` while the screen waits;
    /// the future is dropped when the screen goes away. A link found good is
    /// said so ([`PairWaits::let_in`]) before it is spent.
    fn pair(&self, pair: pill_proto::client::Pair, waits: PairWaits) -> Fut<'_, Result<pill_proto::client::Paired, String>> {
        let _ = (pair, waits);
        Box::pin(async { Err("this hub pairs no device by link".to_owned()) })
    }

    /// A `secrets.pill.link` form's frame (VC-1): its spec, or the secret
    /// typed in, answered; never a device's line. A hub that takes no
    /// forms says so.
    fn secret_intake(&self, frame: pill_proto::vault::SecretIntake) -> Fut<'_, pill_proto::vault::SecretIntakeReply> {
        let _ = frame;
        Box::pin(async { pill_proto::vault::SecretIntakeReply::refused("this hub takes no secret forms") })
    }

    /// What a device that just connected is told beside its welcome, of
    /// things kept in no row: each frame `push`ed to its line alone, after
    /// the welcome. Its line is among the member's by now
    /// ([`crate::Feed::to_member`]), so what changes from here on reaches it
    /// too. Never waits.
    fn greet(&self, member: &MemberId, push: &mut dyn FnMut(&pill_proto::client::FeedFrame)) {
        let _ = (member, push);
    }

    /// What a member's device that just put `thread` on screen is told beside
    /// its pieces, of things kept in no row: each frame goes to its line
    /// alone, while it still has the thread open. Its line is among those the
    /// thread is told to by now ([`crate::Feed::to_viewers`]), so what
    /// changes from here on reaches it too.
    fn opened(&self, member: MemberId, thread: ThreadId) -> Fut<'_, Vec<pill_proto::client::FeedFrame>> {
        let _ = (member, thread);
        Box::pin(async { Vec::new() })
    }

    /// A device's line had something from it: the device is in use now. Said
    /// at most once every [`crate::Config::seen_every`] for a line, and never
    /// for its hello, which [`Devices::who`] is asked of. Never waits. A hub
    /// that keeps no such time lets it go.
    fn seen(&self, device: &str) {
        let _ = device;
    }

    /// What a device's line says of its notifications: whether it is in
    /// use (`focus`, and an unfocus when the line closes), and its push
    /// registration (`register_push`, `unregister_push`). `device` is the
    /// device the line belongs to, as the hub names it, and `line` the line
    /// itself (a device may have several, each in use or not). Only from a
    /// line that negotiated `notifications_v1`. A hub that keeps no
    /// notifications lets it go.
    fn notifications(&self, member: MemberId, device: Option<String>, line: u64, frame: DeviceNotice) -> Fut<'_, ()> {
        let _ = (member, device, line, frame);
        Box::pin(async {})
    }
}

/// What a device's line says of its notifications ([`Devices::notifications`]).
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceNotice {
    /// In use or not; a line that closes is no longer in use.
    Focus(pill_proto::notifications::Focus),
    /// It takes pushes: its token and its key, never logged.
    RegisterPush(pill_proto::notifications::RegisterPush),
    /// It takes no more pushes.
    UnregisterPush,
}

/// The line of a pairing screen, as the hub pairs it: let in once its link is
/// known to be a good one, and told while it waits for a member's approval
/// (each is sent to it as a `pair_waiting` frame).
pub struct PairWaits {
    told: mpsc::UnboundedSender<pill_proto::client::PairWaiting>,
    line: Mutex<Line>,
}

/// What a pairing screen's line is held by until it is let in.
struct Line {
    held: Option<Box<dyn crate::Held>>,
    /// It was taken back before that: the line is on its way out.
    out: bool,
}

impl PairWaits {
    /// Waits told to the returned receiver, of a line nothing holds: for tests.
    pub fn new() -> (PairWaits, mpsc::UnboundedReceiver<pill_proto::client::PairWaiting>) {
        PairWaits::held(None)
    }

    /// Waits told to the returned receiver, of a line held by `held`.
    pub fn held(held: Option<Box<dyn crate::Held>>) -> (PairWaits, mpsc::UnboundedReceiver<pill_proto::client::PairWaiting>) {
        let (told, waiting) = mpsc::unbounded_channel();
        (PairWaits { told, line: Mutex::new(Line { held, out: false }) }, waiting)
    }

    /// The link is a good one: the line is no stranger's, and is never closed
    /// to make room from now on. Asked before anything is done with the link,
    /// so one spent is always answered. False where the line was given up
    /// before this: the link is left as it is.
    #[must_use]
    pub fn let_in(&self) -> bool {
        let mut line = self.line.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(held) = line.held.take() {
            line.out = !held.let_in();
        }
        !line.out
    }

    /// Tells the screen it waits, until `expires_at`.
    pub fn say(&self, waiting: pill_proto::client::PairWaiting) {
        let _ = self.told.send(waiting);
    }
}

/// The way in for a member's commands.
pub trait Commands: Send + Sync + 'static {
    /// Applies a command. The feed has set its actor to the member the
    /// connection belongs to. It is checked, applied and committed before
    /// this returns.
    fn apply(&self, command: Envelope) -> Fut<'_, Result<Applied, Rejected>>;

    /// A member's command that is no record command and never written
    /// (the hub's own, such as `integration.extension_pair`): `Some` with
    /// its answer when this side takes it, `None` to read it as a record
    /// command. Asked first, before the name is read as one.
    fn send_unrecorded(&self, member: MemberId, id: String, name: String, args: serde_json::Value, expect: Vec<pill_proto::Expect>) -> Fut<'_, Option<Result<Applied, Rejected>>> {
        let _ = (member, id, name, args, expect);
        Box::pin(async { None })
    }

    /// [`Commands::send_unrecorded`], sent on the client's line `line` (as
    /// [`Rows::ask_on`] is given), for what lasts only as long as that line.
    fn send_unrecorded_on(&self, line: u64, member: MemberId, id: String, name: String, args: serde_json::Value, expect: Vec<pill_proto::Expect>) -> Fut<'_, Option<Result<Applied, Rejected>>> {
        let _ = line;
        self.send_unrecorded(member, id, name, args, expect)
    }
}

/// Everything the feed is given when it starts.
#[derive(Clone)]
pub struct Needs {
    pub rows: Arc<dyn Rows>,
    pub pieces: Arc<dyn Pieces>,
    pub devices: Arc<dyn Devices>,
    pub commands: Arc<dyn Commands>,
}
