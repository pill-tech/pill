//! What the optional Vault password unlocks, and for whom (VP-1, wiki
//! `security/vault-password-unlock`): one item for one use by one thread
//! ([`Unlocks`]' leases), and Settings while it is open (its sessions);
//! and the owner's commands that set, change, use and turn off the
//! password (`vault.password_*`, `vault.settings_*`, `vault.unlock_for_ask`,
//! and `vault.replace_secret_for_ask`, which leaves no unlock behind it).
//!
//! All of it is in this process's memory alone: never in the record,
//! `keys.db`, a transcript or a log. A restart, a changed password and the
//! password turned off each end every unlock.
//!
//! - A **lease** holds one item's value and nothing that opens another:
//!   the vault's key is wiped as soon as that one item is opened. It is
//!   bound to the ask and part the owner said yes to, the thread that
//!   asked (a spend's: any thread of its project that names the ask), the
//!   item and the use, and ends unused after four hours. A code and a job's
//!   variable take it whole, once; a card's or a login's fill makes it one
//!   checkout or sign-in with the first field a page may have read: the same
//!   tab of the same machine, at most [`crate::vault::SPEND_FILLS_MOST`]
//!   fields within [`crate::vault::SPEND_CHECKOUT_MS`]. A fill holds one of
//!   those fields, and its tab, from right before it is sent
//!   ([`FillLeaseGuard`]), and gives both back only where the value is known
//!   to have reached no page ([`Ended`]). Its ask is read again at each use: withdrawn, or its yes taken back, it is
//!   gone; so it is once its item is kept anew or let go.
//! - A **Settings session** holds the vault's key for the owner's own
//!   screen, by a token only that screen has, until 15 minutes pass unused.
//!   It shows and changes what is kept; no thread's use reads it.
//!
//! Each holds only under the lock whose password opened it
//! (`LockRow::lock_gen`): a password checked before a change, its work done
//! after, gives nothing.
//!
//! With a password on, no grant uses an item without the owner: a blanket
//! one waits, and works again once the password is off.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use pill_proto::vault::{
    OneTimeSecret, SecretKind, VaultLockSettings, VaultUnlockAction, VAULT_PASSWORD_FEATURE, VAULT_SETTINGS_IDLE_MS, VAULT_SETTINGS_TOKEN_PREFIX, VAULT_UNLOCK_THROUGH, VAULT_UNLOCK_TTL_MS,
};
use pill_proto::{
    Actor, AnswerValue, Applied, Ask, AskId, AskState, AskUnlockKind, Command, Envelope, EventKind, Member, MemberId, MemberRole, Millis, Output, PartSpec, ProjectId, Rejected, RowKind, ThreadId, Workspace, WORKSPACE_KEY,
};
use zeroize::Zeroizing;

use crate::keys::is_unread_err;
use crate::keys::vault_lock::{is_vault_locked_err, password_ok, vault_locked_err, LockRow, Locked, OpenFailed, Proof, Tries, VaultSecretKey, ALREADY_ON, LOCK_CHANGED, NOT_ON, VAULT_LOCKED};
use crate::keys::{Keys, Typed};
use crate::record::Record;
use crate::vault::{gone_upstream, SPEND_CHECKOUT_MS, SPEND_FILLS_MOST, SPEND_PRE_ENTRY_REFUSALS_MOST};
use crate::way_in::WayIn;

/// Keeps each waiting `vault_unlock` part's kind its item's own: it is
/// stamped as the part is raised, and the item may be saved as another kind
/// while the part waits. Looked over once at the start (an item saved as the
/// hub stopped), then for each item [`Keys::on_secret_change`] names, by
/// whichever way it was written, and each ask raised or taken back (its item
/// saved as it was stamped, or once it was answered).
///
/// Only what is shown: an unlock reads the item's kind for itself. And only
/// to an asker that may still know of the item, as when it was raised.
pub(crate) fn listen(way: &Arc<WayIn>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Moved>();
    let _ = tx.send(Moved::All);
    let asked = tx.clone();
    way.record.subscribe(move |events| {
        for event in events {
            if event.row.kind == RowKind::Ask && matches!(event.kind, EventKind::AskRaised | EventKind::AskTakenBack) {
                let _ = asked.send(Moved::Ask(event.row.id.clone()));
            }
        }
    });
    way.keys.on_secret_change(move |name| {
        let _ = tx.send(Moved::Item(name.to_owned()));
    });
    let weak = Arc::downgrade(way);
    tokio::spawn(async move {
        while let Some(first) = rx.recv().await {
            let Some(way) = weak.upgrade() else { return };
            // Many at once (a sync, a password turned on) are one look.
            let mut moved = vec![first];
            while let Ok(next) = rx.try_recv() {
                moved.push(next);
            }
            way.unlock_kinds_shown(&moved).await;
        }
    });
}

/// What [`listen`] heard may leave a waiting unlock saying another kind.
enum Moved {
    All,
    /// An ask, by its id.
    Ask(String),
    /// An item, by the name it is kept under.
    Item(String),
}

/// Passwords hashed at once: each takes 64 MiB, so a burst of guesses waits
/// rather than taking the machine's memory.
const HASHING_AT_ONCE: usize = 2;
/// Wrong ones in a row before each next try waits.
pub(crate) const FREE_TRIES: u32 = 5;
/// The longest a try waits after a wrong one.
pub(crate) const WAIT_MOST_MS: Millis = 30_000;
/// The most Settings screens open at once.
const SESSIONS_MOST: usize = 8;
/// The most unlocks waiting to be used at once.
const LEASES_MOST: usize = 256;
/// How long a secret kept outside the lock is left so before it is taken
/// for one nothing signs in with: an account being added keeps its key
/// first and its row after.
const STRAY_AFTER_MS: Millis = 10 * 60 * 1000;
/// The longest a look at the backups is put off after ones that failed.
const BACKUPS_AGAIN_MOST_MS: Millis = 60 * 60 * 1000;
/// How often the record is told how the lock stands before it is left to
/// the next minute's tick, and how long between.
const NOTE_TRIES: u32 = 3;
const NOTE_AGAIN: std::time::Duration = std::time::Duration::from_millis(100);

/// What a wrong password, or recovery key, is told.
pub const WRONG: &str = "that is not the Vault password";
pub const WRONG_RECOVERY: &str = "that is not the recovery key";
/// Settings' Vault is not unlocked, or its unlock ended.
pub const SETTINGS_LOCKED: &str = "Settings' Vault is locked: unlock it with the Vault password first";

/// Whether this hub offers its threads and screens the Vault password:
/// where one may be set ([`crate::Config::offers_vault_password`]), and
/// wherever one is set already, so a locked vault can always be opened.
pub fn offered(config: &crate::Config, keys: &Keys) -> bool {
    config.offers_vault_password() || keys.vault_lock_on()
}

/// What this hub's welcome says it offers (`features`, its table's
/// [`crate::Config::resolve_advertised_features`]), with the Vault password
/// wherever it is [`offered`].
pub fn advertised(mut features: Vec<String>, config: &crate::Config, keys: &Keys) -> Vec<String> {
    if offered(config, keys) && !features.iter().any(|feature| feature == VAULT_PASSWORD_FEATURE) {
        features.push(VAULT_PASSWORD_FEATURE.to_owned());
    }
    features
}

// ---------------------------------------------------------------- leases

/// What a lease hands over.
pub(crate) enum Material {
    /// The one item's value, wiped when dropped.
    Value(Zeroizing<String>),
    /// An item whose manager keeps its value: fetched from it at the use.
    Jit,
}

/// The one tab on one machine a checkout or a sign-in is filled in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub node: String,
    pub target: String,
}

impl Place {
    /// Whether it is the same tab: one is known by its id whatever its case.
    pub(crate) fn is(&self, other: &Place) -> bool {
        self.node == other.node && self.target.eq_ignore_ascii_case(&other.target)
    }
}

/// The checkout or sign-in a fill's unlock became with the first field
/// counted: every other field goes to the same tab, before `until`.
#[derive(Clone, Debug)]
struct Checkout {
    place: Place,
    until: Millis,
}

/// One item unlocked for one use by one thread, or, a spend's, by the
/// threads of its project.
pub(crate) struct Lease {
    /// Its own number: a part's next unlock is never taken for it.
    instance: u64,
    pub ask: AskId,
    pub part: String,
    /// The thread that asked; none for a spend its project raised outside
    /// a thread, which any thread of that project uses by naming the ask.
    pub thread: Option<ThreadId>,
    pub project: Option<ProjectId>,
    /// Whether another thread of `project` uses it too, by naming the ask:
    /// an approved `spend`'s, raised by a thread of that project
    /// ([`crate::vault::spends_shared`]). Never a `vault_unlock` part's.
    pub shared: bool,
    pub secret: String,
    /// The version it was opened at: kept anew since, it is another secret.
    pub version: u64,
    /// Never `use`: made its kind's own as it was unlocked.
    pub action: VaultUnlockAction,
    pub material: Material,
    /// The lock whose password opened it.
    pub lock_gen: i64,
    pub expires_at: Millis,
    /// The fields counted: filled, or that a page may have read.
    pub fills: u32,
    /// The fills given back that a machine refused before anything of the
    /// value reached a page: past [`SPEND_PRE_ENTRY_REFUSALS_MOST`], the next
    /// ones are counted.
    refusals: u32,
    checkout: Option<Checkout>,
    /// The fills sent to a machine and not yet answered, each held by its
    /// [`FillLeaseGuard`], and the one tab they are all in.
    in_flight: u32,
    in_flight_place: Option<Place>,
}

impl Lease {
    fn is(&self, id: &LeaseId) -> bool {
        self.instance == id.instance && self.ask == id.ask && self.part == id.part
    }

    fn id(&self) -> LeaseId {
        let shared_in = if self.shared || self.thread.is_none() { self.project.clone() } else { None };
        LeaseId { instance: self.instance, ask: self.ask.clone(), part: self.part.clone(), shared_in }
    }

    /// Its four hours are to begin it in: a checkout begun in them has its
    /// own window whole, past their end or not.
    fn lapsed(&self, now: Millis) -> bool {
        self.checkout.as_ref().map_or(self.expires_at, |checkout| checkout.until) <= now
    }

    /// Whether it is let go by its clock. One that lapsed before a checkout
    /// began in it is kept, for no other fill, until those sent in time are
    /// settled: none of them begins a checkout any more.
    fn over(&self, now: Millis) -> bool {
        self.lapsed(now) && (self.checkout.is_some() || self.in_flight == 0)
    }

    /// Whether it is a card's or a login's fill's, used field by field.
    fn fills_a_page(&self) -> bool {
        matches!(self.action, VaultUnlockAction::CardFill | VaultUnlockAction::LoginFill)
    }

    /// Whether every field it allows is counted, or being filled now. As its
    /// last one counted lets it go, some of one that stands are being filled.
    fn spoken_for(&self) -> bool {
        self.fills.saturating_add(self.in_flight) >= SPEND_FILLS_MOST
    }

    /// Whether it is for this use, wherever a fill already took it.
    fn serves(&self, wanted: &Use<'_>, now: Millis) -> bool {
        // Its project's, by its ask alone: another purchase's is never taken
        // for this one.
        let of_project = || wanted.ask.is_some() && self.project.is_some() && self.project.as_ref() == wanted.project;
        let own = match &self.thread {
            Some(asker) => asker == wanted.thread || (self.shared && of_project()),
            None => of_project(),
        };
        own && self.secret == wanted.secret && self.action == wanted.action && wanted.ask.is_none_or(|ask| self.ask == *ask) && wanted.part.is_none_or(|part| self.part == part) && !self.lapsed(now)
    }

    /// Whether a checkout in another tab than `place` took it, or a fill
    /// being made in one holds it. A use that names no tab is not told so
    /// here: it is refused when it is used.
    fn elsewhere(&self, place: Option<&Place>) -> bool {
        let its = self.checkout.as_ref().map(|checkout| &checkout.place).or(self.in_flight_place.as_ref());
        place.is_some_and(|place| its.is_some_and(|its| its != place))
    }
}

/// How a use that was held ended, for what it is counted against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// It never left the hub: as if never asked.
    Unsent,
    /// The machine refused it before anything of the value reached a page
    /// ([`pill_proto::vault::is_pre_entry_fill_error`]): given back, the
    /// first [`SPEND_PRE_ENTRY_REFUSALS_MOST`] times.
    Refused,
    /// It was made, or may have been: counted.
    Made,
}

/// One field of a fill's unlock, held while a machine fills it. Dropped
/// before it is sent ([`FillLeaseGuard::sent`]), it goes back as if never
/// asked; dropped after (its caller gone), it is counted, for the page may
/// have read the value.
#[must_use = "dropped unsent, the field it holds is given back"]
pub(crate) struct FillLeaseGuard<'a> {
    unlocks: &'a Unlocks,
    clock: &'a dyn crate::Clock,
    id: LeaseId,
    place: Place,
    sent: bool,
    settled: bool,
}

impl FillLeaseGuard<'_> {
    /// It goes to the machine now.
    pub(crate) fn sent(&mut self) {
        self.sent = true;
    }

    /// It ended so: whether it was counted.
    pub(crate) fn settle(mut self, ended: Ended) -> bool {
        self.settled = true;
        self.unlocks.fill_settled(&self.id, &self.place, ended, self.clock.now())
    }
}

impl Drop for FillLeaseGuard<'_> {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        if self.unlocks.fill_settled(&self.id, &self.place, if self.sent { Ended::Made } else { Ended::Unsent }, self.clock.now()) {
            eprintln!("pill-hub: a fill for ask {} part {:?} was let go once sent, counted as filled", self.id.ask, self.id.part);
        }
    }
}

/// One use of an item, as a thread asks for it.
#[derive(Clone, Copy)]
pub(crate) struct Use<'a> {
    pub thread: &'a ThreadId,
    pub project: Option<&'a ProjectId>,
    pub secret: &'a str,
    pub action: VaultUnlockAction,
    pub ask: Option<&'a AskId>,
    /// Which part of `ask`, where it may hold several.
    pub part: Option<&'a str>,
    /// Where a fill types it. None for a use that is no fill.
    pub place: Option<&'a Place>,
}

/// Settings, unlocked on one screen of the owner's.
struct Session {
    member: MemberId,
    /// The token's digest alone.
    token: String,
    key: Arc<VaultSecretKey>,
    expires_at: Millis,
}

#[derive(Default)]
struct State {
    leases: Vec<Lease>,
    sessions: Vec<Session>,
    /// The last lease's number.
    given: u64,
}

/// Where a password came from, as a notice says it. Wrong ones are counted
/// together wherever they were typed ([`Keys::vault_try`]): a guess gets no
/// more tries for being spread over the app and its links. One link has few
/// of them, and the longest they hold the owner up is [`WAIT_MOST_MS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypedIn {
    App,
    Link,
}

impl TypedIn {
    /// Where, as a notice says it.
    pub(crate) fn said(self) -> &'static str {
        match self {
            TypedIn::App => "in the app",
            TypedIn::Link => "on a link",
        }
    }
}

/// Which lease a use is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeaseId {
    instance: u64,
    pub ask: AskId,
    pub part: String,
    /// The project whose threads share it, as its ask was in it when it was
    /// unlocked. None: its asker's alone.
    shared_in: Option<ProjectId>,
}

/// Why an unlock was not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotUsed {
    /// Used up, ended, lapsed, or for a secret or a lock changed since.
    Gone,
    /// A fill's unlock, taken by a checkout in another tab.
    Elsewhere,
    /// A fill's unlock, each field it has left being filled now.
    Busy,
}

impl NotUsed {
    pub(crate) fn said(self, secret: &str) -> String {
        match self {
            NotUsed::Gone => vault_locked_err(secret),
            NotUsed::Elsewhere => format!("{VAULT_LOCKED}: `{secret}`'s unlock is for the one tab it was first typed in; another checkout or sign-in needs an ask of its own"),
            NotUsed::Busy => format!("`{secret}` is being filled now, try again"),
        }
    }
}

/// The asks being unlocked now, each with its turn, by the ask's id.
type Turns = HashMap<String, Weak<tokio::sync::Mutex<()>>>;

/// Every unlock there is now. In memory alone.
///
/// Locks are taken in one order: `keys.db`'s, then `state`. Nothing here
/// reads `keys.db` while it holds `state`.
pub(crate) struct Unlocks {
    state: Mutex<State>,
    /// Held by the one try of a password being checked, from reading how
    /// many were wrong to counting it.
    trying: Arc<tokio::sync::Mutex<()>>,
    hashing: Arc<tokio::sync::Semaphore>,
    turns: Mutex<Turns>,
    /// How many looks at the backups in a row failed, and when the next is.
    backups: Mutex<(u32, Millis)>,
    /// Held while the record is told how the lock stands, so an older word
    /// is never written after a newer one.
    noting: tokio::sync::Mutex<()>,
    /// The hub's clock, for a use that has none of its own (a job's).
    clock: OnceLock<Arc<dyn crate::Clock>>,
    /// The next try is held here, counted and not yet checked: it says so
    /// on the one, and goes on once the other is sent to or dropped.
    #[cfg(test)]
    held: Mutex<Option<(tokio::sync::oneshot::Sender<()>, tokio::sync::oneshot::Receiver<()>)>>,
}

impl Default for Unlocks {
    fn default() -> Unlocks {
        Unlocks { state: Mutex::default(), trying: Arc::default(), hashing: Arc::new(tokio::sync::Semaphore::new(HASHING_AT_ONCE)), turns: Mutex::default(), backups: Mutex::default(), noting: tokio::sync::Mutex::default(), clock: OnceLock::new(), #[cfg(test)] held: Mutex::default() }
    }
}

impl std::fmt::Debug for Unlocks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state();
        f.debug_struct("Unlocks").field("leases", &state.leases.len()).field("sessions", &state.sessions.len()).finish()
    }
}

impl Unlocks {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The hub's clock from now on: what every unlock's time is told by.
    pub(crate) fn use_clock(&self, clock: Arc<dyn crate::Clock>) {
        let _ = self.clock.set(clock);
    }

    /// Holds the next try once it is counted, before its password is checked:
    /// told when it is there, and let go by a send or a drop.
    #[cfg(test)]
    fn hold_next_try(&self) -> (tokio::sync::oneshot::Receiver<()>, tokio::sync::oneshot::Sender<()>) {
        let (begun, started) = tokio::sync::oneshot::channel();
        let (finish, finished) = tokio::sync::oneshot::channel();
        *self.held.lock().unwrap() = Some((begun, finished));
        (started, finish)
    }

    fn now(&self) -> Option<Millis> {
        self.clock.get().map(|clock| clock.now())
    }

    /// One of the [`HASHING_AT_ONCE`] slots passwords are hashed in, once
    /// one is free.
    async fn hashing_slot(&self) -> Result<tokio::sync::OwnedSemaphorePermit, String> {
        self.hashing.clone().acquire_owned().await.map_err(|_| "the hub is stopping".to_owned())
    }

    /// The turn of one ask's unlocks: from reading what it is for to its
    /// answer, one at a time, so two at once never each give one.
    pub(crate) async fn turn(&self, ask: &AskId) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = {
            let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
            turns.retain(|_, turn| turn.strong_count() > 0);
            match turns.get(ask.as_str()).and_then(Weak::upgrade) {
                Some(turn) => turn,
                None => {
                    let turn = Arc::new(tokio::sync::Mutex::new(()));
                    turns.insert(ask.to_string(), Arc::downgrade(&turn));
                    turn
                }
            }
        };
        turn.lock_owned().await
    }

    /// Whether the backups are looked at now ([`Keys::vault_backups_refreshed`]):
    /// not while a look that failed is backed off from. A clock set back
    /// never puts it off for longer than [`BACKUPS_AGAIN_MOST_MS`].
    fn backups_due(&self, now: Millis) -> bool {
        let (_, next) = *self.backups.lock().unwrap_or_else(PoisonError::into_inner);
        next <= now || next - now > BACKUPS_AGAIN_MOST_MS
    }

    /// Notes how a look went: in how long the next is, twice as long after
    /// each that fails.
    fn backups_looked_at(&self, went: bool, now: Millis) -> Millis {
        let mut backups = self.backups.lock().unwrap_or_else(PoisonError::into_inner);
        let failed = if went { 0 } else { backups.0.saturating_add(1) };
        let wait = if went { 0 } else { (60_000 << failed.min(10)).min(BACKUPS_AGAIN_MOST_MS) };
        *backups = (failed, now + wait);
        wait
    }

    /// Ends every unlock, each value and key wiped as it goes.
    pub(crate) fn clear(&self) {
        let mut state = self.state();
        state.leases.clear();
        state.sessions.clear();
    }

    /// Lets go what has lapsed.
    pub(crate) fn purge(&self, now: Millis) {
        let mut state = self.state();
        state.leases.retain(|lease| !lease.over(now));
        state.sessions.retain(|session| session.expires_at > now);
    }

    /// Ends whatever an ask unlocked: it was withdrawn, or its yes taken
    /// back.
    pub(crate) fn revoke_ask(&self, ask: &str) {
        self.state().leases.retain(|lease| lease.ask.as_str() != ask);
    }

    /// Ends whatever was unlocked of a secret: it was kept anew or let go.
    pub(crate) fn revoke_secret(&self, secret: &str) {
        self.state().leases.retain(|lease| lease.secret != secret);
    }

    /// Ends this one unlock, never its part's next.
    fn revoke(&self, id: &LeaseId) {
        self.state().leases.retain(|lease| !lease.is(id));
    }

    /// Keeps a lease, in place of any its part gave before: one unlock of
    /// an ask is under way at a time ([`Unlocks::turn`]), so one there still
    /// is of a yes taken back. Called only while its lock still stands
    /// ([`Keys::while_lock_is`]).
    fn grant(&self, mut lease: Lease, now: Millis) -> LeaseId {
        self.purge(now);
        let mut state = self.state();
        state.given += 1;
        lease.instance = state.given;
        let id = lease.id();
        state.keep(lease);
        id
    }

    /// The leases for one use, oldest first; or that there is one, taken by
    /// a checkout in another tab, or with each field it has left being
    /// filled now.
    fn serving(&self, wanted: &Use<'_>, now: Millis) -> Result<Vec<LeaseId>, NotUsed> {
        let state = self.state();
        let (here, elsewhere): (Vec<&Lease>, Vec<&Lease>) = state.leases.iter().filter(|lease| lease.serves(wanted, now)).partition(|lease| !lease.elsewhere(wanted.place));
        let (busy, here): (Vec<&Lease>, Vec<&Lease>) = here.into_iter().partition(|lease| lease.spoken_for());
        if here.is_empty() && !busy.is_empty() {
            return Err(NotUsed::Busy);
        }
        if here.is_empty() && !elsewhere.is_empty() {
            return Err(NotUsed::Elsewhere);
        }
        Ok(here.into_iter().map(Lease::id).collect())
    }

    /// Every lease there is.
    fn ids(&self) -> Vec<LeaseId> {
        self.state().leases.iter().map(Lease::id).collect()
    }

    /// Whether a lease's item is its manager's to fetch.
    pub(crate) fn is_jit(&self, id: &LeaseId) -> bool {
        self.state().leases.iter().any(|lease| lease.is(id) && matches!(lease.material, Material::Jit))
    }

    /// Which lease `id` is, still good under this lock and at this version;
    /// one that is not is let go.
    fn standing(state: &mut State, id: &LeaseId, lock_gen: i64, version: u64, now: Millis) -> Result<usize, NotUsed> {
        let at = state.leases.iter().position(|lease| lease.is(id)).ok_or(NotUsed::Gone)?;
        let lease = &state.leases[at];
        let changed = lease.lock_gen != lock_gen || lease.version != version;
        if changed || lease.lapsed(now) {
            if changed || lease.over(now) {
                state.leases.remove(at);
            }
            return Err(NotUsed::Gone);
        }
        Ok(at)
    }

    /// Takes a lease whole, once: a code's or a variable's. Never a fill's,
    /// which names its tab ([`Unlocks::use_fill_reserve`]).
    fn use_now(&self, id: &LeaseId, lock_gen: i64, version: u64, now: Millis) -> Result<Material, NotUsed> {
        let mut state = self.state();
        let at = Self::standing(&mut state, id, lock_gen, version, now)?;
        if state.leases[at].fills_a_page() {
            return Err(NotUsed::Elsewhere);
        }
        Ok(state.leases.remove(at).material)
    }

    /// Holds one field of a fill's lease for `place`, right before it is
    /// sent to a machine: refused when [`SPEND_FILLS_MOST`] are counted or
    /// held, and in another tab than the one filled, or being filled, all in
    /// one step: of two tabs at once, one has it and the other is refused.
    /// Whether it counts is said as it ends ([`FillLeaseGuard`]).
    fn use_fill_reserve<'a>(&'a self, id: &LeaseId, place: &Place, lock_gen: i64, version: u64, clock: &'a dyn crate::Clock) -> Result<(Material, FillLeaseGuard<'a>), NotUsed> {
        let mut state = self.state();
        let at = Self::standing(&mut state, id, lock_gen, version, clock.now())?;
        let lease = &mut state.leases[at];
        if !lease.fills_a_page() {
            return Err(NotUsed::Gone);
        }
        if lease.elsewhere(Some(place)) {
            return Err(NotUsed::Elsewhere);
        }
        if lease.spoken_for() {
            return Err(NotUsed::Busy);
        }
        lease.in_flight += 1;
        lease.in_flight_place = Some(place.clone());
        let material = match &lease.material {
            Material::Value(value) => Material::Value(value.clone()),
            Material::Jit => Material::Jit,
        };
        Ok((material, FillLeaseGuard { unlocks: self, clock, id: id.clone(), place: place.clone(), sent: false, settled: false }))
    }

    /// One held field of a lease ended so at `now`: whether it is counted.
    /// The first that is begins the checkout, unless its four hours are over
    /// by then. A lease ended meanwhile (its ask withdrawn, its secret
    /// changed) is not there to settle.
    fn fill_settled(&self, id: &LeaseId, place: &Place, ended: Ended, now: Millis) -> bool {
        let mut state = self.state();
        let Some(at) = state.leases.iter().position(|lease| lease.is(id)) else { return ended == Ended::Made };
        let lease = &mut state.leases[at];
        lease.in_flight = lease.in_flight.saturating_sub(1);
        let counted = match ended {
            Ended::Unsent => false,
            Ended::Refused if lease.refusals < SPEND_PRE_ENTRY_REFUSALS_MOST => {
                lease.refusals += 1;
                false
            }
            Ended::Refused | Ended::Made => true,
        };
        if counted {
            lease.fills = lease.fills.saturating_add(1);
            if lease.checkout.is_none() && now < lease.expires_at {
                lease.checkout = Some(Checkout { place: place.clone(), until: now + SPEND_CHECKOUT_MS });
            }
        }
        if lease.in_flight == 0 {
            lease.in_flight_place = None;
            if lease.fills >= SPEND_FILLS_MOST {
                state.leases.remove(at);
            }
        }
        counted
    }

    /// Takes every one of `ids` whole, in one step, or none of them: two
    /// jobs at once are never given one unlock.
    fn take_all(&self, ids: &[LeaseId], now: Millis) -> Option<Vec<Lease>> {
        let mut state = self.state();
        if !ids.iter().all(|id| state.leases.iter().any(|lease| lease.is(id) && !lease.lapsed(now))) {
            return None;
        }
        let mut taken = Vec::with_capacity(ids.len());
        for id in ids {
            let at = state.leases.iter().position(|lease| lease.is(id))?;
            taken.push(state.leases.remove(at));
        }
        Some(taken)
    }

    // ------------------------------------------------- Settings' session

    fn open_session(&self, member: MemberId, key: VaultSecretKey, token: &OneTimeSecret, now: Millis) -> Millis {
        let expires_at = now + VAULT_SETTINGS_IDLE_MS;
        self.purge(now);
        let mut state = self.state();
        if state.sessions.len() >= SESSIONS_MOST {
            state.sessions.remove(0);
        }
        state.sessions.push(Session { member, token: crate::keys::digest(token.expose()), key: Arc::new(key), expires_at });
        expires_at
    }

    /// `member`'s session under `token`: until when it lasts, moved on by
    /// `used` as Settings is used, and the vault's key it holds. None when
    /// it is no session of his now.
    fn session(&self, member: &MemberId, token: &str, now: Millis, used: bool) -> Option<(Millis, Arc<VaultSecretKey>)> {
        let digest = crate::keys::digest(token.trim());
        let mut state = self.state();
        state.sessions.retain(|session| session.expires_at > now);
        let session = state.sessions.iter_mut().find(|session| session.token == digest && session.member == *member)?;
        if used {
            session.expires_at = now + VAULT_SETTINGS_IDLE_MS;
        }
        Some((session.expires_at, session.key.clone()))
    }

    fn end_sessions(&self, member: &MemberId, token: Option<&str>) {
        let digest = token.map(|token| crate::keys::digest(token.trim()));
        self.state().sessions.retain(|session| session.member != *member || digest.as_ref().is_some_and(|digest| session.token != *digest));
    }
}

impl State {
    /// Keeps a lease as its part's only one, within [`LEASES_MOST`].
    fn keep(&mut self, lease: Lease) {
        self.leases.retain(|kept| !(kept.ask == lease.ask && kept.part == lease.part));
        if self.leases.len() >= LEASES_MOST {
            self.leases.remove(0);
        }
        self.leases.push(lease);
    }
}

// ------------------------------------------------------- opening the vault

/// Why the vault was not opened.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NotOpened {
    /// Not the password (or the recovery key): counted.
    Wrong { recovery: bool },
    /// Too many wrong ones: not tried, not counted.
    Wait { ms: Millis },
    /// Not tried for another reason.
    Other(Rejected),
}

impl NotOpened {
    pub(crate) fn said(&self) -> String {
        match self {
            NotOpened::Wrong { recovery: false } => WRONG.to_owned(),
            NotOpened::Wrong { recovery: true } => WRONG_RECOVERY.to_owned(),
            NotOpened::Wait { ms } => format!("too many wrong passwords: try again in {} seconds", (ms + 999) / 1000),
            NotOpened::Other(rejected) => crate::secret_intake::said(rejected),
        }
    }
}

impl From<NotOpened> for Rejected {
    fn from(why: NotOpened) -> Rejected {
        match why {
            NotOpened::Other(rejected) => rejected,
            why => Rejected::not_allowed(why.said()),
        }
    }
}

/// An item its asker may not know of, or that is not there: told alike.
fn not_kept(secret: &str) -> Rejected {
    Rejected::invalid(format!("nothing is kept under `{secret}` that this ask's work reaches: name one `secrets_list` lists"))
}

/// The item `part` asks to unlock, and for what use: a `vault_unlock`'s, or
/// the card of a spend or a `card_save`.
pub(crate) fn unlocks_item(part: &pill_proto::ask::Part) -> Option<(&str, VaultUnlockAction)> {
    match &part.spec {
        PartSpec::VaultUnlock { secret, action, .. } => Some((secret.trim(), *action)),
        PartSpec::Spend { card: Some(card), .. } | PartSpec::CardSave { card, .. } => Some((card.trim(), VaultUnlockAction::CardFill)),
        _ => None,
    }
}

fn failed(error: impl std::fmt::Display) -> Rejected {
    Rejected::Failed { error: error.to_string() }
}

/// What a change of the lock was refused with: one it lost to another
/// change is a conflict, tried again; the rest are failures.
fn lock_refused(why: String) -> Rejected {
    if why == ALREADY_ON || why == LOCK_CHANGED {
        Rejected::conflict(why)
    } else if why == NOT_ON {
        Rejected::invalid(why)
    } else {
        failed(why)
    }
}

/// The password, or the recovery key, as a command carries one: exactly
/// one of the two.
pub(crate) fn proof_of(password: Option<pill_proto::dictation::PastedKey>, recovery: Option<pill_proto::dictation::PastedKey>) -> Result<Proof, Rejected> {
    match (password, recovery) {
        (Some(password), None) => Ok(Proof::Password(Zeroizing::new(password.into_inner()))),
        (None, Some(key)) => Ok(Proof::Recovery(Zeroizing::new(key.into_inner()))),
        (Some(_), Some(_)) => Err(Rejected::invalid("give the Vault password or the recovery key, not both")),
        (None, None) => Err(Rejected::invalid("give the Vault password or the recovery key")),
    }
}

/// `work` run off the runtime in the hashing slot it holds (`slot`, with
/// whatever else is held until it is done): the slot goes
/// with it and comes back with what it made, so a caller gone meanwhile
/// frees it only once the work is done, never while it still runs.
async fn in_slot<T: Send + 'static, S: Send + 'static>(slot: S, work: impl FnOnce() -> T + Send + 'static) -> Result<(T, S), String> {
    tokio::task::spawn_blocking(move || (work(), slot)).await.map_err(|err| format!("the vault's lock could not be read: {err}"))
}

impl Keys {
    /// Heavy work on the vault's lock, off the runtime and at most
    /// [`HASHING_AT_ONCE`] at a time.
    async fn on_lock<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
        let slot = self.unlocks.hashing_slot().await?;
        in_slot(slot, work).await.map(|(done, _slot)| done)
    }

    /// Opens the vault: its lock as it was read, and its key, held by the
    /// caller for no longer than what it opens. The lock may be another by
    /// the time it is used: whatever is given on it is given through
    /// [`Keys::while_lock_is`]. A wrong try is counted, in `keys.db`; after
    /// [`FREE_TRIES`] in a row each next one waits, longer each time, however
    /// often the hub is started anew meanwhile.
    ///
    /// Refused while a move copies the hub, and once it has moved: a try
    /// counted here alone would be one more to guess with there. The move is
    /// held off only as the count is written, never while a password is
    /// checked.
    pub(crate) async fn vault_open(&self, proof: Proof, now: Millis) -> Result<Opened, NotOpened> {
        let broken = |err: String| NotOpened::Other(failed(err));
        // One at a time: tries sent all at once are each held to the wait
        // the ones before them earned.
        let turn = self.unlocks.trying.clone().lock_owned().await;
        let slot = self.unlocks.hashing_slot().await.map_err(broken)?;
        let lock = self.vault_lock_row().map_err(broken)?.ok_or_else(|| NotOpened::Other(Rejected::invalid(NOT_ON)))?;
        // The time its turn came, not the time it was sent: one that waited
        // is not measured by a clock from before the wait it is held to.
        let now = self.unlocks.now().map_or(now, |clock| clock.max(now));
        // Counted before it is checked: a caller gone, or a hub stopped,
        // before it is known to be wrong has had its try.
        let was = {
            let _writing = self.writing().await.map_err(NotOpened::Other)?;
            self.vault_try(now).map_err(broken)?.map_err(|ms| NotOpened::Wait { ms })?
        };
        let recovery = matches!(proof, Proof::Recovery(_));
        #[cfg(test)]
        let held = self.unlocks.held.lock().unwrap().take();
        // Both held on until the try is settled.
        let (opened, _held) = in_slot((turn, slot), move || {
            #[cfg(test)]
            if let Some((begun, finished)) = held {
                let _ = begun.send(());
                let _ = finished.blocking_recv();
            }
            lock.open(&proof).map(|key| Opened { lock, key })
        })
        .await
        .map_err(broken)?;
        match opened {
            Ok(opened) => {
                let _writing = self.writing().await.map_err(NotOpened::Other)?;
                self.vault_tries_are(Tries::default()).map_err(broken)?;
                Ok(opened)
            }
            Err(OpenFailed::Wrong) => Err(NotOpened::Wrong { recovery }),
            Err(OpenFailed::Broken(why)) => {
                let _writing = self.writing().await.map_err(NotOpened::Other)?;
                self.vault_tries_are(was).map_err(broken)?;
                Err(broken(why))
            }
        }
    }

    /// Unlocks Settings for one screen of `member`'s with a key the lock
    /// `lock_gen` gave: its token, and until when. Refused when that lock is
    /// no longer the one there is.
    pub(crate) fn settings_opened(&self, member: MemberId, key: VaultSecretKey, lock_gen: i64, now: Millis) -> Result<(OneTimeSecret, Millis), Rejected> {
        let token = OneTimeSecret(format!("{VAULT_SETTINGS_TOKEN_PREFIX}{}", crate::keys::random_hex(32).map_err(failed)?));
        let until = self.while_lock_is(lock_gen, || self.unlocks.open_session(member, key, &token, now)).ok_or_else(|| Rejected::conflict(LOCK_CHANGED))?;
        Ok((token, until))
    }

    /// Keeps a lease in one step with the lock and the version it was opened
    /// under. Refused, nothing kept, when either is another now.
    fn lease_granted(&self, lease: Lease, now: Millis) -> Result<LeaseId, Rejected> {
        let (secret, lock_gen, version) = (lease.secret.clone(), lease.lock_gen, lease.version);
        let granted = self.with_kept_version(&secret, |gen_now, version_now| {
            if gen_now != lock_gen {
                return Err(Rejected::conflict(LOCK_CHANGED));
            }
            if version_now != version {
                return Err(Rejected::conflict(format!("`{secret}` was changed meanwhile: unlock it again")));
            }
            Ok(self.unlocks.grant(lease, now))
        });
        granted.unwrap_or_else(|| Err(Rejected::conflict(LOCK_CHANGED)))
    }

    /// Uses an unlock once, whole, at the version its secret is kept at and
    /// under the lock there is, in one step with both.
    pub(crate) fn unlock_used(&self, id: &LeaseId, secret: &str, now: Millis) -> Result<Material, NotUsed> {
        self.with_kept_version(secret, |lock_gen, version| self.unlocks.use_now(id, lock_gen, version, now)).unwrap_or(Err(NotUsed::Gone))
    }

    /// Holds one field of a fill's unlock for the tab it is about to be
    /// typed in, as [`Keys::unlock_used`] uses one whole. A fill that names
    /// no tab has none to be held to.
    pub(crate) fn unlock_fill_reserved<'a>(&'a self, id: &LeaseId, secret: &str, place: Option<&Place>, clock: &'a dyn crate::Clock) -> Result<(Material, FillLeaseGuard<'a>), NotUsed> {
        let place = place.ok_or(NotUsed::Elsewhere)?;
        self.with_kept_version(secret, |lock_gen, version| self.unlocks.use_fill_reserve(id, place, lock_gen, version, clock)).unwrap_or(Err(NotUsed::Gone))
    }

    /// An item's value for the hub's own upkeep (a password manager's
    /// sync): as it is kept, or, locked, with the vault's key of the very
    /// screen that asked (`key`). Never another screen's, nor for a
    /// thread's use. Refused as locked otherwise, a key the vault had before
    /// it was changed included: what waited on it is still owed.
    pub(crate) fn secret_for_upkeep(&self, name: &str, key: Option<&VaultSecretKey>) -> Result<Option<Zeroizing<String>>, String> {
        match (self.try_secret_raw(name), key) {
            (Ok(found), _) => Ok(found.map(|(text, _)| Zeroizing::new(text))),
            (Err(why), Some(key)) if is_vault_locked_err(&why) => Ok(self.open_vault_secret(name, key)?.map(|(text, _)| text)),
            (Err(why), _) => Err(why),
        }
    }
}

/// The vault, opened with a password: which lock it was, and its key.
pub(crate) struct Opened {
    pub lock: LockRow,
    pub key: VaultSecretKey,
}

// ------------------------------------------------------- using an unlock

/// How a lease's ask stands now.
enum Stands {
    Yes,
    /// Its yes is on its way to the record: not yet.
    Waits,
    /// Withdrawn, said no to, taken back, lapsed, or moved out of the
    /// project that shares it.
    Gone,
}

async fn stands(record: &Record, id: &LeaseId, now: Millis) -> Result<Stands, String> {
    let (ask, part, shared_in) = (id.ask.clone(), id.part.clone(), id.shared_in.clone());
    record
        .read_fast(move |store| {
            let Some(row) = store.find::<Ask>(ask.as_str())?.filter(|row| row.state != AskState::Withdrawn) else { return Ok(Stands::Gone) };
            // Shared with one project's threads, it never goes with its ask
            // to another's.
            if shared_in.is_some() && row.project != shared_in {
                return Ok(Stands::Gone);
            }
            // A part no longer asked (what it hung on was answered another
            // way) stands for nothing.
            let Some(found) = row.part(&part).filter(|_| row.part_is_active(&part)) else { return Ok(Stands::Gone) };
            let Some(answer) = &found.answer else { return Ok(Stands::Waits) };
            if !matches!(answer.value, AnswerValue::Yes) || answer.lapsed.is_some() || answer.through != VAULT_UNLOCK_THROUGH {
                return Ok(Stands::Gone);
            }
            if matches!(&found.spec, PartSpec::Spend { expires_at: Some(at), .. } if *at <= now) {
                return Ok(Stands::Gone);
            }
            // Parts that go together: a yes to one unlocks nothing while
            // another may still be refused (as the record has it).
            if row.together && !row.all_required_answered() {
                return Ok(Stands::Waits);
            }
            // Who said yes is the owner still.
            let owner = match &answer.by {
                Some(by) => store.find::<Member>(by.as_str())?.is_some_and(|row| !row.revoked && row.role == MemberRole::Owner),
                None => false,
            };
            Ok(if owner { Stands::Yes } else { Stands::Gone })
        })
        .await
        .map_err(|err| err.to_string())
}

/// The unlock one use is on now, or why there is none. Its ask is read
/// again: one withdrawn or taken back ends it.
pub(crate) async fn unlocked(record: &Record, keys: &Keys, wanted: Use<'_>, now: Millis) -> Result<LeaseId, String> {
    for id in keys.unlocks.serving(&wanted, now).map_err(|why| why.said(wanted.secret))? {
        match stands(record, &id, now).await? {
            Stands::Yes => return Ok(id),
            Stands::Waits => {}
            Stands::Gone => keys.unlocks.revoke(&id),
        }
    }
    Err(vault_locked_err(wanted.secret))
}

/// Why a job that waited is not given a login on its unlock once the Vault
/// password is off: no unlock is to be had then, nor needed.
fn unlock_ended_with_lock(name: &str) -> String {
    format!("the unlock `{name}` was to be given on ended when the Vault password was turned off: start the job again")
}

/// What one job is given of the vault while it is locked: each item's
/// value by its name, held from when the job is taken until its command is
/// handed over. Dropped before that (its machine away, its sandbox never
/// made, stopped while it waited), every unlock goes back as it was, unless
/// it would no longer stand.
pub(crate) struct JobUnlocks {
    keys: Arc<Keys>,
    leases: Vec<Lease>,
    spent: Arc<AtomicBool>,
}

impl JobUnlocks {
    /// Whether `name` is unlocked and its manager's to fetch: it has no
    /// value here.
    pub(crate) fn is_jit(&self, name: &str) -> bool {
        self.leases.iter().any(|lease| lease.secret == name && matches!(lease.material, Material::Jit))
    }

    /// What was sealed under `name`, as it was: a login's whole, never its
    /// password alone.
    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        self.leases.iter().find(|lease| lease.secret == name).and_then(|lease| match &lease.material {
            Material::Value(value) => Some(value.as_str()),
            Material::Jit => None,
        })
    }

    /// Whether the owner's yes to each still stands, right before a job that
    /// waited (for a provider, for its folder) is handed them: its ask not
    /// withdrawn nor taken back, its four hours not over, its secret and
    /// the lock not changed. Why not, else. Turned off since, the password
    /// holds back no plain secret; but the unlock of one of `logins` ended
    /// with it, whatever is kept under its name now.
    pub(crate) async fn stand(&self, record: &Record, logins: &[String]) -> Result<(), String> {
        let locked = self.keys.vault_lock_on();
        let now = self.keys.unlocks.now().ok_or("this hub tells no time yet")?;
        let held = || self.leases.iter().filter(|lease| locked || logins.contains(&lease.secret));
        for lease in held() {
            if !matches!(stands(record, &lease.id(), now).await?, Stands::Yes) {
                return Err(vault_locked_err(&lease.secret));
            }
        }
        // Last, with nothing waited for after it: what was read of the asks
        // took a while, in which any of these may have changed.
        held().try_for_each(|lease| self.item_stands(lease, now))
    }

    /// Whether the item `lease` unlocked is as it was then: kept at the same
    /// version under the same lock, and by its manager too. Why not, else.
    fn item_stands(&self, lease: &Lease, now: Millis) -> Result<(), String> {
        // Not read, it may be gone: it stands no more.
        let gone = self.keys.try_provenance(&lease.secret).map_or(true, |prov| prov.filter(|prov| !prov.source_id.is_empty()).as_ref().is_some_and(gone_upstream));
        // None with no password on: then no lock it was opened under is.
        let same = self.keys.with_kept_version(&lease.secret, |lock_gen, version| lease.lock_gen == lock_gen && lease.version == version) == Some(true);
        if gone || lease.lapsed(now) || !same {
            return Err(if self.keys.vault_lock_on() { vault_locked_err(&lease.secret) } else { unlock_ended_with_lock(&lease.secret) });
        }
        Ok(())
    }

    /// What is set as the job's command is handed over, by whoever does it:
    /// its unlocks are used up.
    pub(crate) fn spent_flag(&self) -> Arc<AtomicBool> {
        self.spent.clone()
    }
}

impl Drop for JobUnlocks {
    fn drop(&mut self) {
        if self.spent.load(Ordering::Acquire) {
            return;
        }
        let Some(now) = self.keys.unlocks.now() else { return };
        for lease in self.leases.drain(..) {
            let secret = lease.secret.clone();
            self.keys.with_kept_version(&secret, |lock_gen, version| {
                let stands = !lease.lapsed(now) && lease.lock_gen == lock_gen && lease.version == version;
                let mut state = self.keys.unlocks.state();
                // Its part unlocked anew meanwhile: that one stands instead.
                if stands && !state.leases.iter().any(|kept| kept.ask == lease.ask && kept.part == lease.part) {
                    state.keep(lease);
                }
            });
        }
    }
}

/// Takes the unlock of every secret a job of `thread` names, all in one
/// step or none: each is used up by this one job once it is handed them.
/// `ask`: the one its logins' unlocks are of, when the job names one; a
/// plain secret's is any its thread has, as ever.
pub(crate) async fn take_for_job(record: &Record, keys: &Arc<Keys>, thread: &ThreadId, secrets: &BTreeMap<String, String>, ask: Option<&AskId>) -> Result<JobUnlocks, String> {
    let now = keys.unlocks.now().ok_or("this hub tells no time yet")?;
    let names: std::collections::BTreeSet<&String> = secrets.values().collect();
    let mut ids = Vec::with_capacity(names.len());
    for name in names {
        // Not known to be no login, it is held to the ask the job names, as one.
        let login = match keys.try_secret_typed(name) {
            Ok(typed) => typed.is_some_and(|typed| typed.kind == SecretKind::Password),
            Err(why) if is_unread_err(&why) => return Err(format!("the secret `{name}` could not be read")),
            Err(_) => true,
        };
        let ask = ask.filter(|_| login);
        ids.push(unlocked(record, keys, Use { thread, project: None, secret: name, action: VaultUnlockAction::SecretEnv, ask, part: None, place: None }, now).await?);
    }
    let leases = keys.unlocks.take_all(&ids, now).ok_or_else(|| vault_locked_err(secrets.values().next().map(String::as_str).unwrap_or_default()))?;
    Ok(JobUnlocks { keys: keys.clone(), leases, spent: Arc::default() })
}

// ------------------------------------------------------ the owner's commands

/// Whether a command is one of the Vault password's.
pub(crate) fn is_vault_password_command(command: &Command) -> bool {
    matches!(
        command,
        Command::VaultLockStatus(_)
            | Command::VaultPasswordEnable(_)
            | Command::VaultPasswordChange(_)
            | Command::VaultPasswordDisable(_)
            | Command::VaultPasswordSetOptions(_)
            | Command::VaultSettingsUnlock(_)
            | Command::VaultSettingsLock(_)
            | Command::VaultUnlockForAsk(_)
            | Command::VaultReplaceSecretForAsk(_)
    )
}

/// Whether `command` says an answer came with the Vault password: the
/// hub's alone to say ([`VAULT_UNLOCK_THROUGH`]).
pub(crate) fn claims_unlock(command: &Command) -> bool {
    let claims = |through: &str| through.trim().eq_ignore_ascii_case(VAULT_UNLOCK_THROUGH);
    match command {
        Command::AskAnswer(answer) => claims(&answer.through),
        Command::AskAnswerMany(many) => claims(&many.through),
        _ => false,
    }
}

/// The parts a `thread.respond`'s response says a plain yes to, as the
/// record reads one: a single answer to whichever part is open (none named),
/// or a map of parts to answers.
fn yes_responded(response: &serde_json::Value) -> Vec<Option<String>> {
    let yes = |value: &serde_json::Value| value.get("kind").is_some() && matches!(serde_json::from_value(value.clone()), Ok(AnswerValue::Yes));
    if yes(response) {
        return vec![None];
    }
    let Some(parts) = response.as_object().filter(|map| !map.contains_key("kind")) else { return Vec::new() };
    parts.iter().filter(|(_, value)| yes(value)).map(|(part, _)| Some(part.clone())).collect()
}

/// What an ask's part unlocks, checked: read before a password is tried.
#[derive(Clone, Debug)]
pub(crate) struct UnlockTarget {
    pub ask: AskId,
    pub part: String,
    pub part_rev: pill_proto::Revision,
    pub thread: Option<ThreadId>,
    pub project: Option<ProjectId>,
    /// A `spend` its project's other threads may pay with too
    /// ([`Lease::shared`]).
    pub shared: bool,
    pub secret: String,
    pub action: VaultUnlockAction,
    /// What it is used on, as the asker said it.
    pub target: Option<String>,
    pub reason: String,
    /// A spend's, in minor units.
    pub amount: Option<i64>,
    pub currency: Option<String>,
    /// A card saved on file: with whom, why and on what terms.
    pub card_save: Option<pill_proto::vault::CardSaveSpec>,
}

/// Whether `part` was rewritten, or edited, after the revision its reader
/// had of it (`seen`).
pub(crate) fn rewritten_since(part: &pill_proto::ask::Part, seen: Option<pill_proto::Revision>) -> bool {
    seen.is_some_and(|seen| part.changed_rev() > seen)
}

/// A Vault password set for the first time.
pub(crate) struct PasswordSet {
    /// Told once.
    pub recovery_key: OneTimeSecret,
    pub locked: Locked,
    pub key: VaultSecretKey,
    /// Whether the record is still to be told.
    pub record_behind: bool,
}

impl WayIn {
    /// The Vault password's commands (see the module's notes), built on the
    /// heap by a plain function.
    pub(crate) fn vault_password_on_heap(&self, envelope: Envelope) -> crate::deliverables::OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.vault_password(envelope))
    }

    async fn vault_password(&self, envelope: Envelope) -> Result<Applied, Rejected> {
        self.vault_owner_only(&envelope.actor).await?;
        if matches!(envelope.command, Command::VaultReplaceSecretForAsk(_)) {
            return self.replace_secret_for_ask(envelope).await;
        }
        let Actor::Member { member } = envelope.actor else { return Err(Rejected::not_allowed(crate::vault::OWNER_ONLY)) };
        let now = self.clock.now();
        let output = match envelope.command {
            Command::VaultLockStatus(asked) => {
                let row = self.keys.vault_lock_row().map_err(failed)?;
                let settings = self.vault_lock_settings().await?;
                let until = asked.settings_token.as_ref().and_then(|token| self.keys.unlocks.session(&member, &token.0, now, false)).map(|(until, _)| until);
                Output::VaultLock {
                    enabled: row.is_some(),
                    channels_may_unlock: settings.channels_may_unlock,
                    settings_unlocked: until.is_some(),
                    settings_expires_at: until,
                    enabled_at: row.as_ref().map(|row| row.enabled_at),
                    rotated_at: row.as_ref().map(|row| row.rotated_at),
                }
            }
            Command::VaultPasswordEnable(enable) => {
                let password = enable.password.ok_or_else(|| Rejected::invalid("give the new Vault password"))?;
                let set = self.vault_password_set(Zeroizing::new(password.into_inner()), TypedIn::App).await?;
                // The recovery key is told whatever comes of Settings: a
                // lock changed again already leaves it to be unlocked anew.
                let (settings_token, settings_expires_at) = self.keys.settings_opened(member, set.key, set.locked.lock_gen, now).unwrap_or_else(|_| (OneTimeSecret(String::new()), now));
                Output::VaultPasswordEnabled {
                    ok: true,
                    recovery_key: set.recovery_key,
                    migrated: set.locked.migrated,
                    exempt_count: set.locked.exempt,
                    record_behind: set.record_behind,
                    settings_token,
                    settings_expires_at,
                }
            }
            Command::VaultPasswordChange(change) => {
                let next = Zeroizing::new(change.new_password.ok_or_else(|| Rejected::invalid("give the new Vault password"))?.into_inner());
                password_ok(&next).map_err(Rejected::invalid)?;
                self.vault_password_settable()?;
                let Opened { lock, key } = self.keys.vault_open(proof_of(change.current_password, change.recovery_key)?, now).await?;
                let rotate = change.rotate_recovery_key;
                let (was, key, next, recovery_key) = self
                    .keys
                    .on_lock(move || lock.rewrap(&key, &next, rotate, now).map(|(next, told)| (lock, key, next, told)))
                    .await
                    .and_then(|made| made)
                    .map_err(failed)?;
                {
                    let _rekeying = self.keys.vault_rekey.write().await;
                    self.vault_password_settable()?;
                    self.keys.vault_lock_change(&was, &next, &key).map_err(lock_refused)?;
                }
                drop(key);
                self.vault_notices_told().await;
                eprintln!("pill-hub: the owner changed the Vault password{}", if rotate { " and its recovery key" } else { "" });
                Output::VaultPasswordChanged { ok: true, recovery_key }
            }
            Command::VaultPasswordDisable(disable) => {
                self.vault_password_settable()?;
                let Opened { lock, key } = self.keys.vault_open(proof_of(disable.password, disable.recovery_key)?, now).await?;
                let migrated = {
                    let _rekeying = self.keys.vault_rekey.write().await;
                    self.vault_password_settable()?;
                    self.keys.vault_lock_disable(&lock, &key, now).map_err(lock_refused)?
                };
                drop(key);
                self.vault_notices_told().await;
                let record_behind = !self.vault_lock_noted().await;
                eprintln!("pill-hub: the owner turned the Vault password off: {migrated} item(s) unlocked");
                Output::VaultPasswordDisabled { ok: true, migrated, record_behind }
            }
            Command::VaultPasswordSetOptions(options) => {
                if !self.keys.vault_lock_on() {
                    return Err(Rejected::invalid(NOT_ON));
                }
                self.vault_session_key(&member, options.settings_token.as_ref())?;
                self.vault_lock_note(Some(options.channels_may_unlock)).await?;
                Output::VaultPasswordOptions { ok: true, channels_may_unlock: options.channels_may_unlock }
            }
            Command::VaultSettingsUnlock(unlock) => {
                let Opened { lock, key } = self.keys.vault_open(proof_of(unlock.password, unlock.recovery_key)?, now).await?;
                self.vault_strays_locked(now).await;
                let (settings_token, expires_at) = self.keys.settings_opened(member, key, lock.lock_gen, now)?;
                Output::VaultSettingsUnlocked { ok: true, settings_token, expires_at }
            }
            Command::VaultSettingsLock(lock) => {
                self.keys.unlocks.end_sessions(&member, lock.settings_token.as_ref().map(|token| token.0.as_str()));
                Output::VaultSettingsLocked { ok: true }
            }
            Command::VaultUnlockForAsk(unlock) => {
                // One answer to an ask at a time: a second screen's finds it
                // answered, and opens nothing.
                let _turn = self.keys.unlocks.turn(&unlock.ask).await;
                let target = self.vault_unlock_target(&unlock.ask, &unlock.part, unlock.expect_rev, unlock.deny).await?;
                let unlocked_until = if unlock.deny {
                    self.vault_unlock_denied(envelope.id.to_string(), member, &target, "web").await?;
                    None
                } else {
                    let opened = self.keys.vault_open(proof_of(unlock.password, unlock.recovery_key)?, now).await?;
                    Some(self.vault_unlock_given(envelope.id.to_string(), member, &target, opened).await?)
                };
                Output::VaultUnlockedForAsk { ok: true, ask: unlock.ask, part: unlock.part, unlocked_until }
            }
            _ => return Err(Rejected::invalid("not a Vault password command")),
        };
        Ok(Applied { revision: self.record.revision(), events: Vec::new(), output, replayed: false })
    }

    /// Sets the Vault password for the first time: every item locked, the
    /// recovery key told once, and the vault's key for the screen that set
    /// it (`from`: where). Refused where this hub does not offer one, one is
    /// on, or the hub is moving.
    pub(crate) async fn vault_password_set(&self, password: Zeroizing<String>, from: TypedIn) -> Result<PasswordSet, Rejected> {
        self.vault_password_offered()?;
        password_ok(&password).map_err(Rejected::invalid)?;
        self.vault_password_settable()?;
        let now = self.clock.now();
        let (lock, key, recovery_key) = self.keys.on_lock(move || LockRow::make(&password, now)).await.and_then(|made| made).map_err(failed)?;
        let infra = crate::reads::secret_infra_names(&self.record).await.map_err(failed)?;
        let locked = {
            let _rekeying = self.keys.vault_rekey.write().await;
            self.vault_password_settable()?;
            self.keys.vault_lock_enable(&lock, &infra, from).map_err(lock_refused)?
        };
        self.vault_notices_told().await;
        let record_behind = !self.vault_lock_noted().await;
        eprintln!("pill-hub: the owner turned the Vault password on: {} item(s) locked, {} left out (the hub signs in with them, or keeps their name for itself)", locked.migrated, locked.exempt);
        Ok(PasswordSet { recovery_key, locked, key, record_behind })
    }

    /// Tells the owner, in Inbox, of each change to the password still owed
    /// him ([`Keys::vault_notices_owed`]): one he did not make is seen. Each
    /// is tried [`NOTE_TRIES`] times now, and again as the hub starts and by
    /// each minute's tick until the record has it. Told twice, the record
    /// keeps one. One it does not take holds up none of the others.
    pub(crate) async fn vault_notices_told(&self) {
        let owed = match self.keys.vault_notices_owed() {
            Ok(owed) => owed,
            Err(why) => return eprintln!("pill-hub: the notices owed of the Vault password were not read: {why}"),
        };
        for (key, text) in owed {
            if !self.vault_notice_told(&key, &text).await {
                continue;
            }
            let settled = match self.vault_writing().await {
                Ok(_writing) => self.keys.vault_notice_settled(&key),
                Err(refused) => Err(crate::secret_intake::said(&refused)),
            };
            if let Err(why) = settled {
                eprintln!("pill-hub: a notice of the Vault password was told and is still marked owed: {why}");
            }
        }
    }

    /// One of them told: whether nothing more of it is owed, as the record
    /// has it, or refuses what it says and always will (said in the log).
    ///
    /// Each time under a command id of its own: one that could be told
    /// beforehand could be taken beforehand, by a device that means to
    /// change the password unseen. The record tells a repeat by its key.
    async fn vault_notice_told(&self, key: &str, text: &str) -> bool {
        for tried in 1..=NOTE_TRIES {
            let notice = Command::NoticePost(pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: text.to_owned(), key: Some(key.to_owned()), project: None, thread: None, supersedes: Vec::new() });
            let id = match crate::keys::random_hex(8) {
                Ok(random) => format!("notice:{key}:{random}"),
                Err(why) => {
                    eprintln!("pill-hub: a notice of the Vault password could not be written: {why}");
                    return false;
                }
            };
            match Box::pin(self.record.hub(id, notice)).await {
                Ok(_) => return true,
                Err(err @ (Rejected::Invalid { .. } | Rejected::NotFound { .. })) => {
                    eprintln!("pill-hub: a notice of the Vault password is refused for good, and is let go ({key}): {err}");
                    return true;
                }
                Err(err) => eprintln!("pill-hub: a notice of the Vault password could not be written (try {tried} of {NOTE_TRIES}): {err}"),
            }
            if tried < NOTE_TRIES {
                tokio::time::sleep(NOTE_AGAIN).await;
            }
        }
        false
    }

    /// Refused unless a Vault password may be set now.
    pub(crate) fn vault_password_offered(&self) -> Result<(), Rejected> {
        if self.keys.vault_lock_on() {
            return Err(Rejected::conflict(ALREADY_ON));
        }
        if !self.places.config.offers_vault_password() {
            return Err(Rejected::invalid("this hub does not offer a Vault password yet"));
        }
        Ok(())
    }

    /// Refused while the hub is being copied for its move, and once it has
    /// moved: the password is kept in `keys.db` alone, so a change made after
    /// that file was copied would stay behind. Looked at before a password
    /// is tried, and again under [`Keys::vault_rekey`] right before it is
    /// written, as the hash between them takes its time. The freeze is read
    /// first: a move demotes the record before it lets the freeze go, so one
    /// of the two is always seen.
    pub(crate) fn vault_password_settable(&self) -> Result<(), Rejected> {
        self.not_moving("the hub moved to another machine: this copy's Vault password is not changed")
    }

    /// Held while a secret of the Vault is written, or whose it is: both are
    /// in `keys.db` alone, as the password is, so a write made as a move
    /// copies that file would stay behind, and is refused as the password's
    /// is ([`WayIn::vault_password_settable`]). A move waits for one that got
    /// this far ([`Keys::vault_rekey`]). Taken under [`WayIn::one_secret`],
    /// as an ask's secret takes it, and never twice over.
    pub(crate) async fn vault_writing(&self) -> Result<tokio::sync::RwLockReadGuard<'_, ()>, Rejected> {
        let writing = self.keys.vault_rekey.read().await;
        self.not_moving(crate::keys::MOVED)?;
        Ok(writing)
    }

    /// Refused while the hub is copied for its move, and, with `moved`,
    /// after; and wherever `keys.db` takes no write ([`Keys::not_moving`]).
    fn not_moving(&self, moved: &str) -> Result<(), Rejected> {
        self.record.moving().refused(moved)?;
        self.keys.not_moving()
    }

    /// Refused while a Vault password is on unless `token` is the member's
    /// own unlock of Settings, which its use keeps open.
    pub(crate) fn vault_settings_needed(&self, actor: &Actor, token: Option<&pill_proto::dictation::PastedKey>) -> Result<(), Rejected> {
        self.vault_settings_key(actor, token).map(|_| ())
    }

    /// As [`WayIn::vault_settings_needed`], with the vault's key that very
    /// screen's unlock holds; none while no password is on.
    pub(crate) fn vault_settings_key(&self, actor: &Actor, token: Option<&pill_proto::dictation::PastedKey>) -> Result<Option<Arc<VaultSecretKey>>, Rejected> {
        if !self.keys.vault_lock_on() {
            return Ok(None);
        }
        let Actor::Member { member } = actor else { return Err(Rejected::not_allowed(SETTINGS_LOCKED)) };
        self.vault_session_key(member, token).map(Some)
    }

    fn vault_session_key(&self, member: &MemberId, token: Option<&pill_proto::dictation::PastedKey>) -> Result<Arc<VaultSecretKey>, Rejected> {
        token.and_then(|token| self.keys.unlocks.session(member, &token.0, self.clock.now(), true)).map(|(_, key)| key).ok_or_else(|| Rejected::not_allowed(SETTINGS_LOCKED))
    }

    /// Refused when `command` says a plain yes to a vault item's unlock, to
    /// a card saved on file, or to a spend naming a card, while a Vault password is on: told by
    /// `keys.db`'s own lock, so a record not told of it yet lets none
    /// through. Built on the heap here, never in `WayIn::apply`'s frame.
    pub(crate) fn plain_yes_checked<'a>(&'a self, command: &'a Command) -> crate::deliverables::OnHeap<'a, Result<(), Rejected>> {
        Box::pin(async move {
            // Each part said yes to; none named, whichever is open.
            let yes: Vec<(String, Option<String>)> = match command {
                Command::AskAnswer(answer) if matches!(answer.value, AnswerValue::Yes) => vec![(answer.ask.to_string(), Some(answer.part.clone()))],
                Command::AskAnswerMany(many) => many.answers.iter().filter(|one| matches!(one.value, AnswerValue::Yes)).map(|one| (one.ask.to_string(), Some(one.part.clone()))).collect(),
                Command::ThreadRespond(respond) => yes_responded(&respond.response).into_iter().map(|part| (respond.request.clone(), part)).collect(),
                _ => return Ok(()),
            };
            if yes.is_empty() || !self.keys.vault_lock_on() {
                return Ok(());
            }
            let vaulted = self
                .record
                .read_fast(move |store| {
                    for (ask, part) in &yes {
                        let Some(row) = store.find::<Ask>(ask)? else { continue };
                        let meant = |found: &&pill_proto::ask::Part| part.as_ref().map_or(found.answer.is_none(), |part| found.id == *part);
                        if row.parts.iter().filter(meant).any(|found| matches!(found.spec, PartSpec::VaultUnlock { .. } | PartSpec::CardSave { .. } | PartSpec::Spend { card: Some(_), .. })) {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                })
                .await
                .map_err(failed)?;
            if vaulted {
                return Err(Rejected::not_allowed(pill_record::VAULT_PASSWORD_NEEDED));
            }
            Ok(())
        })
    }

    /// The workspace's own word of the lock.
    pub(crate) async fn vault_lock_settings(&self) -> Result<VaultLockSettings, Rejected> {
        Ok(self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?.map(|ws| ws.vault_lock).unwrap_or_default())
    }

    /// Tells the record how the lock stands, as `keys.db` has it, with
    /// whether a channel's link may unlock when given.
    async fn vault_lock_note(&self, channels: Option<bool>) -> Result<(), Rejected> {
        let _noting = self.keys.unlocks.noting.lock().await;
        let kept = self.vault_lock_settings().await?;
        let next = if self.keys.vault_lock_on() { VaultLockSettings { enabled: true, channels_may_unlock: channels.unwrap_or(kept.channels_may_unlock) } } else { VaultLockSettings::default() };
        if next == kept {
            return Ok(());
        }
        let id = format!("vault-lock:{}:{}", self.clock.now(), crate::keys::random_hex(4).map_err(failed)?);
        self.record.hub(id, Command::HubVaultLock(next)).await.map(|_| ())
    }

    /// [`WayIn::vault_lock_note`], tried [`NOTE_TRIES`] times now and again
    /// by each minute's tick: whether the record has it. What is enforced
    /// is `keys.db`'s own lock either way.
    pub(crate) async fn vault_lock_noted(&self) -> bool {
        for tried in 1..=NOTE_TRIES {
            match self.vault_lock_note(None).await {
                Ok(()) => return true,
                Err(err) => eprintln!("pill-hub: the record was not told how the Vault password stands (try {tried} of {NOTE_TRIES}): {err:?}"),
            }
            if tried < NOTE_TRIES {
                tokio::time::sleep(NOTE_AGAIN).await;
            }
        }
        false
    }

    /// The vault's own upkeep, each minute: what lapsed let go, what an ask
    /// no longer stands for ended, the owner told what he is still owed of
    /// the password, the record how the lock stands, items nothing signs in
    /// with any more locked, and the backups brought up to the lock.
    pub(crate) async fn vault_unlock_tick(&self) {
        let now = self.clock.now();
        self.keys.unlocks.purge(now);
        for id in self.keys.unlocks.ids() {
            if matches!(stands(&self.record, &id, now).await, Ok(Stands::Gone)) {
                self.keys.unlocks.revoke(&id);
            }
        }
        // The rest is written down, for the hub that is left standing to do.
        if self.keys.not_moving().is_err() {
            return;
        }
        self.vault_notices_told().await;
        self.vault_lock_noted().await;
        if !self.keys.vault_lock_on() {
            return;
        }
        self.vault_strays_locked(now).await;
        if !self.keys.unlocks.backups_due(now) {
            return;
        }
        let keys = self.keys.clone();
        let refreshed = tokio::task::spawn_blocking(move || keys.vault_backups_refreshed()).await.unwrap_or_else(|err| Err(err.to_string()));
        let again = self.keys.unlocks.backups_looked_at(refreshed.is_ok(), now);
        match refreshed {
            Ok(false) => {}
            Ok(true) => eprintln!("pill-hub: the backups were brought up to the Vault password there is"),
            Err(why) => eprintln!("pill-hub: the backups made before the Vault password was set or changed still hold what it replaced; tried again in {} min: {why}", again / 60_000),
        }
    }

    /// Items kept outside the lock for a row that signs in with them no
    /// more, locked with the rest.
    async fn vault_strays_locked(&self, now: Millis) {
        let locked = match crate::reads::secret_infra_names(&self.record).await {
            Ok(infra) => self.keys.vault_lock_strays(&infra, now - STRAY_AFTER_MS),
            Err(why) => Err(why),
        };
        match locked {
            Ok(0) => {}
            Ok(n) => eprintln!("pill-hub: {n} vault item(s) nothing signs in with any more were locked"),
            Err(why) => eprintln!("pill-hub: items kept outside the vault's lock were not looked at: {why}"),
        }
    }

    // ---------------------------------------------------- one ask's unlock

    /// What `part` of `ask` unlocks now: an open part that is a
    /// `vault_unlock`, a `card_save`, or a spend naming a card, of an item
    /// kept, of a kind that takes the use, that its asker still reaches.
    /// `seen`: the revision it was read at, refused when the part was
    /// rewritten since. A `vault_unlock` or `card_save` its asker could not use from the Isolated VM it is in
    /// now is refused too, unless it is being said no to (`deny`); a spend
    /// is not, as its project's other threads may pay with it.
    pub(crate) async fn vault_unlock_target(&self, ask: &AskId, part: &str, seen: Option<pill_proto::Revision>, deny: bool) -> Result<UnlockTarget, Rejected> {
        if !self.keys.vault_lock_on() {
            return Err(Rejected::invalid(format!("{NOT_ON}: answer the ask itself")));
        }
        let id = ask.clone();
        let read = self.record.read_fast(move |store| {
            let Some(row) = store.find::<Ask>(id.as_str())? else { return Ok(None) };
            let shared = crate::vault::spends_shared(store, &row)?;
            Ok(Some((row, shared)))
        });
        let (row, shared) = read.await.map_err(failed)?.filter(|(row, _)| matches!(row.state, AskState::Open | AskState::Answered)).ok_or_else(|| Rejected::invalid("no open ask by that id"))?;
        let found = row.part(part).filter(|found| found.answer.is_none() && row.part_is_active(part)).ok_or_else(|| Rejected::invalid("no open part by that id"))?;
        if rewritten_since(found, seen) {
            return Err(Rejected::conflict("this ask was changed since: read it again"));
        }
        let mut target = UnlockTarget {
            ask: row.id.clone(),
            part: part.to_owned(),
            part_rev: found.changed_rev(),
            thread: row.thread.clone(),
            project: row.project.clone(),
            shared: false,
            secret: String::new(),
            action: VaultUnlockAction::Use,
            target: None,
            reason: String::new(),
            amount: None,
            currency: None,
            card_save: None,
        };
        match &found.spec {
            PartSpec::VaultUnlock { secret, action, reason, target: on, secret_kind: _ } => {
                target.secret = secret.trim().to_owned();
                target.action = *action;
                target.reason = reason.clone();
                target.target = on.clone();
            }
            PartSpec::Spend { card: Some(card), vendor, item, amount, currency, .. } => {
                target.shared = shared;
                target.secret = card.trim().to_owned();
                target.action = VaultUnlockAction::CardFill;
                target.reason = item.trim().to_owned();
                target.target = Some(vendor.trim().to_owned()).filter(|vendor| !vendor.is_empty());
                target.amount = *amount;
                target.currency = Some(currency.trim().to_owned()).filter(|currency| !currency.is_empty());
            }
            PartSpec::CardSave { card, vendor, purpose, billing_terms } => {
                target.secret = card.trim().to_owned();
                target.action = VaultUnlockAction::CardFill;
                // Read as an unlock's reason and target by a form from
                // before `card_save`: it says the risk, never a plain use.
                target.reason = pill_proto::vault::CARD_SAVE_RISK.to_owned();
                target.target = Some(vendor.trim().to_owned()).filter(|vendor| !vendor.is_empty());
                target.card_save = Some(pill_proto::vault::CardSaveSpec { vendor: vendor.trim().to_owned(), purpose: purpose.trim().to_owned(), billing_terms: billing_terms.clone() });
            }
            _ => return Err(Rejected::invalid("only a `vault_unlock` or `card_save` part, or a spend naming a card, takes the Vault password")),
        }
        if target.thread.is_none() {
            self.vault_unlock_reached(target.project.as_ref(), &target.secret).await?;
        }
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?;
        (target.action, _) = self.vault_unlock_item(target.thread.as_ref(), &target.secret, target.action, None, ws.as_ref()).await?;
        if !deny && matches!(found.spec, PartSpec::VaultUnlock { .. } | PartSpec::CardSave { .. }) {
            self.vault_unlock_used_outside_a_vm(target.thread.as_ref(), &target.secret, target.action, ws.as_ref()).await?;
        }
        Ok(target)
    }

    /// An ask raised outside a thread unlocks for its project's threads,
    /// each naming it: refused before a password is asked for where there
    /// is no project, or the item is not within its reach, so no unlock is
    /// given that nothing could use.
    async fn vault_unlock_reached(&self, project: Option<&ProjectId>, secret: &str) -> Result<(), Rejected> {
        if project.is_none() {
            return Err(Rejected::invalid("this ask came from no thread and no project: nothing could use what it unlocks"));
        }
        let (uses, unowned) = crate::reads::secret_uses_of_work(&self.record, &self.keys, project).await.map_err(failed)?;
        let reached = match uses.get(secret) {
            Some(reached) => *reached,
            None => unowned && !matches!(self.keys.try_secret_owner(secret).map_err(failed)?, Some(crate::keys::SecretOwner::Project(_) | crate::keys::SecretOwner::Home)),
        };
        if !reached {
            return Err(Rejected::invalid(format!("nothing is kept under `{secret}` that this ask's project reaches")));
        }
        Ok(())
    }

    /// Whether `thread` may be told of the item kept under `secret`: not the
    /// hub's own, not gone upstream, and within its reach. Asked once the
    /// item is read, so one given to other work meanwhile is not told of.
    /// `hidden`: nor is one its owner keeps from it. The store not read is said
    /// before any of that, in the same words of a name never kept; the item's
    /// own row not read, only of one it may be told of.
    async fn vault_unlock_known(&self, thread: Option<&ThreadId>, secret: &str, hidden: bool) -> Result<bool, Rejected> {
        if self.keys.try_provenance(secret).is_err_and(|why| is_unread_err(&why)) {
            self.synced_as(secret)?;
        }
        let hubs = self.hub_keeps(secret)?;
        let reached = match thread {
            Some(thread) => self.vault_reaches(thread, secret).await?,
            None => true,
        };
        if hubs || !reached || hidden {
            return Ok(false);
        }
        Ok(!self.synced_as(secret)?.as_ref().is_some_and(gone_upstream))
    }

    /// Whether an ask raised already may be told what is kept under `secret`
    /// now, as [`WayIn::check_vault_unlock_parts`] weighed it when it was
    /// raised: the item may have been given to other work since, kept from
    /// projects' lists, or let go and another kept under its name. An ask
    /// from no thread (none with a `vault_unlock` part is: the record
    /// refuses it) is read by its project's, so it is weighed as theirs.
    async fn vault_unlock_told(&self, ask: &Ask, secret: &str) -> Result<bool, Rejected> {
        Ok(!self.vault_unlock_hidden(ask, secret).await? && self.vault_unlock_known(ask.thread.as_ref(), secret, false).await?)
    }

    /// Whether the owner keeps the item under `secret` from the lists of
    /// `ask`'s asker. Refused for an ask from no thread whose project does
    /// not reach it.
    async fn vault_unlock_hidden(&self, ask: &Ask, secret: &str) -> Result<bool, Rejected> {
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?;
        let policy = ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|p| p.secret == secret));
        Ok(match &ask.thread {
            Some(thread) => self.kept_from(&self.vault_caller(&Actor::Thread { thread: thread.clone() }).await?, secret, policy),
            None => {
                self.vault_unlock_reached(ask.project.as_ref(), secret).await?;
                self.kept_from_project(ask.project.as_ref(), secret, policy)
            }
        })
    }

    /// The item under `secret`, `typed` as it was read, as whoever holds a
    /// link to unlock it for `part` of `ask` may be told of it: only while
    /// its asker may ([`WayIn::vault_unlock_told`]), as the asker has its own
    /// link too. A card hidden from the asker still pays, or is saved on
    /// file, on the owner's yes: a spend's or a `card_save`'s link that is
    /// the `owners` own, or his assistant's, tells of it, the asker having
    /// neither, while no sealed compartment holds the ask. Hidden, given
    /// away, let go or never kept, it is else refused in the same words, so
    /// a link tells none of these apart. The item is read before any of this
    /// is weighed, so what is told is only ever of one that might be told of
    /// after that; whatever else is read of it goes unsaid until this is.
    /// Its kind not read is said once it may be told of.
    pub(crate) async fn vault_unlock_for_link(&self, ask: &Ask, part: &str, secret: &str, typed: crate::vault::KindRead, owners: bool) -> Result<Typed, Rejected> {
        if let Err(error) = &typed {
            if is_unread_err(error) {
                return Err(failed(error));
            }
        }
        // One whose kind is not read may be the card.
        let card = || typed.as_ref().map_or(true, |typed| typed.as_ref().is_some_and(|typed| typed.kind == SecretKind::Card));
        let pays = || card() && ask.part(part).is_some_and(|part| matches!(&part.spec, PartSpec::Spend { card: Some(card), .. } | PartSpec::CardSave { card, .. } if card.trim() == secret));
        // Hidden from the asker, it is from those two only behind a wall.
        let hidden = match self.vault_unlock_hidden(ask, secret).await {
            Ok(true) if owners && pays() => crate::cards::approve_link::walled(self, ask).await.map_err(failed),
            hidden => hidden,
        };
        let told = match hidden {
            Ok(false) => self.vault_unlock_known(ask.thread.as_ref(), secret, false).await,
            hidden => hidden.map(|_| false),
        };
        match told {
            Err(unread @ Rejected::Failed { .. }) => Err(unread),
            Ok(true) => typed.map_err(failed)?.ok_or_else(|| not_kept(secret)),
            _ => Err(not_kept(secret)),
        }
    }

    /// The use `action` is of the item under `secret`, and the item's kind,
    /// checked for the thread asking: kept, not the hub's own, not gone upstream, of a kind
    /// that has that use, and within its reach. `hidden`: said as not kept
    /// too when the owner keeps it from projects' lists (the asker's own
    /// raise). `ws`: whose sources say which locked logins are fetched live,
    /// so may have a TOTP key nothing here tells of.
    async fn vault_unlock_item(&self, thread: Option<&ThreadId>, secret: &str, action: VaultUnlockAction, hidden: Option<bool>, ws: Option<&Workspace>) -> Result<(VaultUnlockAction, SecretKind), Rejected> {
        let typed = self.vault_item_read(secret)?.1;
        if !self.vault_unlock_known(thread, secret, hidden == Some(true)).await? {
            return Err(not_kept(secret));
        }
        let typed = typed.map_err(failed)?.ok_or_else(|| not_kept(secret))?;
        Ok((self.vault_unlock_use(secret, &typed, action, ws)?, typed.kind))
    }

    /// The use `action` is of the item under `secret`, `typed` as it was
    /// read: refused where its kind has none, or its owner keeps it from
    /// that use.
    pub(crate) fn vault_unlock_use(&self, secret: &str, typed: &Typed, action: VaultUnlockAction, ws: Option<&Workspace>) -> Result<VaultUnlockAction, Rejected> {
        // Asked of a code alone: no other use of a login hangs on it.
        let says_totp = || typed.meta.as_ref().is_some_and(|meta| meta["has_totp"] == serde_json::json!(true));
        let has_totp = typed.kind == SecretKind::Password && action == VaultUnlockAction::Totp && (says_totp() || self.is_synced_jit(secret, ws)?);
        // A login's password is a job's variable only where this hub gives one.
        let taken = action.of_kind(typed.kind, has_totp).filter(|action| typed.kind != SecretKind::Password || *action != VaultUnlockAction::SecretEnv || self.keys.gives_logins_anywhere());
        let action = taken.ok_or_else(|| {
            Rejected::invalid(match typed.kind {
                SecretKind::Custom => format!("`{secret}` is a custom secret: no tool uses one, so there is nothing to unlock it for"),
                kind => format!("`{secret}` is a {} secret: it has no `{}` use", kind.as_str(), action.as_str()),
            })
        })?;
        // A login its owner keeps to named sites is given to no command
        // (`WayIn::vault_password_for_job`): never a password asked for
        // nothing. The asker's own raise of one kept from it was refused
        // above.
        let kept_to_sites = || ws.is_some_and(|ws| ws.vault_policies.iter().any(|policy| policy.secret == secret && !policy.allow_domains.is_empty()));
        if typed.kind == SecretKind::Password && action == VaultUnlockAction::SecretEnv && kept_to_sites() {
            return Err(Rejected::not_allowed(crate::vault::kept_to_sites(secret, "given to no command")));
        }
        Ok(action)
    }

    /// Refuses an unlock that `thread`, in an Isolated VM, could never use:
    /// a fill, or a code or a job's variable fetched live from a machine,
    /// each done outside the VM. Asked only once [`WayIn::vault_unlock_item`] took the item, so it
    /// tells nothing of one the thread may not know of. Whether it is in a
    /// VM unread: refused.
    async fn vault_unlock_used_outside_a_vm(&self, thread: Option<&ThreadId>, secret: &str, action: VaultUnlockAction, ws: Option<&Workspace>) -> Result<(), Rejected> {
        let Some(thread) = thread else { return Ok(()) };
        match action {
            VaultUnlockAction::CardFill | VaultUnlockAction::LoginFill => self.fills_from_outside_a_vm(&Actor::Thread { thread: thread.clone() }).await,
            VaultUnlockAction::Totp | VaultUnlockAction::SecretEnv => {
                if !self.is_synced_jit(secret, ws)? {
                    return Ok(());
                }
                let prov = self.synced_as(secret)?;
                let source = prov.and_then(|prov| ws?.vault_sources.iter().find(|source| source.id == prov.source_id));
                match source {
                    Some(source) => self.fetches_from_outside_a_vm(Some(thread), source).await,
                    None => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    /// Each waiting `vault_unlock` part `moved` reaches says its item's kind
    /// as it is now ([`listen`]). One whose item is gone, or is no longer
    /// its asker's to know of ([`WayIn::vault_unlock_told`]), stays as it was.
    async fn unlock_kinds_shown(&self, moved: &[Moved]) {
        // Demoted by a hub move: the asks are the other hub's to write.
        if self.record.is_demoted() {
            return;
        }
        // Asks alone are read by their ids; an item may be any ask's.
        let named: Option<Vec<String>> = moved.iter().map(|one| if let Moved::Ask(id) = one { Some(id.clone()) } else { None }).collect();
        let read = self.record.read(move |store| match named {
            Some(ids) => ids.iter().filter_map(|id| store.find::<Ask>(id).transpose()).collect(),
            None => store.vault_unlock_asks(),
        });
        let asks: Vec<Ask> = match read.await {
            Ok(asks) => asks,
            Err(err) => return eprintln!("pill-hub: the unlocks waiting could not be read for their items' kinds: {err}"),
        };
        for ask in &asks {
            for part in ask.parts.iter().filter(|part| crate::secret_leases::takes_unlock(ask, part)) {
                let PartSpec::VaultUnlock { secret, secret_kind, .. } = &part.spec else { continue };
                let secret = secret.trim();
                let reached = moved.iter().any(|one| match one {
                    Moved::All => true,
                    Moved::Ask(id) => id == ask.id.as_str(),
                    Moved::Item(name) => name == secret,
                });
                let Some(kind) = reached.then(|| self.keys.secret_typed(secret)).flatten().map(|typed| typed.kind) else { continue };
                if *secret_kind == Some(kind) {
                    continue;
                }
                // Weighed once the kind is read: what is told is only ever
                // of an item its asker still knew of after that.
                match self.vault_unlock_told(ask, secret).await {
                    Ok(true) => {}
                    Err(Rejected::Failed { error }) => {
                        eprintln!("pill-hub: whether an unlock waiting may say its item's kind now could not be read: {error}");
                        continue;
                    }
                    Ok(false) | Err(_) => continue,
                }
                if self.record.is_demoted() {
                    return;
                }
                let said = Command::HubAskUnlockKind(AskUnlockKind { ask: ask.id.clone(), part: part.id.clone(), secret_kind: kind });
                if let Err(err) = self.record.hub(format!("unlock-kind:{}", self.fresh_ulid()), said).await {
                    eprintln!("pill-hub: an unlock waiting was not shown as its item's kind now: {err}");
                }
            }
        }
    }

    /// Each `vault_unlock` part a thread raises names an item it may use,
    /// for a use its kind has, while a Vault password is on: checked before
    /// the record raises it, so no ask is sure to fail. Each is stamped
    /// with its item's kind (`secret_kind`), so it is shown as what it is
    /// with the vault shut; one that names a kind itself is refused, or it
    /// could show an item as what it is not. Refused here, not by
    /// `PartSpec::names_hub_only`: the record is told the asker's actor
    /// still, once the part is stamped.
    pub(crate) async fn check_vault_unlock_parts(&self, actor: &Actor, parts: &mut [pill_proto::NewPart]) -> Result<(), Rejected> {
        if !parts.iter().any(|part| matches!(part.spec, PartSpec::VaultUnlock { .. })) {
            return Ok(());
        }
        if !matches!(actor, Actor::Hub) && parts.iter().any(|part| matches!(part.spec, PartSpec::VaultUnlock { secret_kind: Some(_), .. })) {
            return Err(Rejected::not_allowed("`secret_kind` is the hub's alone: raise the part without it"));
        }
        if !self.keys.vault_lock_on() {
            return Err(Rejected::invalid(format!("{NOT_ON}: use the item as its grant says, or raise a `spend` or an `approve` naming it")));
        }
        let caller = self.vault_caller(actor).await?;
        let ws = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?;
        for part in parts {
            let PartSpec::VaultUnlock { secret, action, secret_kind, .. } = &mut part.spec else { continue };
            let secret = secret.trim();
            let thread = caller.thread.as_ref().map(|thread| &thread.id);
            let hidden = self.kept_from(&caller, secret, ws.as_ref().and_then(|ws| ws.vault_policies.iter().find(|p| p.secret == secret)));
            let (action, kind) = self.vault_unlock_item(thread, secret, *action, Some(hidden), ws.as_ref()).await?;
            self.vault_unlock_used_outside_a_vm(thread, secret, action, ws.as_ref()).await?;
            *secret_kind = Some(kind);
        }
        Ok(())
    }

    /// Opens the one item an ask is for, wipes the vault's key, keeps the
    /// lease, and answers the ask yes. Until when it may be used. Refused,
    /// with nothing kept, when the lock or the item changed since `opened`
    /// was. Called in the ask's own turn ([`Unlocks::turn`]).
    pub(crate) async fn vault_unlock_given(&self, id: String, member: MemberId, target: &UnlockTarget, opened: Opened) -> Result<Millis, Rejected> {
        let Opened { lock, key } = opened;
        let found = self.keys.open_vault_secret(&target.secret, &key);
        drop(key);
        let found = found.map_err(|why| if is_vault_locked_err(&why) { Rejected::conflict(LOCK_CHANGED) } else { failed(why) })?;
        let (value, version) = found.ok_or_else(|| Rejected::invalid(format!("nothing is kept under `{}` any more", target.secret)))?;
        let jit = self.synced_as(&target.secret)?.is_some() && crate::vault::is_jit(&value);
        let now = self.clock.now();
        let expires_at = now + VAULT_UNLOCK_TTL_MS;
        let lease = Lease {
            instance: 0,
            ask: target.ask.clone(),
            part: target.part.clone(),
            thread: target.thread.clone(),
            project: target.project.clone(),
            shared: target.shared,
            secret: target.secret.clone(),
            version,
            action: target.action,
            material: if jit { Material::Jit } else { Material::Value(value) },
            lock_gen: lock.lock_gen,
            expires_at,
            fills: 0,
            refusals: 0,
            checkout: None,
            in_flight: 0,
            in_flight_place: None,
        };
        // Kept before the yes is told, so the thread it wakes finds it; its
        // ask not answered yet, nothing uses it (`Stands::Waits`).
        let given = self.keys.lease_granted(lease, now)?;
        let answered = self.vault_unlock_answer(id, member, target, AnswerValue::Yes, VAULT_UNLOCK_THROUGH).await;
        if let Err(refused) = answered {
            self.keys.unlocks.revoke(&given);
            return Err(refused);
        }
        // Changed or turned off between the two, the lock took the unlock
        // with it: never told as given.
        if self.keys.while_lock_is(lock.lock_gen, || ()).is_none() {
            return Err(Rejected::conflict(LOCK_CHANGED));
        }
        eprintln!("pill-hub: the owner unlocked `{}` for ask {} ({}), once", target.secret, target.ask, target.action.as_str());
        Ok(expires_at)
    }

    /// The ask answered no: nothing is unlocked.
    pub(crate) async fn vault_unlock_denied(&self, id: String, member: MemberId, target: &UnlockTarget, through: &str) -> Result<(), Rejected> {
        self.vault_unlock_answer(id, member, target, AnswerValue::No, through).await
    }

    async fn vault_unlock_answer(&self, id: String, member: MemberId, target: &UnlockTarget, value: AnswerValue, through: &str) -> Result<(), Rejected> {
        let mut answer: pill_proto::command::AskAnswer = serde_json::from_value(serde_json::json!({ "ask": target.ask, "part": target.part, "value": { "kind": "no" }, "through": through })).map_err(failed)?;
        answer.value = value;
        answer.expect_rev = Some(target.part_rev);
        // Past `apply`'s first checks: its `through` is the hub's own word.
        let applied = self.apply_now(Envelope::new(id, Actor::Member { member }, Command::AskAnswer(answer))).await?;
        // Told again (its first answer was lost), the record says what it
        // said then: nothing new was answered.
        if applied.replayed && through == VAULT_UNLOCK_THROUGH {
            return Err(Rejected::conflict("this ask was answered already"));
        }
        Ok(())
    }
}

/// What other modules' tests unlock with.
#[cfg(test)]
impl Keys {
    /// `secret` unlocked for one job of `thread`, as the owner's yes to
    /// `part` of `ask` unlocks it ([`WayIn::vault_unlock_given`]).
    pub(crate) fn unlocked_for_a_job(&self, ask: &AskId, part: &str, thread: &ThreadId, secret: &str, key: &VaultSecretKey, now: Millis) {
        let (value, version) = self.open_vault_secret(secret, key).unwrap().expect("kept");
        let lock_gen = self.with_kept_version(secret, |lock_gen, _| lock_gen).expect("locked");
        let lease = Lease {
            instance: 0,
            ask: ask.clone(),
            part: part.to_owned(),
            thread: Some(thread.clone()),
            project: None,
            shared: false,
            secret: secret.to_owned(),
            version,
            action: VaultUnlockAction::SecretEnv,
            material: Material::Value(value),
            lock_gen,
            expires_at: now + VAULT_UNLOCK_TTL_MS,
            fills: 0,
            refusals: 0,
            checkout: None,
            in_flight: 0,
            in_flight_place: None,
        };
        self.lease_granted(lease, now).unwrap();
    }

    /// How many unlocks stand unused.
    pub(crate) fn unlocks_unused(&self) -> usize {
        self.unlocks.ids().len()
    }
}

/// What tests, here and in other modules, have a hub's move overtake a step
/// with, in an order that is always the same.
#[cfg(test)]
pub(crate) mod moving {
    use super::*;
    use std::time::Duration;
    use tokio::sync::RwLockWriteGuard;

    /// `held` let go for whoever waits to write the vault, and held again
    /// before any of them writes a second time: the lock is given in the
    /// order it was asked for.
    pub(crate) async fn one_step<'a>(keys: &'a Keys, held: RwLockWriteGuard<'a, ()>) -> RwLockWriteGuard<'a, ()> {
        let mut next = Box::pin(keys.vault_rekey.write());
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut next).await.is_err(), "it is held");
        drop(held);
        next.await
    }

    /// What `one` answers when a move's freeze begins as its first write of
    /// the record waits its turn: whatever it held or wrote before that
    /// stands. The record is left frozen. `owner`: who sends the write it
    /// waits behind.
    pub(crate) async fn frozen_at_the_record<T: Send + 'static>(hub: &crate::Hub, owner: &Actor, one: impl std::future::Future<Output = T> + Send + 'static) -> T {
        let db = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let policy: Command = serde_json::from_value(serde_json::json!({ "name": "secret.set_policy", "args": { "secret": "in-line", "assistant": { "mode": "blanket" } } })).unwrap();
        let first = Envelope::new(format!("in-line-{}", crate::keys::random_hex(8).unwrap()), owner.clone(), policy);
        let record = hub.record.clone();
        let first = tokio::spawn(async move { record.apply(first).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        let asked = tokio::spawn(one);
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert!(!asked.is_finished() && !first.is_finished(), "the premise: the record is written by neither yet");
        let record = hub.record.clone();
        let frozen = tokio::spawn(async move { record.freeze(true).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        db.execute_batch("ROLLBACK").unwrap();
        frozen.await.unwrap();
        let _ = first.await.unwrap();
        asked.await.unwrap()
    }
}

/// The hub's own socket at `path`, connected to as `pill-hub` itself does: on
/// Windows, the named pipe its file names. Flush what is written to it.
#[cfg(test)]
pub(crate) async fn connected_to(path: &std::path::Path) -> impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin {
    #[cfg(unix)]
    return tokio::net::UnixStream::connect(path).await.unwrap();
    #[cfg(windows)]
    return tokio::fs::File::from_std(crate::win_os::connect_pipe_from_file_sync(path, std::time::Duration::from_secs(5)).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Clock as _;

    const NOW: Millis = 1_900_000_000_000;

    /// `pill-hub secret`, as `member` sends it on the hub's own socket.
    fn on_the_socket(hub: &crate::Hub, member: &MemberId, mut request: serde_json::Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>> {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
        let path = hub.config.socket.clone();
        request["do"] = "secret".into();
        request["as"] = serde_json::json!({ "kind": "member", "member": member, "key": hub.keys.local_key() });
        Box::pin(async move {
            let mut line = tokio::io::BufReader::new(connected_to(&path).await);
            line.get_mut().write_all(format!("{request}\n").as_bytes()).await.unwrap();
            line.get_mut().flush().await.unwrap();
            let mut answer = String::new();
            line.read_line(&mut answer).await.unwrap();
            let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
            if answer["ok"] == true { Ok(()) } else { Err(answer.to_string()) }
        })
    }

    /// A form's answer, on the link `token` is of.
    async fn on_a_form(way: Arc<WayIn>, token: String, typed: &str, deny: bool) -> Result<(), String> {
        let form = pill_proto::vault::SecretIntake::Submit { token, hub_key: None, label: None, payload: serde_json::json!(typed), deny, use_recovery_key: false };
        let reply = crate::secret_intake::Intake::new(way).answer(form, None).await;
        if reply.ok { Ok(()) } else { Err(reply.error.unwrap_or_default()) }
    }

    /// The token of a link `by` makes with `secret.intake_link`.
    async fn a_link(hub: &crate::Hub, by: &Actor, args: serde_json::Value) -> String {
        match hub.way.send(by.clone(), None, "secret.intake_link", args, vec![]).await.unwrap().output {
            Output::SecretIntakeLink { url, .. } => url.split("&t=").nth(1).expect("a token in the link").to_owned(),
            other => panic!("{other:?}"),
        }
    }

    /// Moves `hub`, kept in `dir`'s `hub`, to a snapshot beside it.
    async fn moved(hub: &crate::Hub, by: &Actor, dir: &std::path::Path) {
        hub.way.send(by.clone(), None, "workspace.move_hub", serde_json::json!({ "dest": { "kind": "new", "mode": "standalone" } }), vec![]).await.unwrap();
        crate::mobility::export(&hub.record, &hub.keys, None, &dir.join("hub"), &dir.join("snapshot"), by, std::time::Duration::from_secs(5)).await.unwrap();
    }

    fn ask(n: u8) -> AskId {
        AskId::parse(&format!("ask_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn thread(n: u8) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn member(n: u8) -> MemberId {
        MemberId::parse(&format!("mem_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn lease(n: u8, action: VaultUnlockAction) -> Lease {
        Lease {
            instance: 0,
            ask: ask(n),
            part: "p1".into(),
            thread: Some(thread(1)),
            project: None,
            shared: false,
            secret: "ITEM".into(),
            version: 3,
            action,
            material: Material::Value(Zeroizing::new("value".into())),
            lock_gen: 7,
            expires_at: NOW + VAULT_UNLOCK_TTL_MS,
            fills: 0,
            refusals: 0,
            checkout: None,
            in_flight: 0,
            in_flight_place: None,
        }
    }

    fn tab(target: &str) -> Place {
        Place { node: "nod_a".into(), target: target.into() }
    }

    /// A code's use, or a fill's (its tab named) come through.
    fn used(unlocks: &Unlocks, id: &LeaseId, place: Option<&Place>, now: Millis) -> Result<Material, NotUsed> {
        match place {
            Some(place) => {
                let clock = crate::ManualClock::at(now);
                let (material, held) = unlocks.use_fill_reserve(id, place, 7, 3, &clock)?;
                assert!(held.settle(Ended::Made));
                Ok(material)
            }
            None => unlocks.use_now(id, 7, 3, now),
        }
    }

    #[test]
    fn an_unlock_serves_its_own_thread_item_use_and_ask_for_four_hours() {
        assert_eq!(VAULT_UNLOCK_TTL_MS, 14_400_000);
        let unlocks = Unlocks::default();
        let id = unlocks.grant(lease(1, VaultUnlockAction::Totp), NOW);
        let served = |t: u8, secret: &str, action, on: Option<u8>, now| {
            let (thread, ask) = (thread(t), on.map(ask));
            !unlocks.serving(&Use { thread: &thread, project: None, secret, action, ask: ask.as_ref(), part: None, place: None }, now).unwrap().is_empty()
        };
        assert!(served(1, "ITEM", VaultUnlockAction::Totp, None, NOW) && served(1, "ITEM", VaultUnlockAction::Totp, Some(1), NOW));
        assert!(!served(2, "ITEM", VaultUnlockAction::Totp, None, NOW), "another thread's");
        assert!(!served(1, "OTHER", VaultUnlockAction::Totp, None, NOW), "another item's");
        assert!(!served(1, "ITEM", VaultUnlockAction::LoginFill, None, NOW), "another use's");
        assert!(!served(1, "ITEM", VaultUnlockAction::Totp, Some(2), NOW), "another ask's");
        assert!(served(1, "ITEM", VaultUnlockAction::Totp, None, NOW + 14_399_999) && !served(1, "ITEM", VaultUnlockAction::Totp, None, NOW + 14_400_000));
        assert!(used(&unlocks, &id, None, NOW + 14_400_000).is_err() && unlocks.state().leases.is_empty(), "lapsed, it is wiped");
    }

    /// P2-8: one raised outside a thread is its project's, by its ask alone.
    #[test]
    fn a_projects_unlock_is_used_only_by_naming_its_ask() {
        let project = |n: u8| ProjectId::parse(&format!("prj_01JD00000000000000000000{n:02}")).unwrap();
        let unlocks = Unlocks::default();
        unlocks.grant(Lease { thread: None, project: Some(project(1)), ..lease(1, VaultUnlockAction::CardFill) }, NOW);
        let served = |of: Option<u8>, on: Option<u8>| {
            let (thread, project, ask) = (thread(4), of.map(project), on.map(ask));
            !unlocks.serving(&Use { thread: &thread, project: project.as_ref(), secret: "ITEM", action: VaultUnlockAction::CardFill, ask: ask.as_ref(), part: None, place: None }, NOW).unwrap().is_empty()
        };
        assert!(served(Some(1), Some(1)));
        assert!(!served(Some(1), None), "its ask is not named");
        assert!(!served(Some(1), Some(2)) && !served(Some(2), Some(1)) && !served(None, Some(1)));
    }

    /// A shared unlock (a spend's) is its asker's, ask named or not, and its
    /// project's other threads' by its ask alone; any other is never another
    /// thread's, whatever it names.
    #[test]
    fn only_a_shared_unlock_is_its_projects() {
        let project = |n: u8| ProjectId::parse(&format!("prj_01JD00000000000000000000{n:02}")).unwrap();
        let served = |shared: bool, action, of: Option<u8>, by: u8, from: Option<u8>, on: Option<u8>| {
            let unlocks = Unlocks::default();
            unlocks.grant(Lease { shared, project: of.map(project), ..lease(1, action) }, NOW);
            let (thread, project, ask) = (thread(by), from.map(project), on.map(ask));
            !unlocks.serving(&Use { thread: &thread, project: project.as_ref(), secret: "ITEM", action, ask: ask.as_ref(), part: None, place: None }, NOW).unwrap().is_empty()
        };
        let card = VaultUnlockAction::CardFill;
        for shared in [true, false] {
            for of in [Some(1), None] {
                assert!(served(shared, card, of, 1, of, None) && served(shared, card, of, 1, of, Some(1)), "its asker's: {shared} {of:?}");
                assert!(!served(shared, card, of, 1, of, Some(2)), "another ask's: {shared} {of:?}");
            }
        }
        assert!(served(true, card, Some(1), 2, Some(1), Some(1)), "its project's, naming it");
        assert!(!served(true, card, Some(1), 2, Some(1), None), "its ask is not named");
        assert!(!served(true, card, Some(1), 2, Some(1), Some(2)), "another ask is named");
        assert!(!served(true, card, Some(1), 2, Some(2), Some(1)), "another project's");
        assert!(!served(true, card, Some(1), 2, None, Some(1)), "a project's, from outside one");
        assert!(!served(true, card, None, 2, None, Some(1)), "outside projects, its asker's alone");
        assert!(!served(true, card, None, 2, Some(1), Some(1)), "one outside projects, from a project");
        for action in [card, VaultUnlockAction::LoginFill, VaultUnlockAction::Totp, VaultUnlockAction::SecretEnv] {
            for on in [None, Some(1)] {
                assert!(!served(false, action, Some(1), 2, Some(1), on), "{action:?} {on:?}");
            }
        }
        // Which project it ends outside of: none for its asker's own.
        let tied = |shared: bool, by: Option<ThreadId>| Lease { shared, thread: by, project: Some(project(1)), ..lease(1, card) }.id().shared_in;
        assert_eq!((tied(true, Some(thread(1))), tied(false, None), tied(false, Some(thread(1)))), (Some(project(1)), Some(project(1)), None));
    }

    #[test]
    fn a_code_takes_an_unlock_whole_and_a_fill_ten_fields_of_it() {
        let unlocks = Unlocks::default();
        for action in [VaultUnlockAction::Totp, VaultUnlockAction::SecretEnv] {
            let id = unlocks.grant(lease(1, action), NOW);
            assert!(matches!(used(&unlocks, &id, None, NOW), Ok(Material::Value(v)) if v.as_str() == "value"));
            assert!(used(&unlocks, &id, None, NOW).is_err(), "once");
        }
        for action in [VaultUnlockAction::CardFill, VaultUnlockAction::LoginFill] {
            let id = unlocks.grant(lease(2, action), NOW);
            assert_eq!((0..15).filter(|_| used(&unlocks, &id, Some(&tab("T1")), NOW + 60 * 60_000).is_ok()).count(), 10);
            assert!(unlocks.state().leases.is_empty(), "the last lets it go");
        }
    }

    /// P1-3: four hours to begin in, then one tab and five minutes.
    #[test]
    fn a_fills_first_field_makes_its_unlock_that_one_tabs_checkout() {
        let unlocks = Unlocks::default();
        let id = unlocks.grant(lease(1, VaultUnlockAction::LoginFill), NOW);
        let first = NOW + 14_399_999;
        assert_eq!(used(&unlocks, &id, None, first).err(), Some(NotUsed::Elsewhere), "a fill names its tab");
        assert!(used(&unlocks, &id, Some(&tab("T1")), first - 1).is_ok());
        assert_eq!(used(&unlocks, &id, Some(&tab("T2")), first).err(), Some(NotUsed::Elsewhere));
        assert_eq!(used(&unlocks, &id, Some(&Place { node: "nod_b".into(), target: "T1".into() }), first).err(), Some(NotUsed::Elsewhere));
        let thread = thread(1);
        let wanted = |place| Use { thread: &thread, project: None, secret: "ITEM", action: VaultUnlockAction::LoginFill, ask: None, part: None, place };
        let (here, there) = (tab("T1"), tab("T2"));
        assert_eq!(unlocks.serving(&wanted(Some(&there)), first), Err(NotUsed::Elsewhere));
        assert_eq!(unlocks.serving(&wanted(Some(&here)), first), Ok(vec![id.clone()]));
        assert!(used(&unlocks, &id, Some(&here), first).is_ok(), "the refused ones took nothing of it");
        assert!(used(&unlocks, &id, Some(&here), first + SPEND_CHECKOUT_MS - 2).is_ok(), "begun in its four hours, its window is whole");
        assert!(used(&unlocks, &id, Some(&here), first + SPEND_CHECKOUT_MS - 1).is_err());

        let id = unlocks.grant(lease(2, VaultUnlockAction::CardFill), NOW);
        assert!(used(&unlocks, &id, Some(&here), NOW).is_ok());
        assert!(used(&unlocks, &id, Some(&here), NOW + SPEND_CHECKOUT_MS - 1).is_ok());
        assert_eq!(used(&unlocks, &id, Some(&here), NOW + SPEND_CHECKOUT_MS).err(), Some(NotUsed::Gone), "its window is over");
    }

    #[test]
    fn of_first_fills_in_two_tabs_at_once_one_has_the_unlock() {
        for _ in 0..50 {
            let unlocks = Unlocks::default();
            let id = unlocks.grant(lease(1, VaultUnlockAction::CardFill), NOW);
            let start = std::sync::Barrier::new(4);
            let had: Vec<bool> = std::thread::scope(|scope| {
                let tries: Vec<_> = (0..4)
                    .map(|n| {
                        let (unlocks, id, start) = (&unlocks, &id, &start);
                        scope.spawn(move || {
                            start.wait();
                            used(unlocks, id, Some(&tab(&format!("T{n}"))), NOW).is_ok()
                        })
                    })
                    .collect();
                tries.into_iter().map(|t| t.join().unwrap()).collect()
            });
            assert_eq!(had.iter().filter(|had| **had).count(), 1);
            assert_eq!(unlocks.state().leases[0].fills, 1);
        }
    }

    /// A fill holds its unlock for its tab; one that never left the hub gives
    /// it back whole, and only one counted begins the checkout.
    #[test]
    fn a_fill_never_sent_leaves_its_unlock_whole() {
        let (t1, t2) = (tab("T1"), tab("T2"));
        for action in [VaultUnlockAction::CardFill, VaultUnlockAction::LoginFill] {
            let (unlocks, clock) = (Unlocks::default(), crate::ManualClock::at(NOW));
            let id = unlocks.grant(lease(1, action), NOW);
            let hold = |place: &Place| unlocks.use_fill_reserve(&id, place, 7, 3, &clock).map(|(_, held)| held);
            for _ in 0..3 * SPEND_FILLS_MOST {
                drop(hold(&t1).unwrap());
                assert!(!hold(&t2).unwrap().settle(Ended::Unsent));
            }
            let thread = thread(1);
            let wanted = |place| Use { thread: &thread, project: None, secret: "ITEM", action, ask: None, part: None, place: Some(place) };
            // Under way in one tab, it is no other's, until both are over.
            let (one, two) = (hold(&t1).unwrap(), hold(&t1).unwrap());
            for _ in 0..2 {
                assert_eq!(hold(&t2).err(), Some(NotUsed::Elsewhere));
                assert_eq!(unlocks.serving(&wanted(&t2), NOW), Err(NotUsed::Elsewhere));
                assert_eq!(unlocks.serving(&wanted(&t1), NOW), Ok(vec![id.clone()]));
            }
            drop(one);
            assert_eq!(hold(&t2).err(), Some(NotUsed::Elsewhere));
            drop(two);
            // An hour on, as whole as it was: the first counted begins it.
            clock.advance(60 * 60_000);
            let first = hold(&t2).expect("none was sent");
            let now = clock.advance(20_000);
            assert!(first.settle(Ended::Made));
            assert_eq!(hold(&t1).err(), Some(NotUsed::Elsewhere));
            // Ten made or under way, and never an eleventh: told to try
            // again, for one may come back.
            let mut held: Vec<_> = (0..9).map(|_| hold(&t2).unwrap()).collect();
            assert_eq!((hold(&t2).err(), hold(&t1).err()), (Some(NotUsed::Busy), Some(NotUsed::Elsewhere)));
            assert_eq!((unlocks.serving(&wanted(&t2), now), unlocks.serving(&wanted(&t1), now)), (Err(NotUsed::Busy), Err(NotUsed::Elsewhere)));
            assert_eq!(NotUsed::Busy.said("ITEM"), "`ITEM` is being filled now, try again");
            drop(held.pop());
            held.push(hold(&t2).expect("one came to nothing"));
            held.into_iter().for_each(|held| assert!(held.settle(Ended::Made)));
            assert!(unlocks.state().leases.is_empty(), "the tenth lets it go");

            let id = unlocks.grant(lease(2, action), now);
            let (_, first) = unlocks.use_fill_reserve(&id, &t1, 7, 3, &clock).unwrap();
            let now = clock.advance(20_000);
            assert!(first.settle(Ended::Made));
            assert!(used(&unlocks, &id, Some(&t1), now + SPEND_CHECKOUT_MS - 1).is_ok(), "five minutes from when it was counted");
            assert!(used(&unlocks, &id, Some(&t1), now + SPEND_CHECKOUT_MS).is_err());
        }
    }

    /// Sent and never settled (its caller gone), a fill is counted and its
    /// tab the one tab: the page may have read the value.
    #[test]
    fn a_fill_dropped_once_sent_is_counted() {
        let (t1, t2) = (tab("T1"), tab("T2"));
        for action in [VaultUnlockAction::CardFill, VaultUnlockAction::LoginFill] {
            let (unlocks, clock) = (Unlocks::default(), crate::ManualClock::at(NOW));
            let id = unlocks.grant(lease(1, action), NOW);
            let (_, mut held) = unlocks.use_fill_reserve(&id, &t1, 7, 3, &clock).unwrap();
            held.sent();
            clock.advance(20_000);
            drop(held);
            assert_eq!(unlocks.state().leases[0].fills, 1);
            assert_eq!(used(&unlocks, &id, Some(&t2), NOW + 20_000).err(), Some(NotUsed::Elsewhere));
            assert!(used(&unlocks, &id, Some(&t1), NOW + 20_000 + SPEND_CHECKOUT_MS).is_err(), "its five minutes began");
        }
    }

    /// Refused before anything of the value reached a page, a fill is given
    /// back, in whichever tab and with no checkout begun, thirty times; the
    /// next is counted. A new unlock has thirty of its own.
    #[test]
    fn refusals_before_entry_are_given_back_thirty_times() {
        let (unlocks, clock) = (Unlocks::default(), crate::ManualClock::at(NOW));
        for _ in 0..2 {
            let id = unlocks.grant(lease(1, VaultUnlockAction::CardFill), clock.now());
            let refused = |target: &str| unlocks.use_fill_reserve(&id, &tab(target), 7, 3, &clock).unwrap().1.settle(Ended::Refused);
            for n in 0..SPEND_PRE_ENTRY_REFUSALS_MOST {
                assert!(!refused(&format!("T{n}")), "{n}");
                clock.advance(60_000);
            }
            assert!(unlocks.state().leases[0].checkout.is_none());
            assert!(refused("T1"));
            assert_eq!(used(&unlocks, &id, Some(&tab("T2")), clock.now()).err(), Some(NotUsed::Elsewhere));
            for _ in 0..SPEND_FILLS_MOST - 1 {
                assert!(refused("T1"));
            }
            assert!(unlocks.state().leases.is_empty(), "the tenth lets it go");
        }
    }

    /// A first field sent in the unlock's last moment is counted after it and
    /// begins no checkout: its four hours end when they do. Counted in time,
    /// it begins one whole. An unlock ended meanwhile stays ended, and its
    /// part's next is not touched.
    #[test]
    fn a_fill_under_way_as_its_unlock_ends() {
        let t1 = tab("T1");
        for ended in [Ended::Made, Ended::Refused, Ended::Unsent] {
            let (unlocks, clock) = (Unlocks::default(), crate::ManualClock::at(NOW + VAULT_UNLOCK_TTL_MS - 1));
            let id = unlocks.grant(lease(1, VaultUnlockAction::CardFill), NOW);
            let [one, two] = [(); 2].map(|()| unlocks.use_fill_reserve(&id, &t1, 7, 3, &clock).unwrap().1);
            let over = clock.advance(1);
            unlocks.purge(over);
            assert_eq!(used(&unlocks, &id, Some(&t1), over).err(), Some(NotUsed::Gone), "its four hours are over");
            assert_eq!(one.settle(ended), ended == Ended::Made);
            {
                let state = unlocks.state();
                assert_eq!((state.leases[0].fills, state.leases[0].checkout.is_none()), (u32::from(ended == Ended::Made), true));
            }
            assert_eq!(used(&unlocks, &id, Some(&t1), over).err(), Some(NotUsed::Gone), "still over");
            two.settle(ended);
            unlocks.purge(over);
            assert!(unlocks.ids().is_empty());
        }
        let (unlocks, clock) = (Unlocks::default(), crate::ManualClock::at(NOW + VAULT_UNLOCK_TTL_MS - 1));
        let id = unlocks.grant(lease(1, VaultUnlockAction::CardFill), NOW);
        assert!(unlocks.use_fill_reserve(&id, &t1, 7, 3, &clock).unwrap().1.settle(Ended::Made));
        assert!(used(&unlocks, &id, Some(&t1), clock.now() + SPEND_CHECKOUT_MS - 1).is_ok(), "begun in them, its window is whole");

        for ended in [Ended::Made, Ended::Refused, Ended::Unsent] {
            let (unlocks, clock) = (Unlocks::default(), crate::ManualClock::at(NOW));
            let id = unlocks.grant(lease(1, VaultUnlockAction::LoginFill), NOW);
            let (_, held) = unlocks.use_fill_reserve(&id, &t1, 7, 3, &clock).unwrap();
            unlocks.revoke_ask(ask(1).as_str());
            let next = unlocks.grant(lease(1, VaultUnlockAction::LoginFill), NOW);
            held.settle(ended);
            assert_eq!(unlocks.ids(), vec![next]);
            let state = unlocks.state();
            assert_eq!((state.leases[0].fills, state.leases[0].in_flight, state.leases[0].refusals), (0, 0, 0));
        }
    }

    /// P1-2, P2-2: an unlock is of one lock and one version of its item.
    #[test]
    fn an_unlock_of_another_lock_or_version_gives_nothing() {
        let unlocks = Unlocks::default();
        for (lock_gen, version) in [(8, 3), (7, 4)] {
            let id = unlocks.grant(lease(1, VaultUnlockAction::Totp), NOW);
            assert_eq!(unlocks.use_now(&id, lock_gen, version, NOW).err(), Some(NotUsed::Gone));
            assert!(unlocks.state().leases.is_empty(), "wiped");
        }
        let id = unlocks.grant(lease(1, VaultUnlockAction::Totp), NOW);
        unlocks.revoke_secret("OTHER");
        assert!(unlocks.ids().contains(&id));
        unlocks.revoke_secret("ITEM");
        assert!(unlocks.ids().is_empty());
    }

    /// P2-1: what is known of a part's old unlock is never its new one's.
    #[test]
    fn a_parts_next_unlock_is_not_its_last() {
        let unlocks = Unlocks::default();
        let old = unlocks.grant(lease(1, VaultUnlockAction::Totp), NOW);
        let new = unlocks.grant(lease(1, VaultUnlockAction::Totp), NOW);
        assert_ne!(old, new);
        assert_eq!(unlocks.ids(), vec![new.clone()], "one a part");
        unlocks.revoke(&old);
        assert!(used(&unlocks, &old, None, NOW).is_err());
        assert!(used(&unlocks, &new, None, NOW).is_ok());
    }

    #[tokio::test]
    async fn an_asks_unlocks_go_one_at_a_time() {
        let unlocks = Arc::new(Unlocks::default());
        let first = unlocks.turn(&ask(1)).await;
        // Another ask's never waits for it.
        drop(unlocks.turn(&ask(2)).await);
        let waiting = tokio::spawn({
            let unlocks = unlocks.clone();
            async move {
                let _turn = unlocks.turn(&ask(1)).await;
            }
        });
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        drop(first);
        waiting.await.unwrap();
        drop(unlocks.turn(&ask(3)).await);
        assert_eq!(unlocks.turns.lock().unwrap().len(), 1, "a turn over is let go");
    }

    #[test]
    fn unlocks_are_taken_all_or_none_and_end_together() {
        let unlocks = Unlocks::default();
        let one = unlocks.grant(lease(1, VaultUnlockAction::SecretEnv), NOW);
        let two = unlocks.grant(lease(2, VaultUnlockAction::SecretEnv), NOW);
        let none = LeaseId { ask: ask(3), ..one.clone() };
        assert!(unlocks.take_all(&[one.clone(), none], NOW).is_none());
        assert_eq!(unlocks.state().leases.len(), 2, "none was taken");
        let taken = unlocks.take_all(&[one.clone(), two], NOW).unwrap();
        assert_eq!(taken.len(), 2);
        assert!(unlocks.take_all(&[one], NOW).is_none());
        unlocks.grant(lease(1, VaultUnlockAction::Totp), NOW);
        unlocks.grant(lease(2, VaultUnlockAction::Totp), NOW);
        unlocks.revoke_ask(ask(1).as_str());
        assert_eq!(unlocks.state().leases.len(), 1);
        unlocks.clear();
        assert!(unlocks.state().leases.is_empty());
        assert_eq!(format!("{unlocks:?}"), "Unlocks { leases: 0, sessions: 0 }");
    }

    struct At(std::sync::atomic::AtomicI64);

    impl crate::Clock for At {
        fn now(&self) -> Millis {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// P2-3 and the minor on what is given back: a job that never began
    /// gives its unlocks back as they were, once, within the bound, and
    /// never over a newer one or a changed item.
    #[test]
    fn a_job_that_never_began_gives_its_unlocks_back_once() {
        let dir = std::env::temp_dir().join(format!("pill-vault-refund-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let clock = Arc::new(At(std::sync::atomic::AtomicI64::new(NOW)));
        keys.unlocks.use_clock(clock.clone());
        let version = keys.put_typed_secret("ITEM", "value", NOW, None, &Default::default(), false).unwrap().unwrap();
        let (lock, ..) = LockRow::make("a vault password", NOW).unwrap();
        let lock_gen = keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap().lock_gen;
        let of = |n: u8| Lease { version, lock_gen, ..lease(n, VaultUnlockAction::SecretEnv) };
        let taken = |n: u8| {
            let id = keys.lease_granted(of(n), NOW).unwrap();
            JobUnlocks { keys: keys.clone(), leases: keys.unlocks.take_all(&[id], NOW).unwrap(), spent: Arc::default() }
        };
        let kept = || keys.unlocks.ids().len();

        let job = taken(1);
        assert_eq!((kept(), job.value("ITEM"), job.value("OTHER")), (0, Some("value"), None));
        drop(job);
        assert_eq!(kept(), 1, "given back");
        // Its part unlocked anew meanwhile stands instead.
        let job = taken(1);
        let newer = keys.lease_granted(of(1), NOW).unwrap();
        drop(job);
        assert_eq!(keys.unlocks.ids(), vec![newer]);
        keys.unlocks.clear();
        // Handed over, it is used up.
        let job = taken(1);
        job.spent_flag().store(true, Ordering::Release);
        drop(job);
        assert_eq!(kept(), 0);
        // Never more than there may be at once.
        let job = taken(1);
        for n in 0..LEASES_MOST {
            keys.lease_granted(Lease { part: format!("p{n}"), ..of(2) }, NOW).unwrap();
        }
        drop(job);
        assert_eq!(kept(), LEASES_MOST);
        keys.unlocks.clear();
        // SEC-7A: where its item was synced from not read, it may be gone
        // upstream, and stands no more.
        let job = taken(1);
        assert_eq!(job.item_stands(&job.leases[0], NOW), Ok(()));
        let source = |value: &str| assert_eq!(keys.test_conn().execute(&format!("UPDATE secret_meta SET source_id = {value} WHERE name = 'ITEM'"), []).unwrap(), 1);
        source("x'ff'");
        assert!(job.item_stands(&job.leases[0], NOW).is_err());
        source("NULL");
        drop(job);
        keys.unlocks.clear();
        // Lapsed while it waited, or its item kept anew: nothing comes back.
        let job = taken(1);
        clock.0.store(NOW + VAULT_UNLOCK_TTL_MS, Ordering::SeqCst);
        drop(job);
        assert_eq!(kept(), 0);
        clock.0.store(NOW, Ordering::SeqCst);
        let job = taken(1);
        keys.put_typed_secret("ITEM", "another", NOW, None, &Default::default(), false).unwrap();
        drop(job);
        assert_eq!(kept(), 0);
        assert!(keys.lease_granted(of(1), NOW).is_err(), "opened at the version before");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// P1-2: the vault opened, then its password changed or turned off: what
    /// was opened gives no unlock, no Settings and no second change.
    #[tokio::test]
    async fn what_was_opened_before_a_change_gives_nothing_after_it() {
        let dir = std::env::temp_dir().join(format!("pill-vault-gen-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let version = keys.put_typed_secret("ITEM", "value", NOW, None, &Default::default(), false).unwrap().unwrap();
        let (lock, ..) = LockRow::make("a vault password", NOW).unwrap();
        keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap();
        let open = |password: &str| {
            let proof = Proof::Password(Zeroizing::new(password.to_owned()));
            keys.vault_open(proof, NOW)
        };
        let of = |opened: &Opened| Lease { version, lock_gen: opened.lock.lock_gen, ..lease(1, VaultUnlockAction::Totp) };
        let refused = |why: Rejected| assert_eq!(why, Rejected::conflict(LOCK_CHANGED));

        // Each opened, and one unlock and one screen given, before it.
        let [a, b, c, d, e] = [open("a vault password").await, open("a vault password").await, open("a vault password").await, open("a vault password").await, open("a vault password").await].map(|opened| opened.ok().unwrap());
        let early = keys.lease_granted(of(&a), NOW).unwrap();
        let (token, _) = keys.settings_opened(member(1), a.key, a.lock.lock_gen, NOW).unwrap();
        let (next, _) = b.lock.rewrap(&b.key, "another password", false, NOW).unwrap();
        keys.vault_lock_change(&b.lock, &next, &b.key).unwrap();

        assert_eq!(keys.unlock_used(&early, "ITEM", NOW).err(), Some(NotUsed::Gone), "given before it");
        assert!(keys.unlocks.session(&member(1), token.expose(), NOW, true).is_none());
        refused(keys.lease_granted(of(&c), NOW).unwrap_err());
        refused(keys.settings_opened(member(1), c.key, c.lock.lock_gen, NOW).unwrap_err());
        assert_eq!(keys.vault_lock_disable(&d.lock, &d.key, NOW).unwrap_err(), LOCK_CHANGED);
        assert_eq!(keys.vault_lock_change(&e.lock, &next, &e.key).unwrap_err(), LOCK_CHANGED);
        assert!(keys.vault_lock_on() && keys.vault_sealed("ITEM"));

        // Turned off, and on again under the same password: another lock.
        let last = open("another password").await.ok().unwrap();
        let off = open("another password").await.ok().unwrap();
        keys.vault_lock_disable(&off.lock, &off.key, NOW).unwrap();
        refused(keys.lease_granted(of(&last), NOW).unwrap_err());
        let (again, ..) = LockRow::make("another password", NOW).unwrap();
        keys.vault_lock_enable(&again, &Default::default(), TypedIn::App).unwrap();
        refused(keys.lease_granted(of(&last), NOW).unwrap_err());
        assert!(keys.unlocks.ids().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// P2-5: a plain yes is held to the lock itself, whatever the record
    /// says of it yet; so is a name a locked item has (P1-1).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_plain_yes_is_held_to_the_lock_before_the_record_knows() {
        let dir = std::env::temp_dir().join(format!("pill-vault-lag-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let owner = Actor::Member { member: owner };
        let send = |name: &'static str, args: serde_json::Value| hub.way.send(owner.clone(), None, name, args, vec![]);
        let raised = send("ask.raise", serde_json::json!({ "title": "Pay", "context": "The flight is held until tonight and needs paying for.", "parts": [
            { "id": "pay", "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 100, "currency": "EUR", "how_often": "once", "card": "CARD" },
            { "id": "cash", "kind": "spend", "vendor": "A cafe", "item": "Lunch", "amount": 100, "currency": "EUR", "how_often": "once" },
        ] }));
        let card = serde_json::json!({ "cardholder": "A Member", "number": "4242 4242 4242 4242", "exp_month": 12, "exp_year": 2030, "cvv": "987" }).to_string();
        send("secret.save", serde_json::json!({ "name": "CARD", "kind": "card", "value": card })).await.expect("kept");
        let Output::Raised { ask } = raised.await.expect("raised").output else { unreachable!() };
        send("harness.add", serde_json::json!({ "name": "a-harness", "version": "1" })).await.expect("added");
        let Output::Created { row: thread } = send("thread.create", serde_json::json!({ "title": "Book a flight", "harness": "a-harness" })).await.expect("made").output else { unreachable!() };
        let thread = ThreadId::parse(&thread.id).unwrap();
        let part = serde_json::json!({ "id": "pay", "kind": "spend", "vendor": "An airline", "item": "A flight", "amount": 100, "currency": "EUR", "how_often": "once", "card": "CARD" });
        let of_thread = serde_json::json!({ "thread": thread, "title": "Pay", "context": "The flight is held until tonight and needs paying for.", "parts": [part] });
        let Output::Raised { ask: asked } = hub.way.send(Actor::Thread { thread: thread.clone() }, None, "ask.raise", of_thread, vec![]).await.expect("raised").output else { unreachable!() };
        let (lock, ..) = LockRow::make("a vault password", NOW).unwrap();
        hub.keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap();
        assert!(!hub.way.vault_lock_settings().await.unwrap().enabled, "the premise: the record is not told");
        let yes = |part: &str| serde_json::json!({ "ask": ask.id, "part": part, "value": { "kind": "yes" } });
        let plain = send("ask.answer", yes("pay")).await.unwrap_err();
        assert_eq!(plain, Rejected::not_allowed(pill_record::VAULT_PASSWORD_NEEDED));
        assert_eq!(send("ask.answer_many", serde_json::json!({ "answers": [yes("cash"), yes("pay")] })).await.unwrap_err(), plain);
        // Nor on the thread's own way to answer, its part named or not.
        let respond = |response: serde_json::Value| serde_json::json!({ "thread": thread, "request": asked.id, "response": response });
        for response in [serde_json::json!({ "kind": "yes" }), serde_json::json!({ "pay": { "kind": "yes" } })] {
            assert_eq!(send("thread.respond", respond(response)).await.unwrap_err(), plain);
        }
        send("thread.respond", respond(serde_json::json!({ "kind": "no" }))).await.expect("a no needs no password");
        send("ask.answer", yes("cash")).await.expect("one that names no card");
        assert!(hub.way.vault_lock_noted().await && hub.way.vault_lock_settings().await.unwrap().enabled);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// P2-1 (Step 4): a change whose caller is gone as soon as it is made
    /// still tells the owner, once: by the next minute's tick, or as the hub
    /// starts again. Made again on a `keys.db` put back from an older copy,
    /// under a lock's number used before, it is told anew.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_change_nobody_waits_for_still_tells_the_owner_once() {
        let dir = std::env::temp_dir().join(format!("pill-vault-owed-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        async fn told(hub: &crate::Hub) -> Vec<(String, String)> {
            let mut notices = hub.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap();
            notices.retain(|notice| notice.for_member && notice.text.contains("Vault password"));
            notices.sort_by_key(|notice| notice.created_rev);
            notices.into_iter().map(|notice| (notice.text, notice.key.unwrap_or_default())).collect()
        }
        /// Waits until the hub's start, which tells what was owed before it
        /// in a task of its own, has told it.
        async fn start_told(hub: &crate::Hub) {
            for _ in 0..400 {
                if hub.keys.vault_notices_owed().unwrap().is_empty() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            panic!("the hub's start told nothing of what was owed: {:?}", hub.keys.vault_notices_owed());
        }
        // One owed before the hub starts shows when its start has told what
        // it found: later, on a busy machine, it would tell the change below
        // before the premise is read.
        crate::keys::Keys::open_given(&config.keys_path(), &config.local_key_path(), config.master_key.clone()).unwrap().owe_vault_notice("owed-before-the-start", "Another");
        let hub = crate::Hub::start(config.clone(), clock.clone()).await.unwrap();
        start_told(&hub).await;
        let (lock, key, _) = LockRow::make("a vault password", NOW).unwrap();
        hub.keys.vault_lock_enable(&lock, &Default::default(), TypedIn::Link).unwrap();
        assert!(told(&hub).await.is_empty() && hub.keys.vault_notices_owed().unwrap().len() == 1, "the premise: changed, and nobody told");
        for _ in 0..2 {
            hub.way.vault_unlock_tick().await;
        }
        let on = told(&hub).await;
        assert_eq!(on.iter().map(|(text, _)| text.as_str()).collect::<Vec<_>>(), ["The Vault password was set on a link (17 March 2030, 17:46 UTC). If you were not shown a recovery key, make a new one in Settings → Vault."]);
        assert!(hub.keys.vault_notices_owed().unwrap().is_empty());

        // The hub stopped right after the next one, and started a day later.
        let row = hub.keys.vault_lock_row().unwrap().unwrap();
        hub.keys.vault_lock_disable(&row, &key, NOW + 1).unwrap();
        hub.stop().await;
        clock.advance(24 * 60 * 60 * 1000);
        let hub = crate::Hub::start(config, clock).await.unwrap();
        start_told(&hub).await;
        let texts: Vec<String> = told(&hub).await.into_iter().map(|(text, _)| text).collect();
        assert_eq!(texts, ["The Vault password was set on a link (17 March 2030, 17:46 UTC). If you were not shown a recovery key, make a new one in Settings → Vault.", "The Vault password was turned off in the app (17 March 2030, 17:46 UTC)"], "each says when it was done");

        // The same number again, as a copy from before it gives.
        hub.keys.forget_vault_generations();
        let (again, ..) = LockRow::make("a vault password", NOW + 2).unwrap();
        assert_eq!(hub.keys.vault_lock_enable(&again, &Default::default(), TypedIn::App).unwrap().lock_gen, row.lock_gen);
        hub.way.vault_notices_told().await;
        let all = told(&hub).await;
        assert_eq!((all.len(), all[2].0.as_str()), (3, "The Vault password was set in the app (17 March 2030, 17:46 UTC). If you were not shown a recovery key, make a new one in Settings → Vault."));
        assert!(all[2].1 != on[0].1 && all.iter().all(|(_, key)| key.starts_with(pill_proto::VAULT_PASSWORD_NOTICE)), "{all:?}");

        // One the record will never take is let go of and holds up no later
        // one. One whose command id was taken beforehand is told all the same.
        for (key, text) in [("vault-password:on:9:1", ""), ("vault-password:off:9:2", "The Vault password was turned off later")] {
            hub.keys.owe_vault_notice(key, text);
        }
        let taken = Command::NoticePost(serde_json::from_value(serde_json::json!({ "text": "Another" })).unwrap());
        hub.record.hub("notice:vault-password:off:9:2", taken).await.unwrap();
        hub.way.vault_notices_told().await;
        assert_eq!(told(&hub).await.len(), 4, "the later one is told");
        assert!(hub.keys.vault_notices_owed().unwrap().is_empty(), "nor is the other tried for good");
        // One it cannot take now is owed until it can.
        hub.keys.owe_vault_notice("vault-password:on:10:3", "The Vault password was set later still");
        hub.record.freeze(true).await;
        hub.way.vault_notices_told().await;
        assert_eq!(hub.keys.vault_notices_owed().unwrap().len(), 1);
        hub.record.freeze(false).await;
        hub.way.vault_unlock_tick().await;
        assert!(told(&hub).await.len() == 5 && hub.keys.vault_notices_owed().unwrap().is_empty());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// VP-3a: a move that freezes the record while a change's password is
    /// hashed has it refused, never written after the copy; and the move
    /// waits for one that got as far as writing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_change_a_move_overtakes_is_refused_and_one_being_written_is_waited_for() {
        let dir = scratch("move-overtakes");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let mut config = crate::Config::at(dir.join("hub"));
        config.vault_password_enabled = true;
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let by = Actor::Member { member: owner };
        let lock_gen = || hub.keys.vault_lock_row().unwrap().map(|row| row.lock_gen);
        for (command, args) in [
            ("vault.password_enable", serde_json::json!({ "password": "a vault password" })),
            ("vault.password_change", serde_json::json!({ "current_password": "a vault password", "new_password": "another password" })),
            ("vault.password_disable", serde_json::json!({ "password": "a vault password" })),
        ] {
            let was = lock_gen();
            let writing = hub.keys.vault_rekey.read().await;
            let (way, member, sent) = (hub.way.clone(), by.clone(), args.clone());
            let asked = tokio::spawn(async move { way.send(member, None, command, sent, vec![]).await });
            // Past its first look at the freeze; the lock is what it waits for.
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            assert!(!asked.is_finished(), "the premise: {command}");
            hub.record.freeze(true).await;
            drop(writing);
            let refused = asked.await.unwrap().expect_err(command);
            assert!(crate::record::is_frozen_out(&refused), "{command}: {refused:?}");
            assert_eq!(lock_gen(), was, "{command} wrote nothing");
            hub.record.freeze(false).await;
            // Each next one is tried on a vault that is locked.
            if was.is_none() {
                hub.way.send(by.clone(), None, command, args, vec![]).await.unwrap();
            }
        }

        hub.way.send(by.clone(), None, "workspace.move_hub", serde_json::json!({ "dest": { "kind": "new", "mode": "standalone" } }), vec![]).await.unwrap();
        let writing = hub.keys.vault_rekey.write().await;
        let to = dir.join("snapshot");
        let moved = {
            let (record, keys, data, to, by) = (hub.record.clone(), hub.keys.clone(), dir.join("hub"), to.clone(), by.clone());
            tokio::spawn(async move { crate::mobility::export(&record, &keys, None, &data, &to, &by, std::time::Duration::from_secs(5)).await })
        };
        for _ in 0..400 {
            if hub.record.is_frozen() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(hub.record.is_frozen() && !moved.is_finished() && !hub.record.is_demoted(), "copied once the password is written");
        drop(writing);
        moved.await.unwrap().unwrap();
        // The hub is the other machine's now: its password is not changed here.
        let refused = hub.way.send(by, None, "vault.password_disable", serde_json::json!({ "password": "a vault password" }), vec![]).await.unwrap_err();
        assert!(refused.to_string().contains("moved to another machine"), "{refused:?}");
        assert!(lock_gen().is_some());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What is kept in `keys.db` alone is never written once a move copies
    /// it: each command that keeps, changes or lets go of a secret, sent
    /// before the freeze and overtaken by it or sent after, is refused with
    /// nothing written, is good again once the copy is called off, and is
    /// refused for good on the copy left behind.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_secret_is_not_written_while_a_move_copies_the_vault() {
        let dir = scratch("move-secrets");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let mut config = crate::Config::at(dir.join("hub"));
        config.features_override = Some("agent_vault_writes".into());
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let owner = Actor::Member { member: owner };
        let sent = |by: &Actor, name: &'static str, args: serde_json::Value| {
            let (way, by) = (hub.way.clone(), by.clone());
            async move { way.send(by, None, name, args, vec![]).await }
        };
        let made = |applied: Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        sent(&owner, "harness.add", serde_json::json!({ "name": "a-harness", "version": "1" })).await.unwrap();
        // Home's: a project opens on a setup discussion, whose turn no node
        // here ever ends, and a move waits for every turn.
        let thread = made(sent(&owner, "thread.create", serde_json::json!({ "title": "Keeps one", "harness": "a-harness" })).await.unwrap());
        let agent = Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
        let key = |name: &str, value: &str, replace: bool| serde_json::json!({ "name": name, "kind": "api_key", "value": value, "replace": replace });
        sent(&agent, "secret.store", key("acme", "value-one", false)).await.unwrap();
        sent(&agent, "secret.store", key("acme", "value-two", true)).await.unwrap();
        sent(&owner, "secret.save", key("own", "value-own", false)).await.unwrap();

        let now = || (["acme", "own", "new", "saved"].map(|name| (hub.keys.secret(name).map(|(value, version)| (value.to_string(), version)), hub.keys.secret_owner(name))), hub.keys.secret_history("acme").unwrap().len());
        let commands = [
            (&agent, "secret.store", key("new", "value-new", false)),
            (&agent, "secret.store", key("acme", "value-three", true)),
            (&owner, "secret.restore_version", serde_json::json!({ "name": "acme", "version": 1 })),
            (&owner, "secret.set_owner", serde_json::json!({ "name": "acme", "owner": "workspace" })),
            (&owner, "secret.save", key("saved", "value-saved", false)),
            (&owner, "secret.delete", serde_json::json!({ "name": "own" })),
        ];
        let was = now();
        for (by, name, args) in &commands {
            // Overtaken: as far as the write, which the move holds off.
            let copying = hub.keys.vault_rekey.write().await;
            let asked = tokio::spawn(sent(by, name, args.clone()));
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            assert!(!asked.is_finished(), "the premise: {name} waits for the move");
            hub.record.freeze(true).await;
            drop(copying);
            let refused = asked.await.unwrap().expect_err(name);
            assert!(crate::record::is_frozen_out(&refused), "{name}: {refused:?}");
            // Sent as it is copied.
            let refused = sent(by, name, args.clone()).await.expect_err(name);
            assert!(crate::record::is_frozen_out(&refused), "{name}: {refused:?}");
            assert_eq!(now(), was, "{name} wrote nothing");
            hub.record.freeze(false).await;
        }
        // The copy called off, each is done.
        for (by, name, args) in &commands {
            let before = now();
            sent(by, name, args.clone()).await.unwrap_or_else(|why| panic!("{name}: {why:?}"));
            assert_ne!(now(), before, "{name}");
        }

        // One being written is waited for, and once moved none is.
        sent(&owner, "workspace.move_hub", serde_json::json!({ "dest": { "kind": "new", "mode": "standalone" } })).await.unwrap();
        let writing = hub.way.vault_writing().await.unwrap();
        let moved = {
            let (record, keys, data, to, by) = (hub.record.clone(), hub.keys.clone(), dir.join("hub"), dir.join("snapshot"), owner.clone());
            tokio::spawn(async move { crate::mobility::export(&record, &keys, None, &data, &to, &by, std::time::Duration::from_secs(5)).await })
        };
        for _ in 0..400 {
            if hub.record.is_frozen() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!moved.is_finished(), "copied once the secret is written: {:?}", moved.await);
        assert!(hub.record.is_frozen(), "the premise: it waits with the record frozen");
        drop(writing);
        moved.await.unwrap().unwrap();
        let was = now();
        let refused = sent(&owner, "secret.set_owner", serde_json::json!({ "name": "acme", "owner": "home" })).await.unwrap_err();
        assert!(refused.to_string().contains("moved to another machine"), "{refused:?}");
        assert!(sent(&agent, "secret.store", key("acme", "value-four", true)).await.is_err());
        assert_eq!(now(), was);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a move would leave behind of the vault's own bookkeeping is not
    /// written while it copies the hub, nor after: a link made, a password's
    /// try, a secret staged for an ask that is over. The hub left behind
    /// starts again with not a row of `keys.db` changed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn links_tries_and_staged_secrets_are_not_written_as_a_move_copies_the_hub() {
        const STAGED: &str = "integration-setup:ask_01JD0000000000000000000001:key";
        let dir = scratch("move-bookkeeping");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = || {
            let mut config = crate::Config::at(dir.join("hub"));
            config.vault_password_enabled = true;
            config
        };
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config().record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config(), clock.clone()).await.unwrap();
        let by = Actor::Member { member: owner.clone() };
        let link = || hub.way.send(by.clone(), None, "secret.intake_link", serde_json::json!({ "name": "later", "kind": "api_key" }), vec![]);
        let wrong = || hub.keys.vault_open(Proof::Password(Zeroizing::new("not the password".into())), NOW);
        hub.way.send(by.clone(), None, "vault.password_enable", serde_json::json!({ "password": "a vault password" }), vec![]).await.unwrap();
        assert!(crate::way_in::staged_setup_secret(STAGED), "the premise");
        hub.keys.put_hub_secret(STAGED, "a staged one", NOW).unwrap();
        let rows = || crate::keys::all_rows(&rusqlite::Connection::open(dir.join("hub").join("keys.db")).unwrap());
        let thread = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();

        // Refused as it is copied, with nothing written.
        hub.record.freeze(true).await;
        let was = rows();
        assert!(crate::record::is_frozen_out(&link().await.unwrap_err()));
        assert!(matches!(wrong().await.err(), Some(NotOpened::Other(refused)) if crate::record::is_frozen_out(&refused)));
        crate::integrations::drop_ended_staged_secrets_in(&hub.record, &hub.keys).await;
        hub.way.vault_unlock_tick().await;
        assert_eq!(rows(), was);
        hub.record.freeze(false).await;
        // Overtaken as the password is checked: the try stands counted, and
        // the right one opens nothing.
        let (begun, begins) = tokio::sync::oneshot::channel();
        let (finish, finished) = tokio::sync::oneshot::channel();
        *hub.keys.unlocks.held.lock().unwrap() = Some((begun, finished));
        let keys = hub.keys.clone();
        let opening = tokio::spawn(async move { keys.vault_open(Proof::Password(Zeroizing::new("a vault password".into())), NOW).await.err() });
        begins.await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), hub.keys.vault_rekey.write()).await.map(drop).expect("a move never waits for a password to be checked");
        hub.record.freeze(true).await;
        finish.send(()).unwrap();
        assert!(matches!(opening.await.unwrap(), Some(NotOpened::Other(refused)) if crate::record::is_frozen_out(&refused)));
        assert_eq!(hub.keys.vault_tries(), 1);
        hub.record.freeze(false).await;
        // The copy called off, each is done.
        link().await.unwrap();
        assert_eq!(wrong().await.err(), Some(NotOpened::Wrong { recovery: false }));
        assert_eq!(hub.keys.vault_tries(), 2);
        crate::integrations::drop_ended_staged_secrets_in(&hub.record, &hub.keys).await;
        assert!(!hub.keys.secret_kept(STAGED));

        hub.keys.put_hub_secret(STAGED, "a staged one", NOW).unwrap();
        hub.way.send(by.clone(), None, "workspace.move_hub", serde_json::json!({ "dest": { "kind": "new", "mode": "standalone" } }), vec![]).await.unwrap();
        moved(&hub, &by, &dir).await;
        let was = rows();
        assert!(link().await.is_err() && matches!(wrong().await.err(), Some(NotOpened::Other(_))));
        crate::integrations::drop_ended_staged_secrets_in(&hub.record, &hub.keys).await;
        assert!(hub.way.tokens.for_thread(&thread, NOW).unwrap_err().contains("moved to another machine"));
        assert_eq!(rows(), was);
        hub.stop().await;
        // Nor by its next start, which sweeps, binds and makes what is missing.
        let hub = crate::Hub::start(config(), clock).await.unwrap();
        assert!(hub.record.is_demoted(), "the premise");
        hub.stop().await;
        assert_eq!(rows(), was);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A locked login's replacement whose lock changes once its password was
    /// taken for checking is refused, with nothing written and the ask open;
    /// and one that is made leaves no unlock behind, of a thread's or of
    /// Settings.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_locked_logins_replacement_never_outlives_a_change_of_the_lock() {
        let dir = scratch("replace-rekeyed");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(dir.join("hub"));
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let by = Actor::Member { member: owner };
        let send = |name: &'static str, args: serde_json::Value| {
            let (way, by) = (hub.way.clone(), by.clone());
            async move { way.send(by, None, name, args, vec![]).await }
        };
        let login = |password: &str, notes: &str| serde_json::json!({ "username": "me", "password": password, "urls": ["https://bank.example.com"], "notes": notes }).to_string();
        send("secret.save", serde_json::json!({ "name": "BANK", "kind": "password", "value": login("first-0123", "PIN hint") })).await.unwrap();
        let parts = serde_json::json!([{ "id": "k", "kind": "secret", "name": "BANK", "what": "The bank's sign-in", "secret_kind": "password" }]);
        let ask = match send("ask.raise", serde_json::json!({ "title": "A login", "parts": parts })).await.unwrap().output {
            Output::Raised { ask } => ask.id,
            other => panic!("{other:?}"),
        };
        let (lock, ..) = LockRow::make("a vault password", NOW).unwrap();
        hub.keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap();
        let typed = |text: &str| Proof::Password(Zeroizing::new(text.to_owned()));
        let replace = |password: &str| send("vault.replace_secret_for_ask", serde_json::json!({ "ask": ask, "part": "k", "secret": login("second-0123", ""), "password": password }));
        let Opened { lock, key } = hub.keys.vault_open(typed("a vault password"), NOW).await.unwrap();
        let was = hub.keys.secret_names();

        let (started, finish) = hub.keys.unlocks.hold_next_try();
        let asked = tokio::spawn(replace("a vault password"));
        started.await.unwrap();
        let (next, _) = lock.rewrap(&key, "another password", false, NOW).unwrap();
        hub.keys.vault_lock_change(&lock, &next, &key).unwrap();
        finish.send(()).unwrap();
        let refused = asked.await.unwrap().unwrap_err();
        assert!(matches!(&refused, Rejected::Conflict { .. }) && refused.to_string().contains(LOCK_CHANGED), "{refused:?}");
        assert_eq!(hub.keys.secret_names(), was, "nothing was written");
        let id = ask.clone();
        let row = hub.record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap();
        assert!(row.state == AskState::Open && row.parts[0].answer.is_none());

        replace("another password").await.expect("written over");
        assert_eq!(hub.keys.unlocks_unused(), 0, "no thread's unlock");
        assert!(hub.keys.unlocks.state().sessions.is_empty(), "nor Settings'");
        assert!(hub.keys.try_secret_raw("BANK").is_err_and(|why| is_vault_locked_err(&why)), "locked still");
        let kept: serde_json::Value = serde_json::from_str(&hub.keys.open_vault_secret("BANK", &key).unwrap().unwrap().0).unwrap();
        assert_eq!((kept["password"].as_str(), kept["notes"].as_str()), (Some("second-0123"), Some("PIN hint")));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The other ways a secret is kept or let go hold to a move as the
    /// commands do: `pill-hub secret` on the socket, a secret form (its link
    /// good again once the copy is called off) and an ask's answer (never
    /// written and put back, which would leave a newer version behind).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_form_the_socket_and_an_answer_write_nothing_while_a_move_copies_the_vault() {
        let dir = scratch("move-other-ways");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(dir.join("hub"));
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let by = Actor::Member { member: owner.clone() };
        for name in ["own", "gone", "asked"] {
            hub.way.send(by.clone(), None, "secret.save", serde_json::json!({ "name": name, "kind": "api_key", "value": format!("{name}-before") }), vec![]).await.unwrap();
        }
        let ask = |name: &'static str| {
            let (way, by) = (hub.way.clone(), by.clone());
            async move {
                let parts = serde_json::json!([{ "id": "key", "kind": "secret", "name": name, "what": "The API key", "secret_kind": "api_key" }]);
                match way.send(by, None, "ask.raise", serde_json::json!({ "title": "A key", "parts": parts }), vec![]).await.unwrap().output {
                    Output::Raised { ask } => ask.id.to_string(),
                    other => panic!("{other:?}"),
                }
            }
        };
        let link = |args: serde_json::Value| {
            let (way, by) = (hub.way.clone(), by.clone());
            async move {
                match way.send(by, None, "secret.intake_link", args, vec![]).await.unwrap().output {
                    Output::SecretIntakeLink { url, .. } => url.split("&t=").nth(1).expect("a token in the link").to_owned(),
                    other => panic!("{other:?}"),
                }
            }
        };

        // One way each, with what it is told when refused.
        enum Way {
            Socket(serde_json::Value),
            Form(String),
            Answer(String),
        }
        let told = |one: &Way| -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>> {
            match one {
                Way::Socket(request) => on_the_socket(&hub, &owner, request.clone()),
                Way::Form(token) => Box::pin(on_a_form(hub.way.clone(), token.clone(), "a-form-value", false)),
                Way::Answer(ask) => {
                    let (way, by) = (hub.way.clone(), by.clone());
                    let args = serde_json::json!({ "ask": ask, "part": "key", "value": { "kind": "given", "secret": "an-answer-value", "replace": true } });
                    Box::pin(async move { way.send(by, None, "ask.answer", args, vec![]).await.map(drop).map_err(|why| why.to_string()) })
                }
            }
        };
        let now = || {
            let mut names = hub.keys.secret_names();
            names.sort();
            names.into_iter().map(|(name, version)| (hub.keys.secret(&name).map(|(value, _)| value.to_string()), hub.keys.secret_history(&name).unwrap().len(), name, version)).collect::<Vec<_>>()
        };

        let ways = [
            Way::Socket(serde_json::json!({ "name": "by-socket", "value": "a-socket-value" })),
            Way::Socket(serde_json::json!({ "name": "own", "value": "a-socket-value" })),
            Way::Socket(serde_json::json!({ "name": "gone", "drop": true })),
            Way::Form(link(serde_json::json!({ "name": "by-form", "secret_kind": "api_key" })).await),
            Way::Form(link(serde_json::json!({ "ask": ask("by-ask-form").await, "part": "key" })).await),
            Way::Answer(ask("asked").await),
        ];
        // Each once more, for the copy left behind.
        let after = [
            Way::Socket(serde_json::json!({ "name": "late", "value": "a-socket-value" })),
            Way::Socket(serde_json::json!({ "name": "own", "drop": true })),
            Way::Form(link(serde_json::json!({ "name": "late-form", "secret_kind": "api_key" })).await),
            Way::Form(link(serde_json::json!({ "ask": ask("late-ask-form").await, "part": "key" })).await),
            Way::Answer(ask("asked").await),
        ];

        let was = now();
        for (n, one) in ways.iter().enumerate() {
            // Overtaken: as far as the write, which the move holds off.
            let copying = hub.keys.vault_rekey.write().await;
            let asked = tokio::spawn(told(one));
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            assert!(!asked.is_finished(), "the premise: {n} waits for the move");
            hub.record.freeze(true).await;
            drop(copying);
            let refused = asked.await.unwrap().expect_err("overtaken");
            assert!(refused.contains("being copied for its move"), "{n}: {refused}");
            // Sent as it is copied.
            let refused = told(one).await.expect_err("frozen");
            assert!(refused.contains("being copied for its move"), "{n}: {refused}");
            assert_eq!(now(), was, "{n} wrote nothing");
            hub.record.freeze(false).await;
        }
        // The copy called off, each is done, a form by the same link.
        for (n, one) in ways.iter().enumerate() {
            let before = now();
            told(one).await.unwrap_or_else(|why| panic!("{n}: {why}"));
            assert_ne!(now(), before, "{n}");
        }

        hub.way.send(by.clone(), None, "workspace.move_hub", serde_json::json!({ "dest": { "kind": "new", "mode": "standalone" } }), vec![]).await.unwrap();
        crate::mobility::export(&hub.record, &hub.keys, None, &dir.join("hub"), &dir.join("snapshot"), &by, std::time::Duration::from_secs(5)).await.unwrap();
        let was = now();
        for (n, one) in after.iter().enumerate() {
            let refused = told(one).await.expect_err("moved");
            assert!(refused.contains("moved to another machine"), "{n}: {refused}");
        }
        assert_eq!(now(), was, "nothing is written on the copy left behind");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A Vault password's forms hold to a move as a secret's does (#84908
    /// P1-1): the one that sets it up, and the one that unlocks an item for
    /// an ask. Refused, the link is as good as it was, no try is counted and
    /// the ask is unanswered; and the move never waits for a password being
    /// checked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_password_form_spends_nothing_while_a_move_copies_the_vault() {
        const PASSWORD: &str = "a vault password";
        let later = |ms: u64| tokio::time::sleep(std::time::Duration::from_millis(ms));
        let dir = scratch("move-password-forms");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let mut config = crate::Config::at(dir.join("hub"));
        config.features_override = Some("agent_vault_writes".into());
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let owner = Actor::Member { member: owner };
        hub.way.send(owner.clone(), None, "harness.add", serde_json::json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
        let thread = match hub.way.send(owner.clone(), None, "thread.create", serde_json::json!({ "title": "Asks", "harness": "a-harness" }), vec![]).await.unwrap().output {
            Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let agent = Actor::Thread { thread };
        hub.way.send(agent.clone(), None, "secret.store", serde_json::json!({ "name": "acme", "kind": "api_key", "value": "value-one" }), vec![]).await.unwrap();

        // What a link has of it: whether it is good, and the tries it had.
        let link_now = |token: &str| {
            let digest = crate::keys::digest(token);
            (hub.keys.intake_spec(&digest, NOW).unwrap().is_some(), hub.keys.intake_tries(&digest).unwrap().unwrap_or(0))
        };
        let frozen_out = |told: Result<(), String>, what: &str| {
            let refused = told.expect_err(what);
            assert!(refused.contains("being copied for its move"), "{what}: {refused}");
        };
        // Overtaken as it waits to write, then sent as the hub is copied.
        let refused_whole = async |token: &str, typed: &'static str, deny: bool| {
            let copying = hub.keys.vault_rekey.write().await;
            let asked = tokio::spawn(on_a_form(hub.way.clone(), token.to_owned(), typed, deny));
            later(500).await;
            assert!(!asked.is_finished(), "the premise: it waits for the move");
            hub.record.freeze(true).await;
            drop(copying);
            frozen_out(asked.await.unwrap(), "overtaken");
            frozen_out(on_a_form(hub.way.clone(), token.to_owned(), typed, deny).await, "as it is copied");
            assert_eq!(link_now(token), (true, 0), "the link is as it was");
            hub.record.freeze(false).await;
        };

        let setup = a_link(&hub, &owner, serde_json::json!({ "mode": "vault_password_setup" })).await;
        refused_whole(&setup, PASSWORD, false).await;
        assert!(!hub.keys.vault_lock_on());
        on_a_form(hub.way.clone(), setup, PASSWORD, false).await.expect("set, by the same link");
        assert!(hub.keys.vault_lock_on());

        let unlock = async || {
            let part = serde_json::json!({ "id": "u", "kind": "vault_unlock", "secret": "acme", "action": "secret_env", "reason": "Run the job" });
            let raise = serde_json::json!({ "title": "The key", "context": "The nightly job needs a key the owner keeps locked in the vault.", "parts": [part] });
            let ask = match hub.way.send(agent.clone(), None, "ask.raise", raise, vec![]).await.unwrap().output {
                Output::Raised { ask } => ask.id,
                other => panic!("{other:?}"),
            };
            let token = a_link(&hub, &agent, serde_json::json!({ "mode": "vault_unlock", "ask": ask, "part": "u" })).await;
            (ask, token)
        };
        let answered = async |ask: &AskId| {
            let id = ask.clone();
            let row = hub.record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap();
            row.part("u").unwrap().answer.is_some()
        };
        let (ask, token) = unlock().await;
        refused_whole(&token, PASSWORD, false).await;
        refused_whole(&token, "", true).await;
        assert!(!answered(&ask).await);

        // Overtaken as its password is checked: its try is counted, and that
        // is all.
        let copying = hub.keys.vault_rekey.write().await;
        let asked = tokio::spawn(on_a_form(hub.way.clone(), token.clone(), PASSWORD, false));
        later(500).await;
        let copying = moving::one_step(&hub.keys, copying).await;
        assert_eq!(link_now(&token), (true, 1), "the premise: its try is counted");
        hub.record.freeze(true).await;
        drop(copying);
        frozen_out(asked.await.unwrap(), "as its password is checked");
        assert_eq!(link_now(&token), (true, 1), "right, and the link not spent on it");
        assert!(!answered(&ask).await);
        assert_eq!(hub.keys.unlocks_unused(), 0);
        hub.record.freeze(false).await;
        // The last of its tries used up the same way, and not given back: the
        // link is kept still, and its form is not shown for one it has not.
        let most = pill_proto::vault::VAULT_UNLOCK_TRIES_MOST;
        let had = |tries: u32| assert_eq!(hub.keys.test_conn().execute("UPDATE secret_intake_token SET attempts = ?2 WHERE digest = ?1", rusqlite::params![crate::keys::digest(&token), tries]).unwrap(), 1);
        had(most - 1);
        let copying = hub.keys.vault_rekey.write().await;
        let form = pill_proto::vault::SecretIntake::Submit { token: token.clone(), hub_key: None, label: None, payload: serde_json::json!(PASSWORD), deny: false, use_recovery_key: false };
        let way = hub.way.clone();
        let asked = tokio::spawn(async move { crate::secret_intake::Intake::new(way).answer(form, None).await });
        later(500).await;
        let copying = moving::one_step(&hub.keys, copying).await;
        assert_eq!(link_now(&token), (true, most), "the premise: its last try is counted");
        hub.record.freeze(true).await;
        drop(copying);
        let reply = asked.await.unwrap();
        assert!(!reply.ok && reply.error.as_deref().is_some_and(|why| why.contains("being copied for its move")), "{reply:?}");
        assert!(reply.spec.is_none(), "no try is left: {reply:?}");
        hub.record.freeze(false).await;
        had(1);
        on_a_form(hub.way.clone(), token.clone(), PASSWORD, false).await.expect("unlocked, by the same link");
        assert!(answered(&ask).await && !link_now(&token).0);

        // On the copy left behind, for good.
        let (ask, token) = unlock().await;
        moved(&hub, &owner, &dir).await;
        for (typed, deny) in [(PASSWORD, false), ("a wrong password", false), ("", true)] {
            let refused = on_a_form(hub.way.clone(), token.clone(), typed, deny).await.expect_err("moved");
            assert!(refused.contains("moved to another machine"), "{refused}");
        }
        assert_eq!(link_now(&token), (true, 0));
        assert!(!answered(&ask).await);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Nor is a setup link spent on the copy a move left behind.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_setup_form_spends_nothing_once_the_hub_moved() {
        let dir = scratch("moved-setup-form");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(dir.join("hub"));
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let owner = Actor::Member { member: owner };
        let token = a_link(&hub, &owner, serde_json::json!({ "mode": "vault_password_setup" })).await;
        moved(&hub, &owner, &dir).await;
        let refused = on_a_form(hub.way.clone(), token.clone(), "a vault password", false).await.expect_err("moved");
        assert!(refused.contains("moved to another machine"), "{refused}");
        assert!(hub.keys.intake_spec(&crate::keys::digest(&token), NOW).unwrap().is_some() && !hub.keys.vault_lock_on());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A new secret's link is spent last (#84908 P2-2): a move that begins
    /// as a policy left under its name is let go leaves the link good, and
    /// so does its name being taken meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_new_secrets_link_is_spent_only_as_it_is_kept() {
        let dir = scratch("move-stale-policy");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(dir.join("hub"));
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let owner = Actor::Member { member: owner };
        let good = |token: &str| hub.keys.intake_spec(&crate::keys::digest(token), NOW).unwrap().is_some();
        let link = async |name: &str| a_link(&hub, &owner, serde_json::json!({ "name": name, "secret_kind": "api_key" })).await;

        let token = link("stale").await;
        // Straight into the record, as one left by a secret gone before it.
        let policy: Command = serde_json::from_value(serde_json::json!({ "name": "secret.set_policy", "args": { "secret": "stale", "assistant": { "mode": "blanket" } } })).unwrap();
        hub.record.apply(Envelope::new("left-behind", owner.clone(), policy)).await.unwrap();
        assert!(hub.way.vault_policy("stale").await.unwrap().is_some(), "the premise");
        let (way, sent) = (hub.way.clone(), token.clone());
        let refused = moving::frozen_at_the_record(&hub, &owner, async move { on_a_form(way, sent, "a-form-value", false).await }).await.expect_err("frozen");
        assert!(refused.contains("being copied for its move"), "{refused}");
        assert!(good(&token) && !hub.keys.secret_kept("stale"));
        hub.record.freeze(false).await;
        on_a_form(hub.way.clone(), token.clone(), "a-form-value", false).await.expect("kept, by the same link");
        assert!(!good(&token) && hub.keys.secret_kept("stale"));
        assert!(hub.way.vault_policy("stale").await.unwrap().is_none());

        // Taken as it waited to be kept.
        let token = link("taken").await;
        let copying = hub.keys.vault_rekey.write().await;
        let asked = tokio::spawn(on_a_form(hub.way.clone(), token.clone(), "a-form-value", false));
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        hub.keys.put_secret("taken", "the first", NOW).unwrap();
        drop(copying);
        let refused = asked.await.unwrap().expect_err("taken");
        assert!(refused.contains("kept under `taken` already"), "{refused}");
        assert!(good(&token));
        assert_eq!(hub.keys.secret("taken").unwrap().0, "the first");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The socket asks whether the Vault password locks a secret as it
    /// writes it (#84908 P2-4): one set as the write waits is held to.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_socket_writes_over_nothing_locked_as_it_waited() {
        let dir = scratch("socket-sealed");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(&dir);
        let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        for name in ["written", "dropped"] {
            hub.keys.put_secret(name, "the owner's own", NOW).unwrap();
        }
        // As `vault.password_enable` holds it, both sent before it is done.
        let enabling = hub.keys.vault_rekey.write().await;
        let sent = async {
            tokio::join!(
                on_the_socket(&hub, &member, serde_json::json!({ "name": "written", "value": "a-socket-value" })),
                on_the_socket(&hub, &member, serde_json::json!({ "name": "dropped", "drop": true })),
            )
        };
        let enabled = async {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let (lock, key, _) = LockRow::make("a vault password", NOW).unwrap();
            hub.keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap();
            drop(enabling);
            key
        };
        let ((written, dropped), key) = tokio::join!(sent, enabled);
        for refused in [written, dropped] {
            let refused = refused.expect_err("locked by then");
            assert!(refused.contains("locked by the Vault password"), "{refused}");
        }
        for name in ["written", "dropped"] {
            assert!(hub.keys.vault_sealed(name));
            assert_eq!(hub.keys.open_vault_secret(name, &key).unwrap().expect("kept").0.as_str(), "the owner's own");
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A caller gone while its password is hashed frees its slot only once
    /// the hash is done.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_slot_is_held_until_its_hash_is_done_whoever_waits() {
        let unlocks = Unlocks::default();
        let slot = unlocks.hashing_slot().await.unwrap();
        let (begun, started) = tokio::sync::oneshot::channel();
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        let caller = tokio::spawn(in_slot(slot, move || {
            begun.send(()).unwrap();
            finished.recv().unwrap();
        }));
        started.await.unwrap();
        caller.abort();
        assert!(caller.await.is_err_and(|err| err.is_cancelled()));
        assert_eq!(unlocks.hashing.available_permits(), HASHING_AT_ONCE - 1, "still hashing");
        finish.send(()).unwrap();
        let all = unlocks.hashing.acquire_many(HASHING_AT_ONCE as u32);
        assert!(tokio::time::timeout(std::time::Duration::from_secs(30), all).await.is_ok(), "done, it is free");
    }

    #[test]
    fn a_settings_session_is_one_members_and_lapses_unused() {
        let unlocks = Unlocks::default();
        let open = |n: u8| {
            let token = OneTimeSecret(format!("{VAULT_SETTINGS_TOKEN_PREFIX}{n}"));
            let until = unlocks.open_session(member(1), LockRow::make("a vault password", NOW).unwrap().1, &token, NOW);
            (token, until)
        };
        let until = |m: u8, token: &str, now, used| unlocks.session(&member(m), token, now, used).map(|(until, _)| until);
        let (token, first) = open(1);
        assert_eq!(first, NOW + 900_000);
        assert!(until(2, token.expose(), NOW, true).is_none(), "another member's");
        assert!(until(1, "vsu_nope", NOW, true).is_none());
        // Looked at, it is not kept open; used, it is.
        assert_eq!(until(1, token.expose(), NOW + 800_000, false), Some(NOW + 900_000));
        assert_eq!(until(1, token.expose(), NOW + 800_000, true), Some(NOW + 1_700_000));
        assert!(until(1, token.expose(), NOW + 1_700_000, true).is_none());
        // Locked by its token alone, or all of them.
        let ((a, _), (b, _)) = (open(2), open(3));
        unlocks.end_sessions(&member(1), Some(a.expose()));
        assert!(until(1, a.expose(), NOW, true).is_none() && until(1, b.expose(), NOW, true).is_some());
        unlocks.end_sessions(&member(1), None);
        assert!(until(1, b.expose(), NOW, true).is_none());
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-vault-{name}-{}", crate::keys::random_hex(8).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn opened_in(dir: &std::path::Path) -> Keys {
        Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap()
    }

    #[test]
    fn wrong_passwords_wait_longer_each_time_until_one_is_right() {
        let dir = scratch("waits");
        let keys = opened_in(&dir);
        let mut now = NOW;
        for _ in 0..4 {
            assert!(keys.vault_try(now).unwrap().is_ok());
        }
        for expected in [1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000] {
            assert!(keys.vault_try(now).unwrap().is_ok(), "the wait before it is over");
            assert_eq!(keys.vault_try(now).unwrap(), Err(expected));
            assert_eq!(keys.vault_try(now + expected - 1).unwrap(), Err(1), "asking again is no try, nor does it wait longer");
            now += expected;
        }
        let was = keys.vault_try(now).unwrap().unwrap();
        // One never checked is as if never made.
        keys.vault_tries_are(was).unwrap();
        assert_eq!(keys.vault_try(now).unwrap(), Ok(was));
        // A clock put back a day holds the owner up for one wait, not a day;
        // and is no way around it.
        let back = now - 86_400_000;
        assert_eq!(keys.vault_try(back).unwrap(), Err(WAIT_MOST_MS));
        assert_eq!(keys.vault_try(back + 1).unwrap(), Err(WAIT_MOST_MS - 1));
        assert!(keys.vault_try(back + WAIT_MOST_MS).unwrap().is_ok());
        keys.vault_tries_are(Tries::default()).unwrap();
        assert_eq!(keys.vault_try(now).unwrap(), Ok(Tries::default()), "a right one starts it over");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// M-10: the count is one for the app and every link, is kept before a
    /// password is checked, and outlives the hub.
    #[tokio::test]
    async fn wrong_passwords_are_counted_before_they_are_checked_and_across_a_restart() {
        let dir = scratch("tries");
        let keys = opened_in(&dir);
        let (lock, _, recovery) = LockRow::make("a vault password", NOW).unwrap();
        keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap();
        let password = |text: &str| Proof::Password(Zeroizing::new(text.to_owned()));
        for _ in 0..3 {
            assert_eq!(keys.vault_open(password("not the password"), NOW).await.err(), Some(NotOpened::Wrong { recovery: false }));
        }
        // A caller gone as soon as its try is under way has had it, its
        // password not checked yet.
        let (started, finish) = keys.unlocks.hold_next_try();
        tokio::select! {
            _ = keys.vault_open(password("not the password"), NOW) => panic!("checked while it was held"),
            begun = started => begun.unwrap(),
        }
        assert_eq!(keys.vault_tries(), 4);
        // It is still to be checked: the next one waits for it.
        let mut next = Box::pin(keys.vault_open(Proof::Recovery(Zeroizing::new("PRK1-nope".into())), NOW));
        assert!(futures_util::FutureExt::now_or_never(&mut next).is_none());
        assert_eq!(keys.vault_tries(), 4, "one that waits its turn is not counted yet");
        finish.send(()).unwrap();
        assert_eq!(next.await.err(), Some(NotOpened::Wrong { recovery: true }));
        assert_eq!(keys.vault_open(password("a vault password"), NOW).await.err(), Some(NotOpened::Wait { ms: 1_000 }), "even the right one");
        drop(keys);
        let keys = opened_in(&dir);
        assert_eq!(keys.vault_open(password("a vault password"), NOW + 1).await.err(), Some(NotOpened::Wait { ms: 999 }), "the hub started anew");
        assert!(keys.vault_open(Proof::Recovery(Zeroizing::new(recovery.expose().to_owned())), NOW + 1_000).await.is_ok());
        assert_eq!(keys.vault_tries(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// M-10: tries sent all at once are checked one at a time, and each is
    /// held to the wait of the ones before it, by the clock as its turn
    /// comes, however old the time it was sent with.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn tries_sent_at_once_get_no_more_than_tries_sent_in_turn() {
        let dir = scratch("burst");
        let keys = Arc::new(opened_in(&dir));
        let clock = Arc::new(At(std::sync::atomic::AtomicI64::new(NOW)));
        keys.unlocks.use_clock(clock.clone());
        let (lock, ..) = LockRow::make("a vault password", NOW).unwrap();
        keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap();
        let burst = |sent: Millis| {
            let tries: Vec<_> = (0..40)
                .map(|n| {
                    let keys = keys.clone();
                    tokio::spawn(async move { keys.vault_open(Proof::Password(Zeroizing::new(format!("guess number {n}"))), sent).await.err() })
                })
                .collect();
            async move {
                let mut wrong = 0;
                for tried in tries {
                    match tried.await.unwrap() {
                        Some(NotOpened::Wrong { .. }) => wrong += 1,
                        Some(NotOpened::Wait { .. }) => {}
                        other => panic!("{other:?}"),
                    }
                }
                wrong
            }
        };
        assert_eq!(burst(NOW).await, FREE_TRIES);
        // Sent long before the wait was set: the time they carry says the
        // wait is far off, which was once taken for a clock put back.
        assert_eq!(burst(NOW - 600_000).await, 0);
        clock.0.store(NOW + 1_000, Ordering::SeqCst);
        assert_eq!(burst(NOW - 600_000).await, 1, "one, once the wait is over");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// M-7 and L-4, on each minute's tick: a password set before this hub
    /// did either has its backups brought up to it, and an item nothing signs
    /// in with any more is locked with no one opening Settings.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_tick_locks_strays_and_brings_the_backups_up_to_the_lock() {
        let dir = scratch("tick");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        hub.keys.put_secret("GIT_KEY", "git-1", NOW).unwrap();
        let (lock, ..) = LockRow::make("a vault password", NOW).unwrap();
        hub.keys.vault_lock_enable(&lock, &["GIT_KEY".to_owned()].into(), TypedIn::App).unwrap();
        // As a hub from before left them.
        let snap = hub.keys.data_folder().join("backups/pre-0.1.0");
        std::fs::create_dir_all(&snap).unwrap();
        std::fs::write(snap.join("keys.db"), "as it was before the lock").unwrap();
        std::fs::write(snap.join("snapshot.json"), r#"{"files":["keys.db"],"at":1}"#).unwrap();
        hub.keys.forget_vault_backups();
        hub.way.vault_unlock_tick().await;
        assert!(!hub.keys.vault_sealed("GIT_KEY"), "kept a moment ago: its row may be on its way");
        assert!(std::fs::read(snap.join("keys.db")).unwrap().starts_with(b"SQLite format 3"));
        assert!(!hub.keys.vault_backups_refreshed().unwrap(), "once for each lock");
        clock.set(NOW + STRAY_AFTER_MS + 1);
        hub.way.vault_unlock_tick().await;
        assert!(hub.keys.vault_sealed("GIT_KEY"));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 Minor 4: a look at the backups that fails is put off longer
    /// each time, to an hour, and one that goes starts it over.
    #[test]
    fn a_look_at_the_backups_that_fails_is_put_off_longer_each_time() {
        let unlocks = Unlocks::default();
        let mut now = NOW;
        assert!(unlocks.backups_due(now));
        for minutes in [2, 4, 8, 16, 32, 60, 60] {
            let wait = unlocks.backups_looked_at(false, now);
            assert_eq!(wait, minutes * 60_000);
            assert!(!unlocks.backups_due(now + wait - 1) && unlocks.backups_due(now + wait));
            now += wait;
        }
        unlocks.backups_looked_at(false, now);
        assert!(unlocks.backups_due(now - 86_400_000), "a clock put back a day never puts it off a day");
        assert_eq!(unlocks.backups_looked_at(true, now), 0);
        assert!(unlocks.backups_due(now));
        assert_eq!(unlocks.backups_looked_at(false, now), 120_000);
    }

    /// Review 1 P2-1: the vault's key is not changed, nor let go, while an
    /// answer may still put a locked item's row back; it is right after.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_vaults_key_waits_for_an_answer_that_may_put_a_row_back() {
        let dir = scratch("rekey-waits");
        let clock = Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        hub.keys.put_typed_secret("ITEM", "value", NOW, None, &Default::default(), false).unwrap();
        let (lock, ..) = LockRow::make("a vault password", NOW).unwrap();
        hub.keys.vault_lock_enable(&lock, &Default::default(), TypedIn::App).unwrap();
        for (command, args) in [
            ("vault.password_change", serde_json::json!({ "current_password": "a vault password", "new_password": "another password", "rotate_recovery_key": true })),
            ("vault.password_disable", serde_json::json!({ "password": "another password" })),
        ] {
            let was = hub.keys.vault_lock_row().unwrap().unwrap().lock_gen;
            let answering = hub.keys.vault_rekey.read().await;
            let before = hub.keys.put_typed_secret_over("ITEM", "refused", NOW, None, &Default::default(), false, None).unwrap().unwrap();
            let (way, by) = (hub.way.clone(), Actor::Member { member: owner.clone() });
            let asked = tokio::spawn(async move { way.send(by, None, command, args, vec![]).await });
            // Its password is checked by then; the change is what waits.
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            assert!(!asked.is_finished() && hub.keys.vault_lock_row().unwrap().is_some_and(|row| row.lock_gen == was), "{command}");
            assert!(hub.keys.undo_write("ITEM", &before).expect("the record refused the answer"));
            drop(answering);
            asked.await.unwrap().unwrap_or_else(|err| panic!("{command}: {err:?}"));
        }
        assert_eq!(hub.keys.secret("ITEM").unwrap().0, "value", "the item put back came through both");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_part_rewritten_since_it_was_read_is_told_so() {
        let part = |updated: u64, edited: Option<u64>| -> pill_proto::ask::Part {
            let mut part = serde_json::json!({ "id": "u", "spec": { "kind": "vault_unlock", "secret": "ITEM", "reason": "Sign in" }, "updated_rev": updated });
            if let Some(edited) = edited {
                part["edited_rev"] = serde_json::json!(edited);
            }
            serde_json::from_value(part).unwrap()
        };
        let seen = Some(pill_proto::Revision(7));
        assert!(!rewritten_since(&part(0, None), seen) && !rewritten_since(&part(7, None), seen));
        assert!(rewritten_since(&part(8, None), seen) && rewritten_since(&part(0, Some(8)), seen));
        assert!(!rewritten_since(&part(8, None), None), "nothing said of what was read");
    }

    #[test]
    fn only_the_hub_says_an_answer_came_with_the_password() {
        let answer = |through: &str| Command::AskAnswer(serde_json::from_value(serde_json::json!({ "ask": ask(1), "part": "p1", "value": { "kind": "yes" }, "through": through })).unwrap());
        assert!(claims_unlock(&answer(VAULT_UNLOCK_THROUGH)) && claims_unlock(&answer(" Vault_Password ")) && !claims_unlock(&answer("web")));
    }
}
