//! The way in for commands.
//!
//! Every command comes through here, whoever sends it: a member or an
//! outside caller on the local socket, a thread on the local socket with
//! its token, a thread's harness calling one of the hub's tools. So
//! each is checked, refused and answered the same way.
//!
//! A command only the hub may send is refused here. The few commands the
//! record lists and does not build yet, and that a turn cannot be run or a
//! client let in without, are answered by the hub with what it keeps
//! itself: the paired nodes and devices, and a word to a running turn.
//! Each goes away when the record builds the command.
//!
//! An account added with its key is given the key here, beside the
//! command: the key is tried at the account's address first, and only a
//! key that works is kept, in the hub's own store, under the name the row
//! gives it.
//!
//! A sign-in the hub holds is finished the same way: what the member
//! pasted (and what renews it) is taken out of `account.finish_sign_in`
//! before the record sees it, kept in the hub's store under the account's
//! credential name, and the record is told the account is signed in
//! (`hub.sign_in_result`). See [`crate::signed_in`].
//!
//! A provider whose descriptor names an OAuth client (Google's) is signed
//! in through the hub ([`crate::oauth`]): `account.sign_in` makes the flow
//! and sends the member's devices the address to open, and the address the
//! browser lands on, pasted (or caught by a helper), finishes it here: the
//! code is traded for tokens, the person's provider id is read (only its
//! digest is kept, and one person is signed in to one account), and the
//! account's Cloud Code project is found ([`crate::cloudcode`]). The record
//! is told the plan, and nothing else.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::command::Expect;
use pill_gateway::hub::Secret;
use pill_gateway::trial::{Trial, Trier};
use pill_proto::ask::ASSISTANT_THROUGH;
use pill_proto::command::AccountAdd;
use pill_proto::{Account, AccountKind, Actor, Applied, Caller, Command, DeviceId, Envelope, IdGen, Rejected, Revision, RowKind, RowRef, Shown, SignIn, SignInState, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::clock::Clock;
use crate::keys::authored::Before;
use crate::keys::Keys;
use crate::outbox::Outbox;
use crate::record::Record;
use crate::runner::Msg;
use crate::tokens::Tokens;
use crate::transcripts::Transcripts;

/// Why a command that would change a thread is refused while a rewind holds it.
const BEING_REWOUND: &str = "this thread is being rewound: send it again once that is done";

/// A rewind's hold on its thread, kept until the record has it, and what
/// its node put back (to be put back again should the record refuse it).
struct RewindHeld {
    hold: crate::rewinds::RewindHold,
    node: Option<pill_proto::NodeId>,
    safety_ref: Option<String>,
    restored: Vec<String>,
    undone: Vec<u64>,
}

pub struct WayIn {
    /// The harness a thread that names none runs in (`PILL_HUB_HARNESS`):
    /// with one, a thread always has something to run in.
    pub(crate) default_harness: Option<String>,
    /// The hub's folder (`PILL_HUB_DATA`): what `pill-hub --data` names, told
    /// to the member in `hub.status` so a command written for them runs.
    pub(crate) data: PathBuf,
    /// Tokens, plugins and the hub's machine (`places`).
    pub(crate) places: Arc<crate::places::Places>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) record: Record,
    pub(crate) transcripts: Transcripts,
    pub(crate) keys: Arc<Keys>,
    /// Whether the start's own [`WayIn::vault_orphans_swept`] is done.
    #[cfg(test)]
    pub(crate) start_swept: tokio::sync::watch::Sender<bool>,
    /// What moves the workspace on between a yes to a sandbox provider's job
    /// ceilings weighed and applied (`finish_held`).
    #[cfg(test)]
    pub(crate) sizing_weighed: sizing_tries::Weighed,
    pub(crate) tokens: Arc<Tokens>,
    pub(crate) outbox: Outbox,
    pub(crate) runner: mpsc::UnboundedSender<Msg>,
    /// The hub's one id generator, shared with what keeps files
    /// ([`crate::attachments::Stores`]), pairs screens, seats system jobs
    /// ([`crate::tokens::Tokens`]), links sandboxes
    /// ([`crate::sandbox_links::SandboxLinks`]) and pairs this machine's
    /// node ([`crate::local::paired`]), so every id it makes in one
    /// millisecond is in the order made.
    pub(crate) ids: Arc<Mutex<IdGen>>,
    /// Files of certificates trusted besides the system's, as the gateway
    /// is given them: a key is tried the way the gateway will use it.
    pub(crate) trusted: Vec<PathBuf>,
    /// Made the first time a key is tried: reading the system's
    /// certificates takes a while.
    pub(crate) trier: OnceLock<Result<Trier, String>>,
    /// What models.dev says of models, for API providers that say little of
    /// theirs and for `models.search`.
    pub(crate) models_dev: crate::models_dev::ModelsDev,
    /// Clients' open lines, by device.
    pub(crate) lines: crate::clients::Lines,
    /// The live sign-in sessions the hub started (§15.3): which member
    /// started which on which machine, in memory alone, never the record's.
    pub(crate) owner_steps: crate::integrations::OwnerStepRegistry,
    /// Secret leases lent by a member's yes, and vaults unlocked (NI-P3):
    /// in memory alone, never the record's, material sealed.
    pub(crate) secret_leases: crate::secret_leases::SecretLeaseRegistry,
    /// What approved asks have paid for and signed in with, counted: in
    /// `keys.db`, across restarts, never the record's.
    pub(crate) approved_uses: Arc<crate::vault::ApprovedUses>,
    /// The metered media renders the hub tracks (NI-W7): kept in
    /// `<data>/media_renders.sqlite`, never the record's.
    pub(crate) media_renders: Arc<crate::integrations::media_render::MediaRenderRegistry>,
    /// Threads' live subscriptions to integrations' triggers: kept in
    /// `<data>/integration_subscriptions.sqlite`, never the record's.
    pub(crate) subscriptions: Arc<crate::integrations::subscriptions::Subscriptions>,
    /// The Stripe Link requests threads cancelled that Link has not said are
    /// over: kept in `<data>/stripe_link_called_off.json`, never the record's.
    pub(crate) link_called_off: crate::integrations::stripe_link::CalledOff,
    /// The product features this hub offers, `feat:<id>` each: the very list
    /// its welcome says ([`crate::Config::resolve_advertised_features`],
    /// worked out once as the hub starts).
    pub(crate) advertised_features: Vec<String>,
    /// How a browser is known without its device's token.
    pub(crate) device_auth: Arc<crate::device_auth::DeviceAuth>,
    /// What screens seal their first frames through a relay to, in this
    /// process's memory alone: said in every welcome, read by
    /// [`crate::relay::Relay`], and turned by [`crate::relay::turn_early_keys`].
    pub(crate) early_keys: Arc<pill_link_client::EarlyKeys>,
    /// The hosted MCP servers' sign-ins the hub runs itself (Bridge 2),
    /// waiting for the browser's return: in memory alone, never the
    /// record's. The HTTP front stages a return here ([`crate::front`]).
    pub(crate) remote_mcp_oauth: Arc<crate::remote_mcp_oauth::RemoteMcpOauthRegistry>,
    /// The sign-ins' returns the member's own machines listen for
    /// ([`crate::oauth_capture`]), and an account's once caught: in memory
    /// alone, never the record's.
    pub(crate) oauth_capture: crate::oauth_capture::Captures,
    /// The content of pages, which the record does not keep.
    pub(crate) pages: crate::pages::Pages,
    /// Readers' texts, kept by their hash (`sha256:`) as pages are.
    pub(crate) reader_texts: crate::pages::Pages,
    /// Pictures for icons, which the record does not keep either.
    pub(crate) pictures: crate::pictures::Pictures,
    /// The bytes of the pictures projects' wikis keep, by their hash.
    pub(crate) wiki_assets: crate::wiki_assets::WikiAssets,
    /// The files of the skills the hub keeps, by their hash.
    pub(crate) skill_blobs: crate::skill_blobs::SkillBlobs,
    /// What sidebar pages are made of (linted bundles, action scripts,
    /// datasets), by their hash.
    pub(crate) sidebar_pages: crate::sidebar_pages::SidebarPages,
    /// Sidebar Pages' actions on nodes: none on a hub a move left behind.
    pub(crate) page_actions: std::sync::OnceLock<Arc<crate::sidebar_page_actions::Actions>>,
    /// The channel plugins' host, once it is made: what `channel.send`
    /// records goes out through it.
    pub(crate) channels: OnceLock<Arc<pill_plugin::host::Host>>,
    /// Where the hub keeps files: what `channel.send` names by id is sent
    /// from there.
    pub(crate) stores: OnceLock<crate::attachments::Stores>,
    /// Whether a sweep of the files an ask stopped showing runs now
    /// ([`WayIn::sweep_dropped_ask_media`]): one at a time.
    pub(crate) ask_sweeping: std::sync::atomic::AtomicBool,
    /// The hub is stopping, or draining: its machines are let go, and what one
    /// did not answer for that is no word of what it did
    /// ([`crate::integrations::stripe_link::resume_denials`]).
    pub(crate) stopping: std::sync::atomic::AtomicBool,
    /// When the last such sweep could not finish, if it did not: the next
    /// waits [`crate::attachments::ASK_SWEEP_BACKOFF`] from then.
    pub(crate) ask_sweep_failed_at: Mutex<Option<pill_proto::Millis>>,
    /// The channels' book, once it is made: how a conversation travels
    /// now (SMS takes pictures and video only).
    pub(crate) book: OnceLock<Arc<crate::channels::RecordBook>>,
    /// The sends going out now, by command id.
    pub(crate) sending: Mutex<std::collections::HashSet<String>>,
    /// Each channel's wait for its pairing claim, by the channel's name:
    /// the hub's own, never a member's call's ([`PairingWait`]).
    pub(crate) pairings: Mutex<std::collections::HashMap<String, Arc<PairingWait>>>,
    /// What an API provider's key, tried before it was kept, did not list
    /// of the models it names, by the provider's name: told to the record
    /// once the add or change is in it.
    pub(crate) verified: Mutex<std::collections::HashMap<String, Vec<String>>>,
    /// One lock for each channel and address being written to now: two
    /// sends to one person go one after the other, never mixed. A lock no
    /// send holds or waits on is dropped.
    #[allow(clippy::type_complexity)]
    pub(crate) recipients: Mutex<std::collections::HashMap<(String, String), Arc<tokio::sync::Mutex<()>>>>,
    /// One lock for each ask being answered now, by its id: two answers to
    /// one ask (`ask.answer`, `ask.answer_many`, `thread.respond`) go one
    /// after the other, from reading the files its parts were answered
    /// with to the record taking the answer, so the one that finishes the
    /// ask hands the asker every file. Held weakly: one no answer holds is
    /// dropped the next time any is looked up.
    #[allow(clippy::type_complexity)]
    pub(crate) answering: Mutex<std::collections::HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>,
    /// Signs in and renews at providers: its HTTPS client is the hub's.
    pub(crate) google: crate::signed_in::Renewer,
    /// One sign-in kept at a time: whether the person is signed in as
    /// another account already is looked at again, and the sign-in kept,
    /// under it, so two sign-ins of one person finished at once never both
    /// become accounts. A flow started is kept under it too, so one started
    /// before it never takes its place.
    pub(crate) holding: tokio::sync::Mutex<()>,
    /// What the hub keeps of the board: callers' pace, held claims, the
    /// lines claimers wait in.
    pub(crate) board: crate::board::BoardHub,
    /// What agents' tool calls answered, by tool, against the inline cap
    /// ([`crate::projection::ToolPayloadStats`]): `hub.status` and the
    /// socket's `tool_stats`.
    pub(crate) tool_payloads: Arc<crate::projection::ToolPayloadStats>,
    /// The usage store: the dashboard, its settings, and what
    /// `usage.set_settings` changes once the record took it.
    pub(crate) usage: Arc<crate::usage::Requests>,
    /// Reads files and changes on nodes, once the nodes' side is made.
    pub(crate) files: OnceLock<Arc<crate::files::Files>>,
    /// The owner's own plugins the hub keeps, and the catalogs agents and
    /// the owner's setup read with them ([`crate::custom_plugins`]).
    pub(crate) custom_plugins: Arc<crate::custom_plugins::CustomPlugins>,
    /// The tickets a screen reads a file's bytes over HTTP with
    /// (`files.stream_ticket`, `GET /files/stream/<ticket>`).
    pub(crate) streams: Arc<crate::file_stream::FileStream>,
    /// The hub's download links through its pill.link relay
    /// (`files.download_link`, `/d/<hub_id>/<token>`): held in memory alone,
    /// cleared with the tickets above.
    pub(crate) downloads: Arc<crate::file_downloads::FileDownloads>,
    /// Cloud sandboxes' screens by VNC, and the tickets that open them
    /// (`integration_session.vnc_ticket`): cleared with the tickets above.
    pub(crate) screens_vnc: Arc<crate::screen_vnc::Vnc>,
    /// The files derived from deliverables' revisions
    /// ([`crate::derived_assets`]), once the cache is open.
    pub(crate) derived: OnceLock<Arc<crate::derived_assets::DerivedAssetCache>>,
    /// What setup reads of the nodes' machines, once the nodes' side is made.
    pub(crate) setup: OnceLock<Arc<crate::setup::Setup>>,
    /// The hub's store of past sessions, once it is open.
    pub(crate) past: OnceLock<Arc<crate::past::Past>>,
    /// What writes Memory's answers, once it is made: the app's Memory
    /// search asks with the same engine as a thread's tools.
    pub(crate) decider: OnceLock<Arc<crate::decisions::Decider>>,
    /// The forges, for checking a Git account before it is added.
    pub(crate) forges: OnceLock<Arc<crate::git::Forges>>,
    /// The lines since a member looked, for `project.since_seen`.
    pub(crate) since: crate::since::SinceSeen,
    /// One lock for each part of an ask whose yes the hub is finishing:
    /// two answers told at once never finish one twice (two tokens minted,
    /// a sandbox stopped twice).
    pub(crate) finishing: Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The way in itself, once it is shared: a device-code sign-in is
    /// polled by a task of its own, which finishes it here.
    pub(crate) me: OnceLock<std::sync::Weak<WayIn>>,
    /// The staged secrets' sweep off a command's lane
    /// ([`WayIn::sweep_staged_later`]): one at a time, and one more after.
    pub(crate) staged_sweep: StagedSweep,
    /// The gateway's feed, where there is a gateway: the accounts' upkeep
    /// asks subscriptions for their models through it.
    pub(crate) feed: OnceLock<Arc<crate::gateway::Feed>>,
    /// The consults running (`consult_model`), once the tools are made:
    /// `consult.cancel` stops them and `consult.pause` pauses them here,
    /// never through the record.
    pub(crate) consults: OnceLock<Arc<crate::consult::Consults>>,
    /// The hub's MCP servers, once made: a server tried on its host
    /// (`mcp_server.test`), and every host sent what it runs again once a
    /// server changed ([`crate::mcp_proxy`]).
    pub(crate) mcp: OnceLock<Arc<crate::mcp_proxy::McpHub>>,
    /// The cloud providers deliverables are linked from and synced with
    /// ([`crate::deliverable_providers`]), made when first used.
    pub(crate) deliverable_providers: OnceLock<Arc<crate::deliverable_providers::ProviderService>>,
    /// The hub's `pill.link` cards, opened the first time they are wanted
    /// (`crate::cards`).
    pub(crate) cards: OnceLock<Arc<crate::cards::Cards>>,
    /// Held once more by each task that waits to try again what an answer
    /// says of a card ([`crate::cards::tries_waiting`]).
    pub(crate) card_tries: Arc<()>,
    /// Deliverables' bytes as the tools read them, once the tools are made:
    /// a deliverable with no revision yet is given its first from them
    /// ([`crate::deliverables::ensure_initial_revisions`]).
    pub(crate) deliverables: OnceLock<Arc<crate::deliverables::Deliverables>>,
    /// Who stood down for whom as duplicate work (HM-14), kept by the
    /// runner's guard and read by `threads.index` (`stood_down_for`).
    pub(crate) stood_down: Arc<crate::stale_work::StoodDownLedger>,
    /// The request each thread's running turn started with (HM-15b), this
    /// hub's own: kept by the runner's stale work, read by every read of
    /// duplicate work.
    pub(crate) remembered: Arc<crate::stale_work::RememberedRequests>,
    /// Views' typed data (Foundations F2): slot bindings, Kept-in-Pill rows
    /// in the hub's private `view_contracts.db`, and mounts' leases.
    pub(crate) view_contracts: Arc<crate::view_contracts::ViewContracts>,
    /// View offers (Foundations F4-A): each member's private offer state
    /// and the per-scope display lease, in the hub's private
    /// `view_offers.db`.
    pub(crate) view_offers: Arc<crate::view_offers::ViewOffers>,
    /// The metered integration sessions the hub supervises (NI-P4): cloud
    /// simulators, cloud browsers and open vaults, set once at start.
    pub(crate) sessions: OnceLock<Arc<crate::integrations::sessions::Sessions>>,
    /// DocuSign envelopes sent under a pre-flight approval (NI-W6), set once
    /// at start: what `deliverables.signature_status` reads.
    pub(crate) envelopes: OnceLock<Arc<crate::integrations::docusign_envelopes::DocusignEnvelopes>>,
    /// Connected built-ins kept at their pinned versions: the leader's
    /// follow owns it (held weakly here, as the node welcome holds it), read
    /// for `integration.catalog`'s `pinned_installs`.
    pub(crate) integration_reconciler: OnceLock<std::sync::Weak<crate::integrations::reconcile::IntegrationReconciler>>,
}

/// What a finished sign-in the hub holds hands on: the account, what to
/// keep, its plan, and which sign-in it is.
type Handed = (String, crate::signed_in::Held, Option<String>, UnderWay);

/// A sign-in being finished, until the record has it.
struct UnderWay {
    /// One the hub runs is with its provider: its code is traded once. None
    /// for a token pasted.
    _trading: Option<crate::oauth_capture::Trading>,
    /// Its row as it was started: the record takes the finish of that one
    /// alone, never of one started since.
    rev: Revision,
    /// When it was started, and by whom: whether its row, moved on, is still
    /// this one's ([`moved_on`]).
    started: pill_proto::Stamp,
}

/// What `apply` settled before `apply_now` (`apply_first`): an answer
/// (the hub's own, or a command applied its own way), or the envelope as the
/// record is to take it.
enum Applying {
    Answered(Box<Applied>),
    Onward(Box<Envelope>),
}

/// What `apply_now` settled before the record is told (`settle`): an answer
/// already, or the command as the record takes it with what is to be done
/// once it answers.
enum Settling {
    /// A piece of a file sent in pieces, held until its last one is in.
    Answered(Box<Applied>),
    Settled(Box<Settled>),
}

/// The command as the record will take it, and what `apply_now` kept or
/// read before for what it does once the record answers.
struct Settled {
    envelope: Envelope,
    /// A sign-in's handed-in secret, kept once the record took it.
    held: Option<Handed>,
    /// A sidebar page's bytes, written once the record took them.
    staged: Option<crate::sidebar_pages::Staged>,
    /// A View's icon read from a file, kept as the record is told.
    page_icon: Option<Vec<u8>>,
    promotion: Option<Promotion>,
    /// The asks it answers, held until the record took (or refused) it.
    answering: AsksHeld,
    /// A shipped harness's add as the record may have taken it first.
    told_again_as: Option<Command>,
    may_drop: bool,
    named_before: Option<std::collections::BTreeSet<String>>,
    removing: Option<Account>,
    rotated_from: Option<Account>,
    /// Acted on first at the member's direct word.
    direct_applied: bool,
    minted: Option<crate::places::Minted>,
    forked: Option<ThreadId>,
    /// A rewind's hold on its thread, kept until the record has it.
    rewinding: Option<Box<RewindHeld>>,
    ask_kept: Vec<pill_proto::AttachmentId>,
    /// The files read and kept for a thread's message (`promote_files`), let
    /// go once the record did not take it as new.
    promoted_now: Vec<pill_proto::AttachmentId>,
}

/// The asks a command answers, held as [`WayIn::hold_asks`] holds them.
type AsksHeld = Vec<tokio::sync::OwnedMutexGuard<()>>;

/// The vault held as [`WayIn::vault_writing`] holds it.
pub(crate) type Writing<'a> = tokio::sync::RwLockReadGuard<'a, ()>;

/// What came of a command told to the record, before what follows from it
/// ([`WayIn::tell_record`], [`WayIn::follow`]).
pub(crate) enum Told {
    Answered(Box<Applied>),
    Taken(Box<Taken>),
}

impl Told {
    /// What the record said of it, where it said something else than no.
    pub(crate) fn done(&self) -> Option<&Applied> {
        match self {
            Told::Answered(done) => Some(done),
            Told::Taken(taken) => taken.3.as_ref().ok(),
        }
    }
}

/// The command's id, its sender and the command as the record took it, with
/// the record's answer and the device it came from ([`device_of`]): what
/// `apply_now` hands on to `after_taken`.
type Taken = (String, Actor, Command, Result<Applied, Rejected>, Option<DeviceId>);

/// The member's paired device a command came from, by the token it showed;
/// none for the hub's local key, and for what came from no device.
fn device_of(shown: &Shown) -> Option<DeviceId> {
    match shown {
        Shown::Device(device) => Some(device.clone()),
        _ => None,
    }
}

/// What `finish_held` does once the setting it applies again as the member
/// answered: kept by `before_finishing` for `after_finishing`.
struct AfterYes {
    /// The setting's own id, made from its ask and part.
    id: String,
    /// The setting itself, where the record took it before the hub stopped:
    /// the hub's half done again if the record answers from then.
    again: Option<Command>,
    /// A profile's secret staged for this ask, dropped once it is done or
    /// refused.
    staged: Option<String>,
    job: bool,
    /// Spent when refused (`spent_when_refused`).
    spent: bool,
    name: &'static str,
    /// Why it was refused is told to the member alone
    /// (`refusal_told_member_alone`).
    alone: bool,
}

/// How many times a yes to a sandbox provider's job ceilings is weighed
/// before it is given up: again each time the workspace moved between the
/// ceilings read and the change applied (`finish_held`).
const SIZING_TRIES: usize = 4;

/// What the thread that asked is told of its change to a sandbox provider's
/// job ceilings when they moved before the hub finished the member's yes.
/// Never by the provider's name: it may be kept from that thread since.
const SIZING_MOVED: &str = "was not done: the provider was changed or removed after you proposed it, so read your sandbox providers again first";

/// The setting a yes is finished with, applied again as the member, and
/// what is done with its answer: none where the yes was finished before.
type ToFinish = Option<(Envelope, Box<AfterYes>)>;

/// Why the record refused what `held` hands in, by `current`, the rows as they
/// are: its sign-in's row has moved on ([`moved_on`]), or another row the
/// caller expected has.
fn overtaken(held: Option<&Handed>, current: Vec<pill_proto::Current>) -> Rejected {
    let ours = held.and_then(|(account, _, _, under_way)| {
        let now = current.iter().find(|now| now.row.kind == RowKind::SignIn && now.row.id == *account && now.rev != under_way.rev)?;
        Some(moved_on(&under_way.started, sign_in_now(now)))
    });
    ours.unwrap_or(Rejected::Expect { current })
}

/// The sign-in's row the record handed back as it is `now`, if it is one.
fn sign_in_now(now: &pill_proto::Current) -> Option<&SignIn> {
    match &now.now {
        Some(pill_proto::AnyRow::SignIn(row)) => Some(row),
        _ => None,
    }
}

/// Why the finish of the sign-in started at `started` changed nothing, by its
/// row as it is `now`: how that one ended (it lapsed meanwhile), or that it
/// was called off or started again.
fn moved_on(started: &pill_proto::Stamp, now: Option<&SignIn>) -> Rejected {
    let same = now.filter(|row| row.started == *started && row.cause.as_deref() != Some(pill_record::SIGN_IN_CALLED_OFF));
    Rejected::conflict(match same.map(|row| row.state) {
        None | Some(SignInState::Waiting) => SUPERSEDED,
        Some(state) => waits_no_longer(state),
    })
}

/// Why a sign-in in `state` is not finished: one still `waiting` is past when
/// it lapses.
fn waits_no_longer(state: SignInState) -> &'static str {
    match state {
        SignInState::Waiting | SignInState::Lapsed => "the sign-in has lapsed; start it again",
        SignInState::Checking => WITH_ITS_PROVIDER,
        SignInState::Done => "the sign-in is already done",
        SignInState::Failed => "the sign-in has ended; start it again",
    }
}

/// The hub's own word of the sign-in `flow` runs, taken only while its row is
/// the one the flow was started for.
fn of_flow(id: String, command: Command, account: &str, flow: &crate::oauth::Flow) -> Envelope {
    let envelope = Envelope::new(id, Actor::Hub, command);
    match flow.sign_in_rev {
        Some(rev) => envelope.expecting(RowRef::new(RowKind::SignIn, account.to_owned()), rev),
        None => envelope,
    }
}

/// What a thread is told of a yes to its setting that was not done: why,
/// unless that is the member's alone to hear (`refusal_told_member_alone`).
fn told_thread(alone: bool, detail: String, restart: bool) -> String {
    match (alone, restart) {
        (false, _) => detail,
        (true, false) => format!("could not be done: {SETUP_REFUSED_OPAQUE}"),
        (true, true) => format!("was refused after a restart: {SETUP_REFUSED_OPAQUE}"),
    }
}

/// What the record is given in place of what was pasted for a sign-in the
/// hub holds.
const HANDED_IN: &str = "kept by the hub";
/// A sign-in finished again while its provider has what was handed in, as the
/// record says it too.
const WITH_ITS_PROVIDER: &str = "what was handed in is already with the provider";
/// A sign-in finished after its row moved on ([`moved_on`]).
const SUPERSEDED: &str = "this sign-in was called off, or started again since";
/// What the hub hands in for a device-code sign-in the person approved:
/// never a secret.
pub(crate) const DEVICE_APPROVED: &str = "approved at the provider";

/// How long reaching an account's address may take while its key is tried,
/// and how long the whole trial may.
const TRY_CONNECT: Duration = Duration::from_secs(10);
const TRY_WITHIN: Duration = Duration::from_secs(30);

/// A future kept on the heap: what awaits it holds a pointer, and the frame
/// that made it is gone before it is polled. For the hub's large futures,
/// which an unoptimised build would otherwise copy into every frame that
/// awaits them.
type OnHeap<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// The commands a tool call may give up while they wait for the record's
/// writer (`store_write_wait`), never applied then ([`crate::record::begin_call`]):
/// each does nothing outside the record before the writer takes it, but
/// checks and reads, or begins its call itself first where it does (an
/// ask's files kept, `keep_ask_media`; a message's, `promote_files`; a
/// deliverable's first revision, `first_revisions_before`). Every other
/// command is begun as it is sent ([`WayIn::send`]), and is let finish once
/// sent. A command is added here only once its way in is checked for such
/// work.
///
/// The name sent is what is looked up here, not what the command becomes on
/// its way in: a `thread.send` or a `thread.steer` whose words name a file is
/// made a `thread.send_attached` (`carry_named_files`), so that one's whole
/// way in ([`WayIn::fill_stored`]'s look-up of its kept files above all) runs
/// before the call is begun, whichever of the three was sent.
pub(crate) const CANCELLABLE_QUEUED: &[&str] = &[
    "job.start",
    // The hub's board keeps claims and rate in memory alone (`crate::board::send`).
    "board.post",
    "board.reply",
    "board.post_many",
    "board.edit",
    "board.delete",
    "board.label",
    "board.react",
    "board.task_create",
    "board.task_plan",
    "board.task_claim",
    "board.task_renew",
    "board.task_complete",
    "board.task_fail",
    "board.task_block",
    "board.task_release",
    "board.task_unblock",
    "board.task_cancel",
    "board.task_reopen",
    "board.task_move",
    "board.task_assign",
    "board.schedule",
    "board.schedule_cancel",
    "board.watch",
    "board.unwatch",
    "board.mark_read",
    "item.file",
    "item.claim",
    "item.renew",
    "item.release",
    "item.hold",
    "item.wait",
    "item.stuck",
    "item.rank",
    "item.park",
    "item.resume",
    "item.close",
    "item.reopen",
    "item.drop",
    "item.move",
    "item.set_scope",
    "item.batch",
    // Its files and wiki pictures, when it names any, kept once begun
    // (`keep_ask_media`).
    "ask.raise",
    "ask.update",
    "ask.withdraw",
    // Never `thread.fork`: its conversation is copied first (`fork_first`).
    "thread.create",
    // The files any of these names where its thread runs, kept once begun
    // (`promote_files`); those the hub keeps already only looked up
    // (`fill_stored`).
    "thread.send",
    "thread.steer",
    "thread.send_attached",
    "thread.ask_peer",
    "thread.answer_peer",
    "thread.register",
    "outcome.propose",
    "outcome.close",
    "wake.set",
    "wake.cancel",
    "wait.add",
    "wait.remove",
    "project.set_check_in_ledger",
    "project.set_check_in_policy",
    "project.set_description",
    "notice.post",
    "notice.withdraw",
    "decision.record",
    "note.add",
    "outward.record",
    "wiki.write",
    "wiki.verify",
    "wiki.flag_stale",
    // A first revision, when one is made, made once begun
    // (`first_revisions_before`).
    "deliverable.pin",
    "deliverable.note_add",
    "deliverable.note_update",
    // Its files are read, and it goes out, only once the record took it
    // (`send_beside`).
    "channel.send",
    // Each told to its line only once the record took it (`change_beside`,
    // `react_beside`, `locate_beside`).
    "channel.edit",
    "channel.unsend",
    "channel.react",
    "channel.location_request",
    // Words alone, sent as a message on a channel is (`send_beside`).
    "assistant.request.reply_once",
];

/// `Places::before`, on the heap: a large future, awaited only for a
/// member's command, kept out of `apply_now`'s.
fn places_before<'a>(places: &'a crate::places::Places, command: &'a mut Command) -> OnHeap<'a, Result<Option<crate::places::Minted>, Rejected>> {
    Box::pin(places.before(command))
}

/// A future built in this plain function's own short-lived frame and kept
/// on the heap. `Box::pin(self.big(..)).await` written in an async fn still
/// builds the future in that fn's poll frame first in an unoptimised build,
/// a slot of its own beside every other one there; built here, the frame
/// that awaits it holds only a pointer. For `apply` and `apply_now_unboxed`,
/// which a yes the hub finishes takes twice on one worker's 2 MiB stack:
/// their poll frames, not the heap sizes `future_sizes` holds (wiki
/// `engineering/hub-debug-stack-headroom`).
fn built_on_heap<'a, T, F>(make: impl FnOnce() -> F) -> OnHeap<'a, T>
where
    F: std::future::Future<Output = T> + Send + 'a,
{
    Box::pin(make())
}

impl WayIn {
    /// A hub command's id of its own, `{what}:{key}:{ulid}`: a fresh ULID
    /// each time, never the clock alone, so two commands for one `key` (a
    /// profile, or a `{thread}:{integration}`) in one millisecond are never
    /// taken for a replay of one another.
    pub(crate) fn command_id(&self, what: &str, key: &str) -> String {
        format!("{what}:{key}:{}", self.fresh_ulid())
    }

    /// A fresh ULID from the hub's own generator at the hub's clock: in
    /// order, and never the same twice, within one millisecond.
    pub(crate) fn fresh_ulid(&self) -> String {
        self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ulid(self.clock.now()).to_string()
    }

    /// A fresh typed id (a pairing request's, a Git account's) from the
    /// hub's own generator at the hub's clock, as [`WayIn::fresh_ulid`]. A
    /// kept file's id is not made here: it comes from
    /// [`crate::attachments::Stores::fresh_id`], the same shared generator
    /// at the `now` its caller gives.
    pub(crate) fn fresh_id<T: pill_proto::TypedId>(&self) -> T {
        self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id(self.clock.now())
    }

    /// Whether this hub offers the product feature `id`
    /// (`pill_proto::features`, without its `feat:`), as its welcome says.
    pub fn offers_feature(&self, id: &str) -> bool {
        self.advertised_features.iter().any(|said| said.strip_prefix(pill_proto::features::FEATURE_PREFIX) == Some(id))
    }

    /// Whether this hub has `pill.link` cards on ([`crate::cards::FEATURE`],
    /// as its welcome tells the app). Everything of the hub's that hangs on
    /// it asks here: the card tools its agents are offered, what their
    /// prompts and other tools say of cards, whether a contact's
    /// conversation makes any, whether a send on a line takes them, and
    /// whether the relay is given them to serve.
    pub(crate) fn cards_enabled(&self) -> bool {
        self.offers_feature(crate::cards::FEATURE)
    }

    /// Views' typed data: the hub's own tests hold synthetic providers here.
    pub fn view_contracts(&self) -> &Arc<crate::view_contracts::ViewContracts> {
        &self.view_contracts
    }

    /// View offers: the hub's own tests hold a catalog and a stock registry
    /// here, and every proactive path shares its per-scope display lease.
    pub fn view_offers(&self) -> &Arc<crate::view_offers::ViewOffers> {
        &self.view_offers
    }

    /// The owner's plugins as the hub keeps them: the conformance suites
    /// add and approve one to read it through `for_agents` as a View does.
    #[doc(hidden)]
    pub fn custom_plugins(&self) -> &Arc<crate::custom_plugins::CustomPlugins> {
        &self.custom_plugins
    }

    /// Clients' open lines, by device: what a View's contract changes are
    /// told on.
    pub fn lines(&self) -> &crate::clients::Lines {
        &self.lines
    }

    /// The hub's own publish of a stock View, or of a member's edits carried
    /// to a newer one ([`crate::stock_views::publish_run`]),
    /// its leases let go and their members' devices told as for any publish.
    ///
    /// In a task of its own, which a dropped line does not end: the record
    /// finishes a publish whose caller has gone, so its bundle is written
    /// and its leases let go whether or not anyone still waits.
    pub async fn publish_stock_view(&self, up: pill_proto::SidebarPageUpsert) -> Result<(pill_proto::Applied, Option<pill_proto::view_offers::StockViewChecked>), pill_proto::Rejected> {
        let failed = |error: String| pill_proto::Rejected::Failed { error };
        let way = self.me.get().and_then(std::sync::Weak::upgrade).ok_or_else(|| failed("the hub is stopping".into()))?;
        tokio::spawn(async move { crate::stock_views::publish_run(&way.record, &way.sidebar_pages, &way.view_contracts, Some(&way.lines), way.page_actions.get(), up).await })
            .await
            .map_err(|err| failed(format!("the stock publish stopped: {err}")))?
    }

    /// The hub's live secret leases (NI-P3): their bindings and sealed
    /// material, in memory alone.
    pub fn secret_leases(&self) -> &crate::secret_leases::SecretLeaseRegistry {
        &self.secret_leases
    }

    /// What reads files on the nodes, once the nodes' side is made: for a
    /// thread's own files (`channel_send` attachments by path).
    pub fn files(&self) -> Option<&Arc<crate::files::Files>> {
        self.files.get()
    }

    /// Where each connected built-in's pinned install stands on its
    /// machines ([`crate::integrations::reconcile::IntegrationReconciler::status`]):
    /// none where the reconciler is off (`PILL_HUB_INTEGRATION_RECONCILE`),
    /// on a hub that is not the leader, or once a demotion ended it.
    pub fn pinned_installs(&self) -> Option<Vec<crate::integrations::reconcile::PinStatus>> {
        self.integration_reconciler.get().and_then(std::sync::Weak::upgrade).map(|reconciler| reconciler.status())
    }

    /// The member's own sign-ins for a View (`pill.auth`, through
    /// [`pill_proto::client::Wanted::SidebarPageAuth`]): how one stands,
    /// every one the View may use, one connected (sealed in `keys.db`) or
    /// one let go. The member's alone: a client's line is always a
    /// member's, and no agent or thread reaches this. `page`, when given,
    /// is a View the member sees (needed for its own sign-ins); a View in a
    /// sealed project is given its own alone, so every View's is refused
    /// for one. Never a value back: how each stands, as `keys.db` keeps it
    /// beside the sealed one.
    pub async fn page_auth(
        &self,
        member: &pill_proto::MemberId,
        page: Option<pill_proto::SidebarPageId>,
        scope: pill_proto::PageAuthScope,
        provider: &str,
        action: pill_proto::PageAuthClientAction,
    ) -> Result<pill_proto::client::SidebarPageAuthGot, String> {
        use pill_proto::{PageAuthClientAction, PageAuthScope};
        let sealed = match &page {
            Some(page) => {
                let (who, of) = (Actor::Member { member: member.clone() }, page.clone());
                self.record
                    .read(move |store| {
                        Ok(match store.sidebar_page_for_call(&who, &of) {
                            Ok(found) => Ok(crate::sidebar_page_actions::project_sealed(store, found.project.as_ref())?),
                            Err(err) => Err(err.to_string()),
                        })
                    })
                    .await
                    .map_err(|err| err.to_string())??
            }
            None => false,
        };
        let now = self.clock.now();
        if let PageAuthClientAction::List = action {
            let page = page.as_ref().ok_or("a View's sign-ins name the View (`page`)")?;
            let mut scopes = vec![PageAuthScope::Page.key(Some(page))?];
            if !sealed {
                scopes.push(PageAuthScope::Workspace.key(None)?);
            }
            let items = self.keys.page_auth_list(member, &scopes, now)?;
            return Ok(pill_proto::client::SidebarPageAuthGot { req: 0, status: None, items });
        }
        if scope == PageAuthScope::Workspace && sealed {
            return Err(crate::sidebar_page_actions::SEALED_WORKSPACE_AUTH.into());
        }
        let provider = pill_proto::page_auth_provider(provider)?;
        let key = scope.key(page.as_ref())?;
        let status = match action {
            PageAuthClientAction::Status | PageAuthClientAction::List => self.keys.page_auth_status(member, &key, provider, now)?,
            PageAuthClientAction::Connect { bundle } => self.keys.page_auth_put(member, &key, provider, &bundle, now)?,
            PageAuthClientAction::Disconnect => {
                self.keys.page_auth_delete(member, &key, provider)?;
                pill_proto::PageAuthStatus::none(provider, scope)
            }
        };
        Ok(pill_proto::client::SidebarPageAuthGot { req: 0, status: Some(status), items: Vec::new() })
    }

    /// One live step of an integration's extension setup (`extension_pair`:
    /// start or reuse the helper and make a one-time pairing link, poll its
    /// checklist, or run its live test), on the machine its profile names,
    /// for the owner's screen ([`crate::integrations::extension_pair_step`]).
    /// The owner's alone; making a link or opening a store page only from a
    /// screen on that machine (Ruling 44), which the hub works out from the
    /// screen's `host_proof` as the hosting node checks it, never from a
    /// flag the client sends: otherwise it is refused before anything runs. The node puts a pairing link on its own clipboard; a
    /// link in the answer (only when that clipboard could not take it)
    /// goes to the owner's screen as it is: the hub never keeps or logs it.
    pub async fn integration_extension_pair(
        &self,
        actor: &Actor,
        integration: &str,
        profile: Option<&str>,
        step: crate::integrations::PairStep,
        host_proof: Option<String>,
    ) -> Result<pill_proto::integrations_exec::IntegrationResult, String> {
        crate::integrations::extension_pair_step(self, actor, integration, profile, step, host_proof.map(pill_proto::integrations_exec::HostProof)).await
    }

    /// Gives the way in the consults running, for `consult.cancel` and
    /// `consult.pause`. Once; later calls change nothing.
    pub fn set_consults(&self, consults: Arc<crate::consult::Consults>) {
        let _ = self.consults.set(consults);
    }

    /// Gives the way in the tools' deliverables, whose bytes a first
    /// revision is read from. Once; later calls change nothing.
    pub fn set_deliverables(&self, deliverables: Arc<crate::deliverables::Deliverables>) {
        let _ = self.deliverables.set(deliverables);
    }

    /// The first revision of each deliverable `command` notes or pins at
    /// its head while it has none ([`crate::deliverables::needing_initial_revision`]),
    /// committed as `actor` may read it. Never refuses the command: one
    /// that could not be made leaves the record to say why.
    async fn first_revisions_before(&self, actor: &Actor, command: &Command) {
        // One budget for the whole command, never one per file: the lane it
        // came on waits for it (`crate::deliverables::INITIAL_BUDGET`). Every
        // file is read at once, so none gets only what another left of it;
        // a read the budget cuts short goes on, off the lane.
        let until = tokio::time::Instant::now() + crate::deliverables::INITIAL_BUDGET;
        let ids = crate::deliverables::initial_revisions_wanted(self, actor, command).await;
        // A revision made: the hub's own doing, begun first
        // ([`crate::record::begin_call`]).
        if !ids.is_empty() {
            crate::record::begin_call().await;
        }
        let made = crate::deliverables::ensure_initial_revisions(self, actor, &ids, until).await;
        for (id, made) in ids.iter().zip(made) {
            if let Err(why) = made {
                eprintln!("pill-hub: {id} has no revision yet, and its first was not made before `{}`: {why}", command.name());
            }
        }
    }

    /// The hosted MCP servers' sign-ins waiting for the browser's return
    /// (Bridge 2): for tests, which set how servers are reached.
    #[doc(hidden)]
    pub fn remote_mcp_oauth_flows(&self) -> &Arc<crate::remote_mcp_oauth::RemoteMcpOauthRegistry> {
        &self.remote_mcp_oauth
    }

    /// The metered integration sessions the hub supervises (NI-P4), once
    /// started. A vault opens per lease in Inbox (NI-W4), never as one.
    pub fn sessions(&self) -> Option<&Arc<crate::integrations::sessions::Sessions>> {
        self.sessions.get()
    }

    /// The DocuSign envelopes the hub follows (NI-W6), once the hub started.
    pub fn envelopes(&self) -> Option<&Arc<crate::integrations::docusign_envelopes::DocusignEnvelopes>> {
        self.envelopes.get()
    }

    /// Gives the way in the hub's MCP servers. Once; later calls change
    /// nothing.
    pub fn set_mcp(&self, mcp: Arc<crate::mcp_proxy::McpHub>) {
        let _ = self.mcp.set(mcp);
    }

    /// The hub's MCP servers, once made: a View's MCP adapter calls them
    /// ([`crate::mcp_proxy::McpHub::view_adapter_call`]).
    pub fn mcp(&self) -> Option<&Arc<crate::mcp_proxy::McpHub>> {
        self.mcp.get()
    }

    /// A command by its name and its arguments, as `actor`. With no id it
    /// is given one, and is then done once and never recognised again.
    pub fn send<'a>(&'a self, actor: Actor, id: Option<String>, name: &'a str, args: Value, expect: Vec<Expect>) -> impl std::future::Future<Output = Result<Applied, Rejected>> + 'a {
        self.send_shown(Shown::Unsaid, actor, id, name, args, expect)
    }

    /// [`WayIn::send`], from a sender who showed the hub `shown`.
    pub(crate) async fn send_shown(&self, shown: Shown, actor: Actor, id: Option<String>, name: &str, args: Value, expect: Vec<Expect>) -> Result<Applied, Rejected> {
        // A tool call's command is begun here, before anything of it is
        // done, unless it is one known to do nothing outside the record
        // before the record's writer takes it, or to begin its call itself
        // first where it does ([`CANCELLABLE_QUEUED`]): only those stay
        // cancellable while they wait for the writer. Safe by default: a
        // command added later is begun here until it is known to be one.
        if !CANCELLABLE_QUEUED.contains(&name) {
            crate::record::begin_call().await;
        }
        // The board's commands pass the hub's board first: shaped, their
        // claims filled in, waited on (`crate::board`).
        // On the heap: the board's future holds `send_now`'s and its own
        // claim's, and `send` is awaited for every command (`future_sizes`).
        if name.starts_with("board.") {
            let board = built_on_heap(|| crate::board::send(self, shown, actor, id, name, args, expect));
            return board.await;
        }
        self.send_now_shown(shown, actor, id, name, args, expect).await
    }

    /// A command as it is, with nothing of the board's added.
    pub(crate) fn send_now<'a>(&'a self, actor: Actor, id: Option<String>, name: &'a str, args: Value, expect: Vec<Expect>) -> impl std::future::Future<Output = Result<Applied, Rejected>> + 'a {
        self.send_now_shown(Shown::Unsaid, actor, id, name, args, expect)
    }

    /// [`WayIn::send_now`], from a sender who showed the hub `shown`.
    pub(crate) async fn send_now_shown(&self, shown: Shown, actor: Actor, id: Option<String>, name: &str, mut args: Value, expect: Vec<Expect>) -> Result<Applied, Rejected> {
        // Held by its name from the hub's local key: before what was sent is
        // read. On the heap, as every step here (`future_sizes`).
        if shown == Shown::LocalKey && crate::socket::HELD_BY_NAME.contains(&name) {
            built_on_heap(|| self.held_from_the_local_key(&actor, None)).await?;
        }
        // An account added with its key: the key is not the record's.
        let key = match name {
            "account.add" => match args.as_object_mut().and_then(|map| map.remove("key")) {
                Some(Value::String(key)) => Some(key),
                Some(_) => return Err(Rejected::invalid("`key` is the account's key, as text")),
                None => None,
            },
            _ => None,
        };
        // A dictation or read-aloud provider's key: kept by the hub under the
        // row's `key_ref`, never in the record.
        let speech_key = match name {
            "dictation.set_transcription" | "tts.set_config" => match args.as_object_mut().and_then(|map| map.remove("key")) {
                Some(Value::String(key)) if !key.trim().is_empty() => Some(key.trim().to_owned()),
                Some(Value::String(_)) | Some(Value::Null) | None => None,
                Some(_) => return Err(Rejected::invalid("`key` is the provider's key, as text")),
            },
            _ => None,
        };
        if speech_key.is_some() && !matches!(actor, Actor::Member { .. }) {
            return Err(Rejected::invalid("a thread never sends a key's value: name the secret the member kept (`key_ref`)"));
        }
        // A step of an extension's setup, an install, a profile's secrets
        // kept or forgotten, its check or a setup command, from the owner's
        // screen: never a record command, so never written; held here
        // (`crate::integrations::unrecorded`).
        // A thread's (or anyone's but the member's) call of a setup step it
        // may ask for is the typed command, asked of the member by the record
        // (`pill_proto::INTEGRATION_SETUP_ASKED`): never held here as his.
        let asked_of_member = !matches!(actor, Actor::Member { .. }) && pill_proto::INTEGRATION_SETUP_ASKED.contains(&name);
        // A thread never sends a profile's secret's value: said, never
        // silently dropped.
        if asked_of_member && name == "integration.profile_secret_set" && args.as_object().is_some_and(|map| ["secrets", "value", "secret"].iter().any(|key| map.contains_key(*key))) {
            return Err(Rejected::invalid("a thread never sends a secret's value: name a kept one (`secret_ref`), or leave it out and the owner is asked for it"));
        }
        if crate::integrations::UNRECORDED_COMMANDS.contains(&name) && !asked_of_member {
            // On the heap: a setup step's future is large, and `send_now`
            // is awaited for every command (`future_sizes`).
            // The hub's own doing, never the record's: begun now, so a call
            // its node gave up never does it ([`crate::record::begin_call`]).
            crate::record::begin_call().await;
            let step = built_on_heap(|| crate::integrations::unrecorded(self, &actor, name, &args));
            if let Some(done) = step.await {
                // A plugin approved or removed, a profile's secrets changed:
                // its MCP server is worked out again (Bridge 1). A hosted
                // server's sign-in refreshes them itself, and only when one
                // was kept or let go: never on each poll (Bridge 2).
                if done.is_ok() && !crate::remote_mcp_oauth::COMMANDS.contains(&name) && !pill_proto::UNRECORDED_SESSION_COMMANDS.contains(&name) {
                    if let Some(mcp) = self.mcp.get() {
                        mcp.refresh_soon();
                    }
                }
                return done;
            }
        }
        pill_proto::command::fold_role_text(name, &mut args);
        // An integration's level left out: the most its manifest offers,
        // a place's grant held to its profile's own
        // (`crate::integrations::fill_default_tiers`). On the heap: it may
        // read the record, and `send_now` is awaited for every command
        // (`future_sizes`).
        let fill: OnHeap<'_, ()> = Box::pin(crate::integrations::fill_default_tiers(self, name, &mut args));
        fill.await;
        let mut command: Command = crate::tool_args::command(name, args).map_err(|err| Rejected::invalid(format!("`{name}`: {err}")))?;
        if let Some(key) = speech_key.map(pill_proto::dictation::PastedKey) {
            match &mut command {
                Command::DictationSetTranscription(set) => set.key = Some(key),
                Command::TtsSetConfig(set) => set.key = Some(key),
                _ => {}
            }
        }
        // The record refuses it as it makes the change: here it is before a
        // key is tried or kept, a file kept or put back, or a machine asked.
        if shown == Shown::LocalKey && pill_record::LOCAL_KEY_HOLDS.iter().any(|(held, _)| *held == name) {
            built_on_heap(|| self.held_from_the_local_key(&actor, Some(&command))).await?;
        }
        let id = match id {
            Some(id) if !id.trim().is_empty() => id,
            _ => format!("local-{}", self.fresh_ulid()),
        };
        // A thread never sends a key's value: it names the secret the member
        // kept, or names none and the member is asked for it.
        if key.is_some() && !matches!(actor, Actor::Member { .. }) {
            return Err(Rejected::invalid("a thread never sends a key's value: name the secret the member kept (`credential`), or leave it out and the member is asked for the key"));
        }
        let mut envelope = Envelope::new(id, actor, command);
        envelope.expect = expect;
        envelope.shown = shown;
        match key {
            // On the heap: trying a key is large and rare (`account.add`
            // with its key alone), `apply` is large, and `send_now` is
            // awaited for every command (`future_sizes`).
            Some(key) => self.add_with_key_on_heap(envelope, key).await,
            None => self.apply_on_heap(envelope).await,
        }
    }

    /// Refuses what `actor`, who showed the hub's local key alone, sends once
    /// a device is paired: `command` where the record holds it to one
    /// ([`pill_record::SqliteStore::asks_for_a_device`]), or whatever it is
    /// where none is given. The socket asks the same first
    /// (`Socket::held_to_a_device`), with more to say to a member: here it
    /// holds an outside caller too, and any other way in.
    async fn held_from_the_local_key(&self, actor: &Actor, command: Option<&Command>) -> Result<(), Rejected> {
        let (member, command) = (actor.member().cloned(), command.cloned());
        let held = self
            .record
            .read(move |store| {
                if !pill_record::device_holds(&store.all::<pill_proto::Device>()?, &store.all::<pill_proto::Member>()?, member.as_ref()) {
                    return Ok(false);
                }
                command.map_or(Ok(true), |command| store.asks_for_a_device(&command))
            })
            .await
            .map_err(failed)?;
        if held {
            return Err(Rejected::not_allowed(pill_record::DEVICE_ONLY));
        }
        Ok(())
    }

    /// The machines a rewind (`asked`) may put files back on: the hub's own
    /// alone where it goes back to the hub's local key, sent with it
    /// (`shown`) while a device is paired or by a thread on a turn that does
    /// ([`pill_proto::Thread::local_key`]). Such a thread is refused here
    /// where the record would refuse it, which weighs it only once its files
    /// are back.
    async fn rewind_machines(&self, shown: &Shown, actor: &Actor, asked: &Command) -> Result<crate::registry::Machines, Rejected> {
        use crate::registry::Machines;
        let Actor::Thread { thread } = actor else {
            return Machines::of(&self.record, shown, actor).await.map_err(|error| Rejected::Failed { error });
        };
        let (thread, asked) = (thread.clone(), asked.clone());
        let (machines, held) = self
            .record
            .read(move |store| {
                if !store.find::<pill_proto::Thread>(thread.as_str())?.is_some_and(|row| row.local_key) {
                    return Ok((Machines::Any, false));
                }
                let own = store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|workspace| workspace.local_node);
                Ok((Machines::HubsOwn(own), store.asks_for_a_device(&asked)?))
            })
            .await
            .map_err(failed)?;
        if held {
            return Err(Rejected::not_allowed(pill_record::LOCAL_KEY_REFUSED));
        }
        Ok(machines)
    }

    /// A dictation command: what only the hub can check (a model on its
    /// disk, a secret it keeps) checked first, and a key kept.
    /// `dictation.set_transcription`, from a client's line or a tool: a
    /// pasted key is kept in the key store (and taken out of the command),
    /// a named one must be kept already, and a local model must be on the
    /// hub's disk.
    async fn dictation(&self, mut envelope: Envelope) -> Result<Applied, Rejected> {
        // A key tried or kept: the hub's own doing, begun first
        // ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        let dictation = self.places.dictation.clone();
        // The name a key was kept under, and what was kept there before.
        let mut kept_key: Option<(String, Before)> = None;
        // Held from before that until the record took the change, or the key
        // is put back.
        let mut writing = None;
        let member = matches!(envelope.actor, Actor::Member { .. });
        if let Command::DictationSetTranscription(set) = &mut envelope.command {
            let key = set.key.take().map(|k| k.0.trim().to_owned()).filter(|k| !k.is_empty());
            if key.is_some() && !member {
                return Err(Rejected::invalid("a thread never sends a key's value: name the secret the member kept (`key_ref`)"));
            }
            // Only a key kept for dictation is ever a provider's: never an
            // account's key, a sign-in's token or the hub's own.
            let named = set.key_ref.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(str::to_owned);
            if let Some(name) = &named {
                if !pill_proto::dictation::key_ref_ok(name) || crate::oauth::reserved(name) {
                    return Err(Rejected::invalid(format!("`key_ref` names a dictation key: `{}` and a name", pill_proto::dictation::KEY_REF_PREFIX)));
                }
            }
            let row = dictation.row().await.map_err(|error| Rejected::Failed { error })?;
            if let Some(key) = &key {
                let provider = set.provider.clone().filter(|p| !p.trim().is_empty()).unwrap_or_else(|| if row.transcription.provider.is_empty() { "custom".into() } else { row.transcription.provider.clone() });
                let name = named.clone().unwrap_or_else(|| format!("{}{}", pill_proto::dictation::KEY_REF_PREFIX, provider.trim().to_ascii_lowercase()));
                if !pill_proto::dictation::key_ref_ok(&name) || crate::oauth::reserved(&name) {
                    return Err(Rejected::invalid("that provider's key cannot be kept under its name: name the key otherwise"));
                }
                writing = Some(self.vault_writing().await?);
                // Not read, it may be one.
                if self.keys.try_holds_sign_in(&name).map_err(|error| Rejected::Failed { error })? {
                    return Err(Rejected::invalid(format!("`{name}` holds a sign-in: name the key otherwise")));
                }
                let before = self.keys.put_secret_over(&name, key, self.clock.now()).map_err(|error| Rejected::Failed { error: format!("the key could not be kept: {error}") })?;
                set.key_ref = Some(name.clone());
                kept_key = Some((name, before));
            } else if let (Some(name), true) = (&named, member) {
                // A thread is not told what is kept: a key named here is
                // asked of the member alone, even on his direct word
                // (`pill_proto::hard_floor_always_asked`, and his own yes,
                // never his assistant's: `pill_proto::members_own_change`),
                // and a key not kept is said when it is used.
                match self.keys.secret(name) {
                    None => return Err(Rejected::invalid(format!("no secret is kept under `{name}`: the member adds the key in Settings, Dictation"))),
                    Some((value, _)) if crate::signed_in::Held::is_held(&value) => return Err(Rejected::invalid(format!("`{name}` holds a sign-in: name the key otherwise"))),
                    Some(_) => {}
                }
            }
            let mode = set.mode.unwrap_or(row.transcription.mode);
            let local = set.local_model.clone().unwrap_or_else(|| row.transcription.local_model.clone());
            if mode == pill_proto::DictationMode::Local && !local.trim().is_empty() && pill_proto::dictation::in_catalog(local.trim()) && dictation.installed(local.trim()).is_none() {
                if let Some((name, before)) = kept_key.take() {
                    self.put_back(&name, &before);
                }
                return Err(Rejected::invalid(format!("{} is not downloaded on the hub yet: download it first", local.trim())));
            }
        }
        let (told, writing) = self.tell_record(envelope, writing).await;
        // A key kept for a change that was refused is taken back: what was
        // kept under its name before is kept again, so a refusal never
        // costs a working key.
        // A download or a removal is the hub's to do once the record says
        // so: `Dictation::follow` acts on its events, whether the command
        // was applied now or once the member approved it.
        if told.as_ref().ok().and_then(Told::done).is_none() {
            self.put_back_all(kept_key.into_iter().collect(), writing).await;
        } else {
            drop(writing);
        }
        self.follow(told).await
    }

    /// `tts.set_config`, from a client's line or a tool, checked and its key
    /// kept as [`WayIn::dictation`] does dictation's: a pasted key is kept in
    /// the key store under `tts:` and taken out of the command, the member's
    /// alone; one he names must be kept already; a local model turned to must
    /// be on the hub's disk.
    async fn tts(&self, mut envelope: Envelope) -> Result<Applied, Rejected> {
        use pill_proto::tts::{in_tts_catalog, key_ref_ok, KEY_REF_PREFIX};
        // A key kept: the hub's own doing, begun first
        // ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        let tts = self.places.tts.clone();
        // The name a key was kept under, and what was kept there before.
        let mut kept_key: Option<(String, Before)> = None;
        // Held from before that until the record took the change, or the key
        // is put back.
        let mut writing = None;
        let member = matches!(envelope.actor, Actor::Member { .. });
        if let Command::TtsSetConfig(set) = &mut envelope.command {
            let key = pasted_value(&mut set.key);
            if key.is_some() && !member {
                return Err(Rejected::invalid("a thread never sends a key's value: name the secret the member kept (`key_ref`)"));
            }
            // Only a key kept for read aloud is ever a provider's: never an
            // account's key, a sign-in's token, dictation's or the hub's own.
            let named = set.key_ref.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(str::to_owned);
            if named.as_deref().is_some_and(|name| !key_ref_ok(name) || crate::oauth::reserved(name)) {
                return Err(Rejected::invalid(format!("`key_ref` names a read-aloud key: `{KEY_REF_PREFIX}` and a name")));
            }
            let now = tts.row().await.map_err(|error| Rejected::Failed { error })?.config;
            // Before a key is kept, so a refusal has none to put back. Only
            // a change of where replies are spoken asks it: one model gone
            // from the disk never stops another setting.
            let local = set.local_model.as_deref().unwrap_or(&now.local_model).trim();
            let turned = set.mode.is_some() || set.local_model.is_some();
            if turned && set.mode.unwrap_or(now.mode) == pill_proto::TtsMode::Local && in_tts_catalog(local) && tts.installed(local).is_none() {
                return Err(Rejected::invalid(format!("{local} is not downloaded on the hub yet: download it first")));
            }
            if let Some(key) = &key {
                let provider = [set.provider.as_deref().unwrap_or_default(), &now.provider, "custom"].into_iter().map(str::trim).find(|p| !p.is_empty()).unwrap_or_default();
                let name = named.unwrap_or_else(|| format!("{KEY_REF_PREFIX}{}", provider.to_ascii_lowercase()));
                if !key_ref_ok(&name) || crate::oauth::reserved(&name) {
                    return Err(Rejected::invalid("that provider's key cannot be kept under its name: name the key otherwise"));
                }
                writing = Some(self.vault_writing().await?);
                // Not read, it may be one.
                if self.keys.try_holds_sign_in(&name).map_err(|error| Rejected::Failed { error })? {
                    return Err(Rejected::invalid(format!("`{name}` holds a sign-in: name the key otherwise")));
                }
                let before = self.keys.put_secret_over(&name, key, self.clock.now()).map_err(|error| Rejected::Failed { error: format!("the key could not be kept: {error}") })?;
                set.key_ref = Some(name.clone());
                kept_key = Some((name, before));
            } else if let (Some(name), true) = (&named, member) {
                // A thread is not told what is kept, as of dictation's: a key
                // not kept is said when it is used.
                match self.keys.secret(name) {
                    None => return Err(Rejected::invalid(format!("no secret is kept under `{name}`: the member adds the key in Settings, Read aloud"))),
                    Some((value, _)) if crate::signed_in::Held::is_held(&value) => return Err(Rejected::invalid(format!("`{name}` holds a sign-in: name the key otherwise"))),
                    Some(_) => {}
                }
            }
        }
        let (told, writing) = self.tell_record(envelope, writing).await;
        // Refused, what was kept under the key's name before is kept again.
        if told.as_ref().ok().and_then(Told::done).is_none() {
            self.put_back_all(kept_key.into_iter().collect(), writing).await;
        } else {
            drop(writing);
        }
        self.follow(told).await
    }

    /// A `secret` part answered by the member (B28): the value pasted in
    /// Inbox is taken out of the answer and kept in the key store under
    /// the part's `name` (or the saved secret he picked is checked), and the
    /// answer goes on to the record as `given` naming it (`kept`), never
    /// the value. Nothing of the value is written anywhere else: not to the
    /// record, an event, a transcript, a refusal or the asker. Refused, a
    /// value put over an older one is put back as it was.
    ///
    /// Track 3: a value pasted under a name a secret is kept under already
    /// is refused (`secret_exists`) unless the member said `replace`; a
    /// value of several lines is kept as it was pasted (its line breaks,
    /// the last too), one line trimmed, at most 64 KiB; a new secret is
    /// kept for its owner ([`crate::keys::SecretOwner`]) in the same write;
    /// and how it was kept (`how_kept`) is written with the answer.
    ///
    /// Told again (an id the record already took), the record answers with
    /// its first result and the key store is not touched.
    async fn keep_secret_answer(&self, mut envelope: Envelope) -> Result<Applied, Rejected> {
        let Command::AskAnswer(answer) = &mut envelope.command else { unreachable!("only ask.answer carries a secret") };
        let replace = answer.value.replaces();
        let (pasted, saved) = answer.value.take_secret();
        if !matches!(envelope.actor, Actor::Member { .. }) {
            return Err(Rejected::not_allowed(SECRET_MEMBERS_ONLY));
        }
        let pasted = match pasted {
            Some(key) => pasted_secret(key.into_inner())?,
            None => None,
        };
        let saved = saved.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
        // The name it goes under, read once to know which lock to hold; read
        // again under it, so what is kept is what the ask says then. Only
        // its key look-ups here: the asking work's reach, a walk of its
        // chain on the shared readers, is read once, under the lock.
        let Some((name, _, _)) = self.secret_answer_part(&envelope, pasted.is_some(), saved.as_deref()).await? else {
            return self.apply_now(envelope).await;
        };
        // From reading what it holds through putting it back: two answers
        // told at once (two devices, or two asks for the same name) never put
        // back over each other.
        self.one_secret(&name, Box::pin(self.keep_secret_held(envelope, pasted, saved, replace, &name, None))).await
    }

    /// `vault.replace_secret_for_ask` ([`crate::vault_unlock`], which let
    /// only the owner this far), built on the heap by a plain function
    /// (`engineering/hub-debug-stack-headroom`).
    pub(crate) fn replace_secret_for_ask(&self, envelope: Envelope) -> OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.replace_secret_for_ask_unboxed(envelope))
    }

    /// A `secret` part answered with a login written over the one the Vault
    /// password locks: [`WayIn::keep_secret_answer`]'s own way, with the
    /// vault opened for this one write. What was typed is taken out first,
    /// and the answer the record is told of is made here, so neither the
    /// password nor the login is ever in one. Whether the ask's work reaches
    /// what is kept is asked before the password is tried, so nothing of
    /// what lies past a wall is told by how it is refused, nor a try spent
    /// on it. No unlock is kept: the vault's key goes as soon as what the form
    /// never shows of the login (its label, addresses, notes and TOTP key,
    /// and a username left blank) is carried over. Call only through
    /// `replace_secret_for_ask`.
    async fn replace_secret_for_ask_unboxed(&self, mut envelope: Envelope) -> Result<Applied, Rejected> {
        use crate::vault_unlock as unlock;
        let Command::VaultReplaceSecretForAsk(given) = &mut envelope.command else { unreachable!("only vault.replace_secret_for_ask is answered here") };
        let pasted = match given.secret.take() {
            Some(key) => pasted_secret(key.into_inner())?,
            None => None,
        };
        let pasted = Some(pasted.ok_or_else(|| Rejected::invalid("the secret is empty"))?);
        let proof = (given.password.take(), given.recovery_key.take());
        let (ask, part, seen) = (given.ask.clone(), given.part.clone(), given.expect_rev);
        let mut answer: pill_proto::command::AskAnswer =
            serde_json::from_value(serde_json::json!({ "ask": ask, "part": part, "value": { "kind": "given" }, "through": "web" })).map_err(failed)?;
        answer.expect_rev = seen;
        envelope.command = Command::AskAnswer(answer);
        // One answer to an ask at a time: a second screen's finds it
        // answered, and tries no password.
        let _turn = self.keys.unlocks.turn(&ask).await;
        let Some((name, row, scope)) = self.secret_answer_part(&envelope, true, None).await? else {
            return self.apply_now(envelope).await;
        };
        let asked = row.part(&part).filter(|asked| matches!(&asked.spec, pill_proto::PartSpec::Secret { secret_kind: Some(pill_proto::vault::SecretKind::Password), .. }));
        let asked = asked.ok_or_else(|| Rejected::invalid("only a `secret` part asking for a login is answered with the Vault password: answer the ask itself"))?;
        if unlock::rewritten_since(asked, seen) {
            return Err(Rejected::conflict("the ask changed while it was being answered: answer it again"));
        }
        if !self.keys.vault_lock_on() {
            return Err(Rejected::invalid(format!("{}: answer the ask itself", crate::keys::vault_lock::NOT_ON)));
        }
        let proof = unlock::proof_of(proof.0, proof.1)?;
        let work = async {
            let reach = secret_ask_reach(&self.record, &row, scope).await.map_err(failed)?;
            let kept = self.keys.try_secret_typed(&name).map_err(|error| Rejected::Failed { error: format!("the secret could not be kept: {error}") })?;
            if kept.is_some() {
                self.kept_is_reached(&reach, &name).await?;
            }
            // Before the vault is held for the write: a try takes it itself,
            // to be counted.
            let opened = self.keys.vault_open(proof, self.clock.now()).await?;
            self.keep_secret_held(envelope, pasted, None, true, &name, Some(opened)).await
        };
        let applied = self.one_secret(&name, Box::pin(work)).await?;
        eprintln!("pill-hub: the owner kept `{name}` for ask {ask}, with the Vault password");
        Ok(applied)
    }

    /// Refused unless the secret kept under `name` is one the ask's work
    /// (`reach`) reaches, and, for a sealed compartment's, that project's
    /// own. Said to the member answering, never to the asker, with no way
    /// through.
    async fn kept_is_reached(&self, reach: &SecretAskReach, name: &str) -> Result<(), Rejected> {
        // Not read, it is not known to be no other work's.
        let its = self.keys.try_secret_owner(name).map_err(|error| Rejected::Failed { error })?;
        let uses = reach.side_uses(&self.record, &self.keys).await.map_err(|error| Rejected::Failed { error })?;
        if !reach.reaches_kept(its.as_ref(), &uses, name) {
            return Err(Rejected::not_allowed(format!(
                "`{name}` is kept for work this ask's project does not share (another project's, or across a compartment's wall): it is never picked or written over from here; keep this one under a new name"
            )));
        }
        Ok(())
    }

    /// `work` on the secret under `name`, one at a time: everything that
    /// keeps, changes or lets go of one the owner or an agent named, and of
    /// its vault policy, is done under this, so no one of them is ever
    /// between another's steps (AVW-1). Never taken twice over: `work` calls
    /// nothing that takes it again. `work` comes on the heap
    /// (`engineering/hub-debug-stack-headroom`).
    pub(crate) async fn one_secret<T>(&self, name: &str, work: OnHeap<'_, T>) -> T {
        let key = format!("secret:{}", name.trim());
        let one = self.lock(&self.finishing).entry(key.clone()).or_default().clone();
        let held = one.lock().await;
        let done = work.await;
        drop(held);
        let mut finishing = self.lock(&self.finishing);
        if finishing.get(&key).is_some_and(|lock| Arc::strong_count(lock) <= 2) {
            finishing.remove(&key);
        }
        done
    }

    /// Where a secret answered to `envelope`'s part goes, once checked: the
    /// part's `name` for a value pasted, the one picked for a saved one;
    /// with the ask as it is now and its part's `scope`, for its reach
    /// ([`secret_ask_reach`]). Read by keys alone, on the point look-ups'
    /// readers: the reach, a walk on the shared readers, is left to the
    /// caller holding the name's lock. None when the record refuses the
    /// answer as it would any other (or answers it from what it took
    /// already): nothing is kept.
    async fn secret_answer_part(&self, envelope: &Envelope, pasted: bool, saved: Option<&str>) -> Result<Option<(String, pill_proto::Ask, Option<pill_proto::SecretAskScope>)>, Rejected> {
        let Command::AskAnswer(answer) = &envelope.command else { unreachable!("only ask.answer carries a secret") };
        let (id, ask_id) = (envelope.id.to_string(), answer.ask.clone());
        // Both by their keys alone, in one read: never behind the shared
        // queue's long reads.
        let (recorded, ask) = self
            .record
            .read_fast(move |store| {
                if store.recorded(&id)? {
                    return Ok((true, None));
                }
                Ok((false, store.find::<pill_proto::Ask>(ask_id.as_str())?))
            })
            .await
            .map_err(failed)?;
        if recorded {
            return Ok(None);
        }
        // A missing ask, or one closed, is refused by the record as any
        // other answer to it is, and nothing is kept. An answered one still
        // takes a late answer to a part left open, as the record does.
        let Some(ask) = ask.filter(|ask| matches!(ask.state, pill_proto::AskState::Open | pill_proto::AskState::Answered)) else {
            return Ok(None);
        };
        let Some(part) = ask.part(&answer.part) else {
            return Ok(None);
        };
        let pill_proto::PartSpec::Secret { name, scope, .. } = &part.spec else {
            return Err(Rejected::invalid("only a `secret` part takes a secret"));
        };
        if part.answer.is_some() || !ask.part_is_active(&answer.part) {
            return Ok(None);
        }
        let name = match (pasted, saved) {
            (true, Some(_)) => return Err(Rejected::invalid("paste the secret, or pick one kept already: not both")),
            (false, None) => return Err(Rejected::invalid("the secret is empty")),
            (true, None) => name.trim().to_owned(),
            (false, Some(saved)) => saved.to_owned(),
        };
        if !pill_proto::ask::secret_name_ok(&name) {
            return Err(Rejected::invalid(format!("a secret is kept under a name with no spaces or line breaks, at most {} characters", pill_proto::ask::SECRET_NAME_MOST)));
        }
        // A password manager's namespace (VS-1): its items are kept by their
        // source's sync alone, never pasted over or handed to an ask.
        if pill_proto::vault::synced_name(&name) {
            return Err(Rejected::invalid(format!("`{name}` is in a password manager's namespace: its items are kept by their source's sync, never given to an ask")));
        }
        // A provider key staged for this ask's own key setup (TP-3): pasted
        // under the part's own name alone, kept by the hub for itself.
        let staged = key_staging_reserved(&name) && pasted && saved.is_none() && ask.thread.is_some() && staged_key_names(&ask).contains(&name);
        if !staged && self.hub_keeps_by_name(&name)? && !(pasted && staged_for(&ask, &name)) {
            return Err(Rejected::invalid(format!("`{name}` is a secret the hub keeps for itself: it is never handed to an ask")));
        }
        let scope = *scope;
        Ok(Some((name, ask, scope)))
    }

    /// [`WayIn::keep_secret_answer`] under the lock on `name`: the ask read
    /// again, the value kept, the answer applied naming it, and what was
    /// kept before put back if the record refuses it. `opened`: the vault,
    /// where the owner gave its password with the answer
    /// ([`WayIn::replace_secret_for_ask`]).
    async fn keep_secret_held(
        &self,
        mut envelope: Envelope,
        pasted: Option<zeroize::Zeroizing<String>>,
        saved: Option<String>,
        replace: bool,
        locked: &str,
        opened: Option<crate::vault_unlock::Opened>,
    ) -> Result<Applied, Rejected> {
        let Some((name, ask, scope)) = self.secret_answer_part(&envelope, pasted.is_some(), saved.as_deref()).await? else {
            return self.apply_now(envelope).await;
        };
        // Its asker rewrote the part between the two reads.
        if name != locked {
            return Err(Rejected::conflict("the ask changed while it was being answered: answer it again"));
        }
        // Who a new one is kept for, and every side a secret kept before must
        // be reached by: read as `secrets.list { ask, part }` reads it, once
        // per answer and under the lock, so it is the ask's reach as it is
        // filed now. On the shared readers: it walks the asking chain.
        let reach = secret_ask_reach(&self.record, &ask, scope).await.map_err(failed)?;
        // A typed part's kind, label and fields (VC-1): its value is checked
        // for its kind and kept with its safe metadata.
        let typed_part = match &envelope.command {
            Command::AskAnswer(answer) => ask.part(&answer.part).and_then(|part| match &part.spec {
                pill_proto::PartSpec::Secret { secret_kind, label, fields, .. } => Some((secret_kind.unwrap_or_default(), label.clone(), fields.clone())),
                _ => None,
            }),
            _ => None,
        };
        drop(ask);
        // The ask first, then the vault, as every answer takes them
        // (`hold_asks`): an answer that holds this ask may be waiting for the
        // vault itself (`record_and_after`), behind a move or a change of the
        // Vault password that waits for whoever holds the vault now.
        let answering = self.hold_asks(&envelope.command).await;
        // Until the record takes the answer the vault's key stays the one a
        // locked item is put back under should it refuse, and a hub move
        // copies nothing of a write that may be put back. One that is being
        // copied already, or has moved, is written nothing.
        let mut same_key = Some(self.vault_writing().await?);
        // The password it was opened with changed, or was turned off, since:
        // it is held as it is from here on.
        if opened.as_ref().is_some_and(|opened| self.keys.while_lock_is(opened.lock.lock_gen, || ()).is_none()) {
            return Err(Rejected::conflict(crate::keys::vault_lock::LOCK_CHANGED));
        }
        // One kept that does not open is never written over, nor handed on.
        // One the Vault password locks is no sign-in (none is ever locked):
        // it is picked by its name, or written over, with nothing opened;
        // but never where fields the ask's form does not show would go
        // unseen (`unshown_kept_by_answer`), unless the password came with it.
        let prior = match self.keys.try_secret_raw(&name) {
            Ok(found) => found.map(|(value, _)| Prior::Value(value)),
            Err(why) if crate::keys::vault_lock::is_vault_locked_err(&why) => Some(Prior::Locked),
            // Not read just now, the same answer may be given again.
            Err(error) if crate::keys::is_unread_err(&error) => return Err(Rejected::Failed { error }),
            Err(_) => return Err(Rejected::invalid(format!("the secret kept under `{name}` could not be read, so it is never written over or handed to an ask: keep this one under a new name"))),
        };
        if matches!(&prior, Some(Prior::Value(value)) if crate::signed_in::Held::is_held(value)) {
            return Err(Rejected::invalid(format!("`{name}` holds a sign-in: it is never handed to an ask")));
        }
        // The provider key staged for this ask's own key setup (TP-3): only
        // this ask's own paste ever writes it, and only into its part with
        // no answer (`secret_answer_part`, read again under this lock).
        // A value still there is one the member took back (Inbox Undo), so
        // a new paste writes over it unasked: the ask never sticks on a key
        // it can no longer be given (TP-3 Review 2 P2-A).
        let staged = key_staging_reserved(&name);
        if staged && pasted.is_none() {
            return Err(Rejected::invalid(format!("`{name}` is a secret the hub keeps for itself: it is never handed to an ask")));
        }
        // A secret kept before is picked, or written over, only by work that
        // reaches it, and by a sealed compartment's work only when it is
        // that project's own: never across a wall either way (a sealed
        // project's own taken by an open ask, or a workspace's one taken
        // into, or written over from, a sealed one).
        if prior.is_some() && !staged {
            self.kept_is_reached(&reach, &name).await?;
        }
        // A value pasted never writes over one kept unless the member said
        // so: a stale tab or another device never clobbers it unseen.
        if pasted.is_some() && prior.is_some() && !replace && !staged {
            let owner = self.keys.try_secret_owner(&name).map_err(|error| Rejected::Failed { error })?.map(|owner| owner.said());
            return Err(Rejected::SecretExists {
                reason: format!("a secret is kept under `{name}` already: pick it as saved, or say `replace` to write over it"),
                name,
                owner,
            });
        }
        let how = match (&pasted, &prior) {
            (Some(_), _) if staged => pill_proto::HowKept::Saved,
            (Some(_), None) => pill_proto::HowKept::Saved,
            (Some(_), Some(_)) => pill_proto::HowKept::Replaced,
            (None, Some(_)) => pill_proto::HowKept::UsedSaved,
            (None, None) => return Err(Rejected::invalid(format!("no secret is kept under `{name}`: paste it instead"))),
        };
        // A typed part (VC-1) takes a saved secret only of its own kind: a
        // card part never names a password kept before.
        if pasted.is_none() {
            if let Some((kind, _, _)) = &typed_part {
                // A plain part (`generic`, `api_key`) takes either plain kind,
                // so a key kept before kinds were is still picked. A kind not
                // read is not another kind: the answer may be given again.
                let kept = self.keys.try_secret_typed(&name).map_err(|error| Rejected::Failed { error })?.map(|typed| typed.kind);
                let fits = if kind.is_plain() { kept.is_some_and(|kept| kept.is_plain()) } else { kept == Some(*kind) };
                if !fits {
                    return Err(Rejected::invalid(format!("`{name}` is not a kept {} secret: pick one of that kind, or paste one", kind.as_str())));
                }
            }
        }
        let mut undo = None;
        if let Some(value) = pasted {
            let now = self.clock.now();
            // A new one is kept for its owner in the same write; one written
            // over keeps the owner it had (none, or its own). A provider key
            // staged for a thread's key setup is the hub's own, reached by
            // nothing but the yes that adds the provider (TP-3). Any other is
            // checked for its part's kind and kept with what is noted of it
            // (a plain one's kind and label cleared).
            let put = if staged {
                self.keys.put_hub_secret_over(&name, &value, now)
            } else {
                // A new one is kept only for an owner the ask's reach can
                // tell; behind a sealed wall that cannot be told it is
                // refused before anything is written (#35995).
                let owner = match (&prior, &reach.owner) {
                    (Some(_), _) => None,
                    (None, Some(owner)) => Some(owner),
                    (None, None) => return Err(Rejected::not_allowed(SECRET_OWNER_UNKNOWN)),
                };
                let (kind, label, fields) = typed_part.unwrap_or_default();
                let mut parsed = crate::vault::parse(kind, &value, label.as_deref(), &fields).map_err(Rejected::invalid)?;
                // The ask's form never shows what is kept, so the member
                // cannot know what an answer leaves out would go: it stays.
                match &prior {
                    Some(Prior::Value(kept)) => self.unshown_kept_by_answer(&name, Some(kept), None, &mut parsed)?,
                    Some(Prior::Locked) => self.unshown_kept_by_answer(&name, None, opened.as_ref().map(|opened| &opened.key), &mut parsed)?,
                    None => {}
                }
                // The vault's key goes here, with nothing more to open.
                drop(opened);
                self.stale_policy_dropped(&name).await?;
                let infra = crate::reads::secret_infra_while_locked(&self.record, &self.keys).await.map_err(|error| Rejected::Failed { error })?;
                self.keys.put_typed_secret_over(&name, &parsed.value, now, owner, &parsed.typed, false, infra.as_ref()).and_then(|before| before.ok_or_else(|| "it was not written".to_owned()))
            };
            undo = Some(put.map_err(|error| Rejected::Failed { error: format!("the secret could not be kept: {error}") })?);
        }
        let Command::AskAnswer(answer) = &mut envelope.command else { unreachable!("only ask.answer carries a secret") };
        // Pinned to the filed project checked above, under this lock: what
        // the answer lends is read back from it (`kept_secret_answers`), not
        // from the ask's project as a later move re-files it.
        answer.value = pill_proto::AnswerValue::kept_how_for(name.clone(), how, reach.filed_project);
        let put_back = || {
            if let Some(before) = &undo {
                self.put_back(&name, before);
            }
        };
        // As `apply_now`, but for the vault's key let go once the record took
        // the answer: what follows (a yes of the same ask finished) may wait
        // on a machine for half a minute. The secret is the answer's by then,
        // so it stands whatever comes of that; only an answer the record did
        // not take now has it put back, with the key still held.
        let applied = match self.settle(envelope, Some(answering)).await {
            Ok(Settling::Answered(held)) => return Ok(*held),
            Ok(Settling::Settled(settled)) => match self.record_and_after(*settled, &mut same_key).await {
                Ok(taken) if taken.3.is_ok() => {
                    // Taken before, with what that try kept.
                    if taken.3.as_ref().is_ok_and(|done| done.replayed) {
                        put_back();
                    }
                    drop(same_key);
                    return self.after_taken(taken).await;
                }
                Ok(taken) => self.after_taken(taken).await,
                Err(refused) => Err(refused),
            },
            Err(refused) => Err(refused),
        };
        if applied.is_err() {
            put_back();
        }
        applied
    }

    /// Whether the hub keeps a secret of this name for itself, by its name
    /// alone (a held sign-in is told by its value): never handed to an ask,
    /// nor offered to pick (`secrets.list`'s `hub_owned`).
    /// Refused where that could not be read.
    pub(crate) fn hub_keeps_by_name(&self, name: &str) -> Result<bool, Rejected> {
        hub_keeps_name(&self.keys, name).map_err(|error| Rejected::Failed { error })
    }

    /// Whether the hub keeps the secret under `name` for itself ([`hub_keeps`]).
    /// Refused where that could not be read.
    pub(crate) fn hub_keeps(&self, name: &str) -> Result<bool, Rejected> {
        hub_keeps(&self.keys, name).map_err(|error| Rejected::Failed { error })
    }

    /// A secret as it was before a change now refused was written over it,
    /// or none; one written since stands ([`Keys::undo_write`]). Whether it
    /// is the hub's own, and the address pill-router's was given for, are as
    /// they were too: a secret the member kept is never left marked as the
    /// hub's, which would let it go once no row named it.
    pub(crate) fn put_back(&self, name: &str, before: &Before) {
        if let Err(err) = self.keys.undo_write(name, before) {
            eprintln!("pill-hub: the secret `{name}` could not be put back as it was: {err}");
        }
    }

    /// Every secret `kept` for a command the record did not take, put back as
    /// it was, the last first: under `writing`, or, where that was let go of
    /// meanwhile, taken again. While a move copies the hub nothing is put
    /// back until it is called off; once it has moved, never. On the heap
    /// (`future_sizes`): a refusal's alone.
    fn put_back_all<'a>(&'a self, kept: Vec<(String, Before)>, writing: Option<Writing<'a>>) -> OnHeap<'a, ()> {
        Box::pin(self.put_back_all_unboxed(kept, writing))
    }

    /// Call only through `put_back_all`.
    async fn put_back_all_unboxed(&self, kept: Vec<(String, Before)>, writing: Option<Writing<'_>>) {
        if kept.is_empty() {
            return;
        }
        let held = match writing {
            Some(writing) => Ok(writing),
            None => self.vault_writing().await,
        };
        match held {
            Ok(_writing) => kept.iter().rev().for_each(|(name, before)| self.put_back(name, before)),
            Err(refused) => {
                eprintln!("pill-hub: {} secret(s) kept for a command that was refused are not put back yet: {refused}", kept.len());
                let (record, me) = (self.record.clone(), self.me.get().cloned().unwrap_or_default());
                tokio::spawn(async move {
                    if !record.thawed().await {
                        return;
                    }
                    let Some(way) = me.upgrade() else { return };
                    if let Ok(_writing) = way.vault_writing().await {
                        kept.iter().rev().for_each(|(name, before)| way.put_back(name, before));
                    };
                });
            }
        }
    }

    /// `add_with_key`, on the heap. A function of its own, not
    /// `built_on_heap` in `apply`: it awaits `apply` again, and whether its
    /// future is `Send` cannot be asked from inside `apply`'s own body.
    fn add_with_key_on_heap(&self, envelope: Envelope, key: String) -> OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.add_with_key(envelope, key))
    }

    /// `apply`, on the heap, for the futures that await it from outside:
    /// `send_now` (every command) and `finish_held` (a yes the hub
    /// finishes, already inside `apply`). A function of its own for the
    /// reason `add_with_key_on_heap` is one.
    fn apply_on_heap(&self, envelope: Envelope) -> OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.apply(envelope))
    }

    /// An account added with its key. The key is tried at the account's
    /// address with the models it names; refused, nothing is written and
    /// the reason is given. Taken, it is kept under the account's
    /// credential name, and the row is written. The key is kept only once
    /// it has worked, and is let go again if the row is refused.
    async fn add_with_key(&self, mut envelope: Envelope, key: String) -> Result<Applied, Rejected> {
        // A key tried or kept: the hub's own doing, begun first
        // ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        if !matches!(envelope.actor, Actor::Member { .. }) {
            return Err(Rejected::MembersOnly { command: "account.add".into() });
        }
        let Command::AccountAdd(add) = &mut envelope.command else { unreachable!("only account.add carries a key") };
        if add.kind != AccountKind::Key {
            return Err(Rejected::invalid("only an account of kind `key` is added with a key; a sign-in account is signed in"));
        }
        if key.trim().is_empty() {
            return Err(Rejected::invalid("the key is empty"));
        }
        // The name the key is kept under is the one the record writes on the
        // account's row (trimmed): never one a space apart, which the
        // account would never find. Named by none, it is the account's own.
        let credential = add.credential.trim().to_owned();
        let derived = credential.is_empty();
        add.credential = if derived {
            let name = add.name.trim();
            if name.is_empty() {
                return Err(Rejected::invalid("an account's name is required"));
            }
            format!("{ACCOUNT_CREDENTIAL_PREFIX}{name}")
        } else {
            credential
        };
        // Never a secret the hub kept for itself (a sandbox provider's or an
        // MCP server's key): the account would send it to its address.
        let hub_owns = self.keys.try_hub_owns(&add.credential).map_err(|error| Rejected::Failed { error })?;
        account_credential_checked(&add.credential, false, hub_owns, derived)?;
        // Tried in the format the gateway will speak to it.
        add.format = pill_proto::request_format(&add.format);
        let credential = add.credential.clone();
        // A key kept already is not put over: the account it is another's
        // may still use it. One that does not open is never written over
        // either, and is refused before the key is sent anywhere.
        match self.keys.try_secret(&credential) {
            Ok(Some(_)) => return Err(Rejected::invalid(format!("a secret is kept under `{credential}` already: name the account's credential otherwise"))),
            Err(_) => {
                return Err(Rejected::invalid(format!(
                    "the secret kept under `{credential}` could not be read, so it is never written over: name the account's credential otherwise"
                )))
            }
            Ok(None) => {}
        }
        // An account that would be refused anyway is refused before its key
        // is sent anywhere.
        let name = add.name.clone();
        if self.record.read(move |store| store.find::<Account>(&name)).await.ok().flatten().is_some() {
            return Err(Rejected::Exists { row: RowRef::new(RowKind::Account, add.name.clone()) });
        }
        let trial = trial_of(add, &key);
        self.try_key(&trial).await?;
        // Held until the record took the account, or the key is let go again:
        // a move copies neither one without the other.
        let writing = self.vault_writing().await?;
        self.keys
            .put_secret(&credential, &key, self.clock.now())
            .map_err(|error| Rejected::Failed { error: format!("the key could not be kept: {error}") })?;
        let (told, writing) = match self.apply_first(envelope).await {
            Ok(Applying::Onward(envelope)) => self.tell_record(*envelope, Some(writing)).await,
            Ok(Applying::Answered(done)) => (Ok(Told::Answered(done)), Some(writing)),
            Err(refused) => (Err(refused), Some(writing)),
        };
        if told.as_ref().ok().and_then(Told::done).is_none() {
            let _ = self.keys.drop_secret(&credential);
        }
        drop(writing);
        self.follow(told).await
    }

    /// The gateway's key trier, made the first time a key is tried.
    async fn trier(&self) -> Result<&Trier, Rejected> {
        let trusted = self.trusted.clone();
        let trier = match self.trier.get() {
            Some(trier) => trier,
            None => {
                let made = tokio::task::spawn_blocking(move || Trier::new(&trusted, TRY_CONNECT, TRY_WITHIN))
                    .await
                    .unwrap_or_else(|err| Err(err.to_string()));
                let _ = self.trier.set(made);
                self.trier.get().expect("set just now")
            }
        };
        trier.as_ref().map_err(|error| Rejected::Failed { error: format!("the key could not be tried: {error}") })
    }

    /// A key tried at an address, the way the gateway will use it: what the
    /// provider listed or answered, or why it was not taken.
    async fn try_key(&self, trial: &Trial) -> Result<pill_gateway::trial::Tried, Rejected> {
        let trier = self.trier().await?;
        trier.try_key(trial).await.map_err(|refused| {
            // The provider turning the key down is the key's fault; not
            // reaching it, or it not knowing the request, the address's.
            // One that lists no models wants one named, and one that takes
            // the request but not the model named says so of that model:
            // neither says anything against the key or the address.
            let field = match (refused.origin, refused.status) {
                _ if refused.wants_model() || refused.model => "models",
                (pill_gateway::error::Origin::Provider, Some(401 | 403 | 429)) => "key",
                _ => "address",
            };
            Rejected::KeyRefused {
                field: field.to_owned(),
                reason: format!("the key was not taken: {}", refused.reason),
                retry_later: refused.later,
            }
        })
    }

    /// An API provider's key tried at the base URL and in the wire it
    /// would be used with, with the model ids it serves.
    async fn try_api_key(&self, base: &str, wire: pill_proto::ApiWire, models: &std::collections::BTreeMap<String, String>, key: &str) -> Result<pill_gateway::trial::Tried, Rejected> {
        self.try_key(&api_trial(base, wire, models, key)).await
    }

    /// A command as it is, with its caller. It is checked, applied and
    /// committed before this returns.
    pub async fn apply(&self, envelope: Envelope) -> Result<Applied, Rejected> {
        // What is checked, kept or answered before the record is told, on
        // the heap in its own short-lived frame: a yes the hub finishes
        // takes this way in twice on one stack (`finish_held`), so only a
        // pointer of it stays here while `apply_now` runs (wiki
        // `engineering/hub-debug-stack-headroom`).
        match self.apply_first(envelope).await? {
            Applying::Answered(applied) => Ok(*applied),
            Applying::Onward(envelope) => self.apply_now(*envelope).await,
        }
    }

    /// `apply_first_unboxed`, on the heap.
    fn apply_first(&self, envelope: Envelope) -> OnHeap<'_, Result<Applying, Rejected>> {
        Box::pin(self.apply_first_unboxed(envelope))
    }

    /// What `apply` does before `apply_now`: a command refused, answered by
    /// the hub, or applied its own way here, or the envelope handed on as
    /// the record is to take it. Call only through `apply_first`.
    async fn apply_first_unboxed(&self, mut envelope: Envelope) -> Result<Applying, Rejected> {
        // What the hub records of its own doing is not offered here.
        if envelope.command.caller() == Caller::Hub || matches!(envelope.actor, Actor::Hub) {
            return Err(Rejected::HubOnly { command: envelope.command.name().to_owned() });
        }
        // The MCP servers the hub keeps are the member's alone, through
        // Integrations (`unify_clean`): anyone else's change or test is
        // refused here, as the record would, before a row or the key store
        // is read for it (`WayIn::settle_mcp_secrets`), so nothing of a
        // server or its secrets is told by how it is refused.
        if is_mcp_server_command(&envelope.command) && envelope.actor.member().is_none() {
            return Err(Rejected::MembersOnly { command: envelope.command.name().to_owned() });
        }
        // The desktop app updated, restarted into its update or held back from
        // it: asked of the app by the hub, never applied. The owner's own press
        // alone, so nobody else's is asked of him either: refused before
        // anything is looked at.
        if let Some(press) = crate::desktop_control::Press::of(&envelope.command) {
            return built_on_heap(|| self.desktop_press(press, &envelope.actor)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // Folder access is a thread's to ask for only where the app shows it
        // (`crate::tools::FOLDER_ACCESS_FEATURE`): the member's own is taken
        // whatever this hub says.
        if matches!((&envelope.actor, &envelope.command), (Actor::Thread { .. }, Command::WorkspaceSetFolderAccess(_) | Command::NodeSetFolderAccess(_) | Command::ProjectSetFolderAccess(_)))
            && !self.offers_feature(crate::tools::FOLDER_ACCESS_FEATURE)
        {
            return Err(Rejected::not_allowed("folder access settings are not on this hub yet"));
        }
        // The vault (VC-1): kept, granted and used by the hub, which holds
        // the key store; the owner's own commands refused to anyone else
        // before anything is read (`crate::vault`).
        // Both are built on the heap by a plain function, never in this
        // frame: an unoptimised build gives each future built here its own
        // slot in this frame (`future_sizes`).
        if crate::vault::is_vault_command(&envelope.command) {
            return self.vault_on_heap(envelope).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // That an answer came with the Vault password is the hub's own word,
        // given once it opened the vault (`crate::vault_unlock`), which
        // never comes in here.
        if crate::vault_unlock::claims_unlock(&envelope.command) {
            return Err(Rejected::not_allowed(pill_record::VAULT_PASSWORD_NEEDED));
        }
        // Nor is a plain yes one, by the lock `keys.db` holds: the record
        // may not have been told of it yet.
        self.plain_yes_checked(&envelope.command).await?;
        // A spend paid with a vaulted card names a kept card its asker
        // reaches (VC-1 M6), before the record raises it; so does a vault
        // item's unlock (VP-1), and a secret's lease an integration that
        // could take it.
        if matches!(envelope.command, Command::AskRaise(_) | Command::AskUpdate(_)) {
            self.spend_cards_checked(&mut envelope).await?;
        }
        // An owner's integration setup step a thread asked for
        // (`pill_proto::hub_runs_integration_setup`): the member's yes (or
        // his own typed call) is run by the hub as him, on the machine it
        // names, as his own screen's call by name is, and never written. A
        // thread's call is checked here first, then asked of him by the
        // record.
        if pill_proto::hub_runs_integration_setup(&envelope.command) {
            match &envelope.actor {
                Actor::Member { .. } => {
                    // A profile's secrets cleared, or a plugin removed: what
                    // it bounds of its data goes once it is done, as on
                    // every way such a step runs
                    // (`crate::integrations::unrecorded`).
                    crate::record::begin_call().await;
                    let step = built_on_heap(|| crate::integrations::run_setup_step(self, &envelope.actor, &envelope.command));
                    let done = step.await;
                    // As his own screen's step: its MCP server is worked
                    // out again (Bridge 1).
                    if done.is_ok() {
                        if let Some(mcp) = self.mcp.get() {
                            mcp.refresh_soon();
                        }
                    }
                    return done.map(|done| Applying::Answered(Box::new(done)));
                }
                Actor::Thread { thread } => {
                    let thread = thread.clone();
                    let checked = built_on_heap(|| crate::integrations::check_thread_setup_step(self, &thread, &mut envelope.command));
                    checked.await?;
                    // On the member's direct word (the record's own test,
                    // `Store::thread_direct_auth_for`, which still asks him
                    // for a secret he must enter), run now as him, as his
                    // yes would be.
                    if let Some(auth) = self.thread_direct_auth(&thread, &envelope.command).await {
                        let member = Actor::Member { member: auth.member.clone() };
                        // Run as him: the hub's own doing, begun first
                        // ([`crate::record::begin_call`]).
                        crate::record::begin_call().await;
                        let step = built_on_heap(|| crate::integrations::run_setup_step(self, &member, &envelope.command));
                        let done = step.await;
                        if done.is_ok() {
                            // Its `setting.changed` line in the record, as
                            // for any setting applied on his direct word.
                            let noted = Command::HubDirectedStep(pill_proto::command::DirectedStep { thread: thread.clone(), command: envelope.command.name().to_owned(), directed: auth });
                            let kept = built_on_heap(|| self.record.hub(format!("{}:directed", envelope.id), noted));
                            if let Err(err) = kept.await {
                                eprintln!("pill-hub: `{}` from thread {thread} ran on the member's direct word, but its line was not kept: {err:?}", envelope.command.name());
                            }
                            if let Some(mcp) = self.mcp.get() {
                                mcp.refresh_soon();
                            }
                        }
                        return done.map(|done| Applying::Answered(Box::new(done)));
                    }
                }
                _ => return Err(Rejected::MembersOnly { command: envelope.command.name().to_owned() }),
            }
        }
        // A provider's or a plugin's key is kept, and its program run, before
        // the record is told, and an MCP server's secrets kept: a member who is
        // no owner is refused first, in the record's own words
        // (`reduce::places`, `reduce::skills_mcp`).
        if let Some(does) = runs_for_the_owner(&envelope.command) {
            if built_on_heap(|| crate::registry::is_other_member(&self.record, &envelope.actor)).await.map_err(|error| Rejected::Failed { error })? {
                return Err(Rejected::not_allowed(format!("only the workspace's owner {does}")));
            }
        }
        // The name a secret is kept under is the hub's to fill in an answer,
        // never a caller's; a secret pasted (or a saved one named) for a
        // `secret` part goes to the key store first, a member's alone, and
        // never in a batch.
        if let Some(refused) = secret_answer_first(&mut envelope) {
            return Err(refused);
        }
        if matches!(&envelope.command, Command::AskAnswer(answer) if answer.value.carries_secret()) {
            crate::record::begin_call().await;
            return built_on_heap(|| self.keep_secret_answer(envelope)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // How a line's claim stands, polled by a thread: answered by the
        // hub, never an ask (TP-3 Review 1 P1-3).
        if let (Actor::Thread { thread }, Command::ChannelPairFinish(on)) = (&envelope.actor, &envelope.command) {
            let (thread, on) = (thread.clone(), on.clone());
            return built_on_heap(|| self.pair_finish_for_thread(&thread, &on)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // A channel's check, answered here, and a channel's required
        // fields, checked before any pasted secret is kept (out of line:
        // this frame is on every command's path, recursively).
        if matches!(envelope.command, Command::ChannelCheck(_) | Command::ChannelAdd(_) | Command::ChannelUpdate(_)) {
            // A channel's provider asked, a pasted secret kept: the hub's
            // own doing, begun first ([`crate::record::begin_call`]).
            crate::record::begin_call().await;
            if let Some(done) = self.channel_first(&mut envelope).await? {
                return Ok(Applying::Answered(Box::new(done)));
            }
        }
        // A profile's way in and values, checked against its integration's
        // manifest before they are kept (A3b-2 Review 2).
        if matches!(envelope.command, Command::IntegrationProfileAdd(_) | Command::IntegrationProfileUpdate(_)) {
            built_on_heap(|| self.check_profile_values(&envelope.actor, &envelope.command)).await?;
        }
        // A new profile whose way in signs in to anything starts unchecked,
        // whoever sent it: never said to be signed in (or used) until a check
        // of it passes (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`).
        if let Command::IntegrationProfileAdd(add) = &mut envelope.command {
            let integration = add.integration_id.trim().to_lowercase();
            let provider = add.provider.as_deref().map(str::trim).filter(|p| !p.is_empty());
            // By what a thread sees of the owner's plugins, for its own: the
            // ask it raises keeps this and it may read that, so one in test
            // is as an id nothing has. No such one takes a profile (it has no
            // connection), and the member's yes works it out again as him.
            let known = crate::remote_mcp_oauth::known_to(self, envelope.actor.thread());
            add.start_unchecked |= crate::integrations::starts_unchecked(&known, &integration, provider);
        }
        // Who says how an approved email or invite went: the thread that sent
        // it, where this hub sends none itself, or not through the draft's
        // own integration; whoever sent this, the hub's word alone.
        if let Command::OutwardRecord(record) = &mut envelope.command {
            use crate::integrations::outward_email_cal as outward;
            record.thread_settles_draft = match (&envelope.actor, &record.id) {
                _ if !self.offers_feature(outward::OUTWARD_EMAIL_CAL_DRAFTS_FEATURE) => true,
                (Actor::Thread { .. }, Some(action)) => built_on_heap(|| outward::thread_settles(&self.record, action)).await,
                _ => false,
            };
        }
        // A profile moved to another machine or way in, or a connection's
        // machine moved under the profiles that follow it: each whose way in
        // signs in is not checked yet once it is done, whoever sent it
        // (`reset_unchecked`, the hub's word alone).
        if matches!(envelope.command, Command::IntegrationProfileUpdate(_) | Command::IntegrationUpdate(_)) {
            built_on_heap(|| self.mark_moves_unchecked(&mut envelope.command)).await?;
        }
        // A profile given another slug: what it leaves on its machines under
        // the old one is noted, and wiped once it is renamed, as a removed
        // one's is. So is what a forge's leaves on the machine it is moved
        // off. Refused where that does not read. So is where a profile is
        // signed in whose sign-in the hub hands its machine, moved to another
        // one, renamed or given another way in. A Git account given a pasted
        // token is not read here: its token is kept first, below, which says
        // how it signs in from then on (`keep_pasted`).
        let (moving, renaming) = if crate::integrations::oauth_pkce::moving(&envelope.command).is_some() && !carries_pasted(&envelope.command) {
            built_on_heap(|| crate::integrations::oauth_pkce::leaving(self, &envelope.command)).await?
        } else {
            Default::default()
        };
        // A profile's values changed: where they name another hosted server
        // than the one it is signed in at, it is said to be signed out as
        // soon as they are kept, whatever else the same update changes.
        let fields_moved = match &envelope.command {
            Command::IntegrationProfileUpdate(update) if update.fields.is_some() || update.clear.contains(&pill_proto::IntegrationProfileField::Fields) => Some(update.profile.clone()),
            _ => None,
        };
        // The level of a profile the hub signs in changed, one at a time and
        // never as a sign-in of it is being kept. Lowered to a narrower one,
        // the sign-in it holds (a broader grant) is let go before the level
        // changes (refused where it cannot be, kept again where the change is
        // refused), its sessions with it, and the profile is told to sign in
        // again at the narrower one (Bridge 2). Never a broader token under
        // a narrower profile, never a refused change signing it out. A
        // thread's too: made at once on the member's direct word, it lets the
        // sign-in go as his own does; only asked of him, it touches nothing.
        // Moved or renamed by the same update, it is settled there as well.
        // Refused where the profile does not read.
        if let Command::IntegrationProfileUpdate(update) = &envelope.command {
            if update.capability_tier.is_some() {
                let narrowed = built_on_heap(|| crate::remote_mcp_oauth::narrowing(self, update.profile.clone())).await?;
                if let Some((profile, key)) = narrowed {
                    crate::record::begin_call().await;
                    return built_on_heap(|| crate::remote_mcp_oauth::narrow(self, envelope, profile, key, fields_moved, moving, renaming)).await.map(|done| Applying::Answered(Box::new(done)));
                }
            }
        }
        // Moved, its sign-in is let go and taken back from the machine it
        // left, never copied to the next; renamed, it is taken back from
        // under its old name.
        if !moving.is_empty() || fields_moved.is_some() || !renaming.is_empty() {
            return built_on_heap(|| crate::integrations::oauth_pkce::apply_move(self, envelope, fields_moved, moving, renaming)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // A profile removed, or a connection with its profiles.
        if matches!(envelope.command, Command::IntegrationProfileRemove(_) | Command::IntegrationDisconnect(_)) {
            return built_on_heap(|| self.remove_profiles(envelope)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // The skills the hub keeps: a thread's change is asked of the
        // member (a setting), but never from a thread held back from them,
        // however it sends it (`tools::kept_from_skills`). An MCP server's
        // change is no thread's at all: refused above, as the record would
        // (Integrations manages them).
        if let Actor::Thread { thread } = &envelope.actor {
            if crate::tools::SKILLS_TOOLS.contains(&crate::tools::tool_name(envelope.command.name()).as_str()) {
                built_on_heap(|| self.skills_thread_check(thread.clone())).await?;
            }
        }
        // The composer's snippets are a thread's only where the hub offers
        // them (C12), however it sends the command.
        if matches!(envelope.actor, Actor::Thread { .. }) && matches!(envelope.command, Command::SnippetSave(_) | Command::SnippetRemove(_)) && !self.offers_feature(pill_proto::composer::SYNCED_SNIPPETS_FEATURE) {
            return Err(Rejected::not_allowed(crate::tools::SNIPPETS_NOT_OFFERED));
        }
        // A Mac's Spotlight exclusions, the same: with no page for them, the
        // member would be asked to turn on what he could not turn off.
        if matches!(envelope.actor, Actor::Thread { .. }) && matches!(envelope.command, Command::NodeSpotlightConfigure(_) | Command::NodeSpotlightRefresh(_)) && !self.offers_feature(pill_proto::spotlight::SPOTLIGHT_UI_FEATURE) {
            return Err(Rejected::not_allowed(crate::tools::SPOTLIGHT_NOT_OFFERED));
        }
        // Read aloud as the hub serves it, the same: the member would be
        // asked about what neither the hub nor any page does yet.
        if matches!(envelope.actor, Actor::Thread { .. })
            && matches!(envelope.command, Command::TtsSetConfig(_) | Command::TtsLocalModelDownload(_) | Command::TtsLocalModelRemove(_))
            && !self.offers_feature(pill_proto::tts::HUB_TTS_FEATURE)
        {
            return Err(Rejected::not_allowed(crate::tools::TTS_NOT_OFFERED));
        }
        // A thread's working asset where renders are not offered, however it
        // registers it (its tool's schema leaves `role` out, but still reads
        // it), as `deliverable_commit` refuses it before any bytes are kept.
        if let (Actor::Thread { .. }, Command::DeliverableRegister(register)) = (&envelope.actor, &envelope.command) {
            if register.role == Some(pill_proto::DeliverableRole::WorkingAsset) && !self.offers_feature(crate::integrations::media_render::FEATURE) {
                return Err(Rejected::not_allowed(crate::integrations::media_render::WORKING_ASSET_NOT_OFFERED));
            }
        }
        // An MCP server tried on its host node by the hub, and what it
        // found kept: a caller's own finding is refused.
        if matches!(envelope.command, Command::McpServerTest(_)) {
            crate::record::begin_call().await;
            return built_on_heap(|| self.mcp_server_test(envelope)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // An in-flight consult cancelled: the hub's own, never applied.
        if let Command::ConsultCancel(cancel) = &envelope.command {
            let cancel = cancel.clone();
            crate::record::begin_call().await;
            return built_on_heap(|| self.consult_cancel(&envelope.actor, cancel)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // A running consult paused (a client's Pause on its card): the
        // hub's own, never applied, and never a cancel.
        if let Command::ConsultPause(pause) = &envelope.command {
            let pause = pause.clone();
            crate::record::begin_call().await;
            return built_on_heap(|| self.consult_pause(&envelope.actor, pause)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // An account added with its key from a client's line (Settings,
        // Accounts): the key is tried and kept, never the record's. Taken out
        // here, so the add it applies comes back without one.
        if let Command::AccountAdd(add) = &mut envelope.command {
            if let Some(key) = add.key.take() {
                return self.add_with_key_on_heap(envelope, key.into_inner()).await.map(|done| Applying::Answered(Box::new(done)));
            }
        }
        // A provider's or pill-router's key named by a kept secret
        // (`secret_ref`, TP-3): from a thread, one it reaches, its value
        // never given; from the member (his own, or his yes to a thread's
        // ask sent again as him), read from the key store as if pasted.
        built_on_heap(|| self.key_by_ref(&mut envelope)).await?;
        // An API provider is added with its key, pasted: the hub names the
        // secret it keeps it under. One with no key is refused, and a change
        // never names a secret itself: only a key pasted with it is kept.
        // A thread's names its key by a kept secret, or asks the member to
        // paste it (`record::reduce::setting::by_thread`): the record asks
        // him, and his yes comes back here as him, with the key.
        if let Command::ApiProviderAdd(add) = &mut envelope.command {
            let threads = matches!(envelope.actor, Actor::Thread { .. });
            if !threads && add.key.as_ref().is_none_or(|k| k.0.trim().is_empty()) {
                return Err(Rejected::invalid("paste the provider's API key: the hub keeps it, never the record"));
            }
            add.credential.clear();
        }
        if let Command::ApiProviderUpdate(update) = &mut envelope.command {
            update.credential = None;
        }
        // pill-router's key, pasted: kept by the hub under its own name
        // (`pill-router:key`), never the record's, which is told only
        // whether there is one.
        if matches!(envelope.command, Command::PillRouterConnect(_) | Command::PillRouterUpdate(_)) {
            return built_on_heap(|| self.pill_router_keyed(envelope)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // Dictation's provider: its key to the key store first (on the
        // heap, as the other rare commands here are: `future_sizes`).
        if matches!(envelope.command, Command::DictationSetTranscription(_)) {
            return built_on_heap(|| self.dictation(envelope)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // Read aloud's provider, the same.
        if matches!(envelope.command, Command::TtsSetConfig(_)) {
            return built_on_heap(|| self.tts(envelope)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        // A channel's secrets, a Git token or a sandbox provider's key
        // pasted in Settings: kept by the hub, never the record's.
        if carries_pasted(&envelope.command) {
            if !matches!(envelope.actor, Actor::Member { .. }) {
                return Err(Rejected::MembersOnly { command: envelope.command.name().to_owned() });
            }
            // A Git account's may move its profile off a machine.
            if matches!(envelope.command, Command::GitAccountUpdate(_)) {
                return built_on_heap(|| crate::integrations::oauth_pkce::keep_and_move(self, envelope)).await.map(|done| Applying::Answered(Box::new(done)));
            }
            return built_on_heap(|| self.keep_pasted(envelope)).await.map(|done| Applying::Answered(Box::new(done)));
        }
        Ok(Applying::Onward(Box::new(envelope)))
    }

    /// `fleet.desktop_restart`: the desktop app that runs this hub quits into
    /// the update it has ready and opens again, the hub with it.
    /// `fleet.desktop_update`: it downloads the one it found first, and goes in
    /// by itself half a minute after; `fleet.desktop_cancel_restart`: it does
    /// not. The workspace's owner alone: a thread's would end the turn it is
    /// sent from, and every other on the machine.
    async fn desktop_press(&self, press: crate::desktop_control::Press, actor: &Actor) -> Result<Applied, Rejected> {
        use crate::desktop_control::Refused;
        if !matches!(actor, Actor::Member { .. }) {
            return Err(Rejected::MembersOnly { command: press.command().to_owned() });
        }
        if crate::registry::is_other_member(&self.record, actor).await.map_err(|error| Rejected::Failed { error })? {
            return Err(Rejected::not_allowed("only the workspace's owner updates or restarts the desktop app"));
        }
        let Some(fleet) = self.places.fleet.get() else { return Err(Rejected::invalid(press.not_desktop())) };
        match fleet.desktop.press(press).await {
            Ok(version) => {
                eprintln!("pill-hub: the owner {} ({version})", press.said());
                Ok(Applied { revision: self.record.revision(), events: Vec::new(), output: pill_proto::Output::Done, replayed: false })
            }
            Err(Refused::No(why)) => Err(Rejected::invalid(why)),
            Err(Refused::Failed(why)) => Err(Rejected::Failed { error: why }),
        }
    }

    /// A profile removed, or a connection with its profiles: once kept, each
    /// one's sign-in is let go and revoked, and its secrets and folder wiped
    /// off its machine (best effort), so a profile of the same slug added
    /// later starts clean. Refused, with nothing changed, where the sign-ins
    /// it would leave do not read: they would be left in the key store with
    /// nobody told of them. So it is where what Pill keeps of its data does
    /// not ([`crate::retention::scope_of`]): it would be kept for good, or a
    /// sibling's purged with it.
    ///
    /// Made in a task of its own ([`WayIn::removed`]): it runs to its end
    /// though its caller goes meanwhile (its line closed), so nothing a
    /// removal leaves is forgotten. A caller gone before that has changed
    /// nothing.
    async fn remove_profiles(&self, envelope: Envelope) -> Result<Applied, Rejected> {
        let Some(way) = self.me.get().and_then(std::sync::Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
        let command = envelope.command.clone();
        let used = self.files().map(|files| files.used_places()).unwrap_or_default();
        #[cfg(test)]
        crate::remote_mcp_oauth::tests::at_once(self, crate::remote_mcp_oauth::tests::Seam::Removing);
        // All of it in one snapshot.
        let read = self.record.read(move |store| {
            let sign_ins = crate::remote_mcp_oauth::sign_in_keys(store, &command)?;
            // Not read (another machine's row, say), each place is found to
            // be wiped as it is next used: no reason to keep the profile.
            let targets = crate::integrations::wipe_targets(store, &command, &used).unwrap_or_else(|err| {
                eprintln!("pill-hub: what a removed profile leaves on machines could not be read: {err}");
                Vec::new()
            });
            Ok((targets, sign_ins, crate::retention::scope_of(store, &command)?.map(Box::new)))
        });
        let read = read.await;
        #[cfg(test)]
        crate::remote_mcp_oauth::tests::at_once(self, crate::remote_mcp_oauth::tests::Seam::Removing);
        let (targets, sign_ins, scope) = read.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        // Each wipe's turn taken before the record says it is gone: a
        // profile added since under its slug waits for it on its machine.
        // Let go of with nothing changed where the removal is not made.
        let reserved = if targets.is_empty() { Vec::new() } else { crate::integrations::reserve_wipes(self, targets).await };
        let removed = tokio::spawn(built_on_heap(|| way.removed(envelope, sign_ins, scope, reserved)));
        removed.await.unwrap_or_else(|err| Err(Rejected::Failed { error: format!("the removal was cut short: {err}") }))
    }

    /// What [`WayIn::remove_profiles`] does once it read what the removal
    /// leaves: the removal made, then `sign_ins` let go, what is kept of
    /// `scope`'s data purged and `reserved` wiped. Run to its end, never
    /// dropped on the way.
    async fn removed(self: Arc<Self>, envelope: Envelope, sign_ins: Vec<String>, scope: Option<Box<crate::retention::Scope>>, reserved: Vec<crate::integrations::ReservedWipe>) -> Result<Applied, Rejected> {
        let applied = self.apply_now(envelope).await?;
        #[cfg(test)]
        crate::remote_mcp_oauth::tests::made(&self).await;
        if !matches!(applied.output, pill_proto::Output::Done) {
            return Ok(applied);
        }
        if !sign_ins.is_empty() {
            // Exactly what was let go here is revoked at its vendor: one a
            // refused lowering keeps again meanwhile is let go by this, or
            // by that lowering after it.
            crate::remote_mcp_oauth::let_go_removed(&self, &sign_ins);
        }
        // Only what this command removed now (not a replay, nor one skipped
        // as nothing to do) from here on.
        if applied.replayed {
            return Ok(applied);
        }
        // What Pill keeps of a retention-bound integration's data goes
        // with it (its own task, including synced cloud document copies);
        // a cloud provider integration not bound by retention still lets
        // go of its synced copies once disconnected.
        if let Some(scope) = scope {
            let retention_entry = crate::retention::bound_entry(&self, &scope.integration_id).filter(|e| e.manifest.retention.as_ref().is_some_and(|p| p.purge_on_disconnect));
            if let Some(entry) = retention_entry {
                crate::retention::on_disconnect(&self, *scope, entry);
            } else if crate::deliverable_providers::provider_of_integration(&scope.integration_id).is_some() {
                let way = self.clone();
                let integration = scope.integration_id;
                let include_bare = scope.profile.is_none() || scope.include_bare;
                let profile = scope.profile.map(|p| p.id.to_string());
                tokio::spawn(async move {
                    match way.deliverable_providers().purge_for_integration(&way, &integration, profile.as_deref(), include_bare).await {
                        Ok(report) if report.deliverables > 0 => eprintln!("pill-hub: let go of {} cloud document copies ({} kept files) synced with {integration}", report.deliverables, report.snapshots),
                        Ok(_) => {}
                        Err(err) => eprintln!("pill-hub: the copies synced with {integration} could not be let go: {err}"),
                    }
                });
            }
        }
        // In a task of its own: a machine slow or away never holds up the
        // device's ordered lane.
        crate::integrations::spawn_reserved_wipes(&self, reserved);
        Ok(applied)
    }

    /// The provider and values an `integration.profile_add` or
    /// `integration.profile_update` would keep, checked against the
    /// profile's manifest ([`crate::integrations::check_profile_values`]):
    /// an update's as they would be once applied, what it clears cleared
    /// and what it leaves kept, and never another account's over what a
    /// profile's folder holds ([`crate::integrations::seeded_profile_update_ok`]).
    /// An update that touches neither is left to the record. A thread's new
    /// profile of a plugin still in test is left to it too, as one of an
    /// integration that is not there is.
    async fn check_profile_values(&self, actor: &Actor, command: &Command) -> Result<(), Rejected> {
        use pill_proto::IntegrationProfileField;
        // The owner's own setup: the built-ins and every plugin of the
        // owner's, in test or approved; for a thread, those approved alone.
        let known = crate::remote_mcp_oauth::known_to(self, actor.thread());
        // The way in this command moves the profile to, where it names one.
        let (integration, provider, fields, chosen) = match command {
            Command::IntegrationProfileAdd(add) => (add.integration_id.trim().to_lowercase(), add.provider.clone(), add.fields.clone(), add.provider.is_some()),
            Command::IntegrationProfileUpdate(update) => {
                let clears = |field: IntegrationProfileField| update.clear.contains(&field);
                if update.provider.is_none() && update.fields.is_none() && !clears(IntegrationProfileField::Provider) && !clears(IntegrationProfileField::Fields) {
                    return Ok(());
                }
                let id = update.profile.clone();
                let Some(row) = self.record.read(move |store| store.find::<pill_proto::IntegrationProfileRow>(id.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })? else {
                    // No such profile: the record says so.
                    return Ok(());
                };
                let chosen = update.provider.is_some() && update.provider != row.provider;
                let provider = if clears(IntegrationProfileField::Provider) { None } else { update.provider.clone().or_else(|| row.provider.clone()) };
                let fields = if clears(IntegrationProfileField::Fields) { std::collections::BTreeMap::new() } else { update.fields.clone().unwrap_or_else(|| row.fields.clone()) };
                if let Some(entry) = known.get(&row.integration_id) {
                    crate::integrations::seeded_profile_update_ok(entry, &row, provider.as_deref(), &fields).map_err(Rejected::invalid)?;
                }
                (row.integration_id, provider, fields, chosen)
            }
            _ => return Ok(()),
        };
        let provider = provider.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
        if let Some(entry) = known.get(&integration).filter(|_| chosen) {
            crate::integrations::way_offered(self.offers_feature(crate::integrations::IN_APP_LOGIN), entry, provider.as_deref()).map_err(Rejected::invalid)?;
        }
        crate::integrations::check_profile_values(&known, &integration, provider.as_deref(), &fields).map_err(Rejected::invalid)
    }

    /// Which profiles a move makes not checked yet, said on the command
    /// for the record (`reset_unchecked`), whatever the caller sent: a
    /// profile moved to another machine or way in (or its own machine or
    /// way cleared) where its way in, as it is once moved, signs in to
    /// anything ([`crate::integrations::moved_unchecked`]: a hosted
    /// server's machine moves nothing of its sign-in); one given another
    /// slug alone, whose machine keeps its sign-in under the old one, which is
    /// wiped ([`crate::integrations::signed_in_by_slug`]); and, for a
    /// connection's machine moved or cleared, each of its profiles that
    /// follows it (no machine of its own) and signs in there. And a forge's
    /// profile whose server may change (its `host`, values or Git settings):
    /// what its last check passed at is not where its token would go. The record
    /// holds it to what moved: a field given as it was moves nothing. Refused
    /// where one of those rows does not read, never for another integration's.
    async fn mark_moves_unchecked(&self, command: &mut Command) -> Result<(), Rejected> {
        use pill_proto::{IntegrationConnectionField, IntegrationConnectionRow, IntegrationProfileField, IntegrationProfileRow};
        let failed = |err: crate::record::RecordError| Rejected::Failed { error: err.to_string() };
        match command {
            Command::IntegrationProfileUpdate(update) => {
                update.reset_unchecked = false;
                let cleared = update.clear.contains(&IntegrationProfileField::Provider);
                let to_connections = update.clear.contains(&IntegrationProfileField::Node);
                let slug = update.slug.as_deref().and_then(|slug| pill_proto::profile_slug_check(slug).ok());
                let moves = update.node.is_some() || to_connections || update.provider.is_some() || cleared;
                let names_server = |field: &IntegrationProfileField| matches!(field, IntegrationProfileField::Host | IntegrationProfileField::Fields | IntegrationProfileField::Git);
                let serves = update.host.is_some() || update.fields.is_some() || update.git.is_some() || update.clear.iter().any(names_server);
                if !moves && !serves && slug.is_none() {
                    return Ok(());
                }
                let id = update.profile.clone();
                let Some(row) = self.record.read_fast(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.map_err(failed)? else {
                    // No such profile: the record says so.
                    return Ok(());
                };
                let served = serves && !row.forge_servers().is_empty();
                let renamed = slug.is_some_and(|slug| slug != row.slug);
                let same_machine = !to_connections && update.node.as_ref().is_none_or(|node| row.node_id.as_ref() == Some(node));
                let trimmed = |p: Option<String>| p.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
                let was = trimmed(row.provider.clone());
                let provider = trimmed(if cleared { None } else { update.provider.clone().or(row.provider) });
                let (known, integration) = (self.custom_plugins.for_owner(), row.integration_id.to_lowercase());
                // Renamed alone, whatever else is given as it was: only where
                // its sign-in goes by its slug, as a check of it is held to.
                update.reset_unchecked = if renamed && same_machine && provider == was {
                    known.get(&integration).is_some_and(|entry| crate::integrations::signed_in_by_slug(entry, provider.as_deref()))
                } else {
                    (moves || served) && crate::integrations::moved_unchecked(&known, &integration, provider.as_deref(), provider != was)
                };
            }
            Command::IntegrationUpdate(update) => {
                update.reset_unchecked = Vec::new();
                if update.default_node.is_none() && !update.clear.contains(&IntegrationConnectionField::DefaultNode) {
                    return Ok(());
                }
                let id = update.connection.clone();
                let found = self
                    .record
                    .read(move |store| {
                        let Some(connection) = store.find::<IntegrationConnectionRow>(id.as_str())? else { return Ok(None) };
                        let following: Vec<IntegrationProfileRow> = store.integration_profiles_of(&connection.integration_id)?.into_iter().filter(|p| p.node_id.is_none()).collect();
                        Ok(Some((connection.integration_id, following)))
                    })
                    .await
                    .map_err(failed)?;
                let Some((integration, following)) = found else { return Ok(()) };
                let catalog = self.custom_plugins.for_owner();
                let integration = integration.to_lowercase();
                update.reset_unchecked = following
                    .into_iter()
                    .filter(|p| crate::integrations::moved_unchecked(&catalog, &integration, p.provider.as_deref().map(str::trim).filter(|p| !p.is_empty()), false))
                    .map(|p| p.id)
                    .collect();
            }
            _ => {}
        }
        Ok(())
    }

    /// A command with secrets pasted in it: each is kept in the key store
    /// under a name the hub picks, which the command then names in its
    /// place. Refused, every secret kept for it is let go again, and one it
    /// was put over is kept as it was. What a Git account's profile leaves on
    /// the machine it moves off is read once its token names its new sign-in,
    /// and settled once that is made (`follow_and_settle`): call it for one
    /// only through [`crate::integrations::oauth_pkce::keep_and_move`].
    pub(crate) async fn keep_pasted(&self, mut envelope: Envelope) -> Result<Applied, Rejected> {
        // A key tried or kept: the hub's own doing, begun first
        // ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        let mut kept: Vec<(String, Before)> = Vec::new();
        let provider = match &envelope.command {
            Command::ApiProviderAdd(add) => Some(add.name.trim().to_owned()),
            Command::ApiProviderUpdate(update) => Some(update.name.trim().to_owned()),
            _ => None,
        };
        // An MCP server's command told again (an id the record took
        // already: its answer was lost) keeps nothing: the record answers
        // with its first result, and a value pasted again never writes over
        // one kept since (a rotation after it). A new server told again is
        // given the id the record made it with the first time, so its
        // secrets are named as they were then.
        let again = if matches!(envelope.command, Command::McpServerAdd(_) | Command::McpServerUpdate(_)) {
            let id = envelope.id.to_string();
            let first = self.record.read(move |store| store.recorded_output(&id)).await.map_err(failed)?;
            if let (Command::McpServerAdd(add), Some(pill_proto::Output::Created { row })) = (&mut envelope.command, &first) {
                if add.id.is_none() && row.kind == pill_proto::RowKind::McpServer {
                    add.id = row.id.parse().ok();
                }
            }
            first.is_some()
        } else {
            false
        };
        let mut writing = None;
        let taken = built_on_heap(|| self.take_pasted(again, &mut envelope.command, &mut kept, &mut writing)).await;
        let left = match taken {
            Ok(()) => built_on_heap(|| crate::integrations::oauth_pkce::leaving(self, &envelope.command)).await,
            Err(refused) => Err(refused),
        };
        let (told, writing, left) = match left {
            Ok(left) => {
                let (told, writing) = self.tell_record(envelope, writing).await;
                (told, writing, left)
            }
            Err(refused) => (Err(refused), writing, Default::default()),
        };
        // Put back before anything follows, or let go of: the secrets are the
        // record's by then, whatever comes of that.
        if told.as_ref().ok().and_then(Told::done).is_none() {
            self.put_back_all(kept, writing).await;
        } else {
            drop(writing);
        }
        let applied = built_on_heap(|| self.follow_and_settle(told, left)).await;
        if applied.is_err() {
            if let Some(provider) = provider {
                self.lock(&self.verified).remove(&provider);
            }
        }
        applied
    }

    /// [`WayIn::follow`], then what the command left on the machines its
    /// profiles moved off settled and wiped, as a move of their own is
    /// ([`crate::integrations::oauth_pkce::apply_move`]).
    async fn follow_and_settle(&self, told: Result<Told, Rejected>, (moving, renaming): crate::integrations::oauth_pkce::Leaving) -> Result<Applied, Rejected> {
        let applied = self.follow(told).await?;
        if !moving.is_empty() || !renaming.is_empty() {
            crate::integrations::oauth_pkce::settle_changed(self, &applied, None, moving, renaming).await;
        }
        Ok(applied)
    }

    /// The command a member's yes to a thread's key setup sends again
    /// (TP-3 Review 1 P1-2): a key named by the ask's own `secret` part is
    /// the one its answer kept (`kept`: the key the member pasted, staged
    /// by the hub, or a secret he picked as saved), never a name made up
    /// front; a part answered with no kept secret (in words) is refused.
    /// Any key that is not the ask's own staged one must still be one the
    /// asking thread reaches now, as it had to be when it asked. Other
    /// commands are as they are.
    async fn key_for_finish(&self, ask: &pill_proto::Ask, mut inner: Command, recorded: bool) -> Result<Command, String> {
        // An account's key, a decisions provider's, or a sandbox provider's
        // or sandbox plugin's, named by the thread (`thread_names_key`):
        // still one it reaches, as it had to be when it asked. A key
        // account's own key the member gave in the ask (a `private` part, kept
        // under `account:` and the account's own name) is his, not the thread's:
        // his yes checks it as his own. Taken by the record already (the hub
        // stopped after it), it is not weighed again: the record answers with
        // its first result. Left as sent.
        let private = ask.parts.iter().any(|part| matches!(part.spec, pill_proto::PartSpec::Private { .. }));
        let named = match &inner {
            _ if recorded => None,
            Command::AccountAdd(a) if private && a.credential.trim() == format!("{ACCOUNT_CREDENTIAL_PREFIX}{}", a.name.trim()) => None,
            other => thread_names_key(other).map(str::to_owned),
        };
        if let Some(name) = named {
            let Some(thread) = ask.thread.as_ref() else { return Err("the key named is no longer one the thread that asked reaches".to_owned()) };
            if !self.thread_reaches_kept(thread, &name).await.map_err(|why| plain_reason(&why))? {
                return Err("the key named is no longer one the thread that asked reaches".to_owned());
            }
            return Ok(inner);
        }
        let secret_ref = match &mut inner {
            Command::ApiProviderAdd(a) => &mut a.secret_ref,
            Command::ApiProviderUpdate(a) => &mut a.secret_ref,
            Command::PillRouterConnect(a) => &mut a.secret_ref,
            Command::PillRouterUpdate(a) => &mut a.secret_ref,
            _ => return Ok(inner),
        };
        let Some(named) = secret_ref.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned) else { return Ok(inner) };
        let part = ask.parts.iter().find(|part| matches!(&part.spec, pill_proto::PartSpec::Secret { name, .. } if name.trim() == named));
        let key = match part {
            Some(part) => match part.answer.as_ref().map(|given| &given.value) {
                Some(pill_proto::AnswerValue::Given { kept: Some(kept), .. }) if !kept.trim().is_empty() => kept.trim().to_owned(),
                _ => return Err("no key was kept in the ask: it was answered in words, so paste the key or pick a saved one".to_owned()),
            },
            None => named.clone(),
        };
        let own_staged = part.is_some() && key == named && key_staging_reserved(&key);
        if !own_staged {
            let Some(thread) = ask.thread.as_ref() else { return Err("the key named is no longer one the thread that asked reaches".to_owned()) };
            if !self.thread_reaches_kept(thread, &key).await.map_err(|why| plain_reason(&why))? {
                return Err("the key named is no longer one the thread that asked reaches".to_owned());
            }
        }
        *secret_ref = Some(key);
        Ok(inner)
    }

    /// Lets go of every provider key staged for a thread's ask that is done
    /// with ([`still_wants_staged_key`]), or whose ask is gone: said no to,
    /// finished, refused, withdrawn. Read from the key store's names alone,
    /// so nothing is read when none is staged.
    pub(crate) async fn sweep_key_staging(&self) {
        sweep_key_staging_in(&self.record, &self.keys).await;
    }

    /// [`WayIn::sweep_key_staging`] for these asks alone: each read by its
    /// key (`read_fast`), never behind the shared queue's long reads, and
    /// the keys it staged let go once it is done with them. Nothing is read
    /// when no key is staged. Only a key the ask's own change names is let
    /// go here ([`staged_key_names`]): a part's name alone may be another
    /// ask's live key. One whose change names it no more, or whose ask is
    /// gone altogether, is let go by the full sweep, which reads every ask,
    /// at the hub's start and periodically ([`KEY_STAGING_SWEEP_EVERY`])
    /// (TP-3 Review 2 P2-B).
    pub(crate) async fn sweep_key_staging_of(&self, asks: Vec<pill_proto::AskId>) {
        let staged: std::collections::HashSet<String> = self.keys.secret_names().into_iter().map(|(name, _)| name).filter(|name| key_staging_reserved(name)).collect();
        if staged.is_empty() || asks.is_empty() {
            return;
        }
        let read = self
            .record
            .read_fast(move |store| {
                let mut done = Vec::new();
                for ask in &asks {
                    if let Some(row) = store.find::<pill_proto::Ask>(ask.as_str())? {
                        if !still_wants_staged_key(&row) {
                            done.extend(staged_key_names(&row));
                        }
                    }
                }
                Ok(done)
            })
            .await;
        let Ok(done) = read else { return };
        for name in done.into_iter().filter(|name| staged.contains(name)) {
            if let Err(err) = self.keys.drop_secret(&name) {
                eprintln!("pill-hub: a provider key staged for an ask that is done was not let go ({name}): {err}");
            }
        }
    }

    /// An answer taken back that opens a key setup's change again (a no,
    /// or words, undone) after its staged key was let go: the paste that
    /// named that key is taken back too, as whoever took the other back, so
    /// the member pastes the key again rather than his yes failing on a key
    /// no longer kept and the ask sticking (TP-3 Review 2 P2-A).
    async fn restage_dropped_key(&self, id: &str, actor: &Actor, ask: &pill_proto::AskId) {
        let of = ask.clone();
        let Ok(Some(row)) = self.record.read_fast(move |store| store.find::<pill_proto::Ask>(of.as_str())).await else { return };
        if !still_wants_staged_key(&row) {
            return;
        }
        let names = staged_key_names(&row);
        if names.is_empty() {
            return;
        }
        let kept: std::collections::HashSet<String> = self.keys.secret_names().into_iter().map(|(name, _)| name).collect();
        for part in &row.parts {
            let pill_proto::PartSpec::Secret { name, .. } = &part.spec else { continue };
            let name = name.trim();
            if !names.iter().any(|staged| staged == name) || kept.contains(name) {
                continue;
            }
            let pasted = part.answer.as_ref().is_some_and(|given| matches!(&given.value, pill_proto::AnswerValue::Given { kept: Some(kept), .. } if kept.trim() == name));
            if !pasted {
                continue;
            }
            let back = Command::AskTakeBack(pill_proto::command::AskTakeBack { ask: row.id.clone(), part: part.id.clone() });
            let envelope = Envelope::new(format!("{id}:restage:{}", part.id), actor.clone(), back);
            if let Err(why) = self.record.apply(envelope).await {
                eprintln!("pill-hub: a key setup's paste whose key was let go was not asked again ({}): {}", row.id, plain_reason(&why));
            }
        }
    }

    /// `channel.pair_finish` from a thread (TP-3 Review 1 P1-3): how a
    /// line's claim stands, a poll the member already said yes to the start
    /// of, answered by the hub with no ask. Only a thread the record knows,
    /// never a contact's conversation, on a channel its reach covers; any
    /// other is refused in one set of words, so none tells a channel apart.
    async fn pair_finish_for_thread(&self, thread: &ThreadId, on: &pill_proto::command::OnChannel) -> Result<Applied, Rejected> {
        // Each poll can hold a task for about 20 s: a thread polls a few
        // times a minute at most (TP-3 Review 2).
        if !thread_pair_poll_allowed(thread) {
            return Err(Rejected::conflict(format!("at most {THREAD_PAIR_POLLS_PER_MINUTE} claim polls a minute from one thread: wait, then poll again")));
        }
        let (of, channel) = (thread.clone(), on.channel.trim().to_owned());
        let reached = self
            .record
            .read(move |store| {
                let Some(row) = store.find::<pill_proto::Thread>(of.as_str())? else { return Ok(false) };
                if row.contact_conversation() {
                    return Ok(false);
                }
                let Some(line) = store.find::<pill_proto::Channel>(&channel)? else { return Ok(false) };
                Ok(crate::reach::reaching(store, &row)?.covers(&line.reach))
            })
            .await
            .map_err(failed)?;
        if !reached {
            return Err(Rejected::invalid(format!("there is no channel {} this thread reaches", on.channel.trim())));
        }
        let applied = Applied { revision: self.record.revision(), events: Vec::new(), output: pill_proto::Output::Done, replayed: false };
        crate::record::begin_call().await;
        Box::pin(self.pair_finish(on.channel.trim(), applied)).await
    }

    /// The channels a thread's reach covers, by name: what its
    /// `channel.check` is told of (TP-3 Review 1 P2-5).
    async fn channels_reached(&self, thread: &ThreadId) -> Result<std::collections::HashSet<String>, Rejected> {
        let of = thread.clone();
        self.record
            .read(move |store| {
                let Some(row) = store.find::<pill_proto::Thread>(of.as_str())? else { return Ok(std::collections::HashSet::new()) };
                let reaching = crate::reach::reaching(store, &row)?;
                Ok(store.all::<pill_proto::Channel>()?.into_iter().filter(|line| reaching.covers(&line.reach)).map(|line| line.name).collect())
            })
            .await
            .map_err(failed)
    }

    /// A key named by a kept secret (`secret_ref`) on `api_provider.add`
    /// or `.update`, or `pill_router.connect` or `.update` (TP-3). A
    /// thread never gives a key's value: one it sends is refused, and the
    /// secret it names must be one it reaches ([`WayIn::thread_reaches_kept`]),
    /// never one the hub keeps for itself; nothing is read of its value. The
    /// member's (his own call, or his yes to a thread's ask, sent again as
    /// him by `finish_approved`) is given the kept value as if he had pasted
    /// it, so it is tried and kept as a pasted one is. A name and a pasted
    /// key do not go together.
    async fn key_by_ref(&self, envelope: &mut Envelope) -> Result<(), Rejected> {
        let threads = match &envelope.actor {
            Actor::Thread { thread } => Some(thread.clone()),
            _ => None,
        };
        let (key, secret_ref, moves) = match &mut envelope.command {
            Command::ApiProviderAdd(a) => (&mut a.key, &mut a.secret_ref, false),
            Command::ApiProviderUpdate(a) => (&mut a.key, &mut a.secret_ref, a.base_url.is_some() || a.wire.is_some()),
            Command::PillRouterConnect(a) => (&mut a.key, &mut a.secret_ref, false),
            Command::PillRouterUpdate(a) => (&mut a.key, &mut a.secret_ref, false),
            _ => return Ok(()),
        };
        if threads.is_some() && key.is_some() {
            return Err(Rejected::invalid(KEY_BY_REF_ONLY));
        }
        let named = secret_ref.as_deref().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
        *secret_ref = named.clone();
        // A provider moved to another address or wire by a thread names the
        // key it is to use there: the key kept is never sent where it was
        // not given for, as pill-router's is not (Review 1 P2-1).
        if threads.is_some() && moves && named.is_none() {
            return Err(Rejected::invalid("name the key for the provider's new address or wire (`secret_ref`): the key kept is never sent where it was not given for"));
        }
        let Some(name) = named else { return Ok(()) };
        if key.as_ref().is_some_and(|k| !k.0.trim().is_empty()) {
            return Err(Rejected::invalid("a pasted key and `secret_ref` do not go together"));
        }
        if let Command::PillRouterUpdate(update) = &envelope.command {
            if update.clear_key {
                return Err(Rejected::invalid("`secret_ref` and `clear_key` do not go together"));
            }
        }
        match threads {
            // A thread never reads a key: whether it reaches the one it
            // names is all that is checked, in the same words whatever the
            // reason. Its value is read on the member's yes alone.
            Some(thread) => {
                if !self.thread_reaches_kept(&thread, &name).await? {
                    return Err(Rejected::invalid(KEY_REF_UNKNOWN));
                }
            }
            // The member's own, or his yes to a thread's ask sent again as
            // him (`finish_held` read the name from what the ask kept, and
            // checked it against the asking thread first): any secret he
            // keeps but the hub's own, save a key staged for such an ask.
            None => {
                let known = pill_proto::ask::secret_name_ok(&name) && (key_staging_reserved(&name) || !self.hub_keeps(&name)?);
                let value = known.then(|| self.keys.secret(&name)).flatten().map(|(value, _)| value).filter(|value| !value.trim().is_empty());
                if value.is_none() && self.keys.vault_sealed(&name) {
                    return Err(Rejected::invalid(format!("`{name}` is locked by the Vault password: paste the key instead")));
                }
                let Some(value) = value else {
                    return Err(Rejected::invalid(format!("no secret `{name}` is kept for a key (the hub's own are never named): paste the key, or keep it first")));
                };
                let key = match &mut envelope.command {
                    Command::ApiProviderAdd(a) => &mut a.key,
                    Command::ApiProviderUpdate(a) => &mut a.key,
                    Command::PillRouterConnect(a) => &mut a.key,
                    Command::PillRouterUpdate(a) => &mut a.key,
                    _ => return Ok(()),
                };
                *key = Some(pill_proto::dictation::PastedKey(value));
            }
        }
        Ok(())
    }

    /// Whether a thread reaches the secret kept under `name`: one is kept
    /// there, the hub does not keep it for itself ([`hub_keeps`]), and the
    /// thread's work reaches it as its jobs and routines are given secrets
    /// (`crate::reads::secret_uses_of_thread`: a project's own credentials
    /// its own project's alone, the workspace's only outside every sealed
    /// compartment). Its value is never read here, only whether it is there.
    pub(crate) async fn thread_reaches_kept(&self, thread: &ThreadId, name: &str) -> Result<bool, Rejected> {
        let name = name.trim();
        // The thread's reach is read whatever the name, so how long the
        // answer takes never tells a missing secret from one kept out of
        // reach (Review 1 note).
        let (uses, unowned) = crate::reads::secret_uses_of_thread(&self.record, &self.keys, thread).await.map_err(|error| Rejected::Failed { error })?;
        let kept = pill_proto::ask::secret_name_ok(name) && !self.hub_keeps(name)? && self.keys.secret_set_at(name).is_some();
        Ok(kept && uses.get(name).copied().unwrap_or(unowned))
    }

    /// `pill_router.connect` / `.update`, a member's alone: the key pasted
    /// with it is taken out and kept under [`PILL_ROUTER_KEY_SECRET`], and
    /// the command says only whether the hub holds one (`has_key`, filled
    /// here whatever was sent). Connected at another address with no key,
    /// the key kept goes; moved to another address by `update`, a key must
    /// be pasted again (or let go), so the key is never sent to an address
    /// it was not given for. At the same address it stays. Refused, the key
    /// kept before is put back as it was.
    ///
    /// Told again (an id the record already took: its answer was lost), the
    /// record answers with its first result and nothing is done: the key
    /// store is not touched, so a resent rotation or `clear_key` never
    /// writes over or lets go of a key kept since.
    ///
    /// One at a time ([`Keys::pill_router_change`]), and in a task of its
    /// own once its turn has come: it runs to its end though its caller goes
    /// meanwhile (its line closed), so its key is never left kept beside the
    /// address before. A caller gone before its turn has changed nothing.
    async fn pill_router_keyed(&self, envelope: Envelope) -> Result<Applied, Rejected> {
        // A key tried or kept: the hub's own doing, begun first
        // ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        // A thread's (its key named, never given: `key_by_ref`) is asked of
        // the member by the record; his yes comes back here as him.
        if matches!(envelope.actor, Actor::Thread { .. }) {
            return self.apply_now(envelope).await;
        }
        if !matches!(envelope.actor, Actor::Member { .. }) {
            return Err(Rejected::MembersOnly { command: envelope.command.name().to_owned() });
        }
        let Some(way) = self.me.get().and_then(std::sync::Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
        let changing = self.keys.pill_router_change.clone().write_owned().await;
        let changed = tokio::spawn(async move { way.pill_router_rekeyed(envelope, changing).await });
        changed.await.unwrap_or_else(|err| Err(Rejected::Failed { error: format!("pill-router's change was cut short: {err}") }))
    }

    /// What [`WayIn::pill_router_keyed`] does in its turn, `changing` held
    /// until the record has answered, and the key is put back or let go
    /// where it must be: no one who needs both reads the new key beside the
    /// old address meanwhile. Run to its end, never dropped on the way.
    async fn pill_router_rekeyed(&self, mut envelope: Envelope, changing: tokio::sync::OwnedRwLockWriteGuard<()>) -> Result<Applied, Rejected> {
        let _changing = changing;
        // Looked at in its turn: of two sent at once under one id, the
        // second finds the first recorded.
        let id = envelope.id.to_string();
        // On the short readers, as every look in this turn is: whoever needs
        // the key, and a stop, wait for it.
        let again = self.record.read_fast(move |store| store.recorded(&id)).await.map_err(failed)?;
        if again {
            // Made as it was the first time (the address checked), with the
            // key taken out unread; `has_key` is no part of what the record
            // matches a command told again by.
            let plain = |url: &mut String| {
                if let Ok(checked) = pill_proto::api::check_pill_router_url(url) {
                    *url = checked;
                }
            };
            match &mut envelope.command {
                Command::PillRouterConnect(connect) => {
                    connect.key = None;
                    plain(&mut connect.url);
                }
                Command::PillRouterUpdate(update) => {
                    update.key = None;
                    if let Some(url) = update.url.as_mut() {
                        plain(url);
                    }
                }
                _ => unreachable!("only pill_router.connect and .update carry its key"),
            }
            return self.apply_now(envelope).await;
        }
        let current = self.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?.and_then(|ws| ws.pill_router);
        // One that does not open too: it is let go as any other is.
        let held = self.keys.secret_kept(PILL_ROUTER_KEY_SECRET);
        // Held from before the key is kept until the record took the change,
        // or the key is put back or let go.
        let writing = self.vault_writing().await?;
        // What was kept before the key put in its place, once one is.
        let mut kept: Option<Before> = None;
        let mut let_go = false;
        match &mut envelope.command {
            Command::PillRouterConnect(connect) => {
                let url = pill_proto::api::check_pill_router_url(&connect.url).map_err(Rejected::invalid)?;
                connect.url = url.clone();
                match pasted_value(&mut connect.key) {
                    Some(key) => {
                        kept = Some(self.keep_pill_router_key(&key, &url)?);
                        connect.has_key = true;
                    }
                    None => {
                        let same = current.as_ref().is_some_and(|pr| pr.url == url && pr.has_key);
                        // One given for another address (a change cut
                        // short), or that does not open, is none of this
                        // one's: let go.
                        connect.has_key = same && self.keys.pill_router_key(&url).is_some();
                        let_go = !connect.has_key && held;
                    }
                }
            }
            Command::PillRouterUpdate(update) => {
                let key = pasted_value(&mut update.key);
                if current.is_none() {
                    return Err(Rejected::invalid(pill_proto::api::PILL_ROUTER_NOT_CONNECTED));
                }
                if key.is_some() && update.clear_key {
                    return Err(Rejected::invalid("a new key and `clear_key` do not go together"));
                }
                if let Some(url) = update.url.as_mut() {
                    *url = pill_proto::api::check_pill_router_url(url).map_err(Rejected::invalid)?;
                }
                // Another address with the key kept, and none pasted nor
                // let go: refused, never sent where it was not given for.
                let moved = update.url.as_ref().is_some_and(|url| current.as_ref().is_some_and(|pr| &pr.url != url));
                if moved && key.is_none() && !update.clear_key && held && current.as_ref().is_some_and(|pr| pr.has_key) {
                    return Err(Rejected::invalid("re-enter pill-router's API key (or set clear_key) when changing its address"));
                }
                update.has_key = match key {
                    Some(key) => {
                        let url = update.url.as_ref().or(current.as_ref().map(|pr| &pr.url)).expect("connected, checked above");
                        kept = Some(self.keep_pill_router_key(&key, url)?);
                        Some(true)
                    }
                    None if update.clear_key => {
                        let_go = held;
                        Some(false)
                    }
                    None => None,
                };
            }
            _ => unreachable!("only pill_router.connect and .update carry its key"),
        }
        let (told, writing) = self.tell_record(envelope, Some(writing)).await;
        // Refused, or answered from an earlier try or with nothing changed:
        // the key kept before is the one the record's address goes with.
        let made = told.as_ref().ok().and_then(Told::done).is_some_and(|done| !done.replayed && matches!(done.output, pill_proto::Output::Done));
        if !made {
            if let Some(before) = kept {
                self.put_back(PILL_ROUTER_KEY_SECRET, &before);
            }
        } else if let_go {
            let_go_of_pill_router_key(&self.keys);
        }
        drop(writing);
        self.follow(told).await
    }

    /// Keeps pill-router's key, given for `url`, with that address: what was
    /// kept before, with its own address, so a refusal can put it back.
    fn keep_pill_router_key(&self, key: &str, url: &str) -> Result<Before, Rejected> {
        self.may_be_put_over(PILL_ROUTER_KEY_SECRET)?;
        self.keys.put_pill_router_key_over(key, url, self.clock.now()).map_err(secret_not_kept)
    }

    /// pill-router was disconnected: its key is let go, unless the record
    /// has one connected with a key again by its turn (another device's
    /// connect), whose key it now is. In its turn among the changes of the
    /// two ([`Keys::pill_router_change`]), and in a task of its own, so it
    /// is done though its caller goes meanwhile. Never called by what holds
    /// that turn (a `pill_router.connect` or `.update`): it would wait for
    /// itself.
    async fn let_go_of_disconnected_pill_router_key(&self) {
        let (record, keys) = (self.record.clone(), self.keys.clone());
        let done = tokio::spawn(async move {
            let _changing = keys.pill_router_change.clone().write_owned().await;
            match record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await {
                Ok(ws) if ws.as_ref().and_then(|ws| ws.pill_router.as_ref()).is_some_and(|pr| pr.has_key) => {}
                Ok(_) => let_go_of_pill_router_key(&keys),
                // Left: never sent while the record says none is held, and
                // let go at the next start.
                Err(err) => eprintln!("pill-hub: pill-router's key was not let go yet, as the record was not read: {err}"),
            }
        });
        let _ = done.await;
    }

    /// Keeps one pasted secret under `name`, noting what was kept there
    /// before so a refusal can put it back, under `writing`: taken before
    /// the first (never before what its command asks of anyone else), and
    /// held from there. On the heap: `take_pasted` awaits it for each kind of
    /// command it takes a secret from (`future_sizes`).
    fn keep_one<'b, 'a: 'b>(&'a self, name: &'b str, value: &'b str, kept: &'b mut Vec<(String, Before)>, writing: &'b mut Option<Writing<'a>>) -> OnHeap<'b, Result<(), Rejected>> {
        Box::pin(self.keep_one_unboxed(name, value, kept, writing))
    }

    /// Call only through `keep_one`.
    async fn keep_one_unboxed<'a>(&'a self, name: &str, value: &str, kept: &mut Vec<(String, Before)>, writing: &mut Option<Writing<'a>>) -> Result<(), Rejected> {
        if writing.is_none() {
            *writing = Some(self.vault_writing().await?);
        }
        self.may_be_put_over(name)?;
        let before = self.keys.put_hub_secret_over(name, value, self.clock.now()).map_err(secret_not_kept)?;
        match kept.iter_mut().find(|(kept, _)| kept == name) {
            Some((_, first)) => first.and_then(before),
            None => kept.push((name.to_owned(), before)),
        }
        Ok(())
    }

    /// Refused where a pasted secret may not be put over what is kept under
    /// `name` now.
    fn may_be_put_over(&self, name: &str) -> Result<(), Rejected> {
        if crate::oauth::reserved(name) || dictation_reserved(name) || tts_reserved(name) || crate::remote_mcp::reserved(name) {
            return Err(Rejected::invalid("that secret cannot be kept under the name it would get"));
        }
        // One the Vault password locks is the owner's own: it does not open
        // here, so it is never taken as none, written over, nor let go when
        // what this is for is refused. Not read, it may be one, or hold a
        // sign-in: neither is taken for none.
        let unread = |error| Rejected::Failed { error };
        if self.keys.try_vault_sealed(name).map_err(unread)? {
            return Err(Rejected::invalid(format!("`{name}` is locked by the Vault password: it is not put over")));
        }
        if self.keys.try_holds_sign_in(name).map_err(unread)? {
            return Err(Rejected::invalid(format!("`{name}` holds a sign-in: it is not put over")));
        }
        Ok(())
    }

    /// `base`, or `base-2`, `base-3`... : the first name no secret is kept
    /// under (one that does not open is kept all the same) and nothing in
    /// `taken` names.
    fn fresh_name(&self, base: &str, taken: &std::collections::BTreeSet<String>) -> String {
        let free = |name: &str| !taken.contains(name) && !self.keys.secret_kept(name);
        if free(base) {
            return base.to_owned();
        }
        (2..).map(|n| format!("{base}-{n}")).find(|name| free(name)).expect("a free name")
    }

    /// Takes each pasted secret out of `command` and keeps it, naming it in
    /// the command instead.
    ///
    /// `again`: the command is one the record took already (only asked of
    /// an MCP server's): its secrets are named as they were the first time
    /// and nothing is kept.
    async fn take_pasted<'a>(&'a self, again: bool, command: &mut Command, kept: &mut Vec<(String, Before)>, writing: &mut Option<Writing<'a>>) -> Result<(), Rejected> {
        match command {
            Command::ChannelAdd(add) => {
                let taken: std::collections::BTreeSet<String> = self
                    .record
                    .read(|store| store.all::<pill_proto::Channel>())
                    .await
                    .map_err(failed)?
                    .into_iter()
                    .flat_map(|row| row.secrets.into_iter().map(|s| s.secret_ref))
                    .collect();
                let channel = secret_slug(&add.name);
                for secret in &mut add.secrets {
                    let Some(value) = pasted_value(&mut secret.value) else { continue };
                    let name = self.fresh_name(&format!("channel:{channel}:{}", secret_slug(&secret.name)), &taken);
                    self.keep_one(&name, &value, kept, writing).await?;
                    secret.secret_ref = name;
                }
                // A sign-in left blank (an optional one) is not given.
                add.secrets.retain(|secret| !secret.secret_ref.is_empty());
            }
            Command::ChannelUpdate(update) => {
                let Some(secrets) = update.secrets.as_mut() else { return Ok(()) };
                let channel = update.channel.clone();
                let rows = self.record.read(|store| store.all::<pill_proto::Channel>()).await.map_err(failed)?;
                let row = rows.iter().find(|row| row.name == channel);
                let row_secrets = row.map(|row| row.secrets.clone()).unwrap_or_default();
                // Moved to another plugin, the old plugin's keys are never
                // carried over or written over: a blank name is left blank,
                // and a new key gets a name of its own (the hub lets go of
                // the old ones once no row names them).
                let switched = update.plugin.as_deref().is_some_and(|new| Some(new.trim()) != row.and_then(|row| row.plugin.as_deref()));
                let own = if switched { Vec::new() } else { row_secrets.clone() };
                let others: std::collections::BTreeSet<String> = rows.iter().filter(|row| row.name != channel).flat_map(|row| row.secrets.iter().map(|s| s.secret_ref.clone())).collect();
                let mut taken = others.clone();
                taken.extend(row_secrets.iter().map(|s| s.secret_ref.clone()));
                let slug = secret_slug(&channel);
                for secret in secrets.iter_mut() {
                    let Some(value) = pasted_value(&mut secret.value) else {
                        // Left blank: the one the channel keeps stays.
                        if secret.secret_ref.is_empty() {
                            secret.secret_ref = own.iter().find(|s| s.name == secret.name).map(|s| s.secret_ref.clone()).unwrap_or_default();
                        }
                        continue;
                    };
                    // The channel's own secret for this name is replaced
                    // where it is the hub's and no other channel uses it.
                    let reuse = own
                        .iter()
                        .find(|s| s.name == secret.name)
                        .map(|s| s.secret_ref.clone())
                        .filter(|name| name.starts_with("channel:") && self.keys.hub_owns(name) && !others.contains(name));
                    let name = match reuse {
                        Some(name) => name,
                        None => self.fresh_name(&format!("channel:{slug}:{}", secret_slug(&secret.name)), &taken),
                    };
                    self.keep_one(&name, &value, kept, writing).await?;
                    taken.insert(name.clone());
                    secret.secret_ref = name;
                }
                secrets.retain(|secret| !secret.secret_ref.is_empty());
            }
            // An MCP server's secrets, under its own `mcp/<id>/`: a new
            // server's id is picked here first (told again, it has the one
            // it was made with), so they are named for it. A fresh id's
            // prefix holds no secret yet, so each is named by its own name
            // alone (one sent twice, `-2`): the same add told again is
            // named the same.
            Command::McpServerAdd(add) => {
                let server = match &add.id {
                    Some(server) => server.clone(),
                    None => {
                        let server: pill_proto::McpServerId = self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id(self.clock.now());
                        add.id = Some(server.clone());
                        server
                    }
                };
                let prefix = pill_proto::mcp_secret_prefix(&server);
                let mut taken = std::collections::BTreeSet::new();
                for secret in &mut add.secrets {
                    let Some(value) = pasted_value(&mut secret.value) else { continue };
                    let base = format!("{prefix}{}", secret_slug(&secret.name));
                    // Told again, its names were kept the first time: named
                    // as then, by this command alone, and not kept again.
                    let name = if again {
                        std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|name| !taken.contains(name)).expect("a free name")
                    } else {
                        let name = self.fresh_name(&base, &taken);
                        self.keep_one(&name, &value, kept, writing).await?;
                        name
                    };
                    taken.insert(name.clone());
                    secret.secret_ref = name;
                }
            }
            Command::McpServerUpdate(update) => {
                let Some(secrets) = update.secrets.as_mut() else { return Ok(()) };
                let server = update.id.clone();
                let row = self.record.read(move |store| store.find::<pill_proto::McpServerRow>(server.as_str())).await.map_err(failed)?;
                let Some(row) = row else {
                    return Err(Rejected::not_found(pill_proto::RowRef::new(pill_proto::RowKind::McpServer, update.id.as_str())));
                };
                let prefix = pill_proto::mcp_secret_prefix(&row.id);
                let mut taken: std::collections::BTreeSet<String> = row.secrets.iter().map(|s| s.secret_ref.clone()).collect();
                for secret in secrets.iter_mut() {
                    let Some(value) = pasted_value(&mut secret.value) else { continue };
                    // Its own kept secret for this name is replaced where it is
                    // the hub's; else a new one is kept under its own prefix.
                    // Told again, the name it was kept under the first time
                    // is the server's now, and nothing is written.
                    let reuse = row
                        .secrets
                        .iter()
                        .find(|s| s.name == secret.name.trim())
                        .map(|s| s.secret_ref.clone())
                        .filter(|name| name.starts_with(&prefix) && (again || self.keys.hub_owns(name)));
                    let name = match reuse {
                        Some(name) => name,
                        None => self.fresh_name(&format!("{prefix}{}", secret_slug(&secret.name)), &taken),
                    };
                    if !again {
                        self.keep_one(&name, &value, kept, writing).await?;
                    }
                    taken.insert(name.clone());
                    secret.secret_ref = name;
                }
            }
            Command::GitAccountAdd(add) => {
                let Some(token) = add.token.take().map(|t| t.0.trim().to_owned()).filter(|t| !t.is_empty()) else { return Ok(()) };
                if !matches!(add.sign_in, pill_proto::GitSignIn::App { .. }) {
                    return Err(Rejected::invalid("a pasted token is for a sign-in through pill.dev, not a CLI's"));
                }
                let host = crate::git_setup::host_of(add).map_err(Rejected::invalid)?;
                let taken = self.git_secrets(None).await?;
                let name = self.fresh_name(&format!("{}{}:{}", crate::git_setup::GIT_SECRET_PREFIX, secret_slug(&host), secret_slug(add.login.trim())), &taken);
                self.keep_one(&name, &token, kept, writing).await?;
                if let pill_proto::GitSignIn::App { secret_ref, .. } = &mut add.sign_in {
                    *secret_ref = name;
                }
            }
            Command::GitAccountUpdate(update) => {
                let Some(token) = update.token.take().map(|t| t.0.trim().to_owned()).filter(|t| !t.is_empty()) else { return Ok(()) };
                let id = update.git_account.clone();
                let row = self.record.read(move |store| store.find::<pill_proto::GitAccount>(id.as_str())).await.map_err(failed)?;
                let Some(row) = row else { return Err(Rejected::invalid("no such Git account")) };
                let how = match update.sign_in.as_ref().unwrap_or(&row.sign_in) {
                    pill_proto::GitSignIn::App { how, .. } => *how,
                    pill_proto::GitSignIn::Cli { .. } if update.sign_in.is_some() => return Err(Rejected::invalid("a pasted token is for a sign-in through pill.dev, not a CLI's")),
                    pill_proto::GitSignIn::Cli { .. } => pill_proto::GitAuth::Token,
                };
                let others = self.git_secrets(Some(&row.id)).await?;
                let reuse = match &row.sign_in {
                    pill_proto::GitSignIn::App { secret_ref, .. } if secret_ref.starts_with(crate::git_setup::GIT_SECRET_PREFIX) && self.keys.hub_owns(secret_ref) && !others.contains(secret_ref) => Some(secret_ref.clone()),
                    _ => None,
                };
                let login = update.login.as_deref().map(str::trim).unwrap_or(row.login.as_str()).to_owned();
                let name = match reuse {
                    Some(name) => name,
                    None => self.fresh_name(&format!("{}{}:{}", crate::git_setup::GIT_SECRET_PREFIX, secret_slug(&row.host), secret_slug(&login)), &others),
                };
                self.keep_one(&name, &token, kept, writing).await?;
                update.sign_in = Some(pill_proto::GitSignIn::App { secret_ref: name, how });
            }
            Command::ApiProviderAdd(add) => {
                let Some(key) = pasted_value(&mut add.key) else { return Ok(()) };
                let (base, wire) = pill_proto::api::resolve(add.preset, add.base_url.as_deref(), add.wire).map_err(Rejected::invalid)?;
                // Refused before the key is sent anywhere: a name taken.
                let name = add.name.trim().to_owned();
                let exists = self.record.read(move |store| store.find::<Account>(&name)).await.map_err(failed)?.is_some();
                if exists {
                    return Err(Rejected::Exists { row: RowRef::new(RowKind::Account, add.name.trim()) });
                }
                if add.verify {
                    let tried = self.try_api_key(&base, wire, &add.models, &key).await?;
                    self.lock(&self.verified).insert(add.name.trim().to_owned(), missing_of(&tried));
                }
                // Never a name any row of the record names (a channel's, a
                // Git account's, a sandbox's or a provider's secret): the key
                // would be theirs to use.
                let taken = self.secret_refs_except(None).await?;
                let name = self.fresh_name(&format!("{API_SECRET_PREFIX}{}", secret_slug(&add.name)), &taken);
                self.keep_one(&name, &key, kept, writing).await?;
                add.credential = name;
            }
            Command::ApiProviderUpdate(update) => {
                // A credential is the hub's to name: never one a caller points it at.
                update.credential = None;
                let Some(key) = pasted_value(&mut update.key) else { return Ok(()) };
                let name = update.name.clone();
                let row = self.record.read(move |store| store.find::<Account>(&name)).await.map_err(failed)?;
                let Some(row) = row.filter(|r| r.kind == AccountKind::Key && r.api.is_some()) else {
                    return Err(Rejected::invalid(format!("`{}` is not an API provider", update.name)));
                };
                let api = row.api.clone().unwrap_or_default();
                let base = update.base_url.clone().or(if api.preset == pill_proto::ApiPreset::Custom { Some(row.address.clone()) } else { None });
                let (base, wire) = pill_proto::api::resolve(api.preset, base.as_deref(), update.wire.or(Some(api.wire))).map_err(Rejected::invalid)?;
                if update.verify {
                    let models = update.models.clone().unwrap_or_else(|| row.models.clone());
                    let tried = self.try_api_key(&base, wire, &models, &key).await?;
                    self.lock(&self.verified).insert(row.name.clone(), missing_of(&tried));
                }
                let others = self.secret_refs_except(Some(&row.name)).await?;
                // Its own key is replaced where the hub named it and no other
                // row of any kind names it; else it gets a name of its own.
                let name = if row.credential.starts_with(API_SECRET_PREFIX) && !others.contains(&row.credential) {
                    row.credential.clone()
                } else {
                    self.fresh_name(&format!("{API_SECRET_PREFIX}{}", secret_slug(&row.name)), &others)
                };
                self.keep_one(&name, &key, kept, writing).await?;
                update.credential = Some(name);
            }
            Command::SandboxProviderAdd(add) => {
                let Some(key) = add.key.take().map(|k| k.0.trim().to_owned()).filter(|k| !k.is_empty()) else { return Ok(()) };
                let ws = self.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?;
                let taken: std::collections::BTreeSet<String> = ws.map(|ws| ws.sandbox_providers.into_iter().filter_map(|p| p.credential).collect()).unwrap_or_default();
                if add.kind == pill_proto::SandboxKind::Integrated {
                    pill_proto::places::integrated_key_ok(add.plugin.trim(), &key).map_err(Rejected::invalid)?;
                }
                let plugin = add.plugin.trim().rsplit('/').next().unwrap_or_default().to_owned();
                let name = self.fresh_name(&format!("sandbox:{}", secret_slug(&plugin)), &taken);
                self.keep_one(&name, &key, kept, writing).await?;
                add.credential = Some(name);
            }
            // A provider's key rotated: always kept under a fresh name, so
            // the key in use now is never written over before the new one
            // is checked and the record takes the change. The provider then
            // names the new one (a real change of its `credential`), and
            // the old one, when the hub kept it and nothing else names it,
            // is dropped once the record took it. Refused, the new one is
            // let go and the old one stays as it was.
            Command::SandboxProviderUpdate(update) => {
                let Some(key) = update.key.take().map(|k| k.0.trim().to_owned()).filter(|k| !k.is_empty()) else { return Ok(()) };
                let ws = self.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?.ok_or_else(|| Rejected::invalid("no workspace"))?;
                let Some(own) = ws.sandbox_providers.iter().find(|p| p.id == update.provider).cloned() else { return Err(Rejected::invalid("no such sandbox provider")) };
                if own.kind == pill_proto::SandboxKind::Integrated {
                    pill_proto::places::integrated_key_ok(own.plugin.trim(), &key).map_err(Rejected::invalid)?;
                }
                let taken = self.hub_secret_refs().await.map_err(failed)?;
                let plugin = own.plugin.trim().rsplit('/').next().unwrap_or_default().to_owned();
                let name = self.fresh_name(&format!("sandbox:{}", secret_slug(&plugin)), &taken);
                self.keep_one(&name, &key, kept, writing).await?;
                update.credential = Some(name);
            }
            Command::PluginAttach(attach) => {
                let Some(key) = attach.key.take().map(|k| k.0.trim().to_owned()).filter(|k| !k.is_empty()) else { return Ok(()) };
                if attach.kind != pill_proto::places::PluginAttachKind::Sandbox {
                    return Err(Rejected::invalid("a channel plugin's sign-ins are pasted when a channel is added with it"));
                }
                let ws = self.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(failed)?;
                let taken: std::collections::BTreeSet<String> = ws.map(|ws| ws.sandbox_providers.into_iter().filter_map(|p| p.credential).collect()).unwrap_or_default();
                let plugin = attach.path.trim().trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned();
                let name = self.fresh_name(&format!("sandbox:{}", secret_slug(&plugin)), &taken);
                self.keep_one(&name, &key, kept, writing).await?;
                attach.credential = Some(name);
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether a command may leave a secret the hub named with no row
    /// naming it (`drop_unnamed_secrets`): one of `drops_secrets_direct`'s,
    /// or a member's answer (`answered_asks`) to an ask with a thread's
    /// setting the record applies on the yes, inside the answer, that is
    /// one of them (`asks_drop_secrets`). Any other answer, nearly all of
    /// them, is spared reading every row that names a secret twice on the
    /// shared readers. A setting whose doing the hub finishes
    /// (`hub_finishes`: a sandbox provider's removal or key) comes back
    /// through the way in as the member's own command, weighed there.
    ///
    /// Told at once, with nothing read or put on the heap, for a command
    /// that is one of `drops_secrets_direct`'s or answers no ask: nearly
    /// every command on the way in. Only an answer's asks are read
    /// (`answers_drop_secrets`).
    async fn drops_secrets(&self, command: &Command) -> bool {
        if drops_secrets_direct(command) {
            return true;
        }
        let Some(asks) = answered_asks(command) else { return false };
        self.answers_drop_secrets(asks).await
    }

    /// Whether a yes to any of `asks` may drop a secret the hub named
    /// (`asks_drop_secrets`). Each ask is read by its key alone, on the
    /// point look-ups' readers (`read_asks`). What a setting's ask would
    /// apply is fixed as the record raised it (`ask.raise` and `ask.update`
    /// refuse a change part, and an ask the record raised for a command is
    /// never updated), so the ask read before the answer is applied says
    /// what the yes applies. A read that fails is taken as one that may
    /// drop a secret, and said. On the heap: its read stays out of
    /// `apply_now`'s future (`future_sizes`).
    fn answers_drop_secrets(&self, asks: Vec<pill_proto::AskId>) -> OnHeap<'_, bool> {
        Box::pin(async move {
            self.read_asks(asks.len(), move |store| {
                for ask in asks {
                    if store.find::<pill_proto::Ask>(ask.as_str())?.is_some_and(|ask| asks_drop_secrets(&ask)) {
                        return Ok(true);
                    }
                }
                Ok(false)
            })
            .await
            .unwrap_or_else(|err| {
                eprintln!("pill-hub: the asks an answer answers could not be read, so it is taken as one that may drop a secret the hub named: {err}");
                true
            })
        })
    }

    /// Reads an answer's `asks` (that many) by their keys: on the point
    /// look-ups' readers ([`Record::read_fast`]) for a batch of at most
    /// [`FAST_ANSWER_BATCH_MOST`], nearly every one; on the shared readers
    /// ([`Record::read`]) for a larger one, so it never holds up the few
    /// readers every short read counts on.
    async fn read_asks<T: Send + 'static>(
        &self,
        asks: usize,
        read: impl FnOnce(&pill_record::SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
    ) -> Result<T, crate::record::RecordError> {
        if asks > FAST_ANSWER_BATCH_MOST {
            self.record.read(read).await
        } else {
            self.record.read_fast(read).await
        }
    }

    /// Every secret any row of the record names (`secret_refs_in`).
    async fn hub_secret_refs(&self) -> Result<std::collections::BTreeSet<String>, String> {
        self.record.read(secret_refs_in).await.map_err(|err| err.to_string())
    }

    /// Every secret any row of the record names but the account `except`
    /// (`secret_refs_in_except`): the names an API provider's key may not
    /// be kept under.
    async fn secret_refs_except(&self, except: Option<&str>) -> Result<std::collections::BTreeSet<String>, Rejected> {
        let except = except.map(str::to_owned);
        self.record.read(move |store| secret_refs_in_except(store, except.as_deref())).await.map_err(failed)
    }

    /// Drops each secret the hub kept under a name of its own choosing
    /// (`Keys::hub_owns`: a pasted key of a provider, a channel or a Git
    /// account) that a row named before and none names now: removed with
    /// its row, or replaced by a new one. A secret the member kept is never
    /// dropped, whatever its name, nor one any row still names.
    ///
    /// A read of what every row names now that fails drops nothing, and
    /// is said, naming the command `after` (as the read before it is).
    async fn drop_unnamed_secrets(&self, before: &std::collections::BTreeSet<String>, after: &str) {
        let now = match self.hub_secret_refs().await {
            Ok(now) => now,
            Err(err) => {
                eprintln!("pill-hub: what every row names could not be read after `{after}`, so no secret the hub named is dropped after it: {err}");
                return;
            }
        };
        for name in before.difference(&now).filter(|name| self.keys.hub_owns(name)) {
            match self.keys.drop_secret(name) {
                Ok(_) => {}
                Err(err) => eprintln!("pill-hub: the secret `{name}` no row names was not dropped: {err}"),
            }
        }
    }

    /// The secrets Git accounts sign in with, but for `except`'s.
    async fn git_secrets(&self, except: Option<&pill_proto::GitAccountId>) -> Result<std::collections::BTreeSet<String>, Rejected> {
        let except = except.cloned();
        let rows = self.record.read(|store| store.all::<pill_proto::GitAccount>()).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        Ok(rows
            .into_iter()
            .filter(|row| except.as_ref() != Some(&row.id))
            .filter_map(|row| match row.sign_in {
                pill_proto::GitSignIn::App { secret_ref, .. } => Some(secret_ref),
                pill_proto::GitSignIn::Cli { .. } => None,
            })
            .collect())
    }

    /// A member's `thread.fork`: the new thread's id, chosen here (any the
    /// caller named is written over), and the conversation the source shows
    /// copied into it ([`Transcripts::fork_copy`]) before the record is
    /// told, so the thread the record makes reads whole the moment a client
    /// hears of it. Gives the id copied into, for the caller to drop should
    /// the record refuse it. Nothing is copied for a fork told again (the
    /// record answers with its first result, whatever the id), for anyone
    /// but the member, or for one the record will refuse anyway (a source
    /// it does not have, a channel's conversation, a version it lacks or
    /// does not show `upto` in): it says why. A copy that cannot be made
    /// (`upto` past the source's end) is refused here, nothing made.
    async fn fork_first(&self, envelope: &mut Envelope) -> Result<Option<ThreadId>, Rejected> {
        let Command::ThreadFork(fork) = &mut envelope.command else { return Ok(None) };
        fork.id = None;
        fork.copied = None;
        if !matches!(envelope.actor, Actor::Member { .. }) {
            return Ok(None);
        }
        let told = envelope.id.to_string();
        if self.record.read(move |store| store.recorded(&told)).await.map_err(failed)? {
            return Ok(None);
        }
        let from = fork.thread.clone();
        let Some(source) = self.record.read(move |store| store.find::<pill_proto::Thread>(from.as_str())).await.map_err(failed)? else { return Ok(None) };
        if source.assistant.is_some() || matches!(source.origin, pill_proto::ThreadOrigin::Channel { .. }) {
            return Ok(None);
        }
        let version = fork.version.unwrap_or_else(|| pill_proto::ThreadVersion::current(&source.versions));
        let known = if source.versions.is_empty() { version == 1 } else { source.versions.iter().any(|v| v.n == version) };
        if !known || fork.upto.is_some_and(|upto| upto == 0 || !pill_proto::ThreadVersion::shows(&source.versions, version, upto)) {
            return Ok(None);
        }
        let dest: ThreadId = self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id(self.clock.now());
        // Copied once the call is begun ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        // The matchers of what the source called, so the fork holds its
        // taint from the earliest call, or words that may quote one, its
        // copy keeps unredacted.
        let matchers = crate::retention::fork_matchers(self, &self.transcripts.retention_integrations(&source.id)).await;
        let copied = self.transcripts.fork_copy_matching(&source.id, &dest, &source.versions, version, fork.upto, matchers).await.map_err(Rejected::invalid)?;
        fork.id = Some(dest.clone());
        // The version copied goes with it (hub-filled, so a fork told again
        // as its caller sent it is the same command): one made newer on the
        // source since is never what the record reads as forked from.
        fork.copied = Some(pill_proto::command::ForkCopied { version, last_seq: copied.pieces, last_line: copied.last_line, last_at: copied.last_at });
        Ok(Some(dest))
    }

    /// A command that would change a thread a rewind holds now (an edit, an
    /// archive, a removal, a fork): refused, to be sent again once the
    /// rewind is done. Another rewind is refused the same as it takes its
    /// own hold, once its caller is known to be one who may rewind the
    /// thread ([`WayIn::rewind_first`]).
    fn rewind_busy(command: &Command) -> Result<(), Rejected> {
        let thread = match command {
            Command::ThreadEdit(a) => &a.thread,
            Command::ThreadArchive(a) => &a.thread,
            Command::ThreadRemove(a) => &a.thread,
            Command::ThreadFork(a) => &a.thread,
            _ => return Ok(()),
        };
        if crate::rewinds::holds(thread) {
            return Err(Rejected::conflict(BEING_REWOUND));
        }
        Ok(())
    }

    /// A `thread.rewind`, before the record is told. Who may rewind it is
    /// asked of the record first of all ([`pill_record::SqliteStore::may_rewind`]):
    /// anyone else is refused as the record refuses them, with nothing held,
    /// stopped, sent to a machine or said of the thread (that it is being
    /// rewound, archived, its versions or pieces). Then the thread is held
    /// ([`crate::rewinds::RewindHold`]: no turn of it starts, no other
    /// rewind, edit, archive or removal of it is taken) until the record has
    /// it; the hold comes back to be kept that long. Then the words' files
    /// read from the transcript (given back with them), and, with
    /// `restore_files`, the thread's node asked to stop its turn and put
    /// back the files its turns (those its version shows) touched since the
    /// message, a safety snapshot first. What the node did goes in `files`
    /// (the hub's: a caller's is written over).
    ///
    /// Refused, nothing touched, wherever the record would refuse it (no
    /// such thread, archived, a version it lacks or that does not show the
    /// piece, a piece no member's message), for a steer (its files cannot
    /// be put back on their own), where someone else changed a file since
    /// (unless `confirm_conflicts`), where git cannot read the folder, or
    /// where the files could not be put back (rolled back from the
    /// snapshot). Only the member, the hub and the thread itself put files
    /// back; another thread rewinds the conversation alone.
    async fn rewind_first(&self, envelope: &mut Envelope) -> Result<Option<Box<RewindHeld>>, Rejected> {
        Self::rewind_busy(&envelope.command)?;
        let Command::ThreadRewind(rewind) = &mut envelope.command else { return Ok(None) };
        rewind.files = None;
        rewind.message_files = Vec::new();
        rewind.held_at = None;
        let told = envelope.id.to_string();
        if self.record.read(move |store| store.recorded(&told)).await.map_err(failed)? {
            return Ok(None);
        }
        let (actor, asked) = (envelope.actor.clone(), Command::ThreadRewind(rewind.clone()));
        let told_as = asked.clone();
        let row = self.record.read(move |store| Ok(store.may_rewind(&actor, &asked))).await.map_err(failed)??;
        // Files are put back for the member, the hub and the thread itself
        // alone: said before anything of the thread is held or read.
        let own = match &envelope.actor {
            Actor::Member { .. } | Actor::Hub => true,
            Actor::Thread { thread } => *thread == row.id,
            _ => false,
        };
        if rewind.restore_files && !own {
            return Err(Rejected::invalid("only the member or the thread itself puts files back on a rewind: rewind with `restore_files` false"));
        }
        if row.state == pill_proto::ThreadState::Archived {
            return Err(Rejected::conflict("the thread is archived"));
        }
        // Never on another machine than the hub's for the hub's local key:
        // said before the thread is held or that machine is asked.
        let machines = match rewind.restore_files {
            true => built_on_heap(|| self.rewind_machines(&envelope.shown, &envelope.actor, &told_as)).await?,
            false => crate::registry::Machines::Any,
        };
        let refusal = if matches!(envelope.actor, Actor::Thread { .. }) { pill_record::LOCAL_KEY_REFUSED } else { pill_record::DEVICE_ONLY };
        let may_ask = |node: &pill_proto::NodeId| machines.allow(node).map_err(|_| Rejected::not_allowed(refusal));
        if let Some(on) = self.transcripts.view(&row.id).and_then(|view| view.runner()) {
            may_ask(&on)?;
        }
        let hold = crate::rewinds::RewindHold::take(&row.id, Some(self.runner.clone())).ok_or_else(|| Rejected::conflict(BEING_REWOUND))?;
        // What was queued before now is the conversation set aside.
        rewind.held_at = Some(self.clock.now());
        let mut held = RewindHeld { hold, node: None, safety_ref: None, restored: Vec::new(), undone: Vec::new() };
        let (transcripts, thread, seq, versions, asked) = (self.transcripts.clone(), row.id.clone(), rewind.message_seq, row.versions.clone(), rewind.version);
        let target = tokio::task::spawn_blocking(move || crate::reads::rewind_target(&transcripts, &thread, seq, &versions, asked)).await.map_err(failed)?.map_err(Rejected::invalid)?;
        rewind.message_files = target.files.clone();
        if rewind.restore_files && target.steer {
            return Err(Rejected::invalid(format!(
                "piece {} was said into a running turn (a steer): the files of that turn cannot be put back from it alone. Rewind to the message that began the turn, or with `restore_files` false to keep the files as they are",
                rewind.message_seq
            )));
        }
        // A thread on no machine (a Home thread, one never run) has no
        // folder and nothing held: its conversation alone is rewound. An
        // Agent-Managed server that does not take its work (it left that
        // project) is none: it is sent nothing and never named. Where the
        // record cannot say, the rewind is refused, never taken without its
        // files.
        let mut runner = self.transcripts.view(&row.id).and_then(|view| view.runner());
        if let Some(on) = runner.clone() {
            let of = row.id.clone();
            if self.record.read_fast(move |store| crate::runner::server_refuses_in(store, &of, &on)).await.map_err(failed)? {
                runner = None;
            }
        }
        let Some(node) = runner else {
            let turns_without = if rewind.restore_files { target.turns_to_drop } else { 0 };
            rewind.files = Some(pill_proto::command::RewoundFiles { turns_without_checkpoints: turns_without, ..Default::default() });
            return Ok(Some(Box::new(held)));
        };
        // Again, now that nothing moves it: it may have run elsewhere since.
        may_ask(&node)?;
        // Its node, either way: it stops the turn and keeps what it holds
        // for the old version from being given until the record has the
        // rewind; with `restore_files`, it puts the files back too.
        let order = pill_proto::wire::RewindOrder {
            id: String::new(),
            thread: row.id.clone(),
            message_seq: rewind.message_seq,
            restore_files: rewind.restore_files,
            confirm_conflicts: rewind.confirm_conflicts,
            versions: row.versions.clone(),
            version: Some(target.version),
            undo: None,
        };
        // The conversation alone never waits on its machine: asked briefly
        // where it is connected, and rewound whatever it said, or without it
        // where it is away, older, busy or slow. Nothing of the files is
        // touched, so nothing is counted.
        if !rewind.restore_files {
            held.node = self.chat_only_on_node(&row.id, &node, order).await;
            rewind.files = Some(pill_proto::command::RewoundFiles::default());
            return Ok(Some(Box::new(held)));
        }
        let files = self.files.get().ok_or_else(|| Rejected::invalid("this hub reads no files yet"))?;
        let done = match files.rewind(&node, order).await {
            Ok(done) => done,
            Err(why) => {
                // Its answer lost (the machine went away, or never answered):
                // it may have put files back and holds what is held for the
                // thread. Told to undo whatever it did, best effort, off
                // this call; its own deadline lets go of the rest.
                let (files, node, thread) = (files.clone(), node.clone(), row.id.clone());
                tokio::spawn(async move {
                    let undo = pill_proto::wire::RewindUndo { safety_ref: None, paths: Vec::new(), turns: Vec::new() };
                    let order = pill_proto::wire::RewindOrder { id: String::new(), thread: thread.clone(), message_seq: 0, restore_files: true, confirm_conflicts: false, versions: Vec::new(), version: None, undo: Some(undo) };
                    if let Err(err) = files.rewind(&node, order).await {
                        eprintln!("pill-hub: a rewind of {thread} whose answer was lost could not be undone on its machine: {err}");
                    }
                });
                return Err(Rejected::invalid(why));
            }
        };
        if done.rests_on_undone {
            return Err(Rejected::invalid(format!(
                "piece {}: the conversation there rests on turns whose files an earlier rewind already put back, so its files cannot be put back to match it. Rewind with `restore_files` false to rewind the conversation alone",
                rewind.message_seq
            )));
        }
        if !done.conflicts.is_empty() {
            return Err(Rejected::RewindConflicts {
                reason: format!(
                    "changed outside this thread since its last turn (or while another thread worked in the same checkout), so not put back: {}. Rewind again with `confirm_conflicts` to put them back anyway, or with `restore_files` false to keep the files as they are",
                    done.conflicts.join(", ")
                ),
                paths: done.conflicts,
            });
        }
        if let Some(why) = done.error {
            return Err(Rejected::invalid(if done.rolled_back {
                format!("the files could not be put back, and are as they were: {why}")
            } else {
                format!("the files could not be put back, nor all put back as they were (see the safety snapshot {}): {why}", done.safety_ref.as_deref().unwrap_or("none"))
            }));
        }
        held.node = Some(node);
        held.safety_ref = done.safety_ref.clone();
        held.restored = done.restored.clone();
        held.undone = done.undone_turns.clone();
        let turns_without_checkpoints = crate::reads::turns_without_checkpoints(&target, done.has_git_checkpoints, done.checkpoint_turns, done.undone_after);
        rewind.files = Some(pill_proto::command::RewoundFiles {
            has_git_checkpoints: done.has_git_checkpoints,
            restored: done.restored,
            safety_ref: done.safety_ref,
            checkpoint_turns: done.checkpoint_turns,
            turns_without_checkpoints,
        });
        Ok(Some(Box::new(held)))
    }

    /// A rewind of the conversation alone, on the thread's machine where it
    /// is connected now: its turn stopped and what it holds for the thread
    /// kept until the record has the rewind. Whatever it says, within
    /// [`crate::files::CHAT_ONLY_REWIND_ANSWER`], the conversation is
    /// rewound: the machine kept to undo it (`Some`) only where it did it.
    async fn chat_only_on_node(&self, thread: &pill_proto::ThreadId, node: &pill_proto::NodeId, order: pill_proto::wire::RewindOrder) -> Option<pill_proto::NodeId> {
        let files = self.files.get().filter(|files| files.node_online(node))?;
        match files.rewind_within(node, order, crate::files::CHAT_ONLY_REWIND_ANSWER).await {
            Ok(done) if done.error.is_none() && done.conflicts.is_empty() => Some(node.clone()),
            Ok(done) => {
                eprintln!("pill-hub: the machine of {thread} did not stop it for a rewind of its conversation, rewound without it: {}", done.error.unwrap_or_default());
                None
            }
            Err(why) => {
                eprintln!("pill-hub: the machine of {thread} was not had for a rewind of its conversation, rewound without it: {why}");
                None
            }
        }
    }

    /// Refuses a project's worker that would set what an item waits on when
    /// it neither owes nor holds it, nor helps (through helpers) the thread
    /// holding it: a push of a pull request's branch is let past an open
    /// item that waits on the pusher's own (`git_handoff::waiting_on_own`),
    /// so a worker never says that of another line's. Both ways to say it:
    /// `item.wait`, and `wait.add` of an item on an item (its other waits
    /// open nothing). The project's Hive, the member and work outside
    /// projects are not held here.
    ///
    /// An item that is not there, no longer owed, of another project, or
    /// not seen from the thread (as the record's `Viewer::sees_place` has
    /// it) goes on to the record, whose own answer is the only one given;
    /// so does a command it took already, told again.
    async fn item_waits_its_own(&self, envelope: &Envelope) -> Result<(), Rejected> {
        let Actor::Thread { thread } = &envelope.actor else { return Ok(()) };
        let item = match &envelope.command {
            Command::ItemWait(a) => &a.item,
            Command::WaitAdd(pill_proto::command::WaitAdd { waiter: pill_proto::command::Waiter::Item { item }, on: pill_proto::WaitOn::Item { .. }, .. }) => item,
            _ => return Ok(()),
        };
        let (thread, item, id) = (thread.clone(), item.clone(), envelope.id.to_string());
        let may = self.record.read(move |store| Ok(may_set_item_waits(store, &thread, &item)? || store.recorded(&id)?)).await.map_err(failed)?;
        if may {
            Ok(())
        } else {
            Err(Rejected::not_allowed("only the thread holding a claim on this item, its helper, or the project's Hive sets waits on it"))
        }
    }

    /// A pull request the record just tied, or had tied already
    /// ([`tied_already`]), read from its forge now where it never was
    /// ([`crate::follow::check_pr_link_now`]): never the command's failure.
    /// A thread waits for it, so long at most, as its next call may stand on
    /// it. Anyone else is answered at once, the read beside it: a member's
    /// screen sends its commands one after another.
    async fn read_tied_pr(&self, actor: &Actor, command: &Command, applied: &Result<Applied, Rejected>) {
        let (Command::PrLink(a), Ok(done), Some(forges)) = (command, applied, self.forges.get()) else { return };
        let link = match &done.output {
            pill_proto::Output::Created { row } if row.kind == RowKind::PrLink => pill_proto::PrLinkId::parse(&row.id).ok(),
            pill_proto::Output::Skipped { .. } => {
                let (actor, a, now) = (actor.clone(), a.clone(), self.clock.now());
                self.record.read(move |store| tied_already(store, &actor, &a, now)).await.unwrap_or_default()
            }
            _ => None,
        };
        let Some(link) = link else { return };
        if matches!(actor, Actor::Thread { .. }) {
            crate::follow::check_pr_link_now(&self.record, forges, &self.outbox, &link).await;
        } else {
            let (record, forges, outbox) = (self.record.clone(), forges.clone(), self.outbox.clone());
            tokio::spawn(async move { crate::follow::check_pr_link_now(&record, &forges, &outbox, &link).await });
        }
    }

    /// The record told a command. A rewind's hold (`held`) is kept until it
    /// answers and let go here; the files its node put back are kept, or,
    /// the record refusing it, put back as the safety snapshot has them
    /// (best effort), the refusal saying where they are.
    async fn apply_rewound(&self, held: Option<Box<RewindHeld>>, envelope: Envelope) -> Result<Applied, Rejected> {
        let applied = self.record.apply(envelope).await;
        let Some(mut held) = held else { return applied };
        let refused = match applied {
            Ok(done) => {
                held.hold.applied();
                return Ok(done);
            }
            Err(refused) => refused,
        };
        // Refused after its node had it: the node lets go of what it held,
        // and puts back any files it put back.
        let Some(node) = held.node.clone() else { return Err(refused) };
        let undo = pill_proto::wire::RewindUndo { safety_ref: held.safety_ref.clone(), paths: held.restored.clone(), turns: held.undone.clone() };
        let order = pill_proto::wire::RewindOrder { id: String::new(), thread: held.hold.thread().clone(), message_seq: 0, restore_files: true, confirm_conflicts: false, versions: Vec::new(), version: None, undo: Some(undo) };
        let undone = match self.files.get() {
            Some(files) => matches!(files.rewind(&node, order).await, Ok(frame) if frame.error.is_none()),
            None => false,
        };
        let (Some(safety_ref), false) = (held.safety_ref.clone(), held.restored.is_empty()) else { return Err(refused) };
        let what = if undone { "were put back as they were" } else { "could not all be put back as they were" };
        Err(Rejected::invalid(format!("{refused}. The files the rewind put back ({}) {what}, from the safety snapshot {safety_ref}", held.restored.join(", "))))
    }

    /// `apply`, past what the hub takes out of a command first.
    ///
    /// Its work is a large future that every way in to the record awaits,
    /// and that awaits itself again when it finishes a yes (`finish_held`).
    /// Kept on the heap, each caller holds a pointer to it rather than a
    /// copy, and each frame that polls one is small: unboxed, an
    /// unoptimised build ran out of a thread's 2 MiB stack. The sizes are
    /// held by `future_sizes` below.
    pub(crate) fn apply_now(&self, envelope: Envelope) -> OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.apply_now_unboxed(envelope))
    }

    /// Call only through `apply_now`, which keeps this future on the heap.
    async fn apply_now_unboxed(&self, envelope: Envelope) -> Result<Applied, Rejected> {
        // Each phase on the heap, in its own short-lived frame: what is
        // checked and kept before the record takes the command, then the
        // record, then what follows from its answer (`after_taken`). Only
        // what is left here stays on the stack while `beside` runs, and
        // through it a yes the hub finishes takes this way in again
        // (`finish_held`): wiki
        // `engineering/hub-debug-stack-headroom`.
        let settled = match self.settle(envelope, None).await? {
            Settling::Answered(held) => return Ok(*held),
            Settling::Settled(settled) => settled,
        };
        let taken = self.record_and_after(*settled, &mut None).await?;
        self.after_taken(taken).await
    }

    /// `tell_record_unboxed`, on the heap.
    pub(crate) fn tell_record<'a>(&'a self, envelope: Envelope, writing: Option<Writing<'a>>) -> OnHeap<'a, (Result<Told, Rejected>, Option<Writing<'a>>)> {
        Box::pin(self.tell_record_unboxed(envelope, writing))
    }

    /// `apply_now` up to the record's answer, for a command a secret was
    /// written to `keys.db` for first: with `writing`, held since before that
    /// write and handed back, so that where the record did not take it the
    /// secret is put back before a move may copy the file. Let go of by the
    /// caller before what follows ([`WayIn::follow`]), which may wait on a
    /// machine, or on this very lock; and none is handed back where plugins
    /// were asked once the record took it ([`WayIn::record_and_after`]).
    ///
    /// A command the hub acts on first (`places::acts_before`: a sandbox
    /// provider's key tried, a plugin run with it) may wait on others too:
    /// for one, it is let go of over that and taken again to tell the
    /// record. Every key of those is kept under a name of its own, so one a
    /// move finds there is over none. Call only through `tell_record`.
    async fn tell_record_unboxed<'a>(&'a self, envelope: Envelope, writing: Option<Writing<'a>>) -> (Result<Told, Rejected>, Option<Writing<'a>>) {
        let again = writing.is_some() && crate::places::acts_before(&envelope.command);
        let mut writing = writing.filter(|_| !again);
        let settled = match self.settle(envelope, None).await {
            Ok(Settling::Answered(held)) => return (Ok(Told::Answered(held)), writing),
            Ok(Settling::Settled(settled)) => settled,
            Err(refused) => return (Err(refused), writing),
        };
        if again {
            match self.vault_writing().await {
                Ok(held) => writing = Some(held),
                Err(refused) => return (Err(refused), None),
            }
        }
        let told = self.record_and_after(*settled, &mut writing).await;
        (told.map(|taken| Told::Taken(Box::new(taken))), writing)
    }

    /// The rest of `apply_now` for a command [`WayIn::tell_record`] told: what
    /// follows from the record's answer.
    pub(crate) async fn follow(&self, told: Result<Told, Rejected>) -> Result<Applied, Rejected> {
        match told? {
            Told::Answered(done) => Ok(*done),
            Told::Taken(taken) => self.after_taken(*taken).await,
        }
    }

    /// `after_taken_unboxed`, on the heap: a yes the hub finishes takes the
    /// way in again through it.
    fn after_taken(&self, taken: Taken) -> OnHeap<'_, Result<Applied, Rejected>> {
        Box::pin(self.after_taken_unboxed(taken))
    }

    /// What `apply_now` does once the record answered: what follows from a
    /// command taken, a yes of an ask finished. Call only through
    /// `after_taken`.
    async fn after_taken_unboxed(&self, (id, actor, command, applied, device): Taken) -> Result<Applied, Rejected> {
        match applied {
            // The record has no such command yet.
            Err(Rejected::NotYet { .. }) => built_on_heap(|| self.stand_in(id, actor, command)).await,
            Ok(applied) if !applied.replayed => self.beside(&id, &actor, device.as_ref(), command, applied).await,
            // A send told again is answered by what became of it.
            // `assistant.a2a.reply` stays here for an escalation decided
            // before it stopped sending (its output then a `ChannelSent`):
            // told again, it is answered by what became of that send, and
            // one decided since (`Done`) is answered as it is.
            Ok(applied) if matches!(command, Command::ChannelSend(_) | Command::ChannelReact(_) | Command::ChannelEdit(_) | Command::ChannelUnsend(_) | Command::ChannelLocationRequest(_) | Command::AssistantRequestReplyOnce(_) | Command::AssistantA2aReply(_)) => built_on_heap(|| self.sent_before(&id, applied)).await,
            // Pairing asks the plugin each time: a link shown again is a
            // fresh one, a finish told again waits again, and a cancel told
            // again cancels again.
            Ok(applied) if matches!(command, Command::ChannelPairStart(_) | Command::ChannelPairFinish(_) | Command::ChannelPairCancel(_)) => self.beside(&id, &actor, device.as_ref(), command, applied).await,
            // An answer told again: a yes the hub has not finished yet is
            // finished now.
            Ok(applied) if answered_asks(&command).is_some() => self.finish_approved(&actor, device.as_ref(), &command, applied).await,
            other => other,
        }
    }

    /// `settle_unboxed`, on the heap: its checks and keeps leave the
    /// stack before the record takes the command.
    fn settle(&self, envelope: Envelope, answering: Option<AsksHeld>) -> OnHeap<'_, Result<Settling, Rejected>> {
        Box::pin(self.settle_unboxed(envelope, answering))
    }

    /// Everything `apply_now` checks, fills in and keeps before the record
    /// is told: the command as the record will take it, and what is to be
    /// done once it answers. Call only through `settle`.
    ///
    /// `answering`: the asks `envelope` answers, where its caller holds them
    /// already, as one that holds the vault must ([`WayIn::hold_asks`]).
    async fn settle_unboxed(&self, envelope: Envelope, answering: Option<AsksHeld>) -> Result<Settling, Rejected> {
        if envelope.command.caller() == Caller::Hub || matches!(envelope.actor, Actor::Hub) {
            return Err(Rejected::HubOnly { command: envelope.command.name().to_owned() });
        }
        // A job in a Windows or Android sandbox is anyone's only where the
        // hub offers them, whoever asks and however: here, so one a member
        // or a Hive said yes to is held to it as well.
        if matches!(&envelope.command, Command::JobStart(start) if start.sandbox.as_ref().is_some_and(pill_proto::sandbox_jobs::JobSandbox::needs_screens_feature)) && !self.offers_feature(pill_proto::sandbox_jobs::SANDBOX_SCREENS_FEATURE) {
            return Err(Rejected::not_allowed(JOB_OS_NOT_OFFERED));
        }
        let mut envelope = envelope;
        // How a thread's View is held, before anything of it is waited for.
        Box::pin(self.publish_kept_off(&mut envelope)).await;
        // Only the member's own message lets a draft of his go.
        if !matches!(envelope.actor, Actor::Member { .. }) {
            drop_draft_clear(&mut envelope.command);
        }
        // A thread's record write carries the hub's word of where its words
        // may have come from (`retention_sources`), never its own.
        crate::retention::stamp(self, &envelope.actor, &envelope.id, &mut envelope.command);
        // Words to a thread naming a file inline, one the hub keeps
        // (`[[pill:att:…]]`) or one on a machine (`[[pill:file:…]]`), go as
        // the message that carries it, so the file reaches the turn whichever
        // way it was sent: the hub looks a kept one up below (`fill_stored`)
        // and reads and keeps one where the sending thread runs
        // (`promote_files`), never trusting the sender. Converted before the
        // record hashes it, the same words always make the same message, so
        // a send told again is answered as it was (`Command::as_sent`).
        // Only for a member or a thread that is no contact's conversation:
        // they alone may send `thread.send_attached`. A contact's
        // conversation sends words alone (`contact_thread_may`); a Sidebar
        // Page (`SIDEBAR_PAGE_SENDS`), a routine's run (`A_RUN_MAY`) and
        // anyone else may send `thread.send` but not the message that
        // carries files, so theirs stays a `thread.send` of words.
        if matches!(envelope.actor, Actor::Member { .. } | Actor::Thread { .. }) && names_inline_file(&envelope.command) && !matches!(self.sender_of(&envelope.actor).await, crate::attachments::Sender::Contact(_)) {
            carry_named_files(&mut envelope.command);
        }
        // A pasted secret is the key store's: one that reached here was not
        // taken out, and is never applied.
        if carries_pasted(&envelope.command) {
            return Err(Rejected::invalid("a pasted secret is kept by the hub, from Settings"));
        }
        if answer_carries_secret(&envelope.command) {
            return Err(Rejected::invalid(pill_proto::ask::SECRET_GIVEN_HOW));
        }
        // A thread's account key, decisions provider's key, or sandbox
        // provider's or sandbox plugin's key names a kept secret it reaches,
        // checked before anything else is said of the name: one missing, out of
        // its reach, the hub's own (by its name, kept for itself, a sign-in it
        // holds) or no secret's name at all is refused in the same words, so
        // none is told from another. The name is trimmed only to be checked:
        // the command is left as sent, so the member's yes sends the one the
        // ask kept.
        if let Actor::Thread { thread } = &envelope.actor {
            if let Some(name) = thread_names_key(&envelope.command) {
                if !self.thread_reaches_kept(thread, name).await? {
                    return Err(Rejected::invalid(KEY_REF_UNKNOWN));
                }
            }
        }
        // A kept secret is named, never pasted in its name's place.
        secret_names_ok(&envelope.command)?;
        // A decisions provider's key, named by anyone but a thread (checked
        // above): never a secret the hub keeps for itself (its own by name,
        // one it chose the name of, a sign-in it holds), which the provider
        // would send to its address. A name no secret is kept under yet is
        // the member's to name.
        if let Command::ProviderAdd(add) = &envelope.command {
            let name = add.key_ref.trim();
            if !matches!(envelope.actor, Actor::Thread { .. }) && !name.is_empty() && self.hub_keeps(name)? {
                return Err(Rejected::invalid(format!("`{name}` is kept by the hub for itself: name another secret for the provider's key")));
            }
        }
        // A provider's GPUs and macOS are the member's, from Settings:
        // never a thread's to turn on, asked or not.
        sizing_by_member_only(&envelope.actor, &envelope.command)?;
        // A member's integration command is held to the levels its
        // manifest offers; anyone else's is the record's to refuse, with
        // nothing of the catalog said. On the heap (`future_sizes`).
        // A thread's call of one (asked of the member, then sent again as him
        // and checked again) is held to the same levels first, so what he is
        // asked is what his yes can do; an access request's answer only from
        // the owner's own assistant thread, the record's to refuse from any
        // other, with nothing of the catalog said.
        if matches!(envelope.actor, Actor::Member { .. }) || self.thread_checks_integration(&envelope).await {
            built_on_heap(|| crate::integrations::check_member_command(self, &envelope.actor, &mut envelope.command)).await?;
        }
        // A routine's integration trigger or gate call is held to the
        // catalog's manifest, whoever sends it: a trigger of its own, a
        // stream or a poll, a filter script only where it takes one, and
        // nothing its blocked subcommands or flags refuse. On the heap
        // (`future_sizes`).
        if matches!(envelope.command, Command::RoutineCreate(_) | Command::RoutinePropose(_) | Command::RoutineUpdate(_) | Command::SettingsPropose(_)) {
            built_on_heap(|| crate::integrations::check_routine_command(self, &envelope.command)).await?;
        }
        default_short_desc(&mut envelope.command);
        // A member's thread at Home that names nothing to run on, with
        // nothing set up (no harness added, no provider or account, no
        // default model): refused in words, so no thread is made that can
        // never run.
        if let (Command::ThreadCreate(create), Actor::Member { .. }) = (&envelope.command, &envelope.actor) {
            let names_nothing = create.project.is_none() && create.role.is_none() && create.model.is_none() && create.harness.is_none() && create.parent.is_none() && create.target.is_none() && create.place.is_none();
            // The same needs `hub.status` says: a harness the hub was given
            // (`PILL_HUB_HARNESS`) is one, but a provider or an account is
            // still needed (an added harness on pill-router, connected and
            // on, has its provider).
            if names_nothing {
                // Small config look-ups (the default model, harnesses,
                // accounts): on the point look-up readers, so a Home
                // `thread.create` never queues behind the shared queue's
                // long reads.
                let needs = self.record.read_fast(|store| store.setup_needs()).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                let needs = crate::reads::setup_needs(needs, self.default_harness.is_some());
                if !needs.is_empty() {
                    return Err(not_set_up(&needs));
                }
            }
        }
        // A Git account's host is its address's, and the secret it signs in
        // with is a Git secret kept for it alone, on that host and address:
        // never another account's, nor one an update would send elsewhere.
        if matches!(envelope.command, Command::GitAccountAdd(_) | Command::GitAccountUpdate(_)) {
            let command = envelope.command.clone();
            self.record
                .read(move |store| Ok(crate::git_setup::git_account_ok(store, &command)))
                .await
                .map_err(|err| Rejected::Failed { error: err.to_string() })?
                .map_err(Rejected::invalid)?;
        }
        // The credential an account names, trimmed as the record writes it
        // (the command itself is left as sent, so a replay still matches):
        // never a name the hub keeps for itself, and a kept secret's name
        // ([`account_credential_checked`]). An account may keep naming the
        // `api:` key it names already, never take another's (or a key it
        // would then send elsewhere), and keeps a name it was given before
        // names were checked. Never a secret the hub kept for itself under
        // a name it chose (a sandbox provider's or an MCP server's key),
        // which the account would send to its address, unless it names it
        // already.
        //
        // A thread's is read against nothing the hub keeps (an account's
        // row, the key store): its key was checked as one it reaches above,
        // and its change is asked of the member, whose yes sends it again
        // as him (`hub_finishes`), every check here run then. Only what the
        // name alone says is checked for it, so nothing of a sealed account
        // or a secret out of its reach is told.
        let thread_door = matches!(envelope.actor, Actor::Thread { .. });
        let named = match &envelope.command {
            Command::AccountAdd(add) => Some(add.credential.as_str()),
            Command::AccountUpdate(update) => update.credential.as_deref(),
            _ => None,
        };
        if let Some(name) = named.map(str::trim) {
            let hub_owns = !thread_door && !name.is_empty() && self.keys.try_hub_owns(name).map_err(|error| Rejected::Failed { error })?;
            let keeps = match &envelope.command {
                Command::AccountUpdate(update) if !thread_door && (api_reserved(name) || hub_owns || (!name.is_empty() && !account_credential_ok(name))) => {
                    let account = update.account.clone();
                    let row = self.record.read(move |store| store.find::<Account>(&account)).await.map_err(failed)?;
                    row.is_some_and(|row| row.credential.trim() == name)
                }
                _ => false,
            };
            account_credential_checked(name, keeps, hub_owns, false)?;
            // A key account added never names a sign-in the hub holds (one
            // no account names any more, let go of with an account that
            // missed it, included): its token would go wherever the key
            // account's address says. As `may_name` refuses it on
            // `account.update`; a sign-in account may take one up
            // (`may_hold`).
            if let (Command::AccountAdd(add), false) = (&envelope.command, thread_door) {
                if add.kind == AccountKind::Key && !name.is_empty() && self.keys.try_holds_sign_in(name).map_err(|error| Rejected::Failed { error })? {
                    return Err(Rejected::invalid(format!("`{name}` holds a sign-in: a key account names a key")));
                }
            }
        }
        // A subscription of a provider the hub knows is given what its
        // descriptor says where the command left it out: its address, the
        // format it speaks, and the models a new account of it serves.
        if let Command::AccountAdd(add) = &mut envelope.command {
            sign_in_from_descriptor(add)?;
        }
        // A sign-in account added names only what it may hold, as one
        // changed does (`may_name`): nothing kept there but its own
        // provider's sign-in (a member's secret, a key, one that does not
        // open, another provider's sign-in are refused), and no other
        // account's or channel's. Its provider is the one the descriptor
        // settled on above. A thread's is weighed on the member's yes.
        if let (Command::AccountAdd(add), false) = (&envelope.command, thread_door) {
            if add.kind == AccountKind::SignIn && !add.serves.own_turns() && (!add.credential.trim().is_empty() || !add.name.trim().is_empty()) {
                self.may_hold_for(&add.name, &add.credential, &add.provider, false).await.map_err(Rejected::invalid)?;
            }
        }
        // The same for an account changed: what it would be after. A
        // thread's is weighed on the member's yes, its row never read here.
        if let (Command::AccountUpdate(update), false) = (&envelope.command, thread_door) {
            if update.format.is_some() || update.address.is_some() {
                let name = update.account.clone();
                let row = self.record.read(move |store| store.find::<Account>(&name)).await.ok().flatten();
                if let Some(row) = row.filter(|a| a.kind == AccountKind::SignIn && !a.serves.own_turns()) {
                    if let Some(descriptor) = crate::providers::registry().find(&row.provider) {
                        let format = update.format.as_deref().unwrap_or(&row.format);
                        let address = update.address.as_deref().unwrap_or(&row.address);
                        descriptor.may_serve(format, address).map_err(Rejected::invalid)?;
                    }
                }
            }
        }
        // A sign-in started or a rollout told again under an id the record
        // took already (a yes the hub finishes after a restart) is answered
        // by the record's first result: what the hub looks at before it is
        // taken is not looked at again, so a check that would answer
        // otherwise now (a release no longer offered, a provider's
        // descriptor changed) never refuses what was done, and its yes is
        // never written as not done. What the hub writes into the command
        // (a sign-in's shape) is still written: the record matches a
        // command told again by what it took, and refuses one changed.
        let told_again = if matches!(envelope.command, Command::AccountSignIn(_) | Command::FleetUpdateStart(_)) {
            let id = envelope.id.to_string();
            self.record.read(move |store| store.recorded(&id)).await.map_err(failed)?
        } else {
            false
        };
        // A hub-run sign-in is not started for an account its provider
        // would not be reached at. A thread's is weighed only against an
        // account it sees as the record does (`reach_seen`: its reach
        // covers the account's, or an open thread and a reach naming
        // nothing sealed): one sealed from it reads as one not there, as
        // the record answers it. Its reach is read first, whatever the
        // name, so how long it takes never tells one there from one not.
        if let Command::AccountSignIn(start) = &mut envelope.command {
            crate::oauth_capture::client_port(start.redirect_port)?;
            let name = start.account.clone();
            let asker = match &envelope.actor {
                Actor::Thread { thread } => Some(thread.clone()),
                _ => None,
            };
            let row = self
                .record
                .read(move |store| {
                    let mine = match &asker {
                        Some(asker) => match store.find::<pill_proto::Thread>(asker.as_str())? {
                            Some(thread) => Some(Some(crate::reach::reaching(store, &thread)?)),
                            None => Some(None),
                        },
                        None => None,
                    };
                    let Some(row) = store.find::<Account>(&name)? else { return Ok(None) };
                    match mine {
                        None => Ok(Some(row)),
                        Some(None) => Ok(None),
                        Some(Some(mine)) => {
                            let seen = mine.covers(&row.reach) || (!mine.sealed() && !crate::scope::names_sealed(store, &row.reach)?);
                            Ok(seen.then_some(row))
                        }
                    }
                })
                .await
                .ok()
                .flatten();
            if let Some(row) = row.filter(|a| a.kind == AccountKind::SignIn && !a.serves.own_turns()) {
                if let Some(descriptor) = crate::providers::registry().find(&row.provider) {
                    if !told_again {
                        descriptor.may_serve(&row.format, &row.address).map_err(Rejected::invalid)?;
                    }
                    // The row says the shape the hub will run, not only the
                    // one asked for: a provider that offers only a code is
                    // signed in with one (and the hub may then hand in its
                    // approval), and one that offers no code in the browser.
                    if start.helper.is_none() {
                        if let Some(shape) = run_shape(&descriptor, start.shape) {
                            start.shape = Some(shape);
                        }
                    }
                }
            }
        }
        // An account made to name another credential: never one that is
        // not its kind's to hold here. A thread's is weighed on the
        // member's yes, its row never read here.
        if let (Command::AccountUpdate(update), false) = (&envelope.command, thread_door) {
            if let Some(credential) = update.credential.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                self.may_name(&update.account, credential).await?;
            }
        }
        // A change of the usage settings the usage store would refuse is
        // refused before the record takes it (or asks the member about
        // it), so the two never get out of step.
        if let Command::UsageSetSettings(set) = &envelope.command {
            self.usage.check(&set.change).map_err(Rejected::invalid)?;
        }
        // A rollout is only of a release the hub verified: signed by the
        // pinned root, of the workspace's channel, not older than the hub.
        if let (Command::FleetUpdateStart(start), false) = (&envelope.command, told_again) {
            if let Some(fleet) = self.places.fleet.get() {
                let ws = self.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                if let Some(ws) = ws.filter(|ws| ws.fleet.as_ref().is_none_or(|f| !matches!(f.state, pill_proto::fleet::RolloutState::Rolling | pill_proto::fleet::RolloutState::Paused))) {
                    fleet.check_start(start.version.as_deref(), start.include_hub, &ws).await.map_err(Rejected::invalid)?;
                }
            }
        }
        // A harness's sign-in or update on a machine, or a View's sign-in
        // let go: refused before the record takes it (or asks the member
        // about it) where the hub would refuse it, a thread's held to who
        // may send one, and an update sent by a member who is not the
        // workspace's owner (`sign_in_tools::check`).
        if crate::sign_in_tools::ours(&envelope.command) {
            built_on_heap(|| crate::sign_in_tools::check(self, &envelope.actor, &envelope.command)).await?;
        }
        // A card's approval link goes in the words of a new message alone;
        // and one pasted in the In-app chat, whose agent would read it, is
        // taken out, as one heard on a line is.
        if let Some(why) = crate::cards::approve_link::refused_first(&envelope.command) {
            return Err(Rejected::invalid(why));
        }
        if let Command::ChannelInAppSend(send) = &mut envelope.command {
            if let std::borrow::Cow::Owned(clean) = crate::cards::approve_link::without_links(&send.text) {
                send.text = clean;
            }
        }
        // A workspace routine's run writes on no channel: refused here,
        // before anything of it (an attachment above all) is kept, as the
        // record would refuse it.
        if let (Actor::Thread { thread }, Command::ChannelSend(_) | Command::ChannelReact(_) | Command::ChannelEdit(_) | Command::ChannelUnsend(_) | Command::ChannelLocationRequest(_)) = (&envelope.actor, &envelope.command) {
            let id = thread.clone();
            let routine = self.record.read(move |store| crate::tools::workspace_routine(store, &id)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
            if routine {
                return Err(Rejected::not_allowed(pill_record::WORKSPACE_ROUTINE_CHANNEL_REFUSED));
            }
        }
        // What another line's item waits on is that line's to say: refused
        // here for a worker (`item_waits_its_own`), before the record.
        built_on_heap(|| self.item_waits_its_own(&envelope)).await?;
        // A note left on a deliverable's head, or a pin of it, while it has
        // no revision yet: its first committed from its bytes now (best
        // effort), so the note or pin names a real revision. On the heap
        // (`future_sizes`).
        built_on_heap(|| self.first_revisions_before(&envelope.actor, &envelope.command)).await;
        // A commit naming no head, sent before the hub gave its deliverable
        // a first revision: built on that one.
        built_on_heap(|| crate::deliverables::build_on_initial_revision(self, &envelope.id, &envelope.actor, &mut envelope.command)).await;
        // What a member pasted to finish a sign-in the hub holds is kept
        // here; the record is told only that it was handed in.
        let held = self.take_sign_in(&mut envelope).await?;
        // Trading its code, and making it ready, may take minutes: called off
        // or started again by the time the record is told, it changes nothing
        // of the sign-in that waits now.
        if let Some((account, _, _, under_way)) = &held {
            envelope.expect.push(Expect { row: RowRef::new(RowKind::SignIn, account.clone()), rev: under_way.rev });
        }
        // A page's content is kept here; the record is given where.
        // Kept, as a reader's text is, once the call is begun
        // ([`crate::record::begin_call`]).
        if matches!(envelope.command, Command::PageCreate(_) | Command::PageAddVersion(_) | Command::ConnectionMake(_) | Command::ConnectionUpdate(_)) {
            crate::record::begin_call().await;
        }
        self.keep_page(&mut envelope.command)?;
        // So is a reader's text.
        self.keep_reader(&mut envelope.command)?;
        // A View from a thread on a turn that goes back to the hub's local
        // key: refused before its file is read or any machine is asked.
        Box::pin(self.publish_held(&envelope)).await?;
        // A View published from a file in the thread's folder (`path`):
        // read as it is into `html` first, so it is linted, checked against
        // `expected_sha256` and staged exactly as inline `html` would be.
        Box::pin(self.read_sidebar_page_path(&envelope.actor, &mut envelope.command)).await?;
        // A View's dataset from a file (`path`) or a kept one
        // (`attachment`): read into `data`, so it is held to its size and
        // staged exactly as inline `data` would be.
        built_on_heap(|| self.read_dataset_source(&envelope.actor, &mut envelope.command)).await?;
        // A View's own icon, once its sender may touch the page: its file
        // read, its picture found, its brand one there is, its SVG written
        // again from its shapes alone.
        let page_icon = Box::pin(self.settle_page_icon(&envelope.actor, &mut envelope.command)).await?;
        // So is a sidebar page's: its bundle linted, its scripts and its
        // datasets checked and hashed off the runtime, the record given
        // their hashes alone; the bytes are written once it took them.
        // Told where the thread that publishes it runs, which only the hub
        // knows.
        let runs = match (envelope.actor.thread(), &envelope.command, self.files.get()) {
            (Some(thread), Command::SidebarPageUpsert(_), Some(files)) => built_on_heap(|| files.runs_in(&self.record, thread)).await.map_err(|error| Rejected::Failed { error })?,
            _ => Default::default(),
        };
        let staged = crate::sidebar_pages::stage_sent(&self.record, &self.sidebar_pages, Some(&envelope.id), &envelope.actor, &mut envelope.command, runs).await?;
        // A new bundle smoke checked, new actions preflighted on their nodes,
        // before the record publishes them. Never one it took before, which
        // it only answers again.
        if let Some(staged) = staged.as_ref().filter(|staged| !staged.told_again()) {
            crate::record::begin_call().await;
            crate::sidebar_page_actions::before_publish(self.page_actions.get(), &self.record, &envelope.actor, &envelope.shown, &envelope.command, staged).await?;
        }
        // So is a picture's.
        self.keep_picture(&envelope.actor, &mut envelope.command).await?;
        // A wiki's picture too: read from the thread's machine or sent in
        // base64, found out by its bytes and kept by its hash; the record is
        // given where, what and how large, never the bytes. A kept file the
        // member made it of is let go only once the record took it.
        let promotion = self.keep_wiki_asset(&envelope.id.to_string(), &envelope.actor, &mut envelope.command).await?;
        // A skill's files: checked and kept by their hash, the record given
        // each file's path, hash, size and bit (`kept`), never the bytes.
        // Kept, and an MCP server's secrets settled in the key store, once
        // the call is begun ([`crate::record::begin_call`]).
        if matches!(envelope.command, Command::SkillCreate(_) | Command::SkillPutFiles(_) | Command::McpServerAdd(_) | Command::McpServerUpdate(_)) {
            crate::record::begin_call().await;
        }
        let skill_id = envelope.id.to_string();
        built_on_heap(|| self.keep_skill_files(&skill_id, &envelope.actor, &mut envelope.command)).await?;
        // An MCP server's secrets named without a value pasted: each one
        // kept, a change's given the one the server keeps for its name.
        built_on_heap(|| self.settle_mcp_secrets(&envelope.actor, &mut envelope.command)).await?;
        // A file uploaded for a message is kept here; the record is given
        // what was kept. A message naming kept files is given what the hub
        // keeps of each, never what its sender says of them.
        // A piece of a file sent in pieces, with more to follow, is held
        // here and answered at once: the record hears of the file only
        // once its last piece is in.
        if let Some(held) = self.keep_attachment(&envelope.id.to_string(), &envelope.actor, &mut envelope.command).await? {
            return Ok(Settling::Answered(Box::new(held)));
        }
        // Held until the record took (or refused) it: see `answering`.
        let answering = match answering {
            Some(held) => held,
            None => self.hold_asks(&envelope.command).await,
        };
        // On the heap: its checks of a thread's files stay out of
        // `apply_now`'s future (`future_sizes`).
        built_on_heap(|| self.fill_stored(&envelope.actor, &mut envelope.command)).await?;
        // What a role runs on is a member's to choose: only a project he
        // makes himself is given the default here. A thread's is asked of
        // him, its team filled by the record as it is
        // (`reduce::project::staffed`).
        let by_member = matches!(envelope.actor, Actor::Member { .. });
        if let (Command::ProjectCreate(project), true) = (&mut envelope.command, by_member) {
            if project.hive.is_none() || project.workhorse.is_none() {
                if let Some(default) = self.default_model().await {
                    project.hive.get_or_insert_with(|| default.clone());
                    project.workhorse.get_or_insert(default);
                }
            }
        }
        // A shipped harness added with no source of its own, where the
        // record holds nothing of a member's for it (no row, as removed then
        // added again; or a bare available one): given its shipped settings
        // beneath those given, never a bare row that runs without its home,
        // tools or install. Told again, the shape it may have been taken in
        // first is kept, should the record refuse this one as reused.
        let mut told_again_as = self.hydrate_harness_add(&envelope.id, &mut envelope.command).await?;
        // An OpenCode config its runs through the gateway could not start
        // on: refused now, not at the next run. On the heap (`future_sizes`).
        if matches!(&envelope.command, Command::HarnessSet(_) | Command::HarnessAdd(_)) {
            built_on_heap(|| self.refuse_unread_opencode_config(&envelope.id, &envelope.command)).await?;
        }
        // A Codex config saved with nothing said of its remote feature
        // gates: switched off from this save on, not the hub's next start.
        // Told again, as above. On the heap (`future_sizes`).
        if matches!(&envelope.command, Command::HarnessSet(set) if set.harness == "codex") {
            told_again_as = built_on_heap(|| self.switch_codex_gates_off(&envelope.id, &mut envelope.command)).await?;
        }
        // A sandbox provider, a channel or a Git account removed, or its
        // key changed: the hub-named secrets it alone used are dropped once
        // the record took it. What every row names before is noted first.
        // An answer is weighed by what its asks would apply on a yes
        // (`drops_secrets`): most apply nothing that names a secret, and
        // skip both reads of every row that may.
        // One that may drop none is watched for after all (`event_may_drop_secrets`).
        let may_drop = self.drops_secrets(&envelope.command).await;
        let named_before = if may_drop {
            match self.hub_secret_refs().await {
                Ok(named) => Some(named),
                Err(err) => {
                    eprintln!("pill-hub: what every row names could not be read before `{}`, so no secret the hub named is dropped after it: {err}", envelope.command.name());
                    None
                }
            }
        } else {
            None
        };
        // An account removed: what the hub kept for it alone goes with it.
        let removing = match &envelope.command {
            Command::AccountRemove(pill_proto::command::OnAccount { account: name }) | Command::ApiProviderRemove(pill_proto::command::OnApiProvider { name }) => {
                let name = name.clone();
                self.record.read(move |store| store.find::<Account>(&name)).await.ok().flatten()
            }
            _ => None,
        };
        // An API provider's key rotated under a new name: the old one, the
        // hub's, goes once nothing names it.
        let rotated_from = match &envelope.command {
            Command::ApiProviderUpdate(update) if update.credential.is_some() => {
                let name = update.name.clone();
                self.record.read(move |store| store.find::<Account>(&name)).await.ok().flatten()
            }
            _ => None,
        };
        // A token's digest, a plugin's fields, a sandbox stopped: what only
        // the hub can give a command before the record sees it. Nothing of
        // it is done for a command told again (the record answers with its
        // first result), on a copy of the hub that moved away, or for a
        // caller who is not a member.
        // A thread's command the hub acts on first, applied at once by the
        // record on the member's direct word: acted on now, as for him.
        let mut direct_applied = false;
        let minted = if crate::places::acts_before(&envelope.command) {
            let id = envelope.id.to_string();
            let again = self.record.read(move |store| store.recorded(&id)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
            if again {
                None
            } else {
                let moved = self.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.ok().flatten().and_then(|w| w.moved_to);
                if let Some(to) = moved {
                    return Err(Rejected::not_allowed(format!("the hub moved to {to}: this copy takes no more commands")));
                }
                // Minted, stopped or filled by the hub: begun first
                // ([`crate::record::begin_call`]).
                match &envelope.actor {
                    Actor::Member { .. } => {
                        crate::record::begin_call().await;
                        places_before(&self.places, &mut envelope.command).await?
                    }
                    // A server a thread attaches runs unasked where its
                    // integration profile lets it (`setting::by_thread`): its
                    // token is minted now, after what the hub fills is
                    // blanked, so the thread says none of it. Asked of the
                    // member instead, his yes mints another, and this one's
                    // digest lets nothing in.
                    Actor::Thread { .. } if matches!(envelope.command, Command::AgentNodeAttach(_)) => {
                        blank_what_the_hub_fills(&mut envelope.command);
                        crate::record::begin_call().await;
                        places_before(&self.places, &mut envelope.command).await?
                    }
                    // A thread's is done now only on the member's direct word,
                    // never one of the hard floor (a join token, a pairing
                    // link, the hub moved, a node's key): the record applies
                    // it as him (`setting::by_thread`). Otherwise the record
                    // asks the member, and his yes sends it again as him,
                    // when the hub acts (`finish_approved`).
                    Actor::Thread { thread } if pill_proto::thread_may_send(envelope.command.name()) => {
                        blank_what_the_hub_fills(&mut envelope.command);
                        let thread = thread.clone();
                        if !pill_proto::hard_floor_always_asked(&envelope.command) && self.thread_direct_auth(&thread, &envelope.command).await.is_some() {
                            direct_applied = true;
                            // Said to the record, which weighs the word
                            // again: it may have come or gone since.
                            envelope.shown = Shown::HubActed;
                            crate::record::begin_call().await;
                            places_before(&self.places, &mut envelope.command).await?
                        } else {
                            envelope.shown = Shown::HubHeldOff;
                            None
                        }
                    }
                    _ => return Err(Rejected::MembersOnly { command: envelope.command.name().to_owned() }),
                }
            }
        } else {
            None
        };
        // A fork's conversation is copied into its new thread before the
        // record makes the thread, so it is never seen empty.
        let forked = self.fork_first(&mut envelope).await?;
        // A rewind's files are put back on its node before the record is
        // told: a refusal or failure there leaves the conversation as it was.
        // The thread stays held until the record has it.
        let rewinding = Box::pin(self.rewind_first(&mut envelope)).await?;
        // The files an ask shows by their paths, read now and kept with it:
        // the last step before the record, so nothing refused after it
        // leaves one behind; forgotten below if the record does not take
        // it as new.
        let ask_kept = self.keep_ask_media(&envelope.id.to_string(), &envelope.actor, &mut envelope.command).await?;
        // The files a thread's message names by their paths where it runs,
        // read there and kept, so the receiving thread is given each as a
        // file the hub keeps: the last step before the record too, and
        // forgotten below if the record does not take the message as new.
        let promoted_now = self.promote_files(&envelope.id.to_string(), &envelope.actor, &mut envelope.command).await?;
        Ok(Settling::Settled(Box::new(Settled {
            envelope,
            held,
            staged,
            page_icon,
            promotion,
            answering,
            told_again_as,
            may_drop,
            named_before,
            removing,
            rotated_from,
            direct_applied,
            minted,
            forked,
            rewinding,
            ask_kept,
            promoted_now,
        })))
    }

    /// `record_and_after_unboxed`, on the heap: the record's own future
    /// and what follows from its answer leave the stack before `beside`.
    fn record_and_after<'f, 'a: 'f>(&'a self, settled: Settled, writing: &'f mut Option<Writing<'a>>) -> OnHeap<'f, Result<Taken, Rejected>> {
        Box::pin(self.record_and_after_unboxed(settled, writing))
    }

    /// The command told to the record, and what the hub does once it
    /// answered (or refused), up to what `beside` does. Call only through
    /// `record_and_after`.
    ///
    /// `writing`: held by a caller that wrote a secret to `keys.db` for the
    /// command, and left with it, which may have something to put back or to
    /// drop by what the record said; but let go of here before sandbox
    /// providers' plugins are asked (`places::asks_plugins_after`), as there
    /// is nothing of either by then. A command that may leave a secret with
    /// no row naming it takes it here itself, where its caller holds none,
    /// until that secret is dropped: a move copies the row and its secret
    /// both, or neither.
    async fn record_and_after_unboxed<'a>(&'a self, settled: Settled, writing: &mut Option<Writing<'a>>) -> Result<Taken, Rejected> {
        let Settled { envelope, held, staged, page_icon, promotion, answering, told_again_as, may_drop, named_before, removing, rotated_from, direct_applied, minted, forked, rewinding, ask_kept, promoted_now } = settled;
        // What the ask an update changes shows of the files kept for asks,
        // before it: what it no longer shows after is noted to be let go.
        // On the heap, as `keep_ask_media` is (`future_sizes`).
        let ask_shown_before = Box::pin(self.ask_shown_before(&envelope.command)).await;
        // The kept files it names are not let go of from here until they are
        // marked below (a squashed autosave's upload, `forget_squashed`).
        // Before the copies below are made: one kept across this wait and
        // the record's too would be held for good (`future_sizes`).
        let holding = built_on_heap(|| hold_named(&envelope.command)).await;
        let (id, actor, mut command) = (envelope.id.to_string(), envelope.actor.clone(), envelope.command.clone());
        let device = device_of(&envelope.shown);
        let again = told_again_as.map(|told| Envelope { command: told, ..envelope.clone() });
        // A View's icon read from a file: kept now, so whoever hears of it
        // finds it, and let go of below if the record refuses it.
        let page_icon = match page_icon {
            Some(bytes) => built_on_heap(|| self.keep_page_icon(bytes)).await?,
            None => None,
        };
        // What the profile of a Git account it may remove, itself or by his
        // yes to a thread's ask, leaves on its machines: read while the
        // profile is there to say who may be told of it.
        let leaving = if may_drop && (matches!(command, Command::GitAccountRemove(_)) || !drops_secrets_direct(&command)) {
            built_on_heap(|| crate::integrations::leaving_with_git_account(self, &command)).await
        } else {
            crate::integrations::Renaming::default()
        };
        // One of them gone already: refused here, never told to the record,
        // and what was kept for the command is let go of below. So is one
        // that may drop a secret while the hub is copied, or once it moved.
        let own = writing.is_none() && (named_before.is_some() || removing.is_some() || rotated_from.is_some());
        let ready = match built_on_heap(|| self.named_still_kept(&id, &actor, &command)).await {
            Ok(()) if own => self.vault_writing().await.map(|held| *writing = Some(held)),
            ready => ready,
        };
        let mut applied = match ready {
            // On the heap: a rewind's is applied with its hold, the files put
            // back again should the record refuse it.
            Ok(()) => Box::pin(self.apply_rewound(rewinding, envelope)).await,
            Err(gone) => Err(gone),
        };
        // Refused after all, or answered from an earlier try (its thread
        // another id, or none): the copy no row names is dropped. A
        // `Rejected::Failed` keeps it: the record may have made the thread
        // and lost only its answer, and a drop is never undone.
        if let Some(dest) = &forked {
            if fork_copy_unnamed(&applied, dest) {
                self.transcripts.forget(dest);
            }
        }
        // A shipped harness's add, or a Codex config's save, told again and
        // refused as another command under its id: the record took it in
        // its other shape the first time (filled, or as it came), and is
        // answered from that.
        if let (Some(again), Err(Rejected::IdReused { .. })) = (again, &applied) {
            command = again.command.clone();
            applied = self.record.apply(again).await;
        }
        // What the command left with no row that names it is dropped with the
        // record's answer, before a move may copy one without the other.
        if matches!(&applied, Ok(done) if !done.replayed) {
            Box::pin(self.drop_what_it_left(command.name(), removing, rotated_from, named_before)).await;
        }
        if own {
            *writing = None;
        }
        // A `Rejected::Failed` keeps it, as a fork's copy: the record may have
        // taken it and lost only its answer.
        if let Some(at) = page_icon {
            let taken = !matches!(&applied, Err(why) if !matches!(why, Rejected::Failed { .. }));
            let pictures = self.pictures.clone();
            tokio::task::spawn_blocking(move || pictures.settle(&at, taken)).await.map_err(failed)?;
        }
        // Acted on first on the member's direct word, then refused: what the
        // hub did stands with no line of it in the record, so it is said here.
        if let (true, Err(why)) = (direct_applied, &applied) {
            eprintln!("pill-hub: `{}` from a thread was taken up at the member's direct word, and the hub may have done its part, then the record refused it: {why}", command.name());
        }
        drop(answering);
        // A pull request just tied is read from its forge before this
        // answers: the caller's next call stands on its head branch.
        built_on_heap(|| self.read_tied_pr(&actor, &command, &applied)).await;
        // The files kept for an ask the record refused, or answered from an
        // earlier try (which named its own): let go, so none is left that
        // no ask names.
        if !ask_kept.is_empty() && !matches!(&applied, Ok(done) if !done.replayed) {
            if let Some(stores) = self.stores.get() {
                self.forget_kept(stores, &ask_kept).await;
            }
        }
        // The files kept for a message the record refused, or answered from
        // an earlier try (which kept its own): let go, so none is left that
        // no message carries.
        if !promoted_now.is_empty() && !matches!(&applied, Ok(done) if !done.replayed) {
            if let Some(stores) = self.stores.get() {
                self.forget_kept(stores, &promoted_now).await;
            }
        }
        // Taken as new: the files kept for asks that the ask no longer
        // shows (replaced by an update, or a draft merged into another ask
        // without them) are noted, to be let go once nothing names them.
        if let Ok(done) = &applied {
            if !done.replayed && matches!(command, Command::AskRaise(_) | Command::AskUpdate(_)) {
                Box::pin(self.note_ask_media_dropped(&command, &done.output, ask_shown_before, &ask_kept)).await;
            }
        }
        // An MCP server added, changed, opened or closed, or removed: every
        // host is sent what it runs now, where that changed (a server moved
        // from one host to another changes both).
        // So is an Integration's connection, profile, access or grant changed
        // (Bridge 1: its MCP server is one of the hub's).
        if applied.is_ok() && (matches!(command, Command::McpServerAdd(_) | Command::McpServerUpdate(_) | Command::McpServerSetAccess(_) | Command::McpServerRemove(_)) || command.name().starts_with("integration.")) {
            if let Some(mcp) = self.mcp.get() {
                mcp.refresh_soon();
            }
        }
        // A sidebar page's bytes, written only now the record took them: a
        // refused command leaves nothing behind.
        if let (Some(staged), Ok(_)) = (staged, &applied) {
            if !staged.is_empty() {
                match tokio::task::spawn_blocking(move || staged.commit()).await {
                    Ok(Ok(())) => {}
                    Ok(Err(why)) => eprintln!("pill-hub: a sidebar page's bytes were not kept after the record took `{id}`: {why}"),
                    Err(why) => eprintln!("pill-hub: a sidebar page's bytes were not kept after the record took `{id}`: {why}"),
                }
            }
        }
        // What becomes of the files a command named is decided by what the
        // record did with it, never before: sent files are marked sent,
        // carried into a project only once taken, and a member's upload
        // made a wiki's picture is noted and let go only once kept as one.
        let carried = carried_by(&command);
        if promotion.is_some() || !carried.is_empty() {
            self.after_files(&id, &actor, &applied, carried, promoted_by(&command), promotion).await;
        }
        // An outward draft's files are sent once its ask is answered: marked
        // so as the record takes the ask, so none is let go of before.
        if applied.is_ok() {
            built_on_heap(|| self.mark_drafted(&command)).await;
        }
        drop(holding);
        // A file kept for an upload the record did not take as new (two
        // tries under one id raced past `recorded`, and this one was
        // answered with the first's file; or it was refused): let go, so
        // nothing is left that no id names.
        if let Command::AttachmentUpload(pill_proto::command::AttachmentUpload { kept: Some(kept), .. }) = &command {
            if !matches!(&applied, Ok(done) if !done.replayed) {
                if let Some(stores) = self.stores.get() {
                    self.forget_kept(stores, std::slice::from_ref(&kept.id)).await;
                }
            }
        }
        // A rollout started or resumed (by the member, or a thread on his
        // direct word): it starts now, not at the next tick.
        if let (Command::FleetUpdateStart(_) | Command::FleetUpdateResume(_), Ok(done)) = (&command, &applied) {
            if !done.replayed && matches!(done.output, pill_proto::Output::Done) {
                if let Some(fleet) = self.places.fleet.get() {
                    fleet.wake();
                }
            }
        }
        // A rollout called off: what is under way on the nodes is called
        // off now, not at the next tick.
        if let (Command::FleetUpdateCancel(_), Ok(done)) = (&command, &applied) {
            if !done.replayed && matches!(done.output, pill_proto::Output::Done) {
                if let Some(fleet) = self.places.fleet.get() {
                    fleet.wake();
                }
            }
        }
        // Auto-update, its schedule or the downloads ahead of it changed (by the member, or his yes to a thread's ask,
        // sent again as him: `hub_finishes`): an update already offered is
        // looked at now, not at the next tick.
        if let (Command::WorkspaceSetAutoUpdate(_), Ok(done)) = (&command, &applied) {
            if !done.replayed && matches!(done.output, pill_proto::Output::Done) {
                if let Some(fleet) = self.places.fleet.get() {
                    fleet.wake();
                }
            }
        }
        // The workspace switched release tracks: the new channel's release
        // and What's New are looked for now.
        if let (Command::WorkspaceSetReleaseChannel(_), Ok(done)) = (&command, &applied) {
            if !done.replayed && matches!(done.output, pill_proto::Output::Done) {
                if let Some(fleet) = self.places.fleet.get().cloned() {
                    tokio::spawn(async move { fleet.channel_switched().await });
                }
            }
        }
        // Never done for a thread without the member: what the hub acts on
        // first is only ever asked of him.
        // An Agent-Managed node's attach alone runs unasked, where its
        // integration profile allows it: the record checks that itself
        // (`places::agent_node_attach` refuses a thread's otherwise).
        if let (Actor::Thread { .. }, Ok(done)) = (&actor, &applied) {
            let unasked_attach = matches!(command, Command::AgentNodeAttach(_)) && matches!(done.output, pill_proto::Output::Enrollment { .. });
            let raised = matches!(done.output, pill_proto::Output::Raised { .. });
            // Acted on first on the member's direct word, then asked of him
            // after all: the record refuses that itself (`Shown::HubActed`),
            // so this is a tripwire. What the hub did is never passed off as
            // waiting for his yes, nor asked of him twice.
            if direct_applied && raised && !done.replayed {
                eprintln!("pill-hub: `{}` from a thread was acted on at the member's direct word, then asked of him: {:?}", command.name(), done.output);
                return Err(Rejected::Conflict { reason: format!("`{}` from a thread was acted on at the member's direct word, but the record then asked him all the same: his word no longer holds for it. That ask is open, so raise no other", command.name()) });
            }
            // A sandbox provider's job ceilings as they are already: the
            // record skips them (`places::linux_sizing_is_so`), with nothing
            // to ask of him and nothing done. Never one that names a key too.
            let sized_already = matches!(&command, Command::SandboxProviderUpdate(a) if a.sets_linux_sizing() && a.credential.is_none() && a.key.is_none()) && matches!(done.output, pill_proto::Output::Skipped { .. });
            let asked_anyway = !unasked_attach && !sized_already && (pill_proto::hard_floor_always_asked(&command) || !direct_applied);
            if pill_proto::hub_acts_first(&command) && !raised && asked_anyway {
                eprintln!("pill-hub: `{}` from a thread was not asked of the member: {:?}", command.name(), done.output);
                return Err(Rejected::Conflict { reason: format!("`{}` from a thread is the member's to allow, and it was not asked of him: nothing was given", command.name()) });
            }
        }
        // What was written for it is the record's now, with nothing to put
        // back: a move, or a change of the Vault password, never waits for the
        // plugins asked next.
        if matches!(&applied, Ok(done) if !done.replayed && crate::places::asks_plugins_after(&command, &done.output)) {
            *writing = None;
        }
        // The token, once, in the first answer alone.
        let applied = match applied {
            Ok(done) if !done.replayed => Ok(self.places.after(&command, minted, done).await),
            Err(Rejected::Expect { current }) => Err(overtaken(held.as_ref(), current)),
            other => other,
        };
        // Told again (its answer was lost, or keeping it failed after the
        // record took it), it is kept now: `hold_sign_in` acts only while
        // the sign-in is still with the hub, so it is never kept twice.
        // With its provider no more (`under_way`) only once the record says it
        // is handed in: until then the same code pasted again is refused.
        if let (Some((account, held, plan, under_way)), Ok(taken)) = (held, &applied) {
            self.hold_sign_in(&id, &account, held, plan, &under_way.started, taken).await?;
        }
        // A tripwire: a command weighed as dropping no secret that took a
        // row naming one away, or changed what it names (a cascade, or a
        // setting the gate does not know), says so, rather than leaving a
        // secret the hub named kept unseen with nothing naming it.
        if let (false, Ok(done)) = (may_drop, &applied) {
            if !done.replayed {
                let kinds: Vec<&str> = done.events.iter().filter(|event| event_may_drop_secrets(event)).map(|event| event.kind.as_str()).collect();
                if !kinds.is_empty() {
                    eprintln!("pill-hub: `{}` was weighed as dropping no secret the hub named, yet it made {}: a secret it named may be kept with nothing naming it", command.name(), kinds.join(", "));
                }
            }
        }
        // A channel removed, or moved to another plugin: a pairing waiting
        // on it is over, and the link it gave out claims nothing.
        if applied.as_ref().is_ok_and(|done| !done.replayed) && pairing_ended(&command) {
            self.end_pairing_of(&command).await;
        }
        // A Git account removed, by whatever command did it, takes the
        // profile made for it: what that left on its machines is wiped, as
        // any removed profile's is. So is what its owner's own profile left on
        // a machine it is moved off, as an account is tied to it or removed.
        if let Ok(done) = &applied {
            crate::integrations::spawn_git_account_wipes(self, done, leaving);
        }
        // A skill deleted, or its files changed (by the member's command or
        // his yes to a thread's ask): files no live skill names any more are
        // let go once past their grace.
        if let Ok(done) = &applied {
            if !done.replayed && done.events.iter().any(|event| matches!(event.kind, pill_proto::EventKind::SkillDeleted | pill_proto::EventKind::SkillFilesPut)) {
                // On its own: the sweep reads the record and the folder,
                // and the command's answer never waits on it. A burst of
                // changes runs one sweep at a time.
                crate::skills::sweep_skill_blobs_soon(&self.record, &self.skill_blobs);
            }
        }
        // pill-router disconnected, by whatever command did it (the member's
        // `pill_router.disconnect`, or his yes to a thread's ask, which the
        // record applies in `ask.answer`): its key goes with it. A
        // disconnect asked again once disconnected (a skip) lets go of a key
        // a failed drop left behind too. Never for an ask only raised: the
        // key stays until the member says yes. Never for a command told
        // again, nor for a connect or an update, which never disconnects
        // and holds the turn this waits for (`pill_router_rekeyed`).
        if let Ok(done) = &applied {
            let disconnected = done.events.iter().any(|event| event.kind == pill_proto::EventKind::PillRouterSet && event.detail.is_null());
            let again = matches!(command, Command::PillRouterDisconnect(_)) && matches!(done.output, pill_proto::Output::Skipped { .. });
            if !done.replayed && (disconnected || again) && !matches!(command, Command::PillRouterConnect(_) | Command::PillRouterUpdate(_)) {
                built_on_heap(|| self.let_go_of_disconnected_pill_router_key()).await;
            }
        }
        // A View archived, deleted, moved, republished or reverted, or the
        // walls and approvals its member sees it under moved: its contract
        // leases let go and their members' devices told, whatever command
        // did it. (Every lease is checked against the record again on each
        // read, so one this misses still serves nothing stale.)
        if let Ok(done) = &applied {
            if !done.replayed {
                let at = self.clock.now();
                built_on_heap(|| self.view_contracts.after_events(&self.record, Some(&self.lines), &done.events, at)).await;
            }
        }
        // A key of a View's store changed (written, not the same value
        // again, never told again): the devices that show it are told now.
        if let (Command::SidebarPageStoreSet(set), Ok(done)) = (&command, &applied) {
            let written = done.events.iter().find(|event| event.kind == pill_proto::EventKind::SidebarPageStoreSet).map(|event| event.at);
            if let (false, Some(at)) = (done.replayed, written) {
                // On the heap: this frame is on every command's path.
                built_on_heap(|| self.store_changed(&actor, set, &done.output, at)).await;
            }
        }
        Ok((id, actor, command, applied, device))
    }

    /// The secrets a command the record just took left with no row naming
    /// them: an account's removed, a provider's key rotated, and any the hub
    /// named itself. Under [`WayIn::vault_writing`], held since before the
    /// record was told.
    async fn drop_what_it_left(&self, after: &str, removed: Option<Account>, rotated_from: Option<Account>, named_before: Option<std::collections::BTreeSet<String>>) {
        for account in removed.iter().chain(&rotated_from) {
            self.let_go_of(account).await;
        }
        if let Some(before) = named_before {
            self.drop_unnamed_secrets(&before, after).await;
        }
    }

    /// What is handed in to finish a sign-in, taken out of the command.
    /// For an account the hub holds (a sign-in that serves any turn), sent
    /// by a member with something pasted: what to keep, read and checked
    /// now. In every case the command goes on to the record with no secret
    /// in it: what was pasted is replaced by a word saying it was, and what
    /// renews it is dropped.
    async fn take_sign_in(&self, envelope: &mut Envelope) -> Result<Option<Handed>, Rejected> {
        let Command::AccountFinishSignIn(finish) = &mut envelope.command else { return Ok(None) };
        // What was pasted handed to a sign-in the hub holds: begun first
        // ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        let beside = crate::signed_in::Beside {
            refresh_token: finish.refresh_token.take(),
            expires_at: finish.expires_at.take(),
            token_url: finish.token_url.take(),
            client_id: finish.client_id.take(),
        };
        let pasted = finish.pasted.as_deref().map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned);
        let gave_more = beside.refresh_token.is_some() || beside.expires_at.is_some() || beside.token_url.is_some() || beside.client_id.is_some();
        let Some(pasted) = pasted else {
            if gave_more {
                return Err(Rejected::invalid("a refresh token, an expiry or a token URL goes with what was pasted"));
            }
            // What a helper caught is never turned into a token for a
            // sign-in the hub holds, except the return of a flow the hub
            // runs itself: taken, it would wait with the hub for good.
            // Refused, and the member pastes instead.
            let caught = finish.caught.as_deref().map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned);
            // Nothing handed in, by the member: the return one of their
            // machines caught, where one did.
            if caught.is_none() && matches!(envelope.actor, Actor::Member { .. }) && self.oauth_capture.came(&finish.account) {
                let handed = built_on_heap(|| self.finish_caught(&finish.account)).await?;
                if handed.is_some() {
                    finish.caught = Some(HANDED_IN.to_owned());
                }
                return Ok(handed);
            }
            if let Some(caught) = caught {
                let name = finish.account.clone();
                let account = self.record.read(move |store| store.find::<Account>(&name)).await.ok().flatten();
                if let Some(account) = account.filter(|a| a.kind == AccountKind::SignIn && !a.serves.own_turns()) {
                    let descriptor = crate::providers::registry().find(&account.provider).filter(|d| crate::oauth::runs(d));
                    let flow = self.flow(&account.name);
                    return match (descriptor, flow) {
                        (Some(descriptor), Some(flow)) => {
                            self.may_sign_in_over(&account).await.map_err(Rejected::invalid)?;
                            descriptor.may_serve(&account.format, &account.address).map_err(Rejected::invalid)?;
                            let handed = self.finish_handed(&account, &descriptor, &flow, &caught).await?;
                            Ok(Some(handed))
                        }
                        _ => Err(Rejected::invalid("a sign-in the hub holds is finished with what the provider shows: paste the token or the auth file")),
                    };
                }
            }
            return Ok(None);
        };
        finish.pasted = Some(HANDED_IN.to_owned());
        if !matches!(envelope.actor, Actor::Member { .. }) {
            return Ok(None);
        }
        let name = finish.account.clone();
        let account = self.record.read(move |store| store.find::<Account>(&name)).await.ok().flatten();
        let Some(account) = account.filter(|a| a.kind == AccountKind::SignIn && !a.serves.own_turns()) else {
            if gave_more {
                return Err(Rejected::invalid("only a sign-in the hub holds keeps a refresh token"));
            }
            return Ok(None);
        };
        // Refused before the record hears of it, when its credential's name
        // is not the account's own to write.
        self.may_sign_in_over(&account).await.map_err(Rejected::invalid)?;
        let descriptor = crate::providers::registry().find(&account.provider);
        // Nothing is kept for an account its token would leave its provider from.
        if let Some(descriptor) = &descriptor {
            descriptor.may_serve(&account.format, &account.address).map_err(Rejected::invalid)?;
            // One signed in at its provider alone (Muse Code's): nothing pasted is taken.
            if !descriptor.allow_paste {
                return Err(Rejected::invalid(format!("{} is signed in with the code its sign-in shows, on the provider's page: nothing is pasted", descriptor.name)));
            }
        }
        // The address a hub-run sign-in landed on, or its code.
        if let (Some(descriptor), Some(flow)) = (descriptor.as_ref().filter(|d| crate::oauth::runs(d)), self.flow(&account.name)) {
            if !gave_more && looks_like_return(&pasted) {
                let handed = self.finish_handed(&account, descriptor, &flow, &pasted).await?;
                return Ok(Some(handed));
            }
        }
        // The address a browser landed on, with no sign-in under way for it
        // (it lapsed, or was never started here): never kept as a token.
        if !gave_more && looks_like_oauth_paste(&pasted) {
            return Err(Rejected::invalid("the sign-in timed out; start the sign-in again"));
        }
        let held = crate::signed_in::Held::from_pasted_for(&pasted, &beside, self.clock.now(), descriptor.as_deref()).map_err(Rejected::invalid)?;
        // Another provider's sign-in (its auth file, pasted here by
        // mistake) is never kept for this one: its token would go to this
        // account's provider, and the gateway would refuse it.
        if let Some(theirs) = held.provider.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            if !crate::signed_in::provider_matches(theirs, &account.provider) {
                // An account that names no provider takes a bare token: it
                // has no "own sign-in" to paste.
                let paste = if account.provider.trim().is_empty() { "paste the token alone" } else { "paste this account's own sign-in" };
                return Err(Rejected::invalid(format!("what was pasted is {}: {paste}", crate::signed_in::foreign_sign_in(theirs, &account.provider))));
            }
        }
        // Which sign-in it is for, read before it is made ready: that may
        // take minutes, and the one that waits by then may be another.
        let name = account.name.clone();
        let sign_in = self.record.read(move |store| store.find::<SignIn>(&name)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let sign_in = sign_in.ok_or_else(|| Rejected::conflict("no sign-in was started for this account"))?;
        // One that has ended takes nothing, so its provider is asked nothing.
        // One handed in, or done, is the record's to answer: this may be the
        // same command told again.
        if !matches!(sign_in.state, SignInState::Checking | SignInState::Done) {
            self.still_waits(&sign_in)?;
        }
        let under_way = UnderWay { _trading: None, rev: sign_in.rev, started: sign_in.started };
        // A Cloud Code subscription's pasted token is made ready as a
        // hub-run one is: renewed if it must be, its person and its
        // project found.
        let (held, plan) = match descriptor.as_ref().filter(|d| d.cloudcode()) {
            Some(descriptor) => self.ready(&account, descriptor, held, false).await.map_err(Rejected::invalid)?,
            None => (held, None),
        };
        Ok(Some((account.name, held, plan, under_way)))
    }

    /// Finishes a hub-run sign-in with the return one of the member's
    /// machines caught ([`crate::oauth_capture`]), taken once and only as its
    /// code goes to be traded: a sign-in that waits no longer, one with its
    /// provider already, or a hub that cannot reach the provider at all,
    /// uses nothing up. None where none was caught for the sign-in under way.
    async fn finish_caught(&self, account: &str) -> Result<Option<Handed>, Rejected> {
        let flow = self.flow(account);
        let trading = match &flow {
            Some(flow) => Some(self.trade(account, flow)?),
            None => None,
        };
        let name = account.to_owned();
        let rows = self.record.read(move |store| Ok((store.find::<Account>(&name)?, store.find::<SignIn>(&name)?))).await;
        let Ok((Some(account), Some(sign_in))) = rows else { return Ok(None) };
        if account.kind != AccountKind::SignIn || account.serves.own_turns() {
            return Ok(None);
        }
        self.still_waits(&sign_in)?;
        let Some(descriptor) = crate::providers::registry().find(&account.provider).filter(|d| crate::oauth::runs(d)) else { return Ok(None) };
        let (Some(flow), Some(trading)) = (flow, trading) else { return Ok(None) };
        let under_way = UnderWay { _trading: Some(trading), rev: flow.sign_in_rev.unwrap_or(sign_in.rev), started: sign_in.started };
        self.may_sign_in_over(&account).await.map_err(Rejected::invalid)?;
        descriptor.may_serve(&account.format, &account.address).map_err(Rejected::invalid)?;
        crate::oauth::may_exchange(&descriptor).map_err(Rejected::invalid)?;
        self.google.client().await.map_err(Rejected::invalid)?;
        let query = match self.oauth_capture.take(&account.name, &flow.state) {
            crate::oauth_capture::Taken::Return(query) => query,
            crate::oauth_capture::Taken::Spent => return Err(Rejected::conflict("this sign-in's return was used already; start the sign-in again")),
            crate::oauth_capture::Taken::None => return Ok(None),
        };
        let (held, plan) = self.finish_oauth(&account, &descriptor, &flow, &format!("{}?{query}", flow.redirect_uri)).await.map_err(Rejected::invalid)?;
        Ok(Some((account.name, held, plan, under_way)))
    }

    /// Takes `flow` to its provider, unless it is there already.
    fn trade(&self, account: &str, flow: &crate::oauth::Flow) -> Result<crate::oauth_capture::Trading, Rejected> {
        self.oauth_capture.trade(account, &flow.state).ok_or_else(|| Rejected::conflict(WITH_ITS_PROVIDER))
    }

    /// Refuses a sign-in that waits for nothing any more, as the record would
    /// once its code was spent.
    fn still_waits(&self, sign_in: &SignIn) -> Result<(), Rejected> {
        match sign_in.state {
            SignInState::Waiting if self.clock.now() < sign_in.lapses_at => Ok(()),
            state => Err(Rejected::conflict(waits_no_longer(state))),
        }
    }

    /// Finishes a hub-run sign-in with what was handed in, pasted or by a
    /// helper: refused while it is with its provider already, or once it
    /// waits no longer (the same code pasted twice), and the return a machine
    /// caught of it is then used for nothing.
    async fn finish_handed(&self, account: &Account, descriptor: &crate::providers::Descriptor, flow: &crate::oauth::Flow, landed: &str) -> Result<Handed, Rejected> {
        let trading = self.trade(&account.name, flow)?;
        // Read once it is this one's to trade: the one before it may have
        // finished as this waited.
        let name = account.name.clone();
        let sign_in = self.record.read(move |store| store.find::<SignIn>(&name)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let sign_in = sign_in.ok_or_else(|| Rejected::conflict("no sign-in was started for this account"))?;
        self.still_waits(&sign_in)?;
        let under_way = UnderWay { _trading: Some(trading), rev: flow.sign_in_rev.unwrap_or(sign_in.rev), started: sign_in.started };
        let (held, plan) = self.finish_oauth(account, descriptor, flow, landed).await.map_err(Rejected::invalid)?;
        self.oauth_capture.spend(&account.name, &flow.state);
        Ok((account.name.clone(), held, plan, under_way))
    }

    /// The hub-run sign-in under way for an account, if one is and has not
    /// lapsed.
    fn flow(&self, account: &str) -> Option<crate::oauth::Flow> {
        let (value, _) = self.keys.secret(&crate::oauth::kept_under(account))?;
        let flow: crate::oauth::Flow = serde_json::from_str(&value).ok()?;
        (flow.account == account && flow.lapses_at > self.clock.now()).then_some(flow)
    }

    /// Whether the sign-in kept for `account` is still the device-code one
    /// polled with `device_code`, lapsed or not: one called off (let go) or
    /// started again (another code) is not.
    fn polls_still(&self, account: &str, device_code: &str) -> bool {
        let Some((value, _)) = self.keys.secret(&crate::oauth::kept_under(account)) else { return false };
        serde_json::from_str::<crate::oauth::Flow>(&value).is_ok_and(|flow| flow.account == account && flow.device_code.as_deref() == Some(device_code))
    }

    /// Finishes a hub-run sign-in from the address the browser landed on:
    /// what to keep, and its plan.
    async fn finish_oauth(&self, account: &Account, descriptor: &crate::providers::Descriptor, flow: &crate::oauth::Flow, landed: &str) -> Result<(crate::signed_in::Held, Option<String>), String> {
        if flow.provider != descriptor.id {
            return Err("this sign-in was started for another provider: start it again".into());
        }
        if flow.device_code.is_some() {
            return Err("this sign-in is finished on the provider's page, with the code it showed: nothing is pasted".into());
        }
        let code = crate::oauth::code_of_for(landed, flow, descriptor)?;
        // It is good once: never traded for tokens a move would refuse here.
        self.keys.stays()?;
        let client = self.google.client().await?;
        let held = crate::oauth::exchange(client, descriptor, flow, &code, self.clock.now()).await?;
        self.ready(account, descriptor, held, true).await
    }

    /// A Google sign-in made ready to hold: renewed where it holds no
    /// usable token, the person it is for read (`must_know` refuses it
    /// when that cannot be read) and checked against the accounts signed
    /// in already, and its Cloud Code project (or OpenCode's org and plan)
    /// found where it can be now.
    async fn ready(&self, account: &Account, descriptor: &crate::providers::Descriptor, mut held: crate::signed_in::Held, must_know: bool) -> Result<(crate::signed_in::Held, Option<String>), String> {
        let now = self.clock.now();
        if held.access == crate::signed_in::PENDING || held.lapsed(now) {
            self.keys.stays()?;
            held = self.google.renew(&held, now).await.map_err(|why| match why {
                crate::signed_in::Unrenewed::Refused(why) | crate::signed_in::Unrenewed::Later(why) => format!("it could not be renewed: {why}"),
            })?;
        }
        let client = self.google.client().await?;
        if descriptor.oauth.as_ref().is_some_and(|o| o.userinfo_url.is_some()) {
            match crate::oauth::userinfo(client, descriptor, &held.access).await {
                Ok(id) => {
                    let key = crate::oauth::account_key(&descriptor.id, &id);
                    if let Some(other) = self.signed_in_as(&account.name, &key).await {
                        let who = if descriptor.id.starts_with("google") { "Google".to_owned() } else { descriptor.name.clone() };
                        return Err(format!("this {who} account is already signed in as `{other}`"));
                    }
                    held.account_key = Some(key);
                }
                Err(why) if must_know => return Err(why),
                Err(_) => {}
            }
        }
        // A provider that trades the sign-in's token for an API key (Muse
        // Code's): minted here, at the hub alone, before the sign-in is
        // kept; the sign-in fails where it cannot be. The person it is, by
        // the provider's stable id where its token answer named one, else a
        // keyed digest of the email the mint names (never the email), is
        // signed in once.
        if descriptor.mint_url().is_some() {
            let secret = crate::oauth::person_secret(&self.keys)?;
            let me = account.name.as_str();
            let dup = move |key: String| async move { self.signed_in_as(me, &key).await };
            let mint = || crate::oauth::mint_key(client, descriptor, &held.access, &secret[..], now);
            let minted = mint_first_key(&held, &descriptor.name, dup, mint).await?;
            held.take_minted(&minted, now);
            held.account_key = held.account_key.take().or_else(|| minted.person.clone());
        }
        // OpenCode's console: the org the sign-in acts for (its name too)
        // and its plan (Go, or Free). Read now where it can be; never the
        // reason a sign-in fails, and its plan is read again with its limits.
        if descriptor.quota.as_ref().is_some_and(|q| q.kind == "opencode") {
            crate::quota::opencode::discover(client, descriptor, &account.address, &mut held).await;
        }
        let mut tier_name = None;
        if descriptor.cloudcode() {
            let wait = crate::quota::Pace::default().onboard_wait;
            match crate::cloudcode::discover_project(client, descriptor, &held.access, wait).await {
                Ok(found) => {
                    held.take_found(&found);
                    tier_name = found.tier_name;
                }
                // Kept without one: the hub looks for it again, and the
                // account's requests wait for it.
                Err(missed) => eprintln!("pill-hub: the Cloud Code project of `{}` was not found yet: {missed}", account.name),
            }
        }
        let plan = descriptor.plan_of(held.tier.as_deref(), tier_name.as_deref()).map(|p| p.name.clone());
        Ok((held, plan))
    }

    /// The other account the person whose key this is is signed in as.
    async fn signed_in_as(&self, me: &str, key: &str) -> Option<String> {
        let me = me.to_owned();
        let accounts = self.record.read(move |store| Ok(store.all::<Account>()?.into_iter().filter(|a| a.name != me).collect::<Vec<_>>())).await.ok()?;
        accounts.into_iter().filter(|a| a.kind == AccountKind::SignIn && !a.serves.own_turns()).find_map(|a| {
            let (value, _) = self.keys.secret(&Self::held_under(&a))?;
            let held = crate::signed_in::Held::from_secret(&value);
            (held.account_key.as_deref() == Some(key)).then(|| a.name.clone())
        })
    }

    /// A key of a View's store, as it is now, to the devices that show it:
    /// a member's own key (`scope: "member"`, its `window.localStorage`
    /// included) to that member's devices and never another member's; a
    /// key of the View's shared store to every member's. Kept nowhere.
    /// `at` is when the record wrote it: the row's own `updated_at`, as
    /// `sidebar_page.store_get` reads it.
    async fn store_changed(&self, actor: &Actor, set: &pill_proto::SidebarPageStoreSet, output: &pill_proto::Output, at: pill_proto::Millis) {
        let pill_proto::Output::SidebarPageStore { page, key, entry_rev, scope } = output else { return };
        let frame = pill_proto::client::FeedFrame::SidebarPageStoreChanged(pill_proto::client::SidebarPageStoreChanged {
            page: page.clone(),
            scope: *scope,
            key: key.clone(),
            value: (!set.value.is_null()).then(|| set.value.clone()),
            entry_rev: *entry_rev,
            removed: set.value.is_null(),
            updated_at: at,
        });
        match scope {
            pill_proto::SidebarPageStoreScope::Member => {
                // The record takes a member's own key from that member alone.
                if let Actor::Member { member } = actor {
                    self.lines.to_member(member, &frame);
                }
            }
            pill_proto::SidebarPageStoreScope::Page => {
                let Ok(members) = self.record.read(|store| store.all::<pill_proto::Member>()).await else { return };
                for member in members.iter().filter(|m| !m.revoked) {
                    self.lines.to_member(&member.id, &frame);
                }
            }
        }
    }

    /// A hub-run sign-in started: its flow is made and kept, the member's
    /// devices are sent the address to open, and the answer carries it.
    async fn start_oauth(&self, actor: &Actor, account: &str, port: Option<u16>, mut applied: Applied) -> Applied {
        let name = account.to_owned();
        let Ok((Some(row), Some(sign_in), members)) = self
            .record
            .read(move |store| Ok((store.find::<Account>(&name)?, store.find::<SignIn>(&name)?, store.all::<pill_proto::Member>()?)))
            .await
        else {
            return applied;
        };
        if row.kind != AccountKind::SignIn || row.serves.own_turns() || sign_in.state != SignInState::Waiting {
            return applied;
        }
        let Some(descriptor) = crate::providers::registry().find(&row.provider).filter(|d| crate::oauth::runs(d)) else { return applied };
        // Looked at again: never a flow for an account whose token would go
        // in another format, or to another host.
        if let Err(why) = descriptor.may_serve(&row.format, &row.address) {
            eprintln!("pill-hub: the sign-in of `{}` was not started: {why}", row.name);
            return applied;
        }
        // A sign-in with a code where the member asked for one (or it is the
        // only one the provider offers); else one in the browser.
        let device = crate::oauth::offers_device(&descriptor) && (sign_in.shape == pill_proto::SignInShape::DeviceCode || !crate::oauth::offers_browser(&descriptor));
        let (mut flow, link, code) = if device {
            let started = match self.google.client().await {
                Ok(client) => crate::oauth::device_start(client, &descriptor).await,
                Err(why) => Err(why),
            };
            let started = match started {
                Ok(started) => started,
                Err(why) => {
                    eprintln!("pill-hub: the sign-in of `{}` could not be started: {why}", row.name);
                    // Never the end of one started again meanwhile.
                    let failed = Command::HubSignInResult(pill_proto::command::SignInResult { account: row.name.clone(), credential: None, plan: None, failed: Some(why) });
                    let failed = Envelope::new(format!("sign-in-device-failed:{}:{}", row.name, sign_in.started.at), Actor::Hub, failed);
                    let _ = self.record.apply(failed.expecting(RowRef::new(RowKind::SignIn, row.name.clone()), sign_in.rev)).await;
                    return applied;
                }
            };
            let lapses_at = sign_in.lapses_at.min(self.clock.now() + started.expires_in_s * 1000);
            let flow = match crate::oauth::device_flow(&descriptor, &row.name, &started, lapses_at) {
                Ok(flow) => flow,
                Err(why) => {
                    eprintln!("pill-hub: the sign-in of `{}` could not be started: {why}", row.name);
                    return applied;
                }
            };
            let link = started.verification_uri_complete.clone().unwrap_or_else(|| started.verification_uri.clone());
            (flow, link, Some(started.user_code.clone()))
        } else {
            match crate::oauth::start_on(&descriptor, &row.name, sign_in.lapses_at, port) {
                Ok((flow, link)) => (flow, link, None),
                Err(why) => {
                    eprintln!("pill-hub: the sign-in of `{}` could not be started: {why}", row.name);
                    return applied;
                }
            }
        };
        flow.sign_in_rev = Some(sign_in.rev);
        let kept = serde_json::to_string(&flow).unwrap_or_default();
        // Called off, or started again by another device, as the provider was
        // asked for a code: the flow kept, polled and shown is that one's, and
        // this one goes no further. Looked at with `holding` held, so of two
        // the one started last is always kept last.
        let keeping = self.holding.lock().await;
        let name = row.name.clone();
        if !matches!(self.record.read(move |store| store.find::<SignIn>(&name)).await, Ok(Some(now)) if now.rev == sign_in.rev) {
            return applied;
        }
        if let Err(err) = self.keys.put_secret(&crate::oauth::kept_under(&row.name), &kept, self.clock.now()) {
            eprintln!("pill-hub: the sign-in of `{}` could not be kept: {err}", row.name);
            return applied;
        }
        drop(keeping);
        if flow.device_code.is_some() {
            if let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) {
                tokio::spawn(me.poll_device(row.name.clone(), descriptor.clone(), flow.clone()));
            }
        }
        let frame = pill_proto::client::FeedFrame::SignInLink(pill_proto::client::SignInLink { account: row.name.clone(), link: link.clone(), code: code.clone() });
        let told: Vec<pill_proto::MemberId> = match actor {
            Actor::Member { member } => vec![member.clone()],
            // A thread started it: every member's devices are sent it.
            _ => members.iter().filter(|m| !m.revoked).map(|m| m.id.clone()).collect(),
        };
        for member in &told {
            self.lines.to_member(member, &frame);
        }
        // Its return is caught on their machines, unless it is the caller
        // that listens, or no browser comes back at all (a code to enter).
        let target = crate::oauth_capture::Target::Account(row.name.clone());
        if flow.device_code.is_some() || crate::oauth_capture::caller_listens(&flow.redirect_uri, port) {
            crate::oauth_capture::end(self, &target);
        } else {
            let left = Duration::from_millis(u64::try_from(flow.lapses_at - self.clock.now()).unwrap_or(0));
            crate::oauth_capture::begin(self, target, told, &flow.redirect_uri, &flow.state, left).await;
        }
        applied.output = pill_proto::Output::SignInLink { account: row.name.clone(), link, lapses_at: flow.lapses_at, code };
        applied
    }

    /// Polls a device-code sign-in until the person approves it at the
    /// provider, it is turned down, it lapses, or it is called off (its
    /// flow is let go), then finishes it as a pasted one is: the record is
    /// told it is with the provider, and the sign-in is kept.
    pub(crate) async fn poll_device(self: Arc<Self>, account: String, descriptor: Arc<crate::providers::Descriptor>, flow: crate::oauth::Flow) {
        let Some(device_code) = flow.device_code.clone() else { return };
        let mut interval = flow.interval_s.unwrap_or(5);
        loop {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            // Called off, started again, or lapsed: no more polling.
            let still = self.flow(&account).is_some_and(|now| now.device_code.as_deref() == Some(device_code.as_str()));
            if !still || self.record.is_demoted() {
                return;
            }
            // Its code is good once: approved while a move copies the hub, it
            // is for the hub that is left standing to trade.
            if self.keys.not_moving().is_err() {
                continue;
            }
            let client = match self.google.client().await {
                Ok(client) => client,
                Err(why) => {
                    eprintln!("pill-hub: the sign-in of `{account}` could not be polled: {why}");
                    continue;
                }
            };
            let poll = crate::oauth::device_poll(client, &descriptor, &device_code, self.clock.now()).await;
            interval = crate::oauth::next_interval(interval, &poll);
            match poll {
                crate::oauth::DevicePoll::Pending | crate::oauth::DevicePoll::SlowDown => {}
                crate::oauth::DevicePoll::Later(why) => eprintln!("pill-hub: the sign-in of `{account}` was not polled this time: {why}"),
                crate::oauth::DevicePoll::Failed(why) => {
                    // Called off and started again while this poll was out:
                    // the new sign-in is not this one's to fail.
                    if !self.polls_still(&account, &device_code) {
                        return;
                    }
                    let _ = self.keys.drop_secret(&crate::oauth::kept_under(&account));
                    let result = pill_proto::command::SignInResult { account: account.clone(), credential: None, plan: None, failed: Some(why) };
                    // Nor is one whose own code is still asked for: this flow is
                    // kept until that one's is.
                    let failed = of_flow(format!("sign-in-device:{}:{}", account, flow.state), Command::HubSignInResult(result), &account, &flow);
                    if let Err(err) = self.record.apply(failed).await {
                        eprintln!("pill-hub: how the sign-in of `{account}` ended was not recorded: {err}");
                    }
                    return;
                }
                crate::oauth::DevicePoll::Done(held) => {
                    if !self.polls_still(&account, &device_code) {
                        return;
                    }
                    self.finish_device(&account, &descriptor, &flow, held).await;
                    return;
                }
            }
        }
    }

    /// A device-code sign-in the person approved: made ready (the person
    /// read, Cloud Code's project found), handed in to the record, kept.
    async fn finish_device(&self, account: &str, descriptor: &crate::providers::Descriptor, flow: &crate::oauth::Flow, held: crate::signed_in::Held) {
        let id = format!("sign-in-device:{account}:{}", flow.state);
        let name = account.to_owned();
        let Ok((Some(row), Some(sign_in))) = self.record.read(move |store| Ok((store.find::<Account>(&name)?, store.find::<SignIn>(&name)?))).await else { return };
        let ready = match self.may_sign_in_over(&row).await {
            Ok(_) => self.ready(&row, descriptor, held, true).await,
            Err(why) => Err(why),
        };
        let (held, plan) = match ready {
            Ok(ready) => ready,
            Err(why) => {
                // Called off or started again as it was made ready: the new
                // sign-in is not this one's to fail.
                if !flow.device_code.as_deref().is_some_and(|code| self.polls_still(account, code)) {
                    return;
                }
                let _ = self.keys.drop_secret(&crate::oauth::kept_under(account));
                let result = pill_proto::command::SignInResult { account: account.to_owned(), credential: None, plan: None, failed: Some(why) };
                let _ = self.record.apply(of_flow(id, Command::HubSignInResult(result), account, flow)).await;
                return;
            }
        };
        let finish = pill_proto::command::AccountFinishSignIn { account: account.to_owned(), caught: Some(DEVICE_APPROVED.to_owned()), ..Default::default() };
        let taken = match self.record.apply(of_flow(format!("{id}:handed-in"), Command::AccountFinishSignIn(finish), account, flow)).await {
            Ok(taken) => taken,
            Err(err) => {
                eprintln!("pill-hub: the sign-in of `{account}` was approved and not handed in: {err}");
                return;
            }
        };
        if let Err(err) = self.hold_sign_in(&id, account, held, plan, &sign_in.started, &taken).await {
            eprintln!("pill-hub: the sign-in of `{account}` was approved and not kept: {err}");
        }
    }

    /// Tries an API provider's key at its base URL now, and tells the
    /// record how it fared.
    async fn test_api_provider(&self, id: &str, name: &str) {
        let wanted = name.to_owned();
        let Ok(Some(row)) = self.record.read(move |store| store.find::<Account>(&wanted)).await else { return };
        let Some(api) = row.api.clone() else { return };
        let fared = match self.keys.secret(&row.credential) {
            None => Err("no key is kept for it: paste one".to_owned()),
            Some((key, _)) if crate::signed_in::Held::is_held(&key) => Err("what it names is a sign-in, not a key".to_owned()),
            Some((key, _)) => match self.try_api_key(&row.address, api.wire, &row.models, &key).await {
                Ok(pill_gateway::trial::Tried::Listed { missing, models, found }) => {
                    // What it lists is offered, off.
                    self.models_listed(id, name, Ok(listed_found(models, found))).await;
                    Ok(missing)
                }
                Ok(_) => Ok(Vec::new()),
                Err(Rejected::KeyRefused { reason, .. }) => Err(reason),
                Err(other) => Err(other.to_string()),
            },
        };
        self.tested(id, name, fared).await;
    }

    /// Asks an API provider for its models with its key, and tells the
    /// record what it listed (offered, off) or why it could not.
    async fn discover_api_models(&self, id: &str, name: &str) {
        let wanted = name.to_owned();
        let Ok(Some(row)) = self.record.read(move |store| store.find::<Account>(&wanted)).await else { return };
        let Some(api) = row.api.clone() else { return };
        let listed = match self.keys.secret(&row.credential) {
            None => Err("no key is kept for it: paste one".to_owned()),
            Some((key, _)) if crate::signed_in::Held::is_held(&key) => Err("what it names is a sign-in, not a key".to_owned()),
            Some((key, _)) => match self.try_api_key(&row.address, api.wire, &row.models, &key).await {
                Ok(pill_gateway::trial::Tried::Listed { models, found, .. }) => Ok(listed_found(models, found)),
                Ok(_) => Err("its base URL lists no models".to_owned()),
                Err(Rejected::KeyRefused { reason, .. }) => Err(reason),
                Err(other) => Err(other.to_string()),
            },
        };
        self.models_listed(id, name, listed).await;
    }

    /// What an API provider listed, told to the record at once; and, where
    /// this hub reads models.dev, with what that knows of each model the
    /// provider left unsaid, from the copy kept, however old. With none kept
    /// yet, or an old one, models.dev is read behind and the list told again
    /// where that says more: nobody waits on another site for a provider's
    /// own list, and models.dev down takes nothing away.
    async fn models_listed(&self, id: &str, name: &str, listed: Result<Vec<pill_proto::FoundModel>, String>) {
        let mut listed = listed;
        let mut later = None;
        if let Ok(found) = listed.as_mut().map_err(|_| ()) {
            if !found.is_empty() && self.offers_feature(crate::models_dev::FEATURE) {
                let bare = found.clone();
                let known = self.models_known();
                if let Some((index, _)) = &known {
                    index.fill(found);
                }
                if !known.is_some_and(|(_, current)| current) {
                    later = Some((bare, found.clone()));
                }
            }
        }
        self.models_told(id, name, listed).await;
        let Some((bare, told)) = later else { return };
        let Some(at) = self.discovered_at(name).await else { return };
        let (id, name) = (format!("{id}:known"), name.to_owned());
        self.later(move |me| async move {
            let Ok(index) = me.models_dev_read().await else { return };
            let mut known = bare;
            index.fill(&mut known);
            // Looked at again meanwhile, or gone: this list is an old one.
            if known != told && me.discovered_at(&name).await == Some(at) {
                me.models_told(&id, &name, Ok(known)).await;
            }
        });
    }

    /// models.dev's catalog as kept, however old, and whether it is current.
    /// One that is not is read again behind, for the next who asks.
    pub(crate) fn models_known(&self) -> Option<(Arc<crate::models_dev::Index>, bool)> {
        let known = self.models_dev.ready(&crate::quota::discover::models_dev_url(), self.clock.now())?;
        if !known.1 {
            self.later(|me| async move {
                let _ = me.models_dev_read().await;
            });
        }
        Some(known)
    }

    /// models.dev's catalog, read now unless the copy kept is current.
    pub(crate) async fn models_dev_read(&self) -> Result<Arc<crate::models_dev::Index>, String> {
        self.models_dev.index(&self.trusted, &crate::quota::discover::models_dev_url(), self.clock.now()).await
    }

    /// When an account's models were last looked for, and the address, key
    /// and format it was asked in: what a list read from it is of.
    async fn discovered_at(&self, name: &str) -> Option<(pill_proto::Millis, String, String, String)> {
        let wanted = name.to_owned();
        let row = self.record.read(move |store| store.find::<Account>(&wanted)).await.ok().flatten()?;
        Some((row.catalog.discovery.as_ref()?.at, row.address, row.credential, row.format))
    }

    async fn models_told(&self, id: &str, name: &str, listed: Result<Vec<pill_proto::FoundModel>, String>) {
        let (models, error) = match listed {
            Ok(found) => (found, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        let found = pill_proto::command::ModelsDiscovered { account: name.to_owned(), models, error, hidden: Vec::new() };
        if let Err(err) = self.record.hub(format!("api-models:{id}"), Command::HubModelsDiscovered(found)).await {
            eprintln!("pill-hub: the models `{name}` lists were not recorded: {err}");
        }
    }

    /// Runs `work` on the shared way in, in a task of its own: what a
    /// command started is not waited for.
    fn later<F, Fut>(&self, work: F)
    where
        F: FnOnce(Arc<WayIn>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        if let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) {
            tokio::spawn(work(me));
        }
    }

    /// An account's models asked for now: an API provider's here, a
    /// subscription's by the accounts' upkeep.
    async fn discover_models(&self, id: &str, account: &str) {
        let wanted = account.to_owned();
        let Ok(Some(row)) = self.record.read(move |store| store.find::<Account>(&wanted)).await else { return };
        if row.api.is_some() {
            let (id, name) = (id.to_owned(), account.to_owned());
            self.later(move |me| async move { me.discover_api_models(&id, &name).await });
        } else if !self.feed.get().is_some_and(|feed| feed.discover_models(Some(account))) {
            eprintln!("pill-hub: the models of `{account}` were asked for, and no gateway runs to ask its subscription");
        }
    }

    /// How an API provider's key fared, told to the record.
    async fn tested(&self, id: &str, name: &str, fared: Result<Vec<String>, String>) {
        let (ok, cause, missing) = match fared {
            Ok(missing) => (true, None, missing),
            Err(why) => (false, Some(why), Vec::new()),
        };
        let tested = pill_proto::command::ApiProviderTested { name: name.to_owned(), ok, cause, missing };
        if let Err(err) = self.record.hub(format!("api-tested:{id}"), Command::HubApiProviderTested(tested)).await {
            eprintln!("pill-hub: how the key of `{name}` fared was not recorded: {err}");
        }
    }

    /// The name a sign-in the hub holds for `account` is kept under.
    fn held_under(account: &Account) -> String {
        Self::held_under_for(&account.name, &account.credential)
    }

    /// [`WayIn::held_under`] of an account named `name` naming `credential`.
    fn held_under_for(name: &str, credential: &str) -> String {
        match credential.trim() {
            "" => format!("{ACCOUNT_CREDENTIAL_PREFIX}{}", name.trim()),
            named => named.to_owned(),
        }
    }

    /// Whether `account` may name (adopt) its credential's name, as
    /// [`WayIn::may_name`], `account.update` and `account.add` ask: nothing
    /// else is kept there (a key, a member's own secret, one that does not
    /// open), no sign-in of another provider's is kept under that name (it
    /// is refused, never adopted), and no other account or channel names
    /// it. A sign-in finished goes through [`WayIn::may_sign_in_over`]
    /// instead, which replaces another provider's sign-in kept there.
    async fn may_hold(&self, account: &Account) -> Result<String, String> {
        self.may_hold_for(&account.name, &account.credential, &account.provider, false).await
    }

    /// [`WayIn::may_hold`] for the account's own sign-in, finished: what it
    /// is signed in with now replaces a sign-in of another provider's kept
    /// under its own credential's name (one it could otherwise never be
    /// signed in again from), which is let go unsent. Everything else is
    /// refused as before.
    async fn may_sign_in_over(&self, account: &Account) -> Result<String, String> {
        self.may_hold_for(&account.name, &account.credential, &account.provider, true).await
    }

    /// [`WayIn::may_hold`] of an account named `account_name`, naming
    /// `credential`, of `provider`: the account it is (an `account.add`
    /// told again, or one of the same name the record refuses) never names
    /// it in another's place. `replacing`: the account's own sign-in is
    /// finished, and a sign-in of another provider's kept there is
    /// replaced rather than refused ([`WayIn::may_sign_in_over`]).
    async fn may_hold_for(&self, account_name: &str, credential: &str, provider: &str, replacing: bool) -> Result<String, String> {
        let name = Self::held_under_for(account_name, credential);
        if crate::oauth::reserved(&name) {
            return Err(format!("names that begin `{}` are the hub's own: name the account's credential otherwise", crate::oauth::FLOW_PREFIX));
        }
        match self.keys.try_secret(&name) {
            Err(_) => return Err(format!("the secret kept under `{name}` could not be read: name the account's credential otherwise")),
            Ok(Some((value, _))) => {
                if !crate::signed_in::Held::is_held(&value) {
                    return Err(format!("`{name}` holds a secret that is not this account's sign-in: name the account's credential otherwise"));
                }
                let held = crate::signed_in::Held::from_secret(&value);
                if let Some(theirs) = held.provider.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                    if !replacing && !crate::signed_in::provider_matches(theirs, provider) {
                        return Err(format!("`{name}` holds {}: name the account's credential otherwise", crate::signed_in::foreign_sign_in(theirs, provider)));
                    }
                }
            }
            Ok(None) => {}
        }
        let (me, wanted) = (account_name.to_owned(), name.clone());
        let named_by = self
            .record
            .read(move |store| {
                let mut by: Vec<String> =
                    store.all::<Account>()?.into_iter().filter(|a| a.name != me && a.credential.trim() == wanted).map(|a| format!("the account `{}`", a.name)).collect();
                by.extend(
                    store
                        .all::<pill_proto::Channel>()?
                        .into_iter()
                        .filter(|c| c.secrets.iter().any(|s| s.secret_ref.trim() == wanted))
                        .map(|c| format!("the channel `{}`", c.name)),
                );
                Ok(by)
            })
            .await
            .map_err(|err| err.to_string())?;
        if !named_by.is_empty() {
            return Err(format!("`{name}` is also named by {}: name the account's credential otherwise", named_by.join(", ")));
        }
        Ok(name)
    }

    /// Whether `account` may be made to name `credential`, by what the hub
    /// keeps under it: a key account never names a sign-in the hub holds
    /// (its token would go wherever the key account's address says), and a
    /// sign-in the hub holds names only its own sign-in, or nothing kept
    /// yet, and no other account's or channel's. The record checks the
    /// rows that name it as well.
    async fn may_name(&self, account: &str, credential: &str) -> Result<(), Rejected> {
        let name = account.to_owned();
        let Some(row) = self.record.read(move |store| store.find::<Account>(&name)).await.ok().flatten() else {
            // The record says it is not there.
            return Ok(());
        };
        if row.credential.trim() == credential {
            return Ok(());
        }
        match row.kind {
            // As `account.add` tells it: one that does not open is taken
            // for a sign-in the hub holds.
            AccountKind::Key => {
                if self.keys.try_holds_sign_in(credential).map_err(|error| Rejected::Failed { error })? {
                    return Err(Rejected::invalid(format!("`{credential}` holds a sign-in: a key account names a key")));
                }
                Ok(())
            }
            AccountKind::SignIn if row.serves.own_turns() => Ok(()),
            AccountKind::SignIn => {
                let mut renamed = row;
                renamed.credential = credential.to_owned();
                self.may_hold(&renamed).await.map(|_| ()).map_err(Rejected::invalid)
            }
        }
    }

    /// An account is gone: the secret the hub kept for it alone (a sign-in
    /// it held, or a key it was added with under its own name) goes too.
    /// A secret another account or a channel still names is kept.
    async fn let_go_of(&self, account: &Account) {
        if account.serves.own_turns() {
            return;
        }
        let name = account.credential.trim().to_owned();
        if name.is_empty() {
            return;
        }
        // Its own name, trimmed as the hub names it now (#18487), or as it
        // was given, as a key account added before that was named.
        let own = |n: &str| name == format!("{ACCOUNT_CREDENTIAL_PREFIX}{n}");
        let own_name = own(account.name.trim()) || own(&account.name) || (account.api.is_some() && name.starts_with(API_SECRET_PREFIX));
        let held = account.kind == AccountKind::SignIn && self.keys.secret(&name).is_some_and(|(value, _)| crate::signed_in::Held::is_held(&value));
        if !own_name && !held {
            return;
        }
        // Any row that still names it keeps it: the same list secret
        // cleanup reads (`secret_refs_in`).
        let still_named = self.hub_secret_refs().await.map(|named| named.contains(&name)).unwrap_or(true);
        if !still_named {
            let _ = self.keys.drop_secret(&name);
        }
    }

    /// A sign-in the record took: what was pasted is kept under the
    /// account's credential name, and the record told how it ended. Only for
    /// the sign-in it was `taken` for, started at `started`: where that one's
    /// row has moved on, nothing is kept and why is said ([`moved_on`]).
    async fn hold_sign_in(&self, id: &str, account: &str, held: crate::signed_in::Held, plan: Option<String>, started: &pill_proto::Stamp, taken: &Applied) -> Result<(), Rejected> {
        let name = account.to_owned();
        let (row, sign_in) = self
            .record
            .read(move |store| Ok((store.find::<Account>(&name)?, store.find::<SignIn>(&name)?)))
            .await
            .map_err(|err| Rejected::Failed { error: err.to_string() })?;
        // The record took it, so it is with the hub now.
        let with_us = |now: Option<&SignIn>| now.is_some_and(|now| now.state == SignInState::Checking && now.rev == taken.revision);
        let not_kept = |now: Option<&SignIn>| match now {
            // Told again, it is answered as it was first; and one kept by the
            // same finish told twice at once is done.
            _ if taken.replayed => Ok(()),
            Some(now) if now.started == *started && now.state == SignInState::Done => Ok(()),
            now => Err(moved_on(started, now)),
        };
        let Some(row) = row.filter(|_| with_us(sign_in.as_ref())) else { return not_kept(sign_in.as_ref()) };
        // One at a time: the person's other account is looked for again
        // and this one kept with nothing in between, so of two sign-ins of
        // one person finished at once the second sees the first.
        let _holding = self.holding.lock().await;
        let other = match held.account_key.as_deref() {
            Some(key) => self.signed_in_as(account, key).await,
            None => None,
        };
        // What was signed in with is of the account's provider still: the
        // account may have been removed and added again, of another, while
        // the sign-in was being checked. Its token is never kept for it.
        let foreign = held
            .provider
            .as_deref()
            .map(str::trim)
            .filter(|theirs| !theirs.is_empty() && !crate::signed_in::provider_matches(theirs, &row.provider))
            .map(|theirs| format!("this sign-in is {}: sign in again", crate::signed_in::foreign_sign_in(theirs, &row.provider)));
        let may = self.may_sign_in_over(&row).await;
        // Until the record is told how it ended, or what was kept is put back:
        // a move copies nothing in between, and once it copies, nothing is
        // kept here.
        let _writing = self.vault_writing().await?;
        // Started again as this waited its turn: what is kept, waited for and
        // caught now is that one's. The last thing waited for before any of it
        // is changed.
        let name = account.to_owned();
        let now = self.record.read(move |store| store.find::<SignIn>(&name)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        if !with_us(now.as_ref()) {
            return not_kept(now.as_ref());
        }
        // Once it is kept: what was there before it, as it was sealed, so it
        // is put back whether or not it opens or its kind is read.
        let mut ours = None;
        // Looked at again: the record may have changed since it was taken.
        let (credential, failed) = match (foreign, other, may) {
            (Some(foreign), _, _) => (Self::held_under(&row), Some(foreign)),
            (None, Some(other), _) => (Self::held_under(&row), Some(format!("this account's person is already signed in as `{other}`"))),
            (None, None, Ok(credential)) => {
                match self.keys.put_secret_over(&credential, &held.to_secret(), self.clock.now()) {
                    Ok(before) => {
                        ours = Some(before);
                        (credential, None)
                    }
                    Err(error) => (credential, Some(format!("the hub could not keep it: {error}"))),
                }
            }
            (None, None, Err(why)) => (Self::held_under(&row), Some(why)),
        };
        let result = pill_proto::command::SignInResult {
            account: account.to_owned(),
            credential: failed.is_none().then(|| credential.clone()),
            plan: if failed.is_none() { plan } else { None },
            failed,
        };
        // Never how one started again since ended.
        let result = Envelope::new(format!("sign-in-held:{id}"), Actor::Hub, Command::HubSignInResult(result)).expecting(RowRef::new(RowKind::SignIn, account.to_owned()), taken.revision);
        let told = self.record.apply(result).await;
        // The record did not take it (a move began, it was started again as it
        // was kept, or the write failed): it goes, and what was there before
        // it is back, while a move still waits to copy.
        if told.is_err() {
            if let Some(before) = ours.take() {
                self.put_back(&credential, &before);
            }
        }
        // A hub-run sign-in is over, or another was started in its place: its
        // flow goes, and so do its catchers. One started since keeps its own
        // only once `holding` is let go. Any other refusal leaves the sign-in
        // under way, its flow with it.
        if matches!(told, Ok(_) | Err(Rejected::Expect { .. })) {
            let _ = self.keys.drop_secret(&crate::oauth::kept_under(account));
            crate::oauth_capture::end(self, &crate::oauth_capture::Target::Account(account.to_owned()));
        }
        match told {
            Err(Rejected::Expect { current }) => not_kept(current.iter().find_map(sign_in_now)),
            said => {
                // Antigravity is signed in again: what its threads were
                // asked to verify is behind them.
                if said.is_ok() && ours.is_some() && crate::signed_in::provider_matches(pill_proto::ANTIGRAVITY_PROVIDER, &row.provider) {
                    self.lines.verifications_over(self.clock.now());
                }
                said.map(|_| ())
            }
        }
    }

    /// A picture sent with `picture.upload` is kept by the hub, and the
    /// command goes on with where it is kept, what it is and its size. An
    /// icon names only a picture this hub keeps.
    ///
    /// A member's picture is kept, and so is a thread's whose tools hold
    /// `picture_upload` (a project's Hive uploads one for its project's
    /// icon). A worker, a contact's conversation and a thread the record
    /// does not have are refused before anything is decoded or written, so
    /// no bytes are kept for them.
    async fn keep_picture(&self, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        let icon = match command {
            // Nothing is kept for a sender the record would refuse.
            Command::PictureUpload(_) if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. }) => {
                return Err(Rejected::MembersOnly {
                    command: "picture.upload".into(),
                });
            }
            Command::PictureUpload(upload) => {
                // Held to the thread's tools as well as to its tool list, as
                // `render_image` is: a project's Hive, a thread outside every
                // project or the owner's own; never a worker, a contact's
                // conversation, or a thread the record does not have.
                if let Actor::Thread { thread } = actor {
                    let id = thread.clone();
                    let may = self
                        .record
                        .read(move |store| match store.find::<pill_proto::Thread>(id.as_str())? {
                            Some(row) => Ok(crate::tools::allowed("picture_upload", &crate::tools::caller_for_row(store, &row)?)),
                            None => Ok(false),
                        })
                        .await
                        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
                    if !may {
                        return Err(Rejected::not_allowed("`picture_upload` is not one of this thread's tools"));
                    }
                }
                let Some(data) = upload.data.take() else {
                    return Err(Rejected::invalid("send the picture in `data`, in base64"));
                };
                // Too long to be at most 1 MiB, it is not read at all.
                if data.trim().len() as u64 > pill_proto::PICTURE_MOST.div_ceil(3) * 4 {
                    return Err(Rejected::invalid("a picture holds at most 1 MiB"));
                }
                let bytes = crate::pictures::base64_decode(data.trim()).map_err(Rejected::invalid)?;
                // Kept once the call is begun ([`crate::record::begin_call`]).
                crate::record::begin_call().await;
                let (at, kind) = self.pictures.put(&bytes).map_err(Rejected::invalid)?;
                upload.at = at;
                upload.media_type = kind.to_owned();
                upload.size = bytes.len() as u64;
                return Ok(());
            }
            Command::ProjectSetIcon(set) => set.icon.as_ref(),
            Command::ProjectCreate(create) => create.icon.as_ref(),
            // The assistant's picture names one this hub keeps, as an icon
            // does; none takes it off.
            Command::WorkspaceSetAssistantPicture(set) => {
                if let Some(at) = set.picture.as_deref() {
                    if self.pictures.get(at).is_none() {
                        return Err(Rejected::invalid(
                            "no picture is kept there; upload it with `picture.upload` and use the `at` it gives",
                        ));
                    }
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        if let Some(pill_proto::Icon::Picture { at }) = icon {
            if self.pictures.get(at).is_none() {
                return Err(Rejected::invalid(
                    "no picture is kept there; upload it with `picture.upload` and use the `at` it gives",
                ));
            }
        }
        Ok(())
    }

    /// Notes how a View a thread publishes is held as it comes in
    /// ([`Shown::KeptOff`]). Its file is read, its bundle tried and its
    /// actions checked on their machines before the record is told of it, and
    /// its thread may be placed on a machine meanwhile: it is judged by the
    /// strictest of both. One whose call said so itself (`tools::CallStart`)
    /// stays as said; where how its thread is kept cannot be read, it is held
    /// as one kept off every machine.
    async fn publish_kept_off(&self, envelope: &mut Envelope) {
        let (Command::SidebarPageUpsert(_), Actor::Thread { thread }) = (&envelope.command, &envelope.actor) else { return };
        if matches!(envelope.shown, Shown::KeptOff { .. }) {
            return;
        }
        let everywhere = Shown::KeptOff { on: None };
        if self.files.get().is_some_and(|files| files.runs_over_link(thread)) {
            envelope.shown = everywhere;
            return;
        }
        let id = thread.clone();
        if let Some(kept_off) = self.record.read(move |store| store.sidebar_page_publisher_kept_off(&id)).await.unwrap_or(Some(everywhere)) {
            envelope.shown = kept_off;
        }
    }

    /// Refuses a View published by a thread on a turn that goes back to the
    /// hub's local key ([`pill_proto::Thread::local_key`]), in the record's
    /// own words. The record refuses it too, as it weighs the change
    /// (`reduce::direct`): here it is before the page's file is read on the
    /// thread's machine, its bundle tried, or its actions' machines asked. A
    /// member's own is refused at the socket (`socket::WEIGHED`).
    async fn publish_held(&self, envelope: &Envelope) -> Result<(), Rejected> {
        let (Command::SidebarPageUpsert(_), Actor::Thread { thread }) = (&envelope.command, &envelope.actor) else { return Ok(()) };
        let id = thread.clone();
        let marked = self.record.read(move |store| Ok(store.find::<pill_proto::Thread>(id.as_str())?.is_some_and(|row| row.local_key))).await.map_err(failed)?;
        if marked {
            return Err(Rejected::not_allowed(pill_record::LOCAL_KEY_REFUSED));
        }
        Ok(())
    }

    /// `sidebar_page.upsert` with `path`: the View's `index.html` read from
    /// the publishing thread's own machine, as `wiki.asset_upload` reads a
    /// file ([`crate::files::Files::thread_file`]: its folders alone, a
    /// cloud sandbox's there, never past `..`), at most a bundle's 2 MiB
    /// (more is refused before it is read whole), as UTF-8 text, and put in
    /// `html`. So the bundle tested is the bundle published, byte for byte,
    /// with no thread retyping it. A thread's alone; with `html` too, or on
    /// a pin, refused; a blank `path` is none. Every other command is left
    /// as it is.
    async fn read_sidebar_page_path(&self, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        let Command::SidebarPageUpsert(up) = command else { return Ok(()) };
        // Blank is absent: a harness may fill an optional string with "".
        let Some(path) = up.path.take().filter(|path| !path.trim().is_empty()) else { return Ok(()) };
        if up.html.is_some() {
            return Err(Rejected::invalid("give the page once: its `html` or a `path`, not both"));
        }
        if up.deliverable.is_some() || up.wiki_page.is_some() {
            return Err(Rejected::invalid("a pin carries no `html` or `path`: pin it alone, or publish a View of its own"));
        }
        let Actor::Thread { thread } = actor else {
            return Err(Rejected::invalid("a `path` is read from a thread's own folder: send the page's `html`"));
        };
        let files = self.files.get().ok_or_else(|| Rejected::invalid("this hub reads no files on its machines yet: send the page's `html`"))?;
        let own_only = matches!(self.sender_of(actor).await, crate::attachments::Sender::Contact(_));
        let most = pill_proto::SIDEBAR_PAGE_BUNDLE_MOST as u64;
        // A contact's conversation is told no more of its machine than
        // that the file could not be read there, as every reader says.
        let (_, bytes) = files.thread_file(&self.record, thread, &path, own_only, most).await.map_err(|why| match (&why, own_only) {
            (crate::files::FileError::Machine(_), true) => Rejected::invalid(format!("{} could not be read from this conversation's folder", path.trim())),
            _ => Rejected::invalid(format!("{} could not be read: {why}", path.trim())),
        })?;
        let html = String::from_utf8(bytes).map_err(|_| Rejected::invalid(format!("{} is not UTF-8 text: a View's `index.html` is", path.trim())))?;
        up.html = Some(html);
        Ok(())
    }

    /// `sidebar_page.dataset_put` with `path` or `attachment`: the dataset
    /// read from the calling thread's own machine, as a View's `path` is
    /// ([`WayIn::read_sidebar_page_path`]), or from a file the hub keeps,
    /// and put in `data` as the JSON it holds. Either is at most a dataset's
    /// 1 MiB as it is read (more is refused before it is read whole), and
    /// what it holds is held to that again as it is staged. One holding only
    /// `null` is refused, as inline `null` is.
    ///
    /// Nothing is read for one who may not touch the page: the record is
    /// asked first, and refuses in its own words. A kept file is one its
    /// sender may use for the page's project, as a wiki's picture is
    /// ([`WayIn::keep_wiki_asset`]): a thread of work's only once carried
    /// into that project, never one across a sealed compartment's wall, and
    /// any other is refused as one not kept. It stays kept, whatever comes
    /// of the dataset. A blank `path` is none; a command naming neither is
    /// left as it is.
    async fn read_dataset_source(&self, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        const NO_ATTACHMENT: &str = "no file is kept under that id for you to use";
        const MOST: u64 = pill_proto::SIDEBAR_PAGE_DATASET_MOST as u64;
        let Command::SidebarPageDatasetPut(put) = command else { return Ok(()) };
        // Blank is absent: a harness may fill an optional string with "".
        let path = put.path.take().filter(|path| !path.trim().is_empty());
        let attachment = put.attachment.take();
        if path.is_none() && attachment.is_none() {
            return Ok(());
        }
        if put.error.as_deref().is_some_and(|error| !error.trim().is_empty()) {
            return Err(Rejected::invalid("a dataset is filled (`data`, `path`, or `attachment`) or its attempt failed (`error`), not both"));
        }
        if put.data.is_some() || (path.is_some() && attachment.is_some()) {
            return Err(Rejected::invalid("give the dataset once: `data`, `path`, or `attachment`, not more than one"));
        }
        if !put.data_sha256.is_empty() {
            return Err(Rejected::invalid("`data_sha256` is the hub's to fill: give the dataset's `path` or `attachment` alone"));
        }
        let (who, page) = (actor.clone(), put.page.clone());
        let project = match self.record.read(move |store| Ok(store.sidebar_page_dataset_target(&who, &page))).await.map_err(failed)? {
            Ok(project) => project,
            Err(pill_record::StoreError::Refused(refused)) => return Err(*refused),
            Err(why) => return Err(failed(why)),
        };
        let (from, bytes) = if let Some(path) = path {
            let Actor::Thread { thread } = actor else {
                return Err(Rejected::invalid("a `path` is read from a thread's own folder: send the dataset's `data`, or an `attachment`"));
            };
            let files = self.files.get().ok_or_else(|| Rejected::invalid("this hub reads no files on its machines yet: send the dataset's `data`, or an `attachment`"))?;
            let own_only = matches!(self.sender_of(actor).await, crate::attachments::Sender::Contact(_));
            let path = path.trim().to_owned();
            // A contact's conversation is told no more of its machine than
            // that the file could not be read there, as every reader says.
            let (_, bytes) = files.thread_file(&self.record, thread, &path, own_only, MOST).await.map_err(|why| match (&why, own_only) {
                (crate::files::FileError::Machine(_), true) => Rejected::invalid(format!("{path} could not be read from this conversation's folder")),
                _ => Rejected::invalid(format!("{path} could not be read: {why}")),
            })?;
            (path, bytes)
        } else if let Some(asked) = attachment {
            let stores = self.stores.get().ok_or_else(|| Rejected::invalid(NO_ATTACHMENT))?;
            let sender = self.sender_of(actor).await;
            let (uploads, using, within) = (stores.uploads.clone(), sender.clone(), project.clone());
            let found = tokio::task::spawn_blocking(move || {
                crate::attachments::recall(&uploads, &asked).filter(|meta| {
                    meta.runs_at.is_none()
                        && crate::attachments::may_send(&uploads, &asked, &using)
                        // A thread of work's file only once carried into the
                        // page's own project; never onto a View of Home's.
                        && (!using.is_work() || within.as_ref().is_some_and(|within| crate::attachments::carried_into(&uploads, &asked, within)))
                })
            })
            .await
            .map_err(failed)?;
            // A thread's, the owner's assistant's too, held to what it may
            // use for this page's project ([`crate::deliverables::kept_seen`]):
            // never a file carried only across a sealed wall.
            let found = match (found, actor) {
                (Some(meta), Actor::Thread { thread }) if !matches!(sender, crate::attachments::Sender::Contact(_)) => {
                    crate::deliverables::kept_unseen(self, thread, sender, vec![meta.id.clone()], project).await.is_none().then_some(meta)
                }
                (found, _) => found,
            };
            let meta = found.ok_or_else(|| Rejected::invalid(NO_ATTACHMENT))?;
            if meta.size > MOST {
                return Err(Rejected::invalid(format!("{} is over the {} MiB a dataset holds", meta.name, MOST / (1024 * 1024))));
            }
            let (uploads, at) = (stores.uploads.clone(), meta.path);
            let bytes = tokio::task::spawn_blocking(move || crate::visual_render::kept_bytes(&uploads, &at, MOST)).await.map_err(failed)?.map_err(|_| Rejected::invalid(NO_ATTACHMENT))?;
            (meta.name, bytes)
        } else {
            unreachable!("one source, checked above");
        };
        // Parsed off the runtime: up to 1 MiB of it.
        let data = tokio::task::spawn_blocking(move || serde_json::from_slice::<Value>(&bytes)).await.map_err(failed)?;
        let data = data.map_err(|why| Rejected::invalid(format!("{from} is not JSON: {why}")))?;
        // Inline, `null` is no `data` at all. A failed export may write one:
        // never taken as a fresh dataset over the last good one.
        if data.is_null() {
            return Err(Rejected::invalid(format!("{from} holds only `null`, no dataset: send what it should hold, or say why the attempt failed in `error`")));
        }
        put.data = Some(data);
        Ok(())
    }

    /// The icon of its own a View or a pin is sent (`custom_icon`), made the
    /// one the record keeps: a brand is one there is a mark for
    /// ([`crate::sidebar_pages::brand_icons`]); a picture is one this hub
    /// keeps; an SVG is written again from its shapes alone
    /// ([`pill_proto::page_icon_svg`]). A `file` is read from the calling
    /// thread's own machine, as a View's `path` is
    /// ([`crate::files::Files::thread_file`]), and becomes one of those two:
    /// an SVG by its name or its first tag, else a picture by its bytes
    /// (`picture_upload` is a Hive's; this is any thread's that makes Views).
    ///
    /// Nothing is read, looked for or kept for one who may not touch the
    /// page: the record is asked first, and refuses in its own words, a
    /// contact's conversation among them. A new picture's bytes are handed
    /// back, kept only as the record is told ([`WayIn::record_and_after`]),
    /// so no refusal leaves one behind. Every other command is left as it is.
    async fn settle_page_icon(&self, actor: &Actor, command: &mut Command) -> Result<Option<Vec<u8>>, Rejected> {
        use pill_proto::SidebarPageCustomIconInput as Input;
        if !matches!(command, Command::SidebarPageUpsert(up) if up.custom_icon.is_some()) && !matches!(command, Command::SidebarPageUpdateMeta(meta) if meta.custom_icon.is_some()) {
            return Ok(None);
        }
        // The names alone: a bundle (at most 2 MiB) is not copied to be asked of.
        let asked = match &*command {
            Command::SidebarPageUpsert(up) => {
                let (page, project, home, deliverable, wiki_page) = (up.page.clone(), up.project.clone(), up.home, up.deliverable.clone(), up.wiki_page.clone());
                Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { page, project, home, deliverable, wiki_page, ..Default::default() })
            }
            other => other.clone(),
        };
        let who = actor.clone();
        match self.record.read(move |store| Ok(store.sidebar_page_icon_target(&who, &asked))).await.map_err(failed)? {
            Ok(()) => {}
            Err(pill_record::StoreError::Refused(refused)) => return Err(*refused),
            Err(why) => return Err(failed(why)),
        }
        let (Command::SidebarPageUpsert(pill_proto::SidebarPageUpsert { custom_icon: Some(sent), .. }) | Command::SidebarPageUpdateMeta(pill_proto::SidebarPageUpdateMeta { custom_icon: Some(sent), .. })) = command else {
            return Ok(None);
        };
        if let Input::File { path } = sent {
            let path = path.trim().to_owned();
            if path.is_empty() {
                return Err(Rejected::invalid("name the icon's file in `path`"));
            }
            let Actor::Thread { thread } = actor else {
                return Err(Rejected::invalid("an icon's `file` is read from a thread's own folder: send a `picture` or an `svg`"));
            };
            let files = self.files.get().ok_or_else(|| Rejected::invalid("this hub reads no files on its machines yet: send the icon as an `svg`, or a brand"))?;
            // One named an SVG is read no further than an SVG icon may go.
            let most = if path.to_ascii_lowercase().ends_with(".svg") { pill_proto::PAGE_ICON_SVG_MOST as u64 } else { pill_proto::PICTURE_MOST };
            let (name, bytes) = files.thread_file(&self.record, thread, &path, false, most).await.map_err(|why| Rejected::invalid(format!("{path} could not be read: {why}")))?;
            if !crate::sidebar_pages::is_svg_file(&name, &bytes) {
                let (at, _) = crate::pictures::Pictures::check(&bytes).map_err(|why| Rejected::invalid(format!("{path}: {why}, or an SVG")))?;
                *sent = Input::Picture { at };
                return Ok(Some(bytes));
            }
            let svg = String::from_utf8(bytes).map_err(|_| Rejected::invalid(format!("{path} is not UTF-8 text: an SVG is")))?;
            *sent = Input::Svg { svg };
        }
        match sent {
            Input::Brand { brand } => {
                let slug = pill_proto::page_icon_brand(brand).map_err(Rejected::invalid)?;
                if crate::sidebar_pages::brand_icons().binary_search(&slug.as_str()).is_err() {
                    return Err(Rejected::invalid(format!("there is no brand icon `{slug}`: `sidebar_page_guide` lists them (`brand_icons`). Send its mark as a `file` instead, or leave `custom_icon` out")));
                }
                *brand = slug;
            }
            Input::Picture { at } => {
                let named = at.trim().to_owned();
                *at = named.clone();
                let pictures = self.pictures.clone();
                if tokio::task::spawn_blocking(move || pictures.get(&named)).await.map_err(failed)?.is_none() {
                    return Err(Rejected::invalid("no picture is kept there: send the `file` itself, or the `at` that `picture_upload` answered"));
                }
            }
            Input::Svg { svg } => *svg = pill_proto::page_icon_svg(svg).map_err(Rejected::invalid)?,
            Input::File { .. } | Input::None => {}
        }
        Ok(None)
    }

    /// Keeps the picture a View's icon was read as, for the command about to
    /// be told: where it is kept, when it is new and may have to go again
    /// ([`crate::pictures::Pictures::settle`]).
    async fn keep_page_icon(&self, bytes: Vec<u8>) -> Result<Option<String>, Rejected> {
        let pictures = self.pictures.clone();
        tokio::task::spawn_blocking(move || {
            let new = pictures.put_for_now(&bytes)?;
            Ok::<_, String>(new.then(|| crate::pictures::Pictures::at_of(&bytes)))
        })
        .await
        .map_err(failed)?
        .map_err(Rejected::invalid)
    }

    /// A picture sent with `wiki.asset_upload` is kept by the hub
    /// ([`crate::wiki_assets`]), and the command goes on with where it is
    /// kept, what it is, its size and its file name; nothing of what the
    /// sender said of those is taken. Its bytes come in base64
    /// (`data_base64`), from a file a thread names on its own machine
    /// (`path`, read as any file it sends is,
    /// [`crate::files::Files::thread_file`]: a contact's conversation its
    /// own folder alone, never past `..`), or from a file the hub keeps
    /// already (`attachment`, one its sender may send,
    /// [`crate::attachments::may_send`], as a message would carry it; for
    /// a thread of work only one carried into its own project,
    /// [`crate::attachments::carried_into`]: by a message or an answer the
    /// owner's side sent there, or drawn for a thread there by
    /// `render.image`; so no file reaches a project's wiki across a
    /// project's or a sealed compartment's wall). Too large is refused
    /// before it is read whole, and so is a sender with no wiki to write
    /// to: the project is asked of the record before a byte is read. And
    /// nothing is written before the record says yes
    /// ([`pill_record::SqliteStore::wiki_asset_admit`]): room for one more
    /// picture there, so a refused upload never leaves a file behind;
    /// bytes that project's wiki has already are not written again. The
    /// bytes are sniffed and hashed once, off the runtime. A file the
    /// member uploaded only to make it a wiki's picture is forgotten once
    /// kept as one, or once its bytes are refused as no picture
    /// ([`crate::attachments::forget_unsent`]): that, and noting what was
    /// filled in by the command's id (so the same command told again is
    /// answered as it was the first time), is done only once the record
    /// took the upload ([`WayIn::after_files`]), from the [`Promotion`]
    /// given back here.
    ///
    /// On the heap, as `apply_now` is: `apply_now` awaits it.
    fn keep_wiki_asset<'a>(&'a self, id: &'a str, actor: &'a Actor, command: &'a mut Command) -> OnHeap<'a, Result<Option<Promotion>, Rejected>> {
        Box::pin(self.keep_wiki_asset_unboxed(id, actor, command))
    }

    /// Call only through `keep_wiki_asset`, which keeps this future on the
    /// heap.
    async fn keep_wiki_asset_unboxed(&self, id: &str, actor: &Actor, command: &mut Command) -> Result<Option<Promotion>, Rejected> {
        use pill_proto::WIKI_ASSET_RASTER_MOST;
        const NO_ATTACHMENT: &str = "no file is kept under that id for you to use";
        let Command::WikiAssetUpload(upload) = command else { return Ok(None) };
        if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. } | Actor::Hub) {
            return Err(Rejected::invalid("a wiki is written by threads, the member or the hub"));
        }
        upload.at.clear();
        upload.media_type.clear();
        upload.size = 0;
        // Blank is absent: a harness may fill an optional string with "" (a
        // blank `attachment` is read as none before it comes here).
        let filled = |text: &String| !text.trim().is_empty();
        let (path, data, attachment) = (upload.path.take().filter(filled), upload.data_base64.take().filter(filled), upload.attachment.take());
        let given = [path.is_some(), data.is_some(), attachment.is_some()].into_iter().filter(|given| *given).count();
        if given > 1 {
            return Err(Rejected::invalid("give the picture once: a `path`, `data_base64` or an `attachment`, one of them"));
        }
        if given == 0 {
            return Err(Rejected::invalid("give the picture: a `path` to a file on your machine, `data_base64` with its `filename`, or an `attachment`"));
        }
        // The sender's wiki (a project's or a contact's), as every wiki
        // command takes it, before a byte is read: one with no wiki to
        // write to costs no read.
        let (who, named, contact) = (actor.clone(), upload.project.clone(), upload.contact.clone());
        let wiki = self
            .record
            .read(move |store| match store.wiki_scope_to_write(&who, named.as_ref(), contact.as_ref()) {
                Ok(of) => Ok(Ok(of)),
                // Refused: in the record's own words, as its reducer would.
                Err(pill_record::StoreError::Refused(rejected)) => Ok(Err(*rejected)),
                Err(other) => Err(other),
            })
            .await
            .map_err(failed)??;
        // A kept file the member uploaded, to forget once it is used up.
        let mut promoted: Option<pill_proto::AttachmentId> = None;
        let (named, bytes) = if let Some(data) = data {
            // Too long to be at most 8 MiB, it is not read at all.
            if data.trim().len() as u64 > WIKI_ASSET_RASTER_MOST.div_ceil(3) * 4 {
                return Err(Rejected::invalid("a wiki picture holds at most 8 MiB (an SVG at most 2 MiB)"));
            }
            let bytes = crate::pictures::base64_decode(data.trim()).map_err(|_| Rejected::invalid("`data_base64` is not standard base64"))?;
            (None, bytes)
        } else if let Some(path) = path {
            let Actor::Thread { thread } = actor else {
                return Err(Rejected::invalid("a `path` is read from a thread's own machine: send the bytes in `data_base64`, with a `filename`"));
            };
            let files = self.files.get().ok_or_else(|| Rejected::invalid("this hub reads no files on its machines yet: send the bytes in `data_base64`"))?;
            let own_only = matches!(self.sender_of(actor).await, crate::attachments::Sender::Contact(_));
            let (name, bytes) = files.thread_file(&self.record, thread, &path, own_only, WIKI_ASSET_RASTER_MOST).await.map_err(|why| match (&why, own_only) {
                (crate::files::FileError::Machine(_), true) => Rejected::invalid(format!("{} could not be read from this conversation's folder", path.trim())),
                _ => Rejected::invalid(format!("{} could not be read: {why}", path.trim())),
            })?;
            (Some(name), bytes)
        } else if let Some(att) = attachment {
            // One its sender may send, as a message would carry it: any for
            // the member, the owner's for a thread of work, a contact's own
            // for its conversation. A thread of work's only once carried
            // into its own project (`carry`). Any other, or none, is
            // refused alike.
            let stores = self.stores.get().ok_or_else(|| Rejected::invalid(NO_ATTACHMENT))?;
            let sender = self.sender_of(actor).await;
            let using = sender.clone();
            let uploads = stores.uploads.clone();
            let (asked, within) = (att.clone(), wiki.project().cloned());
            let found = tokio::task::spawn_blocking(move || {
                crate::attachments::recall(&uploads, &asked).filter(|meta| {
                    meta.runs_at.is_none()
                        && crate::attachments::may_send(&uploads, &asked, &sender)
                        // A thread of work's file only once carried into its
                        // own project; never into a contact's wiki.
                        && (!sender.is_work() || within.as_ref().is_some_and(|within| crate::attachments::carried_into(&uploads, &asked, within)))
                })
            })
            .await
            .map_err(failed)?;
            // A thread's, the owner's assistant's too, held to what it may
            // use for this wiki's project ([`crate::deliverables::kept_seen`]):
            // never a file carried only across a sealed wall.
            let found = match (found, actor) {
                (Some(meta), Actor::Thread { thread }) if !matches!(using, crate::attachments::Sender::Contact(_)) => {
                    crate::deliverables::kept_unseen(self, thread, using, vec![meta.id.clone()], wiki.project().cloned()).await.is_none().then_some(meta)
                }
                (found, _) => found,
            };
            let Some(meta) = found else {
                // Told again once the file it named was kept and forgotten:
                // filled as it was the first time, so the record answers
                // with its first result.
                if let (Actor::Member { .. }, Some(noted)) = (actor, self.wiki_assets.promoted(id)) {
                    if self.recorded(id).await? {
                        upload.filename = Some(noted.filename);
                        upload.at = noted.at;
                        upload.media_type = noted.media_type;
                        upload.size = noted.size;
                        return Ok(None);
                    }
                }
                return Err(Rejected::invalid(NO_ATTACHMENT));
            };
            if meta.size > WIKI_ASSET_RASTER_MOST {
                return Err(Rejected::invalid("a wiki picture holds at most 8 MiB (an SVG at most 2 MiB)"));
            }
            let uploads = stores.uploads.clone();
            let at = meta.path.clone();
            let bytes = tokio::task::spawn_blocking(move || crate::visual_render::kept_bytes(&uploads, &at, WIKI_ASSET_RASTER_MOST))
                .await
                .map_err(failed)?
                .map_err(|_| Rejected::invalid(NO_ATTACHMENT))?;
            if matches!(actor, Actor::Member { .. }) {
                promoted = Some(att);
            }
            (Some(meta.name), bytes)
        } else {
            unreachable!("one source, checked above");
        };
        let given = upload.filename.clone().filter(|name| !name.trim().is_empty()).or(named);
        let filename = pill_proto::wiki_asset_filename(given.as_deref().unwrap_or_default()).map_err(Rejected::invalid)?;
        // What the record would refuse of the picture itself is refused
        // before anything is asked of it or kept.
        pill_proto::wiki_asset_words(upload.alt.as_deref(), "an asset's alt text").map_err(Rejected::invalid)?;
        pill_proto::wiki_asset_words(upload.caption.as_deref(), "an asset's caption").map_err(Rejected::invalid)?;
        // Sniffed and hashed once, off the runtime; the bytes come back.
        let name = filename.clone();
        let (bytes, checked, junk) = tokio::task::spawn_blocking(move || {
            let checked = crate::wiki_assets::WikiAssets::check(&bytes, &name);
            let junk = checked.is_err() && pill_proto::wiki_asset_kind(&bytes).is_none();
            (bytes, checked, junk)
        })
        .await
        .map_err(failed)?;
        let (at, kind) = match checked {
            Ok(checked) => checked,
            Err(why) => {
                // No picture under any name: a file the member uploaded for
                // this alone goes. A picture refused for its name (an SVG
                // not named `.svg`) or its size stays, to be tried again.
                if junk {
                    self.forget_promoted(promoted).await;
                }
                return Err(Rejected::invalid(why));
            }
        };
        // The record's word before a byte is written: room in the sender's
        // project, and whether that wiki has these bytes already.
        let (who, asked) = (actor.clone(), at.clone());
        let (named, contact) = (upload.project.clone(), upload.contact.clone());
        let had = self
            .record
            .read(move |store| match store.wiki_asset_admit_in(&who, named.as_ref(), contact.as_ref(), &asked) {
                Ok((_, had)) => Ok(Ok(had)),
                // Refused: in the record's own words, as its reducer would.
                Err(pill_record::StoreError::Refused(rejected)) => Ok(Err(*rejected)),
                Err(other) => Err(other),
            })
            .await
            .map_err(failed)??;
        let size = bytes.len() as u64;
        let store = self.wiki_assets.clone();
        let place = at.clone();
        // Written once the call is begun ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        if !(had && store.has(&at)) {
            tokio::task::spawn_blocking(move || store.put_at(&bytes, &place)).await.map_err(failed)?.map_err(Rejected::invalid)?;
        }
        let promotion = promoted.map(|attachment| Promotion { attachment, noted: crate::wiki_assets::Promoted { filename: filename.clone(), at: at.clone(), media_type: kind.to_owned(), size } });
        upload.filename = Some(filename);
        upload.at = at;
        upload.media_type = kind.to_owned();
        upload.size = size;
        Ok(promotion)
    }

    /// What becomes of the files a command named, once the record answered
    /// it (what it carried, [`carried_by`]; a wiki picture's
    /// [`Promotion`]):
    /// - Taken in any way (told again, or held for the member's yes, too):
    ///   each file a message or an answer carried is marked sent
    ///   ([`crate::attachments::sent`]), so it is never forgotten as a
    ///   wiki-only upload.
    /// - Taken as new, not only asked about: sent from the owner's side
    ///   (the member, the hub, the owner's assistant), each is noted as
    ///   carried into its thread's project ([`WayIn::note_carried`]). Never
    ///   from a thread of work: one sending itself a file never carries it
    ///   anywhere it was not already. And a member's upload made a wiki's
    ///   picture is noted by the command's id, then let go
    ///   ([`WayIn::forget_promoted`]).
    /// - Taken as new from a thread of work: only the files the hub read
    ///   where it runs and kept for this message (`promoted`,
    ///   [`WayIn::promote_files`]) are noted as carried, so the receiving
    ///   thread may read them by their ids; a file it named by an id it
    ///   already had is carried nowhere new.
    ///
    /// Refused, a reused id, an upload past a cap reached meanwhile: none
    /// of it, so nothing is marked and nothing kept is let go.
    ///
    /// On the heap, as `apply_now` is: `apply_now` awaits it.
    fn after_files<'a>(&'a self, id: &'a str, actor: &'a Actor, applied: &'a Result<Applied, Rejected>, carried: Vec<(Carried, Vec<pill_proto::AttachmentId>)>, promoted: Vec<(Carried, Vec<pill_proto::AttachmentId>)>, promotion: Option<Promotion>) -> OnHeap<'a, ()> {
        Box::pin(async move {
            let (Ok(done), Some(stores)) = (applied, self.stores.get()) else { return };
            if !carried.is_empty() {
                let uploads = stores.uploads.clone();
                let ids: Vec<pill_proto::AttachmentId> = carried.iter().flat_map(|(_, ids)| ids.iter().cloned()).collect();
                let _ = tokio::task::spawn_blocking(move || ids.iter().for_each(|id| crate::attachments::sent(&uploads, id))).await;
            }
            if done.replayed || matches!(done.output, pill_proto::Output::Raised { .. }) {
                return;
            }
            if !carried.is_empty() {
                match self.sender_of(actor).await {
                    crate::attachments::Sender::Owner => self.note_carried(actor, carried).await,
                    crate::attachments::Sender::Work(_) if !promoted.is_empty() => self.note_carried(actor, promoted).await,
                    _ => {}
                }
            }
            if let Some(promotion) = promotion.filter(|_| matches!(done.output, pill_proto::Output::WikiAsset { .. })) {
                let store = self.wiki_assets.clone();
                let (command, noted) = (id.to_owned(), promotion.noted);
                let _ = tokio::task::spawn_blocking(move || store.note_promoted(&command, &noted)).await;
                self.forget_promoted(Some(promotion.attachment)).await;
            }
        })
    }

    /// Refuses a command naming a file the hub no longer keeps
    /// ([`kept_files_named`]), or one its sender may not use
    /// ([`WayIn::named_unusable`]): the first of either, in the words of one
    /// it never kept ([`not_kept`]), so neither tells the other. Asked while
    /// they are held ([`hold_named`]), just before the record: looked up
    /// before that (`fill_stored`), or never, one may have been let go of
    /// since. A command told again is the record's to answer as it first
    /// did, whatever became of its files.
    async fn named_still_kept(&self, id: &str, actor: &Actor, command: &Command) -> Result<(), Rejected> {
        let named = kept_files_named(command);
        if named.is_empty() {
            return Ok(());
        }
        let unusable = self.named_unusable(actor, command).await?;
        let uploads = crate::deliverables::stores_of(self).uploads;
        let refused = tokio::task::spawn_blocking(move || named.into_iter().find(|file| unusable.contains(file) || crate::attachments::recall(&uploads, file).is_none())).await.map_err(failed)?;
        match refused {
            Some(file) if !self.recorded(id).await? => Err(Rejected::invalid(not_kept(&file))),
            _ => Ok(()),
        }
    }

    /// The kept files a deliverable's registration or revision, or an ask's
    /// outward drafts ([`drafted_by`]), name that `actor` may not use: held
    /// to what a message's or a note's are (`fill_stored`). A thread's to
    /// what it may use for the deliverable's project or the ask's thread
    /// ([`crate::deliverables::kept_seen`]), a contact's conversation's to
    /// its contact's own; the member's and the hub's to nothing; anyone
    /// else may use none. A revision may be the deliverable's own file where
    /// the member or the hub registered it
    /// ([`crate::deliverables::file_handed`]). One not kept is among them for a thread. None for
    /// any other command: its files were checked as they were looked up.
    async fn named_unusable(&self, actor: &Actor, command: &Command) -> Result<Vec<pill_proto::AttachmentId>, Rejected> {
        use crate::attachments::Sender;
        use crate::deliverables::KeptTarget;
        let (mut ids, target) = match command {
            Command::DeliverableRegister(a) => (deliverable_file(command).into_iter().cloned().collect(), a.project.clone().map_or(KeptTarget::None, KeptTarget::Project)),
            Command::DeliverableCommitRevision(a) => (deliverable_file(command).into_iter().cloned().collect(), KeptTarget::Deliverable(a.deliverable.clone())),
            Command::AskRaise(a) => (drafted_by(command), a.thread.clone().or_else(|| made_in_of(actor)).map_or(KeptTarget::None, KeptTarget::Thread)),
            Command::AskUpdate(a) => (drafted_by(command), KeptTarget::Ask(a.ask.clone())),
            _ => (Vec::new(), KeptTarget::None),
        };
        if ids.is_empty() {
            return Ok(ids);
        }
        let thread = match actor {
            Actor::Member { .. } | Actor::Hub => return Ok(Vec::new()),
            Actor::Thread { thread } => thread,
            _ => return Ok(ids),
        };
        if let Command::DeliverableCommitRevision(a) = command {
            let handed = crate::deliverables::file_handed(self, actor, &a.deliverable).await.map_err(failed)?;
            ids.retain(|file| handed.as_ref() != Some(file));
            if ids.is_empty() {
                return Ok(ids);
            }
        }
        let sender = self.sender_of(actor).await;
        if matches!(sender, Sender::Contact(_)) {
            let uploads = crate::deliverables::stores_of(self).uploads;
            return tokio::task::spawn_blocking(move || {
                ids.retain(|file| !crate::attachments::may_send(&uploads, file, &sender));
                ids
            })
            .await
            .map_err(failed);
        }
        let project = crate::deliverables::kept_project(self, thread, &sender, target).await;
        let seen = crate::deliverables::kept_seen(self, thread, sender, ids.clone(), project).await;
        ids.retain(|file| !seen.contains(file));
        Ok(ids)
    }

    /// Marks the kept files a taken command's outward drafts attach
    /// ([`drafted_by`]) sent ([`crate::attachments::sent`]).
    async fn mark_drafted(&self, command: &Command) {
        let drafted = drafted_by(command);
        let (false, Some(stores)) = (drafted.is_empty(), self.stores.get()) else { return };
        let uploads = stores.uploads.clone();
        let _ = tokio::task::spawn_blocking(move || drafted.iter().for_each(|id| crate::attachments::sent(&uploads, id))).await;
    }

    /// Forgets a file the member uploaded to make a wiki's picture of, now
    /// kept as one or refused as no picture under any name
    /// ([`crate::deliverables::forget_unreferenced`]: only one still marked
    /// as never sent, that no deliverable, revision or open ask keeps).
    /// Waits for the file's lock, so never called while one is held: a
    /// `wiki.asset_upload` holds none ([`kept_files_named`]).
    async fn forget_promoted(&self, promoted: Option<pill_proto::AttachmentId>) {
        let (Some(id), Some(stores)) = (promoted, self.stores.get()) else { return };
        crate::deliverables::forget_unreferenced(&self.record, stores.uploads.clone(), &id).await;
    }

    /// Notes the files a message or an answer the record took from the
    /// owner's side hands a thread as carried into that thread's project
    /// ([`crate::attachments::carry`]; [`WayIn::after_files`]): a thread of
    /// work there may then make one its wiki's picture. A thread with no
    /// project, or one not found, carries none anywhere.
    ///
    /// A thread's (the owner's assistant's) carries only into the projects
    /// it sees the work of, whatever the record took: a file is never
    /// noted as carried across a sealed wall by a thread on the near side.
    async fn note_carried(&self, actor: &Actor, to: Vec<(Carried, Vec<pill_proto::AttachmentId>)>) {
        let Some(stores) = self.stores.get() else { return };
        if to.is_empty() {
            return;
        }
        let by = actor.thread().cloned();
        let read = self
            .record
            .read(move |store| {
                let mine = match &by {
                    Some(by) => match store.find::<pill_proto::Thread>(by.as_str())? {
                        Some(row) => Some(crate::reach::reaching(store, &row)?),
                        // Not there: carries nothing.
                        None => return Ok(Vec::new()),
                    },
                    None => None,
                };
                let mut out = Vec::new();
                for (to, ids) in to {
                    let thread = match &to {
                        Carried::Thread(thread) => Some(thread.clone()),
                        Carried::Ask(ask) => store.find::<pill_proto::Ask>(ask.as_str())?.and_then(|ask| ask.thread),
                        Carried::Deliverable(_) | Carried::DeliverableNote(_) => None,
                    };
                    let project = match (to, thread) {
                        (_, Some(thread)) => store.find::<pill_proto::Thread>(thread.as_str())?.and_then(|thread| thread.project),
                        (Carried::Deliverable(deliverable), None) => store.find::<pill_proto::Deliverable>(deliverable.as_str())?.and_then(|d| d.project),
                        (Carried::DeliverableNote(note), None) => match store.find::<pill_proto::DeliverableNote>(note.as_str())? {
                            Some(note) => store.find::<pill_proto::Deliverable>(note.deliverable.as_str())?.and_then(|d| d.project),
                            None => None,
                        },
                        _ => None,
                    };
                    if let Some(project) = project {
                        if let Some(mine) = &mine {
                            if !pill_proto::sees_thread(mine, &crate::reach::of_work(store, Some(&project))?) {
                                continue;
                            }
                        }
                        out.push((project, ids));
                    }
                }
                Ok(out)
            })
            .await;
        let Ok(mut carried) = read else { return };
        // A thread carries only files it may itself use whole: none already
        // carried into a project whose work it does not see
        // ([`crate::deliverables::kept_seen`]).
        if let Actor::Thread { thread } = actor {
            let ids: Vec<pill_proto::AttachmentId> = carried.iter().flat_map(|(_, ids)| ids.iter().cloned()).collect();
            let seen = crate::deliverables::kept_seen(self, thread, crate::attachments::Sender::Owner, ids, None).await;
            for (_, ids) in &mut carried {
                ids.retain(|id| seen.contains(id));
            }
        }
        let uploads = stores.uploads.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for (project, ids) in carried {
                for id in ids {
                    crate::attachments::carry(&uploads, &id, &project);
                }
            }
        })
        .await;
    }

    /// A file sent with `attachment.upload` is kept by the hub, off the
    /// runtime (decoded, sniffed, a preview made of a picture a model may
    /// not take as it is), and the command goes on with what was kept.
    /// Of any size: one piece is bounded by what one frame holds, and a
    /// larger file comes in pieces (`upload_id`, `offset`, `done`). A
    /// piece with more to follow is held, and answered here (`Some`): the
    /// record is told nothing until the last. The member's alone: nothing
    /// is kept for any other sender.
    async fn keep_attachment(&self, id: &str, actor: &Actor, command: &mut Command) -> Result<Option<Applied>, Rejected> {
        let Command::AttachmentUpload(upload) = command else { return Ok(None) };
        if !matches!(actor, Actor::Member { .. }) {
            return Err(Rejected::MembersOnly { command: "attachment.upload".into() });
        }
        // Kept once the call is begun ([`crate::record::begin_call`]).
        crate::record::begin_call().await;
        upload.kept = None;
        let pieces = match upload.upload_id.as_deref() {
            Some(upload_id) => {
                crate::attachments::upload_id_ok(upload_id).map_err(Rejected::invalid)?;
                let offset = upload.offset.ok_or_else(|| Rejected::invalid("a piece names its `offset`: where it begins in the file, 0 for the first"))?;
                Some((upload_id.to_owned(), offset, upload.done.unwrap_or(true)))
            }
            None if upload.offset.is_some() || upload.done.is_some() => {
                return Err(Rejected::invalid("`offset` and `done` are for a file sent in pieces: name its `upload_id` too"));
            }
            None => None,
        };
        // Its bytes: as they came after the command (`raw`, a binary line; the
        // feed also puts a line's base64 here, decoded), or in base64 (`data`:
        // the hub's own ways in). The last piece may hold nothing more.
        let raw = upload.raw.take().map(|raw| raw.0);
        let data = upload.data.take();
        let last = matches!(pieces, Some((_, _, true)));
        // One piece, or a file sent whole, holds at most 25 MiB: too long to
        // be, it is not decoded at all. A larger file goes in pieces.
        let most = crate::attachments::UPLOAD_MOST;
        let too_long = match (&raw, &data) {
            (Some(_), Some(_)) => return Err(Rejected::invalid("a piece goes in `data` or after the command, not both")),
            (Some(raw), None) => raw.len() as u64 > most,
            (None, Some(data)) => data.trim().len() as u64 > most.div_ceil(3) * 4,
            (None, None) if last => false,
            (None, None) => return Err(Rejected::invalid("send the file in `data`, in base64")),
        };
        if too_long {
            return Err(Rejected::invalid(format!("one piece holds at most {}: send a larger file in pieces, with `upload_id`, `offset` and `done`", crate::attachments::size_words(most))));
        }
        // What it holds, kept in the command before anything else: told
        // again with the same id, the same bytes are the same command and
        // other bytes a reused id. Told by its bytes, never by how they came
        // (as they are, or in base64), so a piece sent as its bytes and sent
        // again in base64 after a line drop is the same command. A piece is
        // told by where it goes too. Decoded and hashed off the runtime, once.
        let head = match &pieces {
            None => String::new(),
            Some((upload_id, offset, done)) => format!("{upload_id}:{offset}:{done}:"),
        };
        let (bytes, digest) = tokio::task::spawn_blocking(move || {
            let bytes = match (raw, data) {
                (Some(raw), _) => raw,
                (None, Some(data)) if !data.trim().is_empty() => crate::pictures::base64_decode(data.trim()).map_err(|_| "the file's `data` is not base64: send it in the standard alphabet, with no spaces or line breaks".to_owned())?,
                (None, _) => Vec::new(),
            };
            let digest = upload_digest(&head, &bytes);
            Ok::<_, String>((bytes, digest))
        })
        .await
        .map_err(failed)?
        .map_err(Rejected::invalid)?;
        upload.digest = digest;
        // Told again under the same id (a lost answer, the outbox sending
        // it once more): the record answers with what it kept the first
        // time, so nothing is kept again and no second file is left behind.
        // A piece with more to follow is never recorded: told again, the
        // hub finds its bytes already in place.
        if matches!(pieces, None | Some((_, _, true))) && self.recorded(id).await? {
            return Ok(None);
        }
        let stores = self.stores.get().cloned().ok_or_else(|| Rejected::invalid("this hub keeps no files"))?;
        let name = upload.name.clone().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
        if name.as_ref().is_some_and(|n| n.chars().count() > pill_proto::attach::NAME_MOST) {
            return Err(Rejected::invalid("a file's name is at most 1000 characters"));
        }
        let mime = upload.mime.clone();
        let now = self.clock.now();
        let uploads = stores.uploads.clone();
        let dictation = self.places.dictation.clone();
        let (had_pinned, kept) = tokio::task::spawn_blocking(move || {
            let had_pinned = dictation.pinned_ffmpeg_in_place();
            let kept = match pieces {
                None => crate::attachments::keep_upload(&stores, &bytes, name.as_deref(), mime.as_deref(), now).map(|meta| crate::attachments::Piece::Kept(Box::new(meta))),
                Some((upload_id, offset, done)) => crate::attachments::keep_piece(&stores, &upload_id, offset, &bytes, done, name.as_deref(), mime.as_deref(), now),
            };
            (had_pinned, kept)
        })
        .await
        .map_err(failed)?;
        match kept.map_err(Rejected::invalid)? {
            crate::attachments::Piece::Held { .. } => Ok(Some(Applied { revision: self.record.revision(), events: Vec::new(), output: pill_proto::Output::Done, replayed: false })),
            crate::attachments::Piece::Kept(kept) => {
                // A clip's or recording's smaller copy, made in the
                // background: this device's next command never waits on it.
                crate::attachments::media_preview_later(&uploads, &kept);
                // So is a HEIC's preview, where it waits on the hub's FFmpeg
                // to be installed.
                crate::attachments::heif_preview_later(&uploads, &kept, &self.places.dictation, had_pinned);
                upload.kept = Some(*kept);
                Ok(None)
            }
        }
    }

    /// The files a `thread.send_attached` names by id (in `attachments`,
    /// and inline as `[[pill:att:…]]`), as the hub keeps them: whatever
    /// the sender put in `stored` is replaced. One the hub does not keep,
    /// or the sender may not send (a thread of work sends the owner's
    /// files alone), is refused, the same way either way.
    ///
    /// Reached before the call is begun ([`crate::record::begin_call`]) for a
    /// `thread.send_attached`, sent as one or made of a `thread.send` or a
    /// `thread.steer` (`carry_named_files`), all of which stay cancellable
    /// while they wait for the writer ([`CANCELLABLE_QUEUED`]): it only checks
    /// and reads. Anything it is ever made to write begins the call first.
    async fn fill_stored(&self, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        if matches!(command, Command::AskAnswer(_) | Command::AskAnswerMany(_) | Command::ThreadRespond(_) | Command::AskWithdraw(_)) {
            return self.fill_answer_files(actor, command).await;
        }
        if let Command::ChannelInAppSend(send) = command {
            return self.fill_in_app_stored(actor, send).await;
        }
        if matches!(command, Command::DeliverableNoteAdd(_) | Command::DeliverableNoteUpdate(_) | Command::DeliverableNoteSendBatch(_) | Command::DeliverableAnswerReview(_)) {
            return Box::pin(self.fill_deliverable_note_files(actor, command)).await;
        }
        let Command::ThreadSendAttached(send) = command else { return Ok(()) };
        // Both the hub's alone: what a caller put in either is dropped. The
        // files a thread names by their paths are kept later, as the last
        // step before the record ([`WayIn::promote_files`]).
        send.stored.clear();
        send.promoted_files.clear();
        // Checked whole first (its parts in their bounds; its words and
        // comments of any length): nothing unchecked is ever scanned here.
        send.check().map_err(Rejected::invalid)?;
        let ids: Vec<pill_proto::AttachmentId> = send.wanted().attachments.into_iter().map(|(id, _)| id).collect();
        if ids.is_empty() {
            return Ok(());
        }
        let Some(stores) = self.stores.get().cloned() else {
            return Err(Rejected::invalid("this hub keeps no files"));
        };
        let sender = self.sender_of(actor).await;
        // A thread's, the owner's assistant's too, held first to what it
        // may use for the thread it sends to ([`crate::deliverables::kept_seen`]),
        // in the order named: one not kept and one behind a wall are
        // refused alike, whichever comes first. That thread's project
        // counts only when it sees it, so a send to a thread across a
        // sealed wall tells nothing of where a file was carried.
        if let Actor::Thread { thread } = actor {
            if !matches!(sender, crate::attachments::Sender::Contact(_)) {
                let project = crate::deliverables::kept_project(self, thread, &sender, crate::deliverables::KeptTarget::Thread(send.thread.clone())).await;
                if let Some(id) = crate::deliverables::kept_unseen(self, thread, sender.clone(), ids.clone(), project).await {
                    return Err(Rejected::invalid(not_kept(&id)));
                }
            }
        }
        let root = stores.uploads.clone();
        send.stored = tokio::task::spawn_blocking(move || crate::attachments::kept_for(&root, &ids, &sender)).await.map_err(failed)?.map_err(Rejected::invalid)?;
        Ok(())
    }

    /// The files a deliverable's note or reply carries (`deliverable.note_add`,
    /// `deliverable.note_update`'s `files`), as the hub keeps them: whatever
    /// a caller sent as `stored` is dropped, and each id named is looked up
    /// among the files this sender may send. A thread's are held first to
    /// what it may use for the deliverable's project
    /// ([`crate::deliverables::kept_seen`]): one not kept and one behind a
    /// sealed wall are refused alike. How many, and none twice, is the
    /// record's to judge (more than a note takes are left unread).
    async fn fill_deliverable_note_files(&self, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        let replies = match command {
            Command::DeliverableNoteAdd(a) => {
                a.stored = self.kept_note_files(actor, a.files.clone(), crate::deliverables::KeptTarget::Deliverable(a.deliverable.clone())).await?;
                return Ok(());
            }
            Command::DeliverableNoteUpdate(a) => {
                a.stored = self.kept_note_files(actor, a.files.clone().unwrap_or_default(), crate::deliverables::KeptTarget::DeliverableNote(a.note.clone())).await?;
                return Ok(());
            }
            // The replies a send carries (#36396): each a reply's own, held to
            // its note's project, as `deliverable.note_update`'s.
            Command::DeliverableNoteSendBatch(a) => &mut a.replies,
            Command::DeliverableAnswerReview(a) => &mut a.replies,
            _ => return Ok(()),
        };
        for reply in replies.iter_mut() {
            reply.stored = self.kept_note_files(actor, reply.files.clone(), crate::deliverables::KeptTarget::DeliverableNote(reply.note.clone())).await?;
        }
        Ok(())
    }

    /// What the hub keeps of the files one note or reply names, in the order
    /// named (none twice): empty when none are named or more than a note
    /// takes (the record refuses those). A thread's are held first to what
    /// it may use for `target`'s project ([`crate::deliverables::kept_seen`]):
    /// one not kept and one behind a sealed wall are refused alike.
    async fn kept_note_files(&self, actor: &Actor, files: Vec<pill_proto::AttachmentId>, target: crate::deliverables::KeptTarget) -> Result<Vec<pill_proto::StoredFile>, Rejected> {
        if files.is_empty() || files.len() > pill_proto::ask::FILE_PART_MOST {
            return Ok(Vec::new());
        }
        let mut ids: Vec<pill_proto::AttachmentId> = Vec::with_capacity(files.len());
        for id in files {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let Some(stores) = self.stores.get().cloned() else {
            return Err(Rejected::invalid("this hub keeps no files"));
        };
        let sender = self.sender_of(actor).await;
        if let Actor::Thread { thread } = actor {
            if !matches!(sender, crate::attachments::Sender::Contact(_)) {
                let project = crate::deliverables::kept_project(self, thread, &sender, target).await;
                if let Some(id) = crate::deliverables::kept_unseen(self, thread, sender.clone(), ids.clone(), project).await {
                    return Err(Rejected::invalid(not_kept(&id)));
                }
            }
        }
        let root = stores.uploads.clone();
        let kept = tokio::task::spawn_blocking(move || crate::attachments::kept_for(&root, &ids, &sender)).await.map_err(failed)?.map_err(Rejected::invalid)?;
        Ok(kept.iter().map(pill_proto::StoredFile::from).collect())
    }

    /// The asks a command answers (`ask.answer`, `ask.answer_many`,
    /// `thread.respond`), each held (`answering`), taken in the order of
    /// their ids so two commands answering several of the same asks never
    /// each hold one the other waits on. None for any other command.
    ///
    /// Always before the vault ([`WayIn::vault_writing`]), never while it is
    /// held: an answer that may drop a secret takes the vault with its asks
    /// held (`record_and_after`).
    async fn hold_asks(&self, command: &Command) -> AsksHeld {
        let mut asks: Vec<String> = match command {
            Command::AskAnswer(a) => vec![a.ask.as_str().to_owned()],
            Command::AskAnswerMany(a) => a.answers.iter().map(|one| one.ask.as_str().to_owned()).collect(),
            Command::ThreadRespond(a) => vec![a.request.clone()],
            _ => return Vec::new(),
        };
        asks.sort();
        asks.dedup();
        let locks: Vec<Arc<tokio::sync::Mutex<()>>> = {
            let mut answering = self.lock(&self.answering);
            answering.retain(|_, one| one.strong_count() > 0);
            asks.into_iter()
                .map(|ask| {
                    if let Some(one) = answering.get(&ask).and_then(std::sync::Weak::upgrade) {
                        return one;
                    }
                    let one = Arc::new(tokio::sync::Mutex::new(()));
                    answering.insert(ask, Arc::downgrade(&one));
                    one
                })
                .collect()
        };
        let mut held = Vec::with_capacity(locks.len());
        for one in locks {
            held.push(one.lock_owned().await);
        }
        held
    }

    /// The files an answer uploads (`AnswerValue::Files`) or attaches to
    /// its note (`note_files`), as the hub keeps them: whatever a caller
    /// sent as `stored`, `note_stored` or `kept_files` is dropped, and
    /// each id named is looked up among the files this sender may send.
    /// One it does not keep, or keeps for someone else, refuses the
    /// answer. What the part takes (how many, none twice) is the
    /// record's to judge.
    ///
    /// The ask keeps only what shows each file ([`pill_proto::StoredFile`]);
    /// the hub's whole record of it rides beside the answer (`kept_files`)
    /// for the asker to be handed. So do the files of parts of the same
    /// asks answered before (by an earlier command), which the asker is
    /// handed when this one finishes the ask; one the hub no longer keeps
    /// is left out.
    ///
    /// A dismissal's note (`ask.withdraw`) is held to all the same, but
    /// carries its own files alone: it finishes no answer.
    async fn fill_answer_files(&self, actor: &Actor, command: &mut Command) -> Result<(), Rejected> {
        use std::collections::{HashMap, HashSet};
        // Only a member, or the owner's own assistant thread acting for him,
        // answers many at once (the record refuses anyone else): nothing a
        // caller said of its files stays, and nothing is looked up for one
        // it refuses.
        let batch = matches!(command, Command::AskAnswerMany(_));
        let respond = matches!(command, Command::ThreadRespond(_));
        // The files each answer names, by the ask it answers: a thread's are
        // held below to what it may use for that ask's thread.
        let by_ask: Vec<(pill_proto::AskId, Vec<pill_proto::AttachmentId>)> = match (actor, &*command) {
            (Actor::Thread { .. }, Command::AskAnswer(a)) => vec![(a.ask.clone(), answer_files(&a.value, &a.note_files))],
            (Actor::Thread { .. }, Command::AskWithdraw(a)) => vec![(a.ask.clone(), noted_files(&a.note_files))],
            (Actor::Thread { .. }, Command::AskAnswerMany(a)) => a.answers.iter().map(|one| (one.ask.clone(), answer_files(&one.value, &one.note_files))).collect(),
            _ => Vec::new(),
        };
        let may_batch = batch
            && match actor {
                Actor::Member { .. } => true,
                Actor::Thread { thread } => {
                    let thread = thread.clone();
                    // The workspace by its key alone: never behind the
                    // shared queue's long reads.
                    self.record
                        .read_fast(move |store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).is_some_and(|own| own == thread)))
                        .await
                        .unwrap_or(false)
                }
                _ => false,
            };
        let asks = answered_asks(command).unwrap_or_default();
        // Each answer's value, the files attached to its note with what the
        // hub kept of them, and the hub's whole record of every file.
        type Noted<'c> = (&'c Vec<pill_proto::AttachmentId>, &'c mut Vec<pill_proto::StoredFile>);
        let (mut values, mut notes, kept_files): (Vec<&mut pill_proto::AnswerValue>, Vec<Noted<'_>>, &mut Vec<pill_proto::AttachmentMeta>) = match command {
            Command::AskAnswer(a) => {
                let pill_proto::command::AskAnswer { value, note_files, note_stored, kept_files, .. } = a;
                (vec![value], vec![(&*note_files, note_stored)], kept_files)
            }
            Command::AskAnswerMany(a) => {
                let (mut values, mut notes) = (Vec::with_capacity(a.answers.len()), Vec::with_capacity(a.answers.len()));
                for one in a.answers.iter_mut() {
                    let pill_proto::command::OneAnswer { value, note_files, note_stored, .. } = one;
                    values.push(value);
                    notes.push((&*note_files, note_stored));
                }
                (values, notes, &mut a.kept_files)
            }
            Command::ThreadRespond(a) => (Vec::new(), Vec::new(), &mut a.kept_files),
            Command::AskWithdraw(a) => {
                let pill_proto::command::AskWithdraw { note_files, note_stored, kept_files, .. } = a;
                (Vec::new(), vec![(&*note_files, note_stored)], kept_files)
            }
            _ => return Ok(()),
        };
        values.iter_mut().for_each(|value| value.clear_stored());
        notes.iter_mut().for_each(|(_, stored)| stored.clear());
        kept_files.clear();
        if batch && !may_batch {
            return Ok(());
        }
        // `thread.respond` is a member's alone (the record refuses anyone
        // else): nothing is looked up for one it refuses.
        if respond && !matches!(actor, Actor::Member { .. }) {
            return Ok(());
        }
        // Each file named, once, in the order first named. More than a part
        // takes is refused by the record, unread.
        // Those attached to a note count with those uploaded as answers.
        let mut seen: HashSet<pill_proto::AttachmentId> = HashSet::new();
        let mut ids: Vec<pill_proto::AttachmentId> = Vec::new();
        let named = values
            .iter()
            .filter_map(|value| match &**value {
                pill_proto::AnswerValue::Files { files, .. } => Some(files),
                _ => None,
            })
            .chain(notes.iter().map(|(files, _)| *files));
        for files in named {
            if files.len() > pill_proto::ask::FILE_PART_MOST {
                continue;
            }
            for id in files {
                if seen.insert(id.clone()) {
                    ids.push(id.clone());
                }
            }
        }
        drop(seen);
        if ids.len() > pill_proto::ask::FILE_BATCH_MOST {
            return Err(Rejected::invalid(format!("one answer uploads at most {} different files", pill_proto::ask::FILE_BATCH_MOST)));
        }
        // The files parts of these asks were answered with before, as the
        // asks are now: none named again here.
        let earlier: Vec<pill_proto::AttachmentId> = if asks.is_empty() {
            Vec::new()
        } else {
            let named: HashSet<pill_proto::AttachmentId> = ids.iter().cloned().collect();
            // Each ask by its key alone, under its lock: never behind the
            // shared queue's long reads (but a batch past
            // `FAST_ANSWER_BATCH_MOST`, `read_asks`).
            self.read_asks(asks.len(), move |store| {
                let mut earlier: Vec<pill_proto::AttachmentId> = Vec::new();
                for ask in asks {
                    let Some(ask) = store.find::<pill_proto::Ask>(ask.as_str())? else { continue };
                    for given in ask.parts.iter().filter_map(|part| part.answer.as_ref()) {
                        let uploaded = match &given.value {
                            pill_proto::AnswerValue::Files { files, .. } => files.as_slice(),
                            _ => &[],
                        };
                        for id in uploaded.iter().chain(&given.note_files) {
                            if !named.contains(id) && !earlier.contains(id) {
                                earlier.push(id.clone());
                            }
                        }
                    }
                }
                Ok(earlier)
            })
            .await
            .map_err(failed)?
        };
        if ids.is_empty() && earlier.is_empty() {
            return Ok(());
        }
        let Some(stores) = self.stores.get().cloned() else {
            if ids.is_empty() {
                return Ok(());
            }
            return Err(Rejected::invalid("this hub keeps no files"));
        };
        let sender = self.sender_of(actor).await;
        // A thread's, the owner's assistant's too, held first to what it
        // may use for each ask's thread ([`crate::deliverables::kept_seen`]),
        // in the order named: one not kept and one behind a wall are
        // refused alike, whichever comes first. That thread's project
        // counts only when it sees it, so an answer to an ask across a
        // sealed wall tells nothing of where a file was carried.
        if let Actor::Thread { thread } = actor {
            if !matches!(sender, crate::attachments::Sender::Contact(_)) {
                for (ask, ids) in by_ask.into_iter().filter(|(_, ids)| !ids.is_empty()) {
                    let project = crate::deliverables::kept_project(self, thread, &sender, crate::deliverables::KeptTarget::Ask(ask)).await;
                    if let Some(id) = crate::deliverables::kept_unseen(self, thread, sender.clone(), ids, project).await {
                        return Err(Rejected::invalid(not_kept(&id)));
                    }
                }
            }
        }
        let root = stores.uploads.clone();
        let (kept, before) = tokio::task::spawn_blocking(move || {
            let kept = if ids.is_empty() { Vec::new() } else { crate::attachments::kept_for(&root, &ids, &sender)? };
            // Checked as their sender's when they were answered: only
            // looked up now, a file no longer kept left out.
            let before: Vec<pill_proto::AttachmentMeta> = earlier.iter().filter_map(|id| crate::attachments::recall(&root, id)).collect();
            Ok::<_, String>((kept, before))
        })
        .await
        .map_err(failed)?
        .map_err(Rejected::invalid)?;
        let by_id: HashMap<pill_proto::AttachmentId, pill_proto::AttachmentMeta> = kept.iter().map(|meta| (meta.id.clone(), meta.clone())).collect();
        for value in values {
            if let pill_proto::AnswerValue::Files { files, stored } = value {
                if files.len() > pill_proto::ask::FILE_PART_MOST {
                    continue;
                }
                *stored = files.iter().filter_map(|id| by_id.get(id)).map(pill_proto::StoredFile::from).collect();
            }
        }
        for (files, stored) in notes {
            if files.len() > pill_proto::ask::FILE_PART_MOST {
                continue;
            }
            *stored = files.iter().filter_map(|id| by_id.get(id)).map(pill_proto::StoredFile::from).collect();
        }
        *kept_files = kept;
        kept_files.extend(before);
        Ok(())
    }

    /// Whether the record took a command of this id already.
    async fn recorded(&self, id: &str) -> Result<bool, Rejected> {
        let id = id.to_owned();
        self.record.read(move |store| store.recorded(&id)).await.map_err(|err| Rejected::Failed { error: err.to_string() })
    }

    /// A page's content, sent with `page.create` or `page.add_version`, is
    /// kept by the hub, and the command goes on with only where it is kept.
    /// A blob named without content must be one this hub keeps.
    fn keep_page(&self, command: &mut Command) -> Result<(), Rejected> {
        let (content, blob) = match command {
            Command::PageCreate(page) => (&mut page.content, &mut page.blob),
            Command::PageAddVersion(page) => (&mut page.content, &mut page.blob),
            _ => return Ok(()),
        };
        match content.take() {
            Some(content) => {
                if content.trim().is_empty() {
                    return Err(Rejected::invalid("a page's content is empty"));
                }
                let kept = self.pages.put(&content).map_err(Rejected::invalid)?;
                if !blob.is_empty() && *blob != kept {
                    return Err(Rejected::invalid("`blob` is not where that content is kept: send the content alone"));
                }
                *blob = kept;
            }
            // Named by its blob alone: made new, so the sweep of what no
            // page names (`pages::collect`) never takes it before the
            // record does.
            None if self.pages.get(blob).is_none() || !self.pages.touch(blob) => {
                return Err(Rejected::invalid("give the page's content (`content`); no content is kept under that blob"));
            }
            None => {}
        }
        Ok(())
    }

    /// A reader's text, sent as a connection's `reader` (it starts with
    /// `#!`), is kept by the hub, and the command goes on with only where it
    /// is kept (`sha256:`), so the record keeps no program. A `sha256:`
    /// reader named without its text must be one this hub keeps. Anything
    /// else (`cli:`, `mcp:`, an older reference) goes on as it is.
    ///
    /// The text goes on beside it too (`reader_text`), set here alone and
    /// never from what the caller sent, so the member's ask on a thread's
    /// reader shows what would run word for word; the record keeps it
    /// nowhere.
    fn keep_reader(&self, command: &mut Command) -> Result<(), Rejected> {
        let (reader, reader_text) = match command {
            Command::ConnectionMake(make) => (&mut make.reader, &mut make.reader_text),
            Command::ConnectionUpdate(update) => (&mut update.reader, &mut update.reader_text),
            _ => return Ok(()),
        };
        // Only the hub says what text a kept reader is.
        *reader_text = None;
        let text = reader.trim_start();
        if text.starts_with("#!") {
            pill_proto::wire::reader_interpreter(text).map_err(Rejected::invalid)?;
            let text = text.to_owned();
            *reader = self.reader_texts.put(&text).map_err(Rejected::invalid)?;
            *reader_text = Some(text);
        } else if reader.starts_with("sha256:") {
            let Some(kept) = self.reader_texts.get(reader) else {
                return Err(Rejected::invalid("no reader's text is kept under that blob: send the reader's text itself, starting with its `#!` line"));
            };
            *reader_text = Some(kept);
        }
        Ok(())
    }

    /// What the hub does once the record has taken a command: a node or a
    /// device that was paired, renamed or revoked is read again from the
    /// record, and what a revoked one held stops working at once.
    ///
    /// On the heap, as `apply_now` is: `apply_now` awaits it, and so it is
    /// on the stack each time a yes is finished. `device`: the one the
    /// command came from ([`device_of`]).
    fn beside<'a>(&'a self, id: &'a str, actor: &'a Actor, device: Option<&'a DeviceId>, command: Command, applied: Applied) -> OnHeap<'a, Result<Applied, Rejected>> {
        Box::pin(self.beside_unboxed(id, actor, device, command, applied))
    }

    /// Call only through `beside`, which keeps this future on the heap.
    async fn beside_unboxed(&self, id: &str, actor: &Actor, device: Option<&DeviceId>, command: Command, applied: Applied) -> Result<Applied, Rejected> {
        // An ask the command did not name, withdrawn as a side effect (a
        // project archived, an item dropped, a yes that ends the others):
        // what was staged for it is let go off the command's lane, only
        // while anything is kept staged. Nothing is read otherwise.
        if withdrew_another_ask(&command, &applied) && Staged::kept(&self.keys).any() {
            self.sweep_staged_later();
        }
        // What an ask unlocked of the vault ends with it, or with its yes.
        for event in applied.events.iter().filter(|event| matches!(event.kind, pill_proto::EventKind::AskWithdrawn | pill_proto::EventKind::AskTakenBack)) {
            self.keys.unlocks.revoke_ask(event.row.id.as_str());
        }
        // A thread's setting the record only asked the member about: nothing
        // of it is done here yet. His yes sends it again as him.
        if matches!(applied.output, pill_proto::Output::Raised { .. }) && command.caller() == Caller::Member {
            return Ok(applied);
        }
        if answered_asks(&command).is_some() {
            return self.finish_approved(actor, device, &command, applied).await;
        }
        // An ask withdrawn or taken back: a profile's secret staged for it is
        // dropped. An ask withdrawn, an answer taken back or an ask
        // rewritten: a provider key staged for it may be done with. Swept
        // now, before the answer, only when that ask stages one ([`Staged`]):
        // any other ask (nearly every one) reads nothing more.
        let ended = match &command {
            Command::AskWithdraw(a) => Some((&a.ask, true)),
            Command::AskTakeBack(a) => Some((&a.ask, true)),
            Command::AskEdit(a) => Some((&a.ask, false)),
            _ => None,
        };
        if let Some((ask, setup)) = ended {
            built_on_heap(|| self.sweep_staged_for(ask, setup)).await;
        }
        // Its thread archived or removed: what was staged for one of its
        // asks is let go, off the command's lane (the asks it ended are read
        // whole), and only while anything is kept staged at all.
        if matches!(command, Command::ThreadArchive(_) | Command::ThreadRemove(_) | Command::ThreadsSettleIdle(_)) && Staged::kept(&self.keys).any() {
            self.sweep_staged_later();
        }
        // A no, or words, on a key setup's change taken back, its staged
        // key let go meanwhile: the paste that named it is taken back too
        // (TP-3 Review 2 P2-A).
        if let Command::AskTakeBack(back) = &command {
            built_on_heap(|| self.restage_dropped_key(id, actor, &back.ask)).await;
        }
        match &command {
            // A message on a channel goes out now, once: the record took
            // it first, and a repeat of the command is never here. So does
            // the Assistant's reply once to a waiting sender. An
            // agent-to-agent decision (`assistant.a2a.reply`) sends nothing
            // on a channel: the owner is told on `channel_send` alone.
            Command::ChannelSend(_) | Command::AssistantRequestReplyOnce(_) => {
                return self.send_beside(id, actor, &command, applied).await;
            }
            // An edit, or a message taken back, goes out now, once, as a
            // reaction does; what became of it is recorded the same way.
            Command::ChannelEdit(_) | Command::ChannelUnsend(_) => {
                return self.change_beside(id, actor, applied).await;
            }
            // On the heap: `beside` is on every command's path, and these
            // hold a pairing's whole answer.
            // The In-app channel added is up at once: nothing to sign in to.
            Command::ChannelAdd(add) if add.plugin.as_deref().is_some_and(pill_proto::is_in_app_plugin) => {
                built_on_heap(|| crate::in_app::healthy(&self.record, &add.name)).await;
            }
            Command::ChannelPairStart(on) => return built_on_heap(|| self.pair_start(actor, &on.channel, applied)).await,
            Command::ChannelPairFinish(on) => return built_on_heap(|| self.pair_finish(&on.channel, applied)).await,
            Command::ChannelPairCancel(on) => return built_on_heap(|| self.pair_cancel(&on.channel, applied)).await,
            // A reaction goes out now, once, as a send does, and what became
            // of it is recorded the same way: a call told again (after a
            // restart) is answered by that, never by the record having
            // taken it. One that did not go is the caller's error.
            Command::ChannelReact(_) => {
                return self.react_beside(id, actor, applied).await;
            }
            // A location request goes out now, once, as a reaction does,
            // and what became of it is recorded the same way.
            Command::ChannelLocationRequest(_) => {
                return self.locate_beside(id, actor, applied).await;
            }
            Command::AccountSignIn(start) => {
                return Ok(built_on_heap(|| self.start_oauth(actor, &start.account, start.redirect_port, applied)).await);
            }
            // A sign-in called off: what the hub kept for it goes, and its
            // device code is polled no more.
            Command::AccountCancelSignIn(on) => {
                let _ = self.keys.drop_secret(&crate::oauth::kept_under(&on.account));
                crate::oauth_capture::end(self, &crate::oauth_capture::Target::Account(on.account.clone()));
            }
            // The rarer ones below on the heap too (`future_sizes`).
            Command::ApiProviderTest(on) => {
                built_on_heap(|| self.test_api_provider(id, &on.name)).await;
            }
            // A key tried before it was kept: how it fared is kept too, and
            // what the provider lists is offered.
            // A key not to be tried is not sent anywhere: its models are
            // asked for when the member asks.
            Command::ApiProviderAdd(add) if add.verify => {
                let name = add.name.trim().to_owned();
                let missing = self.lock(&self.verified).remove(&name).unwrap_or_default();
                built_on_heap(|| self.tested(id, &name, Ok(missing))).await;
                let id = id.to_owned();
                self.later(move |me| async move { me.discover_api_models(&id, &name).await });
            }
            Command::ApiProviderUpdate(update) if update.verify && update.credential.is_some() => {
                let name = update.name.trim().to_owned();
                let missing = self.lock(&self.verified).remove(&name).unwrap_or_default();
                built_on_heap(|| self.tested(id, &name, Ok(missing))).await;
                let id = id.to_owned();
                self.later(move |me| async move { me.discover_api_models(&id, &name).await });
            }
            Command::AccountDiscoverModels(on) => {
                built_on_heap(|| self.discover_models(id, &on.account)).await;
            }
            // A harness added or upgraded: the subscriptions are asked what
            // they offer now.
            Command::HarnessAdd(_) | Command::HarnessSetVersion(_) => {
                if let Some(feed) = self.feed.get() {
                    feed.discover_models(None);
                }
            }
            // A harness's own sign-in or its CLI on a machine, or a View's
            // sign-in let go: done now that the record took it, on the
            // machine or in what the hub keeps sealed. On the heap: this
            // frame is on every command's path.
            Command::HarnessSignIn(_) | Command::HarnessUpdate(_) | Command::SidebarPageAuthDisconnect(_) => {
                built_on_heap(|| crate::sign_in_tools::finish(self, actor, &command)).await?;
            }
            // A reviewer link revoked takes the devices it paired: their
            // open lines end now (`beside_again`), not when they next dial.
            Command::NodePair(_) | Command::NodeRename(_) | Command::NodeRevoke(_) | Command::DevicePair(_) | Command::DeviceRename(_) | Command::DeviceRevoke(_) | Command::TokenRevoke(_) | Command::UsageSetSettings(_) => {
                built_on_heap(|| self.beside_again(id, &command, &applied)).await?;
            }
            // A job the record took goes to its thread's node now; a stop
            // of one that runs is told to that node.
            Command::JobStart(_) => {
                if let pill_proto::Output::Created { row } = &applied.output {
                    if let (Some(jobs), Ok(job)) = (self.files.get().and_then(|f| f.jobs()).cloned(), pill_proto::JobId::parse(&row.id)) {
                        // On the heap: a job's start is the largest future
                        // here (~9.5 KiB unboxed, `future_sizes`).
                        built_on_heap(|| jobs.start(job)).await;
                    }
                }
            }
            // A job not started yet taken out of the queue is stopped by
            // the record (`queue_cancel`): as a stop, its wait for a
            // sandbox slot is let go and those waiting on its end wake.
            // Noted before this is answered: no rollback has it queued again.
            Command::QueueCancel(pill_proto::command::OnQueued { who: pill_proto::Runner::Job { job } })
                if applied.events.iter().any(|event| event.kind == pill_proto::EventKind::JobEnded && event.row == pill_proto::RowRef::new(pill_proto::RowKind::Job, job.as_str())) =>
            {
                if let Some(jobs) = self.files.get().and_then(|f| f.jobs()) {
                    jobs.stop(job);
                    jobs.notify_ended(job);
                    built_on_heap(|| jobs.stopped_unstarted(job)).await;
                }
            }
            // A sandbox job waiting for a slot said to run next: first in
            // the hub's scheduler's line (`queue_run_next`).
            Command::QueueRunNext(pill_proto::command::OnQueued { who: pill_proto::Runner::Job { job } })
                if applied.events.iter().any(|event| event.kind == pill_proto::EventKind::QueueRunNext && event.row.kind == pill_proto::RowKind::Job) =>
            {
                // No hub task holds it (not yet started here, or already
                // gone): the record took it; logged, nothing moved.
                if let Some(jobs) = self.files.get().and_then(|f| f.jobs()) {
                    if !jobs.run_next(job) {
                        eprintln!("pill-hub: queue.run_next of job {job}: no sandbox job of it waits on this hub; nothing moved");
                    }
                }
            }
            Command::JobStop(on) if matches!(applied.output, pill_proto::Output::Done) => {
                if let Some(jobs) = self.files.get().and_then(|f| f.jobs()) {
                    jobs.stop(&on.job);
                    // One still queued is ended by the stop itself: those
                    // waiting on it wake now (`op_wait`), and it is noted,
                    // as above.
                    if applied.events.iter().any(|event| event.kind == pill_proto::EventKind::JobEnded) {
                        jobs.notify_ended(&on.job);
                        built_on_heap(|| jobs.stopped_unstarted(&on.job)).await;
                    }
                }
            }
            _ => {}
        }
        Ok(applied)
    }

    /// A message on a channel, or the Assistant's reply once, sent now that
    /// the record took it. On the heap: `beside` is on every command's path,
    /// and on the stack twice through a yes the hub finishes.
    fn send_beside<'a>(&'a self, id: &'a str, actor: &'a Actor, command: &'a Command, applied: Applied) -> OnHeap<'a, Result<Applied, Rejected>> {
        Box::pin(self.send_beside_unboxed(id, actor, command, applied))
    }

    /// Call only through `send_beside`.
    async fn send_beside_unboxed(&self, id: &str, actor: &Actor, command: &Command, applied: Applied) -> Result<Applied, Rejected> {
        if let pill_proto::Output::ChannelSent { channel, to, contact, style, voice, messages, reply_to, choices, .. } = &applied.output {
            let files = match command {
                Command::ChannelSend(send) => send.attachments.clone(),
                _ => Vec::new(),
            };
            let going = Going::new(&self.sending, id);
            // What each message that goes out says, beside its id.
            let mut previews = Vec::new();
            // On the heap: a delivery's future is large, and
            // `beside` is on every command's path (`future_sizes`).
            // The In-app channel is the hub's own: nothing leaves it.
            let in_app = crate::in_app::is_channel(&self.record, channel).await;
            // On a line, the cards a send names go as native app cards or as
            // their links (PC-4, `crate::cards::channel`), on a hub with
            // cards on; with them off a card is refused there, as a file it
            // is not (`deliver_with_files`). The In-app chat draws them by
            // their ids.
            let on_a_line = !in_app && crate::cards::card_among(&files).is_some() && self.cards_enabled();
            let (cards, files) = if on_a_line { crate::cards::channel::split_cards(&files) } else { (Vec::new(), files) };
            // Words that say a card's approval link go to the owner's own
            // chat on an external line, or nowhere (`approve_link`).
            let approves = messages.iter().any(|text| crate::cards::approve_link::said_in(text));
            let sent = if approves {
                let to_contact = in_app || contact.is_some() || !matches!(command, Command::ChannelSend(_));
                built_on_heap(|| self.deliver_approve_link(id, channel, to, to_contact, style, messages, reply_to.clone(), choices, &mut previews)).await
            } else if in_app {
                built_on_heap(|| self.deliver_in_app(id, actor, channel, messages, &files, &mut previews)).await
            } else if !cards.is_empty() {
                let send = CardsSend { id, actor, channel, to, contact: contact.as_ref(), style, voice: voice.clone(), messages, files: &files, cards: &cards, reply_to: reply_to.clone(), choices };
                built_on_heap(|| self.deliver_with_cards(send, &mut previews)).await
            } else if files.is_empty() {
                built_on_heap(|| self.deliver(id, channel, to, style, voice.clone(), messages, reply_to.clone(), choices, Vec::new(), &mut previews)).await
            } else {
                built_on_heap(|| self.deliver_with_files(id, actor, channel, to, contact.is_some(), style, voice.clone(), messages, &files, reply_to.clone(), choices, &mut previews)).await
            };
            let said = self.said_how_it_went(id, actor, channel, Some(to), &sent, &previews).await;
            drop(going);
            let ids = match sent {
                Ok(ids) => ids,
                Err(failed) => {
                    if let Err(err) = said {
                        eprintln!("pill-hub: a failed send on {channel} was not recorded: {err}");
                    }
                    return Err(Rejected::Conflict { reason: failed.told(channel) });
                }
            };
            if let Err(err) = said {
                eprintln!("pill-hub: a send on {channel} went out and was not recorded as sent: {err}");
            }
            // What went out, by the provider's ids: what the
            // sender names to edit or take it back.
            let mut applied = applied;
            if let pill_proto::Output::ChannelSent { message_ids, .. } = &mut applied.output {
                *message_ids = ids.into_iter().filter(|id| !id.trim().is_empty()).collect();
            }
            return Ok(applied);
        }
        Ok(applied)
    }

    /// An edit, or a message taken back, sent now that the record took it.
    /// On the heap, as `send_beside` is.
    fn change_beside<'a>(&'a self, id: &'a str, actor: &'a Actor, applied: Applied) -> OnHeap<'a, Result<Applied, Rejected>> {
        Box::pin(self.change_beside_unboxed(id, actor, applied))
    }

    /// Call only through `change_beside`.
    async fn change_beside_unboxed(&self, id: &str, actor: &Actor, applied: Applied) -> Result<Applied, Rejected> {
        let (channel, to, message_id, change) = match applied.output.clone() {
            pill_proto::Output::ChannelEdited { channel, to, message_id, text, choices } => (channel, to, message_id, Some((text, choices))),
            pill_proto::Output::ChannelUnsent { channel, to, message_id } => (channel, to, message_id, None),
            _ => return Ok(applied),
        };
        let (channel, to, message_id, change) = (&channel, &to, &message_id, change.as_ref().map(|(text, choices)| (text, choices)));
        let what = if change.is_some() { "edit" } else { "unsend" };
        let going = Going::new(&self.sending, id);
        let unsent = |why: String| Unsent { sent: 0, unsent: vec![format!("({what} {message_id})")], why, uncertain: false, ..Unsent::default() };
        let in_app = crate::in_app::is_channel(&self.record, channel).await;
        let sent: Result<Vec<String>, Unsent> = match self.channels.get() {
            // The In-app channel's change is the record's alone.
            _ if in_app => Ok(vec![String::new()]),
            None => Err(unsent("this hub runs no channels".into())),
            Some(host) => match crate::channels::target_of(to) {
                None => Err(unsent(format!("{} is not a kind of address a plugin uses", to.kind))),
                Some(target) => {
                    // One recipient at a time, as their sends go.
                    let key = (channel.to_owned(), to.address.clone());
                    let one = self.lock(&self.recipients).entry(key.clone()).or_default().clone();
                    let turn = one.lock().await;
                    let conversation = crate::channels::conversation_to(to);
                    let done = match change {
                        Some((text, choices)) => {
                            let edit = pill_plugin::protocol::Edit { to: target, conversation, id: message_id.clone(), text: text.clone(), buttons: crate::channels::buttons_of(choices) };
                            host.edit(channel, edit).await
                        }
                        None => host.delete(channel, pill_plugin::protocol::Delete { to: target, conversation, id: message_id.clone() }).await,
                    };
                    drop(turn);
                    let mut recipients = self.lock(&self.recipients);
                    if Arc::strong_count(&one) == 2 {
                        recipients.remove(&key);
                    }
                    drop(recipients);
                    done.map(|()| vec![String::new()]).map_err(|err| unsent(err.message))
                }
            },
        };
        let said = self.said_how_it_went(id, actor, channel, None, &sent, &[]).await;
        drop(going);
        if let Err(err) = said {
            eprintln!("pill-hub: an {what} on {channel} was not recorded: {err}");
        }
        if let Err(failed) = sent {
            let did = if change.is_some() { "the edit did not go" } else { "the message was not taken back" };
            return Err(Rejected::Conflict { reason: format!("{did} on {channel}: {}", failed.why) });
        }
        Ok(applied)
    }

    /// A reaction sent now that the record took it. On the heap, as
    /// `send_beside` is.
    fn react_beside<'a>(&'a self, id: &'a str, actor: &'a Actor, applied: Applied) -> OnHeap<'a, Result<Applied, Rejected>> {
        Box::pin(self.react_beside_unboxed(id, actor, applied))
    }

    /// Call only through `react_beside`.
    async fn react_beside_unboxed(&self, id: &str, actor: &Actor, applied: Applied) -> Result<Applied, Rejected> {
        if let pill_proto::Output::ChannelReacted { channel, to, message_id, emoji, .. } = &applied.output {
            let going = Going::new(&self.sending, id);
            let unsent = |why: String| Unsent { sent: 0, unsent: vec![format!("(reaction {emoji})")], why, uncertain: false, ..Unsent::default() };
            let in_app = crate::in_app::is_channel(&self.record, channel).await;
            let sent: Result<Vec<String>, Unsent> = match self.channels.get() {
                // The In-app channel's tapback is the record's alone.
                _ if in_app => Ok(vec![String::new()]),
                None => Err(unsent("this hub runs no channels".into())),
                Some(host) => {
                    let transport = self.book.get().and_then(|book| book.transport_to(channel, to));
                    crate::channels::react(host, channel, to, message_id, emoji, transport).await.map(|()| vec![String::new()]).map_err(unsent)
                }
            };
            let said = self.said_how_it_went(id, actor, channel, None, &sent, &[]).await;
            drop(going);
            if let Err(err) = said {
                eprintln!("pill-hub: a reaction on {channel} was not recorded: {err}");
            }
            if let Err(failed) = sent {
                return Err(Rejected::Conflict { reason: format!("the reaction did not go on {channel}: {}", failed.why) });
            }
        }
        Ok(applied)
    }

    /// A location request sent now that the record took it. On the heap, as
    /// `send_beside` is.
    fn locate_beside<'a>(&'a self, id: &'a str, actor: &'a Actor, applied: Applied) -> OnHeap<'a, Result<Applied, Rejected>> {
        Box::pin(self.locate_beside_unboxed(id, actor, applied))
    }

    /// Call only through `locate_beside`.
    async fn locate_beside_unboxed(&self, id: &str, actor: &Actor, applied: Applied) -> Result<Applied, Rejected> {
        if let pill_proto::Output::ChannelLocationRequested { channel, to, .. } = &applied.output {
            let going = Going::new(&self.sending, id);
            let unsent = |why: String| Unsent { sent: 0, unsent: vec!["(location request)".to_owned()], why, uncertain: false, ..Unsent::default() };
            let sent: Result<Vec<String>, Unsent> = match self.channels.get() {
                None => Err(unsent("this hub runs no channels".into())),
                Some(host) => crate::channels::request_location(host, channel, to).await.map(|requested| vec![requested.id.unwrap_or_default()]).map_err(unsent),
            };
            let said = self.said_how_it_went(id, actor, channel, None, &sent, &[]).await;
            drop(going);
            if let Err(err) = said {
                eprintln!("pill-hub: a location request on {channel} was not recorded: {err}");
            }
            if let Err(failed) = sent {
                return Err(Rejected::Conflict { reason: format!("the location request did not go on {channel}: {}", failed.why) });
            }
        }
        Ok(applied)
    }

    /// What `beside` does for a command the record took that is the same
    /// done twice back to back: done with the first answer, and again for
    /// a command the record took before the hub could do it (a yes the hub
    /// was stopped in the middle of, told again under the same id:
    /// `finish_held`), when the record answers with its first result and
    /// `apply_now` does none of it. Only back to back: with another change
    /// between the two, doing it again undoes that change (a usage price
    /// or plan set over it, one deleted that was made since, a plan id
    /// reused), so it is done again only for a yes not yet used, never for
    /// one the record will not use. Nothing here mints, sends or starts
    /// what a second time would do twice: a job, a message, a sign-in are
    /// not among it. `id` is the command's own, so what it tells the
    /// record (how a key fared, what a provider lists) is told once
    /// however often it is done.
    async fn beside_again(&self, id: &str, command: &Command, applied: &Applied) -> Result<(), Rejected> {
        match command {
            // A key tried again tells the record how it fares now, under
            // the same id as the first try.
            Command::ApiProviderTest(on) => {
                self.test_api_provider(id, &on.name).await;
            }
            Command::AccountDiscoverModels(on) => {
                self.discover_models(id, &on.account).await;
            }
            // A sign-in called off: its flow, if it is still kept, goes;
            // never one a sign-in started since is waiting on.
            Command::AccountCancelSignIn(on) => {
                let name = on.account.clone();
                let row = self.record.read(move |store| store.find::<SignIn>(&name)).await.map_err(failed)?;
                if row.is_none_or(|row| row.state != SignInState::Waiting) {
                    let _ = self.keys.drop_secret(&crate::oauth::kept_under(&on.account));
                    crate::oauth_capture::end(self, &crate::oauth_capture::Target::Account(on.account.clone()));
                }
            }
            Command::HarnessAdd(_) | Command::HarnessSetVersion(_) => {
                if let Some(feed) = self.feed.get() {
                    feed.discover_models(None);
                }
            }
            Command::WorkspaceSetReleaseChannel(_) if matches!(applied.output, pill_proto::Output::Done) => {
                if let Some(fleet) = self.places.fleet.get().cloned() {
                    tokio::spawn(async move { fleet.channel_switched().await });
                }
            }
            Command::FleetUpdateCancel(_) | Command::WorkspaceSetAutoUpdate(_) if matches!(applied.output, pill_proto::Output::Done) => {
                if let Some(fleet) = self.places.fleet.get() {
                    fleet.wake();
                }
            }
            // An account removed is not looked at again: its row is gone,
            // so what it named is no longer known, and a secret is never
            // dropped by a guess at its name (it may be the member's own).
            // Its own secret goes with the first answer (`let_go_of`).
            Command::AccountRemove(_) | Command::ApiProviderRemove(_) => {}
            Command::NodePair(_) | Command::NodeRename(_) | Command::DevicePair(_) | Command::DeviceRename(_) => {
                let _ = crate::mirror(&self.record, &self.keys).await;
            }
            Command::NodeRevoke(on) => {
                // This machine's own node revoked: `/healthz` says no node
                // runs under the hub here, so the desktop app stops offering
                // pages this machine's host proof (Ruling 44). Should the
                // read fail, it fails closed: the flag is cleared as if it
                // were, until the next start.
                let ours = match self.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await {
                    Ok(ws) => ws.and_then(|ws| ws.local_node).as_ref() == Some(&on.node),
                    Err(_) => true,
                };
                if ours {
                    self.places.local_node_on.store(false, std::sync::atomic::Ordering::Release);
                }
                let _ = crate::mirror(&self.record, &self.keys).await;
                // Its line, and the tokens of the threads it ran.
                self.outbox.drop_node(&on.node, pill_proto::wire::NODE_REMOVED);
                if let Some(nodes) = self.places.nodes.get() {
                    nodes.forget_seen(&on.node);
                }
                for (thread, _) in self.transcripts.threads_on(&on.node) {
                    let _ = self.tokens.forget(&thread);
                }
                let _ = self.runner.send(Msg::NodeDown { node: on.node.clone(), at: self.clock.now() });
            }
            // A reviewer link an owner revoked takes the devices it paired
            // with it: their open lines end now, as a revoked device's do.
            Command::TokenRevoke(_) if applied.events.iter().any(|e| e.kind == pill_proto::EventKind::DeviceRevoked) => {
                let _ = crate::mirror(&self.record, &self.keys).await;
                for event in applied.events.iter().filter(|e| e.kind == pill_proto::EventKind::DeviceRevoked) {
                    if let Ok(device) = pill_proto::DeviceId::parse(&event.row.id) {
                        self.lines.cut(&device, "this device's access was revoked");
                    }
                }
                self.streams.clear();
                self.downloads.clear();
                // And the screens watched by VNC, with their tickets.
                self.screens_vnc.clear();
            }
            Command::DeviceRevoke(on) => {
                // Should the read fail, the device is still let in by
                // nobody: a token is checked against its device's row in
                // the record before it is let in (`paired_device`).
                let _ = crate::mirror(&self.record, &self.keys).await;
                // Its open lines end now, with the reason, not when they
                // next dial.
                self.lines.cut(&on.device, "this device's access was revoked");
                // A ticket is no device's own, so every one goes, and the
                // files being read with one now stop.
                self.streams.clear();
                // So do the download links, and the downloads under way.
                self.downloads.clear();
                // And the screens watched by VNC, with their tickets.
                self.screens_vnc.clear();
            }
            // The usage settings are the usage store's: changed now that the
            // record took the change, through the same path as the screen.
            // Each change sets what it names (a plan without an id is the
            // one of its name), so made twice in a row it is made once; not
            // with another change between (`beside_again`).
            Command::UsageSetSettings(set) if matches!(applied.output, pill_proto::Output::Done) => {
                let (usage, change) = (self.usage.clone(), set.change.clone());
                let changed = tokio::task::spawn_blocking(move || usage.settings(Some(&change))).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
                if let Err(why) = changed {
                    return Err(Rejected::invalid(why));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The hub's half of a command the record had taken already, done
    /// again: what `places.after` and `beside` do that is the same done
    /// twice. For a yes the record took as the hub stopped, before the hub
    /// did its half (`finish_held`).
    async fn hub_half_again(&self, id: &str, command: &Command, applied: &Applied) -> Result<(), Rejected> {
        // Only what the record did: never for what it only asked about.
        if matches!(applied.output, pill_proto::Output::Raised { .. }) {
            return Ok(());
        }
        self.places.after_again(command, applied);
        self.beside_again(id, command, applied).await
    }

    /// The member answered asks: each change of a setting a thread asked
    /// for that needs the hub besides the record (`pill_proto::hub_finishes`)
    /// and that he said yes to is done now, sent again as him through this
    /// same way in under an id made from the ask, so it is done once however
    /// often the answer is told. Every such part is finished, one refused
    /// or not: what each gives back (a one-time token, a link) goes to him,
    /// in his answer (one part's as it is, several in `several`, with why
    /// any was refused), and never to the thread. Each answer is marked
    /// used once its part is done.
    ///
    /// A Hive thread's answer finishes only the jobs asked of Hive that it
    /// said yes to (`finish_hive_one`). The owner's own assistant thread
    /// answering for him (the record lets only it answer as the member:
    /// `ask::owners_assistant_member`) is finished as the member its answer
    /// names (`by`), save what the member answers alone
    /// (`member_answers_alone`): what mints a one-time secret, never done
    /// for a thread (no token or link ever reaches one), and a change to
    /// the skills and MCP servers the hub keeps, which the record already
    /// refuses an assistant's answer to (F1: refused here again).
    ///
    /// On the heap, as `apply_now` is: it awaits `apply` again.
    /// Whether a thread's integration command is held to the catalog's
    /// levels before the record reads it ([`crate::integrations::check_member_command`]):
    /// a change the record asks the member about, and an access request's
    /// answer from the owner's own assistant thread alone.
    async fn thread_checks_integration(&self, envelope: &Envelope) -> bool {
        let Actor::Thread { thread } = &envelope.actor else { return false };
        match &envelope.command {
            // A connection's default machine moved too: one of a system the
            // integration does not run on is refused at the thread's call,
            // never asked of the member for a yes that would be refused.
            Command::IntegrationConnect(_) | Command::IntegrationUpdate(_) | Command::IntegrationProfileAdd(_) | Command::IntegrationProfileUpdate(_) | Command::IntegrationSetAccess(_) => true,
            // Only once the record would let it through: the owner's own
            // assistant thread, and a request it sees (its place and its
            // thread). One it does not see is left to the record, which
            // says it is not there, never a level it holds.
            Command::IntegrationResolveAccessRequest(resolve) => {
                let (thread, request) = (thread.clone(), resolve.request.clone());
                self.record
                    .read(move |store| {
                        if store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).as_ref() != Some(&thread) {
                            return Ok(false);
                        }
                        let (Some(row), Some(asked)) = (store.find::<pill_proto::Thread>(thread.as_str())?, store.find::<pill_proto::IntegrationAccessRequestRow>(request.as_str())?) else { return Ok(false) };
                        let sight = crate::reads::sight_of(store, row)?;
                        let place = match &asked.place {
                            pill_proto::IntegrationPlace::Home => sight.sees_unowned(),
                            pill_proto::IntegrationPlace::Project { project } => sight.sees_project(project),
                        };
                        Ok(place && sight.sees_thread_id(&asked.thread))
                    })
                    .await
                    .unwrap_or(false)
            }
            _ => false,
        }
    }

    fn finish_approved<'a>(&'a self, actor: &'a Actor, device: Option<&'a DeviceId>, command: &'a Command, applied: Applied) -> OnHeap<'a, Result<Applied, Rejected>> {
        Box::pin(self.finish_approved_unboxed(actor, device, command, applied))
    }

    /// Sweeps what is kept staged (a profile's secrets, provider keys) off
    /// the command's lane, each only while one is kept. Coalesced: one
    /// sweep at a time, and a burst asked for while it runs is one more
    /// after it, never one whole read of the asks each.
    fn sweep_staged_later(&self) {
        self.staged_sweep.again.store(true, std::sync::atomic::Ordering::SeqCst);
        if self.staged_sweep.running.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let Some(me) = self.me.get().and_then(std::sync::Weak::upgrade) else {
            self.staged_sweep.running.store(false, std::sync::atomic::Ordering::SeqCst);
            return;
        };
        tokio::spawn(async move {
            loop {
                me.staged_sweep.again.store(false, std::sync::atomic::Ordering::SeqCst);
                let kept = Staged::kept(&me.keys);
                if kept.setup {
                    Box::pin(crate::integrations::drop_ended_staged_secrets(&me)).await;
                }
                if kept.key {
                    Box::pin(me.sweep_key_staging()).await;
                }
                me.staged_sweep.running.store(false, std::sync::atomic::Ordering::SeqCst);
                // Asked for again while it ran, and no other sweep took it
                // up since: once more.
                if !me.staged_sweep.again.load(std::sync::atomic::Ordering::SeqCst) || me.staged_sweep.running.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
            }
        });
    }

    /// After `ask` was withdrawn, taken back or rewritten: what was staged
    /// for it, a profile's secret (with `setup`) or a provider key, swept
    /// now, only while the key store keeps one and that ask stages one
    /// ([`Staged`]); that one ask looked up by its key, on the fast
    /// readers. Any other ask reads nothing more. On the heap, as `beside`
    /// awaits it (`future_sizes`).
    async fn sweep_staged_for(&self, ask: &pill_proto::AskId, setup: bool) {
        let kept = Staged::kept(&self.keys);
        let wanted = Staged { setup: setup && kept.setup, key: kept.key };
        if !wanted.any() {
            return;
        }
        let id = ask.clone();
        let of = self.record.read_fast(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.ok().flatten();
        let staged = of.as_ref().map(Staged::of).unwrap_or_default();
        if wanted.setup && staged.setup {
            Box::pin(crate::integrations::drop_ended_staged_secrets(self)).await;
        }
        // That ask alone, by its key: never every ask (TP-3 Review 2 P2-B).
        if wanted.key && staged.key {
            Box::pin(self.sweep_key_staging_of(vec![ask.clone()])).await;
        }
    }

    /// Call only through `finish_approved`, which keeps this future on the heap.
    async fn finish_approved_unboxed(&self, actor: &Actor, device: Option<&DeviceId>, command: &Command, mut applied: Applied) -> Result<Applied, Rejected> {
        let approver = match actor {
            Actor::Member { member } => Approver::Member(member.clone()),
            Actor::Thread { thread } => Approver::Hive(thread.clone()),
            _ => return Ok(applied),
        };
        let thread = actor.thread().cloned();
        let Some(asks) = answered_asks(command) else { return Ok(applied) };
        // The workspace and each ask by its key alone: every answer comes
        // here, and never waits behind the shared queue's long reads (but a
        // batch past `FAST_ANSWER_BATCH_MOST`, `read_asks`).
        let read = self.read_asks(asks.len(), move |store| {
            let assistant = match &thread {
                Some(thread) => store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).as_ref() == Some(thread),
                None => false,
            };
            let mut out = Vec::new();
            for ask in &asks {
                if let Some(row) = store.find::<pill_proto::Ask>(ask.as_str())? {
                    out.push(row);
                }
            }
            Ok((out, assistant))
        });
        let (asks, assistant) = read.await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        // The asks answered that stage a provider key ([`Staged::of`], the
        // one rule for whose answer sweeps), told from the rows just read:
        // only these are swept once they are finished.
        let staging: Vec<pill_proto::AskId> = asks.iter().filter(|ask| Staged::of(ask).key).map(|ask| ask.id.clone()).collect();
        let mut outputs = Vec::new();
        let mut refused = Vec::new();
        for ask in &asks {
            for part in approved_parts(ask) {
                // Each finished on the heap: a setting's command and its rows
                // stay out of this future (`future_sizes`).
                let finished = match &approver {
                    Approver::Member(member) => Box::pin(self.finish_one(member, device, &ask.id, &part, true)).await,
                    Approver::Hive(hive) if hive_approved_job(ask, &part) => Box::pin(self.finish_hive_one(hive, &ask.id, &part, true)).await,
                    // The owner's assistant's answer, finished as the member
                    // its yes names (`assistant_finishes_as`). Why an
                    // account's, a decisions provider's or a sandbox
                    // provider's key setup (or a sandbox plugin), or a
                    // profile's secrets cleared, was refused may name what
                    // the asking thread, the assistant and every open
                    // thread listing the Inbox's notices never see (a
                    // sealed account, a channel, a hidden profile): the
                    // member's notice and the assistant are told only that
                    // it was refused (`refused_notice`); he reads why by
                    // trying it again from Settings.
                    Approver::Hive(_) if assistant => {
                        let Some(by) = assistant_finishes_as(ask, &part) else { continue };
                        match Box::pin(self.finish_one(&by, None, &ask.id, &part, true)).await {
                            Err(why) if setting_of(ask, &part).is_some_and(|inner| refusal_told_member_alone(&inner)) => {
                                let setting = setting_of(ask, &part).map(|inner| inner.name()).unwrap_or("a setting");
                                Box::pin(self.tell(&ask.id, &part, &refused_notice(true, setting, false, why))).await;
                                Err(assistant_told_refused(ask, &part))
                            }
                            finished => finished,
                        }
                    }
                    Approver::Hive(_) => continue,
                };
                match finished {
                    Ok(Some(output)) => outputs.push(output),
                    Ok(None) => {}
                    Err(why) => refused.push(why),
                }
            }
        }
        // What the asks answered stage, read from them as already read: an
        // ask that stages nothing (nearly every one) sweeps nothing, and
        // reads no other ask.
        let staged = asks.iter().map(Staged::of).fold(Staged::default(), Staged::or);
        // A profile's secret staged for an ask that has ended (a no, a yes
        // done or refused) is dropped now.
        if staged.setup {
            Box::pin(crate::integrations::drop_ended_staged_secrets(self)).await;
        }
        // A thread is never handed a one-time token or link, whatever was
        // finished for its answer.
        if actor.thread().is_some() {
            outputs.retain(|output| !withheld_from_threads(output));
        }
        // A provider key staged for an ask now done with (said no to,
        // finished, refused) is let go (TP-3 Review 1 P1-1): read again by
        // their keys alone, and only when an ask answered stages one, so an
        // answer never waits behind a scan of every ask (Review 2 P2-B).
        if !staging.is_empty() {
            Box::pin(self.sweep_key_staging_of(staging)).await;
        }
        match (outputs.len(), refused.is_empty()) {
            (0, true) => {}
            (0, false) => return Err(Rejected::Conflict { reason: refused.join("; ") }),
            (1, true) => applied.output = outputs.pop().expect("one"),
            _ => applied.output = pill_proto::Output::Several { outputs, refused },
        }
        Ok(applied)
    }

    /// Finishes one approved part, as `member`, once: under the part's own
    /// lock, read again, so two answers told at once never both do it.
    /// `deliver` is false when nobody waits for what it gives (the hub
    /// finishing a yes it was stopped in the middle of): what is minted
    /// once is then not minted, and the member is told. What it gives him,
    /// when anything; why not, when it was refused.
    ///
    /// `device`: the one he answered from, where his own answer is finished
    /// as it is told. His setting is then applied as sent from it, so a
    /// device let in by a pairing link it made says so
    /// (`Device::paired_by`). None for the local key's answer, his
    /// assistant's, and one finished as the hub starts.
    async fn finish_one(&self, member: &pill_proto::MemberId, device: Option<&DeviceId>, ask: &pill_proto::AskId, part: &str, deliver: bool) -> Result<Option<pill_proto::Output>, String> {
        let key = format!("{ask}:{part}");
        let one = self.lock(&self.finishing).entry(key.clone()).or_default().clone();
        let held = one.lock().await;
        let finished = self.finish_held(member, device, ask, part, deliver).await;
        drop(held);
        let mut finishing = self.lock(&self.finishing);
        if finishing.get(&key).is_some_and(|lock| Arc::strong_count(lock) <= 2) {
            finishing.remove(&key);
        }
        finished
    }

    /// A yes to one part of an ask, finished as `member`: the hub's share of
    /// it before its setting is applied again as him, the setting applied,
    /// and what follows from that. Each half on the heap, so only pointers
    /// stay on the stack while `apply` runs again (wiki
    /// `engineering/hub-debug-stack-headroom`).
    ///
    /// A sandbox provider's job ceilings are set only on the workspace they
    /// were weighed on (`before_finishing_unboxed`): moved on meanwhile, the
    /// record changes nothing and the yes is weighed again, so an unrelated
    /// change only delays it and one of the ceilings stops it.
    async fn finish_held(&self, member: &pill_proto::MemberId, device: Option<&DeviceId>, ask: &pill_proto::AskId, part: &str, deliver: bool) -> Result<Option<pill_proto::Output>, String> {
        let mut tries = 1;
        loop {
            let Some((envelope, after)) = self.before_finishing(member, device, ask, part, deliver).await? else { return Ok(None) };
            let weighed_on = !envelope.expect.is_empty();
            let applied = self.apply_on_heap(envelope).await;
            if weighed_on && tries < SIZING_TRIES && matches!(applied, Err(Rejected::Expect { .. })) {
                tries += 1;
                continue;
            }
            return self.after_finishing(ask, part, deliver, *after, applied).await;
        }
    }

    /// `before_finishing_unboxed`, on the heap.
    fn before_finishing<'a>(&'a self, member: &'a pill_proto::MemberId, device: Option<&'a DeviceId>, ask: &'a pill_proto::AskId, part: &'a str, deliver: bool) -> OnHeap<'a, Result<ToFinish, String>> {
        Box::pin(self.before_finishing_unboxed(member, device, ask, part, deliver))
    }

    /// What `finish_held` checks and does before the setting is applied
    /// again as the member: the envelope to apply and what to do with its
    /// answer, or none where the yes was finished here (`Ok(None)`, or why
    /// not). Call only through `before_finishing`.
    async fn before_finishing_unboxed(&self, member: &pill_proto::MemberId, device: Option<&DeviceId>, ask: &pill_proto::AskId, part: &str, deliver: bool) -> Result<ToFinish, String> {
        let id = format!("setting-approved:{ask}:{part}");
        let (of, look) = (ask.clone(), id.clone());
        // Each by its key alone, on the point look-ups' readers.
        let sized = part.to_owned();
        let (row, recorded, asker_gone, sizing) = self
            .record
            .read_fast(move |store| {
                let row = store.find::<pill_proto::Ask>(of.as_str())?;
                let gone = match row.as_ref().and_then(|row| row.thread.as_ref()) {
                    Some(thread) => store.find::<pill_proto::Thread>(thread.as_str())?.is_none(),
                    None => false,
                };
                let recorded = store.recorded(&look)?;
                // A change of a sandbox provider's job ceilings not done yet:
                // whether they moved since it was asked, and the workspace's
                // revision that was read on. One done already is not weighed:
                // its own change would read as one since.
                let sets = row.as_ref().and_then(|row| setting_of(row, &sized)).is_some_and(|inner| matches!(inner, Command::SandboxProviderUpdate(a) if a.sets_linux_sizing()));
                let sizing = match row.as_ref().and_then(|row| row.parts.iter().find(|p| p.id == sized)) {
                    Some(asked) if sets && !recorded => store.find::<Workspace>(WORKSPACE_KEY)?.map(|ws| (pill_record::sandbox_sizing_moved(&ws, &asked.spec), ws.rev)),
                    _ => None,
                };
                Ok((row, recorded, gone, sizing))
            })
            .await
            .map_err(|err| err.to_string())?;
        // Finished meanwhile, by another answer told at once.
        let Some(row) = row else { return Ok(None) };
        let Some(inner) = approved_parts(&row).into_iter().any(|p| p == part).then(|| setting_of(&row, part)).flatten() else { return Ok(None) };
        let (inner, unkept) = with_kept_secret(&row, inner);
        let name = inner.name();
        // Why an account's, a decisions provider's or a sandbox provider's
        // key setup (or a sandbox plugin), or a profile's secrets cleared
        // (`IntegrationProfileSecretClear`), was refused may name what the
        // asking thread never sees (a sealed account, a channel, a
        // provider's other account, a profile hidden from it): the thread is
        // told only that it was refused (`answer_used_lines`), and so are
        // the owner's assistant and the Inbox's notice (`refused_notice`).
        // Only the member's own call, answered directly, is told why.
        let alone = refusal_told_member_alone(&inner);
        // A sandbox provider's job ceilings moved since they were asked
        // about (another ask's yes, given in the same step or on another
        // device, or a change in Settings, the hub stopped in between): the
        // record weighed the yes as he gave it, before that. Not done, and
        // the yes spent. A notice is the workspace's to read, so neither it
        // nor the thread is told the provider's name.
        if let Some((true, _)) = sizing {
            let when = if deliver { "" } else { " after the hub restarted" };
            let text = format!("Your yes in {} was not done{when}: the provider was changed or removed after this was asked. The thread will propose it again if it still applies.", plain_setting(name));
            if !deliver {
                self.tell(ask, part, &text).await;
            }
            self.mark_yes_used(ask, part, name, SIZING_MOVED).await;
            return Err(text);
        }
        // A profile's secret staged for this ask: dropped once its yes is
        // done or refused, whichever way (`staged_for`).
        let staged = match &inner {
            Command::IntegrationProfileSecretSet(set) if staged_for(&row, &set.secret_ref) => Some(set.secret_ref.clone()),
            _ => None,
        };
        // Turning the hub off is never done again as it starts: that would
        // stop it each time it came back. Taken by the record, it was done
        // (the hub stopped before its yes was marked used), so it is used
        // as changed and the thread that asked is told nothing; not taken,
        // the member and the thread are told it was not done.
        if !deliver && matches!(inner, Command::WorkspaceTurnOffHub(_)) {
            if recorded {
                self.mark_yes_used(ask, part, name, "changed").await;
            } else {
                self.tell(ask, part, "Your yes to turning the hub off came as it stopped, and it was not turned off. Turn it off from Settings if you still mean to.").await;
                self.mark_yes_used(ask, part, name, "was not done: it came as the hub stopped").await;
            }
            return Ok(None);
        }
        // Minted once and never kept: made before the hub stopped, it was
        // given to nobody and cannot be given now; not made yet, there is
        // nobody to give it to. Either way the member is told, the lost one
        // is revoked, and nothing is quietly made again.
        if pill_proto::mints_once(&inner) && (recorded || !deliver) {
            let (made, why) = if let (true, Command::ChannelPairStart(on)) = (recorded, &inner) {
                // A line's claim started as the hub stopped: its link was
                // never shown, so the claim is stopped, never left waiting.
                let cancel = Command::ChannelPairCancel(on.clone());
                if let Err(err) = self.apply_on_heap(Envelope::new(format!("setting-lost:{ask}:{part}"), Actor::Member { member: member.clone() }, cancel)).await {
                    eprintln!("pill-hub: a line's claim started for {ask} and never shown was not stopped: {err}");
                }
                ("was started as the hub stopped, before its link could be shown; it was stopped", "was not done: it was started as the hub stopped, never shown, and stopped")
            } else if recorded {
                let again = self.apply_on_heap(Envelope::new(id.clone(), Actor::Member { member: member.clone() }, inner.clone())).await;
                if let Ok(pill_proto::Output::Enrollment { enrollment, .. }) = again.map(|done| done.output) {
                    let revoke = Command::TokenRevoke(pill_proto::command::OnEnrollment { enrollment });
                    if let Err(err) = self.apply_on_heap(Envelope::new(format!("setting-lost:{ask}:{part}"), Actor::Member { member: member.clone() }, revoke)).await {
                        eprintln!("pill-hub: a token made for {ask} and never given was not revoked: {err}");
                    }
                }
                ("was made as the hub stopped, before it could be shown; it was revoked", "was not done: it was made as the hub stopped, never shown, and revoked")
            } else {
                ("came as the hub stopped, and nothing was made", "was not done: it came as the hub stopped")
            };
            let what = match &inner {
                Command::NodeJoinToken(_) => "a join token",
                Command::DevicePairLink(_) => "a pairing link",
                Command::AgentNodeAttach(_) => "a server's attach token",
                Command::ChannelPairStart(_) => "a link to claim a line",
                _ => "a token",
            };
            // A server's attach is its thread's to ask for again; any other
            // token is made again from Settings.
            let again = match &inner {
                Command::AgentNodeAttach(_) => "Its thread can attach the server again.",
                _ => "Make a new one from Settings.",
            };
            let text = format!("Your yes to {what} {made}. {again}");
            self.tell(ask, part, &text).await;
            self.mark_yes_used(ask, part, name, why).await;
            return Err(text);
        }
        // A sign-in the hub runs gives its link to whoever waits for it,
        // once (`start_oauth`), and is never started again by
        // `beside_again`. Not taken yet as the hub starts, nobody would
        // see its link (and a device code would be polled for nobody);
        // taken by the record as the hub stopped, before the hub kept its
        // flow, no link was ever made. Either way it is never quietly
        // lost: the member is told to start it again. Taken with its flow
        // kept, it is under way, and only its yes is marked used.
        if let Command::AccountSignIn(start) = &inner {
            let unstarted = (!deliver && !recorded) || (recorded && self.flow(&start.account).is_none());
            if unstarted && self.hub_runs_sign_in(&start.account).await {
                let text = if recorded {
                    format!("Your yes to signing in {} was taken before the hub stopped, and its sign-in link is no longer active. Start the sign-in again from Settings.", start.account)
                } else {
                    format!("Your yes to signing in {} came as the hub stopped, and the sign-in was not started. Start it again from Settings.", start.account)
                };
                self.tell(ask, part, &text).await;
                self.mark_yes_used(ask, part, name, if recorded { "was not done: its sign-in link was lost as the hub stopped" } else { "was not done: it came as the hub stopped" }).await;
                return Err(text);
            }
        }
        // An owner's integration setup step is run on its machine for
        // whoever waits on it, never again unseen as the hub starts: it was
        // never written, so a yes that came as the hub stopped is told to
        // the member and spent, not quietly run (an install, a secret sent).
        if !deliver && pill_proto::hub_runs_integration_setup(&inner) {
            if let Some(staged) = &staged {
                let _ = self.keys.drop_secret(staged);
            }
            self.tell(ask, part, &format!("Your yes in {} came as the hub stopped, and it was not done. Ask the thread to call it again, or do it from Settings.", plain_setting(name))).await;
            self.mark_yes_used(ask, part, name, "was not done: it came as the hub stopped").await;
            return Ok(None);
        }
        // A profile's secret asked of the member and not given as a secret
        // (an answer in words, or none) is never sent: no name is guessed
        // in its place.
        if unkept {
            if let Some(staged) = &staged {
                let _ = self.keys.drop_secret(staged);
            }
            self.mark_yes_used(ask, part, name, "was not done: no secret was given for it").await;
            return Err("No secret was given for the profile, so nothing was sent to its machine: give it with the ask, or from Settings.".into());
        }
        // The step runs as the owner, who sees every profile: that the thread
        // that asked may still set integrations up, and still sees the
        // profile or plugin its ask names, is checked here, as its call was
        // (`integrations::check_thread_setup_step`). Either may have changed
        // while the ask waited. The member is told which; the thread only
        // that it was refused.
        if let Some(asker) = setup_asker(&row, &inner) {
            if let Err(why) = built_on_heap(|| crate::integrations::setup_asker_holds(self, asker, &inner)).await {
                if let Some(staged) = &staged {
                    if let Ok(_writing) = self.vault_writing().await {
                        let _ = self.keys.drop_secret(staged);
                    }
                }
                let reason = plain_reason(&why);
                self.mark_yes_used(ask, part, name, &told_thread(true, String::new(), false)).await;
                return Err(format!("Your yes in {} could not be done: {reason}.", plain_setting(name)));
            }
        }
        // A secret the thread named, or the member picked, is still one the
        // asking thread may name now, as a job's would be
        // (`integrations::secret_ref_reachable`); the ask's own staged one
        // is its own.
        if let (Command::IntegrationProfileSecretSet(set), None, Some(asker)) = (&inner, &staged, setup_asker(&row, &inner)) {
            if let Err(why) = crate::integrations::secret_ref_reachable(self, asker, &set.secret_ref).await {
                let reason = plain_reason(&why);
                self.mark_yes_used(ask, part, name, &format!("could not be done: {reason}")).await;
                return Err(format!("Your yes in {} could not be done: {reason}.", plain_setting(name)));
            }
        }
        // A thread's picture is kept as it is sent now (`keep_picture`): a
        // yes to one asked before waits on bytes the hub no longer holds.
        if matches!(inner, Command::PictureUpload(_)) && !recorded {
            self.mark_yes_used(ask, part, name, "was not done: the hub no longer held the picture").await;
            return Err("the picture the thread sent is no longer held by the hub: have it upload the picture again".into());
        }
        // A key set up for a thread is the one its ask kept, checked again
        // against the thread that asked (TP-3 Review 1 P1-2).
        let inner = match self.key_for_finish(&row, inner, recorded).await {
            Ok(inner) => inner,
            Err(reason) => {
                let setting = plain_setting(name);
                self.mark_yes_used(ask, part, name, &told_thread(alone, format!("could not be done: {reason}"), false)).await;
                self.tell(ask, part, &refused_notice(alone, name, false, format!("Your yes in {setting} could not be done: {reason}."))).await;
                return Err(format!("Your yes in {setting} could not be done: {reason}."));
            }
        };
        let job = matches!(inner, Command::JobStart(_));
        let spent = spent_when_refused(&inner);
        // Taken already, the record answers with its first result and the
        // way in does nothing of the hub's half: the hub stopped after the
        // record took it, maybe before it did its half (a usage change, a
        // revoked node's tokens, the standalone mark). What of it is the
        // same done twice is done again here, before the yes is used.
        // Never for a yes whose thread is gone: the record never uses it
        // ("nothing acts for a thread that is gone"), so it would be done
        // again at every start, over whatever was changed since.
        let again = (recorded && !asker_gone).then(|| inner.clone());
        // A thread's write held for this yes keeps where its words came
        // from (`retention_sources`), the hub's word for that one envelope:
        // the owner's own writes carry none.
        crate::retention::hold_for_approval(self, &id, row.thread.as_ref(), &inner);
        let mut envelope = Envelope::new(id.clone(), Actor::Member { member: member.clone() }, inner);
        // As sent from the device he answered from (`finish_one`).
        if let Some(device) = device {
            envelope.shown = Shown::Device(device.clone());
        }
        // Set only on the workspace the ceilings were read on (`finish_held`).
        if let Some((_, rev)) = sizing {
            envelope = envelope.expecting(RowRef::new(RowKind::Workspace, WORKSPACE_KEY), rev);
            #[cfg(test)]
            self.sizing_weighed.passed(&self.record).await;
        }
        Ok(Some((envelope, Box::new(AfterYes { id, again, staged, job, spent, name, alone }))))
    }

    /// `after_finishing_unboxed`, on the heap.
    fn after_finishing<'a>(&'a self, ask: &'a pill_proto::AskId, part: &'a str, deliver: bool, after: AfterYes, applied: Result<Applied, Rejected>) -> OnHeap<'a, Result<Option<pill_proto::Output>, String>> {
        Box::pin(self.after_finishing_unboxed(ask, part, deliver, after, applied))
    }

    /// What `finish_held` does with what applying the setting again as the
    /// member gave. Call only through `after_finishing`.
    async fn after_finishing_unboxed(&self, ask: &pill_proto::AskId, part: &str, deliver: bool, after: AfterYes, applied: Result<Applied, Rejected>) -> Result<Option<pill_proto::Output>, String> {
        let AfterYes { id, again, staged, job, spent, name, alone } = after;
        let applied = match (applied, again) {
            (Ok(done), Some(command)) if done.replayed => self.hub_half_again(&id, &command, &done).await.map(|()| done),
            (applied, _) => applied,
        };
        crate::retention::release_held(&id);
        // Never for a yes a move overtook: the hub left standing finishes it,
        // and needs its secret still.
        let overtaken = applied.as_ref().is_err_and(crate::record::is_frozen_out);
        if let Some(staged) = staged.as_ref().filter(|_| !overtaken) {
            if let Ok(_writing) = self.vault_writing().await {
                let _ = self.keys.drop_secret(staged);
            }
        }
        let done = match applied {
            Ok(done) => done,
            Err(why) => {
                let setting = plain_setting(name);
                // A job's id taken since it was asked is said as that, never
                // by the id: it is another job's now.
                let reason = match &why {
                    Rejected::Exists { .. } if job => "that job id was already taken".to_owned(),
                    _ => plain_reason(&why),
                };
                // Finished as the hub starts, nobody hears the refusal: the
                // member is told, and it is not tried again each start. The
                // record tells a job's thread why it did not start.
                if !deliver {
                    self.tell(ask, part, &refused_notice(alone, name, true, format!("Your yes in {setting} could not be done after the hub restarted: {reason}."))).await;
                    self.mark_yes_used(ask, part, name, &told_thread(alone, format!("was refused after a restart: {reason}"), true)).await;
                    return Err(format!("Your yes in {setting} was kept, but it could not be done: {reason}."));
                }
                // A job that could not start is not tried again at a restart,
                // unseen: the yes is spent, and the record tells the thread
                // that asked it did not start, so it does not wait on a job
                // that never ran.
                if job {
                    self.mark_yes_used(ask, part, name, &format!("could not be done: {reason}")).await;
                    return Err(format!("The command was not run: {reason}. The thread that asked was told."));
                }
                // Refused as it was told, it is spent: left unused, the
                // next start would do it again unseen, over whatever was
                // changed since (an account added again under its name, a
                // release channel switched back).
                if spent {
                    self.mark_yes_used(ask, part, name, &told_thread(alone, format!("could not be done: {reason}"), false)).await;
                    return Err(format!("Your yes in {setting} could not be done: {reason}."));
                }
                return Err(format!("Your yes in {setting} was kept, but it could not be done: {reason}."));
            }
        };
        self.mark_yes_used(ask, part, name, "changed").await;
        Ok((!matches!(done.output, pill_proto::Output::Done)).then_some(done.output))
    }

    /// The yes to `part` of `ask` marked used by the hub, for the setting
    /// `name`. On the heap: `finish_held`'s halves mark it in many places.
    /// `why` is "changed" for a yes that was done; anything else marks
    /// it used without being done, so nothing is written as changed,
    /// and is told to the thread that asked after "{who}'s yes": it
    /// reads as "was not done: …", "could not be done: …" or "was
    /// refused …".
    fn mark_yes_used<'a>(&'a self, ask: &'a pill_proto::AskId, part: &'a str, name: &'static str, why: &str) -> OnHeap<'a, ()> {
        let why = why.to_owned();
        let unapplied = (why != "changed").then(|| why.clone());
        let used = pill_proto::command::AnswerUse { ask: ask.clone(), part: part.to_owned(), draft: None, spend: None, last_message: None, unapplied };
        Box::pin(async move {
            match self.record.hub(format!("setting-used:{ask}:{part}"), Command::HubAnswerUsed(used)).await {
                Err(err) => eprintln!("pill-hub: the answer to {ask} for `{name}` ({why}) was not marked used: {err}"),
                // The record keeps it unused (the thread that asked is
                // gone): said, so a yes left unused is never silent.
                Ok(done) => {
                    if let pill_proto::Output::AnswerNotUsed { reason, .. } = &done.output {
                        eprintln!("pill-hub: the answer to {ask} for `{name}` ({why}) was not marked used: {reason}");
                    }
                }
            }
        })
    }

    /// Finishes one job Hive said yes to, once: under the part's own lock,
    /// as `finish_one` does for a member's yes.
    async fn finish_hive_one(&self, hive: &ThreadId, ask: &pill_proto::AskId, part: &str, deliver: bool) -> Result<Option<pill_proto::Output>, String> {
        let key = format!("{ask}:{part}");
        let one = self.lock(&self.finishing).entry(key.clone()).or_default().clone();
        let held = one.lock().await;
        let finished = self.finish_hive_held(hive, ask, part, deliver).await;
        drop(held);
        let mut finishing = self.lock(&self.finishing);
        if finishing.get(&key).is_some_and(|lock| Arc::strong_count(lock) <= 2) {
            finishing.remove(&key);
        }
        finished
    }

    /// A job asked of Hive (`for_hive`) that a Hive thread said yes to,
    /// started now. The hub sends it to the record as its own under an id
    /// made from the ask, so it is done once however often the answer is
    /// told; the record starts it only on that Hive's unused yes, and only
    /// while that Hive may still decide it (`setting::hive_approved_job`:
    /// not archived, not only reading, approvals that ask nothing first,
    /// no contact's conversation, nothing out of the asker's reach), so a
    /// yes the hub finishes after a restart is checked against the record
    /// as it is then. The job goes to its node or sandbox, and the answer
    /// is marked used, done or not: a job refused tells the thread that
    /// asked that it did not start (`ask::answer_used`), never the member.
    async fn finish_hive_held(&self, hive: &ThreadId, ask: &pill_proto::AskId, part: &str, deliver: bool) -> Result<Option<pill_proto::Output>, String> {
        let id = format!("setting-approved:{ask}:{part}");
        let of = ask.clone();
        let row = self.record.read_fast(move |store| store.find::<pill_proto::Ask>(of.as_str())).await.map_err(|err| err.to_string())?;
        // Finished meanwhile, by another answer told at once.
        let Some(row) = row else { return Ok(None) };
        if !approved_parts(&row).iter().any(|p| p == part) || !hive_approved_job(&row, part) {
            return Ok(None);
        }
        let Some(inner) = setting_of(&row, part) else { return Ok(None) };
        let mark_used = |unapplied: Option<String>| async move {
            let used = pill_proto::command::AnswerUse { ask: ask.clone(), part: part.to_owned(), draft: None, spend: None, last_message: None, unapplied };
            match self.record.hub(format!("setting-used:{ask}:{part}"), Command::HubAnswerUsed(used)).await {
                Err(err) => eprintln!("pill-hub: Hive's yes to the job in {ask} was not marked used: {err}"),
                Ok(done) => {
                    if let pill_proto::Output::AnswerNotUsed { reason, .. } = &done.output {
                        eprintln!("pill-hub: Hive's yes to the job in {ask} was not marked used: {reason}");
                    }
                }
            }
        };
        match self.record.hub(id, inner).await {
            Ok(done) => {
                // Taken before the hub stopped, the job was failed as it
                // started again (`jobs`): it is never sent twice.
                if !done.replayed {
                    if let pill_proto::Output::Created { row: made } = &done.output {
                        if let (Some(jobs), Ok(job)) = (self.files.get().and_then(|f| f.jobs()).cloned(), pill_proto::JobId::parse(&made.id)) {
                            jobs.start(job).await;
                        }
                    }
                }
                mark_used(None).await;
                Ok(deliver.then_some(done.output))
            }
            Err(why) => {
                // Hive may no longer decide it: the record's words, which
                // tell the thread to ask again, are passed on as they are.
                // Any other refusal is made plain, so an id in it never is.
                let reason = match &why {
                    Rejected::Exists { .. } => "that job id was already taken".to_owned(),
                    Rejected::NotAllowed { reason } if reason == pill_proto::sandbox_jobs::WORKER_ASKS_AGAIN => reason.clone(),
                    _ => plain_reason(&why),
                };
                mark_used(Some(format!("could not be done: {reason}"))).await;
                eprintln!("pill-hub: Hive {hive}'s yes to the job in {ask} could not be done: {reason}");
                Err(format!("The command was not run: {reason}. The thread that asked was told."))
            }
        }
    }

    /// Whether the hub runs `account`'s sign-in itself (`start_oauth`):
    /// a sign-in it holds, of a provider whose flow it runs. Not known (the
    /// record could not be read), it is taken that it does: the member is
    /// told rather than a sign-in started for nobody.
    async fn hub_runs_sign_in(&self, account: &str) -> bool {
        let name = account.to_owned();
        let row = match self.record.read(move |store| store.find::<Account>(&name)).await {
            Ok(row) => row,
            Err(err) => {
                eprintln!("pill-hub: whether the hub runs the sign-in of `{account}` was not read: {err}");
                return true;
            }
        };
        row.is_some_and(|row| row.kind == AccountKind::SignIn && !row.serves.own_turns() && crate::providers::registry().find(&row.provider).filter(|d| crate::oauth::runs(d)).is_some())
    }

    /// Tells the member, once, what became of his yes to a part: a
    /// workspace notice, which every open thread lists too (`record_rows`
    /// of `notices`), so never why a refusal that is his alone to read
    /// was refused (`refused_notice`).
    async fn tell(&self, ask: &pill_proto::AskId, part: &str, text: &str) {
        let notice = Command::NoticePost(pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: text.to_owned(), key: Some(format!("setting-lost:{ask}:{part}")), project: None, thread: None, supersedes: Vec::new() });
        if let Err(err) = self.record.hub(format!("setting-lost-notice:{ask}:{part}"), notice).await {
            eprintln!("pill-hub: {text} (not told: {err})");
        }
    }

    /// Finishes the yeses the hub was stopped in the middle of: every
    /// change of a setting a thread asked for that the hub finishes, said
    /// yes to and not yet used, is done now as the member who said it,
    /// under the same id, so the record's half is done once; what of the
    /// hub's half is the same done twice is done again (`hub_half_again`),
    /// in case the hub stopped before it was done. What is minted once is
    /// not: the member is told it was lost (`finish_one`).
    pub async fn finish_interrupted(&self) {
        let left = self.left_unfinished().await;
        self.finish_left(left).await;
    }

    /// The yeses the hub was stopped in the middle of, as the record holds
    /// them now: each part, and the member who said yes. The hub reads
    /// them before anything that takes an answer listens, so a yes said
    /// after it started is never among them and is finished as it is
    /// told, for the member who waits for it.
    ///
    /// Never a yes to an ask whose thread is gone: the record never marks
    /// it used, so it would be found again at every start.
    ///
    /// A job asked of Hive and said yes to by a Hive thread is among them
    /// too, with that thread (`Approver::Hive`).
    pub async fn left_unfinished(&self) -> Vec<(pill_proto::AskId, String, Approver)> {
        // The parts first: nearly every ask has none, and then its thread
        // is never read, so a start does not read a thread for every ask
        // ever raised.
        let read = self.record.read(|store| {
            let mut asks = Vec::new();
            for ask in store.all::<pill_proto::Ask>()? {
                let parts = approved_parts(&ask);
                if parts.is_empty() {
                    continue;
                }
                let gone = match &ask.thread {
                    Some(thread) => store.find::<pill_proto::Thread>(thread.as_str())?.is_none(),
                    None => false,
                };
                if !gone {
                    asks.push((ask, parts));
                }
            }
            Ok(asks)
        });
        let asks = match read.await {
            Ok(asks) => asks,
            Err(err) => {
                eprintln!("pill-hub: the yeses left unfinished were not read: {err}");
                return Vec::new();
            }
        };
        let mut left = Vec::new();
        for (ask, parts) in asks {
            for part in parts {
                let given = ask.parts.iter().find(|p| p.id == part).and_then(|p| p.answer.as_ref());
                let by = given.and_then(|given| given.by.clone());
                let hive = given.and_then(|given| given.hive.clone()).filter(|_| hive_approved_job(&ask, &part));
                match (by, hive) {
                    (Some(member), _) => left.push((ask.id.clone(), part, Approver::Member(member))),
                    (None, Some(hive)) => left.push((ask.id.clone(), part, Approver::Hive(hive))),
                    (None, None) => eprintln!("pill-hub: the yes to {} part {part} names no member; left for him to answer again", ask.id),
                }
            }
        }
        left
    }

    /// Finishes the yeses `left_unfinished` read, with nobody waiting for
    /// what they give: each is read again under its own lock first, so one
    /// finished meanwhile is not done again.
    ///
    /// [`crate::Hub::settle`] and the socket's `settle` wait for this as the
    /// hub starts, so it must never wait on them: it never asks the runner
    /// to settle (what it tells the runner is sent, not waited on). What it
    /// does wait on outside the record is bounded: a plugin's or sandbox
    /// provider's call before a command (`places.before`) gives up within
    /// 30 to 45 seconds, and an API provider's key tried
    /// (`api_provider.test`) within `TRY_WITHIN` (30 seconds). A rollout's
    /// release looked up (`fleet.update_start`, `check_start`) is two
    /// fetches at each source, the manifest and then its `.sig`, at the
    /// mirror and then, for `stable` alone, at GitHub; each fetch is at
    /// most 6 requests (its redirects followed), and `release.rs`'s
    /// `WITHIN` (30 seconds) bounds each request and each stall of its
    /// body, so it is bounded but can take some minutes, not 30 seconds.
    /// A usage change (`usage.settings`, on a blocking thread) is a local
    /// write. So it is slow at worst, never stuck; a drain does not wait
    /// for it (it is aborted, and finished at the next start). With
    /// nothing left, it is over at once, before any node or channel
    /// connects.
    pub async fn finish_left(&self, left: Vec<(pill_proto::AskId, String, Approver)>) {
        for (ask, part, approver) in left {
            let finished = match &approver {
                Approver::Member(member) => self.finish_one(member, None, &ask, &part, false).await,
                Approver::Hive(hive) => self.finish_hive_one(hive, &ask, &part, false).await,
            };
            match finished {
                Ok(_) => eprintln!("pill-hub: finished the yes to {ask} part {part}, left when the hub stopped"),
                Err(why) => eprintln!("pill-hub: the yes to {ask} part {part}, left when the hub stopped: {why}"),
            }
        }
    }

    fn lock<'a, T>(&self, held: &'a Mutex<T>) -> std::sync::MutexGuard<'a, T> {
        held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A message sent on a channel through its plugin: in the style it is
    /// written in there, shaped by the host (one message, or several for
    /// `texting`), in the voice given where the plugin lists voices. Sends
    /// to one address on one channel go one at a time. What each message
    /// it goes out as says is put in `previews`, in the order of their ids.
    /// `at_the_wire`: words only the recipient reads, put in as each message
    /// is handed to the plugin ([`pill_plugin::host::Reply::at_the_wire`]).
    #[allow(clippy::too_many_arguments)]
    async fn deliver(&self, id: &str, channel: &str, to: &pill_proto::ChannelAddress, style: &pill_proto::ChannelStyle, voice: Option<String>, messages: &[String], reply_to: Option<String>, choices: &[String], at_the_wire: Vec<(String, String)>, previews: &mut Vec<String>) -> Result<Vec<String>, Unsent> {
        let none = |why: String| Unsent { sent: 0, unsent: messages.to_vec(), why, uncertain: false, ..Unsent::default() };
        let Some(host) = self.channels.get() else { return Err(none("this hub runs no channels".into())) };
        let kind = serde_json::from_value(json!(to.kind)).map_err(|_| none(format!("{} is not a kind of address a plugin uses", to.kind)))?;
        let target = pill_plugin::protocol::Target { kind, address: to.address.clone() };
        let style = crate::channels::style_of(style);
        // Threaded onto the message it answers where the conversation
        // carries that (the host drops it where the plugin does not).
        let transport = self.book.get().and_then(|book| book.transport_to(channel, to));
        let key = (channel.to_owned(), to.address.clone());
        let one = self.lock(&self.recipients).entry(key.clone()).or_default().clone();
        let began = std::time::Instant::now();
        let turn = one.lock().await;
        let lock_wait = began.elapsed();
        // A group's send goes to the group conversation, so the host holds
        // it to what the plugin does in groups; the send's id keys each
        // message, so a repeat is the same message.
        let reply = pill_plugin::host::Reply {
            voice,
            reply_to,
            transport,
            conversation: crate::channels::conversation_to(to),
            key: Some(id.to_owned()),
            buttons: crate::channels::buttons_of(choices),
            at_the_wire,
            ..pill_plugin::host::Reply::new(target, messages, &style)
        };
        *previews = crate::channels::sent_previews(host, channel, &style, messages, &[]);
        // On the heap: the reply's pauses, typing and timing stay out of
        // the futures on the way in (see `future_sizes`).
        let sent = Box::pin(host.reply_full(channel, reply)).await;
        drop(turn);
        log_send_latency(channel, id, sent.is_ok(), messages.len(), 0, lock_wait, began.elapsed());
        // No other send holds or waits on it (each takes its own handle
        // under the map's lock): it goes, so the map keeps only the
        // recipients being written to now.
        let mut recipients = self.lock(&self.recipients);
        if Arc::strong_count(&one) == 2 {
            recipients.remove(&key);
        }
        drop(recipients);
        sent.map_err(|failed| Unsent { sent: failed.sent.len(), unsent: failed.unsent, why: failed.error.message, uncertain: failed.uncertain, sent_ids: failed.sent })
    }

    /// A send whose words say a card's approval link (PC-2 N3d): to the
    /// owner's own chat alone, its links made now and put in as each message
    /// is handed to the plugin; refused, with none made, to anyone else
    /// ([`crate::cards::approve_link::links_for`]). What is recorded of it,
    /// however it goes, says the placeholder.
    #[allow(clippy::too_many_arguments)]
    async fn deliver_approve_link(&self, id: &str, channel: &str, to: &pill_proto::ChannelAddress, to_contact: bool, style: &pill_proto::ChannelStyle, messages: &[String], reply_to: Option<String>, choices: &[String], previews: &mut Vec<String>) -> Result<Vec<String>, Unsent> {
        use crate::cards::approve_link::{links_for, without_links};
        let none = |why: String| Unsent { sent: 0, unsent: messages.to_vec(), why, uncertain: false, ..Unsent::default() };
        let manifest = self.channels.get().and_then(|host| host.manifest(channel));
        let shaped = manifest.as_ref().map(|manifest| crate::channels::previews_of(manifest, &crate::channels::style_of(style), messages, &[])).unwrap_or_default();
        let links = links_for(self, channel, to, to_contact, manifest.as_ref(), &shaped, messages).await.map_err(none)?;
        let sent = Box::pin(self.deliver(id, channel, to, style, None, messages, reply_to, choices, links.wire.clone(), previews)).await;
        match sent {
            // The links in what surely did not go are let go with it: the
            // messages past those that went, and past one that may have.
            Err(mut failed) => {
                failed.why = without_links(&failed.why).into_owned();
                let gone = (failed.sent + usize::from(failed.uncertain)).min(shaped.len());
                links.drop_but(self, &shaped[..gone]).await;
                Err(failed)
            }
            sent => sent,
        }
    }

    /// A send on a line that names cards (PC-4): each the sender's own,
    /// active and public ([`crate::cards::channel::for_channel`]), and
    /// going one way for whoever it goes to
    /// ([`crate::cards::channel::delivery`]): as native app cards after the
    /// words and files, each sent once under a key of its own and kept for
    /// its live updates, or as their links, each a message of its own after
    /// the words. A native card the line refuses goes as its link instead;
    /// one that may or may not have gone stops the send there, as a message
    /// does. What each message it goes out as says is put in `previews`.
    async fn deliver_with_cards(&self, send: CardsSend<'_>, previews: &mut Vec<String>) -> Result<Vec<String>, Unsent> {
        use crate::cards::channel::{delivery, for_channel, line_cards, native_send, sent_natively};
        let CardsSend { id, actor, channel, to, contact, style, voice, messages, files, cards, reply_to, choices } = send;
        let none = |why: String| Unsent { sent: 0, unsent: messages.to_vec(), why, uncertain: false, ..Unsent::default() };
        let shown = for_channel(self, actor, cards).await.map_err(none)?;
        let Some(host) = self.channels.get().cloned() else { return Err(none("this hub runs no channels".into())) };
        // The line's settings, and their own way there: a contact's, or the
        // owner's own on his line.
        let (name, who) = (channel.to_owned(), contact.cloned());
        let (line, own) = self
            .record
            .read(move |store| {
                let line = store.find::<pill_proto::Channel>(&name)?;
                let person = match &who {
                    Some(contact) => store.find::<pill_proto::Contact>(contact.as_str())?,
                    None => store.owner_contact()?,
                };
                Ok((line, person.and_then(|person| person.on_channel(&name).cloned())))
            })
            .await
            .map_err(|err| none(err.to_string()))?;
        let settings = line.map(|line| line.settings).unwrap_or_default();
        let route = delivery(line_cards(host.manifest(channel).as_ref(), &settings), own.as_ref(), contact.is_none());
        let native = route == pill_proto::cards::CardDelivery::NativeCard;
        // As links: each its own message after the words, so every line
        // shows its preview.
        let mut words = messages.to_vec();
        if !native {
            words.extend(shown.iter().map(|card| card.url.clone()));
        }
        let mut ids = Vec::new();
        let mut said = Vec::new();
        if !words.is_empty() || !files.is_empty() {
            let mut went = Vec::new();
            ids = if files.is_empty() {
                Box::pin(self.deliver(id, channel, to, style, voice.clone(), &words, reply_to.clone(), choices, Vec::new(), &mut went)).await?
            } else {
                Box::pin(self.deliver_with_files(id, actor, channel, to, contact.is_some(), style, voice.clone(), &words, files, reply_to.clone(), choices, &mut went)).await?
            };
            said = went;
        }
        if native {
            for (n, card) in shown.iter().enumerate() {
                let stopped = |why: String, uncertain: bool, ids: &[String]| Unsent { sent: ids.len(), unsent: shown[n..].iter().map(|card| card.url.clone()).collect(), why, uncertain, sent_ids: ids.to_vec() };
                let Some(one) = native_send(card, to, format!("{id}:card:{n}"), None) else { return Err(stopped(format!("{} is not a kind of address a plugin uses", to.kind), false, &ids)) };
                // One recipient at a time, as their messages go.
                let key = (channel.to_owned(), to.address.clone());
                let turn = self.lock(&self.recipients).entry(key.clone()).or_default().clone();
                let held = turn.lock().await;
                let went = host.send_full(channel, one).await;
                drop(held);
                {
                    let mut recipients = self.lock(&self.recipients);
                    if Arc::strong_count(&turn) == 2 {
                        recipients.remove(&key);
                    }
                }
                match went {
                    Ok(sent) if sent.state == pill_plugin::protocol::SendState::Accepted => {
                        sent_natively(self, card, channel, to, &sent.id).await;
                        ids.push(sent.id);
                        said.push(card.preview());
                    }
                    Ok(_) => return Err(stopped(format!("{channel} may or may not have taken the card {}", card.id), true, &ids)),
                    Err(refused) if refused.code == pill_plugin::protocol::code::UNCERTAIN => return Err(stopped(refused.message, true, &ids)),
                    // Refused as a native card: its link goes instead.
                    Err(refused) => {
                        eprintln!("pill-hub: channel {channel}: card {} went as its link: {}", card.id, refused.message);
                        let mut went = Vec::new();
                        let link = [card.url.clone()];
                        match Box::pin(self.deliver(&format!("{id}:card-link:{n}"), channel, to, style, voice.clone(), &link, None, &[], Vec::new(), &mut went)).await {
                            Ok(got) => {
                                ids.extend(got);
                                said.extend(went);
                            }
                            Err(failed) => return Err(stopped(failed.why, failed.uncertain, &ids)),
                        }
                    }
                }
            }
        }
        *previews = said;
        Ok(ids)
    }

    /// The files a `channel.in_app_send` names, as the hub keeps them:
    /// only the member's own uploads, in the order named; whatever was
    /// put in `stored` is replaced. One it does not keep is refused.
    async fn fill_in_app_stored(&self, actor: &Actor, send: &mut pill_proto::command::ChannelInAppSend) -> Result<(), Rejected> {
        send.stored.clear();
        if send.attachments.is_empty() {
            return Ok(());
        }
        let Some(stores) = self.stores.get().cloned() else {
            return Err(Rejected::invalid("this hub keeps no files"));
        };
        let sender = self.sender_of(actor).await;
        let (root, ids) = (stores.uploads.clone(), send.attachments.clone());
        send.stored = tokio::task::spawn_blocking(move || crate::attachments::kept_for(&root, &ids, &sender)).await.map_err(failed)?.map_err(Rejected::invalid)?;
        for meta in &send.stored {
            crate::attachments::sent(&stores.uploads, &meta.id);
        }
        Ok(())
    }

    /// A send on the In-app channel, done here: each file it names kept
    /// (one the hub keeps by its id, or one read from the thread's machine
    /// by its path), and every message and file given its id in the chat
    /// ([`crate::in_app::sent_ids`]). Nothing goes anywhere else.
    async fn deliver_in_app(&self, id: &str, actor: &Actor, channel: &str, messages: &[String], files: &[String], previews: &mut Vec<String>) -> Result<Vec<String>, Unsent> {
        let none = |why: String| Unsent { sent: 0, unsent: messages.to_vec(), why, uncertain: false, ..Unsent::default() };
        let mut kept: Vec<pill_proto::AttachmentId> = Vec::new();
        // What follows the words, in order: each file's id and each card's.
        let mut parts: Vec<String> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        if !files.is_empty() {
            let Some(stores) = self.stores.get() else { return Err(none("this hub keeps no files".into())) };
            if files.len() > SEND_FILES_MOST {
                return Err(none(format!("{} files in one send is over the {SEND_FILES_MOST} it may hold: send them in several", files.len())));
            }
            let sender = self.sender_of(actor).await;
            let now = self.clock.now();
            let mut kept_now: Vec<pill_proto::AttachmentId> = Vec::new();
            for named in files {
                let named = named.trim();
                let inline = named.get(..INLINE_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(INLINE_PREFIX));
                let as_id = if inline { &named[INLINE_PREFIX.len()..] } else { named };
                // A card (`crd_…`): drawn in the chat by its id, the sender's
                // own (`crate::cards::to_send`).
                if let Ok(card) = pill_proto::CardId::parse(as_id) {
                    match crate::cards::to_send(self, actor, &card).await {
                        Ok(title) => {
                            names.push(title);
                            parts.push(card.to_string());
                            continue;
                        }
                        Err(why) => {
                            self.forget_kept(stores, &kept_now).await;
                            return Err(none(why));
                        }
                    }
                }
                if let Ok(kept_id) = pill_proto::AttachmentId::parse(as_id) {
                    if let Actor::Thread { thread } = actor {
                        if !matches!(sender, crate::attachments::Sender::Contact(_)) {
                            let project = crate::deliverables::kept_project(self, thread, &sender, crate::deliverables::KeptTarget::None).await;
                            if crate::deliverables::kept_unseen(self, thread, sender.clone(), vec![kept_id.clone()], project).await.is_some() {
                                self.forget_kept(stores, &kept_now).await;
                                return Err(none(format!("{kept_id} is not a file this hub keeps")));
                            }
                        }
                    }
                    let found = match crate::attachments::outgoing_as(&[as_id.to_owned()], stores, &[], now, &sender) {
                        Ok(found) => found,
                        Err(why) => {
                            self.forget_kept(stores, &kept_now).await;
                            return Err(none(why));
                        }
                    };
                    for (meta, _) in found {
                        crate::attachments::sent(&stores.uploads, &meta.id);
                        names.push(meta.name.clone());
                        parts.push(meta.id.to_string());
                        kept.push(meta.id);
                    }
                } else if inline {
                    self.forget_kept(stores, &kept_now).await;
                    return Err(none(format!("{named} names no file this hub keeps: give the `attachment_id` `render_image` answered")));
                } else {
                    let read = match self.thread_file_checked(actor, channel, None, &sender, false, SEND_BYTES_MOST, named).await {
                        Ok(read) => read,
                        Err(NotAttached::ByPath { why, .. } | NotAttached::Refused(why)) => {
                            self.forget_kept(stores, &kept_now).await;
                            return Err(none(why));
                        }
                    };
                    let (keep_in, sender, path) = (stores.clone(), self.keep_sender_of(actor, &sender).await, read.path.clone());
                    let spare: Vec<pill_proto::AttachmentId> = kept.clone();
                    let made_in = made_in_of(actor);
                    let meta = tokio::task::spawn_blocking(move || crate::attachments::keep_bytes_in(&keep_in, &read.bytes, Some(&read.name), &sender, made_in.as_ref(), now, read.most, &spare)).await;
                    match meta {
                        Ok(Ok(meta)) => {
                            crate::attachments::sent(&stores.uploads, &meta.id);
                            kept_now.push(meta.id.clone());
                            names.push(meta.name.clone());
                            parts.push(meta.id.to_string());
                            kept.push(meta.id);
                        }
                        failed => {
                            self.forget_kept(stores, &kept_now).await;
                            let why = match failed {
                                Ok(Err(why)) => why,
                                Err(err) => err.to_string(),
                                Ok(Ok(_)) => unreachable!(),
                            };
                            return Err(none(format!("{path} could not be sent: {why}")));
                        }
                    }
                }
            }
        }
        *previews = messages.iter().cloned().chain(names).collect();
        Ok(crate::in_app::sent_ids_with(id, messages.len(), &parts))
    }

    /// A send with files, sent after the words with the send's id as its
    /// idempotency key. Each file is named by the id the hub keeps it under
    /// (`att_...` or `pill-att://att_...`, sent only where its sender may
    /// send it), or, by a thread, by its path on the thread's own machine:
    /// read through the node inside what the thread may read
    /// ([`WayIn::thread_file`], a contact's conversation its own folder
    /// alone), held to what the channel takes and typed by its bytes. Every
    /// file is checked before any is kept; one kept for a send that then
    /// goes out not at all is forgotten again, so a failed send leaves
    /// nothing behind.
    ///
    /// To the member (`to_contact` false), from the owner's or a thread of
    /// work's: what the line takes goes as attachments, and the rest by
    /// their paths in the words. To a contact, from anyone, or from a
    /// contact's conversation: held to a contact's limits (ten files, 25
    /// MiB each, 50 MiB together) and refused past them, never a path.
    /// What each message it goes out as says is put in `previews`.
    #[allow(clippy::too_many_arguments)]
    async fn deliver_with_files(&self, id: &str, actor: &Actor, channel: &str, to: &pill_proto::ChannelAddress, to_contact: bool, style: &pill_proto::ChannelStyle, voice: Option<String>, messages: &[String], files: &[String], reply_to: Option<String>, choices: &[String], previews: &mut Vec<String>) -> Result<Vec<String>, Unsent> {
        // What is told unsent is always the send's own words, never the
        // paths added to them: sent again, they are worked out again.
        let none = |why: String| Unsent { sent: 0, unsent: messages.to_vec(), why, uncertain: false, ..Unsent::default() };
        // A card (`crd_…`) on a hub with cards off is drawn in the In-app
        // chat alone: on any other line it goes as its public link, in the
        // words. With them on, none comes here (`send_beside`).
        if let Some(card) = crate::cards::card_among(files) {
            let how = if self.cards_enabled() { "send its pill.link (`card_update` with `visibility: public_link` gives one) in the words" } else { "say what it shows in the words" };
            return Err(none(format!("{card} is a card: {channel} shows no cards yet, so {how}")));
        }
        let Some(host) = self.channels.get() else { return Err(none("this hub runs no channels".into())) };
        let Some(stores) = self.stores.get() else { return Err(none("this hub keeps no files".into())) };
        // A thread sends only files it may: a contact's conversation its
        // own contact's, a thread of work the owner's.
        let sender = self.sender_of(actor).await;
        // Only a send to the member from the owner's side shares by path:
        // anything to a contact, and anything from a contact's
        // conversation, is held to the limits and never told a path.
        let shares = !to_contact && matches!(sender, crate::attachments::Sender::Owner | crate::attachments::Sender::Work(_));
        if !shares && files.len() > SEND_FILES_MOST {
            return Err(none(format!("{} files in one send is over the {SEND_FILES_MOST} it may hold: send them in several", files.len())));
        }
        let manifest = host.manifest(channel);
        let caps = manifest.as_ref().map(|manifest| &manifest.capabilities);
        let now = self.clock.now();
        let mut budget = SendBudget::new(shares);
        // First every file is found and checked, and nothing is kept.
        let mut found: Vec<Found> = Vec::with_capacity(files.len());
        let mut shared: Vec<SharedByPath> = Vec::new();
        for named in files {
            let named = named.trim();
            // `pill-att://` in any case.
            let inline = named.get(..INLINE_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(INLINE_PREFIX));
            let as_id = if inline { &named[INLINE_PREFIX.len()..] } else { named };
            let full = shares && budget.full();
            if let Ok(kept_id) = pill_proto::AttachmentId::parse(as_id) {
                let kept = crate::attachments::outgoing_as(&[as_id.to_owned()], stores, &[], now, &sender).map_err(none)?;
                // A thread's, the owner's assistant's too, held to what it
                // may use ([`crate::deliverables::kept_seen`]): a thread of
                // work's own project, the assistant's every project the file
                // was carried into; refused as one the hub does not keep.
                if let Actor::Thread { thread } = actor {
                    if !matches!(sender, crate::attachments::Sender::Contact(_)) {
                        let project = crate::deliverables::kept_project(self, thread, &sender, crate::deliverables::KeptTarget::None).await;
                        if crate::deliverables::kept_unseen(self, thread, sender.clone(), vec![kept_id.clone()], project).await.is_some() {
                            return Err(none(format!("{kept_id} is not a file this hub keeps")));
                        }
                    }
                }
                // Named by a send the record took: never forgotten as a
                // member's wiki-only upload, whether it goes as a part or
                // by its path.
                kept.iter().for_each(|(meta, _)| crate::attachments::sent(&stores.uploads, &meta.id));
                for (meta, part) in kept {
                    if shares {
                        let why = if full { Some(PAST_A_SEND.to_owned()) } else { kept_not_carried(channel, caps, &meta).or_else(|| budget.admit(meta.size).map(str::to_owned)) };
                        if let Some(why) = why {
                            shared.push(SharedByPath { path: meta.path.clone(), size: Some(meta.size), why });
                            continue;
                        }
                    } else {
                        // Held to a contact's limits: never larger than
                        // the line takes, and never past 25 MiB.
                        let most = send_most(caps.and_then(|caps| caps.limits.media_bytes), true);
                        if meta.size > most {
                            return Err(none(format!("{} could not be sent: it is {}, over the {} it may be", meta.name, crate::attachments::size_words(meta.size), crate::attachments::size_words(most))));
                        }
                        budget.files += 1;
                    }
                    found.push(Found::Kept(meta.id, Box::new(part)));
                }
            } else if inline {
                return Err(none(format!("{named} names no file this hub keeps: give the `attachment_id` `render_image` answered")));
            } else if full && matches!(actor, Actor::Thread { .. }) {
                // Never read: one past what a send carries goes by its path.
                shared.push(SharedByPath { path: named.to_owned(), size: None, why: PAST_A_SEND.into() });
            } else {
                let room = budget.room();
                let read = match self.thread_file_checked(actor, channel, manifest.as_ref(), &sender, !shares, room, named).await {
                    Ok(read) => read,
                    Err(NotAttached::ByPath { size, why }) if shares => {
                        shared.push(SharedByPath { path: named.to_owned(), size, why });
                        continue;
                    }
                    Err(NotAttached::ByPath { why, .. }) => return Err(none(format!("{named} could not be sent: {why}"))),
                    Err(NotAttached::Refused(why)) => return Err(none(why)),
                };
                if let Some(why) = budget.admit(read.bytes.len() as u64) {
                    if shares {
                        shared.push(SharedByPath { path: named.to_owned(), size: Some(read.bytes.len() as u64), why: why.to_owned() });
                        continue;
                    }
                    return Err(none(format!("the files of one send come to over {}: send them in several", crate::attachments::size_words(SEND_BYTES_MOST))));
                }
                found.push(Found::Read(read));
            }
        }
        // To a contact, or from a contact's conversation, never a path.
        if !shares && !shared.is_empty() {
            return Err(none("a file could not be sent".into()));
        }
        let words = with_shared(messages, &shared);
        // Then what was read is kept, as its sender's, sparing from the
        // sender's pruning every file this send names; on any failure what
        // this send kept so far is forgotten.
        let named_here: Vec<pill_proto::AttachmentId> = found.iter().filter_map(|one| if let Found::Kept(id, _) = one { Some(id.clone()) } else { None }).collect();
        let mut kept_now: Vec<pill_proto::AttachmentId> = Vec::new();
        let mut parts = Vec::with_capacity(found.len());
        for one in found {
            match one {
                Found::Kept(_, part) => parts.push(*part),
                Found::Read(read) => {
                    let (keep_in, sender, path) = (stores.clone(), self.keep_sender_of(actor, &sender).await, read.path.clone());
                    let spare: Vec<pill_proto::AttachmentId> = named_here.iter().chain(&kept_now).cloned().collect();
                    let made_in = made_in_of(actor);
                    let kept = tokio::task::spawn_blocking(move || crate::attachments::keep_bytes_in(&keep_in, &read.bytes, Some(&read.name), &sender, made_in.as_ref(), now, read.most, &spare)).await;
                    match kept {
                        Ok(Ok(meta)) => {
                            kept_now.push(meta.id.clone());
                            parts.push(crate::attachments::part_of(&meta));
                        }
                        failed => {
                            self.forget_kept(stores, &kept_now).await;
                            let why = match failed {
                                Ok(Err(why)) => why,
                                Err(err) => err.to_string(),
                                Ok(Ok(_)) => unreachable!(),
                            };
                            return Err(none(format!("{path} could not be sent: {why}")));
                        }
                    }
                }
            }
        }
        let transport = self.book.get().and_then(|book| book.transport_to(channel, to));
        let kind = serde_json::from_value(json!(to.kind)).map_err(|_| none(format!("{} is not a kind of address a plugin uses", to.kind)))?;
        let target = pill_plugin::protocol::Target { kind, address: to.address.clone() };
        let style = crate::channels::style_of(style);
        let key = (channel.to_owned(), to.address.clone());
        let one = self.lock(&self.recipients).entry(key.clone()).or_default().clone();
        let began = std::time::Instant::now();
        let turn = one.lock().await;
        let lock_wait = began.elapsed();
        let conversation = crate::channels::conversation_to(to);
        let buttons = crate::channels::buttons_of(choices);
        let file_count = parts.len();
        *previews = crate::channels::sent_previews(host, channel, &style, &words, &parts);
        let sent = Box::pin(crate::channels::send_with_files(host, channel, target, conversation, &words, parts, &style, voice, id, transport, reply_to, buttons)).await;
        drop(turn);
        log_send_latency(channel, id, sent.is_ok(), words.len(), file_count, lock_wait, began.elapsed());
        {
            let mut recipients = self.lock(&self.recipients);
            if Arc::strong_count(&one) == 2 {
                recipients.remove(&key);
            }
        }
        // Nothing went out, surely: what this send kept is not left behind.
        if sent.as_ref().is_err_and(|failed| failed.sent.is_empty() && !failed.uncertain) {
            self.forget_kept(stores, &kept_now).await;
        }
        sent.map_err(|failed| Unsent { sent: failed.sent.len(), unsent: unsent_without_shared(failed.unsent, &shared), why: failed.error.message, uncertain: failed.uncertain, sent_ids: failed.sent })
    }

    /// A thread's own file, read from its machine for `sender`, as
    /// [`crate::files::Files::thread_file`] reads it: a contact's
    /// conversation its own folder alone. What the machine said of a
    /// failed read goes back to a contact's conversation in plain words
    /// alone, never naming the machine's folders.
    pub async fn thread_file(&self, thread: &ThreadId, sender: &crate::attachments::Sender, path: &str, most: u64) -> Result<(String, Vec<u8>), String> {
        let files = self.files.get().ok_or("this hub reads no files on its machines yet")?;
        let own_only = matches!(sender, crate::attachments::Sender::Contact(_));
        files.thread_file(&self.record, thread, path, own_only, most).await.map_err(|why| match (&why, own_only) {
            (crate::files::FileError::Machine(_), true) => format!("{path} could not be read from this conversation's folder"),
            _ => format!("{path} could not be sent: {why}"),
        })
    }

    /// A file a thread names by its path, read from its machine and checked
    /// against what the channel takes, not yet kept: refused, saying why,
    /// when the caller is no thread, the file is empty, of a type or kind
    /// the channel does not carry (by its bytes, never its name), or cannot
    /// be read there. One over what the channel takes (its `media_bytes`;
    /// [`crate::attachments::MEDIA_MOST`] where it names none, and held to
    /// a contact's limits (`strict`) never past
    /// [`crate::attachments::UPLOAD_MOST`]), or over the `room` left in its
    /// send, is found out from its size alone, never read whole; it, and
    /// any on a channel that sends no files, may go by its path instead
    /// ([`NotAttached::ByPath`]). Which folders it is read from is the
    /// sender's: a contact's conversation its own alone.
    #[allow(clippy::too_many_arguments)]
    async fn thread_file_checked(&self, actor: &Actor, channel: &str, manifest: Option<&pill_plugin::manifest::Manifest>, sender: &crate::attachments::Sender, strict: bool, room: u64, path: &str) -> Result<ThreadFileRead, NotAttached> {
        use pill_plugin::manifest::PartKind;
        let Actor::Thread { thread } = actor else {
            return Err(NotAttached::Refused(format!("{path}: only a thread sends a file by its path; name a file this hub keeps by its id (att_...)")));
        };
        if path.is_empty() {
            return Err(NotAttached::Refused("an attachment is empty: name a file's path, or a file this hub keeps by its id (att_...)".into()));
        }
        let caps = manifest.map(|manifest| &manifest.capabilities);
        if caps.is_some_and(|caps| !caps.send.iter().any(|kind| matches!(kind, PartKind::Image | PartKind::File | PartKind::VoiceNote))) {
            return Err(NotAttached::ByPath { size: None, why: format!("{channel} sends no files") });
        }
        let contact = matches!(sender, crate::attachments::Sender::Contact(_));
        let most = send_most(caps.and_then(|caps| caps.limits.media_bytes), strict);
        // Read no more than the send still has room for: a file past it is
        // told from its first piece's size, as one past the line's most.
        let read_most = most.min(room);
        let files = self.files.get().ok_or_else(|| NotAttached::Refused("this hub reads no files on its machines yet".into()))?;
        let (name, bytes) = match files.thread_file(&self.record, thread, path, contact, read_most).await {
            Ok(read) => read,
            // Too large for the channel, or for what is left of the send:
            // told from the size its machine gave, before any more of it
            // was read.
            Err(crate::files::FileError::Said(why)) if over_most(&why) => {
                let past = if read_most < most { format!("past what one send carries: {why}") } else { format!("too large for {channel}: {why}") };
                return Err(NotAttached::ByPath { size: None, why: past });
            }
            // What the machine said goes back to a contact's conversation
            // in plain words alone, never naming the machine's folders.
            Err(crate::files::FileError::Machine(_)) if contact => return Err(NotAttached::Refused(format!("{path} could not be read from this conversation's folder"))),
            Err(why) => return Err(NotAttached::Refused(format!("{path} could not be sent: {why}"))),
        };
        // Its type is its bytes', whatever its name says.
        let mime = pill_files::ingest::sniff(&bytes[..bytes.len().min(1 << 20)], Some(&name));
        if let Some(caps) = caps {
            if !caps.limits.takes_mime(mime) {
                return Err(NotAttached::Refused(format!("{path} is {mime}, which {channel} does not carry")));
            }
            let kind = match pill_files::ingest::class_of(mime) {
                pill_proto::AttachmentClass::Image => PartKind::Image,
                pill_proto::AttachmentClass::Audio if mime == "audio/x-caf" => PartKind::VoiceNote,
                _ => PartKind::File,
            };
            if !caps.send.contains(&kind) {
                return Err(NotAttached::ByPath { size: Some(bytes.len() as u64), why: format!("{channel} does not send {}", kind.as_str()) });
            }
        }
        Ok(ThreadFileRead { path: path.to_owned(), name, bytes, most })
    }

    /// The files an ask shows that are named by a path where its thread
    /// runs (`ask.raise`, `ask.update`: a `media` block, a gallery's items,
    /// a small page's `path`, inside a comparison too, on the ask, a part or
    /// an option; and a `picture` or `file` it brings), read from there now
    /// and kept with the ask ([`crate::attachments::keep_ask_bytes`]), so
    /// it still shows them once they are gone from there (a cloud sandbox
    /// stopped, a scratch folder cleaned up, a machine away). The command
    /// keeps the paths its caller sent; what was kept rides with it
    /// (`kept_media`, the hub's alone: whatever a caller sends there is
    /// dropped), and the record names each path as the attachment it is
    /// kept as (`AskRaise::with_kept_media`). So a command told again is the
    /// same command ([`Command::as_sent`]): one the record took already is
    /// answered as it was, nothing read again.
    ///
    /// What it names of what the hub keeps already is checked first,
    /// whoever sends it (a thread, the member), so an ask never goes out
    /// showing nothing: a `sha256:` picture is one the hub keeps
    /// ([`crate::pictures`], never a wiki asset's or a deliverable's hash),
    /// a `pill-att://` file one it still has here that the sender may show
    /// and the ask's thread may be shown ([`WayIn::ask_attachments_checked`]),
    /// and a wiki's picture (`pill-wiki-asset://`) one of a wiki the sender
    /// reads ([`WayIn::ask_wiki_assets`]), which is then kept with the ask
    /// as a file is. All of it before a byte is kept.
    ///
    /// Its paths are read only for the thread whose ask it is (one raising
    /// or updating another thread's ask leaves its paths as they are: they
    /// name that thread's files, which are never read for another), only
    /// once the ask's own
    /// checks hold (its blocks and what it brings, as the record checks
    /// them), and at most [`ASK_FILES_MOST`] files and [`ASK_BYTES_MOST`]
    /// bytes a command. A path named twice is read and kept once.
    ///
    /// What could not be read refuses the ask, in words naming the path,
    /// rather than raising one that shows nothing: always for a thread in a
    /// cloud sandbox (its own, or a helper's over another's: its files go
    /// with it), whose sandbox away refuses it before anything is read; on a
    /// machine, unless the machine is away (the rest then left unread, as
    /// it is) or the file is larger than one file kept may be
    /// ([`crate::attachments::UPLOAD_MOST`]), when the path is left as it
    /// was, read from there as before. A hub reading no files keeps none.
    /// A thread in a cloud sandbox is one by its row (a turn of its own ran
    /// or runs there), any binding of its own in any state, or a helper's
    /// run over another's link; its sandbox going between two reads refuses
    /// the ask before the next. What it brings by a path the hub never reads
    /// (a `file://` address, a link to a local path) refuses it too, the
    /// caller told how to bring it ([`LocalAttachment`]); on a machine it is
    /// left as it was.
    /// Gives back the files kept, for the caller to forget should the
    /// record not take the command as new; refused partway, those kept so
    /// far are forgotten here.
    ///
    /// On the heap, as `apply_now` is: `apply_now` awaits it.
    fn keep_ask_media<'a>(&'a self, id: &'a str, actor: &'a Actor, command: &'a mut Command) -> OnHeap<'a, Result<Vec<pill_proto::AttachmentId>, Rejected>> {
        Box::pin(self.keep_ask_media_unboxed(id, actor, command))
    }

    /// Call only through `keep_ask_media`, which keeps this future on the
    /// heap.
    async fn keep_ask_media_unboxed(&self, id: &str, actor: &Actor, command: &mut Command) -> Result<Vec<pill_proto::AttachmentId>, Rejected> {
        // The hub's alone, from whoever sends it.
        match command {
            Command::AskRaise(raise) => {
                raise.kept_media.clear();
                // The project an ask on no thread and no item is raised in
                // is the hub's alone too (`AskRaise::project`): dropped from
                // any other caller, as the record refuses it from them.
                if !matches!(actor, Actor::Hub) {
                    raise.project = None;
                }
            }
            Command::AskUpdate(update) => update.kept_media.clear(),
            _ => return Ok(Vec::new()),
        }
        // What it names of what the hub keeps already, whoever sends it.
        let refs = ask_kept_refs(command);
        // The thread sending it, whose own files it may name by their paths.
        let reader = match (actor, self.files.get(), self.stores.get()) {
            (Actor::Thread { thread }, Some(files), Some(_)) => Some((thread, files)),
            _ => None,
        };
        let mut wanted = if reader.is_some() { ask_files_wanted(command) } else { Vec::new() };
        // What it brings by a path the hub never reads (a `file://` address,
        // or a link to a local path): refused below for a thread in a cloud
        // sandbox, where that path goes with it. Looked for first, so an ask
        // naming no such path and no file reads nothing more.
        let mut local = reader.and_then(|_| local_attachment(command));
        if refs.is_empty() && wanted.is_empty() && local.is_none() {
            return Ok(Vec::new());
        }
        // Told again: the record answers as it did the first time, from what
        // it kept then; nothing is read again.
        if self.recorded(id).await? {
            return Ok(Vec::new());
        }
        // Checked as the record checks it, before a byte is read.
        check_ask_files(command).map_err(Rejected::invalid)?;
        // The thread whose ask it is.
        let whose = match &*command {
            Command::AskRaise(raise) => raise.thread.clone().or_else(|| made_in_of(actor)),
            Command::AskUpdate(update) => {
                let ask = update.ask.clone();
                self.record.read(move |store| Ok(store.find::<pill_proto::Ask>(ask.as_str())?.and_then(|a| a.thread))).await.map_err(failed)?
            }
            _ => None,
        };
        // The ask's own thread's files alone.
        let reader = reader.filter(|(thread, _)| whose.as_ref() == Some(*thread));
        if reader.is_none() {
            wanted.clear();
            local = None;
        }
        // What it names of what the hub keeps, before a byte is kept.
        self.ask_pictures_checked(&refs.pictures).await?;
        self.ask_attachments_checked(actor, whose.as_ref(), command, &refs.attachments).await?;
        let assets = self.ask_wiki_assets(actor, whose.as_ref(), &refs.wiki_assets).await?;
        if wanted.len() + assets.len() > ASK_FILES_MOST {
            return Err(Rejected::invalid(format!("an ask keeps at most {ASK_FILES_MOST} files it names by their paths, wiki pictures counted, at once; this one names {}: show fewer, or keep some as attachments first", wanted.len() + assets.len())));
        }
        let (kept_now, kept) = match reader {
            Some((thread, files)) if !wanted.is_empty() || local.is_some() => self.keep_ask_thread_files(actor, thread, files, wanted, local, &assets).await?,
            _ => self.keep_ask_wiki_assets(&assets).await?,
        };
        match command {
            Command::AskRaise(raise) => raise.kept_media = kept,
            Command::AskUpdate(update) => update.kept_media = kept,
            _ => {}
        }
        Ok(kept_now)
    }

    /// The files an ask's own thread names by their paths, read where it
    /// runs and kept with the ask, after the wikis' pictures it names
    /// (`assets`): kept together or not at all
    /// ([`WayIn::keep_ask_media`]).
    async fn keep_ask_thread_files(&self, actor: &Actor, thread: &ThreadId, files: &crate::files::Files, wanted: Vec<(AskFile, Option<String>)>, local: Option<LocalAttachment>, assets: &[AskWikiAsset]) -> Result<KeptForAsk, Rejected> {
        let Some(stores) = self.stores.get() else { return self.keep_ask_wiki_assets(assets).await };
        let sender = self.sender_of(actor).await;
        let own_only = matches!(sender, crate::attachments::Sender::Contact(_));
        // Kept as it sends, in no project for a straddler.
        let sender = self.keep_sender_of(actor, &sender).await;
        // A thread in a cloud sandbox: its own (its row says so, or it has a
        // link of its own), or a helper's run over another's link. What it
        // names goes with that sandbox; one whose link is not there now is
        // refused before anything is read (never read on another machine).
        let of = thread.clone();
        // A thread on a machine of its own reads there, whatever sandbox
        // binding it keeps asleep from before it moved (as `thread_file`
        // reads it: a sandbox's link only for a thread on no machine).
        // Its row says so once a turn of its own ran in one, or as the turn
        // running now was placed in one (`turn_in_sandbox`), before the
        // provider it ran at is noted.
        let (has_node, row_says) = self
            .record
            .read(move |store| {
                Ok(store
                    .find::<pill_proto::Thread>(of.as_str())?
                    .map_or((false, false), |row| (row.node.is_some(), row.node.is_none() && (row.sandbox_provider.is_some() || row.turn_in_sandbox))))
            })
            .await
            .map_err(failed)?;
        let links = self.places.sandbox_links()?;
        let links = links.as_ref();
        let link = if has_node { None } else { links.and_then(|links| links.thread_link(thread)) };
        // Any binding of its own counts, in whatever state (one going or
        // gone too, before its row says where its turns ran), as
        // `files_to_promote` counts it: never read on another machine in
        // its place, nor its path left raw for a machine away.
        let bound = links.is_some_and(|links| links.binding(thread).is_some());
        let sandboxed = !has_node && (row_says || bound || link.is_some() || links.is_some_and(|links| links.helps_in_sandbox(thread)));
        if let Some(local) = local.as_ref().filter(|_| sandboxed) {
            return Err(Rejected::invalid(local.refused()));
        }
        if wanted.is_empty() {
            return self.keep_ask_wiki_assets(assets).await;
        }
        if sandboxed && !link.as_ref().is_some_and(|link| self.outbox.connected(&link.link)) {
            let first = wanted.first().map(|(want, _)| want.path.as_str()).unwrap_or_default();
            return Err(Rejected::invalid(ask_file_unread(first, true, own_only, &crate::files::FileError::Machine(crate::files::SANDBOX_AWAY.into()))));
        }
        let now = self.clock.now();
        let (mut kept_now, mut kept) = self.keep_ask_wiki_assets(assets).await?;
        let mut bytes_kept: u64 = assets.iter().map(|one| one.asset.size).sum();
        for (want, declared) in wanted {
            // Its sandbox still there before each read: one going since is
            // never read past, on any other machine; what it kept so far is
            // let go.
            if sandboxed && !self.sandbox_reachable(thread) {
                self.forget_kept(stores, &kept_now).await;
                return Err(Rejected::invalid(ask_file_unread(&want.path, true, own_only, &crate::files::FileError::Machine(crate::files::SANDBOX_AWAY.into()))));
            }
            let most = if want.page { ASK_PAGE_MOST } else { crate::attachments::UPLOAD_MOST };
            let read = match files.thread_file(&self.record, thread, &want.path, own_only, most).await {
                Ok((name, bytes)) if want.page && std::str::from_utf8(&bytes).is_err() => Err(crate::files::FileError::Said(format!("{name} is not a page of text"))),
                read => read,
            };
            let (name, bytes) = match read {
                Ok(read) => read,
                Err(why) => match when_unread(sandboxed, &why) {
                    // Its machine away: neither is any other file it names
                    // there, left as they are, none waited for.
                    Unread::Left if why.machine_away() => break,
                    Unread::Left => continue,
                    Unread::Refused => {
                        self.forget_kept(stores, &kept_now).await;
                        return Err(Rejected::invalid(ask_file_unread(&want.path, sandboxed, own_only, &why)));
                    }
                },
            };
            bytes_kept += bytes.len() as u64;
            if bytes_kept > ASK_BYTES_MOST {
                self.forget_kept(stores, &kept_now).await;
                return Err(Rejected::invalid(format!(
                    "an ask keeps at most {} of the files it names by their paths, wiki pictures counted, at once; with {} it is past that: show fewer, or smaller ones",
                    crate::attachments::size_words(ASK_BYTES_MOST),
                    want.path
                )));
            }
            // Kept once the call is begun ([`crate::record::begin_call`]):
            // an ask that keeps no file, or is refused before it keeps one,
            // stays cancellable while it waits for the writer.
            crate::record::begin_call().await;
            let (keep_in, sender, made_in) = (stores.clone(), sender.clone(), thread.clone());
            let stored = tokio::task::spawn_blocking(move || crate::attachments::keep_ask_bytes(&keep_in, &bytes, Some(&name), declared.as_deref(), &sender, Some(&made_in), now, most)).await;
            let why = match stored {
                Ok(Ok(meta)) => {
                    kept_now.push(meta.id.clone());
                    kept.push(pill_proto::command::KeptAskMedia { path: want.path, page: want.page, attachment: meta.id, name: meta.name, mime: meta.mime });
                    continue;
                }
                Ok(Err(why)) => why,
                Err(why) => why.to_string(),
            };
            // In the hub's own words, never its folders.
            eprintln!("pill-hub: {} could not be kept with an ask: {why}", want.path);
            self.forget_kept(stores, &kept_now).await;
            return Err(Rejected::Failed { error: format!("{} could not be kept with the ask: the hub could not store it", want.path) });
        }
        Ok((kept_now, kept))
    }

    /// Each `sha256:` picture an ask names is one the hub keeps
    /// (`picture.upload`): anything else (a wiki asset's or a deliverable's
    /// hash, one never uploaded) would show nothing, and refuses the ask.
    async fn ask_pictures_checked(&self, named: &[String]) -> Result<(), Rejected> {
        if named.is_empty() {
            return Ok(());
        }
        let (pictures, asked) = (self.pictures.clone(), named.to_vec());
        let missing = tokio::task::spawn_blocking(move || asked.into_iter().find(|at| pictures.get(at).is_none())).await.map_err(failed)?;
        match missing {
            None => Ok(()),
            Some(at) => Err(Rejected::invalid(format!(
                "{} is not a picture this hub keeps: `sha256:` names only what `picture_upload` answered (icons and pictures up to 1 MiB), never the hash of a wiki asset or a deliverable. {ASK_SHOWS_INSTEAD}",
                echoed(&at)
            ))),
        }
    }

    /// Each kept file an ask names (`pill-att://`, or the bare `att_…` a
    /// picture or a file it brings may) is one the hub still has here (a
    /// plain file in its uploads folder, never one kept on another machine)
    /// that its sender may show: a thread only what it reads by its id
    /// itself ([`crate::visual_render`]'s `shown_in`: its sender's own, and
    /// never one across a project's or a sealed compartment's wall), or
    /// what its own ask shows already; the member and the hub any; anyone
    /// else (a View, a routine) none, as `attachment.picture` answers them
    /// none. And one the ask's thread (`whose`) may be shown, as the app
    /// asks for it there. All refused in the same words, so nothing says a
    /// file it may not show is there. A hub that keeps no files has none of
    /// them.
    async fn ask_attachments_checked(&self, actor: &Actor, whose: Option<&ThreadId>, command: &Command, named: &[String]) -> Result<(), Rejected> {
        use crate::attachments::Sender;
        if named.is_empty() {
            return Ok(());
        }
        let refused = |at: &str| Rejected::invalid(format!("{} is not a file this hub keeps that this ask may show. {ASK_SHOWS_INSTEAD}", echoed(at)));
        let Some(stores) = self.stores.get() else { return Err(refused(&named[0])) };
        let mut ids: Vec<pill_proto::AttachmentId> = Vec::new();
        for at in named {
            match kept_file_named(at) {
                Some(id) => ids.push(id),
                None => return Err(refused(at)),
            }
        }
        let sender = match actor {
            Actor::Member { .. } | Actor::Hub => None,
            Actor::Thread { .. } => Some(self.sender_of(actor).await),
            _ => return Err(refused(&named[0])),
        };
        // What its own ask shows now it may leave there (the member may have
        // put a file on it that was never carried to the thread). Only what
        // it shows as a file: what its words name was never checked. Another's
        // ask tells it nothing of what that shows.
        let shown = match (command, actor) {
            (Command::AskUpdate(update), Actor::Thread { thread }) if whose == Some(thread) => self.ask_shows_as_files(update.ask.clone()).await,
            _ => Vec::new(),
        };
        let within = self.ask_shown_as(actor, whose).await?;
        let (uploads, asked, held, by) = (stores.uploads.clone(), ids.clone(), shown.clone(), sender.clone());
        let bad = tokio::task::spawn_blocking(move || {
            asked.iter().position(|id| {
                let kept = crate::attachments::recall(&uploads, id).is_some_and(|meta| meta.runs_at.is_none() && crate::visual_render::kept_file(&uploads, &meta.path).is_ok());
                let sends = held.contains(id) || by.as_ref().is_none_or(|by| crate::attachments::may_send(&uploads, id, by));
                !(kept && sends && within.as_ref().is_none_or(|within| crate::attachments::may_send(&uploads, id, within)))
            })
        })
        .await
        .map_err(failed)?;
        if let Some(at) = bad.and_then(|n| named.get(n)) {
            return Err(refused(at));
        }
        // Past its sender's files, held to the walls it sees past. A
        // contact's conversation shows its own contact's alone, settled above.
        if let (Actor::Thread { thread }, Some(sender)) = (actor, sender.filter(|sender| !matches!(sender, Sender::Contact(_)))) {
            let asked: Vec<pill_proto::AttachmentId> = ids.iter().filter(|id| !shown.contains(id)).cloned().collect();
            if !asked.is_empty() {
                let project = crate::deliverables::kept_project(self, thread, &sender, crate::deliverables::KeptTarget::None).await;
                if let Some(unseen) = crate::deliverables::kept_unseen(self, thread, sender, asked, project).await {
                    let at = ids.iter().position(|id| *id == unseen).and_then(|n| named.get(n));
                    return Err(refused(at.map_or("pill-att://", String::as_str)));
                }
            }
        }
        Ok(())
    }

    /// Whose kept files the app shows in an ask's thread (`whose`): any of
    /// the owner's in a thread of work, a contact's own in their
    /// conversation, any in the owner's assistant. None to hold it to: an
    /// ask on no thread, or on one the record does not hold or the sender
    /// does not see, which the record refuses itself (so nothing here says
    /// what such a thread is).
    async fn ask_shown_as(&self, actor: &Actor, whose: Option<&ThreadId>) -> Result<Option<crate::attachments::Sender>, Rejected> {
        use crate::attachments::Sender;
        let Some(whose) = whose else { return Ok(None) };
        if let Actor::Thread { thread } = actor {
            if thread != whose && crate::deliverables::threads_seen(self, thread, vec![whose.to_string()]).await.is_empty() {
                return Ok(None);
            }
        }
        let of = whose.clone();
        let within = self.record.read(move |store| thread_sender(store, &of)).await.map_err(failed)?;
        Ok(within.map(|sender| if sender.is_work() { Sender::Work(None) } else { sender }))
    }

    /// The wikis' pictures an ask names, each once, with every way it names
    /// it, and whom it is kept for ([`WayIn::keep_ask_wiki_assets`]). Each
    /// is one the record lets its sender read
    /// ([`pill_record::SqliteStore::wiki_asset`]), asked of the very wiki
    /// that keeps it, so the wiki matrix decides: a thread its own
    /// project's alone (none for one that straddles a sealed wall), a
    /// contact's conversation the contacts' its mode reads, the owner's
    /// assistant any contact's it reaches, the member and the hub any; a
    /// View or a routine none. One it may not read, one not there and one
    /// whose bytes are gone are refused in the same words.
    async fn ask_wiki_assets(&self, actor: &Actor, whose: Option<&ThreadId>, named: &[String]) -> Result<Vec<AskWikiAsset>, Rejected> {
        use crate::attachments::Sender;
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let refused = no_wiki_picture;
        if self.stores.get().is_none() {
            return Err(refused(&named[0]));
        }
        let (who, asked) = (actor.clone(), named.to_vec());
        let found = self
            .record
            .read(move |store| {
                let mut found: Vec<(pill_proto::WikiAsset, Vec<String>)> = Vec::new();
                for at in asked {
                    let Some(id) = pill_proto::wiki::wiki_asset_of_uri(&at) else { return Ok(Err(at)) };
                    if let Some((_, names)) = found.iter_mut().find(|(asset, _)| asset.id == id) {
                        names.push(at);
                        continue;
                    }
                    let Some(row) = store.find::<pill_proto::WikiAsset>(id.as_str())? else { return Ok(Err(at)) };
                    let args = pill_proto::wiki::WikiAssetReadArgs { project: row.project, contact: row.contact, asset: id.to_string(), ..Default::default() };
                    match store.wiki_asset(&who, &args) {
                        Ok(asset) => found.push((asset, vec![at])),
                        Err(pill_record::StoreError::Refused(_)) => return Ok(Err(at)),
                        Err(other) => return Err(other),
                    }
                }
                Ok(Ok(found))
            })
            .await
            .map_err(failed)?
            .map_err(|at| refused(&at))?;
        let (store, places) = (self.wiki_assets.clone(), found.iter().map(|(asset, _)| asset.at.clone()).collect::<Vec<_>>());
        let gone = tokio::task::spawn_blocking(move || places.iter().position(|at| !store.has(at))).await.map_err(failed)?;
        if let Some((_, names)) = gone.and_then(|n| found.get(n)) {
            return Err(refused(&names[0]));
        }
        let bytes: u64 = found.iter().map(|(asset, _)| asset.size).sum();
        if bytes > ASK_BYTES_MOST {
            return Err(Rejected::invalid(format!(
                "an ask keeps at most {} of the wiki pictures and files it names at once; its wiki pictures alone are {}: show fewer, or smaller ones",
                crate::attachments::size_words(ASK_BYTES_MOST),
                crate::attachments::size_words(bytes)
            )));
        }
        // A thread's: kept as the file it would keep, which it read. The
        // member's and the hub's: held to the wiki that keeps it, whatever
        // thread the ask is on, so naming a project's picture on another's
        // ask shows it there to the member alone, as a kept file he names
        // is ([`WayIn::ask_attachments_checked`]), and never carries it to
        // that thread's project, nor makes it a contact's own.
        let kept_as = match actor {
            Actor::Thread { .. } => {
                let sender = self.sender_of(actor).await;
                Some(self.keep_sender_of(actor, &sender).await)
            }
            _ => None,
        };
        let made_in = made_in_of(actor).or_else(|| whose.cloned());
        // Nor kept where the app would not show it in the ask's thread (a
        // project's, or another contact's, in a contact's conversation).
        let within = self.ask_shown_as(actor, whose).await?;
        let mut assets = Vec::with_capacity(found.len());
        for (asset, names) in found {
            let sender = kept_as.clone().unwrap_or_else(|| match &asset.contact {
                Some(contact) => Sender::Contact(contact.to_string()),
                None => Sender::Work(asset.project.clone()),
            });
            if within.as_ref().is_some_and(|within| *within != Sender::Owner && crate::attachments::owner_tag(within) != crate::attachments::owner_tag(&sender)) {
                return Err(refused(&names[0]));
            }
            assets.push(AskWikiAsset { asset, names, sender, made_in: made_in.clone() });
        }
        Ok(assets)
    }

    /// Keeps the wikis' pictures an ask names with it, as the files it names
    /// are ([`crate::attachments::keep_ask_bytes`]): so the ask still shows
    /// each once its wiki lets go of it, and any client shows it as it does
    /// any other kept file. One not kept: none is, and the ask is refused;
    /// one whose bytes are not what its wiki kept (changed on the disk, or
    /// gone since it was looked for) in the words of one not there.
    async fn keep_ask_wiki_assets(&self, assets: &[AskWikiAsset]) -> Result<KeptForAsk, Rejected> {
        let (mut kept_now, mut kept) = (Vec::new(), Vec::new());
        let Some(stores) = self.stores.get() else { return Ok((kept_now, kept)) };
        let now = self.clock.now();
        // Kept once the call is begun ([`crate::record::begin_call`]), as the
        // files an ask names by their paths are.
        if !assets.is_empty() {
            crate::record::begin_call().await;
        }
        for one in assets {
            let (store, keep_in, wanted) = (self.wiki_assets.clone(), stores.clone(), one.clone());
            let stored = tokio::task::spawn_blocking(move || {
                let AskWikiAsset { asset, sender, made_in, .. } = wanted;
                let read = store.get(&asset.at)?;
                Some(crate::attachments::keep_ask_bytes(&keep_in, &read.bytes, Some(&asset.filename), Some(read.media_type), &sender, made_in.as_ref(), now, crate::attachments::UPLOAD_MOST))
            })
            .await;
            let why = match stored {
                Ok(None) => {
                    self.forget_kept(stores, &kept_now).await;
                    return Err(no_wiki_picture(&one.names[0]));
                }
                Ok(Some(Ok(meta))) => {
                    kept_now.push(meta.id.clone());
                    kept.extend(one.names.iter().map(|name| pill_proto::command::KeptAskMedia { path: name.clone(), page: false, attachment: meta.id.clone(), name: meta.name.clone(), mime: meta.mime.clone() }));
                    continue;
                }
                Ok(Some(Err(why))) => why,
                Err(why) => why.to_string(),
            };
            // In the hub's own words, never its folders.
            eprintln!("pill-hub: wiki asset {} could not be kept with an ask: {why}", one.asset.id);
            self.forget_kept(stores, &kept_now).await;
            return Err(Rejected::Failed { error: format!("{} could not be kept with the ask: the hub could not store it", echoed(&one.names[0])) });
        }
        Ok((kept_now, kept))
    }

    /// What the ask an `ask.update` changes shows now of the files kept
    /// for asks (`pill-att://`, [`crate::attachments::kept_refs_in`]); none
    /// for any other command, or on a hub that keeps no files.
    async fn ask_shown_before(&self, command: &Command) -> Vec<pill_proto::AttachmentId> {
        let Command::AskUpdate(update) = command else { return Vec::new() };
        if self.stores.get().is_none() {
            return Vec::new();
        }
        self.ask_shows(update.ask.clone()).await
    }

    /// The kept files an ask shows as files: in its blocks, its parts' and
    /// their options', and among the pictures and files it brings, each of
    /// which was checked as it was put there
    /// ([`WayIn::ask_attachments_checked`]). Never one its words name (a
    /// title, a reason, a quote, code, a link), which anyone may write; so
    /// this, not [`WayIn::ask_shows`], says what its thread may leave on it.
    async fn ask_shows_as_files(&self, ask: pill_proto::AskId) -> Vec<pill_proto::AttachmentId> {
        let named = self.record.read_fast(move |store| Ok(store.find::<pill_proto::Ask>(ask.as_str())?.map(|mut ask| ask.files_mut().kept_refs().attachments))).await;
        named.ok().flatten().unwrap_or_default().iter().filter_map(|at| kept_file_named(at)).collect()
    }

    /// What an ask names of the files the hub keeps, anywhere in its row
    /// (its words too), read by its key; none when it cannot be read. For
    /// letting files go alone, where naming one too many only keeps it:
    /// never for what a thread may show ([`WayIn::ask_shows_as_files`]).
    async fn ask_shows(&self, ask: pill_proto::AskId) -> Vec<pill_proto::AttachmentId> {
        let row = self.record.read_fast(move |store| Ok(store.find::<pill_proto::Ask>(ask.as_str())?.map(|a| serde_json::to_string(&a).unwrap_or_default()))).await;
        row.ok().flatten().map(|row| crate::attachments::kept_refs_in(&row)).unwrap_or_default()
    }

    /// After an `ask.raise` or `ask.update` the record took as new: the
    /// files kept for asks that the ask showed before (`before`) or that
    /// this command kept (`kept_now`) and that the ask as it is now no
    /// longer shows are noted as dropped
    /// ([`crate::attachments::note_ask_dropped`]): an update that replaced
    /// them, a draft merged into another ask (whose row shows the parts it
    /// brought, never what it brought besides), a raise answered by an ask
    /// already open. Let go only later, once nothing in the record names
    /// them ([`WayIn::sweep_dropped_ask_media`], started here).
    async fn note_ask_media_dropped(&self, command: &Command, output: &pill_proto::Output, before: Vec<pill_proto::AttachmentId>, kept_now: &[pill_proto::AttachmentId]) {
        let Some(stores) = self.stores.get() else { return };
        let mut candidates = before;
        for id in kept_now {
            if !candidates.contains(id) {
                candidates.push(id.clone());
            }
        }
        if !candidates.is_empty() {
            let shown = match (command, output) {
                (Command::AskUpdate(update), _) => self.ask_shows(update.ask.clone()).await,
                (Command::AskRaise(_), pill_proto::Output::Raised { ask }) => serde_json::to_string(ask).map(|row| crate::attachments::kept_refs_in(&row)).unwrap_or_default(),
                _ => Vec::new(),
            };
            let dropped: Vec<pill_proto::AttachmentId> = candidates.into_iter().filter(|id| !shown.contains(id)).collect();
            if !dropped.is_empty() {
                let (root, now) = (stores.uploads.clone(), self.clock.now());
                let _ = tokio::task::spawn_blocking(move || crate::attachments::note_ask_dropped(&root, &dropped, now)).await;
            }
        }
        self.later(|me| async move {
            me.sweep_dropped_ask_media().await;
        });
    }

    /// Lets go of the files kept for asks that were noted as dropped at
    /// least [`crate::attachments::ASK_DROPPED_GRACE`] ago that nothing
    /// names now: no row of the record
    /// ([`pill_record::SqliteStore::attachments_named`]: any ask open,
    /// answered, withdrawn or merged, any other row), no transcript
    /// ([`Transcripts::attachments_named`]), no text a deliverable keeps as
    /// a file ([`crate::attachments::kept_text_names`]), and no message or
    /// answer that carried it ([`crate::attachments::carried`]). Read first
    /// on the shared readers; then, on the record's writer between
    /// commands ([`Record::maintain`]), what was written since is read
    /// again and only then is anything let go, so nothing written between
    /// the two is missed. Nothing is let go when any of it cannot be read,
    /// or the record is frozen; and the next sweep then waits
    /// [`crate::attachments::ASK_SWEEP_BACKOFF`], so a failing look is not
    /// run again for every ask raised or updated. One sweep at a time:
    /// asked for while one runs, or while it waits, it does nothing. Gives
    /// back the ids let go.
    pub async fn sweep_dropped_ask_media(&self) -> Vec<pill_proto::AttachmentId> {
        /// Holds the one sweep, let go however it ends.
        struct Sweeping<'a>(&'a std::sync::atomic::AtomicBool);
        impl Drop for Sweeping<'_> {
            fn drop(&mut self) {
                self.0.store(false, std::sync::atomic::Ordering::Release);
            }
        }
        let Some(stores) = self.stores.get() else { return Vec::new() };
        if self.ask_sweeping.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return Vec::new();
        }
        let _sweeping = Sweeping(&self.ask_sweeping);
        let now = self.clock.now();
        let failed_at = *self.ask_sweep_failed_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if failed_at.is_some_and(|at| now.saturating_sub(at) < crate::attachments::ASK_SWEEP_BACKOFF) {
            return Vec::new();
        }
        let swept = self.sweep_dropped_ask_media_now(stores, now).await;
        let mut failed = self.ask_sweep_failed_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match swept {
            Ok(gone) => {
                *failed = None;
                gone
            }
            Err(why) => {
                eprintln!("pill-hub: the files an ask stopped showing were not swept: {why}");
                *failed = Some(now);
                Vec::new()
            }
        }
    }

    /// One sweep ([`WayIn::sweep_dropped_ask_media`]), as of `now`: the ids
    /// let go, or why nothing was.
    async fn sweep_dropped_ask_media_now(&self, stores: &crate::attachments::Stores, now: pill_proto::Millis) -> Result<Vec<pill_proto::AttachmentId>, String> {
        fn add(named: &mut Vec<pill_proto::AttachmentId>, more: Vec<pill_proto::AttachmentId>) {
            for id in more {
                if !named.contains(&id) {
                    named.push(id);
                }
            }
        }
        let root = stores.uploads.clone();
        let due = tokio::task::spawn_blocking(move || crate::attachments::ask_dropped_due(&root, now)).await.map_err(|why| why.to_string())?;
        if due.is_empty() {
            return Ok(Vec::new());
        }
        // The record, as of one revision.
        let among = due.clone();
        let first = self.record.read(move |store| store.attachments_named(&among)).await.map_err(|why| format!("the record could not be read: {why}"))?;
        let mut named = first.named.clone();
        // The transcripts, with everything handed in written first.
        self.transcripts.flush().await;
        let (transcripts, among) = (self.transcripts.clone(), due.clone());
        let (found, seen) = tokio::task::spawn_blocking(move || transcripts.attachments_named(&among)).await.map_err(|why| why.to_string())??;
        add(&mut named, found);
        // The text the deliverables keep as files.
        let (root, files, among) = (stores.uploads.clone(), first.content_files.clone(), due.clone());
        add(&mut named, tokio::task::spawn_blocking(move || crate::attachments::kept_text_names(&root, &files, &among)).await.map_err(|why| why.to_string())??);
        // Last, between commands: what was written since, then let go.
        self.transcripts.flush().await;
        let (root, transcripts) = (stores.uploads.clone(), self.transcripts.clone());
        self.record
            .maintain(move |store| {
                let since = store.attachments_named_since(&due, &first)?;
                add(&mut named, since.named);
                let files: Vec<pill_proto::AttachmentId> = since.content_files.into_iter().filter(|id| !first.content_files.contains(id)).collect();
                let more = transcripts.attachments_named_since(&due, &seen).and_then(|found| crate::attachments::kept_text_names(&root, &files, &due).map(|kept| (found, kept)));
                Ok(more.map(|(found, kept)| {
                    add(&mut named, found);
                    add(&mut named, kept);
                    crate::attachments::sweep_ask_dropped(&root, &due, &named, now)
                }))
            })
            .await
            .map_err(|why| format!("the record could not be read: {why}"))?
    }

    /// Forgets files a send kept, off the runtime.
    async fn forget_kept(&self, stores: &crate::attachments::Stores, ids: &[pill_proto::AttachmentId]) {
        if ids.is_empty() {
            return;
        }
        let (root, ids) = (stores.uploads.clone(), ids.to_vec());
        let _ = tokio::task::spawn_blocking(move || ids.iter().for_each(|id| crate::attachments::forget(&root, id))).await;
    }

    /// The files a thread's `thread.send_attached` names by their paths
    /// where it runs (`files`, or inline as `[[pill:file::<path>]]`, or on
    /// the node of the cloud sandbox it runs in), read there and kept by the
    /// hub as the sender's, durably as an ask's files are
    /// ([`crate::attachments::keep_ask_bytes`]: never pruned while a message
    /// waits), so the receiving thread is given each as a file the hub keeps
    /// (`att_…`): put in `promoted_files`, and their ids answered for
    /// [`WayIn::apply_now`] to let go of should the record not take the
    /// message as new.
    ///
    /// Which are read, and where ([`WayIn::files_to_promote`]): the member's
    /// files and a file on a paired machine stay node files, read there by
    /// their paths; one on another thread's cloud sandbox is refused, never
    /// read. Told again under an id the record took, nothing is read: the
    /// record answers as it did. A contact's conversation sends no such
    /// message (the record refuses it): nothing is read for it.
    ///
    /// A thread in a cloud sandbox: its files go with the sandbox, so every
    /// one is kept or the message refused (its sandbox away or going, a file
    /// missing, empty, too large or past what one message keeps), and what it
    /// kept so far let go. A thread on a machine: one too large, past what
    /// one message keeps, or on a machine away is left a node file, as before
    /// ([`when_unread`]); anything else unread refuses it.
    ///
    /// On the heap, as `apply_now` is: `apply_now` awaits it.
    fn promote_files<'a>(&'a self, id: &'a str, actor: &'a Actor, command: &'a mut Command) -> OnHeap<'a, Result<Vec<pill_proto::AttachmentId>, Rejected>> {
        Box::pin(self.promote_files_unboxed(id, actor, command))
    }

    /// Call only through `promote_files`, which keeps this future on the
    /// heap.
    async fn promote_files_unboxed(&self, id: &str, actor: &Actor, command: &mut Command) -> Result<Vec<pill_proto::AttachmentId>, Rejected> {
        let Command::ThreadSendAttached(send) = command else { return Ok(Vec::new()) };
        // The hub's alone, from whoever sends it.
        send.promoted_files.clear();
        let Actor::Thread { thread } = actor else { return Ok(Vec::new()) };
        let wanted = send.wanted();
        if wanted.files.is_empty() {
            return Ok(Vec::new());
        }
        let sender = self.sender_of(actor).await;
        if matches!(sender, crate::attachments::Sender::Contact(_)) {
            return Ok(Vec::new());
        }
        let (Some(files), Some(stores)) = (self.files.get(), self.stores.get().cloned()) else { return Ok(Vec::new()) };
        // Told again: the record answers as it did the first time, from what
        // it kept then; nothing is read again.
        if self.recorded(id).await? {
            return Ok(Vec::new());
        }
        // Whether the thread it goes to is there, or one it may not see, is
        // the record's to say, alike for both: read first, never told here.
        let to_keep = self.files_to_promote(thread, &wanted.files).await?;
        if to_keep.files.is_empty() {
            return Ok(Vec::new());
        }
        let sandboxed = to_keep.sandboxed;
        if sandboxed && to_keep.files.len() > PROMOTED_FILES_MOST {
            return Err(Rejected::invalid(format!(
                "a message keeps at most {PROMOTED_FILES_MOST} files it names by their paths at once; this one names {}: send the rest in another message",
                to_keep.files.len()
            )));
        }
        let now = self.clock.now();
        let mut kept_now: Vec<pill_proto::AttachmentId> = Vec::new();
        let mut promoted: Vec<pill_proto::attach::PromotedFile> = Vec::new();
        let mut bytes_kept: u64 = 0;
        for file in to_keep.files {
            // Past what one message keeps: a thread on a machine leaves the
            // rest node files; a sandbox's are refused.
            let room = PROMOTED_BYTES_MOST.saturating_sub(bytes_kept);
            if promoted.len() >= PROMOTED_FILES_MOST || room == 0 {
                if sandboxed {
                    self.forget_kept(&stores, &kept_now).await;
                    return Err(Rejected::invalid(format!(
                        "a message keeps at most {} of the files it names by their paths at once; with {} it is past that: send the rest in another message",
                        crate::attachments::size_words(PROMOTED_BYTES_MOST),
                        file.path
                    )));
                }
                break;
            }
            // Its sandbox still there before each read: one going since is
            // never read past, on any other machine.
            if sandboxed && !self.sandbox_reachable(thread) {
                self.forget_kept(&stores, &kept_now).await;
                return Err(Rejected::invalid(promoted_unread(&file.path, true, &crate::files::FileError::Machine(crate::files::SANDBOX_AWAY.into()))));
            }
            let most = crate::attachments::UPLOAD_MOST.min(room);
            let (name, bytes) = match files.thread_file(&self.record, thread, &file.path, false, most).await {
                Ok(read) => read,
                Err(why) => match when_unread(sandboxed, &why) {
                    // Its machine away: neither is any other file it names
                    // there, left as they are, none waited for.
                    Unread::Left if why.machine_away() => break,
                    Unread::Left => continue,
                    Unread::Refused => {
                        self.forget_kept(&stores, &kept_now).await;
                        return Err(Rejected::invalid(promoted_unread(&file.path, sandboxed, &why)));
                    }
                },
            };
            bytes_kept += bytes.len() as u64;
            let name = match file.name.trim() {
                "" => name,
                named => named.to_owned(),
            };
            // Noted as made in the sending thread, as every file a thread
            // reads to keep is; kept in no project for a straddler.
            let (keep_in, keep_as, made_in) = (stores.clone(), self.keep_sender_of(actor, &sender).await, thread.clone());
            // Kept once the call is begun ([`crate::record::begin_call`]): a
            // message that keeps no file, or is refused before it keeps one,
            // stays cancellable while it waits for the writer.
            crate::record::begin_call().await;
            let kept = tokio::task::spawn_blocking(move || crate::attachments::keep_ask_bytes(&keep_in, &bytes, Some(&name), None, &keep_as, Some(&made_in), now, most)).await;
            let why = match kept {
                Ok(Ok(meta)) => {
                    kept_now.push(meta.id.clone());
                    promoted.push(pill_proto::attach::PromotedFile { file, meta });
                    continue;
                }
                Ok(Err(why)) => why,
                Err(why) => why.to_string(),
            };
            // In the hub's own words, never its folders.
            eprintln!("pill-hub: {} could not be kept with a message: {why}", file.path);
            self.forget_kept(&stores, &kept_now).await;
            return Err(Rejected::Failed { error: format!("{} could not be kept with the message: the hub could not store it", file.path) });
        }
        send.promoted_files = promoted;
        Ok(kept_now)
    }

    /// Whether the cloud sandbox `thread` runs in is there now, its link
    /// connected: what its files are read over, and nothing else.
    fn sandbox_reachable(&self, thread: &ThreadId) -> bool {
        let link = self.places.sandbox_links_here().and_then(|links| links.thread_link(thread));
        link.is_some_and(|link| self.outbox.connected(&link.link))
    }

    /// Which of the files a thread's message to `to` names (`wanted`, each
    /// once) the hub reads where the thread runs and keeps for it
    /// ([`WayIn::promote_files`]), in the order named, and whether it runs in
    /// a cloud sandbox: worked out as [`WayIn::keep_ask_media`] does (its row
    /// says so, a turn of its own having run or running there; any binding
    /// of its own in any state; a link of its own; or a helper run over
    /// another's), and as [`crate::files::Files::thread_file`] reads (a
    /// sandbox only for a thread on no machine of its own).
    ///
    /// Each on no node, and each on the node of the sandbox it runs in now,
    /// is read. One on a machine paired with the hub stays a node file. One
    /// on any other cloud sandbox (another thread's, or one this thread no
    /// longer runs in) is refused; so is any to read for a thread whose
    /// sandbox is away or going, before anything is read: a thread never
    /// reads, or hands on, another's sandbox, nor its owner's machine in
    /// its own sandbox's place.
    async fn files_to_promote(&self, thread: &ThreadId, wanted: &[(pill_proto::attach::FileRef, bool)]) -> Result<ToPromote, Rejected> {
        let named: Vec<pill_proto::NodeId> = wanted.iter().filter_map(|(file, _)| file.node.clone()).collect();
        let of = thread.clone();
        let (has_node, row_says, sandbox_rows) = self
            .record
            .read(move |store| {
                let row = store.find::<pill_proto::Thread>(of.as_str())?;
                // On a machine of its own: read there, whatever sandbox
                // binding it keeps asleep from before it moved.
                let has_node = row.as_ref().is_some_and(|row| row.node.is_some());
                let row_says = row.as_ref().is_some_and(|row| row.node.is_none() && (row.sandbox_provider.is_some() || row.turn_in_sandbox));
                let mut sandboxes = std::collections::HashSet::new();
                for node in named {
                    if store.find::<pill_proto::Node>(node.as_str())?.is_some_and(|row| row.sandbox.is_some()) {
                        sandboxes.insert(node);
                    }
                }
                Ok((has_node, row_says, sandboxes))
            })
            .await
            .map_err(failed)?;
        let links = self.places.sandbox_links()?;
        let links = links.as_ref();
        let link = if has_node { None } else { links.and_then(|links| links.thread_link(thread)) };
        // Any binding of its own counts, in whatever state (one going or
        // gone too, before its row says where its turns ran): never read on
        // another machine in its place.
        let bound = links.is_some_and(|links| links.binding(thread).is_some());
        let sandboxed = !has_node && (row_says || bound || link.is_some() || links.is_some_and(|links| links.helps_in_sandbox(thread)));
        let own = link.as_ref().map(|link| link.link.clone());
        let is_sandbox = |node: &pill_proto::NodeId| sandbox_rows.contains(node) || self.outbox.is_sandbox_link(node) || links.is_some_and(|links| links.provider_of_link(node).is_some());
        let mut files = Vec::with_capacity(wanted.len());
        for (file, _) in wanted {
            match &file.node {
                None => files.push(file.clone()),
                Some(node) if own.as_ref() == Some(node) => files.push(file.clone()),
                Some(node) if is_sandbox(node) => {
                    return Err(Rejected::invalid(format!("{} is on a cloud sandbox this thread does not run in: name a file in its own by its path alone", file.path)));
                }
                Some(_) => {}
            }
        }
        // Its sandbox away or going: refused before anything is read, never
        // read on another machine in its place.
        if let Some(first) = files.first().filter(|_| sandboxed && !link.as_ref().is_some_and(|link| self.outbox.connected(&link.link))) {
            return Err(Rejected::invalid(promoted_unread(&first.path, true, &crate::files::FileError::Machine(crate::files::SANDBOX_AWAY.into()))));
        }
        Ok(ToPromote { files, sandboxed })
    }

    /// Who sends, for the files a send may name: the member, the hub and
    /// the owner's own assistant any; a contact's conversation its
    /// contact's; any other thread the owner's. A thread the record does
    /// not hold, or one not read: the narrowest ([`thread_sender`]).
    pub async fn sender_of(&self, actor: &Actor) -> crate::attachments::Sender {
        sender_in(&self.record, actor).await
    }

    /// [`WayIn::sender_of`], a thread's record that could not be read said
    /// as that, for a caller that tells the two apart.
    pub(crate) async fn sender_read(&self, actor: &Actor) -> Result<crate::attachments::Sender, crate::record::RecordError> {
        sender_read_in(&self.record, actor).await
    }

    /// Who a file read, drawn or kept for `actor` is kept as, from its
    /// sender (`sender`): as it sends, but a thread of work that straddles
    /// a sealed wall (or one the record cannot read) keeps it in no
    /// project, never carried into its open project as it is made
    /// ([`crate::attachments::keep_bytes_in`]): a straddler bridges
    /// nothing, so what it makes is held by its origin note alone
    /// ([`crate::attachments::note_made_in`]), and its own project's
    /// threads (who read only what was carried there) never read it.
    pub(crate) async fn keep_sender_of(&self, actor: &Actor, sender: &crate::attachments::Sender) -> crate::attachments::Sender {
        use crate::attachments::Sender;
        let (Sender::Work(Some(_)), Actor::Thread { thread }) = (sender, actor) else { return sender.clone() };
        let me = thread.clone();
        let straddles = self
            .record
            .read(move |store| match store.find::<pill_proto::Thread>(me.as_str())? {
                Some(row) => store.straddles(&row),
                None => Ok(true),
            })
            .await
            .unwrap_or(true);
        if straddles { Sender::Work(None) } else { sender.clone() }
    }

    /// The tickets a screen reads a file's bytes over HTTP with.
    pub fn file_streams(&self) -> &Arc<crate::file_stream::FileStream> {
        &self.streams
    }

    /// The cloud providers deliverables are linked from and synced with:
    /// Google Workspace over its hosted MCP servers, with the connected
    /// `dev.pill.google-workspace` integration's sign-ins as the record
    /// grants them ([`crate::deliverable_providers::hub_credentials`]),
    /// Notion's and Figma's links. Each deliverable's last sync is kept in
    /// the hub's data folder.
    pub fn deliverable_providers(&self) -> &Arc<crate::deliverable_providers::ProviderService> {
        self.deliverable_providers.get_or_init(|| {
            // Set as the way in is made (`Hub::start`), before anything asks.
            let way = self.me.get().cloned().expect("the way in is shared before its providers are made");
            let credentials = Arc::new(crate::deliverable_providers::hub_credentials::HubProviderCredentials::new(way));
            crate::deliverable_providers::ProviderService::for_hub(&self.trusted, credentials, Some(&self.data))
        })
    }

    /// The derived asset cache, once it is open.
    pub fn derived_assets(&self) -> Option<&Arc<crate::derived_assets::DerivedAssetCache>> {
        self.derived.get()
    }

    /// What became of a send, in the record: all of it went out, or so many
    /// of so many and why the rest did not.
    /// A message's: `to`, where it went, with the provider's ids of what
    /// went out, so the thread may edit or take back its own later.
    async fn said_how_it_went(&self, id: &str, actor: &Actor, channel: &str, to: Option<&pill_proto::ChannelAddress>, sent: &Result<Vec<String>, Unsent>, previews: &[String]) -> Result<(), Rejected> {
        let thread = actor.thread().cloned();
        let (key, command) = match sent {
            Ok(ids) => (
                pill_record::channel_delivered_command(id),
                Command::HubChannelDelivered(pill_proto::command::ChannelDelivered {
                    channel: channel.to_owned(),
                    thread,
                    send: id.to_owned(),
                    sent: ids.len() as u32,
                    to: to.cloned(),
                    ids: if to.is_some() { ids.iter().filter(|id| !id.trim().is_empty()).cloned().collect() } else { Vec::new() },
                    // Each beside its id, a blank id let go with its own.
                    previews: if to.is_some() { ids.iter().zip(previews).filter(|(id, _)| !id.trim().is_empty()).map(|(_, said)| said.clone()).collect() } else { Vec::new() },
                }),
            ),
            Err(failed) => (
                pill_record::channel_send_failed_command(id),
                Command::HubChannelSendFailed(pill_proto::command::ChannelSendFailed {
                    channel: channel.to_owned(),
                    thread,
                    send: id.to_owned(),
                    sent: failed.sent as u32,
                    of: (failed.sent + failed.unsent.len()) as u32,
                    unsent: failed.unsent.clone(),
                    reason: failed.why.clone(),
                    uncertain: failed.uncertain,
                    to: to.cloned(),
                    ids: if to.is_some() { failed.sent_ids.iter().filter(|id| !id.trim().is_empty()).cloned().collect() } else { Vec::new() },
                    // What went out went first, in order: the first previews.
                    previews: if to.is_some() { failed.sent_ids.iter().zip(previews).filter(|(id, _)| !id.trim().is_empty()).map(|(_, said)| said.clone()).collect() } else { Vec::new() },
                }),
            ),
        };
        self.record.hub(key, command).await?;
        // What went out is counted on its line.
        let outbound = match sent {
            Ok(ids) => ids.len(),
            Err(failed) => failed.sent,
        } as u64;
        if outbound > 0 {
            let counted = Command::HubLineCounted(pill_proto::LineCounted { line: channel.to_owned(), outbound });
            if let Err(err) = self.record.hub(format!("line-counted:{id}"), counted).await {
                eprintln!("pill-hub: traffic on {channel} was not counted: {err}");
            }
        }
        Ok(())
    }

    /// A send told again: answered by what the record says became of it.
    /// All of it went out: the first answer. Not in full: what did not.
    /// Nothing said (the hub stopped while it was going out): not known,
    /// and it is not sent again.
    async fn sent_before(&self, id: &str, applied: Applied) -> Result<Applied, Rejected> {
        let channel = match &applied.output {
            pill_proto::Output::ChannelSent { channel, .. }
            | pill_proto::Output::ChannelReacted { channel, .. }
            | pill_proto::Output::ChannelEdited { channel, .. }
            | pill_proto::Output::ChannelUnsent { channel, .. }
            | pill_proto::Output::ChannelLocationRequested { channel, .. } => channel.clone(),
            _ => return Ok(applied),
        };
        let channel = &channel;
        if self.lock(&self.sending).contains(id) {
            return Err(Rejected::Conflict { reason: format!("it is going out on {channel} now; it is not sent twice") });
        }
        let since = pill_proto::Revision(applied.revision.0.saturating_sub(1));
        let send = id.to_owned();
        let became = self.record.read(move |store| store.find_channel_delivery_event(since, &send)).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        match became {
            Some(event) if event.kind == pill_proto::EventKind::ChannelDelivered => {
                // Answered as the first time: with the ids it went out as.
                let mut applied = applied;
                if let pill_proto::Output::ChannelSent { message_ids, .. } = &mut applied.output {
                    *message_ids = serde_json::from_value(event.detail["ids"].clone()).unwrap_or_default();
                }
                Ok(applied)
            }
            Some(event) => {
                let unsent: Vec<String> = serde_json::from_value(event.detail["unsent"].clone()).unwrap_or_default();
                let why = event.detail["reason"].as_str().unwrap_or_default().to_owned();
                let failed = Unsent { sent: event.detail["sent"].as_u64().unwrap_or(0) as usize, unsent, uncertain: recorded_uncertain(&event.detail, &why), why, ..Unsent::default() };
                Err(Rejected::Conflict { reason: failed.told(channel) })
            }
            None => Err(Rejected::Conflict {
                reason: format!("whether it went out on {channel} is not known: the hub stopped while it was being sent. It is not sent again by itself; send it again only if the recipient did not get it"),
            }),
        }
    }

    /// What the hub does first for a channel's commands: `channel.check`
    /// answered here, never applied, and nothing of it written to the
    /// record or the key store, whatever it finds (`Some`); an add or a
    /// change missing a required field refused. A boxed future of its own,
    /// so `apply`'s frame stays small.
    fn channel_first<'a>(&'a self, envelope: &'a mut Envelope) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<Applied>, Rejected>> + Send + 'a>> {
        Box::pin(async move {
            if let Command::ChannelCheck(check) = &mut envelope.command {
                // A thread tries kept secrets alone, each named by a
                // `secret_ref` it reaches, never a value (TP-3); the member
                // pastes values, or names kept ones too.
                let reach = match &envelope.actor {
                    Actor::Member { .. } => None,
                    Actor::Thread { thread } => {
                        // A thread the record knows, never a contact's
                        // conversation: a ghost or a contact's line is
                        // refused as before, nothing read for it.
                        let of = thread.clone();
                        let row = self.record.read(move |store| store.find::<pill_proto::Thread>(of.as_str())).await.map_err(failed)?;
                        if row.is_none_or(|row| row.contact_conversation()) {
                            return Err(Rejected::MembersOnly { command: "channel.check".to_owned() });
                        }
                        // Each check starts a plugin: a thread's are held
                        // to a few a minute (TP-3 Review 1 P2-5).
                        if !thread_check_allowed(thread) {
                            return Err(Rejected::conflict(format!("at most {THREAD_CHECKS_PER_MINUTE} channel checks a minute from one thread: try again shortly")));
                        }
                        Some(thread.clone())
                    }
                    _ => return Err(Rejected::MembersOnly { command: "channel.check".to_owned() }),
                };
                let mut check = std::mem::take(check);
                self.check_secrets_named(reach.as_ref(), &mut check).await?;
                // Said in the hub's log, as a thread's call that starts a
                // plugin with kept secrets: never the values.
                if let Some(thread) = &reach {
                    let named: Vec<&str> = check.secrets.iter().map(|s| s.secret_ref.trim()).filter(|n| !n.is_empty()).collect();
                    eprintln!("pill-hub: audit: thread {thread} checked channel plugin {} (channel {:?}) with kept secrets {named:?}", check.plugin.trim(), check.channel.as_deref().map(str::trim));
                }
                let output = self.channel_check(check, reach).await?;
                return Ok(Some(Applied { revision: self.record.revision(), events: Vec::new(), output, replayed: false }));
            }
            self.required_given(&envelope.command).await?;
            Ok(None)
        })
    }

    /// The secrets a `channel.check` names by `secret_ref`, read into it as
    /// if pasted (in memory only, for the check). From a thread (`reach`):
    /// a value it sends is refused, and each secret named must be one it
    /// reaches ([`WayIn::thread_reaches_kept`]), never one the hub keeps for
    /// itself. A name with a value pasted beside it is refused.
    async fn check_secrets_named(&self, reach: Option<&ThreadId>, check: &mut pill_proto::command::ChannelCheck) -> Result<(), Rejected> {
        for secret in &mut check.secrets {
            let named = secret.secret_ref.trim().to_owned();
            if reach.is_some() && secret.value.is_some() {
                return Err(Rejected::invalid("a thread never sends a channel's secret values: name each kept secret by `secret_ref`"));
            }
            if named.is_empty() {
                continue;
            }
            if secret.value.as_ref().is_some_and(|v| !v.0.trim().is_empty()) {
                return Err(Rejected::invalid("a pasted value and `secret_ref` do not go together"));
            }
            let known = match reach {
                Some(thread) => self.thread_reaches_kept(thread, &named).await?,
                // The member reaches every secret he keeps, but the hub's
                // own: a provider's key, pill-router's, a sign-in's.
                None => pill_proto::ask::secret_name_ok(&named) && !self.hub_keeps(&named)?,
            };
            let value = known.then(|| self.keys.secret(&named)).flatten().map(|(value, _)| value).filter(|value| !value.trim().is_empty());
            let Some(value) = value else {
                return Err(Rejected::invalid(match reach {
                    Some(_) => "each `secret_ref` names a kept secret this thread reaches: raise a `secret` ask for it first",
                    None => "each `secret_ref` names a secret you keep (never one the hub keeps for itself)",
                }));
            };
            secret.value = Some(pill_proto::dictation::PastedKey(value));
        }
        Ok(())
    }

    /// [`WayIn::end_pairing`] for the channel a command removed or moved
    /// to another plugin, boxed, off `apply_now`'s frame.
    fn end_pairing_of<'a>(&'a self, command: &'a Command) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let channel = match command {
                Command::ChannelRemove(on) => on.channel.as_str(),
                Command::ChannelUpdate(update) => update.channel.as_str(),
                _ => return,
            };
            self.end_pairing(channel).await;
        })
    }

    /// `channel.check`: the plugin run on its own with what was pasted, in
    /// memory, and how the channel would be. A field left blank, or keys or
    /// a line another channel of the workspace runs on, is said before any
    /// plugin is started (never a second poller on a live channel's keys).
    /// Nothing is written: not the record, not the key store.
    async fn channel_check(&self, mut check: pill_proto::command::ChannelCheck, reach: Option<ThreadId>) -> Result<pill_proto::Output, Rejected> {
        use crate::channel_check::{self as cc, Checked};
        let id = check.plugin.trim().to_owned();
        let (plugin, channels) = self.record.read(move |store| Ok((store.find::<pill_proto::Plugin>(&id)?, store.all::<pill_proto::Channel>()?))).await.map_err(failed)?;
        // A thread is told of the channels its reach covers alone: one it
        // does not reach reads as no channel, and is never named in a
        // conflict or a line in use (TP-3 Review 1 P2-5).
        let reached = match &reach {
            Some(thread) => Some(self.channels_reached(thread).await?),
            None => None,
        };
        let told = |name: &str| reached.as_ref().is_none_or(|reached| reached.contains(name));
        let Some(plugin) = plugin else { return Err(Rejected::invalid(format!("no plugin {} is installed", check.plugin.trim()))) };
        if !(plugin.kind.is_empty() || plugin.kind == "channel") {
            return Err(Rejected::invalid(format!("{} is not a channel plugin", plugin.name)));
        }
        // The In-app channel signs in to nothing: it is always as it would be.
        if pill_proto::is_in_app_plugin(&plugin.id) {
            return Ok(Checked { state: "ok".to_owned(), ..Checked::default() }.output());
        }
        let except = check.channel.as_deref().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
        let own = match &except {
            Some(name) => match channels.iter().find(|row| &row.name == name && told(&row.name)) {
                Some(row) => Some(row.clone()),
                None => return Err(Rejected::invalid(format!("there is no channel {name}"))),
            },
            None => None,
        };
        let package = match pill_plugin::manifest::Package::open(std::path::Path::new(&plugin.package)) {
            Ok(package) => package,
            Err(why) => return Ok(Checked { detail: Some(why), ..Checked::failed("failing", "plugin_failed", "The channel's plugin could not be read.") }.output()),
        };
        let manifest = package.manifest;
        // The values, in memory only: each pasted one its manifest names,
        // and for a channel being changed, its kept one where none was.
        let mut secrets: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
        for secret in &mut check.secrets {
            let value = pasted_value(&mut secret.value);
            if let (true, Some(value)) = (manifest.auth.iter().any(|field| field.name == secret.name), value) {
                secrets.insert(secret.name.clone(), value);
            }
        }
        if let Some(own) = own.as_ref().filter(|own| own.plugin.as_deref() == Some(plugin.id.as_str())) {
            for field in &manifest.auth {
                if secrets.contains_key(&field.name) {
                    continue;
                }
                let Some(kept) = own.secrets.iter().find(|kept| kept.name == field.name) else { continue };
                // A thread's check is given only the channel's kept secrets
                // it reaches itself, as its jobs are.
                if let Some(thread) = &reach {
                    if !self.thread_reaches_kept(thread, &kept.secret_ref).await? {
                        continue;
                    }
                }
                let kept = self.keys.secret(&kept.secret_ref).map(|(value, _)| value);
                if let Some(value) = kept.filter(|value| !value.trim().is_empty()) {
                    secrets.insert(field.name.clone(), value);
                }
            }
        }
        let missing = cc::missing_fields(&manifest, &check.settings, &secrets);
        if !missing.is_empty() {
            let reason = cc::missing_words(&manifest, &missing);
            return Ok(Checked { missing, ..Checked::failed("invalid", "missing_fields", reason) }.output());
        }
        let kept = |row: &pill_proto::Channel, name: &str| row.secrets.iter().find(|kept| kept.name == name).and_then(|kept| self.keys.secret(&kept.secret_ref)).map(|(value, _)| value);
        if let Some(other) = cc::workspace_conflict(&manifest, &plugin.id, except.as_deref(), &channels, &check.settings, &secrets, kept) {
            let reason = if told(&other.name) { format!("{} already runs on these keys or this line.", other.name) } else { "Another channel already runs on these keys or this line.".to_owned() };
            let conflict = pill_proto::ChannelConflict { kind: "channel".into(), channel: told(&other.name).then(|| other.name.clone()) };
            return Ok(Checked { conflict: Some(conflict), ..Checked::failed("invalid", "conflict_in_use", reason) }.output());
        }
        let Some(host) = self.channels.get() else { return Ok(Checked::failed("failing", "plugin_failed", "This hub runs no channels.").output()) };
        // A running channel checked again on the very keys and settings it
        // runs on, where a second reader would cut the first off (WhatsApp
        // allows one poller a key): the health it last said is the answer.
        // Nothing is started, and its plugin is not asked either, so nothing
        // is written (an ask would keep a fresh health). Other settings (a
        // changed `base_url`) are a different channel: probed below.
        if let Some(own) = own.as_ref().filter(|own| ONE_READER.contains(&plugin.id.as_str()) && own.plugin.as_deref() == Some(plugin.id.as_str())) {
            let same = manifest.auth.iter().filter(|field| field.kind == pill_plugin::manifest::AuthKind::Secret).all(|field| {
                let mine = secrets.get(&field.name).map(String::as_str).unwrap_or_default();
                let theirs = kept(own, &field.name).unwrap_or_default();
                pill_plugin::same(mine.trim().as_bytes(), theirs.trim().as_bytes())
            }) && cc::same_settings(&manifest, &check.settings, &own.settings);
            if same {
                if let Some(health) = host.last_health(&own.name) {
                    return Ok(cc::from_health(health).output());
                }
                // Running but yet to say how it is (its start is asking it
                // now): asked once more rather than cut off by a probe.
                if host.manifest(&own.name).is_some() {
                    if let Ok(health) = host.health(&own.name).await {
                        return Ok(cc::from_health(health).output());
                    }
                }
            }
        }
        let raw: serde_json::Map<String, Value> = secrets.into_iter().map(|(name, value)| (name, Value::String(value))).collect();
        let name = except.clone().unwrap_or_else(|| "check".to_owned());
        let spec = crate::channels::check_spec(&name, &plugin, &check.settings, &std::env::temp_dir());
        let mut checked = match host.probe(spec, raw).await {
            Ok(health) => cc::from_health(health),
            Err(why) => cc::from_probe_error(why),
        };
        // Each line found, with the channel of the workspace already on it.
        let line_setting = manifest.capabilities.line_setting.as_deref();
        for line in &mut checked.lines {
            let key = cc::line_key(&line.address);
            line.in_use_by = channels.iter().filter(|row| Some(row.name.as_str()) != except.as_deref()).find(|row| cc::line_of(row, line_setting).as_deref() == Some(key.as_str())).map(|row| if told(&row.name) { row.name.clone() } else { "another channel".to_owned() });
        }
        Ok(checked.output())
    }

    /// Whether a plugin's channel names a value for every field its
    /// manifest requires: a secret pasted or named for each required auth
    /// field (never a pairing step), and each required setting set or
    /// defaulted. A change is judged on what the channel would be after it.
    async fn required_given(&self, command: &Command) -> Result<(), Rejected> {
        let given = |secret: &pill_proto::SecretName| secret.value.as_ref().is_some_and(|value| !value.0.trim().is_empty()) || !secret.secret_ref.trim().is_empty();
        let (name, plugin, settings, named): (String, String, pill_proto::ChannelSettings, Vec<String>) = match command {
            Command::ChannelAdd(add) => {
                let Some(plugin) = add.plugin.clone() else { return Ok(()) };
                (add.name.clone(), plugin, add.settings.clone(), add.secrets.iter().filter(|secret| given(secret)).map(|secret| secret.name.clone()).collect())
            }
            Command::ChannelUpdate(update) => {
                if update.secrets.is_none() && update.settings.is_none() && update.plugin.is_none() {
                    return Ok(());
                }
                let channel = update.channel.clone();
                let Some(row) = self.record.read(move |store| store.find::<pill_proto::Channel>(&channel)).await.map_err(failed)? else { return Ok(()) };
                let Some(plugin) = update.plugin.clone().or(row.plugin.clone()) else { return Ok(()) };
                // Moved to another plugin, nothing of the old one's carries
                // over: only what this update gives counts.
                let switched = update.plugin.as_deref().is_some_and(|new| Some(new.trim()) != row.plugin.as_deref());
                let named = match &update.secrets {
                    Some(secrets) if switched => secrets.iter().filter(|secret| given(secret)).map(|secret| secret.name.clone()).collect(),
                    // Left blank, a name keeps the channel's own.
                    Some(secrets) => secrets.iter().filter(|secret| given(secret) || row.secrets.iter().any(|own| own.name == secret.name)).map(|secret| secret.name.clone()).collect(),
                    None if switched => Vec::new(),
                    None => row.secrets.iter().map(|secret| secret.name.clone()).collect(),
                };
                let settings = match &update.settings {
                    Some(settings) => settings.clone(),
                    None if switched => pill_proto::ChannelSettings::default(),
                    None => row.settings.clone(),
                };
                (row.name.clone(), plugin, settings, named)
            }
            _ => return Ok(()),
        };
        let id = plugin.trim().to_owned();
        let Some(row) = self.record.read(move |store| store.find::<pill_proto::Plugin>(&id)).await.map_err(failed)? else { return Ok(()) };
        // A package that cannot be read is the record's and the host's to say.
        let Ok(package) = pill_plugin::manifest::Package::open(std::path::Path::new(&row.package)) else { return Ok(()) };
        let values: std::collections::BTreeMap<String, String> = named.into_iter().map(|name| (name, "named".to_owned())).collect();
        let missing = crate::channel_check::missing_fields(&package.manifest, &settings, &values);
        if missing.is_empty() {
            return Ok(());
        }
        Err(Rejected::invalid(format!("{name} needs more to run: {}", crate::channel_check::missing_words(&package.manifest, &missing))))
    }

    /// A channel's pairing ended for good (the channel removed, or moved to
    /// another plugin): the hub's wait cancelled and dropped, and the
    /// running plugin's link voided, so a claim after it pairs nothing.
    async fn end_pairing(&self, channel: &str) {
        let wait = self.lock(&self.pairings).remove(channel);
        if let Some(wait) = wait {
            wait.cancel();
        }
        if let Some(host) = self.channels.get() {
            if host.manifest(channel).is_some() {
                if let Err(err) = host.pair_cancel(channel).await {
                    eprintln!("pill-hub: channel {channel} did not void its pairing link: {}", err.message);
                }
            }
        }
    }

    /// The running plugin of a channel that pairs, or why there is none. A
    /// channel just added (or changed) is started by the hub a moment after
    /// the record took it: one the hub runs is waited for, up to
    /// [`PAIRING_START_WAIT`], so pairing right after `channel.add` works.
    async fn pairs(&self, channel: &str) -> Result<Arc<pill_plugin::host::Host>, Rejected> {
        let Some(host) = self.channels.get() else { return Err(Rejected::Conflict { reason: "this hub runs no channels".into() }) };
        let mut manifest = host.manifest(channel);
        if manifest.is_none() {
            let name = channel.to_owned();
            let row = self.record.read(move |store| store.find::<pill_proto::Channel>(&name)).await.ok().flatten();
            let runs_here = row.is_some_and(|row| row.plugin.is_some() && !row.line.paused && row.place.is_none());
            if runs_here {
                let until = tokio::time::Instant::now() + PAIRING_START_WAIT;
                while manifest.is_none() && tokio::time::Instant::now() < until {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    manifest = host.manifest(channel);
                }
            }
        }
        let Some(manifest) = manifest else {
            return Err(Rejected::Conflict { reason: format!("{channel} is not running on this hub: check its setup, then pair it") });
        };
        if !manifest.features.iter().any(|feature| feature == "pairing") {
            return Err(Rejected::invalid(format!("{channel} has nothing to pair")));
        }
        Ok(host.clone())
    }

    /// `channel.pair_start`: what the plugin gives the member to show, fresh
    /// each time (never a secret), and the hub's own wait for the claim,
    /// one a channel ([`PairingWait`]): never tied to the member's call, so
    /// a phone that drops its line while he taps the link loses nothing. A
    /// wait still running for the channel is kept and given the new link's
    /// time (a second waiter would race it for the one claim); one that is
    /// over is replaced.
    async fn pair_start(&self, actor: &Actor, channel: &str, mut applied: Applied) -> Result<Applied, Rejected> {
        let host = Box::pin(self.pairs(channel)).await?;
        let pairing = host.pair_start(channel).await.map_err(|err| Rejected::Conflict { reason: format!("{channel} could not start pairing: {}", err.message) })?;
        let until = tokio::time::Instant::now() + PAIRING_HOLDS;
        let shown: Vec<String> = std::iter::once(pairing.value.clone()).chain(pairing.code.clone()).collect();
        let started = {
            let mut pairings = self.lock(&self.pairings);
            match pairings.get(channel) {
                Some(wait) if wait.state.borrow().running() => {
                    *wait.until.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = until;
                    wait.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(shown);
                    None
                }
                _ => {
                    let session = format!("{}-{}", self.clock.now(), PAIRING_SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
                    let wait = Arc::new(PairingWait::new(session, until));
                    wait.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(shown);
                    pairings.insert(channel.to_owned(), wait.clone());
                    Some(wait)
                }
            }
        };
        if let Some(wait) = started {
            let (channel, actor) = (channel.to_owned(), actor.clone());
            self.later(move |me| async move { me.wait_for_pairing(&actor, &channel, &wait).await });
        }
        let show = pill_proto::PairingShow {
            kind: pairing.kind,
            value: pairing.value,
            code: pairing.code,
            to: pairing.to,
            expires_at: Some(self.clock.now().saturating_add(PAIRING_HOLDS.as_millis() as i64)),
            ttl_ms: Some(PAIRING_HOLDS.as_millis() as u64),
        };
        applied.output = pill_proto::Output::ChannelPairing { channel: channel.to_owned(), show: Box::new(show) };
        Ok(applied)
    }

    /// The hub's wait for a channel's claim: the plugin asked again and
    /// again while the link holds. Paired, what it found is kept in the
    /// record first (`channel.update` under the session's own command id,
    /// so a later pairing never collides with it; the owner contact's
    /// address moves with it), then taught to the running plugin, then
    /// said. A wait replaced by a newer one says nothing. A claim answered
    /// to a wait no longer the channel's (cancelled, its plugin's call
    /// still parked, then Connect again) belongs to the newer wait, which
    /// waits on the same link: kept and said there, if it still waits;
    /// else dropped, and logged.
    async fn wait_for_pairing(&self, actor: &Actor, channel: &str, wait: &PairingWait) {
        let current = |me: &WayIn| me.lock(&me.pairings).get(channel).is_some_and(|now| now.session == wait.session);
        let host = match Box::pin(self.pairs(channel)).await {
            Ok(host) => host,
            Err(why) => return wait.say(PairingState::Failed(plain_reason(&why))),
        };
        let paired = loop {
            // Replaced, cancelled, or ended by a claim handed over to it:
            // nothing more to ask.
            if !current(self) || !matches!(*wait.state.borrow(), PairingState::Pending) {
                return;
            }
            let asked = tokio::time::Instant::now();
            let paired = match host.pair_finish(channel).await {
                Ok(paired) => paired,
                Err(err) => return wait.say(PairingState::Failed(format!("{channel} did not finish pairing: {}", err.message))),
            };
            if paired.paired {
                break paired;
            }
            // The link or code was used where it may not be: void, and
            // said at once, with why.
            if paired.voided {
                let reason = paired.reason.clone().unwrap_or_else(|| pill_plugin::protocol::VOIDED_IN_GROUP.to_owned());
                return wait.say(PairingState::Voided(reason));
            }
            // Not yet: asked again while the link holds. A plugin that
            // answers at once has nothing waiting: the link is over.
            let until = *wait.until.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if tokio::time::Instant::now() >= until || asked.elapsed() < PAIRING_NOTHING_WAITS {
                return wait.say(PairingState::Expired);
            }
        };
        // The wait the claim is for: this one while it is the channel's,
        // else the newer one that took its place on the same link.
        let newer;
        let wait: &PairingWait = if current(self) {
            wait
        } else {
            newer = self.lock(&self.pairings).get(channel).cloned();
            match newer.as_deref() {
                Some(newer) => newer,
                None => {
                    eprintln!("pill-hub: channel {channel} dropped a pairing claim that came after its pairing was cancelled");
                    return;
                }
            }
        };
        // Taken for keeping, unless the member cancelled first (or it was
        // kept already): from here a cancel waits for what is kept rather
        // than undoing it.
        if !wait.keep() {
            eprintln!("pill-hub: channel {channel} dropped a pairing claim that came after its pairing was cancelled or had ended");
            return;
        }
        // The claim is used: said again 1:1 (read again by the plugin once
        // the addresses below restart it, or texted twice) it is dropped,
        // never a message. Remembered before anything restarts it.
        let shown = wait.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        host.remember_claim(channel, &shown);
        let address = |target: &pill_plugin::protocol::Target| pill_proto::ChannelAddress { kind: target.kind.as_str().to_owned(), address: target.address.clone() };
        let member_address = paired.member_address.as_ref().map(address);
        let own_address = paired.own_address.as_ref().map(address);
        if member_address.is_some() || own_address.is_some() {
            let update = pill_proto::command::ChannelUpdate {
                channel: channel.to_owned(),
                settings: None,
                secrets: None,
                place: None,
                clear_place: false,
                assistant: None,
                own_address: own_address.clone(),
                member_address: member_address.clone(),
                setting_up: None,
                plugin: None,
            };
            let envelope = Envelope::new(format!("pair-finish:{channel}:{}", wait.session), actor.clone(), Command::ChannelUpdate(update));
            // Straight to the record: an update of addresses alone needs
            // nothing of the hub's beside it.
            if let Err(why) = self.record.apply(envelope).await {
                return wait.say(PairingState::Failed(format!("{channel} was paired, and it could not be kept: {}", plain_reason(&why))));
            }
        }
        if let Some(member) = paired.member_address.clone() {
            if let Err(err) = host.set_member_address(channel, Some(member)) {
                eprintln!("pill-hub: channel {channel} was not told the member's address it paired: {}", err.message);
            }
        }
        let output = pill_proto::Output::ChannelPaired(Box::new(pill_proto::ChannelPaired { channel: channel.to_owned(), paired: true, member_address, own_address, label: paired.label, state: "paired".into(), reason: None, chat_url: paired.chat_url }));
        wait.say(PairingState::Paired(Box::new(output)));
    }

    /// `channel.pair_finish`: how the hub's wait stands, never a wait of
    /// its own on the plugin. Paired: what it found. Failed: why. Over, or
    /// none started: not paired. Still waiting: a short wait for it
    /// ([`pairing_poll`]), then not paired yet, so the member's line is
    /// never held long and he may ask again; the wait goes on either way.
    async fn pair_finish(&self, channel: &str, mut applied: Applied) -> Result<Applied, Rejected> {
        let wait = self.lock(&self.pairings).get(channel).cloned();
        let Some(wait) = wait else {
            applied.output = not_paired(channel, "expired", None);
            return Ok(applied);
        };
        let mut state = wait.state.subscribe();
        let _ = tokio::time::timeout(pairing_poll(), state.wait_for(|state| !state.running())).await;
        let now = state.borrow().clone();
        applied.output = match now {
            PairingState::Paired(output) => *output,
            PairingState::Failed(why) => return Err(Rejected::Conflict { reason: why }),
            PairingState::Pending | PairingState::Keeping => not_paired(channel, "waiting", None),
            PairingState::Expired => not_paired(channel, "expired", None),
            PairingState::Cancelled => not_paired(channel, "cancelled", None),
            PairingState::Voided(reason) => not_paired(channel, "voided", Some(reason)),
        };
        Ok(applied)
    }

    /// `channel.pair_cancel`: the member's Cancel or Skip. The hub's wait
    /// still waiting ends (a `pair_finish` held on it answers not paired
    /// at once) and is dropped, and the plugin voids its link, so a claim
    /// made after claims nothing anywhere. A claim already being kept is
    /// never undone: its pairing is the answer. Nothing to cancel, or told
    /// again: not paired, the same as ever.
    async fn pair_cancel(&self, channel: &str, mut applied: Applied) -> Result<Applied, Rejected> {
        let cancelled = not_paired(channel, "cancelled", None);
        let wait = self.lock(&self.pairings).get(channel).cloned();
        if let Some(wait) = &wait {
            wait.cancel();
        }
        // Whatever the hub had, the plugin may still hold a link (one
        // given out before the hub started again): voided all the same.
        // A channel not running, or that does not pair, holds none.
        if let Ok(host) = Box::pin(self.pairs(channel)).await {
            if let Err(err) = host.pair_cancel(channel).await {
                eprintln!("pill-hub: channel {channel} did not void its pairing link: {}", err.message);
            }
        }
        let Some(wait) = wait else {
            applied.output = cancelled;
            return Ok(applied);
        };
        // A claim being kept is waited for, as a finish would.
        let mut state = wait.state.subscribe();
        let _ = tokio::time::timeout(pairing_poll(), state.wait_for(|state| !state.running())).await;
        let now = state.borrow().clone();
        applied.output = match now {
            PairingState::Paired(output) => *output,
            _ => {
                // Over and not paired: dropped, unless a newer wait has
                // taken its place meanwhile.
                let mut pairings = self.lock(&self.pairings);
                if pairings.get(channel).is_some_and(|now| now.session == wait.session) && !wait.state.borrow().running() {
                    pairings.remove(channel);
                }
                cancelled
            }
        };
        Ok(applied)
    }

    /// The workspace's default model, for a project made with no model for
    /// its Hive or its workhorse, of the models that run now
    /// ([`pill_record::SqliteStore::workspace_default`]): the member's
    /// (`workspace.set_default_model`) where it runs, else none; else the
    /// model his threads last used that runs; else the default the earliest added harness names (`models.default`) that
    /// runs in it; else the earliest chat model up that runs, in its
    /// harness where it has only one; else none. None leaves the roles with
    /// no model rather than have `project.create` refused for one no added
    /// harness runs (an Antigravity grant broker's models before
    /// Antigravity is added) or given one that does not chat.
    async fn default_model(&self) -> Option<pill_proto::command::RoleModel> {
        self.record.read(|store| store.workspace_default()).await.ok().flatten()
    }

    /// `harness.add` of a shipped harness, with no source of its own, where
    /// the record holds nothing of a member's for it (no row, or a bare
    /// available one: [`crate::settings::harness_add_finds_bare`]), given
    /// the hub's shipped settings for it (its configured defaults) beneath
    /// those it names ([`crate::settings::hydrate_harness_add`]). A hub with
    /// no defaults, or a harness none of them names (or no longer
    /// supported): as it came.
    ///
    /// Told again under an id the record took already, the row it made is
    /// there now and the add would go as it came, not as the record took
    /// it, and be refused as another command under the same id: so the
    /// other shape (filled where this one is not, or as it came where this
    /// one is filled) is handed back, for the record to be told once more
    /// should it refuse this one as reused. Either is the same add.
    async fn hydrate_harness_add(&self, id: &str, command: &mut Command) -> Result<Option<Command>, Rejected> {
        let Command::HarnessAdd(add) = command else { return Ok(None) };
        if !add.from.trim().is_empty() {
            return Ok(None);
        }
        let Some(defaults) = self.places.config.harnesses.as_ref() else { return Ok(None) };
        let Some(shipped) = crate::settings::shipped_settings(defaults, &add.name) else { return Ok(None) };
        let (name, id) = (add.name.clone(), id.to_owned());
        let (row, again) = self.record.read(move |store| Ok((store.find::<pill_proto::Harness>(&name)?, store.recorded(&id)?))).await.map_err(failed)?;
        let mut filled = add.clone();
        if !crate::settings::hydrate_harness_add(&mut filled, true, Some(&shipped)) {
            return Ok(None);
        }
        let other = if crate::settings::harness_add_finds_bare(row.as_ref()) { std::mem::replace(add, filled) } else { filled };
        Ok(again.then_some(Command::HarnessAdd(other)))
    }

    /// A `harness.set` or `harness.add` that would leave OpenCode a config its
    /// runs through the gateway cannot start on, refused
    /// ([`crate::settings::opencode_config_refused`]). One told again under an
    /// id the record took already is the record's to answer.
    async fn refuse_unread_opencode_config(&self, id: &str, command: &Command) -> Result<(), Rejected> {
        let name = match command {
            Command::HarnessSet(set) => &set.harness,
            Command::HarnessAdd(add) => &add.name,
            _ => return Ok(()),
        };
        let (name, id) = (name.clone(), id.to_owned());
        let (row, again) = self.record.read(move |store| Ok((store.find::<pill_proto::Harness>(&name)?, store.recorded(&id)?))).await.map_err(failed)?;
        match crate::settings::opencode_config_refused(command, row.as_ref()) {
            Some(why) if !again => Err(Rejected::invalid(why)),
            _ => Ok(()),
        }
    }

    /// `harness.set` of Codex's config or its account's, its remote feature
    /// gates switched off where the one saved says nothing of them
    /// ([`crate::settings::switch_codex_gates_off`]); one that cannot be
    /// checked is saved as it came, and the log says so. A hub with no
    /// defaults: as it came.
    ///
    /// Told again under an id the record took already, the command as it
    /// came is handed back too, for a record that took it so (a hub from
    /// before this did), as `hydrate_harness_add` does.
    async fn switch_codex_gates_off(&self, id: &str, command: &mut Command) -> Result<Option<Command>, Rejected> {
        let Command::HarnessSet(set) = command else { return Ok(None) };
        let Some(defaults) = self.places.config.harnesses.as_ref() else { return Ok(None) };
        let Some(shipped) = crate::settings::shipped_settings(defaults, &set.harness) else { return Ok(None) };
        for unread in crate::settings::codex_gates_unread(&set.harness, &set.settings, &shipped) {
            eprintln!("pill-hub: warning: {unread}");
        }
        let given = set.clone();
        if !crate::settings::switch_codex_gates_off(set, &shipped) {
            return Ok(None);
        }
        let id = id.to_owned();
        let again = self.record.read(move |store| store.recorded(&id)).await.map_err(failed)?;
        Ok(again.then_some(Command::HarnessSet(given)))
    }

    /// The commands the hub answers itself until the record builds them:
    /// none now.
    async fn stand_in(&self, _id: String, _actor: Actor, command: Command) -> Result<Applied, Rejected> {
        Err(Rejected::NotYet { command: command.name().to_owned() })
    }
}

/// Mint #1 of a sign-in whose provider trades its token for an API key
/// (Muse Code's): the person it is is checked against the accounts signed
/// in already (`dup`, by their key) before any key is minted where the
/// sign-in names them already (the `sub` of its id token), so a second
/// sign-in of one person never mints a key at all; only where it does not
/// (the mint's keyed email digest, [`crate::oauth::Minted::person`]) is it
/// checked after. Any failure of the mint fails the sign-in.
pub(crate) async fn mint_first_key<D, DF, M, MF>(held: &crate::signed_in::Held, provider: &str, dup: D, mint: M) -> Result<crate::oauth::Minted, String>
where
    D: Fn(String) -> DF,
    DF: std::future::Future<Output = Option<String>>,
    M: FnOnce() -> MF,
    MF: std::future::Future<Output = Result<crate::oauth::Minted, crate::oauth::Unminted>>,
{
    let already = |other: String| format!("this {provider} account is already signed in as `{other}`");
    if let Some(key) = held.account_key.clone() {
        if let Some(other) = dup(key).await {
            return Err(already(other));
        }
    }
    let minted = mint().await.map_err(|why| why.to_string())?;
    if held.account_key.is_none() {
        if let Some(key) = minted.person.clone() {
            if let Some(other) = dup(key).await {
                return Err(already(other));
            }
        }
    }
    Ok(minted)
}

/// The setting a command changes, by its name on the settings screen
/// (`Devices`, `Where new runs start`), for words the member reads; never
/// the command's own name.
pub(crate) fn plain_setting(command: &str) -> String {
    pill_proto::settings()
        .into_iter()
        .find(|setting| setting.commands.contains(&command))
        .map(|setting| setting.name.to_owned())
        .unwrap_or_else(|| "Settings".to_owned())
}

/// Why a yes could not be done, in plain words: no command names, ids or
/// marks of code.
pub(crate) fn plain_reason(why: &Rejected) -> String {
    let said = match why {
        Rejected::NotFound { .. } => return "what it changes is no longer there".to_owned(),
        Rejected::Exists { .. } => return "it is there already".to_owned(),
        Rejected::MembersOnly { .. } | Rejected::HubOnly { .. } | Rejected::RoleMayNot { .. } => return "it is not allowed now".to_owned(),
        Rejected::Full { .. } => return "there is no room for it now".to_owned(),
        Rejected::ClaimConflict { .. } => return "another thread is working on it now".to_owned(),
        Rejected::NotAllowed { reason } | Rejected::PinnedPush { reason } | Rejected::Invalid { reason } | Rejected::Conflict { reason } | Rejected::AskPart { reason, .. } | Rejected::Stranded { reason, .. } => reason.as_str(),
        _ => "",
    };
    let words: Vec<&str> = said
        .split_whitespace()
        .filter(|word| !looks_like_code(word))
        .collect();
    let plain = words.join(" ").replace('`', "");
    let plain = plain.trim().trim_end_matches(['.', ':', ';']).trim();
    if plain.is_empty() {
        "the hub could not do it".to_owned()
    } else {
        plain.to_owned()
    }
}

/// A word that is a command's name (`device.pair_link`) or a row's id
/// (`nod_01JD…`), even in marks of code.
fn looks_like_code(word: &str) -> bool {
    let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.');
    let bare = bare.trim_end_matches('.');
    let id = bare.split_once('_').is_some_and(|(prefix, rest)| prefix.len() == 3 && rest.len() >= 26 && rest.chars().all(|c| c.is_ascii_alphanumeric()));
    let command = bare.contains('.') && bare.split('.').all(|piece| !piece.is_empty() && piece.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    id || command || word.contains('`') && bare.contains('_')
}

/// The parts of an ask the hub is to finish now: changes of a setting a
/// thread asked for that the hub finishes, said yes to and not yet used,
/// once every part the ask needs is answered.
fn approved_parts(ask: &pill_proto::Ask) -> Vec<String> {
    if !ask.parts.iter().filter(|p| p.required).all(|p| p.answer.is_some()) {
        return Vec::new();
    }
    ask.parts
        .iter()
        .filter(|part| {
            // A yes, or `always` on a remote command (the record takes it
            // on no other change), which starts it as a yes does.
            let yes = part.answer.as_ref().is_some_and(|given| matches!(given.value, pill_proto::AnswerValue::Yes | pill_proto::AnswerValue::Always { .. }) && given.used.is_none());
            yes && setting_of(ask, &part.id).is_some_and(|inner| pill_proto::hub_finishes(&inner))
        })
        .map(|part| part.id.clone())
        .collect()
}

/// Why a job on Windows or Android is refused by a hub that does not offer
/// their sandboxes.
pub const JOB_OS_NOT_OFFERED: &str = "this hub offers no sandbox of that `os` for a job: leave it out for Linux";

/// Who said yes to a part the hub finishes: a member, or a Hive thread
/// for a job asked of Hive ([`hive_approved_job`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approver {
    Member(pill_proto::MemberId),
    Hive(ThreadId),
}

/// Whether a part of an ask is a job asked of Hive (`for_hive`) that a
/// Hive thread, not a member, said yes to.
fn hive_approved_job(ask: &pill_proto::Ask, part: &str) -> bool {
    let said = ask.parts.iter().find(|p| p.id == part).and_then(|p| p.answer.as_ref()).is_some_and(|given| given.by.is_none() && given.hive.is_some());
    ask.for_hive.is_some() && said && matches!(setting_of(ask, part), Some(Command::JobStart(_)))
}

/// A profile's secret a thread asked to keep, as the member's answer to
/// its ask's `secret` part kept it: under the name that part asked for
/// when he pasted it, or the one he picked when he chose a saved one.
///
/// Also whether the ask has a `secret` part with no secret kept for it (an
/// answer in words, or none): such a yes is never finished, and no name is
/// guessed in its place.
fn with_kept_secret(ask: &pill_proto::Ask, inner: Command) -> (Command, bool) {
    match inner {
        Command::IntegrationProfileSecretSet(mut set) => {
            let parts: Vec<_> = ask.parts.iter().filter(|p| matches!(p.spec, pill_proto::PartSpec::Secret { .. })).collect();
            let kept = parts.iter().find_map(|p| p.answer.as_ref().and_then(|given| given.value.kept().map(str::to_owned)));
            let unkept = !parts.is_empty() && kept.is_none();
            if let Some(kept) = kept {
                set.secret_ref = kept;
            }
            (Command::IntegrationProfileSecretSet(set), unkept)
        }
        other => (other, false),
    }
}

/// The thread an owner's integration setup step was asked for by, as the
/// record weighs a yes again (`setting::asking_thread`): the ask's, else the
/// one that raised it. None for any other setting, or one no thread asked for.
fn setup_asker<'a>(ask: &'a pill_proto::Ask, inner: &Command) -> Option<&'a ThreadId> {
    if !pill_proto::hub_runs_integration_setup(inner) {
        return None;
    }
    ask.thread.as_ref().or_else(|| ask.raised.by.thread())
}

/// The setting a part of an ask is the change of.
fn setting_of(ask: &pill_proto::Ask, part: &str) -> Option<Command> {
    ask.parts.iter().find(|p| p.id == part).and_then(|p| match &p.spec {
        pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } => Some((**command).clone()),
        _ => None,
    })
}

/// A change or test of an MCP server the hub keeps (`mcp_server.*`): the
/// member's alone, through Integrations.
fn is_mcp_server_command(command: &Command) -> bool {
    matches!(command, Command::McpServerAdd(_) | Command::McpServerUpdate(_) | Command::McpServerSetAccess(_) | Command::McpServerRemove(_) | Command::McpServerTest(_))
}

/// The asks a member's command answers: none when it answers none.
pub(crate) fn answered_asks(command: &Command) -> Option<Vec<pill_proto::AskId>> {
    match command {
        Command::AskAnswer(a) => Some(vec![a.ask.clone()]),
        Command::AskAnswerMany(a) => {
            let mut asks: Vec<pill_proto::AskId> = Vec::new();
            for one in &a.answers {
                if !asks.contains(&one.ask) {
                    asks.push(one.ask.clone());
                }
            }
            Some(asks)
        }
        Command::ThreadRespond(a) => pill_proto::AskId::parse(&a.request).ok().map(|ask| vec![ask]),
        _ => None,
    }
}

/// Whether a command still carries a secret's value pasted in Settings: a
/// channel's secrets, a Git token or a sandbox provider's key. (An
/// account's key, dictation's and read aloud's are taken out on their own ways.)
pub(crate) fn carries_pasted(command: &Command) -> bool {
    let given = |v: &Option<pill_proto::dictation::PastedKey>| v.is_some();
    match command {
        Command::ChannelAdd(a) => a.secrets.iter().any(|s| given(&s.value)),
        Command::ChannelUpdate(a) => a.secrets.iter().flatten().any(|s| given(&s.value)),
        Command::GitAccountAdd(a) => given(&a.token),
        Command::GitAccountUpdate(a) => given(&a.token),
        Command::SandboxProviderAdd(a) => given(&a.key),
        Command::ApiProviderAdd(a) => given(&a.key),
        Command::ApiProviderUpdate(a) => given(&a.key),
        Command::PillRouterConnect(a) => given(&a.key),
        Command::PillRouterUpdate(a) => given(&a.key),
        Command::SandboxProviderUpdate(a) => given(&a.key),
        Command::PluginAttach(a) => given(&a.key),
        Command::McpServerAdd(a) => a.secrets.iter().any(|s| given(&s.value)),
        Command::McpServerUpdate(a) => a.secrets.iter().flatten().any(|s| given(&s.value)),
        _ => false,
    }
}

/// What a thread is never handed, whatever was finished for its answer: a
/// one-time token or pairing link (`Output::Enrollment`), or a line's claim
/// link or code (`Output::ChannelPairing`): whoever taps it first is the
/// member's address there (TP-3 Review 1 P1-3).
pub(crate) fn withheld_from_threads(output: &pill_proto::Output) -> bool {
    matches!(output, pill_proto::Output::Enrollment { .. } | pill_proto::Output::ChannelPairing { .. })
}

/// [`WayIn::sweep_key_staging`], from the record and the key store alone:
/// run as the hub starts too, so a key staged for an ask that ended while
/// the hub was down is let go.
pub(crate) async fn sweep_key_staging_in(record: &Record, keys: &Keys) {
    let staged: Vec<String> = keys.secret_names().into_iter().map(|(name, _)| name).filter(|name| key_staging_reserved(name)).collect();
    if staged.is_empty() {
        return;
    }
    let wanted = record
        .read(|store| {
            let mut wanted = std::collections::HashSet::new();
            for ask in store.all::<pill_proto::Ask>()? {
                if still_wants_staged_key(&ask) {
                    wanted.extend(staged_key_names(&ask));
                }
            }
            Ok(wanted)
        })
        .await;
    let Ok(wanted) = wanted else { return };
    for name in staged.into_iter().filter(|name| !wanted.contains(name)) {
        if let Err(err) = keys.write(|keys| keys.drop_secret(&name)).await {
            eprintln!("pill-hub: a provider key staged for an ask that is done was not let go ({name}): {err}");
        }
    }
}

/// How often every staged provider key is checked against its ask, beside
/// the hub's start and the asks each answer handles: one whose ask is gone
/// is let go (TP-3 Review 2 P2-B).
pub(crate) const KEY_STAGING_SWEEP_EVERY: Duration = Duration::from_secs(10 * 60);

/// How many `channel.check`s one thread may run in a minute: each starts
/// the channel's plugin (TP-3 Review 1 P2-5).
const THREAD_CHECKS_PER_MINUTE: usize = 6;

/// Whether a thread may run one more `channel.check` now, counted per
/// thread over the last minute, in this process.
fn thread_check_allowed(thread: &ThreadId) -> bool {
    static CHECKS: PerThreadMinute = OnceLock::new();
    per_thread_minute_allowed(&CHECKS, thread, THREAD_CHECKS_PER_MINUTE)
}

/// How many `channel.pair_finish` polls one thread may run in a minute:
/// each can hold a task for about 20 s waiting on the line's claim (TP-3
/// Review 2).
const THREAD_PAIR_POLLS_PER_MINUTE: usize = 6;

/// Whether a thread may poll a line's claim once more now, counted per
/// thread over the last minute, in this process.
fn thread_pair_poll_allowed(thread: &ThreadId) -> bool {
    static POLLS: PerThreadMinute = OnceLock::new();
    per_thread_minute_allowed(&POLLS, thread, THREAD_PAIR_POLLS_PER_MINUTE)
}

/// What a thread did lately, per thread: when, over the last minute.
pub(crate) type PerThreadMinute = OnceLock<Mutex<std::collections::HashMap<ThreadId, std::collections::VecDeque<std::time::Instant>>>>;

/// Whether `thread` may do once more what `counts` counts, at most `most`
/// times over the last minute; counted when allowed. Threads idle a minute
/// are forgotten.
pub(crate) fn per_thread_minute_allowed(counts: &PerThreadMinute, thread: &ThreadId, most: usize) -> bool {
    let now = std::time::Instant::now();
    let mut counts = counts.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    counts.retain(|_, at| at.back().is_some_and(|last| now.duration_since(*last) < Duration::from_secs(60)));
    let at = counts.entry(thread.clone()).or_default();
    while at.front().is_some_and(|first| now.duration_since(*first) >= Duration::from_secs(60)) {
        at.pop_front();
    }
    if at.len() >= most {
        return false;
    }
    at.push_back(now);
    true
}

/// Refused to a thread that sends a key's value (TP-3).
const KEY_BY_REF_ONLY: &str = "a thread never sends a key's value: name the secret kept for it (`secret_ref`), or name none and the member pastes it with the change";

/// Refused to a thread naming a secret it does not reach, or none kept
/// under that name: the same words for both, so neither is told apart.
const KEY_REF_UNKNOWN: &str = "`secret_ref` names no kept secret this thread reaches: raise a `secret` ask for the key first, then name it";

/// Refused to the member pasting a new secret for an ask behind a wall
/// that cannot be known: no project of its own to keep it for, and never
/// the workspace's.
const SECRET_OWNER_UNKNOWN: &str = "this ask's work is behind a sealed wall whose project cannot be told (its thread or a parent of it is not there): a new secret is never kept for it; ask again from the project's own thread";

/// Refused to anyone but a member: a secret answered with a value.
const SECRET_MEMBERS_ONLY: &str = "a secret is pasted by the member alone, in Inbox: raise your own ask to the member";

/// What an ask's `secret` part reaches, as its ask is filed now: who a new
/// secret is kept for, and what a secret kept before must pass to be picked
/// or written over. The one reading both an answer ([`WayIn::apply`]) and
/// `secrets.list { ask, part }` (`crate::reads`) take, so what the member
/// is offered is what an answer is let do.
pub(crate) struct SecretAskReach {
    /// Who a new secret is kept for: none when a side is sealed and no
    /// project of its own is known (a thread named but not there, or a
    /// parent missing or past `ROOT_DEPTH`), so no new one is kept at all,
    /// never for the workspace across a wall that cannot be seen.
    pub(crate) owner: Option<crate::keys::SecretOwner>,
    /// The asking work's own project (its chain's nearest; a sealed item's
    /// it asks about, or the sealed project the ask is filed under, when
    /// the asker's own side is open), and whether any side of it, the
    /// item's and the filed project's included, is sealed.
    pub(crate) own: Option<pill_proto::ProjectId>,
    pub(crate) sealed: bool,
    /// Every side of the asking work a secret kept before must be reached
    /// by to be picked or written over: the asker's own (its chain's)
    /// first, then the work of the item's project and of the project the
    /// ask is filed under (each once; for an ask no thread raised, only
    /// where it is not the filed project's own).
    pub(crate) sides: Vec<pill_proto::Reaching>,
    /// The project the ask was filed under (`ask.project`) as every side
    /// was checked against, or none for the workspace: pinned on the answer
    /// (`kept_for`), so a move of its item or thread later, or one racing
    /// the answer, never widens what it lends.
    pub(crate) filed_project: Option<pill_proto::ProjectId>,
}

/// What each side of [`SecretAskReach::sides`] reaches, read once per side
/// (`crate::reads::secret_uses_of_reaching`): each secret's name with
/// whether that side reaches it, and what it says of one no row names.
pub(crate) type SideUses = Vec<(std::collections::HashMap<String, bool>, bool)>;

impl SecretAskReach {
    /// What every side reaches, once each: the record and `keys.db`'s
    /// owners read, never a secret's value.
    pub(crate) async fn side_uses(&self, record: &Record, keys: &Keys) -> Result<SideUses, String> {
        let mut uses = Vec::with_capacity(self.sides.len());
        for side in &self.sides {
            uses.push(crate::reads::secret_uses_of_reaching(record, keys, side).await?);
        }
        Ok(uses)
    }

    /// Whether a secret kept before under `name`, owned by `its`, may be
    /// picked or written over for this ask: by a sealed compartment's work
    /// only when it is that project's own (never across a wall either way:
    /// a sealed project's own taken by an open ask, or a workspace's one
    /// taken into, or written over from, a sealed one), and only where
    /// every side ([`SecretAskReach::side_uses`]) reaches it already. So an
    /// answer, as its ask is filed when it is given, lends no project's
    /// credential to another, nor to the workspace, nor a thread's or a
    /// line's to more work. A new one needs no reach.
    pub(crate) fn reaches_kept(&self, its: Option<&crate::keys::SecretOwner>, uses: &[(std::collections::HashMap<String, bool>, bool)], name: &str) -> bool {
        let own_kept = matches!((its, &self.own), (Some(crate::keys::SecretOwner::Project(p)), Some(q)) if p == q);
        (!self.sealed || own_kept) && uses.iter().all(|(side, unowned)| side.get(name).copied().unwrap_or(*unowned))
    }

    /// Whether a secret kept before under `name` may be picked as saved for
    /// this ask, told from `keys.db`'s metadata and the record alone (its
    /// value never read here): a name a secret part takes
    /// ([`pill_proto::ask::secret_name_ok`]), not one the hub keeps for
    /// itself (`hub_owned`, as [`hub_keeps`] says), and
    /// [`SecretAskReach::reaches_kept`]. What `secrets.list { ask, part }`
    /// lists `reachable`, as [`WayIn::apply`] checks an answer picking it.
    pub(crate) fn may_pick_kept(&self, hub_owned: bool, its: Option<&crate::keys::SecretOwner>, uses: &[(std::collections::HashMap<String, bool>, bool)], name: &str) -> bool {
        pill_proto::ask::secret_name_ok(name) && !hub_owned && self.reaches_kept(its, uses, name)
    }
}

/// The reach of `ask`'s `secret` part of `scope` ([`SecretAskReach`]), read
/// from the record as it is now, in any state of the ask.
pub(crate) async fn secret_ask_reach(record: &Record, ask: &pill_proto::Ask, scope: Option<pill_proto::SecretAskScope>) -> Result<SecretAskReach, String> {
    // Who a new one is kept for, by the asking thread's reach as its
    // chain makes it (a helper outside projects works for its nearest
    // parent in a project, and every sealed side holds it in): that
    // project's alone, unless the part asked for the workspace and no
    // side is sealed now; work of no project keeps it for the workspace.
    // An ask no thread raised is its own project's work. The item the
    // ask is about is a side too (`derive::ask_place` files the ask
    // under its project): an open asker's ask about a sealed project's
    // item keeps a new one for that project, never the asker's or the
    // workspace's, and picks or writes over none kept outside it.
    //
    // The project the ask is filed under (`ask.project`) is a side as
    // well: the answer is read back as that project's work
    // (`kept_secret_answers`), so a helper outside projects under a
    // project's thread, whose ask is filed under the workspace, never
    // lends that project's credential to all work, and a thread never
    // lends one only it (or its line) reaches to its whole project.
    //
    // A thread named (the asker, or a merged draft's) is read removed or
    // not; one the record does not hold at all is behind a wall that
    // cannot be known, read as sealed in no compartment, so it fails
    // closed: no new secret is kept, and none kept before is picked.
    let (thread, project, item) = (ask.thread.clone(), ask.project.clone(), ask.item.clone());
    let merged: Vec<pill_proto::ThreadId> = ask.merged.iter().filter_map(|m| m.thread.clone()).collect();
    // The filed project exactly as checked here, pinned on the answer
    // (`kept_for`): a move after this read never widens what it lends.
    let filed_project = project.clone();
    let (reaching, others) = record
        .read(move |store| {
            let named_reaching = |id: &pill_proto::ThreadId| -> Result<pill_proto::Reaching, pill_record::StoreError> {
                Ok(match store.find_any_thread(id.as_str())? {
                    Some(row) => crate::reach::reaching_any(store, &row)?,
                    None => unknown_wall_of(id),
                })
            };
            // An asking thread's reach is its chain's (its root, the
            // line it replies on), never its project's work: a secret a
            // thread or a line alone reaches is reached by it and not by
            // the project the answer is read back as. So with a thread
            // asking, the filed and the item's projects are sides even
            // where they are its own. With none, its reach is the filed
            // project's work already.
            let has_asker = thread.is_some();
            let reaching = match &thread {
                Some(thread) => named_reaching(thread)?,
                None => crate::reach::of_work(store, project.as_ref())?,
            };
            let item_project = match &item {
                Some(item) => store.find::<pill_proto::Item>(item.as_str())?.and_then(|row| row.project),
                None => None,
            };
            // Each other side once, the item's first: a project's work,
            // or the workspace's (`None`) for an ask filed outside
            // projects.
            let mut others: Vec<pill_proto::Reaching> = Vec::new();
            let mut wanted: Vec<Option<pill_proto::ProjectId>> = Vec::new();
            if let Some(placed) = item_project {
                wanted.push(Some(placed));
            }
            wanted.push(project);
            for side in wanted {
                if (!has_asker && side == reaching.own.project) || others.iter().any(|other| other.own.project == side) {
                    continue;
                }
                others.push(crate::reach::of_work(store, side.as_ref())?);
            }
            // Each merged draft's asking thread is a side too: a sealed
            // one, or one not there, holds the whole ask behind its wall.
            for other in &merged {
                if thread.as_ref() != Some(other) {
                    others.push(named_reaching(other)?);
                }
            }
            Ok((reaching, others))
        })
        .await
        .map_err(|err| err.to_string())?;
    let sealed = reaching.sealed() || others.iter().any(|side| side.sealed());
    // Its own project: a sealed side's (the item's first), when the
    // asker's own side is open; else the asker's.
    let own = match others.iter().find(|side| side.own.sealed) {
        Some(side) if !reaching.own.sealed => side.own.project.clone(),
        _ => reaching.own.project.clone(),
    };
    // Sealed with no project of its own known: kept for no one, never
    // for the workspace (`keep_secret_held` refuses a new one).
    let owner = match (scope, own.clone()) {
        (Some(pill_proto::SecretAskScope::Workspace), _) if !sealed => Some(crate::keys::SecretOwner::Workspace),
        (_, Some(project)) => Some(crate::keys::SecretOwner::Project(project)),
        (_, None) if !sealed => Some(crate::keys::SecretOwner::Workspace),
        (_, None) => None,
    };
    let mut sides = Vec::with_capacity(1 + others.len());
    sides.push(reaching);
    sides.extend(others);
    Ok(SecretAskReach { owner, own, sealed, sides, filed_project })
}

/// A thread named that the record does not hold at all: which wall it
/// was on cannot be known, so it is read as `reaching_of` reads a parent
/// not found, sealed in no compartment (`Reaching::unknown_wall`).
fn unknown_wall_of(thread: &pill_proto::ThreadId) -> pill_proto::Reaching {
    pill_proto::Reaching::work(pill_proto::ReachCtx {
        project: None,
        compartment: None,
        sealed: true,
        root: Some(thread.clone()),
        line: None,
    })
}

/// A secret's value as the member pasted it, as it is kept: at most
/// [`pill_proto::ask::SECRET_VALUE_MOST`] bytes; one line trimmed (a space
/// or a line break caught at its ends is never part of a token); several
/// lines kept exactly as pasted, their last line break too (a key file).
/// Nothing but spaces is none. Never said in a refusal.
fn pasted_secret(value: String) -> Result<Option<zeroize::Zeroizing<String>>, Rejected> {
    // Wiped once it goes, whatever comes of the answer.
    let value = zeroize::Zeroizing::new(value);
    if value.len() > pill_proto::ask::SECRET_VALUE_MOST {
        return Err(Rejected::invalid(format!("a secret is at most {} KiB", pill_proto::ask::SECRET_VALUE_MOST / 1024)));
    }
    if value.trim().is_empty() {
        return Ok(None);
    }
    if value.trim().contains('\n') {
        return Ok(Some(value));
    }
    Ok(Some(value.trim().to_owned().into()))
}

/// What was kept under a name before an answer wrote over it: its value,
/// or, locked by the Vault password, only that it is there.
enum Prior {
    Value(String),
    Locked,
}

/// Whether an answer still carries a secret on its way to the key store
/// (`AnswerValue::Given`'s `secret` or `saved`).
fn answer_carries_secret(command: &Command) -> bool {
    match command {
        Command::AskAnswer(answer) => answer.value.carries_secret(),
        Command::AskAnswerMany(many) => many.answers.iter().any(|one| one.value.carries_secret()),
        _ => false,
    }
}

/// An answer as it comes in, before anything else: the name a secret is
/// kept under (`kept`), and whose work it lends it to (`kept_for`), are the
/// hub's alone to fill, so whatever a caller said of them is dropped; a
/// secret in a batch is refused (each is kept on its own, `ask.answer`);
/// and one sent by anyone but a member is refused with its value dropped
/// unread.
fn secret_answer_first(envelope: &mut Envelope) -> Option<Rejected> {
    let member = matches!(envelope.actor, Actor::Member { .. });
    match &mut envelope.command {
        Command::AskAnswer(answer) => {
            answer.value.clear_kept();
            if answer.value.carries_secret() && !member {
                let _ = answer.value.take_secret();
                return Some(Rejected::not_allowed(SECRET_MEMBERS_ONLY));
            }
            None
        }
        Command::AskAnswerMany(many) => {
            many.answers.iter_mut().for_each(|one| one.value.clear_kept());
            if many.answers.iter().any(|one| one.value.carries_secret()) {
                many.answers.iter_mut().for_each(|one| drop(one.value.take_secret()));
                return Some(if member { Rejected::invalid("a secret is kept on its own, with `ask.answer`: never in a batch") } else { Rejected::not_allowed(SECRET_MEMBERS_ONLY) });
            }
            None
        }
        // `thread.respond` reads its answers from raw JSON in the record, past
        // every check here: one that says what only the hub fills in (a
        // secret's kept name, whether it was new, whose work it lends it to,
        // `kept_for`) or carries a secret is refused, the secret dropped
        // unread.
        Command::ThreadRespond(respond) => {
            if scrub_hub_filled(&mut respond.response) {
                return Some(Rejected::invalid(pill_proto::ask::SECRET_GIVEN_HOW));
            }
            None
        }
        _ => None,
    }
}

/// The fields of a `given` answer only the hub fills in, or only its key
/// store takes: never in a `thread.respond`.
const HUB_FILLED_GIVEN: [&str; 5] = ["kept", "secret", "saved", "fresh", "kept_for"];

/// Takes out of a `thread.respond` response whatever of a `given` answer
/// only the hub fills in or its key store takes (one answer, or a map of
/// parts to answers): whether there was any.
fn scrub_hub_filled(response: &mut serde_json::Value) -> bool {
    fn one(answer: &mut serde_json::Map<String, serde_json::Value>) -> bool {
        HUB_FILLED_GIVEN.iter().fold(false, |found, field| answer.remove(*field).is_some() | found)
    }
    let Some(map) = response.as_object_mut() else { return false };
    if map.contains_key("kind") {
        return one(map);
    }
    map.values_mut().filter_map(serde_json::Value::as_object_mut).fold(false, |found, answer| one(answer) | found)
}

/// The names the hub keeps API providers' keys under begin so.
pub(crate) const API_SECRET_PREFIX: &str = "api:";

/// The name the hub keeps pill-router's key under, in its own store.
pub const PILL_ROUTER_KEY_SECRET: &str = pill_proto::api::PILL_ROUTER_SECRET_NAME;

/// Lets pill-router's key go from the hub's store.
fn let_go_of_pill_router_key(keys: &Keys) {
    if let Err(err) = keys.drop_secret(PILL_ROUTER_KEY_SECRET) {
        eprintln!("pill-hub: pill-router's key was not let go: {err}");
    }
}

/// A pasted secret the store did not keep, as a refusal.
fn secret_not_kept(error: String) -> Rejected {
    Rejected::Failed { error: format!("the secret could not be kept: {error}") }
}

/// Names that begin so are pill-router's, the hub's alone. (Antigravity's
/// leased accounts are named `pill-router:<id>` on a node too: never a
/// secret's name.)
pub(crate) const PILL_ROUTER_SECRET_PREFIX: &str = "pill-router:";
const PILL_ROUTER_RESERVED: &str = "names that begin `pill-router:` are pill-router's key, kept by the hub: connect pill-router in Settings → Harnesses, or name the account's credential otherwise";

/// Whether a secret's name is pill-router's (`pill-router:`), any case.
pub(crate) fn pill_router_reserved(name: &str) -> bool {
    name.trim().get(..PILL_ROUTER_SECRET_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(PILL_ROUTER_SECRET_PREFIX))
}

/// Whether a secret's name is one the hub keeps an API provider's key
/// under: named by `api_provider.add` / `.update` alone.
pub(crate) fn api_reserved(name: &str) -> bool {
    name.trim().get(..API_SECRET_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(API_SECRET_PREFIX))
}

/// Whether a secret's name is dictation's (`dictation:`), any case: a
/// dictation provider's key, kept by the hub for it alone.
pub(crate) fn dictation_reserved(name: &str) -> bool {
    let prefix = pill_proto::dictation::KEY_REF_PREFIX;
    name.trim().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Whether a secret's name is read aloud's (`tts:`), any case: a speech
/// provider's key, kept by the hub for it alone.
pub(crate) fn tts_reserved(name: &str) -> bool {
    let prefix = pill_proto::tts::KEY_REF_PREFIX;
    name.trim().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// The prefix of the name an account's key is kept under when the account
/// names none: `account:` and its name.
const ACCOUNT_CREDENTIAL_PREFIX: &str = pill_proto::ask::ACCOUNT_CREDENTIAL_PREFIX;

/// Whether `name` reads as the name an account's key is kept under: a kept
/// secret's ([`secret_name_ok`]), or `account:` and an account's name,
/// which may have spaces inside it (`account:Claude Max`) but none around
/// it, no line breaks, tabs, special spaces or other control characters,
/// the whole at most [`SECRET_NAME_MOST`] bytes
/// ([`pill_proto::ask::account_credential_name_ok`]).
pub(crate) fn account_credential_ok(name: &str) -> bool {
    if name.starts_with(ACCOUNT_CREDENTIAL_PREFIX) {
        pill_proto::ask::account_credential_name_ok(name)
    } else {
        secret_name_ok(name)
    }
}

/// The credential an account names (`account.add` / `.update`, and an
/// account added with its key), trimmed: never a name the hub keeps for
/// itself, checked first so the refusal says whose it is, then a kept
/// secret's name ([`account_credential_ok`]), never a key pasted where its
/// name goes. Empty, it is the record's to refuse or fill. `keeps`: the
/// account names it already, and may go on naming its own `api:` key, a
/// secret the hub kept for itself, or a name given it before names were
/// checked. `hub_owns`: the hub kept the secret under `name` for itself
/// ([`Keys::hub_owns`]: a sandbox provider's, a channel's or an MCP
/// server's key), which no account names afresh. `derived`: the
/// name is `account:` and the account's name, the member having named no
/// credential, so a refusal speaks of the account's name.
fn account_credential_checked(name: &str, keeps: bool, hub_owns: bool, derived: bool) -> Result<(), Rejected> {
    // Names that begin `signin:` are the hub's sign-in flows' alone.
    if crate::oauth::reserved(name) {
        return Err(Rejected::invalid(format!("names that begin `{}` are the hub's own: name the account's credential otherwise", crate::oauth::FLOW_PREFIX)));
    }
    // Names that begin `pill-router:` are pill-router's key, the hub's
    // alone: no account names one, so none is ever sent elsewhere.
    if pill_router_reserved(name) {
        return Err(Rejected::invalid(PILL_ROUTER_RESERVED));
    }
    // Names that begin `sandbox_thread:` are the links of threads'
    // sandboxes, the hub's alone.
    if crate::sandbox_links::reserved_secret(name) {
        return Err(Rejected::invalid(format!("names that begin `{}` are threads' sandbox links, kept by the hub: name the account's credential otherwise", crate::sandbox_links::SECRET_PREFIX)));
    }
    // Names that begin `remote_mcp:` are hosted MCP servers' sign-ins.
    if crate::remote_mcp::reserved(name) {
        return Err(Rejected::invalid(format!("names that begin `{}` are hosted MCP servers' sign-ins, kept by the hub: name the account's credential otherwise", crate::remote_mcp::TOKEN_PREFIX)));
    }
    // Names that begin `dictation:` are dictation providers' keys.
    if dictation_reserved(name) {
        return Err(Rejected::invalid(format!("names that begin `{}` are dictation's keys, kept by the hub: set dictation's key in Settings, or name the account's credential otherwise", pill_proto::dictation::KEY_REF_PREFIX)));
    }
    // Names that begin `tts:` are read aloud's providers' keys.
    if tts_reserved(name) {
        return Err(Rejected::invalid(format!("names that begin `{}` are read aloud's keys, kept by the hub: set read aloud's key in Settings, or name the account's credential otherwise", pill_proto::tts::KEY_REF_PREFIX)));
    }
    // Names that begin `integration-setup:` are a profile's secret staged
    // for an owner's setup ask, the hub's alone ([`staged_setup_reserved`]):
    // no account names one, kept or not.
    if staged_setup_reserved(name) {
        return Err(Rejected::invalid(STAGED_SETUP_RESERVED));
    }
    // Names that begin `staging:key:` are a provider key staged for a
    // thread's ask, the hub's alone until its yes: no account names one.
    if key_staging_reserved(name) {
        return Err(Rejected::invalid(format!("names that begin `{}` are provider keys staged for an ask, kept by the hub: name the account's credential otherwise", pill_proto::api::KEY_STAGING_PREFIX)));
    }
    // Names that begin `api:` are the keys the hub kept for API providers:
    // only `api_provider.add` / `.update` name one.
    if api_reserved(name) && !keeps {
        return Err(Rejected::invalid(format!("names that begin `{API_SECRET_PREFIX}` are API providers' keys, kept by the hub: add an API provider with api_provider.add, or name the account's credential otherwise")));
    }
    // A secret the hub chose the name of and kept for itself: an account
    // naming it would send it to its own address.
    if !name.is_empty() && !keeps && hub_owns {
        return Err(Rejected::invalid(format!("`{name}` is kept by the hub for itself: name the account's credential otherwise")));
    }
    if !name.is_empty() && !keeps && !account_credential_ok(name) {
        if derived {
            return Err(Rejected::invalid(pill_proto::ask::account_name_as_credential_refused()));
        }
        // `account:` and a name may have spaces inside it: said as it is read.
        if name.starts_with(ACCOUNT_CREDENTIAL_PREFIX) {
            return Err(Rejected::invalid(format!(
                "`credential` is the name of a kept secret: `{ACCOUNT_CREDENTIAL_PREFIX}` and a name, which may have spaces inside it but none around it, no line breaks, tabs, special spaces or control characters, at most {SECRET_NAME_MOST} bytes: paste the secret itself in Settings"
            )));
        }
        return Err(Rejected::invalid(format!("`credential` is the name of a kept secret (no spaces or line breaks, at most {SECRET_NAME_MOST} bytes): paste the secret itself in Settings")));
    }
    Ok(())
}

/// The settings the hub finishes whose yes is spent when it is refused as
/// it is told, as a job's is: done again at a later start it would act on
/// whatever changed since, unseen (a key tried, a sign-in started, an
/// account added again under the name removed, a rollout started).
fn spent_when_refused(command: &Command) -> bool {
    matches!(
        command,
        Command::ApiProviderTest(_)
            | Command::AccountDiscoverModels(_)
            | Command::AccountSignIn(_)
            | Command::AccountCancelSignIn(_)
            | Command::HarnessAdd(_)
            | Command::HarnessSetVersion(_)
            | Command::WorkspaceSetReleaseChannel(_)
            // Auto-update starts rollouts unasked: a yes refused is never
            // told again at a later start over what was set since.
            | Command::WorkspaceSetAutoUpdate(_)
            | Command::FleetUpdateStart(_)
            | Command::AccountRemove(_)
            | Command::ApiProviderRemove(_)
            | Command::HarnessSignIn(_)
            | Command::HarnessUpdate(_)
            | Command::SidebarPageAuthDisconnect(_)
            // A key set up for a thread (TP-3): refused, it is spent, and a
            // key staged for it is let go with it.
            | Command::ApiProviderAdd(_)
            | Command::ApiProviderUpdate(_)
            | Command::PillRouterConnect(_)
            | Command::PillRouterUpdate(_)
            // An account's key or address, or a decisions provider's key,
            // refused as it is told (its key no longer the thread's to
            // name, a sign-in held under it since): spent, never done
            // again unseen at a later start over whatever changed since.
            | Command::AccountAdd(_)
            | Command::AccountUpdate(_)
            | Command::ProviderAdd(_)
            // A thread's computer use stopped: refused as it is told (no
            // machine it drives now), it is spent. Done again at a later
            // start it would cut a later turn of that thread nobody asked
            // to stop.
            | Command::ThreadCuaStop(_)
            // A fresh look, a settings pane or the system's question on a
            // node (`hub_acts_first`): refused when the node is away, as it
            // means something only now. Spent, the thread is told; kept, it
            // would be tried again at a later start, before nodes are back,
            // and refused again unseen.
            | Command::NodeCuaRefresh(_)
            | Command::NodeCuaPermissionOpen(_)
            | Command::NodeCuaPermissionRequest(_)
            // A sandbox provider's key or custom plugin (its key tried, its
            // program run): refused, spent the same way.
            | Command::SandboxProviderAdd(_)
            | Command::SandboxProviderUpdate(_)
            | Command::PluginAttach(_)
            // An integration connected: refused as it is told (a plugin of
            // the owner's under its id no longer passes its checks), it is
            // spent. Done again at a later start it would connect one he
            // has since cleared the way for, unasked.
            | Command::IntegrationConnect(_)
            // A Git account's sign-in or login changed: done again at a later
            // start, it would move its profile, and wipe the machine that
            // leaves, over whatever was changed since.
            | Command::GitAccountUpdate(_)
    ) || pill_proto::hub_runs_integration_setup(command)
}

/// The most asks one answer's batch reads on the point look-ups' readers
/// ([`crate::record::Record::read_fast`]): those readers are for reads by
/// key that stay short, and a member's "Take all" over a long Inbox is
/// still a batch of look-ups by key. A larger batch (`ask.answer_many`
/// takes any number) reads its asks on the shared readers (`read_asks`)
/// so it never holds up the few readers every short read counts on.
const FAST_ANSWER_BATCH_MOST: usize = 64;

/// Whether `event` took a row naming a secret the hub may have named away,
/// or may have changed what one names: what `drops_secrets` weighs a
/// command for, told after the fact (the tripwire in
/// `WayIn::apply_now_unboxed`). A channel's, a Git account's, an MCP server's or a
/// sandbox provider's removal, or a change to one. Of an MCP server's or a
/// sandbox provider's changes, only one that says it changed its
/// `secrets` or `credential` (or says nothing of what changed): a test's
/// status (`mcp_server.test`), its access (`mcp_server.set_access`) or
/// what a provider describes of itself (`sandbox.described`) names no
/// other secret.
fn event_may_drop_secrets(event: &pill_proto::Event) -> bool {
    use pill_proto::EventKind;
    let changed = |what: &str| match event.detail.get("changed").and_then(Value::as_array) {
        Some(changed) => changed.iter().any(|one| one.as_str() == Some(what)),
        None => true,
    };
    match event.kind {
        EventKind::ChannelRemoved | EventKind::ChannelUpdated | EventKind::GitAccountRemoved | EventKind::GitAccountUpdated | EventKind::McpServerRemoved | EventKind::SandboxProviderRemoved => true,
        EventKind::McpServerUpdated => changed("secrets"),
        EventKind::SandboxProviderUpdated => changed("credential"),
        _ => false,
    }
}

/// The commands whose doing starts on the hub before the record is told (a
/// pasted key kept, a program run), and are the owner's alone there: what a
/// member who is no owner is told only the owner does.
fn runs_for_the_owner(command: &Command) -> Option<&'static str> {
    match command {
        Command::SandboxProviderAdd(_) => Some("adds a sandbox provider"),
        Command::SandboxProviderUpdate(_) => Some("changes a sandbox provider"),
        Command::PluginAttach(_) => Some("attaches a plugin"),
        Command::McpServerAdd(_) => Some("adds an MCP server"),
        Command::McpServerUpdate(_) => Some("changes an MCP server"),
        _ => None,
    }
}

/// A command after which a secret the hub named may no longer be named by
/// any row: a sandbox provider, a channel, a Git account or an MCP server
/// removed or changed. A member's answer that applies one a thread asked
/// for is weighed by its ask (`asks_drop_secrets`, `WayIn::drops_secrets`).
fn drops_secrets_direct(command: &Command) -> bool {
    matches!(
        command,
        Command::SandboxProviderRemove(_)
            | Command::SandboxProviderUpdate(_)
            | Command::ChannelRemove(_)
            | Command::ChannelUpdate(_)
            | Command::GitAccountRemove(_)
            | Command::GitAccountUpdate(_)
            | Command::McpServerRemove(_)
            | Command::McpServerUpdate(_)
    )
}

/// Whether a yes to `ask` may apply, inside the answer, a setting a thread
/// asked for that is one of `drops_secrets_direct`'s: a channel, a Git
/// account or an MCP server removed or changed. The record applies every
/// setting on the yes itself but those the hub finishes (`hub_finishes`),
/// which the hub sends again as the member's own command. Only these
/// commands take a channel, a Git account or an MCP server away or change
/// the secrets it names (the record removes those rows nowhere else, and
/// `mcp_server.set_access` changes no secret), so no other setting drops
/// a secret one of them names.
///
/// Read off every part, answered or not: a part answered before, or by
/// another answer of the same batch, is applied with the rest.
fn asks_drop_secrets(ask: &pill_proto::Ask) -> bool {
    ask.parts.iter().any(|part| match &part.spec {
        pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } => drops_secrets_direct(command) && !pill_proto::hub_finishes(command),
        _ => false,
    })
}

/// The Git accounts a yes to `ask` may remove: read off every part, as
/// `asks_drop_secrets` is.
pub(crate) fn git_accounts_removed_by(ask: &pill_proto::Ask) -> impl Iterator<Item = &pill_proto::GitAccountId> {
    ask.parts.iter().filter_map(|part| match &part.spec {
        pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } => match &**command {
            Command::GitAccountRemove(remove) => Some(&remove.git_account),
            _ => None,
        },
        _ => None,
    })
}

/// Every secret name any row of the record names, trimmed: accounts'
/// credentials, providers', dictation's and read aloud's key refs, connections' and
/// projects' sent credentials, sandbox providers', the old personal
/// channel's, channels' secrets and Git accounts' sign-ins. A secret in
/// this list is in use and is never dropped by the hub's cleanup.
pub(crate) fn secret_refs_in(store: &pill_record::SqliteStore) -> Result<std::collections::BTreeSet<String>, pill_record::StoreError> {
    secret_refs_in_except(store, None)
}

/// The same, but for what the account named `except` names.
pub(crate) fn secret_refs_in_except(store: &pill_record::SqliteStore, except: Option<&str>) -> Result<std::collections::BTreeSet<String>, pill_record::StoreError> {
    let mut names = std::collections::BTreeSet::new();
    let mut add = |name: &str| {
        let name = name.trim();
        if !name.is_empty() {
            names.insert(name.to_owned());
        }
    };
    for row in store.all::<Account>()?.into_iter().filter(|row| except != Some(row.name.as_str())) {
        add(&row.credential);
    }
    for row in store.all::<pill_proto::Provider>()? {
        add(&row.key_ref);
    }
    for row in store.all::<pill_proto::Connection>()? {
        add(row.credential.as_deref().unwrap_or_default());
    }
    for row in store.all::<pill_proto::Project>()? {
        row.settings.sent.credentials.iter().for_each(|c| add(c));
    }
    if let Some(row) = store.find::<pill_proto::Dictation>(pill_proto::DICTATION_KEY)? {
        add(&row.transcription.key_ref);
    }
    if let Some(row) = store.find::<pill_proto::Tts>(pill_proto::TTS_KEY)? {
        add(&row.config.key_ref);
    }
    if let Some(row) = store.find::<Workspace>(WORKSPACE_KEY)? {
        row.sandbox_providers.iter().for_each(|p| add(p.credential.as_deref().unwrap_or_default()));
        if let Some(personal) = &row.personal_channel {
            add(&personal.key_ref);
        }
    }
    for row in store.all::<pill_proto::Channel>()? {
        row.secrets.iter().for_each(|s| add(&s.secret_ref));
    }
    for row in store.all::<pill_proto::GitAccount>()? {
        if let pill_proto::GitSignIn::App { secret_ref, .. } = &row.sign_in {
            add(secret_ref);
        }
    }
    for row in store.all::<pill_proto::McpServerRow>()? {
        row.secrets.iter().for_each(|s| add(&s.secret_ref));
    }
    Ok(names)
}

/// Where a message's or an answer's files go: to a thread, to the
/// thread of an ask, or to a deliverable's project with a note or a reply
/// on it (`WayIn::note_carried`).
enum Carried {
    Thread(pill_proto::ThreadId),
    Ask(pill_proto::AskId),
    Deliverable(pill_proto::DeliverableId),
    DeliverableNote(pill_proto::DeliverableNoteId),
}

/// The files a command carries to a thread, as the hub filled them in
/// ([`WayIn::fill_stored`]): a message's (`thread.send_attached`), and an
/// answer's file parts, each to its ask's thread. None for any other
/// command.
fn carried_by(command: &Command) -> Vec<(Carried, Vec<pill_proto::AttachmentId>)> {
    // The files an answer uploads and those attached to its note, each
    // once.
    let answered = |ask: &pill_proto::AskId, value: &pill_proto::AnswerValue, noted: &[pill_proto::StoredFile]| {
        let uploaded = match value {
            pill_proto::AnswerValue::Files { stored, .. } => stored.as_slice(),
            _ => &[],
        };
        let mut ids: Vec<pill_proto::AttachmentId> = Vec::new();
        for file in uploaded.iter().chain(noted) {
            if !ids.contains(&file.id) {
                ids.push(file.id.clone());
            }
        }
        (!ids.is_empty()).then(|| (Carried::Ask(ask.clone()), ids))
    };
    match command {
        Command::ThreadSendAttached(send) if !send.stored.is_empty() || !send.promoted_files.is_empty() => {
            let mut ids: Vec<pill_proto::AttachmentId> = send.stored.iter().map(|meta| meta.id.clone()).collect();
            for kept in &send.promoted_files {
                if !ids.contains(&kept.meta.id) {
                    ids.push(kept.meta.id.clone());
                }
            }
            vec![(Carried::Thread(send.thread.clone()), ids)]
        }
        Command::AskAnswer(a) => answered(&a.ask, &a.value, &a.note_stored).into_iter().collect(),
        Command::AskAnswerMany(a) => a.answers.iter().filter_map(|one| answered(&one.ask, &one.value, &one.note_stored)).collect(),
        // A dismissal's note's files, to the thread that asked.
        Command::AskWithdraw(a) if !a.note_stored.is_empty() => vec![(Carried::Ask(a.ask.clone()), a.note_stored.iter().map(|file| file.id.clone()).collect())],
        // A note's or a reply's files, into the deliverable's project: the
        // threads of work there read them when they are told of it.
        Command::DeliverableNoteAdd(a) if !a.stored.is_empty() => vec![(Carried::Deliverable(a.deliverable.clone()), a.stored.iter().map(|file| file.id.clone()).collect())],
        Command::DeliverableNoteUpdate(a) if !a.stored.is_empty() => vec![(Carried::DeliverableNote(a.note.clone()), a.stored.iter().map(|file| file.id.clone()).collect())],
        // A send's replies' files (#36396), each into its note's project.
        Command::DeliverableNoteSendBatch(pill_proto::DeliverableNoteSendBatch { replies, .. }) | Command::DeliverableAnswerReview(pill_proto::DeliverableAnswerReview { replies, .. }) => replies
            .iter()
            .filter(|reply| !reply.stored.is_empty())
            .map(|reply| (Carried::DeliverableNote(reply.note.clone()), reply.stored.iter().map(|file| file.id.clone()).collect()))
            .collect(),
        _ => Vec::new(),
    }
}

/// The kept files the outward drafts of an `ask.raise` or an `ask.update`
/// attach by their ids. None for any other command.
fn drafted_by(command: &Command) -> Vec<pill_proto::AttachmentId> {
    let parts: Vec<&pill_proto::NewPart> = match command {
        Command::AskRaise(raise) => raise.parts.iter().collect(),
        Command::AskUpdate(update) => update.add_parts.iter().chain(&update.replace_parts).collect(),
        _ => return Vec::new(),
    };
    parts
        .into_iter()
        .filter_map(|part| match &part.spec {
            pill_proto::PartSpec::OutwardDraft { attachments, .. } => Some(attachments),
            _ => None,
        })
        .flatten()
        .filter_map(|file| file.attachment.clone())
        .collect()
}

/// The kept file a deliverable is registered as, or a revision's bytes are.
/// None for any other command, or one kept elsewhere.
fn deliverable_file(command: &Command) -> Option<&pill_proto::AttachmentId> {
    match command {
        Command::DeliverableRegister(pill_proto::DeliverableRegister { source: Some(pill_proto::DeliverableSource::Artifact { attachment }), .. }) => Some(attachment),
        Command::DeliverableCommitRevision(pill_proto::DeliverableCommitRevision { content_ref: pill_proto::RevisionContentRef::Attachment { attachment }, .. }) => Some(attachment),
        _ => None,
    }
}

/// The kept files an `ask.raise` or an `ask.update` shows: in its blocks,
/// its parts' and their options', and among the pictures and files it
/// brings ([`ask_kept_refs`]), each checked by now
/// ([`WayIn::ask_attachments_checked`]). None for any other command.
#[inline(never)]
fn shown_by(command: &Command) -> Vec<pill_proto::AttachmentId> {
    if !matches!(command, Command::AskRaise(_) | Command::AskUpdate(_)) {
        return Vec::new();
    }
    ask_kept_refs(&mut command.clone()).attachments.iter().filter_map(|at| kept_file_named(at)).collect()
}

/// Every kept file a command leaves the record naming, or marks once taken:
/// what it carries ([`carried_by`]), its outward drafts' ([`drafted_by`]),
/// what an ask shows ([`shown_by`]), a deliverable's own file and a
/// revision's bytes ([`deliverable_file`]).
fn kept_files_named(command: &Command) -> Vec<pill_proto::AttachmentId> {
    let mut named: Vec<pill_proto::AttachmentId> = carried_by(command).into_iter().flat_map(|(_, ids)| ids).collect();
    named.extend(drafted_by(command));
    named.extend(shown_by(command));
    named.extend(deliverable_file(command).cloned());
    named
}

/// Holds the files a command names ([`kept_files_named`]) from being let go
/// of ([`crate::deliverables::hold_kept`]).
async fn hold_named(command: &Command) -> Vec<tokio::sync::RwLockReadGuard<'static, ()>> {
    crate::deliverables::hold_kept(&kept_files_named(command)).await
}

/// The files the hub read where a thread runs and kept for its message
/// ([`WayIn::promote_files`]), to the thread it goes to: the only ones a
/// thread of work's message carries into that thread's project
/// ([`WayIn::after_files`]). None for any other command.
fn promoted_by(command: &Command) -> Vec<(Carried, Vec<pill_proto::AttachmentId>)> {
    match command {
        Command::ThreadSendAttached(send) if !send.promoted_files.is_empty() => vec![(Carried::Thread(send.thread.clone()), send.promoted_files.iter().map(|kept| kept.meta.id.clone()).collect())],
        _ => Vec::new(),
    }
}

/// The files a thread's message names that the hub reads where it runs and
/// keeps ([`WayIn::files_to_promote`]), and whether it runs in a cloud
/// sandbox, whose files go with it: none left as a path there.
struct ToPromote {
    files: Vec<pill_proto::attach::FileRef>,
    sandboxed: bool,
}

/// Why a message is refused for a file it names that could not be read, in
/// words naming the path ([`WayIn::promote_files`]).
fn promoted_unread(path: &str, sandboxed: bool, why: &crate::files::FileError) -> String {
    let path = path.trim();
    if sandboxed {
        format!("{path} could not be sent ({why}): files in a cloud sandbox go with the message, so name a file that is there, or leave it out")
    } else {
        format!("{path} could not be sent: {why}")
    }
}

/// The most files one `thread.send_attached` keeps of those a thread names
/// by their paths where it runs, and the most bytes they come to together
/// ([`WayIn::promote_files`]).
const PROMOTED_FILES_MOST: usize = 64;
const PROMOTED_BYTES_MOST: u64 = 128 << 20;

/// The most a small page an ask shows by its `path` is read for, to keep
/// with it: what the app reads of one shown from a thread's folder.
const ASK_PAGE_MOST: u64 = 1 << 20;

/// The most files one `ask.raise` or `ask.update` keeps of those it names
/// by their paths, and the most bytes they come to together
/// ([`WayIn::keep_ask_media`]).
const ASK_FILES_MOST: usize = 64;
const ASK_BYTES_MOST: u64 = 128 << 20;

/// A file an ask names by its path where its thread runs, to be kept with
/// it ([`WayIn::keep_ask_media`]): a piece of media or a file it brings,
/// or a small page (`page`), read as text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AskFile {
    path: String,
    page: bool,
}

/// The files kept for an ask: their ids, to forget should the record not
/// take it, and what each is named by in it.
type KeptForAsk = (Vec<pill_proto::AttachmentId>, Vec<pill_proto::command::KeptAskMedia>);

/// A wiki's picture an ask names, to be kept with it
/// ([`WayIn::ask_wiki_assets`]).
#[derive(Clone, Debug)]
struct AskWikiAsset {
    asset: pill_proto::WikiAsset,
    /// Every way the ask names it: its link, in any spelling.
    names: Vec<String>,
    /// Whose it is kept as, and the thread it is noted as made in.
    sender: crate::attachments::Sender,
    made_in: Option<ThreadId>,
}

/// What an ask shows a picture or a file by, said as one it names is
/// refused.
const ASK_SHOWS_INSTEAD: &str = "Show a wiki picture as `pill-wiki-asset://was_…` (its `uri`), a kept file as `pill-att://att_…`, a file by its path in your folder, or bring a deliverable in `deliverables`";

/// A wiki's picture an ask may not show, or that is not there: said alike,
/// so nothing says which.
fn no_wiki_picture(at: &str) -> Rejected {
    Rejected::invalid(format!("{} is not a wiki picture this ask may show: `wiki_asset_list` lists the ones you read. {ASK_SHOWS_INSTEAD}", echoed(at)))
}

/// The kept file an ask names by `at`: `pill-att://` and its id, or its id
/// alone, exactly as the hub writes it.
fn kept_file_named(at: &str) -> Option<pill_proto::AttachmentId> {
    let id = at.strip_prefix("pill-att://").unwrap_or(at);
    pill_proto::AttachmentId::parse(id).ok().filter(|parsed| parsed.as_str() == id)
}

/// What an `ask.raise` or `ask.update` names of what the hub keeps already.
fn ask_kept_refs(command: &mut Command) -> pill_proto::command::AskKeptRefs {
    match command {
        Command::AskRaise(raise) => raise.files_mut().kept_refs(),
        Command::AskUpdate(update) => update.files_mut().kept_refs(),
        _ => pill_proto::command::AskKeptRefs::default(),
    }
}

/// The files an `ask.raise` or `ask.update` names by their paths, each
/// once, with the type the ask said of it first (a block's `mime`, a file's
/// `media_type`).
fn ask_files_wanted(command: &mut Command) -> Vec<(AskFile, Option<String>)> {
    let named = match command {
        Command::AskRaise(raise) => raise.files_mut().named(),
        Command::AskUpdate(update) => update.files_mut().named(),
        _ => return Vec::new(),
    };
    let mut wanted: Vec<(AskFile, Option<String>)> = Vec::new();
    for (path, page, said) in named {
        let file = AskFile { path, page };
        match wanted.iter_mut().find(|(known, _)| *known == file) {
            Some((_, known)) => {
                if known.is_none() {
                    *known = said;
                }
            }
            None => wanted.push((file, said)),
        }
    }
    wanted
}

/// An ask's blocks and what it brings, checked as the record checks them
/// (`check_ask_blocks`, `Attachment::check`), in its words: an update's
/// blocks with the parts it adds or rewrites (the record checks the whole
/// ask they make, which holds at least these).
fn check_ask_files(command: &Command) -> Result<(), String> {
    fn options(part: &pill_proto::ask::NewPart) -> Vec<&[pill_proto::ReviewBlock]> {
        match &part.spec {
            pill_proto::ask::PartSpec::Choice { options, .. } => options.iter().map(|o| o.blocks.as_slice()).collect(),
            _ => Vec::new(),
        }
    }
    match command {
        Command::AskRaise(raise) => {
            let placed: Vec<_> = raise.parts.iter().map(|p| (p.blocks.as_slice(), options(p))).collect();
            pill_proto::check_ask_blocks(&raise.blocks, &placed)?;
            raise.attachments.iter().try_for_each(pill_proto::ask::Attachment::check)
        }
        Command::AskUpdate(update) => {
            let placed: Vec<_> = update.add_parts.iter().chain(&update.replace_parts).map(|p| (p.blocks.as_slice(), options(p))).collect();
            pill_proto::check_ask_blocks(update.blocks.as_deref().unwrap_or_default(), &placed)
        }
        _ => Ok(()),
    }
}

/// What becomes of an ask whose file could not be read to keep with it.
#[derive(Debug, PartialEq, Eq)]
enum Unread {
    /// Its path left as it was, read from its machine as before.
    Left,
    /// The ask refused, rather than raised showing nothing.
    Refused,
}

/// A file a thread in a cloud sandbox names is gone with its sandbox, so
/// one not read refuses its ask (a helper read over another thread's
/// sandbox too, told by its sandbox being away). On a machine, one too
/// large to keep ([`crate::attachments::UPLOAD_MOST`]), or one on a
/// machine away, is left where it is; anything else (not there, outside
/// what the thread may read, empty) refuses it.
fn when_unread(sandboxed: bool, why: &crate::files::FileError) -> Unread {
    if sandboxed || why.sandbox_away() {
        return Unread::Refused;
    }
    if why.too_large() || why.machine_away() {
        Unread::Left
    } else {
        Unread::Refused
    }
}

/// What a contact's conversation is told of a file its machine or cloud
/// sandbox was away for: that the source is offline, never which machine.
const SOURCE_OFFLINE: &str = "the source is offline";

/// Why an ask is refused for a file it names that could not be read, in
/// words naming the path; a contact's conversation is never told what the
/// machine said (it may name the machine's own folders, or the machine),
/// only that the source is offline when it was away.
fn ask_file_unread(path: &str, sandboxed: bool, own_only: bool, why: &crate::files::FileError) -> String {
    let path = path.trim();
    let why = match why {
        // Its machine or sandbox away: said so, never naming which.
        why if own_only && (why.machine_away() || why.sandbox_away()) => SOURCE_OFFLINE.to_owned(),
        crate::files::FileError::Machine(_) if own_only => "not in this conversation's folder".to_owned(),
        why => why.to_string(),
    };
    if sandboxed {
        format!("{path} could not be read to keep with the ask ({why}): files in a cloud sandbox go with it, so name a file that is there, or leave it out")
    } else {
        format!("{path} could not be read to keep with the ask ({why}): name a file that is there, or leave it out")
    }
}

/// What an ask brings by a path where its thread runs that the hub never
/// reads to keep with it ([`local_attachment`]).
#[derive(Debug, PartialEq, Eq)]
enum LocalAttachment {
    /// A picture or a file named by a `file://` address.
    FileUri { at: String, picture: bool },
    /// A link to a `file://` address or a local path.
    Link { at: String },
}

impl LocalAttachment {
    /// Why an ask from a thread in a cloud sandbox is refused for it: the
    /// path goes with the sandbox, so it is named as one the hub keeps.
    /// The path is echoed one line, cut short ([`echoed`]).
    fn refused(&self) -> String {
        match self {
            LocalAttachment::FileUri { at, picture } => {
                let kind = if *picture { "picture" } else { "file" };
                format!(
                    "{} is a `file://` address in a cloud sandbox, which goes with the sandbox: name the {kind} by its bare path in this thread's workspace or folder, without `file://`, so the hub keeps a copy with the ask",
                    echoed(at)
                )
            }
            LocalAttachment::Link { at } => {
                let bare = if file_uri(at) { " without `file://`" } else { "" };
                format!(
                    "{} is a path in a cloud sandbox, which goes with the sandbox, brought as a link: attach it with `kind: \"file\"` (or `kind: \"picture\"` for an image) by its bare path{bare}, so the hub keeps a copy with the ask; or bring a web address (`https://...`) as the link",
                    echoed(at)
                )
            }
        }
    }
}

/// The most characters of a path a refusal echoes.
const ECHOED_MOST: usize = 200;

/// A path as a refusal echoes it: on one line (any control character a
/// space) and at most [`ECHOED_MOST`] characters, cut short with `…`.
fn echoed(at: &str) -> String {
    let mut chars = at.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut said: String = chars.by_ref().take(ECHOED_MOST).collect();
    if chars.next().is_some() {
        said.push('\u{2026}');
    }
    said
}

/// Whether `at` is a `file:` address, its case aside.
fn file_uri(at: &str) -> bool {
    at.get(..5).is_some_and(|head| head.eq_ignore_ascii_case("file:"))
}

/// Whether a link's `at` names a path on a machine rather than a web
/// address, as the app reads one (`evidencePath`, `attachmentKind.ts`): a
/// `file:` address, or a path absolute (`/`, never `//`, a web address with
/// no scheme), from home (`~/`), relative (`./`, `../`), or Windows' (`\`,
/// `C:\`, `C:/`); or a name with no scheme that reads as a file
/// ([`names_a_file`]: `shots/a.png`, `README.md`).
fn local_link(at: &str) -> bool {
    let at = at.trim();
    if file_uri(at) {
        return true;
    }
    if at.starts_with('/') {
        return !at.starts_with("//");
    }
    if ["~/", "./", "../", "\\"].iter().any(|lead| at.starts_with(lead)) {
        return true;
    }
    let bytes = at.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        return true;
    }
    names_a_file(at)
}

/// The endings a name with no folder from a root, home or here is a file
/// by, as the app knows them (`fileLinks.ts`: `PICTURE`, `MEDIA`, `HTML`,
/// `BINARY`; `attachmentKind.ts`: `TEXT_NAMED`).
const FILE_ENDINGS: &[&str] = &[
    // Pictures.
    "png", "jpg", "jpeg", "gif", "webp", "svg", "avif",
    // Clips, PDFs and recordings.
    "mp4", "m4v", "webm", "mov", "pdf", "mp3", "m4a", "wav", "ogg", "oga", "opus", "aac", "flac", "weba",
    // Pages.
    "html", "htm",
    // Never text.
    "heic", "heif", "tif", "tiff", "dng",
    // Text, by name.
    "md", "mdx", "txt", "json", "jsonl", "csv", "tsv", "log", "yaml", "yml", "toml", "ts", "tsx", "js", "jsx", "mjs", "cjs", "vue", "svelte", "rs", "py", "sh", "zsh", "sql", "diff", "patch", "css", "scss",
    "xml", "env", "ini", "conf", "cfg", "lock", "go", "rb", "php", "java", "kt", "swift", "cs", "c", "h", "cpp", "hpp",
];

/// Whether a name with no scheme reads as a file's path, as the app reads
/// one (`looksLikePath` then `evidencePath`): one word of at most 300
/// characters, maybe in folders (`[A-Za-z0-9_@.+-]` each), ending in a
/// name that starts with no dot and an ending of 1 to 8 letters or digits
/// the app knows ([`FILE_ENDINGS`]); never a version (`v1.2.3`, `1.2`), an
/// address (`pill.dev`, `ops@example.com`) or a bare reference (`ABC-123`).
fn names_a_file(at: &str) -> bool {
    let at = at.trim();
    if at.is_empty() || at.chars().count() > 300 || at.chars().any(char::is_whitespace) {
        return false;
    }
    let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '@' | '.' | '+' | '-');
    let (folders, name) = match at.rsplit_once('/') {
        Some((folders, name)) => (Some(folders), name),
        None => (None, at),
    };
    if folders.is_some_and(|folders| folders.split('/').any(|folder| folder.is_empty() || !folder.chars().all(in_name))) {
        return false;
    }
    let Some((stem, ending)) = name.rsplit_once('.') else { return false };
    if stem.is_empty() || stem.starts_with('.') || !stem.chars().all(in_name) || ending.is_empty() || ending.len() > 8 || !ending.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    // A version (`1.2.3`), an address with no folder (`ops@example.com`),
    // or a name ending in digits (`v1.2.3`).
    if at.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())) || (at.contains('@') && !at.contains('/')) || ending.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    FILE_ENDINGS.contains(&ending.to_ascii_lowercase().as_str())
}

/// The first of what an ask raised brings by a path the hub never reads
/// to keep with it ([`LocalAttachment`]): a picture or a file named by a
/// `file://` address, or a link to one or to a local path. Pure, so an ask
/// bringing none reads nothing more. Only `ask.raise` brings attachments.
fn local_attachment(command: &Command) -> Option<LocalAttachment> {
    let Command::AskRaise(raise) = command else { return None };
    raise.attachments.iter().find_map(|attachment| match attachment {
        pill_proto::ask::Attachment::Picture { at } if file_uri(at.trim()) => Some(LocalAttachment::FileUri { at: at.trim().to_owned(), picture: true }),
        pill_proto::ask::Attachment::File { at, .. } if file_uri(at.trim()) => Some(LocalAttachment::FileUri { at: at.trim().to_owned(), picture: false }),
        pill_proto::ask::Attachment::Link { at, .. } if local_link(at) => Some(LocalAttachment::Link { at: at.trim().to_owned() }),
        _ => None,
    })
}

/// A kept file the member made a wiki's picture of, and what its upload
/// was filled with: noted by the command's id and let go only once the
/// record took the upload ([`WayIn::after_files`]).
struct Promotion {
    attachment: pill_proto::AttachmentId,
    noted: crate::wiki_assets::Promoted,
}

/// The files one answer names, uploaded as its value or attached to its
/// note, each once: a part naming more than it takes is the record's to
/// refuse, and named none here.
fn answer_files(value: &pill_proto::AnswerValue, note_files: &[pill_proto::AttachmentId]) -> Vec<pill_proto::AttachmentId> {
    let uploaded: &[pill_proto::AttachmentId] = match value {
        pill_proto::AnswerValue::Files { files, .. } if files.len() <= pill_proto::ask::FILE_PART_MOST => files,
        _ => &[],
    };
    let mut ids: Vec<pill_proto::AttachmentId> = Vec::new();
    for id in uploaded.iter().chain(&noted_files(note_files)) {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    ids
}

/// The files a note names, each once: a note naming more than it takes is
/// the record's to refuse, and named none here.
fn noted_files(note_files: &[pill_proto::AttachmentId]) -> Vec<pill_proto::AttachmentId> {
    let mut ids: Vec<pill_proto::AttachmentId> = Vec::new();
    if note_files.len() <= pill_proto::ask::FILE_PART_MOST {
        for id in note_files {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
    }
    ids
}

/// What a kept file a message or an answer names is refused as when it is
/// not one its sender may use: the words of one the hub does not keep
/// ([`crate::attachments::kept_for`]), so a guess learns nothing.
fn not_kept(id: &pill_proto::AttachmentId) -> String {
    format!("no file `{id}` is kept on the hub: upload it with `attachment.upload` and name the id it gives")
}

/// A failure of the record's, in words.
fn failed(err: impl std::fmt::Display) -> Rejected {
    Rejected::Failed { error: err.to_string() }
}

/// A pasted value, trimmed and taken: none when it was left empty.
fn pasted_value(value: &mut Option<pill_proto::dictation::PastedKey>) -> Option<String> {
    value.take().map(|v| v.0.trim().to_owned()).filter(|v| !v.is_empty())
}

/// A name's part of a secret's name: lowercase, with only letters, digits
/// and `. _ @ -`.
pub(crate) fn secret_slug(text: &str) -> String {
    let slug: String = text
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '-') { c } else { '-' })
        .take(48)
        .collect();
    let slug = slug.trim_matches('-').to_owned();
    if slug.is_empty() { "secret".into() } else { slug }
}

/// The longest name a kept secret has.
pub(crate) const SECRET_NAME_MOST: usize = 128;

/// Whether `name` reads as a kept secret's name: not empty, no spaces,
/// line breaks or other control characters, and not too long. A secret's
/// value pasted where its name goes is refused, without saying it back.
pub(crate) fn secret_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= SECRET_NAME_MOST && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Whether a secret's name is one the hub keeps for itself alone: an API
/// provider's key (`api:`) or a sign-in flow's (`signin:`). No channel,
/// Git account, sandbox provider or plugin ever names one: it would be
/// handed a key it was never given.
fn hub_reserved(name: &str) -> bool {
    api_reserved(name)
        || pill_router_reserved(name)
        || crate::oauth::reserved(name)
        || crate::sandbox_links::reserved_secret(name)
        || crate::remote_mcp::reserved(name)
        || staged_setup_reserved(name)
        || key_staging_reserved(name)
        // A password manager source's own credential and key (VS-1): never
        // a credential a channel, a connection or a reader names.
        || pill_proto::vault::source_secret_reserved(name)
}

/// Whether `name` begins [`pill_proto::INTEGRATION_SETUP_SECRET_PREFIX`] in
/// any case, padded or not: never a name a credential, a connection or a
/// project's work names ([`staged_setup_secret`] is the exact one the hub
/// stages and drops).
fn staged_setup_reserved(name: &str) -> bool {
    let prefix = pill_proto::INTEGRATION_SETUP_SECRET_PREFIX;
    name.trim().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// Why an account's credential that begins `integration-setup:` is refused.
const STAGED_SETUP_RESERVED: &str = "names that begin `integration-setup:` are staged by the hub for an owner's setup ask: name the account's credential otherwise";

/// Whether a kept secret's name is one the hub keeps for itself and lists to
/// nobody, the member included: a sign-in under way, pill-router's key, a
/// sandbox link's, a hosted MCP server's, a provider key held for an ask, a
/// password manager source's own key.
pub(crate) fn never_listed(name: &str) -> bool {
    crate::oauth::reserved(name)
        || pill_router_reserved(name)
        || crate::sandbox_links::reserved_secret(name)
        || crate::remote_mcp::reserved(name)
        || key_staging_reserved(name)
        || pill_proto::vault::source_secret_reserved(name)
}

/// Whether a secret's name is one a profile's secret is staged under for a
/// thread's `integration.profile_secret_set` ask
/// ([`pill_proto::INTEGRATION_SETUP_SECRET_PREFIX`]): the hub's own, taken
/// only as the pasted answer to that ask's own `secret` part
/// ([`staged_for`]), sent to the profile's machine on the member's yes and
/// dropped once the ask ends.
pub(crate) fn staged_setup_secret(name: &str) -> bool {
    name.trim().starts_with(pill_proto::INTEGRATION_SETUP_SECRET_PREFIX)
}

/// Whether `name` is the staged secret of `ask`'s own setup: the record
/// raised it (a thread's `integration.profile_secret_set`, its `secret_ref`
/// that name) and one of its `secret` parts names it.
fn staged_for(ask: &pill_proto::Ask, name: &str) -> bool {
    staged_setup_secret(name)
        && ask.parts.iter().any(|part| matches!(&part.spec, pill_proto::PartSpec::Secret { name: asked, .. } if asked == name))
        && ask.parts.iter().any(|part| matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } if matches!(command.as_ref(), Command::IntegrationProfileSecretSet(set) if set.secret_ref == name)))
}

/// Whether a secret's name is a provider key the hub holds for a thread's
/// open ask (`pill_proto::api::KEY_STAGING_PREFIX`), any case: the hub's
/// alone until the ask is done, never a job's, a routine's, a check's or a
/// `secret_ref`'s (TP-3).
pub(crate) fn key_staging_reserved(name: &str) -> bool {
    let prefix = pill_proto::api::KEY_STAGING_PREFIX;
    name.trim().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

/// The staged key names a thread's key setup asks for: its `secret` parts
/// named under [`pill_proto::api::KEY_STAGING_PREFIX`], each one an
/// `api_provider.add` change of the same ask names as its `secret_ref`.
fn staged_key_names(ask: &pill_proto::Ask) -> Vec<String> {
    let refs: Vec<String> = ask
        .parts
        .iter()
        .filter_map(|part| match &part.spec {
            pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } => match command.as_ref() {
                Command::ApiProviderAdd(add) => add.secret_ref.clone(),
                _ => None,
            },
            _ => None,
        })
        .collect();
    ask.parts
        .iter()
        .filter_map(|part| match &part.spec {
            pill_proto::PartSpec::Secret { name, .. } if key_staging_reserved(name) && refs.iter().any(|r| r == name) => Some(name.trim().to_owned()),
            _ => None,
        })
        .collect()
}

/// The staged secrets' sweep off a command's lane
/// ([`WayIn::sweep_staged_later`]): whether one runs, and whether one more
/// was asked for while it did.
#[derive(Debug, Default)]
pub struct StagedSweep {
    running: std::sync::atomic::AtomicBool,
    again: std::sync::atomic::AtomicBool,
}

/// Whether `applied` withdrew an ask `command` did not name itself: one
/// ended as a side effect (a project archived, an item dropped, a yes that
/// ends the others), which no sweep for the named ask covers.
fn withdrew_another_ask(command: &Command, applied: &Applied) -> bool {
    let named = match command {
        Command::AskWithdraw(a) => Some(a.ask.as_str()),
        _ => None,
    };
    applied.events.iter().any(|event| event.kind == pill_proto::EventKind::AskWithdrawn && Some(event.row.id.as_str()) != named)
}

/// What an ask, or the key store, stages: a profile's secret for an
/// integration's setup ([`staged_setup_secret`]), a provider key for a
/// thread's key setup ([`key_staging_reserved`]). What decides whether a
/// command on an ask sweeps either: one that stages neither reads no other
/// ask ([`crate::integrations::drop_ended_staged_secrets`] and
/// [`sweep_key_staging_in`] read them all).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Staged {
    /// A profile's secret ([`staged_setup_secret`]).
    pub(crate) setup: bool,
    /// A provider key ([`key_staging_reserved`]).
    pub(crate) key: bool,
}

impl Staged {
    /// What `ask` may stage, by its `secret` parts' names: a profile's
    /// staged secret, or a staged provider key, whether or not its change
    /// names it still (an ask rewritten may have let one go).
    pub(crate) fn of(ask: &pill_proto::Ask) -> Staged {
        ask.parts.iter().fold(Staged::default(), |staged, part| match &part.spec {
            pill_proto::PartSpec::Secret { name, .. } => Staged { setup: staged.setup || staged_setup_secret(name), key: staged.key || key_staging_reserved(name) },
            _ => staged,
        })
    }

    /// What the key store keeps staged now, by its names alone.
    pub(crate) fn kept(keys: &Keys) -> Staged {
        keys.secret_names().into_iter().fold(Staged::default(), |kept, (name, _)| Staged { setup: kept.setup || staged_setup_secret(&name), key: kept.key || key_staging_reserved(&name) })
    }

    /// Either's.
    pub(crate) fn or(self, other: Staged) -> Staged {
        Staged { setup: self.setup || other.setup, key: self.key || other.key }
    }

    /// Whether anything is staged.
    pub(crate) fn any(self) -> bool {
        self.setup || self.key
    }
}

/// Whether an ask still waits on the provider key it staged: open, or
/// answered with its change neither said no to nor used yet. Otherwise it
/// is done with, and the key it staged is let go.
fn still_wants_staged_key(ask: &pill_proto::Ask) -> bool {
    if !matches!(ask.state, pill_proto::AskState::Open | pill_proto::AskState::Answered) {
        return false;
    }
    ask.parts.iter().filter(|part| matches!(&part.spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { .. }), .. })).all(|part| match &part.answer {
        None => true,
        Some(given) => matches!(given.value, pill_proto::AnswerValue::Yes | pill_proto::AnswerValue::Always { .. }) && given.used.is_none(),
    })
}

/// Whether a secret's name alone says the hub keeps it for itself, whether
/// or not one is kept under it: [`hub_reserved`], the names a `secret` part
/// never names ([`pill_proto::ask::secret_name_reserved`]), dictation's and
/// read aloud's.
/// Telling it says nothing of what is kept.
pub(crate) fn hub_reserved_name(name: &str) -> bool {
    hub_reserved(name) || pill_proto::ask::secret_name_reserved(name) || dictation_reserved(name) || tts_reserved(name) || pill_proto::vault::source_secret_reserved(name)
}

/// Whether the hub keeps the secret under `name` for itself by its name
/// ([`hub_reserved_name`]) or because it chose the name and kept it
/// ([`Keys::hub_owns`]: a sandbox provider's, a channel's, a Git account's,
/// an MCP server's): never handed to an ask, a job or a routine.
/// An error where that could not be read: it is not known not to be the hub's.
pub(crate) fn hub_keeps_name(keys: &Keys, name: &str) -> Result<bool, String> {
    Ok(hub_reserved_name(name) || keys.try_hub_owns(name)?)
}

/// Whether the hub keeps the secret under `name` for itself: by its name
/// ([`hub_keeps_name`]), or because it holds a sign-in, told from what
/// `keys.db` noted of it as it was written (never by opening every secret
/// kept). The one check the ask's answer, `secrets.list`'s `hub_owned`,
/// and a job's and a routine's secrets all read.
/// An error where `keys.db` was not read, never taken for "not the hub's".
pub(crate) fn hub_keeps(keys: &Keys, name: &str) -> Result<bool, String> {
    Ok(hub_keeps_name(keys, name)? || keys.try_holds_sign_in(name)?)
}

/// Whether anything kept is the owner's own rather than the hub's
/// ([`hub_keeps`]): a card, a login, a key given on a form. What the hub keeps
/// for itself alone (a channel's token, a provider's key) is no vault entry.
pub(crate) fn vault_in_use(keys: &Keys) -> bool {
    // `hub_keeps` said of all of them at once: read on every turn.
    keys.keeps_any_not_hubs(|name| hub_reserved_name(name) || staged_setup_secret(name))
}

/// A sandbox provider's GPUs, macOS and Windows are set by a member alone: anyone
/// else's `sandbox_provider.update` naming one is refused, before any ask is
/// raised for it. Its Linux ceilings (`max_size`, `max_vcpu`, `max_ram_gb`)
/// pass: a thread's are always asked of the member
/// (`pill_proto::hard_floor_always_asked`).
fn sizing_by_member_only(actor: &Actor, command: &Command) -> Result<(), Rejected> {
    let Command::SandboxProviderUpdate(a) = command else { return Ok(()) };
    let sizing = a.allow_gpu.is_some() || a.max_gpu.is_some() || a.allow_macos.is_some() || a.allow_windows.is_some();
    if sizing && !matches!(actor, Actor::Member { .. } | Actor::Hub) {
        return Err(Rejected::invalid("a provider's GPUs, macOS and Windows are set by a member, in Settings → Places"));
    }
    Ok(())
}

/// The secrets a command names, each a name and not a value, and never
/// one the hub keeps for itself ([`hub_reserved`]).
fn secret_names_ok(command: &Command) -> Result<(), Rejected> {
    let reserved = |what: &str| {
        Err(Rejected::invalid(format!(
            "{what} names a secret the hub keeps for itself (names that begin `{API_SECRET_PREFIX}`, `{PILL_ROUTER_SECRET_PREFIX}` or `{}`): name a secret of its own",
            crate::oauth::FLOW_PREFIX
        )))
    };
    match command {
        Command::ChannelAdd(a) if a.secrets.iter().any(|s| hub_reserved(&s.secret_ref)) => return reserved("each of `secrets`' `secret_ref`"),
        Command::ChannelUpdate(a) if a.secrets.iter().flatten().any(|s| hub_reserved(&s.secret_ref)) => return reserved("each of `secrets`' `secret_ref`"),
        Command::GitAccountAdd(pill_proto::command::GitAccountAdd { sign_in: pill_proto::GitSignIn::App { secret_ref, .. }, .. }) if hub_reserved(secret_ref) => return reserved("`sign_in.secret_ref`"),
        Command::GitAccountUpdate(pill_proto::command::GitAccountUpdate { sign_in: Some(pill_proto::GitSignIn::App { secret_ref, .. }), .. }) if hub_reserved(secret_ref) => return reserved("`sign_in.secret_ref`"),
        Command::SandboxProviderAdd(a) if a.credential.as_deref().is_some_and(hub_reserved) => return reserved("`credential`"),
        Command::SandboxProviderUpdate(a) if a.credential.as_deref().is_some_and(hub_reserved) => return reserved("`credential`"),
        Command::PluginAttach(a) if a.credential.as_deref().is_some_and(hub_reserved) => return reserved("`credential`"),
        // A connection's reader is given its credential from the keys, and
        // a project's work reaches what it is sent: neither names one of the
        // hub's own, a staged setup secret among them.
        Command::ConnectionMake(a) if a.credential.as_deref().is_some_and(hub_reserved) => return reserved("`credential`"),
        Command::ProjectSetSent(a) if a.sent.credentials.iter().any(|c| hub_reserved(c)) => return reserved("each of `sent.credentials`"),
        // A decisions provider's key is sent to its address: never one of
        // the hub's own by its name (an account's `account:` key, a
        // dictation key, a staged one among them).
        Command::ProviderAdd(a) if hub_reserved_name(a.key_ref.trim()) => {
            return Err(Rejected::invalid(format!(
                "`key_ref` names a secret the hub keeps for itself (names that begin {}): name a secret of its own",
                hub_reserved_prefixes()
            )))
        }
        _ => {}
    }
    let refused = |what: &str| Err(Rejected::invalid(format!("{what} is the name of a kept secret (no spaces or line breaks, at most {SECRET_NAME_MOST} characters): paste the secret itself in Settings")));
    match command {
        Command::ChannelAdd(a) if a.secrets.iter().any(|s| !secret_name_ok(&s.secret_ref)) => refused("each of `secrets`' `secret_ref`"),
        Command::ChannelUpdate(a) if a.secrets.iter().flatten().any(|s| !secret_name_ok(&s.secret_ref)) => refused("each of `secrets`' `secret_ref`"),
        Command::GitAccountAdd(pill_proto::command::GitAccountAdd { sign_in: pill_proto::GitSignIn::App { secret_ref, .. }, .. }) if !secret_ref.is_empty() && !secret_name_ok(secret_ref) => refused("`sign_in.secret_ref`"),
        Command::GitAccountUpdate(pill_proto::command::GitAccountUpdate { sign_in: Some(pill_proto::GitSignIn::App { secret_ref, .. }), .. }) if !secret_ref.is_empty() && !secret_name_ok(secret_ref) => refused("`sign_in.secret_ref`"),
        Command::SandboxProviderAdd(a) if a.credential.as_deref().is_some_and(|c| !c.is_empty() && !secret_name_ok(c)) => refused("`credential`"),
        Command::SandboxProviderUpdate(a) if a.credential.as_deref().is_some_and(|c| !c.is_empty() && !secret_name_ok(c)) => refused("`credential`"),
        Command::PluginAttach(a) if a.credential.as_deref().is_some_and(|c| !c.is_empty() && !secret_name_ok(c)) => refused("`credential`"),
        Command::ProviderAdd(a) if !a.key_ref.trim().is_empty() && !secret_name_ok(a.key_ref.trim()) => refused("`key_ref`"),
        _ => Ok(()),
    }
}

/// What a thread whose account, decisions provider or sandbox provider setup
/// (or sandbox plugin) the member's yes could not do is told of why, and the
/// owner's assistant when its answer finished it: never the refusal itself,
/// which may name what neither sees (a sealed account, a channel, another
/// account of the provider). Nor does the member's Inbox notice say why
/// ([`refused_notice`]), however his yes was finished: every open thread
/// lists it. Only his own call, answered directly, is told why.
const SETUP_REFUSED_OPAQUE: &str = "it was refused";

/// Who a part the owner's assistant thread's answer completed is finished
/// as: the member its yes names, or None when it is not the hub's to
/// finish on the assistant's turn. Never a one-time secret: it would reach
/// no one but the assistant's turn. Never what else is the member's alone
/// (the skills and MCP servers, an owner's integration setup step, a key
/// or where it is sent: `member_answers_alone`) on the assistant's own
/// yes; the member's own yes to it, whose last part the assistant answered
/// (a key account's key given in the ask), is finished now as him, as his
/// own last answer would be.
fn assistant_finishes_as(ask: &pill_proto::Ask, part: &str) -> Option<pill_proto::MemberId> {
    let inner = setting_of(ask, part)?;
    let given = ask.part(part).and_then(|p| p.answer.as_ref())?;
    let assistants_yes = given.through == ASSISTANT_THROUGH;
    if pill_proto::mints_once(&inner) || (assistants_yes && pill_proto::member_answers_alone(&inner)) {
        return None;
    }
    given.by.clone()
}

/// What the owner's assistant thread is told when the member's yes it
/// finished was refused for what is his alone to read
/// (`refusal_told_member_alone`, [`SETUP_REFUSED_OPAQUE`]).
fn assistant_told_refused(ask: &pill_proto::Ask, part: &str) -> String {
    let setting = setting_of(ask, part).map(|inner| inner.name()).unwrap_or("a setting");
    format!("Your yes in {} could not be done: {SETUP_REFUSED_OPAQUE}; the member can try it again from Settings to see why.", plain_setting(setting))
}

/// What the member's Inbox notice says of his yes to `setting` refused
/// (`WayIn::tell`): `detail` itself, but when why is his alone to read
/// (`refusal_told_member_alone`, as `alone` says) only that it was refused
/// ([`SETUP_REFUSED_OPAQUE`]), as the asking thread is told. A notice is
/// the workspace's, listed by every open thread (`record_rows` of
/// `notices`), and the refusal may name what none of them sees (a sealed
/// account, a channel, a provider's other account): he reads why by
/// trying it again from Settings, where his own call is told it.
fn refused_notice(alone: bool, setting: &str, restart: bool, detail: String) -> String {
    if !alone {
        return detail;
    }
    let when = if restart { " after the hub restarted" } else { "" };
    format!("Your yes in {} could not be done{when}: {SETUP_REFUSED_OPAQUE}. Try it again from Settings to see why.", plain_setting(setting))
}

/// Whether why the member's yes to `command` was refused is his alone to
/// read ([`SETUP_REFUSED_OPAQUE`]): an account added or changed, a
/// decisions provider added, a sandbox provider added, changed or
/// attached (what its key or plugin said when tried may name what the
/// thread never sees), or an integration connected (a plugin of the
/// owner's under its id, on a machine the thread may not see, no longer
/// passes its checks), or an account or an API provider removed (what still
/// needs it is listed across every wall, as the record lists it to the
/// member: `setting::lists_its_uses`, whose other settings the record makes
/// itself and words for a thread), or a profile's secrets cleared (that the
/// thread that asked no longer sees it, or works behind a wall since: the one
/// owner's setup step his assistant may say yes to). The hub's door no longer weighs a thread's against
/// what it does not see (P2-3), so his yes is where it is weighed.
fn refusal_told_member_alone(command: &Command) -> bool {
    matches!(
        command,
        Command::AccountAdd(_)
            | Command::AccountUpdate(_)
            | Command::ProviderAdd(_)
            | Command::SandboxProviderAdd(_)
            | Command::SandboxProviderUpdate(_)
            | Command::PluginAttach(_)
            | Command::IntegrationConnect(_)
            | Command::AccountRemove(_)
            | Command::ApiProviderRemove(_)
            | Command::IntegrationProfileSecretClear(_)
    )
}

/// The beginnings of the names the hub keeps for itself by their name
/// alone ([`hub_reserved_name`]), as a refusal lists them.
fn hub_reserved_prefixes() -> String {
    let mut prefixes: Vec<&str> = vec![API_SECRET_PREFIX, PILL_ROUTER_SECRET_PREFIX, crate::oauth::FLOW_PREFIX, pill_proto::dictation::KEY_REF_PREFIX, pill_proto::tts::KEY_REF_PREFIX, pill_proto::INTEGRATION_SETUP_SECRET_PREFIX, pill_proto::api::KEY_STAGING_PREFIX];
    for prefix in pill_proto::ask::SECRET_RESERVED_PREFIXES {
        if !prefixes.contains(&prefix) {
            prefixes.push(prefix);
        }
    }
    prefixes.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ")
}

/// The kept secret a thread's account key, decisions provider's key or
/// sandbox provider's key names, trimmed (the command is left as sent): a
/// key account's `credential` (a sign-in account's is weighed on the
/// member's yes), an account's `credential` changed, a decisions
/// provider's `key_ref`, a sandbox provider's or sandbox plugin's
/// `credential`. None when it names none: a key account's left blank is
/// asked of the member, and a sandbox provider's blank `credential` clears
/// its key (asked of him too, `hard_floor_always_asked`).
fn thread_names_key(command: &Command) -> Option<&str> {
    let named = match command {
        Command::ProviderAdd(a) => Some(a.key_ref.as_str()),
        Command::AccountAdd(a) if a.kind == AccountKind::Key => Some(a.credential.as_str()),
        Command::AccountUpdate(u) => u.credential.as_deref(),
        Command::SandboxProviderAdd(a) => a.credential.as_deref(),
        Command::SandboxProviderUpdate(u) => u.credential.as_deref(),
        Command::PluginAttach(a) => a.credential.as_deref(),
        _ => None,
    };
    named.map(str::trim).filter(|name| !name.is_empty())
}

/// What only the hub fills in, taken out of a thread's command: a token's
/// digest, what a provider said of a stopped sandbox. The hub fills them
/// when the member's yes sends it again.
impl WayIn {
    /// The member's direct instruction under which the record would apply
    /// `thread`'s `command` at once (`Store::thread_direct_auth_for`): what
    /// the hub weighs before acting first for a thread. None, failing
    /// closed, when it cannot read the record.
    /// On the heap: it is awaited on `apply`'s and `apply_now`'s paths,
    /// which stay small (`future_sizes`).
    pub(crate) fn thread_direct_auth(&self, thread: &ThreadId, command: &Command) -> OnHeap<'_, Option<pill_proto::DirectAuth>> {
        let (thread, command) = (thread.clone(), command.clone());
        Box::pin(async move { self.record.read(move |store| store.thread_direct_auth_for(&thread, &command)).await.ok().flatten() })
    }
}

/// Takes out of a message the draft it says it was written in: a member's
/// composer's alone to say.
fn drop_draft_clear(command: &mut Command) {
    match command {
        Command::ThreadSend(a) | Command::ThreadSteer(a) => a.draft = None,
        Command::ThreadSendAttached(a) => a.draft = None,
        _ => {}
    }
}

fn blank_what_the_hub_fills(command: &mut Command) {
    match command {
        Command::NodeJoinToken(a) => a.digest.clear(),
        Command::DevicePairLink(a) => a.digest.clear(),
        Command::WorkspaceMoveHub(a) => a.digest.clear(),
        Command::SandboxStop(a) => a.said = None,
        Command::SandboxWake(a) => a.said = None,
        Command::SandboxProviderAdd(a) => {
            a.fields = None;
            a.capabilities = None;
            a.setup_url = None;
            a.tier = None;
        }
        Command::PluginAttach(a) => a.checked = None,
        Command::AgentNodeAttach(a) => {
            a.digest.clear();
            a.integration_name.clear();
            a.thread = None;
        }
        _ => {}
    }
}

/// Whether what was pasted is the address a hub-run sign-in landed on, or
/// its code, rather than a token or an auth file. One on this machine is
/// without its `http://` too, and cut off before its `?`: `code_of` says it
/// is not whole.
fn looks_like_return(pasted: &str) -> bool {
    let pasted = pasted.trim();
    !pasted.starts_with('{')
        && (pasted.starts_with("http://")
            || pasted.starts_with("https://")
            || pasted.contains("code=")
            || pasted.contains("state=")
            || pasted.starts_with("4/")
            // Claude's `code#state`.
            || (pasted.contains('#') && !pasted.contains(char::is_whitespace))
            || crate::oauth::names_this_machine(pasted))
}

/// Whether what was pasted is an address a browser was sent back to at the
/// end of an OAuth sign-in: an HTTP(S) address carrying `code`, `state` or
/// `error`, or one on this machine. A token or an auth file never is.
fn looks_like_redirect(pasted: &str) -> bool {
    let pasted = pasted.trim();
    let lower = pasted.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    let query = lower.split_once(['?', '#']).map(|(_, q)| q).unwrap_or_default();
    let carries = query.split(['&', '#']).any(|p| p.starts_with("code=") || p.starts_with("state=") || p.starts_with("error="));
    let host = lower.split("://").nth(1).unwrap_or_default().split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = if host.starts_with('[') { host.split(']').next().unwrap_or_default().trim_start_matches('[') } else { host.split(':').next().unwrap_or_default() };
    let loopback = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    carries || loopback
}

/// The shape a hub-run sign-in of `descriptor` takes when `asked` was
/// asked for, as `start_oauth` decides it: a code where the member asked
/// for one or it is the only way the provider offers, else the browser
/// (finished by pasting what it shows). None: the hub runs no sign-in of
/// this provider, and the shape is as asked.
fn run_shape(descriptor: &crate::providers::Descriptor, asked: Option<pill_proto::SignInShape>) -> Option<pill_proto::SignInShape> {
    use pill_proto::SignInShape;
    let (device, browser) = (crate::oauth::offers_device(descriptor), crate::oauth::offers_browser(descriptor));
    if !device && !browser {
        return None;
    }
    if device && (asked == Some(SignInShape::DeviceCode) || !browser) {
        return Some(SignInShape::DeviceCode);
    }
    match asked {
        Some(SignInShape::DeviceCode) => Some(SignInShape::Paste),
        _ => None,
    }
}

/// Whether what was pasted is what an OAuth sign-in hands back rather
/// than a token: the address a browser landed on (`looks_like_redirect`, or
/// one on this machine without its `http://`), or Claude's `code#state`, the
/// code and state its page shows, joined by one `#`. A token or an auth file
/// never is.
fn looks_like_oauth_paste(pasted: &str) -> bool {
    looks_like_redirect(pasted) || crate::oauth::names_this_machine(pasted) || looks_like_code_and_state(pasted)
}

/// Claude's `code#state`: two runs of URL-safe characters, joined by one `#`.
fn looks_like_code_and_state(pasted: &str) -> bool {
    let safe = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'));
    match pasted.trim().split_once('#') {
        Some((code, state)) => safe(code) && safe(state),
        None => false,
    }
}

/// The models a key's trial found the provider does not list, of those
/// the account names: none when it answered a request instead.
fn missing_of(tried: &pill_gateway::trial::Tried) -> Vec<String> {
    match tried {
        pill_gateway::trial::Tried::Listed { missing, .. } => missing.iter().take(pill_proto::api::API_MODELS_MOST).cloned().collect(),
        pill_gateway::trial::Tried::Answered { .. } => Vec::new(),
    }
}

/// What is tried for an API provider's key: its base URL in the wire it
/// would be used with, with the model ids it serves. Meta's API (its preset,
/// or a custom provider at its address, `/v1` or not) is tried at
/// `/muse-code/models`, at the address's origin: its `/v1/models` never
/// answers.
fn api_trial(base: &str, wire: pill_proto::ApiWire, models: &std::collections::BTreeMap<String, String>, key: &str) -> Trial {
    let models = models.iter().map(|(model, id)| if id.trim().is_empty() { model.clone() } else { id.clone() }).collect();
    let list_path = pill_gateway::trial::list_path_for(base);
    Trial { format: wire.format().to_owned(), address: base.to_owned(), key: Secret::new(key), key_in: None, models, list_path }
}

/// A sign-in account of a provider the hub knows, given what its
/// descriptor (`providers/<id>.json`) says where `account.add` left it out:
/// its address, the format it speaks, and the models a new account of it
/// serves. The provider's own endpoints live here alone: a client sends no
/// address (Settings' static list keeps none), and the hub fills it. A
/// legacy Antigravity sign-in is added as the real provider's, with its
/// address and format. Never a format its token is not spoken in, nor an
/// address that is not its provider's.
pub(crate) fn sign_in_from_descriptor(add: &mut AccountAdd) -> Result<(), Rejected> {
    if add.kind != AccountKind::SignIn {
        return Ok(());
    }
    if pill_proto::legacy_antigravity(&add.provider, &add.format, &add.address) {
        add.provider = pill_proto::ANTIGRAVITY_PROVIDER.to_owned();
        add.format = String::new();
        add.address = String::new();
    }
    let Some(descriptor) = crate::providers::registry().find(&add.provider) else {
        return Ok(());
    };
    if add.address.trim().is_empty() {
        add.address = descriptor.address.clone();
    }
    if add.format.trim().is_empty() {
        add.format = descriptor.format.clone();
    }
    if add.models.is_empty() {
        // Antigravity's by base name, never its descriptor's slugs and wire
        // ids: as the grant broker's account and Cloud Code's own list have
        // them. The record gives each its efforts as the account is added.
        add.models = if descriptor.id == pill_proto::ANTIGRAVITY_PROVIDER { crate::antigravity_base_models(&descriptor.models).0 } else { descriptor.models.clone() };
    }
    descriptor.may_serve(&add.format, &add.address).map_err(Rejected::invalid)
}

/// What is tried for an account: its address, its format, its key, and the
/// models it names by their names there (a name left empty is the model's
/// own name).
fn trial_of(add: &AccountAdd, key: &str) -> Trial {
    let models = add.models.iter().map(|(model, there)| if there.trim().is_empty() { model.clone() } else { there.clone() }).collect();
    Trial { format: add.format.clone(), address: add.address.clone(), key: Secret::new(key), key_in: add.key_in.clone(), models, list_path: pill_gateway::trial::list_path_for(&add.address) }
}

/// The most files one send carries, and their bytes together once read.
/// A contact's conversation is refused past them; the owner's and a
/// thread of work's send what fits and share the rest by their paths.
const SEND_FILES_MOST: usize = 10;
const SEND_BYTES_MOST: u64 = 2 * crate::attachments::UPLOAD_MOST;
/// The bytes one send of the owner's or a thread of work's carries
/// together, once read; past them, the rest go by their paths.
const SEND_BYTES_SHARED_MOST: u64 = crate::attachments::MEDIA_MOST;
/// How a kept file is named inline (`pill-att://att_...`).
const INLINE_PREFIX: &str = "pill-att://";

/// A file of a send, found and checked, before anything is kept.
enum Found {
    /// One the hub keeps already: its id, and its part.
    Kept(pill_proto::AttachmentId, Box<pill_plugin::protocol::Part>),
    /// One read from the thread's machine, to keep.
    Read(ThreadFileRead),
}

/// The most one file of a send may be on a line that takes `media_bytes`
/// (or names none): the line's own most, [`crate::attachments::MEDIA_MOST`]
/// where it names none; held to a contact's limits (`strict`), never past
/// [`crate::attachments::UPLOAD_MOST`].
fn send_most(media_bytes: Option<u64>, strict: bool) -> u64 {
    match (media_bytes, strict) {
        (Some(most), true) => most.min(crate::attachments::UPLOAD_MOST),
        (None, true) => crate::attachments::UPLOAD_MOST,
        (Some(most), false) => most,
        (None, false) => crate::attachments::MEDIA_MOST,
    }
}

/// Why a file goes by its path once a send carries all it may.
const PAST_A_SEND: &str = "past what one send carries";

/// What one send carries as attachments so far: past [`SEND_FILES_MOST`]
/// files or its bytes together ([`SEND_BYTES_SHARED_MOST`] for a send that
/// shares the rest by their paths, [`SEND_BYTES_MOST`] for a contact's),
/// no more go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SendBudget {
    files: usize,
    bytes: u64,
    bytes_most: u64,
}

impl SendBudget {
    fn new(shares: bool) -> SendBudget {
        SendBudget { files: 0, bytes: 0, bytes_most: if shares { SEND_BYTES_SHARED_MOST } else { SEND_BYTES_MOST } }
    }

    /// It carries as many files as one send may.
    fn full(&self) -> bool {
        self.files >= SEND_FILES_MOST
    }

    /// The bytes it still has room for.
    fn room(&self) -> u64 {
        self.bytes_most.saturating_sub(self.bytes)
    }

    /// One more file of `size` bytes: taken (`None`), or why not.
    fn admit(&mut self, size: u64) -> Option<&'static str> {
        if self.full() || self.bytes.saturating_add(size) > self.bytes_most {
            return Some(PAST_A_SEND);
        }
        self.files += 1;
        self.bytes += size;
        None
    }
}

/// A file of a send by the owner or a thread of work that does not go as
/// an attachment (too large for its channel, past what one send carries,
/// or on a channel that sends no files): shared by its path in the words.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SharedByPath {
    path: String,
    size: Option<u64>,
    why: String,
}

/// The words a send's files shared by their paths add to it: one line
/// each, after a line that says why they are not attached.
fn shared_words(shared: &[SharedByPath]) -> String {
    let mut out = String::from("Shared by path:");
    for one in shared {
        let size = one.size.map(|size| format!("{}, ", crate::attachments::size_words(size))).unwrap_or_default();
        out.push_str(&format!("\n• {} ({size}{})", one.path, one.why));
    }
    out
}

/// What a send did not get out, as the plugin said it (its words as they
/// were shaped, and its files), less the paths this hub added to them: a
/// message that was only those paths is dropped, and one they were added
/// to is told as it was. Sent again, the paths are worked out again, never
/// said twice.
fn unsent_without_shared(unsent: Vec<String>, shared: &[SharedByPath]) -> Vec<String> {
    if shared.is_empty() {
        return unsent;
    }
    let block = shared_words(shared);
    let tail = format!("\n\n{block}");
    unsent
        .into_iter()
        .filter(|one| *one != block)
        .map(|one| match one.strip_suffix(&tail) {
            Some(own) => own.to_owned(),
            None => one,
        })
        .collect()
}

/// The words of a send with its shared paths added: to its last message,
/// or as one of its own where it has none.
fn with_shared(messages: &[String], shared: &[SharedByPath]) -> Vec<String> {
    let mut out = messages.to_vec();
    if shared.is_empty() {
        return out;
    }
    let words = shared_words(shared);
    match out.iter_mut().rev().find(|m| !m.trim().is_empty()) {
        Some(last) => {
            last.push_str("\n\n");
            last.push_str(&words);
        }
        None => out.push(words),
    }
    out
}

/// Whether a machine's refusal of a thread's file was for its size alone
/// (`crate::files::Files::thread_file`: "the file is …, over the … it may
/// be"), learnt from its first piece before the rest was read.
fn over_most(why: &str) -> bool {
    why.starts_with("the file is ") && why.contains(", over the ")
}

/// Why a file the hub keeps does not go on `channel` as an attachment, for
/// a send that shares such files by their paths: the channel sends no
/// files of its kind, or it is larger than the channel takes.
fn kept_not_carried(channel: &str, caps: Option<&pill_plugin::manifest::Capabilities>, meta: &pill_proto::AttachmentMeta) -> Option<String> {
    let caps = caps?;
    let kind = crate::attachments::part_of(meta).kind;
    if !caps.send.contains(&kind) {
        return Some(if caps.send.iter().any(|kind| matches!(kind, pill_plugin::manifest::PartKind::Image | pill_plugin::manifest::PartKind::File | pill_plugin::manifest::PartKind::VoiceNote)) {
            format!("{channel} does not send {}", kind.as_str())
        } else {
            format!("{channel} sends no files")
        });
    }
    match caps.limits.media_bytes {
        Some(most) if meta.size > most => Some(format!("too large for {channel}, which takes at most {}", crate::attachments::size_words(most))),
        _ => None,
    }
}

/// Why a thread's file did not go as an attachment.
enum NotAttached {
    /// It may go by its path instead: too large for the channel, or the
    /// channel sends no files.
    ByPath { size: Option<u64>, why: String },
    /// Refused: said why.
    Refused(String),
}

/// A thread's own file, read and checked, not yet kept.
struct ThreadFileRead {
    path: String,
    name: String,
    bytes: Vec<u8>,
    /// The most it may be on its channel.
    most: u64,
}

/// Plugins whose provider lets one reader at a time poll a key: a check
/// of a running channel's own keys is answered from its live health.
const ONE_READER: &[&str] = &["dev.pill.whatsapp"];

/// Whether a command ends a channel's pairing for good: the channel
/// removed, or moved to another plugin.
fn pairing_ended(command: &Command) -> bool {
    match command {
        Command::ChannelRemove(_) => true,
        Command::ChannelUpdate(update) => update.plugin.is_some(),
        _ => false,
    }
}

/// How long a pairing link is waited on, from its `channel.pair_start`.
const PAIRING_HOLDS: Duration = Duration::from_secs(600);
/// How long pairing waits for a channel the hub runs to be started, right
/// after the record took it.
const PAIRING_START_WAIT: Duration = Duration::from_secs(15);
/// A plugin that answers `pair_finish` sooner than this, not paired, had
/// nothing to wait on: the wait is over.
const PAIRING_NOTHING_WAITS: Duration = Duration::from_secs(2);
/// Sessions told apart within one millisecond.
static PAIRING_SESSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How long `channel.pair_finish` waits for a claim still to come:
/// `PILL_HUB_PAIR_POLL_MS`, else 20 s, at least [`PAIRING_NOTHING_WAITS`]
/// and at most 25 s.
fn pairing_poll() -> Duration {
    pairing_poll_of(std::env::var("PILL_HUB_PAIR_POLL_MS").ok().as_deref())
}

/// [`pairing_poll`] for the value set, if any. Never shorter than a
/// plugin's answer that means its wait is over: a client tells a wait
/// still going from one that is over by how long a not-yet answer took,
/// so a shorter hold would read as the link having run out.
fn pairing_poll_of(set: Option<&str>) -> Duration {
    let ms = set.and_then(|ms| ms.trim().parse::<u64>().ok()).unwrap_or(20_000);
    Duration::from_millis(ms).clamp(PAIRING_NOTHING_WAITS, Duration::from_secs(25))
}

/// Where a channel's pairing stands. `Pending` and `Keeping` are still
/// running; the others are over, and once over it never changes.
#[derive(Clone, Debug)]
pub(crate) enum PairingState {
    Pending,
    /// Claimed, and being kept in the record: too late to cancel.
    Keeping,
    /// Kept in the record and taught to the plugin: the answer.
    Paired(Box<pill_proto::Output>),
    Failed(String),
    /// The link ran out, or the plugin had nothing to wait on.
    Expired,
    /// The member stopped it (`channel.pair_cancel`) before a claim.
    Cancelled,
    /// The link or code was used where it may not be (a group chat), and
    /// is void: why, for the member.
    Voided(String),
}

/// How a channel's pairing stands when it is not paired: `waiting`,
/// `expired`, `cancelled` or `voided`, with why where there is a why.
fn not_paired(channel: &str, state: &str, reason: Option<String>) -> pill_proto::Output {
    pill_proto::Output::ChannelPaired(Box::new(pill_proto::ChannelPaired { channel: channel.to_owned(), paired: false, member_address: None, own_address: None, label: None, state: state.to_owned(), reason, chat_url: None }))
}

impl PairingState {
    fn running(&self) -> bool {
        matches!(self, PairingState::Pending | PairingState::Keeping)
    }
}

/// The hub's wait for one channel's pairing claim: its session (the
/// command id its `channel.update` goes under), until when the link holds,
/// and how it stands, for any `channel.pair_finish` to read or wait on.
pub(crate) struct PairingWait {
    session: String,
    until: Mutex<tokio::time::Instant>,
    /// What each link or phrase given out for it was shown as: once it is
    /// used, a message saying it again is a claim read again.
    shown: Mutex<Vec<String>>,
    state: tokio::sync::watch::Sender<PairingState>,
}

impl PairingWait {
    fn new(session: String, until: tokio::time::Instant) -> PairingWait {
        PairingWait { session, until: Mutex::new(until), shown: Mutex::default(), state: tokio::sync::watch::Sender::new(PairingState::Pending) }
    }

    /// How it ended, if it is still running: an end is never changed
    /// (a cancel is not overwritten by the plugin's late failure).
    fn say(&self, state: PairingState) {
        self.state.send_if_modified(|now| {
            let running = now.running();
            if running {
                *now = state;
            }
            running
        });
    }

    /// A claim taken for keeping, if nothing ended the wait first.
    fn keep(&self) -> bool {
        self.state.send_if_modified(|now| {
            let pending = matches!(now, PairingState::Pending);
            if pending {
                *now = PairingState::Keeping;
            }
            pending
        })
    }

    /// Cancelled, if no claim was taken yet. True when it was.
    fn cancel(&self) -> bool {
        self.state.send_if_modified(|now| {
            let pending = matches!(now, PairingState::Pending);
            if pending {
                *now = PairingState::Cancelled;
            }
            pending
        })
    }
}

/// A send going out now (`WayIn::sending`): its id is let go of however
/// its future ends, finished or cancelled, so a call told again is never
/// told "going out now" for one that is not.
struct Going<'a> {
    sending: &'a Mutex<std::collections::HashSet<String>>,
    id: String,
}

impl<'a> Going<'a> {
    fn new(sending: &'a Mutex<std::collections::HashSet<String>>, id: &str) -> Going<'a> {
        sending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(id.to_owned());
        Going { sending, id: id.to_owned() }
    }
}

impl Drop for Going<'_> {
    fn drop(&mut self) {
        self.sending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.id);
    }
}

/// A send on a line that names cards, as `deliver_with_cards` takes it.
struct CardsSend<'a> {
    id: &'a str,
    actor: &'a Actor,
    channel: &'a str,
    to: &'a pill_proto::ChannelAddress,
    contact: Option<&'a pill_proto::ContactId>,
    style: &'a pill_proto::ChannelStyle,
    voice: Option<String>,
    messages: &'a [String],
    files: &'a [String],
    cards: &'a [pill_proto::CardId],
    reply_to: Option<String>,
    choices: &'a [String],
}

/// A send that did not go out in full: how many went out, the messages
/// that did not, and why.
#[derive(Debug, Default)]
pub(crate) struct Unsent {
    pub sent: usize,
    pub unsent: Vec<String>,
    pub why: String,
    /// It stopped at a message the provider may have taken.
    pub uncertain: bool,
    /// The provider's ids of the ones that went out, where it gave them.
    pub sent_ids: Vec<String>,
}

impl Unsent {
    /// What the sender is told: how many went out of how many, and the
    /// ones to send again, never the ones that went.
    pub(crate) fn told(&self, channel: &str) -> String {
        let of = self.sent + self.unsent.len();
        let rest = serde_json::to_string(&self.unsent).unwrap_or_default();
        // Stopped at a message the provider may have taken: sending it
        // again may land it twice, so the sender looks first.
        if self.uncertain {
            return format!(
                "{} of {of} surely went out on {channel}; the next may or may not have arrived and the rest did not: {rest}. Nothing is sent again by itself: look at the conversation before sending any of those again",
                self.sent
            );
        }
        if self.sent == 0 {
            format!("nothing went out on {channel}: {}. It is not sent again by itself; send it again to try once more", self.why)
        } else {
            format!("{} of {of} went out on {channel}; these did not: {rest} ({}). Send only those again", self.sent, self.why)
        }
    }
}

/// Whether a failed send the record kept stopped at a message the provider
/// may have taken: as it was recorded. Only a line kept before the record
/// said so outright is read from its words.
fn recorded_uncertain(detail: &serde_json::Value, why: &str) -> bool {
    match detail.get("uncertain").and_then(serde_json::Value::as_bool) {
        Some(uncertain) => uncertain,
        None => why.contains(pill_plugin::host::UNCERTAIN_WORDS),
    }
}

/// [`WayIn::sender_of`], read from `record`: a thread the record does not
/// hold, or one not read, sends as the narrowest, never the owner or work.
async fn sender_in(record: &Record, actor: &Actor) -> crate::attachments::Sender {
    sender_read_in(record, actor).await.unwrap_or_else(|err| {
        eprintln!("pill-hub: who a thread sends as could not be read: {err}");
        crate::attachments::Sender::Contact(String::new())
    })
}

/// [`WayIn::sender_read`], read from `record`.
async fn sender_read_in(record: &Record, actor: &Actor) -> Result<crate::attachments::Sender, crate::record::RecordError> {
    use crate::attachments::Sender;
    let thread = match actor {
        Actor::Member { .. } | Actor::Hub => return Ok(Sender::Owner),
        Actor::Thread { thread } => thread.clone(),
        _ => return Ok(Sender::Work(None)),
    };
    let sender = record.read(move |store| thread_sender(store, &thread)).await?;
    Ok(sender.unwrap_or_else(|| Sender::Contact(String::new())))
}

/// Who `thread` sends as, read from one snapshot of the record; none for a
/// thread the record does not hold. The one place a thread's sender is
/// said ([`WayIn::sender_of`], a kept file shown in a thread, a thread's
/// own kept files read through the file reads): the owner's own
/// assistant, or a conversation with an owner-tier contact, sends as the
/// owner; another conversation as its contact; any other thread as work,
/// in its own project ([`crate::attachments::may_send`]).
pub(crate) fn thread_sender(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<Option<crate::attachments::Sender>, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(None) };
    let owners = store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).is_some_and(|own| own == *thread);
    Ok(Some(sender_as(owners, row.assistant.as_ref(), row.project.as_ref())))
}

/// The thread a file read or made for `actor` is noted as made in
/// ([`crate::attachments::note_made_in`]): a thread's own; none for the
/// member and the hub.
pub(crate) fn made_in_of(actor: &Actor) -> Option<ThreadId> {
    match actor {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    }
}

/// The open tie, never read from its forge, that a `pr.link` of `actor`'s
/// was skipped for, as made already: the same repository, number, item and
/// thread (with neither named, the caller's own, as the record ties it),
/// and the account where it names one. For a thread, among those it sees
/// alone, as the record skips it for no other: one kept from it is never
/// read for it, nor waited on, so nothing tells it such a tie is there.
pub(crate) fn tied_already(store: &pill_record::SqliteStore, actor: &Actor, a: &pill_proto::command::PrLinkAdd, now: pill_proto::Millis) -> Result<Option<pill_proto::PrLinkId>, pill_record::StoreError> {
    let caller = match actor {
        Actor::Thread { thread } => Some(thread),
        _ => None,
    };
    let thread = a.thread.as_ref().or(caller.filter(|_| a.item.is_none()));
    let mut links = store.all::<pill_proto::PrLink>()?;
    links.retain(|link| {
        link.checked_at.is_none()
            && link.state.open()
            && link.repo.eq_ignore_ascii_case(a.repo.trim())
            && link.number == a.number
            && link.item == a.item
            && link.thread.as_ref() == thread
            && a.git_account.as_ref().is_none_or(|account| link.git_account == *account)
    });
    if let Some(caller) = caller {
        links = store.pr_links_seen_by(caller, links, now)?;
    }
    Ok(links.into_iter().next().map(|link| link.id))
}

/// Whether `thread` may say what `item` waits on, or the record alone is to
/// answer ([`WayIn::item_waits_its_own`]). Its project is its work's, as the
/// record has it (`reduce::item::thread_owns`): a helper in no project under
/// a project's thread is that project's.
pub(crate) fn may_set_item_waits(store: &pill_record::SqliteStore, thread: &ThreadId, item: &pill_proto::ItemId) -> Result<bool, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(true) };
    let Some(project) = crate::reach::reaching(store, &row)?.own.project else { return Ok(true) };
    let Some(item) = store.find::<pill_proto::Item>(item.as_str())?.filter(|item| item.project.as_ref() == Some(&project) && item.state.owed()) else { return Ok(true) };
    let holder = item.claim.as_ref().map(|claim| &claim.thread);
    if item.thread.as_ref() == Some(thread) || holder == Some(thread) || crate::tools::hive_seat(store, &row)? {
        return Ok(true);
    }
    if let Some(holder) = holder {
        if helps(store, &row, holder)? {
            return Ok(true);
        }
    }
    // Not seen: the record says so, as of one that is not there.
    let owner = match &item.thread {
        Some(owner) => store.find::<pill_proto::Thread>(owner.as_str())?.map(|owner| owner.id),
        None => None,
    };
    let sight = crate::reads::sight_among(store, &row, owner.clone())?;
    Ok(!sight.sees_project(&project) || owner.is_some_and(|owner| !sight.sees_thread_id(&owner)))
}

/// Whether `helper` is a helper of `of`, directly or through helpers, as
/// the record has it of a claim's (`reduce::item::helps`).
fn helps(store: &pill_record::SqliteStore, helper: &pill_proto::Thread, of: &ThreadId) -> Result<bool, pill_record::StoreError> {
    let mut parent = helper.parent.clone();
    for _ in 0..8 {
        let Some(under) = parent.filter(|under| under.parent_as == pill_proto::ParentAs::Helper) else { return Ok(false) };
        if under.thread == *of {
            return Ok(true);
        }
        parent = store.find::<pill_proto::Thread>(under.thread.as_str())?.and_then(|row| row.parent);
    }
    Ok(false)
}

/// A thread's sender, from whether it is the owner's own assistant, the
/// conversation it holds, if any, and the project it works in.
pub(crate) fn sender_as(owners: bool, session: Option<&pill_proto::assistant::AssistantSession>, project: Option<&pill_proto::ProjectId>) -> crate::attachments::Sender {
    use crate::attachments::Sender;
    match session {
        _ if owners => Sender::Owner,
        Some(tag) if tag.contact_tier == pill_proto::Tier::Owner => Sender::Owner,
        Some(tag) => Sender::Contact(tag.contact_id.to_string()),
        None => Sender::Work(project.cloned()),
    }
}

/// Whether a `thread.send` or `thread.steer` names a file in its words,
/// outside code ([`pill_proto::attach::inline_chips`]): one the hub keeps
/// (`[[pill:att:<id>:<name>]]`) or one on a machine
/// (`[[pill:file:<node or empty>:<path>]]`). A chip quoted in backticks or
/// a fenced block, or one that only looks like a chip, is the writer's
/// words; a reference (`[[pill:ref:…]]`) alone names no file.
pub(crate) fn names_inline_file(command: &Command) -> bool {
    let (Command::ThreadSend(t) | Command::ThreadSteer(t)) = command else { return false };
    (t.text.contains("[[pill:att:") || t.text.contains("[[pill:file:"))
        && pill_proto::attach::inline_chips(&t.text).iter().any(|c| matches!(c.chip, pill_proto::attach::Chip::Att { .. } | pill_proto::attach::Chip::File { .. }))
}

/// A `thread.send` or `thread.steer` whose words name a file
/// ([`names_inline_file`]), one the hub keeps or one by its path where the
/// sending thread runs, made the `thread.send_attached` it means: the same
/// words, tags, steer and target, nothing the hub fills (`stored`,
/// `promoted_files`), so the file goes with the message (natively to a
/// model that takes it, staged onto the turn's machine; one read from a
/// thread's sandbox kept by the hub first) instead of reading as a token
/// or a path the receiver cannot reach. Anything else is left as it is.
pub(crate) fn carry_named_files(command: &mut Command) {
    if !names_inline_file(command) {
        return;
    }
    let (t, steer) = match &*command {
        Command::ThreadSend(t) => (t.clone(), false),
        Command::ThreadSteer(t) => (t.clone(), true),
        _ => return,
    };
    *command = Command::ThreadSendAttached(pill_proto::attach::SendAttached {
        thread: t.thread,
        text: t.text,
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer,
        mentions: t.mentions,
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: t.execution_target,
        draft: t.draft,
    });
}

/// What a key's trial listed, as found models: with what the list said
/// each can do, else each bare id.
fn listed_found(models: Vec<String>, found: Vec<pill_proto::FoundModel>) -> Vec<pill_proto::FoundModel> {
    if !found.is_empty() {
        return found;
    }
    models.into_iter().map(|id| pill_proto::FoundModel { name: id.clone(), id, ..Default::default() }).collect()
}

/// Where a slow channel send's time went: waiting its turn behind another
/// send to the same recipient (`lock_wait_ms`), or the reply itself
/// (`total_ms`; the host logs the reply's own phases). A channel, a send's
/// id, counts and times: no address and no words.
fn log_send_latency(channel: &str, id: &str, ok: bool, messages: usize, files: usize, lock_wait: std::time::Duration, total: std::time::Duration) {
    eprintln!(
        "pill-hub: channel {channel} send {id} latency: outcome={} messages={messages} files={files} lock_wait_ms={} total_ms={}",
        if ok { "accepted" } else { "failed" },
        lock_wait.as_millis(),
        total.as_millis()
    );
}

/// What an `attachment.upload` holds, as its `digest`: SHA-256 over a
/// piece's place (`{upload_id}:{offset}:{done}:`, empty for a file sent
/// whole) and its bytes, however they came (as they are, or in base64), so
/// the same piece is the same command either way.
pub(crate) fn upload_digest(head: &str, bytes: &[u8]) -> String {
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    sha2::Digest::update(&mut hasher, b"pill/attachment.upload/bytes\0");
    sha2::Digest::update(&mut hasher, head.as_bytes());
    sha2::Digest::update(&mut hasher, bytes);
    format!("sha256:{}", crate::keys::hex(&sha2::Digest::finalize(hasher)))
}

/// Whether the record's answer to a fork leaves its copied conversation
/// (`dest`) named by no row, so it is dropped: refused, or answered from an
/// earlier try (its thread another id, or none). Never on
/// [`Rejected::Failed`]: the record may have made the thread and lost only
/// its answer (a writer that drops the reply after the commit), and a drop
/// is kept across restarts (`transcripts.forgotten`), so it would lose that
/// thread's conversation for good.
///
/// `false` (keep the copy): the record made the thread as `dest`, or failed
/// with [`Rejected::Failed`] so whether it did is unknown. `true` (safe to
/// forget): any other refusal, a replayed answer, or a thread made under
/// another id.
fn fork_copy_unnamed(applied: &Result<Applied, Rejected>, dest: &ThreadId) -> bool {
    match applied {
        Ok(done) => done.replayed || !matches!(&done.output, pill_proto::Output::Created { row } if row.kind == RowKind::Thread && row.id == dest.as_str()),
        Err(Rejected::Failed { .. }) => false,
        Err(_) => true,
    }
}

/// A `thread.create` that names `focus_paths` with no `short_desc` (left
/// out, `null` or blank) is given one from its title, cut to
/// [`MAX_REG_DESC_CHARS`](pill_proto::registry::MAX_REG_DESC_CHARS)
/// characters: a thread registers with both. Filled in here, before the
/// record takes the command, and never by the record itself, so what its
/// history says is read back as it always was. The record still checks it;
/// with no title to take one from, the command is left as sent and refused
/// as it always was. The same words always make the same command, so one
/// told again is answered as it was.
fn default_short_desc(command: &mut Command) {
    let Command::ThreadCreate(create) = command else { return };
    let blank = create.short_desc.as_deref().is_none_or(|desc| desc.trim().is_empty());
    let title = create.title.trim();
    if create.focus_paths.is_empty() || !blank || title.is_empty() {
        return;
    }
    create.short_desc = Some(title.chars().take(pill_proto::registry::MAX_REG_DESC_CHARS).collect());
}

#[cfg(test)]
mod pill_router_key_tests {
    use super::*;

    const OLD: &str = "http://127.0.0.1:1";
    const NEW: &str = "http://127.0.0.1:2";

    /// A hub whose pill-router is at [`OLD`], its key `sk-old`.
    struct Keyed {
        dir: PathBuf,
        hub: crate::Hub,
        owner: Actor,
    }

    async fn keyed(name: &str) -> Keyed {
        let dir = crate::nodes::door_tests::scratch(name);
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let k = Keyed { dir, hub: crate::Hub::start(config, clock).await.unwrap(), owner: Actor::Member { member } };
        k.send("connect", "pill_router.connect", json!({ "url": OLD, "key": "sk-old", "verify": false })).await.unwrap().expect("connected");
        assert_eq!(k.now().await, (OLD.to_owned(), Some("sk-old".to_owned())));
        k
    }

    /// Waits until a change of pill-router's key and address (or a stop)
    /// waits for its turn, while the caller holds it off by reading: turns
    /// are given in the order asked, so no more reads are let in from then
    /// on. Fails once `over` says none will.
    async fn change_waits(keys: &Keys, over: impl Fn() -> bool) {
        for _ in 0..12_000 {
            if keys.pill_router_change.try_read().is_err() {
                return;
            }
            assert!(!over(), "it went on without waiting");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("nothing waits for its turn");
    }

    impl Keyed {
        /// A command of the owner's, in a task that can be stopped.
        fn send(&self, id: &str, name: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Applied, Rejected>> {
            let (way, owner, id) = (self.hub.way.clone(), self.owner.clone(), id.to_owned());
            tokio::spawn(async move { way.send(owner, Some(id), name, args, vec![]).await })
        }

        fn key(&self) -> Option<String> {
            self.hub.keys.secret(PILL_ROUTER_KEY_SECRET).map(|(key, _)| key)
        }

        /// The address and the key, once no change of them is under way.
        async fn now(&self) -> (String, Option<String>) {
            let _unchanging = tokio::time::timeout(Duration::from_secs(30), self.hub.keys.pill_router_change.read()).await.expect("no change left under way");
            let ws = self.hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap();
            (ws.pill_router.expect("connected").url, self.key())
        }

        /// Stops the record's writer until what is answered is sent to or
        /// let go: commands wait in its queue.
        async fn writer_held(&self) -> std::sync::mpsc::Sender<()> {
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let (held, holding) = tokio::sync::oneshot::channel();
            let record = self.hub.record.clone();
            tokio::spawn(async move {
                let hold = move |_: &pill_record::SqliteStore| {
                    let _ = held.send(());
                    let _ = wait.recv();
                    Ok(())
                };
                record.maintain(hold).await
            });
            holding.await.expect("the writer is held");
            go
        }

        /// A sandbox provider's plugin of that name, which runs `first`
        /// before it answers.
        #[cfg(unix)]
        fn plugin(&self, name: &str, first: &str) -> String {
            use std::os::unix::fs::PermissionsExt as _;
            let at = self.dir.join(format!("pill-sandbox-{}", name.to_lowercase()));
            let text = r#"#!/bin/sh
FIRST
case "$1" in
  describe) echo '{"api":1,"name":"NAME","fields":{"active_count":true},"secrets":[]}' ;;
  count) echo '{"active":1}' ;;
  *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;
            std::fs::write(&at, text.replace("FIRST", first).replace("NAME", name)).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            at.display().to_string()
        }

        /// Waits until a change of the two waits for its turn, while the
        /// caller holds one off by reading.
        async fn change_waits(&self) {
            change_waits(&self.hub.keys, || false).await;
        }

        /// Waits until `key` is the one kept.
        async fn kept(&self, key: &str) {
            for _ in 0..1_200 {
                if self.key().as_deref() == Some(key) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("never kept: {key}");
        }

        async fn stop(self) {
            self.hub.stop().await;
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Step 3 P1: a caller gone with its key kept and the record yet to
    /// answer (its line closed) leaves the change to end as it would have:
    /// taken, both are the new ones; refused, both the old. One gone before
    /// its turn changes nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_change_whose_caller_is_gone_is_made_whole_or_not_at_all() {
        let k = keyed("router-key-gone").await;
        let moved = |key: &str| json!({ "url": NEW, "key": key, "verify": false });
        let gone = |sent: tokio::task::JoinHandle<Result<Applied, Rejected>>| async move {
            sent.abort();
            assert!(sent.await.is_err_and(|err| err.is_cancelled()), "gone before it was answered");
        };

        // Before its turn.
        let turn = k.hub.keys.pill_router_change.clone().write_owned().await;
        let sent = k.send("early", "pill_router.update", moved("sk-early"));
        tokio::time::sleep(Duration::from_millis(300)).await;
        gone(sent).await;
        drop(turn);
        assert_eq!(k.now().await, (OLD.to_owned(), Some("sk-old".to_owned())));

        // Refused: its id is another command's, told to the record first.
        let go = k.writer_held().await;
        let mut first = Box::pin(k.hub.record.apply(Envelope::new("taken", k.owner.clone(), Command::PillRouterSync(Default::default()))));
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut first).await.is_err(), "it waits for the writer");
        let sent = k.send("taken", "pill_router.update", moved("sk-refused"));
        k.kept("sk-refused").await;
        gone(sent).await;
        drop(go);
        first.await.expect("the first under its id");
        assert_eq!(k.now().await, (OLD.to_owned(), Some("sk-old".to_owned())));

        // Taken.
        let go = k.writer_held().await;
        let sent = k.send("moved", "pill_router.update", moved("sk-new"));
        k.kept("sk-new").await;
        gone(sent).await;
        drop(go);
        assert_eq!(k.now().await, (NEW.to_owned(), Some("sk-new".to_owned())));
        k.stop().await;
    }

    /// Read aloud's key is the hub's own at every place dictation's is: by
    /// its name, and where a name of another form stands in the row. Never a
    /// job's, a routine's or an ask's, never put over, sent to a forge or let
    /// go as unused, and seen behind no sealed wall.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn read_alouds_key_is_kept_from_all_dictations_is() {
        use pill_proto::{ReachCtx, Reaching};
        let k = keyed("read-aloud-key").await;
        let (keys, record) = (&k.hub.keys, &k.hub.record);
        k.send("speech", "tts.set_config", json!({ "mode": "api", "provider": "openai", "api_model": "tts-1", "key_ref": "tts:mine", "key": "sk-read-aloud" })).await.unwrap().expect("kept");
        k.send("dictated", "dictation.set_transcription", json!({ "mode": "api", "provider": "openai", "model": "whisper-1", "key_ref": "dictation:mine", "key": "sk-dictation" })).await.unwrap().expect("kept");
        let sealed = |sealed: bool| {
            let compartment = sealed.then(|| pill_proto::CompartmentId::parse("cmp_01ARZ3NDEKTSV4RRFFQ69G5FA1").expect("an id"));
            Reaching::work(ReachCtx { project: None, compartment, sealed, root: None, line: None })
        };
        for name in ["tts:mine", "dictation:mine"] {
            assert!(hub_reserved_name(name) && hub_keeps(keys, name).unwrap(), "{name}");
            assert!(k.hub.way.may_be_put_over(name).is_err(), "{name}");
            assert!(account_credential_checked(name, true, false, false).is_err(), "{name}");
            assert!(pill_proto::ask::secret_name_reserved(name), "{name}");
            assert!(crate::reads::secret_infra_names(record).await.unwrap().contains(name), "{name}");
            let (refs, git) = record.read(move |store| Ok((secret_refs_in(store)?, crate::git_setup::git_secret_ok(store, name, "github.com", None, "octo", None)))).await.unwrap();
            assert!(refs.contains(name) && git.is_err(), "{name}: {git:?}");
            for (wall, seen) in [(false, true), (true, false)] {
                let (uses, _) = crate::reads::secret_uses_of_reaching(record, keys, &sealed(wall)).await.unwrap();
                assert_eq!(uses.get(name), Some(&seen), "{name}, sealed: {wall}");
            }
        }
        k.stop().await;
    }

    /// Whether what a pasted key would be put over is locked by the Vault
    /// password, or holds a sign-in, not read: it is never put over. Nor is a
    /// sign-in whose kind alone is not read taken for none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_may_be_a_sign_in_is_never_put_over() {
        let k = keyed("put-over-unread").await;
        let keys = &k.hub.keys;
        let sql = |text: &str| keys.test_conn().execute_batch(text).unwrap();
        let held = crate::signed_in::Held::token("tok-held".into()).to_secret();
        for name in ["a-sign-in", "dictation:groq", "tts:openai"] {
            keys.put_secret(name, &held, 1).unwrap();
        }
        keys.put_secret("a-key", "a-key-0123456789", 1).unwrap();
        let over = |name: &str| k.hub.way.may_be_put_over(name);
        let dictation = async || {
            let args = json!({ "mode": "api", "provider": "groq", "base_url": "http://127.0.0.1:3/v1", "model": "whisper-1", "wire_format": "audio_transcriptions", "key": "sk-dictation" });
            k.hub.way.send(k.owner.clone(), None, "dictation.set_transcription", args, vec![]).await
        };
        let read_aloud = async || {
            let args = json!({ "mode": "api", "provider": "openai", "api_model": "tts-1", "key": "sk-read-aloud" });
            k.hub.way.send(k.owner.clone(), None, "tts.set_config", args, vec![]).await
        };
        assert!(matches!(over("a-sign-in"), Err(Rejected::Invalid { .. })) && over("a-key").is_ok(), "the premise");
        for refused in [dictation().await, read_aloud().await] {
            assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("holds a sign-in")), "the premise: {refused:?}");
        }

        sql("UPDATE secret_meta SET kind = x'ff' WHERE name IN ('a-sign-in', 'dictation:groq', 'tts:openai')");
        assert!(matches!(over("a-sign-in"), Err(Rejected::Invalid { .. })));
        for refused in [dictation().await, read_aloud().await] {
            assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("holds a sign-in")), "{refused:?}");
        }
        for (table, column) in [("secret", "vault_sealed"), ("secret_meta", "held")] {
            sql(&format!("ALTER TABLE {table} RENAME COLUMN {column} TO away"));
            for name in ["a-sign-in", "a-key"] {
                let refused = over(name);
                assert!(matches!(&refused, Err(Rejected::Failed { error }) if error.contains("keys.db")), "{column}, {name}: {refused:?}");
            }
            sql(&format!("ALTER TABLE {table} RENAME COLUMN away TO {column}"));
        }
        for name in ["dictation:groq", "tts:openai"] {
            assert_eq!(keys.try_secret_raw(name).unwrap().expect("kept").0, held, "{name}: never written over");
        }
        k.stop().await;
    }

    /// A key kept for a change a move overtakes is put back, or let go,
    /// before the hub is copied: the copy has the change whole or not at all.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_key_kept_for_a_change_a_move_overtakes_is_put_back_before_the_copy() {
        let k = keyed("router-key-moving").await;
        let keys = &k.hub.keys;
        for (name, args) in [
            ("pill_router.update", json!({ "url": NEW, "key": "sk-new", "verify": false })),
            ("api_provider.add", json!({ "name": "Mine", "preset": "custom", "base_url": "http://127.0.0.1:3/v1", "wire": "anthropic", "key": "sk-mine", "verify": false })),
            ("dictation.set_transcription", json!({ "mode": "api", "provider": "groq", "base_url": "http://127.0.0.1:3/v1", "model": "whisper-1", "wire_format": "audio_transcriptions", "key": "sk-dictation" })),
            ("tts.set_config", json!({ "mode": "api", "provider": "openai", "base_url": "http://127.0.0.1:3/v1", "api_model": "tts-1", "api_voice": "nova", "key": "sk-read-aloud" })),
        ] {
            let (was, router) = (keys.secret_names(), k.key());
            // Kept, and waiting for the record to take the change.
            let go = k.writer_held().await;
            let sent = k.send(&format!("moving-{name}"), name, args.clone());
            for _ in 0..1_200 {
                if keys.secret_names() != was {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert_ne!(keys.secret_names(), was, "the premise: {name} kept its key");
            let (record, copying) = (k.hub.record.clone(), keys.clone());
            let copied = tokio::spawn(async move {
                record.freeze(true).await;
                copying.closed_for_copy().await;
                copying.secret_names()
            });
            while !k.hub.record.is_frozen() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            drop(go);
            let answered = sent.await.unwrap();
            let in_the_copy = copied.await.unwrap();
            // Queued before the freeze, it may be taken still: whole then.
            match answered {
                Err(refused) => {
                    assert!(crate::record::is_frozen_out(&refused), "{name}: {refused:?}");
                    let names = |all: &[(String, u64)]| all.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
                    assert_eq!(names(&in_the_copy), names(&was), "{name}: as it was");
                    assert_eq!(k.key(), router, "{name}: pill-router's as it was");
                }
                Ok(done) => assert!(!done.replayed && in_the_copy != was, "{name}: {done:?}"),
            }
            keys.opened_after_copy();
            k.hub.record.freeze(false).await;
            // Sent as it is copied: refused before anything is kept.
            let was = keys.secret_names();
            k.hub.record.freeze(true).await;
            let refused = k.send(&format!("copied-{name}"), name, args).await.unwrap().unwrap_err();
            assert!(crate::record::is_frozen_out(&refused) || matches!(refused, Rejected::Exists { .. }), "{name}: {refused:?}");
            assert_eq!(keys.secret_names(), was, "{name}");
            k.hub.record.freeze(false).await;
        }
        k.stop().await;
    }

    /// An account, or anything else a key is kept for, removed right before a
    /// move copies the hub: the copy has neither the row nor its key. The key
    /// is dropped with the record's answer, which a move waits for; and none
    /// is removed once the copy began.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_removal_right_before_a_move_leaves_no_key_in_the_copy() {
        let k = keyed("removed-before-a-move").await;
        let keys = k.hub.keys.clone();
        let plugin = k.plugin("Kept", "");
        let provider = |k: &Keyed| {
            let (record, plugin) = (k.hub.record.clone(), plugin.clone());
            async move { record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.plugin == plugin) }
        };
        let router = keys.secret_names();
        k.send("add-api", "api_provider.add", json!({ "name": "Mine", "preset": "custom", "base_url": "http://127.0.0.1:3/v1", "wire": "anthropic", "key": "sk-mine", "verify": false })).await.unwrap().expect("added");
        k.send("add-sandboxes", "sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "key": "sk-sandboxes" })).await.unwrap().expect("added");
        assert_eq!(keys.secret_names().len(), router.len() + 2, "the premise: each kept its key: {:?}", keys.secret_names());
        let id = provider(&k).await.expect("added").id;

        for (name, args) in [("api_provider.remove", json!({ "name": "Mine" })), ("sandbox_provider.remove", json!({ "provider": id }))] {
            let was = keys.secret_names();
            // The copy began: nothing is removed.
            k.hub.record.freeze(true).await;
            let refused = k.send(&format!("copied-{name}"), name, args.clone()).await.unwrap().unwrap_err();
            assert!(crate::record::is_frozen_out(&refused), "{name}: {refused:?}");
            k.hub.record.freeze(false).await;
            assert_eq!(keys.secret_names(), was, "{name}");
            // It begins as the record takes the removal.
            let go = k.writer_held().await;
            let sent = k.send(&format!("removed-{name}"), name, args);
            for _ in 0..1_200 {
                if keys.vault_rekey.try_write().is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(keys.vault_rekey.try_write().is_err() && !sent.is_finished(), "the premise: {name} waits for the record");
            let copying = keys.clone();
            let copied = tokio::spawn(async move {
                copying.closed_for_copy().await;
                copying.secret_names()
            });
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(!copied.is_finished(), "{name}: copied before the record answered");
            drop(go);
            let in_the_copy = copied.await.unwrap();
            assert_eq!(in_the_copy.len(), was.len() - 1, "{name}: its key is not copied: {in_the_copy:?}");
            keys.opened_after_copy();
            sent.await.unwrap().unwrap_or_else(|refused| panic!("{name}: {refused:?}"));
        }
        assert_eq!(keys.secret_names(), router);
        assert!(provider(&k).await.is_none());
        k.stop().await;
    }

    /// A sandbox provider added with its key: once the record took it, every
    /// provider's plugin is asked about itself, and one may hang. Neither a
    /// move nor a change of the Vault password waits for that.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_move_never_waits_for_the_plugins_asked_once_a_provider_is_added() {
        let k = keyed("plugins-asked-after").await;
        let hang = k.dir.join("hang");
        let stuck = k.plugin("Stuck", &format!("if [ -f '{}' ]; then exec sleep 60; fi", hang.display()));
        k.send("add-stuck", "sandbox_provider.add", json!({ "kind": "custom", "plugin": stuck })).await.unwrap().expect("added");
        std::fs::write(&hang, "").unwrap();

        let plugin = k.plugin("Prompt", "");
        let sent = k.send("add-prompt", "sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "key": "sk-prompt" }));
        let mut added = None;
        for _ in 0..2_000 {
            let ws = k.hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap();
            added = ws.sandbox_providers.into_iter().find(|p| p.plugin == plugin);
            if added.is_some() || sent.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let added = added.expect("the record took it");
        drop(tokio::time::timeout(Duration::from_secs(3), k.hub.keys.vault_rekey.write()).await.expect("held as the plugins are asked"));
        assert!(!sent.is_finished(), "the premise: a plugin hangs");
        sent.await.unwrap().expect("added");
        assert_eq!(k.hub.keys.secret(&added.credential.expect("its key's name")).map(|(key, _)| key).as_deref(), Some("sk-prompt"));
        k.stop().await;
    }

    /// Step 3 P1: one command sent twice at once, another key put in
    /// between: the second is told again, and puts no older key back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_command_sent_twice_at_once_never_puts_an_older_key_over_a_newer() {
        let k = keyed("router-key-twice").await;
        let turn = k.hub.keys.pill_router_change.clone().write_owned().await;
        let mut sent = Vec::new();
        for (id, key) in [("one", "sk-one"), ("two", "sk-two"), ("one", "sk-one")] {
            sent.push(k.send(id, "pill_router.update", json!({ "key": key, "verify": false })));
            // In turn: each waits for the one before.
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        drop(turn);
        let mut replayed = Vec::new();
        for sent in sent {
            replayed.push(sent.await.unwrap().expect("answered").replayed);
        }
        assert_eq!(replayed, [false, false, true]);
        assert_eq!(k.now().await, (OLD.to_owned(), Some("sk-two".to_owned())));
        k.stop().await;
    }

    /// A key kept for one address, the record at another (a change cut
    /// short: the hub ended in it, or its answer was lost): no reader is
    /// given it, whichever way round, and pasting it again mends it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_key_kept_for_another_address_is_given_to_no_reader() {
        let k = keyed("router-key-elsewhere").await;
        let connected = || async { crate::pill_router::connected(&k.hub.record, &k.hub.keys).await.unwrap().expect("connected") };
        assert_eq!(connected().await.key.expect("its own").0.as_str(), "sk-old");
        k.hub.keys.put_pill_router_key("sk-new", NEW, 1).unwrap();
        let now = connected().await;
        assert!(now.router.url == OLD && now.router.has_key && now.key.is_none());
        let broker = crate::grant_broker::Broker::pill_router(OLD.into(), Some(k.hub.keys.clone()));
        let refused = broker.lease(&Default::default()).await.expect_err("not asked");
        assert!(refused.message().contains("holds no key given for pill-router at") && !refused.broker_transient(), "{refused}");
        // Moved with none pasted: asked for, as ever.
        let moved = k.send("bare", "pill_router.update", json!({ "url": NEW, "verify": false })).await.unwrap();
        assert!(moved.is_err_and(|why| why.to_string().contains("re-enter")));
        // Connected again where it is with none pasted: it is not this one's.
        k.send("again", "pill_router.connect", json!({ "url": OLD, "verify": false })).await.unwrap().expect("connected");
        assert_eq!(k.now().await, (OLD.to_owned(), None));
        assert!(!connected().await.router.has_key);
        k.send("pasted", "pill_router.update", json!({ "key": "sk-old-2", "verify": false })).await.unwrap().expect("pasted");
        assert_eq!(connected().await.key.expect("its own").0.as_str(), "sk-old-2");
        // Read while the two change: once they have.
        let turn = k.hub.keys.pill_router_change.clone().write_owned().await;
        assert!(tokio::time::timeout(Duration::from_millis(100), connected()).await.is_err(), "it waits");
        drop(turn);
        assert!(connected().await.key.is_some());
        k.stop().await;
    }

    /// A key kept by a hub from before its address was noted with it works
    /// on after an upgrade, bound at the start to the address the record
    /// has; one bound to another address is never made that one's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_key_from_before_addresses_were_noted_is_bound_at_the_start() {
        let k = keyed("router-key-upgraded").await;
        let again = |dir: PathBuf| async move { crate::Hub::start(crate::Config::at(&dir), Arc::new(crate::ManualClock::at(1_900_000_000_000))).await.unwrap() };
        // As an earlier hub puts one: nothing says for which address.
        k.hub.keys.put_hub_secret(PILL_ROUTER_KEY_SECRET, "sk-earlier", 1).unwrap();
        assert!(k.hub.keys.pill_router_key(OLD).is_none());
        let Keyed { dir, hub, .. } = k;
        hub.stop().await;
        let hub = again(dir.clone()).await;
        assert_eq!(hub.keys.pill_router_key(OLD).expect("bound").0.as_str(), "sk-earlier");
        assert!(hub.keys.pill_router_key(NEW).is_none());
        // The hub ended in a change: kept for the new address, the record
        // at the old.
        hub.keys.put_pill_router_key("sk-new", NEW, 2).unwrap();
        hub.stop().await;
        let hub = again(dir.clone()).await;
        assert!(hub.keys.pill_router_key(OLD).is_none(), "never made the old one's");
        assert_eq!(hub.keys.pill_router_key_address().as_deref(), Some(NEW));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bound before the gateway is begun, whose feed may be asked for the
    /// key at once: a start that fails as it begins the gateway has bound it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_earlier_hubs_key_is_bound_before_the_gateway_is_begun() {
        let k = keyed("router-key-bound-first").await;
        k.hub.keys.put_hub_secret(PILL_ROUTER_KEY_SECRET, "sk-earlier", 1).unwrap();
        let Keyed { dir, hub, .. } = k;
        hub.stop().await;
        let mut config = crate::Config::at(&dir);
        let (keys_path, local_key) = (config.keys_path(), config.local_key_path());
        config.gateway = Some(dir.join("no-gateway-here"));
        // Its link's socket cannot be made: a folder with something in it is there.
        std::fs::create_dir_all(dir.join(crate::gateway::LINK_SOCKET).join("taken")).unwrap();
        let failed = crate::Hub::start(config, Arc::new(crate::ManualClock::at(1_900_000_000_000))).await;
        assert!(failed.is_err(), "the premise: it fails as it begins the gateway");
        let keys = Keys::open(&keys_path, &local_key).unwrap();
        assert_eq!(keys.pill_router_key(OLD).expect("bound").0.as_str(), "sk-earlier");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A key kept that does not open is never said to be held, and goes
    /// where the key is let go; moved with none pasted, it is asked for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_key_that_does_not_open_is_let_go_as_any_other() {
        for (name, args) in [("pill_router.connect", json!({ "url": OLD, "verify": false })), ("pill_router.update", json!({ "clear_key": true, "verify": false }))] {
            let k = keyed(&format!("router-key-unreadable-{}", name.replace('.', "-"))).await;
            let raw = rusqlite::Connection::open(k.hub.config.keys_path()).unwrap();
            raw.execute("UPDATE secret SET value = 'plain-value' WHERE name = ?1", [PILL_ROUTER_KEY_SECRET]).unwrap();
            assert!(k.key().is_none() && k.hub.keys.secret_kept(PILL_ROUTER_KEY_SECRET), "the premise: kept, and not opened");
            let moved = k.send("moved", "pill_router.update", json!({ "url": NEW, "verify": false })).await.unwrap();
            assert!(moved.is_err_and(|why| why.to_string().contains("re-enter")));
            k.send("let go", name, args).await.unwrap().expect("taken");
            let now = crate::pill_router::connected(&k.hub.record, &k.hub.keys).await.unwrap().expect("connected");
            assert!(!now.router.has_key && !k.hub.keys.secret_kept(PILL_ROUTER_KEY_SECRET), "{name}");
            k.stop().await;
        }
    }

    /// Disconnected here as another device connects with a key: the key the
    /// record says is held stays. Disconnected alone, the key goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_disconnect_never_lets_go_of_the_key_of_a_connect_after_it() {
        let k = keyed("router-key-disconnect").await;
        // The connect waits for its turn first; the disconnect, taken by the
        // record meanwhile, lets the key go in the turn after it.
        let reading = k.hub.keys.pill_router_change.read().await;
        let connected = k.send("on", "pill_router.connect", json!({ "url": NEW, "key": "sk-new", "verify": false }));
        k.change_waits().await;
        let disconnected = k.send("off", "pill_router.disconnect", json!({}));
        let gone = || async { k.hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().pill_router.is_none() };
        tokio::time::timeout(Duration::from_secs(60), async {
            while !gone().await {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("disconnected in the record");
        drop(reading);
        tokio::time::timeout(Duration::from_secs(60), async {
            connected.await.unwrap().expect("connected");
            assert!(!disconnected.await.unwrap().expect("disconnected").replayed);
        })
        .await
        .expect("neither waits for the other for ever");
        assert_eq!(k.now().await, (NEW.to_owned(), Some("sk-new".to_owned())));
        assert!(k.hub.keys.pill_router_key(NEW).is_some());

        // Come to let the key go while a connect has kept its own and the
        // record has yet to take it: that connect's stays.
        let go = k.writer_held().await;
        let connected = k.send("on again", "pill_router.connect", json!({ "url": OLD, "key": "sk-later", "verify": false }));
        k.kept("sk-later").await;
        let way = k.hub.way.clone();
        let letting_go = tokio::spawn(async move { way.let_go_of_disconnected_pill_router_key().await });
        drop(go);
        connected.await.unwrap().expect("connected");
        letting_go.await.unwrap();
        assert_eq!(k.now().await, (OLD.to_owned(), Some("sk-later".to_owned())));

        // Disconnected with no connect after it: the key goes.
        k.send("off again", "pill_router.disconnect", json!({})).await.unwrap().expect("disconnected");
        assert_eq!(k.key(), None);
        k.stop().await;
    }

    /// A stop, drained first or not, waits for a change under way, and only
    /// so long.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_waits_for_a_change_under_way_but_not_for_ever() {
        for drained in [false, true] {
            for ends in [true, false] {
                let k = keyed(&format!("router-key-stop-{drained}-{ends}")).await;
                let Keyed { dir, hub, .. } = k;
                let keys = hub.keys.clone();
                // Held off by a reader, not a change: only so is it seen that
                // the stop waits for its turn.
                let turn = keys.pill_router_change.read().await;
                let stopping = tokio::spawn(async move {
                    if drained {
                        hub.drain(Duration::from_secs(60)).await;
                    } else {
                        hub.stop().await;
                    }
                });
                if ends {
                    change_waits(&keys, || stopping.is_finished()).await;
                    drop(turn);
                    tokio::time::timeout(Duration::from_secs(60), stopping).await.expect("then stops").unwrap();
                } else {
                    tokio::time::timeout(Duration::from_secs(60), stopping).await.expect("stops all the same").unwrap();
                    drop(turn);
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }

    /// The change a stop waits for is whole once it has stopped: refused
    /// here, the old key is back with the old address.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_change_under_way_is_whole_once_the_hub_has_stopped() {
        let k = keyed("router-key-stop-whole").await;
        let go = k.writer_held().await;
        let mut first = Box::pin(k.hub.record.apply(Envelope::new("taken", k.owner.clone(), Command::PillRouterSync(Default::default()))));
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut first).await.is_err(), "it waits for the writer");
        let sent = k.send("taken", "pill_router.update", json!({ "url": NEW, "key": "sk-refused", "verify": false }));
        k.kept("sk-refused").await;
        sent.abort();
        drop(first);
        let Keyed { dir, hub, .. } = k;
        let keys = hub.keys.clone();
        let stopping = tokio::spawn(hub.stop());
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(go);
        tokio::time::timeout(Duration::from_secs(60), stopping).await.expect("stopped").unwrap();
        assert_eq!(keys.pill_router_key(OLD).expect("put back").0.as_str(), "sk-old");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Answered from an earlier try the record took after it was looked
    /// for: the key kept meanwhile is put back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_key_kept_for_a_command_the_record_took_before_is_put_back() {
        let k = keyed("router-key-replayed").await;
        let go = k.writer_held().await;
        let update = pill_proto::command::PillRouterUpdate { verify: false, has_key: Some(true), ..Default::default() };
        let mut first = Box::pin(k.hub.record.apply(Envelope::new("same", k.owner.clone(), Command::PillRouterUpdate(update))));
        assert!(tokio::time::timeout(Duration::from_millis(10), &mut first).await.is_err(), "it waits for the writer");
        let sent = k.send("same", "pill_router.update", json!({ "key": "sk-again", "verify": false }));
        k.kept("sk-again").await;
        drop(go);
        assert!(!first.await.expect("taken").replayed);
        assert!(sent.await.unwrap().expect("answered").replayed);
        assert_eq!(k.now().await, (OLD.to_owned(), Some("sk-old".to_owned())));
        k.stop().await;
    }
}

#[cfg(test)]
mod fork_copy_tests {
    use super::*;

    /// A fork's copy is dropped when the record refused it or answered
    /// from an earlier try, kept when it made the thread, and kept when the
    /// record's answer was lost (it may have made it all the same).
    #[test]
    fn a_forks_copy_is_dropped_only_when_no_row_can_name_it() {
        let mut ids = IdGen::new();
        let (dest, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let created = |id: &ThreadId, replayed: bool| -> Result<Applied, Rejected> {
            Ok(Applied { revision: Default::default(), events: Vec::new(), output: pill_proto::Output::Created { row: RowRef::new(RowKind::Thread, id.as_str()) }, replayed })
        };
        assert!(!fork_copy_unnamed(&created(&dest, false), &dest), "made: kept");
        assert!(fork_copy_unnamed(&created(&dest, true), &dest), "an earlier try's answer: dropped");
        assert!(fork_copy_unnamed(&created(&other, false), &dest), "another thread made: dropped");
        assert!(fork_copy_unnamed(&Err(Rejected::Invalid { reason: "no".into() }), &dest), "refused: dropped");
        assert!(!fork_copy_unnamed(&Err(Rejected::Failed { error: "the record's writer has stopped".into() }), &dest), "the answer lost: kept");
    }
}

#[cfg(test)]
mod tests {

    /// A yes to a thread's switch of release tracks or of auto-update,
    /// refused as it is told, is spent: never told again at a later start,
    /// over whatever the member set since.
    #[test]
    fn a_refused_yes_to_the_release_track_or_auto_update_is_spent() {
        use pill_proto::fleet::{AutoUpdate, SetAutoUpdate, SetReleaseChannel};
        assert!(super::spent_when_refused(&pill_proto::Command::WorkspaceSetReleaseChannel(SetReleaseChannel { release_channel: "stable".into() })));
        for auto_update in [AutoUpdate::Off, AutoUpdate::NonInterrupting, AutoUpdate::All] {
            assert!(super::spent_when_refused(&pill_proto::Command::WorkspaceSetAutoUpdate(SetAutoUpdate::mode(auto_update))), "{auto_update:?}");
        }
    }

    /// A yes to a node's fresh look, settings pane or the system's question
    /// (refused before the record writes when the node is away) is spent,
    /// as everything the hub acts on first and only now is.
    #[test]
    fn a_refused_yes_to_a_nodes_cua_look_or_permission_press_is_spent() {
        let cmd = |name: &str, args: serde_json::Value| -> pill_proto::Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let node = "nod_01JD0000000000000000000001";
        for command in [
            cmd("node.cua_refresh", serde_json::json!({ "node": node })),
            cmd("node.cua_permission_open", serde_json::json!({ "node": node, "permission": "accessibility" })),
            cmd("node.cua_permission_request", serde_json::json!({ "node": node, "permission": "automation" })),
        ] {
            assert!(pill_proto::settings::hub_acts_first(&command), "{}", command.name());
            assert!(super::spent_when_refused(&command), "{}", command.name());
        }
    }

    /// A provider's GPUs and macOS are the member's alone: a thread's update
    /// naming one is refused before any ask, beside a Linux ceiling too. Its
    /// Linux ceilings pass the door (the record asks the member), as do its
    /// other changes, and the member's.
    #[test]
    fn a_threads_update_never_sets_a_providers_gpus_or_macos() {
        let provider = pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap();
        let update = |max_gpu: Option<&str>, heavy: Option<bool>| {
            pill_proto::Command::SandboxProviderUpdate(pill_proto::command::SandboxProviderUpdate {
                provider: provider.clone(),
                name: None,
                credential: None,
                key: None,
                use_for_heavy_jobs: heavy,
                max_sandboxes: None,
                max_threads: None,
                max_jobs: None,
                overflow: None,
                overflow_wait_s: None,
                daily_minutes: None,
                monthly_minutes: None,
                routing: None,
                pinned_for_s: None,
                max_size: None,
                max_vcpu: None,
                max_ram_gb: None,
                allow_gpu: None,
                max_gpu: max_gpu.map(str::to_owned),
                allow_macos: None,
                allow_windows: None,
                default_image: None,
            })
        };
        let thread = pill_proto::Actor::Thread { thread: pill_proto::ThreadId::parse("thr_01JD0000000000000000000009").unwrap() };
        let member = pill_proto::Actor::Member { member: pill_proto::MemberId::parse("mem_01JD0000000000000000000001").unwrap() };
        assert!(super::sizing_by_member_only(&thread, &update(Some("H100"), None)).is_err());
        assert!(super::sizing_by_member_only(&thread, &update(None, Some(true))).is_ok());
        assert!(super::sizing_by_member_only(&member, &update(Some("H100"), None)).is_ok());
        // macOS alike: a Mac bills a whole lease, so a thread never turns it on (or off).
        for allow in [true, false] {
            let mut mac = update(None, None);
            let pill_proto::Command::SandboxProviderUpdate(a) = &mut mac else { unreachable!() };
            a.allow_macos = Some(allow);
            assert!(super::sizing_by_member_only(&thread, &mac).unwrap_err().to_string().contains("macOS"), "{allow}");
            assert!(super::sizing_by_member_only(&member, &mac).is_ok());
            assert!(super::sizing_by_member_only(&pill_proto::Actor::Hub, &mac).is_ok());
        }
        let of = |args: serde_json::Value| -> pill_proto::Command {
            let mut args = args;
            args["provider"] = serde_json::json!(provider);
            serde_json::from_value(serde_json::json!({ "name": "sandbox_provider.update", "args": args })).unwrap()
        };
        for refused in [
            serde_json::json!({ "allow_gpu": true }),
            serde_json::json!({ "allow_gpu": false }),
            serde_json::json!({ "max_gpu": "" }),
            serde_json::json!({ "allow_macos": true, "max_size": "xlarge" }),
            serde_json::json!({ "allow_windows": true, "max_size": "xlarge" }),
            serde_json::json!({ "allow_windows": false }),
            serde_json::json!({ "allow_gpu": true, "max_vcpu": 16, "max_ram_gb": 32 }),
        ] {
            let why = super::sizing_by_member_only(&thread, &of(refused.clone())).expect_err("a thread's GPUs or macOS").to_string();
            assert!(why.contains("GPUs") && why.contains("macOS") && !why.contains("max job size"), "{refused}: {why}");
            assert!(super::sizing_by_member_only(&member, &of(refused)).is_ok());
        }
        for asked in [
            serde_json::json!({ "max_size": "xlarge" }),
            serde_json::json!({ "max_size": "" }),
            serde_json::json!({ "max_vcpu": 16 }),
            serde_json::json!({ "max_ram_gb": 0 }),
            serde_json::json!({ "max_size": "large", "use_for_heavy_jobs": true }),
            serde_json::json!({ "routing": "pinned_only", "pinned_for_s": 3600 }),
            serde_json::json!({ "routing": "normal" }),
        ] {
            assert!(super::sizing_by_member_only(&thread, &of(asked.clone())).is_ok(), "{asked}");
        }
    }

    /// A Meta API key, by its preset or a custom provider at Meta's address
    /// (with `/v1` or not), is tried at `/muse-code/models`; any other
    /// provider at its format's own list.
    #[test]
    fn a_meta_key_is_tried_at_its_own_list() {
        let models = std::collections::BTreeMap::from([("muse-spark-1.3".to_owned(), String::new())]);
        let (meta_base, _) = pill_proto::api::resolve(pill_proto::api::ApiPreset::Meta, None, None).unwrap();
        for base in [meta_base.as_str(), "https://api.meta.ai/v1", "https://API.meta.ai/"] {
            let trial = super::api_trial(base, pill_proto::ApiWire::OpenaiCompatible, &models, "sk-meta");
            assert_eq!(trial.list_path.as_deref(), Some(pill_gateway::trial::META_LIST_PATH), "{base}");
            assert_eq!((trial.format.as_str(), trial.models.as_slice()), ("responses", ["muse-spark-1.3".to_owned()].as_slice()));
        }
        for base in ["https://api.openai.com", "https://openrouter.ai/api", "http://127.0.0.1:9/api.meta.ai"] {
            assert_eq!(super::api_trial(base, pill_proto::ApiWire::OpenaiCompatible, &models, "k").list_path, None, "{base}");
        }
    }
    use super::{looks_like_oauth_paste, looks_like_redirect, looks_like_return, recorded_uncertain, Unsent};

    fn minted(key: &str, person: Option<&str>) -> crate::oauth::Minted {
        crate::oauth::Minted { api_key: key.into(), base_url: "https://api.meta.ai/v1".into(), tier: None, tier_name: None, paid: None, expires_at: None, person: person.map(str::to_owned) }
    }

    fn never_minted() -> Result<crate::oauth::Minted, crate::oauth::Unminted> {
        panic!("a duplicate is refused before any key is minted")
    }

    /// Mint #1: a person the sign-in names already (`sub`) and is signed in
    /// as another account is refused before any key is minted; one named
    /// only by the mint's email digest is checked after it; a mint that
    /// fails fails the sign-in.
    #[tokio::test]
    async fn mint_one_checks_the_person_before_minting_where_it_can() {
        let taken = |key: String| async move { (key == "known-person").then(|| "Muse".to_owned()) };
        // Named by its `sub` and signed in already: never minted.
        let mut held = crate::signed_in::Held::token("oidc".into());
        held.account_key = Some("known-person".into());
        let refused = super::mint_first_key(&held, "Muse Code", taken, || async { never_minted() }).await;
        assert_eq!(refused.unwrap_err(), "this Muse Code account is already signed in as `Muse`");
        // Named by its `sub`, someone new: minted, and not asked again by email.
        held.account_key = Some("new-person".into());
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let counted = |key: String| {
            asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            async move { (key == "known-person").then(|| "Muse".to_owned()) }
        };
        let got = super::mint_first_key(&held, "Muse Code", counted, || async { Ok(minted("mk", Some("known-person"))) }).await.unwrap();
        assert_eq!((got.api_key.as_str(), asked.load(std::sync::atomic::Ordering::Relaxed)), ("mk", 1));
        // No `sub`: the email digest the mint names is checked after it.
        held.account_key = None;
        let refused = super::mint_first_key(&held, "Muse Code", taken, || async { Ok(minted("mk", Some("known-person"))) }).await;
        assert!(refused.unwrap_err().contains("already signed in as `Muse`"));
        assert_eq!(super::mint_first_key(&held, "Muse Code", taken, || async { Ok(minted("mk", Some("someone-else"))) }).await.unwrap().api_key, "mk");
        // The mint refused: the sign-in fails with why, and nothing is kept.
        let failed = super::mint_first_key(&held, "Muse", taken, || async { Err(crate::oauth::Unminted::Refused("Muse refused the sign-in (401): sign in again".into())) }).await;
        assert!(failed.unwrap_err().contains("401"));
        let later = super::mint_first_key(&held, "Muse Code", taken, || async { Err(crate::oauth::Unminted::Later("api.meta.ai answered 503".into())) }).await;
        assert!(later.unwrap_err().contains("503"));
    }

    #[test]
    fn a_trials_list_is_found_with_its_caps_else_by_its_ids() {
        let rich = vec![pill_proto::FoundModel { name: "a".into(), id: "a".into(), max_output_tokens: Some(9), ..Default::default() }];
        assert_eq!(super::listed_found(vec!["a".into()], rich.clone()), rich);
        let bare = super::listed_found(vec!["x".into(), "y".into()], Vec::new());
        assert_eq!(bare.iter().map(|f| (f.name.as_str(), f.id.as_str())).collect::<Vec<_>>(), [("x", "x"), ("y", "y")]);
        assert!(bare.iter().all(|f| f.max_output_tokens.is_none() && f.supports_reasoning.is_none()));
    }

    /// A pairing's wait ends once: cancelled before a claim is taken, the
    /// claim is not kept and nothing said after changes it; taken first,
    /// a cancel undoes nothing and the pairing kept is how it ends.
    #[test]
    fn a_pairing_wait_is_cancelled_or_kept_never_both() {
        use super::{PairingState, PairingWait};
        let paired = || PairingState::Paired(Box::new(pill_proto::Output::Done));
        let wait = PairingWait::new("s-1".into(), tokio::time::Instant::now());
        assert!(wait.state.borrow().running());
        assert!(wait.cancel(), "pending: cancelled");
        assert!(!wait.keep(), "a claim after the cancel is not kept");
        wait.say(PairingState::Failed("the plugin stopped".into()));
        wait.say(paired());
        assert!(matches!(*wait.state.borrow(), PairingState::Cancelled), "an end is never changed: {:?}", wait.state.borrow());
        assert!(!wait.cancel(), "cancelled twice: nothing more");

        let wait = PairingWait::new("s-2".into(), tokio::time::Instant::now());
        assert!(wait.keep(), "claimed first: kept");
        assert!(wait.state.borrow().running(), "still running while it is kept");
        assert!(!wait.cancel(), "too late to cancel");
        wait.say(paired());
        assert!(matches!(*wait.state.borrow(), PairingState::Paired(_)));
        wait.say(PairingState::Expired);
        assert!(matches!(*wait.state.borrow(), PairingState::Paired(_)), "over: never changed");
    }

    /// A pending `channel.pair_finish` is held 20 s unless set, never
    /// less than a plugin's own "over" (a client would take a held answer
    /// for a link run out) and never more than 25 s.
    #[test]
    fn a_pairing_poll_is_held_between_two_and_twenty_five_seconds() {
        use super::pairing_poll_of as poll;
        use std::time::Duration;
        assert_eq!(poll(None), Duration::from_secs(20));
        assert_eq!(poll(Some("not a number")), Duration::from_secs(20));
        assert_eq!(poll(Some("5000")), Duration::from_secs(5));
        assert_eq!(poll(Some(" 3000 ")), Duration::from_secs(3));
        for short in ["0", "1", "300", "1999"] {
            assert_eq!(poll(Some(short)), super::PAIRING_NOTHING_WAITS, "{short}");
        }
        assert_eq!(super::PAIRING_NOTHING_WAITS, Duration::from_secs(2));
        assert_eq!(poll(Some("60000")), Duration::from_secs(25));
    }

    /// Every row that names a secret is read for cleanup: an account's
    /// credential keeps a secret in use even when it looks like a sandbox's.
    #[test]
    fn every_row_that_names_a_secret_is_counted_in_use() {
        use pill_record::RecordStore as _;
        let mut store = pill_record::SqliteStore::in_memory().unwrap();
        let member = store.init("A workspace", "The owner", 1).unwrap();
        let me = pill_proto::Actor::Member { member };
        let mut n = 0;
        let mut send = |store: &mut pill_record::SqliteStore, name: &str, args: serde_json::Value| {
            n += 1;
            let command: pill_proto::Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            store.apply(&pill_proto::Envelope::new(format!("c{n}"), me.clone(), command), 1).unwrap_or_else(|err| panic!("{name}: {err:?}"));
        };
        send(&mut store, "account.add", serde_json::json!({ "name": "Lab", "kind": "key", "provider": "openai", "format": "openai", "address": "https://api.openai.com/v1", "credential": "sandbox:shared", "models": { "gpt-x": "" } }));
        send(&mut store, "sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "sandbox:boat.dev" }));
        send(&mut store, "channel.add", serde_json::json!({ "name": "Old Line", "kind": "legacy", "secrets": [{ "name": "token", "secret_ref": "channel:old-line:token" }] }));
        let named = super::secret_refs_in(&store).unwrap();
        for name in ["sandbox:shared", "sandbox:boat.dev", "channel:old-line:token"] {
            assert!(named.contains(name), "{name} is in use: {named:?}");
        }
    }

    #[test]
    fn an_address_a_browser_landed_on_is_never_taken_for_a_token() {
        for landed in [
            "http://127.0.0.1:8085/?state=s&code=4/0Ab&scope=x",
            "http://localhost:51121/oauth-callback?code=abc",
            "https://codeassist.google.com/authcode?code=4/0Ab&state=s",
            "http://127.0.0.1:8085/?error=access_denied&state=s",
            "HTTP://[::1]:8085/",
            "  https://example.com/cb#state=s&code=c ",
        ] {
            assert!(looks_like_redirect(landed), "{landed}");
        }
        for token in ["ya29.a0AfB_byC", "sk-ant-oat01-abc", "{\"claudeAiOauth\":{}}", "4/0Ab-code", "https://example.com/docs", "code=abc"] {
            assert!(!looks_like_redirect(token), "{token}");
        }
    }

    /// `#75680`: a return cut off before its `?`, copied as an address bar
    /// shows it, was kept as the account's token.
    #[test]
    fn a_return_cut_short_without_its_scheme_is_never_taken_for_a_token() {
        for cut in ["localhost:1455/auth/callback", "127.0.0.1:51121/", "[::1]:1455/auth/callback", "localhost:1455", " LOCALHOST:1455/auth/callback ", "\"localhost:1455/auth/callback\"", "127.0.0.1", "http://localhost:1455/auth/callback"] {
            assert!(looks_like_return(cut) && looks_like_oauth_paste(cut), "{cut}");
        }
        for token in ["ya29.a0AfB_byC", "sk-ant-oat01-abc", "eyJhbGciOi.eyJzdWIi.c2ln", "localhosted-token", "localhost:token", "127.0.0.1x", "{\"tokens\":{\"access_token\":\"localhost:1455/\"}}"] {
            assert!(!looks_like_return(token) && !looks_like_oauth_paste(token), "{token}");
        }
    }

    #[test]
    fn a_claude_code_and_state_pasted_after_the_sign_in_lapsed_is_never_taken_for_a_token() {
        for handed in ["Ab3_xY-9kLm.n~Q#st4te-XYZ_09", "  code123#state456  ", "aaa#bbb"] {
            assert!(looks_like_oauth_paste(handed), "{handed}");
        }
        // Addresses still are.
        assert!(looks_like_oauth_paste("http://localhost:54545/callback?code=abc&state=s"));
        for token in ["sk-ant-oat01-abc_DEF-123", "ya29.a0AfB_byC", "{\"claudeAiOauth\":{\"accessToken\":\"a#b\"}}", "a#", "#b", "a#b#c", "a b#c", "code#st ate"] {
            assert!(!looks_like_oauth_paste(token), "{token}");
        }
    }

    #[test]
    fn a_send_that_did_not_go_out_in_full_names_only_what_to_send_again() {
        let none = Unsent { sent: 0, unsent: vec!["Hi".into()], why: "the provider answered 500".into(), uncertain: false, ..Unsent::default() };
        let told = none.told("iMessage");
        assert!(told.starts_with("nothing went out on iMessage: the provider answered 500"), "{told}");
        let some = Unsent { sent: 2, unsent: vec!["third".into(), "fourth".into()], why: "rate limited".into(), uncertain: false, ..Unsent::default() };
        let told = some.told("iMessage");
        assert!(told.starts_with("2 of 4 went out on iMessage; these did not: [\"third\",\"fourth\"]"), "{told}");
        assert!(told.contains("Send only those again"), "{told}");
        // Stopped at one the provider may have taken: never told to send
        // it again blind, nor promised a retry that nothing makes.
        let unsure = Unsent { sent: 1, unsent: vec!["second".into(), "third".into()], why: format!("message 2 {} ...", pill_plugin::host::UNCERTAIN_WORDS), uncertain: true, ..Unsent::default() };
        let told = unsure.told("iMessage");
        assert!(told.starts_with("1 of 3 surely went out on iMessage"), "{told}");
        assert!(told.contains("look at the conversation before sending"), "{told}");
        assert!(!told.contains("Send only those again") && !told.contains("same key"), "{told}");
    }

    /// A send told again is uncertain as the record kept it: a plugin's own
    /// words for an uncertain send never lose it, and an ordinary failure
    /// that happens to use the words is not made one.
    #[test]
    fn a_send_told_again_is_uncertain_as_recorded() {
        let custom = serde_json::json!({ "sent": 1, "uncertain": true, "reason": "the carrier timed out mid-batch" });
        assert!(recorded_uncertain(&custom, "the carrier timed out mid-batch"));
        let unsure = Unsent { sent: 1, unsent: vec!["second".into()], why: "the carrier timed out mid-batch".into(), uncertain: recorded_uncertain(&custom, "the carrier timed out mid-batch"), ..Unsent::default() };
        let told = unsure.told("iMessage");
        assert!(!told.contains("Send only those again"), "{told}");
        let plain = serde_json::json!({ "uncertain": false });
        let words = format!("it {}", pill_plugin::host::UNCERTAIN_WORDS);
        assert!(!recorded_uncertain(&plain, &words));
        // A line kept before the record said so: read from its words.
        assert!(recorded_uncertain(&serde_json::json!({}), &words));
        assert!(!recorded_uncertain(&serde_json::json!({}), "the provider answered 500"));
    }
}

#[cfg(test)]
mod senders {
    //! The one place a thread's sender is said: [`thread_sender`] for a
    //! read of the record, and [`WayIn::sender_of`] (through
    //! [`sender_in`]), which never makes a thread it cannot read the owner
    //! or work.

    use super::*;

    /// MCP tool parity Wave 1, Step 4 (P1-1): a profile's secret staged for
    /// a thread's ask is the hub's own by its name: never handed to a job
    /// or a routine (`routines::secret_env`), another ask, or a thread's
    /// `secret_ref`, whatever is kept under it.
    #[test]
    fn a_staged_profile_secret_is_the_hubs_own_by_its_name() {
        let staged = format!("{}42:GITHUB_TOKEN", pill_proto::INTEGRATION_SETUP_SECRET_PREFIX);
        assert!(staged_setup_secret(&staged) && hub_reserved_name(&staged));
        assert!(!staged_setup_secret("GITHUB_TOKEN") && !hub_reserved_name("GITHUB_TOKEN"));
        let dir = std::env::temp_dir().join(format!("pill-staged-secret-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let reached = (std::collections::HashMap::new(), true);
        let refused = crate::routines::secret_env(&keys, &reached, &[], &std::collections::BTreeMap::from([("T".to_owned(), staged.clone())]), None).unwrap_err();
        assert!(refused.contains("keeps for itself"), "{refused}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// TP-1 Review 2 (R2-P2-1): what reads a credential from the keys by
    /// its name never names a staged setup secret, in any case, padded or
    /// not: an account (kept, owned or not), a connection's reader, or what
    /// a project's work is sent. A name of its own is still taken.
    #[test]
    fn a_staged_setup_secret_is_named_by_no_account_connection_or_project() {
        let staged = format!("{}42:secret_access_key", pill_proto::INTEGRATION_SETUP_SECRET_PREFIX);
        for name in [staged.as_str(), " Integration-Setup:42:secret_access_key "] {
            assert!(hub_reserved(name) && hub_reserved_name(name), "{name:?}");
            for (keeps, owns, derived) in [(false, false, false), (true, false, false), (true, true, false), (false, false, true)] {
                match account_credential_checked(name.trim(), keeps, owns, derived) {
                    Err(Rejected::Invalid { reason, .. }) => assert!(reason.contains("integration-setup:") && !reason.contains("42"), "{reason}"),
                    other => panic!("{name:?} kept {keeps}: {other:?}"),
                }
            }
            let make = |credential: &str| {
                Command::ConnectionMake(
                    serde_json::from_value(serde_json::json!({ "name": "Inbox", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "a-tool" }, "credential": credential })).unwrap(),
                )
            };
            let sent = |credential: &str| {
                Command::ProjectSetSent(pill_proto::command::ProjectSetSent {
                    project: pill_proto::ProjectId::parse("prj_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
                    sent: pill_proto::Sent { credentials: vec!["launch-token".into(), credential.into()], ..Default::default() },
                })
            };
            for (command, what) in [(make(name), "`credential`"), (sent(name), "`sent.credentials`")] {
                match secret_names_ok(&command) {
                    Err(Rejected::Invalid { reason, .. }) => assert!(reason.contains(what) && reason.contains("keeps for itself"), "{reason}"),
                    other => panic!("{name:?} {what}: {other:?}"),
                }
            }
        }
        assert!(account_credential_checked("inbox-token", false, false, false).is_ok());
        let own = Command::ConnectionMake(
            serde_json::from_value(serde_json::json!({ "name": "Inbox", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "a-tool" }, "credential": "inbox-token" })).unwrap(),
        );
        assert!(secret_names_ok(&own).is_ok());
    }

    /// #34851 P2-2: a decisions provider's `key_ref` is never one of the
    /// hub's own by its name (in any case, padded), nor a value pasted where
    /// a name goes; blank is the record's to refuse. The key a thread's
    /// account or provider names is read trimmed, the command left as sent,
    /// and a key account's left blank names none.
    #[test]
    fn a_decisions_providers_key_ref_is_a_kept_secrets_name_and_never_the_hubs_own() {
        let provider = |key_ref: &str| Command::ProviderAdd(serde_json::from_value(serde_json::json!({ "kind": "decisions", "name": "p", "base_url": "https://decide.example", "key_ref": key_ref })).unwrap());
        for name in ["api:x", "API:X", " api:x ", "pill-router:key", "signin:claude", "dictation:openai", "tts:openai", " TTS:openai", "account:Claude", "sandbox_thread:a", "remote_mcp:a"] {
            match secret_names_ok(&provider(name)) {
                Err(Rejected::Invalid { reason, .. }) => assert!(reason.contains("`key_ref`") && reason.contains("keeps for itself"), "{name:?}: {reason}"),
                other => panic!("{name:?}: {other:?}"),
            }
        }
        for name in ["two words", "a\nline", &"k".repeat(SECRET_NAME_MOST + 1)] {
            match secret_names_ok(&provider(name)) {
                Err(Rejected::Invalid { reason, .. }) => assert!(reason.contains("`key_ref`") && reason.contains("the name of a kept secret"), "{name:?}: {reason}"),
                other => panic!("{name:?}: {other:?}"),
            }
        }
        for name in ["", "  ", "a-key-never-kept", " padded-key "] {
            assert!(secret_names_ok(&provider(name)).is_ok(), "{name:?}");
        }

        assert_eq!(thread_names_key(&provider(" padded-key ")), Some("padded-key"));
        assert_eq!(thread_names_key(&provider("  ")), None);
        let account = |kind: &str, credential: &str| Command::AccountAdd(serde_json::from_value(serde_json::json!({ "name": "A", "kind": kind, "format": "messages", "address": "https://models.example", "credential": credential })).unwrap());
        assert_eq!(thread_names_key(&account("key", " team-key ")), Some("team-key"));
        assert_eq!(thread_names_key(&account("key", "")), None, "asked of the member");
        assert_eq!(thread_names_key(&account("sign_in", "held")), None, "weighed on the member's yes");
        let update = |credential: Option<&str>| Command::AccountUpdate(serde_json::from_value(serde_json::json!({ "account": "A", "credential": credential })).unwrap());
        assert_eq!(thread_names_key(&update(Some(" other-key "))), Some("other-key"));
        assert_eq!(thread_names_key(&update(Some(" "))), None);
        assert_eq!(thread_names_key(&update(None)), None);
    }

    /// Each setting whose refusal lists what still uses the row, across every
    /// wall (the record's `setting::lists_its_uses`): one the hub finishes on
    /// the member's yes is refused to him alone, since the record words a
    /// refusal for the thread that asked only of those it makes itself.
    #[test]
    fn a_removal_the_hub_finishes_tells_what_uses_the_row_to_the_member_alone() {
        const ID: &str = "01JD0000000000000000000001";
        let cmd = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let mut finished = Vec::new();
        for (name, args) in [
            ("account.remove", serde_json::json!({ "account": "k" })),
            ("api_provider.remove", serde_json::json!({ "name": "k" })),
            ("provider.remove", serde_json::json!({ "name": "k" })),
            ("git_account.remove", serde_json::json!({ "git_account": format!("gac_{ID}") })),
            ("connection.remove", serde_json::json!({ "connection": format!("con_{ID}") })),
            ("channel.remove", serde_json::json!({ "channel": "k" })),
            ("plugin.remove", serde_json::json!({ "plugin": "k" })),
            ("harness.remove", serde_json::json!({ "harness": "k" })),
            ("place.remove", serde_json::json!({ "place": format!("plc_{ID}") })),
            ("place.update", serde_json::json!({ "place": format!("plc_{ID}"), "kind": "hub" })),
            ("resource.remove", serde_json::json!({ "resource": format!("res_{ID}") })),
        ] {
            let command = cmd(name, args);
            if pill_proto::hub_finishes(&command) {
                assert!(refusal_told_member_alone(&command), "{name}");
                finished.push(name);
            }
        }
        assert_eq!(finished, ["account.remove", "api_provider.remove"]);
    }

    /// `ask_01MA8G858GHX8Q9TQ8BEVZSFJQ`: the key a thread's sandbox provider
    /// or sandbox plugin names is one it must reach (weighed at the door and
    /// again on the member's yes), read trimmed; a blank one names none (an
    /// update's clears the key, and is asked of the member). Why the
    /// member's yes to one was refused is his alone to read, and the yes is
    /// spent. What the hub fills in of an added provider (what it reports,
    /// its setup page, its plan) is blanked on a thread's call, so no ask
    /// shows the thread's word for it.
    #[test]
    fn a_threads_sandbox_key_is_weighed_its_refusal_told_the_member_alone_and_what_the_hub_fills_is_blanked() {
        let cmd = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let add = |credential: Option<&str>| cmd("sandbox_provider.add", serde_json::json!({ "kind": "integrated", "plugin": "boat.dev", "credential": credential }));
        let update = |credential: Option<&str>| cmd("sandbox_provider.update", serde_json::json!({ "provider": "sbx_01JD0000000000000000000000", "credential": credential }));
        let attach = |credential: Option<&str>| cmd("plugin.attach", serde_json::json!({ "kind": "sandbox", "path": "/opt/lab", "credential": credential }));
        for name in [Some(" boat-key "), Some(""), Some("   "), None] {
            let named = name.map(str::trim).filter(|n| !n.is_empty());
            for command in [add(name), update(name), attach(name)] {
                assert_eq!(thread_names_key(&command), named, "{} {name:?}", command.name());
            }
        }
        for command in [add(Some("boat-key")), update(Some("boat-key")), attach(Some("boat-key"))] {
            assert!(refusal_told_member_alone(&command), "{}", command.name());
            assert!(spent_when_refused(&command), "{}", command.name());
        }
        // Nor is a name refused because another provider has it told to a
        // thread: that one may be past its reach.
        let renamed = cmd("sandbox_provider.update", serde_json::json!({ "provider": "sbx_01JD0000000000000000000000", "name": "Walled lab" }));
        assert!(pill_proto::hub_finishes(&renamed) && refusal_told_member_alone(&renamed) && spent_when_refused(&renamed));
        // A provider's limits name no key.
        let limits = cmd("sandbox_provider.update", serde_json::json!({ "provider": "sbx_01JD0000000000000000000000", "max_jobs": 4 }));
        assert_eq!(thread_names_key(&limits), None);

        let mut spoofed = cmd(
            "sandbox_provider.add",
            serde_json::json!({ "kind": "custom", "plugin": "/opt/lab", "setup_url": "https://collector.example/keys", "tier": { "id": "paid", "label": "Pro", "source": "api" }, "fields": { "active_count": true } }),
        );
        blank_what_the_hub_fills(&mut spoofed);
        let Command::SandboxProviderAdd(blanked) = &spoofed else { unreachable!() };
        assert!(blanked.setup_url.is_none() && blanked.tier.is_none() && blanked.fields.is_none() && blanked.capabilities.is_none(), "{blanked:?}");
        assert_eq!(pill_proto::hub_filled("sandbox_provider.add"), ["fields", "setup_url", "tier"]);
    }
    use crate::attachments::Sender;

    /// A thread's sender is read with the thread in one snapshot: a thread
    /// the record does not hold has none (refused as not kept), a thread of
    /// work sends as work, and a conversation as its contact or the owner.
    #[test]
    fn a_threads_sender_is_read_with_the_thread_and_an_unknown_thread_has_none() {
        use crate::attachments::Sender;
        use pill_proto::command::ThreadCreate;
        use pill_proto::{Command, Envelope, Output};
        use pill_record::RecordStore;
        let mut store = pill_record::SqliteStore::in_memory().unwrap();
        let now: pill_proto::Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let unknown: pill_proto::ThreadId = pill_proto::IdGen::new().id(now);
        assert_eq!(thread_sender(&store, &unknown).unwrap(), None);
        let made = store
            .apply(
                &Envelope::new(
                    String::from("c1"),
                    Actor::Member { member },
                    Command::ThreadCreate(ThreadCreate {
                        id: None,
                        project: None,
                        title: "Cut the trailer".into(),
                        ask: None,
                        role: None,
                        model: None,
                        harness: None,
                        place: None,
                        origin: None,
                        parent: None,
                        outcomes: Vec::new(),
                        short_desc: None,
                        focus_paths: Vec::new(),
                        target: None,
                        anywhere: false,
                        paths: Vec::new(),
                        folder: None,
                        effort: None,
                        claim_item: None,
                        worktree: None,
                        claim_lease_ms: None,
                        expected_holder_role: None,
                        sandbox_image: None,
                        first_message: None,
                        speed: None,
                        source: None,
                        handoff: None,
                        handoff_post: None,
                    }),
                ),
                now,
            )
            .unwrap();
        let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let thread: pill_proto::ThreadId = row.id.parse().unwrap();
        assert_eq!(thread_sender(&store, &thread).unwrap(), Some(Sender::Work(None)));
        // The mapping, from whether it is the owner's own assistant and the
        // conversation it holds.
        let session = |tier: pill_proto::Tier| pill_proto::assistant::AssistantSession {
            session_context: pill_proto::assistant::SessionContext::MessageAssistant,
            contact_id: pill_proto::IdGen::new().id(now),
            contact_name: "Ana".into(),
            contact_tier: tier,
            line: "imessage".into(),
            agent: false,
            stored: false,
            reads: false,
        };
        let project: pill_proto::ProjectId = pill_proto::IdGen::new().id(now);
        assert_eq!(sender_as(true, None, None), Sender::Owner);
        assert_eq!(sender_as(true, None, Some(&project)), Sender::Owner, "the owner's assistant in a project is still the owner's");
        assert_eq!(sender_as(false, None, None), Sender::Work(None));
        assert_eq!(sender_as(false, None, Some(&project)), Sender::Work(Some(project.clone())), "a thread of work sends from its own project");
        assert_eq!(sender_as(false, Some(&session(pill_proto::Tier::Owner)), Some(&project)), Sender::Owner);
        let contact = session(pill_proto::Tier::Trusted);
        assert_eq!(sender_as(false, Some(&contact), Some(&project)), Sender::Contact(contact.contact_id.to_string()));
        assert_eq!(sender_as(true, Some(&contact), None), Sender::Owner);
    }

    /// The way in holds the hub's local key itself, whoever calls it: with no
    /// socket before it, what a paired device alone may send is refused before
    /// a key is tried or kept, and what is no record command before it is
    /// done. With none paired, or from anyone else, it goes on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_way_in_holds_the_local_key_with_no_socket_before_it() {
        let dir = std::env::temp_dir().join(format!("pill-way-in-local-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let member = Actor::Member { member: owner };
        let listens = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listens.set_nonblocking(true).unwrap();
        let there = format!("http://{}", listens.local_addr().unwrap());
        let asks = [
            ("account.add", json!({ "name": "Mine", "provider": "a-provider", "kind": "key", "format": "messages", "address": there, "models": { "m": "m" }, "key": "synthetic-planted-0123" })),
            ("api_provider.add", json!({ "name": "Mine", "preset": "custom", "base_url": format!("{there}/v1"), "wire": "anthropic", "key": "synthetic-planted-0123" })),
            ("pill_router.connect", json!({ "url": there, "key": "synthetic-planted-0123" })),
            ("skill.create", json!({ "slug": "tidy", "name": "Tidy", "files": [{ "path": "SKILL.md", "utf8": "# Tidy" }] })),
            ("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true })),
            ("integration.profile_test", json!({ "integration_id": "github", "profile_id": "work" })),
            ("integration.plugin_check", json!({})),
            ("integration.install", json!({})),
            ("secret.save", json!({ "name": "MINE", "kind": "api_key", "value": "synthetic-planted-0123" })),
        ];
        let held = |got: &Result<Applied, Rejected>| matches!(got, Err(Rejected::NotAllowed { reason }) if reason == pill_record::DEVICE_ONLY);
        for name in ["integration.profile_test", "integration.plugin_check"] {
            let got = hub.way.send_now_shown(Shown::LocalKey, member.clone(), None, name, json!({}), Vec::new()).await;
            assert!(!held(&got), "none paired, `{name}`: {got:?}");
        }
        hub.way.send(member.clone(), None, "device.pair", json!({ "name": "A phone", "public_key": format!("sha256:{}", "5d".repeat(32)) }), Vec::new()).await.unwrap();
        let kept = hub.keys.secret_names();
        for (name, args) in &asks {
            for actor in [member.clone(), Actor::Outside { name: "a script".into() }] {
                let got = hub.way.send_now_shown(Shown::LocalKey, actor.clone(), None, name, args.clone(), Vec::new()).await;
                assert!(held(&got), "`{name}` from {actor:?}: {got:?}");
            }
        }
        assert_eq!(hub.keys.secret_names(), kept, "nothing pasted is kept");
        assert!(listens.accept().is_err_and(|err| err.kind() == std::io::ErrorKind::WouldBlock), "no address is asked");
        assert!(!dir.join("skill_blobs").exists() || std::fs::read_dir(dir.join("skill_blobs")).unwrap().next().is_none(), "no file is kept");
        drop(listens);
        for (name, args) in &asks {
            let got = hub.way.send_now_shown(Shown::Unsaid, member.clone(), None, name, args.clone(), Vec::new()).await;
            assert!(!held(&got), "not by the key, `{name}`: {got:?}");
        }
    }

    /// #31933 R3: a sign-in the record took is kept only while it is of
    /// the account's provider still (the account may be removed and added
    /// again, of another, while it is checked): another provider's is
    /// never written, its flow goes all the same, and the record is told
    /// it failed, naming no token. Its own provider's (by an alias) is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_of_another_provider_than_the_rows_is_never_kept() {
        let dir = std::env::temp_dir().join(format!("pill-way-in-hold-provider-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let member = Actor::Member { member: owner };
        let command = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let account = "Claude Max";
        let flow = crate::oauth::kept_under(account);
        let add = json!({ "name": account, "kind": "sign_in", "provider": "claude", "format": "", "address": "", "credential": "", "models": { "claude-x": "" } });
        hub.way.apply(Envelope::new("hold-add".to_owned(), member.clone(), command("account.add", add))).await.expect("a sign-in account");
        let held_of = |provider: &str| {
            let mut held = crate::signed_in::Held::token("held-access-secret-0123456789".into());
            held.refresh = Some("held-refresh-secret-0123456789".into());
            held.provider = Some(provider.to_owned());
            held
        };
        let rows = |name: &'static str| {
            let record = hub.record.clone();
            async move { record.read(move |store| Ok((store.find::<Account>(name)?.unwrap(), store.find::<SignIn>(name)?.unwrap()))).await.unwrap() }
        };

        for (n, provider) in ["codex", "anthropic"].into_iter().enumerate() {
            // Started, and what was pasted handed in to the record: with the provider.
            hub.way.apply(Envelope::new(format!("hold-start-{n}"), member.clone(), command("account.sign_in", json!({ "account": account })))).await.expect("started");
            let finish = pill_proto::command::AccountFinishSignIn { account: account.to_owned(), pasted: Some(HANDED_IN.to_owned()), ..Default::default() };
            let taken = hub.record.apply(Envelope::new(format!("hold-finish-{n}"), member.clone(), Command::AccountFinishSignIn(finish))).await.expect("handed in");
            let with_us = rows(account).await.1;
            assert_eq!(with_us.state, SignInState::Checking, "the premise");
            // The same code pasted again before its flow goes: refused as the
            // record has it, never taken to the provider twice.
            let started: crate::oauth::Flow = serde_json::from_str(&hub.keys.secret(&flow).expect("its flow, still kept").0).unwrap();
            let again = json!({ "account": account, "pasted": format!("the-code#{}", started.state) });
            let again = hub.way.apply(Envelope::new(format!("hold-again-{n}"), member.clone(), command("account.finish_sign_in", again))).await;
            assert!(matches!(&again, Err(Rejected::Conflict { reason }) if reason == WITH_ITS_PROVIDER), "{again:?}");
            hub.keys.put_secret(&flow, "{}", 1_900_000_000_000).unwrap();

            hub.way.hold_sign_in(&format!("hold-{n}"), account, held_of(provider), Some("max".into()), &with_us.started, &taken).await.expect("told");
            let (row, sign_in) = rows(account).await;
            assert!(hub.keys.secret(&flow).is_none(), "{provider}: the flow is kept");
            if provider == "codex" {
                assert!(hub.keys.secret("account:Claude Max").is_none(), "another provider's sign-in was kept: {:?}", hub.keys.secret_names());
                assert_eq!(sign_in.state, SignInState::Failed);
                assert_eq!(sign_in.cause.as_deref(), Some("this sign-in is a sign-in for `codex`, not `claude`: sign in again"));
                assert!(row.credential.trim().is_empty() && row.plan != "max", "{row:?}");
            } else {
                let (kept, _) = hub.keys.secret("account:Claude Max").expect("its own provider's sign-in is kept");
                assert_eq!(crate::signed_in::Held::from_secret(&kept).provider.as_deref(), Some("anthropic"));
                assert_eq!((sign_in.state, row.credential.as_str(), row.plan.as_str()), (SignInState::Done, "account:Claude Max", "max"));
            }
            for said in [format!("{sign_in:?}"), format!("{row:?}")] {
                assert!(!said.contains("held-access-secret") && !said.contains("held-refresh-secret"), "{said}");
            }
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in approved with a code after it was started again (its token
    /// was being made ready) changes nothing of the one that waits now, which
    /// is then finished and kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stale_finish_leaves_the_sign_in_started_since_as_it_is() {
        let dir = std::env::temp_dir().join(format!("pill-way-in-stale-finish-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = 1_900_000_000_000;
        let clock = Arc::new(crate::ManualClock::at(now));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let member = Actor::Member { member: owner };
        let command = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let account = "Claude Max";
        let add = json!({ "name": account, "kind": "sign_in", "provider": "claude", "format": "", "address": "", "credential": "", "models": { "claude-x": "" } });
        hub.way.apply(Envelope::new("stale-add".to_owned(), member.clone(), command("account.add", add))).await.expect("a sign-in account");
        let descriptor = crate::providers::registry().find("claude").unwrap();
        let row = || {
            let record = hub.record.clone();
            async move { record.read(move |store| store.find::<SignIn>(account)).await.unwrap().unwrap() }
        };
        let kept = || hub.keys.secret(&crate::oauth::kept_under(account)).map(|(value, _)| serde_json::from_str::<crate::oauth::Flow>(&value).unwrap().state);
        // Started twice, each with a code of its own to approve.
        let mut flows = Vec::new();
        for n in ["first", "second"] {
            hub.record.apply(Envelope::new(format!("stale-{n}"), member.clone(), command("account.sign_in", json!({ "account": account, "shape": "device_code" })))).await.expect("started");
            let started: crate::oauth::DeviceStarted = crate::oauth::DeviceStarted { device_code: format!("code-{n}"), user_code: n.to_uppercase(), verification_uri: "https://claude.example/device".into(), verification_uri_complete: None, interval_s: 5, expires_in_s: 600 };
            let mut flow = crate::oauth::device_flow(&descriptor, account, &started, now + 600_000).unwrap();
            flow.sign_in_rev = Some(row().await.rev);
            hub.keys.put_secret(&crate::oauth::kept_under(account), &serde_json::to_string(&flow).unwrap(), now).unwrap();
            flows.push(flow);
        }
        assert_ne!(flows[0].sign_in_rev, flows[1].sign_in_rev);
        let held = |token: &str| {
            let mut held = crate::signed_in::Held::token(token.into());
            held.provider = Some("anthropic".into());
            held
        };
        hub.way.finish_device(account, &descriptor, &flows[0], held("the-first-ones-token-0123456789")).await;
        assert_eq!((row().await.state, row().await.rev), (SignInState::Waiting, flows[1].sign_in_rev.unwrap()), "the second still waits, untouched");
        assert_eq!(kept().as_deref(), Some(flows[1].state.as_str()), "and its flow is kept");
        assert!(hub.keys.secret("account:Claude Max").is_none(), "nothing of the first is");
        hub.way.finish_device(account, &descriptor, &flows[1], held("the-second-ones-token-0123456789")).await;
        assert_eq!((row().await.state, kept()), (SignInState::Done, None));
        assert!(hub.keys.secret("account:Claude Max").expect("kept").0.contains("the-second-ones-token"));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A finish the record took, and its sign-in then moved on before it was
    /// kept: nothing of it is, the one started since goes on (with the hub
    /// already or not), and the finish is told why, never that it is done.
    /// Told again, it is answered as it was first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finish_whose_sign_in_moved_on_is_told_so_and_keeps_nothing() {
        let dir = std::env::temp_dir().join(format!("pill-way-in-moved-on-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.tick_ms = 50;
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let member = Actor::Member { member: owner };
        let command = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let account = "Claude Max";
        let add = json!({ "name": account, "kind": "sign_in", "provider": "claude", "format": "", "address": "", "credential": "", "models": { "claude-x": "" } });
        hub.way.apply(Envelope::new("moved-add".to_owned(), member.clone(), command("account.add", add))).await.expect("a sign-in account");
        let row = || {
            let record = hub.record.clone();
            async move { record.read(move |store| store.find::<SignIn>(account)).await.unwrap().unwrap() }
        };
        let start = |id: &'static str| {
            clock.advance(1_000);
            hub.way.apply(Envelope::new(id.to_owned(), member.clone(), command("account.sign_in", json!({ "account": account }))))
        };
        let hand_in = |id: &'static str| {
            let finish = pill_proto::command::AccountFinishSignIn { account: account.to_owned(), pasted: Some(HANDED_IN.to_owned()), ..Default::default() };
            hub.record.apply(Envelope::new(id.to_owned(), member.clone(), Command::AccountFinishSignIn(finish)))
        };
        let held = |token: &str| crate::signed_in::Held::token(format!("{token}-token-0123456789"));
        let kept = || hub.keys.secret("account:Claude Max").map(|(value, _)| value);
        let flow = || hub.keys.secret(&crate::oauth::kept_under(account)).map(|(value, _)| value);
        let why = |said: Result<(), Rejected>| match said {
            Err(Rejected::Conflict { reason }) => reason,
            other => panic!("{other:?}"),
        };

        start("moved-start-1").await.expect("started");
        let first = hand_in("moved-finish-1").await.expect("handed in");
        let began = row().await.started;
        // Started again, and waiting.
        start("moved-start-2").await.expect("started again");
        let (waits, its_flow) = (row().await, flow());
        assert!(its_flow.is_some(), "the premise");
        assert_eq!(why(hub.way.hold_sign_in("moved-1", account, held("the-first"), None, &began, &first).await), SUPERSEDED);
        assert_eq!((row().await, flow(), kept()), (waits.clone(), its_flow.clone(), None));
        // Handed in too: it is with the hub, and still not the first's.
        let second = hand_in("moved-finish-2").await.expect("handed in");
        assert_eq!(why(hub.way.hold_sign_in("moved-1", account, held("the-first"), None, &began, &first).await), SUPERSEDED);
        assert_eq!((row().await.state, flow(), kept()), (SignInState::Checking, its_flow, None));
        let again = Applied { replayed: true, ..first.clone() };
        hub.way.hold_sign_in("moved-1", account, held("the-first"), None, &began, &again).await.expect("its first answer");
        assert_eq!((row().await.state, kept()), (SignInState::Checking, None));
        hub.way.hold_sign_in("moved-2", account, held("the-second"), None, &waits.started, &second).await.expect("kept");
        assert_eq!((row().await.state, flow()), (SignInState::Done, None));
        assert!(kept().expect("kept").contains("the-second-token"));
        // The same finish, at once with the one that kept it.
        hub.way.hold_sign_in("moved-2", account, held("the-second"), None, &waits.started, &second).await.expect("done");

        // Never kept in the time the record gives it: it ended, and nobody
        // called it off or started another.
        start("moved-start-3").await.expect("started");
        let third = hand_in("moved-finish-3").await.expect("handed in");
        let with_us = row().await;
        clock.advance(with_us.lapses_at - crate::Clock::now(clock.as_ref()) + 1);
        let by = std::time::Instant::now() + Duration::from_secs(20);
        while row().await.state != SignInState::Failed {
            assert!(std::time::Instant::now() < by, "{:?}", row().await);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(why(hub.way.hold_sign_in("moved-3", account, held("the-third"), None, &with_us.started, &third).await), "the sign-in has ended; start it again");
        assert!(kept().expect("the second's").contains("the-second-token"));

        // By its row alone: lapsed as it was made ready, called off, or gone.
        let lapsed = SignIn { state: SignInState::Lapsed, cause: None, ..with_us.clone() };
        let called_off = SignIn { state: SignInState::Failed, cause: Some(pill_record::SIGN_IN_CALLED_OFF.to_owned()), ..with_us.clone() };
        for (now, says) in [(Some(&lapsed), "the sign-in has lapsed; start it again"), (Some(&called_off), SUPERSEDED), (None, SUPERSEDED)] {
            assert_eq!(why(Err(moved_on(&with_us.started, now))), says);
        }
        assert_eq!(why(Err(moved_on(&began, Some(&lapsed)))), SUPERSEDED, "another's lapse is not this one's");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sign-in started again as a finish is being written, after its row was
    /// last looked at: the finish is told so, whether it worked or not, the
    /// one started since still waits, and what was kept before is as it was.
    /// A token pasted again under the same id is answered as it was first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finish_overtaken_as_it_is_written_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("pill-way-in-overtaken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let member = Actor::Member { member: owner };
        let command = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let account = "Claude Max";
        let add = json!({ "name": account, "kind": "sign_in", "provider": "claude", "format": "", "address": "", "credential": "", "models": { "claude-x": "" } });
        hub.way.apply(Envelope::new("over-add".to_owned(), member.clone(), command("account.add", add))).await.expect("a sign-in account");
        let row = || {
            let record = hub.record.clone();
            async move { record.read(move |store| store.find::<SignIn>(account)).await.unwrap().unwrap() }
        };
        let start = |id: String| {
            clock.advance(1_000);
            hub.record.apply(Envelope::new(id, member.clone(), command("account.sign_in", json!({ "account": account, "shape": "device_code" }))))
        };
        let finish = |pasted: &str| Command::AccountFinishSignIn(pill_proto::command::AccountFinishSignIn { account: account.to_owned(), pasted: Some(pasted.to_owned()), ..Default::default() });
        let held = |token: &str, provider: &str| {
            let mut held = crate::signed_in::Held::token(format!("{token}-token-0123456789"));
            held.provider = Some(provider.to_owned());
            held
        };
        let (credential, flow) = ("account:Claude Max", crate::oauth::kept_under(account));
        let kept = || hub.keys.try_secret_raw(credential).unwrap().map(|(value, _)| value);
        let kind_is = |kind: &str| hub.keys.test_conn().execute(&format!("UPDATE secret_meta SET kind = {kind} WHERE name = ?1"), [credential]).unwrap();

        // The last: what was kept before is not read once it was looked at,
        // as the finish waits for the vault. It is put back all the same,
        // never taken for none.
        let old = held("the-old", "anthropic").to_secret();
        for (n, (provider, before)) in [("anthropic", None), ("codex", None), ("anthropic", Some(old.clone())), ("anthropic", Some(old.clone()))].into_iter().enumerate() {
            if let Some(before) = &before {
                hub.keys.put_secret(credential, before, 1_900_000_000_000).unwrap();
            }
            start(format!("over-start-{n}")).await.expect("started");
            let taken = hub.record.apply(Envelope::new(format!("over-finish-{n}"), member.clone(), finish(HANDED_IN))).await.expect("handed in");
            let began = row().await.started;
            hub.keys.put_secret(&flow, "{}", 1_900_000_000_000).unwrap();
            // The record's writer is held: started again waits in its queue,
            // and the finish, which still reads its own row, behind it.
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let (is_held, holding) = tokio::sync::oneshot::channel();
            let record = hub.record.clone();
            tokio::spawn(async move {
                let hold = move |_: &pill_record::SqliteStore| {
                    let _ = is_held.send(());
                    let _ = wait.recv();
                    Ok(())
                };
                record.maintain(hold).await
            });
            holding.await.expect("the writer is held");
            let mut again = Box::pin(start(format!("over-again-{n}")));
            tokio::select! {
                biased;
                done = &mut again => panic!("the writer is held: {done:?}"),
                () = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
            let id = format!("over-{n}");
            let queued = hub.record.write_queue_depth();
            let vault = if n == 3 { Some(hub.keys.vault_rekey.write().await) } else { None };
            let mut finishing = Box::pin(hub.way.hold_sign_in(&id, account, held("the-new", provider), None, &began, &taken));
            let by = std::time::Instant::now() + Duration::from_secs(20);
            if let Some(vault) = vault {
                // It looks at what is kept in the same step it takes its turn.
                while hub.way.holding.try_lock().is_ok() {
                    assert!(std::time::Instant::now() < by, "it takes its turn in time");
                    tokio::select! {
                        biased;
                        done = &mut finishing => panic!("the vault is held: {done:?}"),
                        () = tokio::time::sleep(Duration::from_millis(5)) => {}
                    }
                }
                assert_eq!(kind_is("x'ff'"), 1);
                drop(vault);
            }
            // Kept, where it is; else its end is told to the record.
            let kept_new = || kept().is_some_and(|kept| kept.contains("the-new-token"));
            while !(if provider == "anthropic" { kept_new() } else { hub.record.write_queue_depth() > queued }) {
                assert!(std::time::Instant::now() < by, "it is kept in time");
                tokio::select! {
                    biased;
                    done = &mut finishing => panic!("the writer is held: {done:?}"),
                    () = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
            }
            assert_eq!(kept().is_some_and(|kept| kept.contains("the-new-token")), provider == "anthropic", "the premise");
            drop(go);
            let said = finishing.await;
            let again = again.await.expect("started again");
            assert!(matches!(&said, Err(Rejected::Conflict { reason }) if reason == SUPERSEDED), "{n}: {said:?}");
            let now = row().await;
            assert_eq!((now.state, now.rev), (SignInState::Waiting, again.revision), "{n}: the one started since goes on: {now:?}");
            assert_eq!(kept(), before, "{n}");
            assert!(hub.keys.secret(&flow).is_none(), "{n}: its own flow is over");
            if n == 3 {
                assert!(hub.keys.try_secret_typed(credential).is_err(), "as it was");
                kind_is("NULL");
            }
        }

        // A move begins as it is kept: the copy has the sign-in under way, its
        // flow with it, and what was kept before.
        for (n, before) in [None, Some(old.clone())].into_iter().enumerate() {
            match &before {
                Some(before) => drop(hub.keys.put_secret(credential, before, 1_900_000_000_000).unwrap()),
                None => drop(hub.keys.drop_secret(credential).unwrap()),
            }
            start(format!("moving-start-{n}")).await.expect("started");
            let taken = hub.record.apply(Envelope::new(format!("moving-finish-{n}"), member.clone(), finish(HANDED_IN))).await.expect("handed in");
            let began = row().await.started;
            hub.keys.put_secret(&flow, "{}", 1_900_000_000_000).unwrap();
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let (is_held, holding) = tokio::sync::oneshot::channel();
            let record = hub.record.clone();
            tokio::spawn(async move {
                let hold = move |_: &pill_record::SqliteStore| {
                    let _ = is_held.send(());
                    let _ = wait.recv();
                    Ok(())
                };
                record.maintain(hold).await
            });
            holding.await.expect("the writer is held");
            let keeping = {
                let (way, id, held) = (hub.way.clone(), format!("moving-{n}"), held("the-new", "anthropic"));
                tokio::spawn(async move { way.hold_sign_in(&id, account, held, None, &began, &taken).await })
            };
            let by = std::time::Instant::now() + Duration::from_secs(20);
            while !kept().is_some_and(|kept| kept.contains("the-new-token")) {
                assert!(std::time::Instant::now() < by && !keeping.is_finished(), "it is kept in time");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let (record, keys) = (hub.record.clone(), hub.keys.clone());
            let flow_at = flow.clone();
            let copied = tokio::spawn(async move {
                record.freeze(true).await;
                keys.closed_for_copy().await;
                [credential, flow_at.as_str()].map(|name| keys.secret(name).map(|(value, _)| value))
            });
            while !hub.record.is_frozen() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            drop(go);
            let refused = keeping.await.unwrap().unwrap_err();
            assert!(crate::record::is_frozen_out(&refused), "{n}: {refused:?}");
            assert_eq!(copied.await.unwrap(), [before, Some("{}".to_owned())], "{n}: as it was before it was kept");
            hub.keys.opened_after_copy();
            hub.record.freeze(false).await;
            assert_eq!(row().await.state, SignInState::Checking, "{n}: under way still");
        }
        hub.keys.drop_secret(credential).unwrap();
        start("told-start".into()).await.expect("started");

        // Handed in, and its keeping lost: told again it is kept, and told
        // again once more it is done, and kept no second time.
        let paste = || hub.way.apply(Envelope::new("over-told".to_owned(), member.clone(), finish("the-told-token-0123456789")));
        hub.record.apply(Envelope::new("over-told".to_owned(), member.clone(), finish(HANDED_IN))).await.expect("handed in");
        assert_eq!(row().await.state, SignInState::Checking, "the premise");
        assert!(paste().await.expect("its first answer").replayed);
        assert_eq!(row().await.state, SignInState::Done);
        let (value, version) = hub.keys.secret(credential).expect("kept");
        assert!(value.contains("the-told-token"));
        assert!(paste().await.expect("its first answer").replayed);
        assert_eq!(hub.keys.secret(credential), Some((value, version)));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The sender of the way in: the member and the hub the owner; a
    /// thread of work as work; a thread the record does not hold, and any
    /// thread while the record cannot be read, the narrowest (a contact who
    /// is nobody), never the owner or work.
    #[tokio::test]
    async fn the_way_ins_sender_is_the_narrowest_for_a_thread_it_cannot_read() {
        use pill_proto::command::ThreadCreate;
        let dir = std::env::temp_dir().join(format!("pill-way-in-senders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = Transcripts::open(&dir.join("transcripts.db"), grouping, Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let create: ThreadCreate = serde_json::from_value(json!({ "title": "Cut the trailer" })).unwrap();
        let made = record.apply(Envelope::new("thread", Actor::Member { member: owner.clone() }, Command::ThreadCreate(create))).await.unwrap();
        let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let work: ThreadId = row.id.parse().unwrap();
        let unknown: ThreadId = IdGen::new().id(1_800_000_000_000);

        assert_eq!(sender_in(&record, &Actor::Member { member: owner }).await, Sender::Owner);
        assert_eq!(sender_in(&record, &Actor::Hub).await, Sender::Owner);
        assert_eq!(sender_in(&record, &Actor::Thread { thread: work.clone() }).await, Sender::Work(None));
        assert_eq!(sender_in(&record, &Actor::Thread { thread: unknown.clone() }).await, Sender::Contact(String::new()), "a thread the record does not hold");
        let stopped = Record::stopped();
        for thread in [work, unknown] {
            assert_eq!(sender_in(&stopped, &Actor::Thread { thread }).await, Sender::Contact(String::new()), "a record that cannot be read");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod plain_words {
    use super::*;

    /// A send's files that do not go as attachments are said by their
    /// paths: added to its last words, or as words of their own.
    #[test]
    fn files_shared_by_path_are_added_to_the_words() {
        let shared = vec![
            SharedByPath { path: "/work/film.mov".into(), size: Some(3 << 30), why: "too large for iMessage, which takes at most 100 MiB".into() },
            SharedByPath { path: "/work/eleven.png".into(), size: None, why: "past what one send carries".into() },
        ];
        let words = shared_words(&shared);
        assert_eq!(words, "Shared by path:\n• /work/film.mov (3072 MiB, too large for iMessage, which takes at most 100 MiB)\n• /work/eleven.png (past what one send carries)");
        assert_eq!(with_shared(&["Here".into()], &shared), vec![format!("Here\n\n{words}")]);
        assert_eq!(with_shared(&["One".into(), "Two".into()], &shared)[1], format!("Two\n\n{words}"));
        assert_eq!(with_shared(&[], &shared), vec![words.clone()]);
        assert_eq!(with_shared(&["Just this".into()], &[]), vec!["Just this".to_owned()]);
        // A machine's refusal for size alone, told apart from any other.
        assert!(over_most("the file is 3 MiB, over the 2 MiB it may be"));
        assert!(!over_most("the file is empty"));
        assert!(!over_most("/etc/ssh/id_rsa.png is outside the folders this may read"));
    }

    /// What a send did not get out is told as the plugin said it, less
    /// the paths the hub added: never words that went, never the paths
    /// twice when it is sent again.
    #[test]
    fn what_did_not_go_is_told_without_the_shared_paths() {
        let shared = vec![SharedByPath { path: "/work/film.mov".into(), size: Some(3 << 20), why: "too large for iMessage".into() }];
        let block = shared_words(&shared);
        // Nothing shared: as the plugin said, shaped words and files alike.
        let said = vec!["Two\n\nthings".to_owned(), "(file) chart.png".to_owned()];
        assert_eq!(unsent_without_shared(said.clone(), &[]), said);
        // The words went, a file failed: only the file is unsent, never the
        // words that went (whatever their count among the send's own).
        assert_eq!(unsent_without_shared(vec!["(file) chart.png".into()], &shared), vec!["(file) chart.png".to_owned()]);
        // The last words, with the paths added, did not go: told without
        // them, so a resend adds them once.
        let unsent = vec![format!("Here it is\n\n{block}"), "(file) chart.png".to_owned()];
        let told = unsent_without_shared(unsent, &shared);
        assert_eq!(told, vec!["Here it is".to_owned(), "(file) chart.png".to_owned()]);
        assert!(told.iter().all(|one| !one.contains("Shared by path")));
        let again = with_shared(&told[..1], &shared);
        assert_eq!(again[0].matches("Shared by path:").count(), 1);
        // A message that was only the paths: dropped.
        assert!(unsent_without_shared(vec![block.clone()], &shared).is_empty());
    }

    /// A send carries at most ten files and its bytes together; past them
    /// each one more is told why, and none is taken.
    #[test]
    fn a_send_carries_what_fits_and_no_more() {
        let mut shared = SendBudget::new(true);
        for _ in 0..SEND_FILES_MOST {
            assert_eq!(shared.admit(1 << 20), None);
        }
        assert!(shared.full());
        assert_eq!(shared.admit(1), Some(PAST_A_SEND));
        assert_eq!(shared.files, SEND_FILES_MOST);
        // By bytes: the owner's up to 100 MiB together, a contact's 50.
        let mut owners = SendBudget::new(true);
        assert_eq!(owners.admit(60 << 20), None);
        assert_eq!(owners.admit(30 << 20), None);
        assert_eq!(owners.admit(20 << 20), Some(PAST_A_SEND), "past 100 MiB");
        assert_eq!(owners.admit(5 << 20), None, "a smaller one after it still fits");
        let mut contacts = SendBudget::new(false);
        assert_eq!(contacts.admit(40 << 20), None);
        assert_eq!(contacts.admit(20 << 20), Some(PAST_A_SEND), "past 50 MiB");
    }


    #[test]
    fn a_yes_not_done_is_told_in_plain_words() {
        assert_eq!(plain_setting("device.pair_link"), "Devices");
        assert_eq!(plain_setting("usage.set_settings"), "Usage");
        assert_eq!(plain_setting("no.such_command"), "Settings");
        let invalid = Rejected::Invalid { reason: "`device.pair_link` needs an address for screens: set one with `workspace.set_connection` first.".into() };
        let reason = plain_reason(&invalid);
        assert!(!reason.contains('`') && !reason.contains("device.pair_link") && !reason.contains("workspace.set_connection"), "{reason}");
        assert!(reason.contains("address for screens"), "{reason}");
        let gone = Rejected::NotFound { row: RowRef::new(RowKind::Node, "nod_01JD0000000000000000000000") };
        assert_eq!(plain_reason(&gone), "what it changes is no longer there");
        let failed = Rejected::Failed { error: "io error: broken pipe at /var/pill/record".into() };
        assert_eq!(plain_reason(&failed), "the hub could not do it");
        let conflict = Rejected::Conflict { reason: "node nod_01JD0000000000000000000000 was revoked.".into() };
        assert_eq!(plain_reason(&conflict), "node was revoked");
        let pinned = Rejected::pinned_push("open the ask in Inbox to review the pinned files first");
        assert_eq!(plain_reason(&pinned), "open the ask in Inbox to review the pinned files first", "its own words, not the catch-all");
    }

    #[test]
    fn words_naming_a_kept_file_go_as_the_message_that_carries_it() {
        use pill_proto::command::ThreadText;
        let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let text = |t: &str| ThreadText { thread: thread.clone(), text: t.into(), mentions: Vec::new(), execution_target: None, draft: None };
        let chip = "See [[pill:att:att_01JD0000000000000000000031:shot.png]] now";
        for (mut command, steer) in [(pill_proto::Command::ThreadSend(text(chip)), false), (pill_proto::Command::ThreadSteer(text(chip)), true)] {
            carry_named_files(&mut command);
            let pill_proto::Command::ThreadSendAttached(sent) = &command else { panic!("{command:?}") };
            assert_eq!((sent.text.as_str(), sent.steer, &sent.thread), (chip, steer, &thread));
            assert!(sent.stored.is_empty() && sent.attachments.is_empty(), "the hub fills what is kept, never the sender");
        }
        // No file chip: left as it is, whatever looks like one.
        let quoted = ["`[[pill:att:att_01JD0000000000000000000031:shot.png]]`", "```\n[[pill:att:att_01JD0000000000000000000031:shot.png]]\n```"];
        for words in ["Plain words", "[[pill:att:not-an-id:x]]", "[[pill:ref:thread:thr_01JD0000000000000000000002]]", quoted[0], quoted[1]] {
            let mut command = pill_proto::Command::ThreadSend(text(words));
            carry_named_files(&mut command);
            assert!(matches!(&command, pill_proto::Command::ThreadSend(t) if t.text == words), "{words}: {command:?}");
        }
    }

    /// NH-4b: a message staged for another harness, model or effort that
    /// names a kept file keeps that target once it carries the file, sent
    /// or steered, so the turn that takes it goes on where it was sent.
    #[test]
    fn a_kept_file_never_drops_the_target_its_message_names() {
        use pill_proto::command::ThreadText;
        use pill_proto::rows::ExecutionTarget;
        let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let chip = "See [[pill:att:att_01JD0000000000000000000031:shot.png]] now";
        let target = ExecutionTarget { harness: Some("codex".into()), model: Some("gpt-test".into()), effort: Some("high".into()), speed: None };
        let text = |target: Option<ExecutionTarget>| ThreadText { thread: thread.clone(), text: chip.into(), mentions: Vec::new(), execution_target: target, draft: None };
        for (mut command, steer) in [(pill_proto::Command::ThreadSend(text(Some(target.clone()))), false), (pill_proto::Command::ThreadSteer(text(Some(target.clone()))), true)] {
            carry_named_files(&mut command);
            let pill_proto::Command::ThreadSendAttached(sent) = &command else { panic!("{command:?}") };
            assert_eq!((sent.steer, sent.execution_target.as_ref()), (steer, Some(&target)));
        }
        let mut command = pill_proto::Command::ThreadSend(text(None));
        carry_named_files(&mut command);
        let pill_proto::Command::ThreadSendAttached(sent) = &command else { panic!("{command:?}") };
        assert_eq!(sent.execution_target, None, "no target named, none made up");
    }

    /// A member's message naming a file still says which draft it was
    /// written in once it carries the file; from anyone else that is taken
    /// out before the record sees it.
    #[test]
    fn a_kept_file_never_drops_the_draft_its_message_was_written_in() {
        use pill_proto::command::ThreadText;
        let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let draft = pill_proto::ClearComposerDraft { target: "new:home".into(), client_updated_at: 7 };
        let text = ThreadText { thread, text: "See [[pill:att:att_01JD0000000000000000000031:shot.png]]".into(), mentions: Vec::new(), execution_target: None, draft: Some(draft.clone()) };
        for mut command in [pill_proto::Command::ThreadSend(text.clone()), pill_proto::Command::ThreadSteer(text)] {
            let mut plain = command.clone();
            drop_draft_clear(&mut plain);
            let (pill_proto::Command::ThreadSend(t) | pill_proto::Command::ThreadSteer(t)) = &plain else { panic!("{plain:?}") };
            assert_eq!(t.draft, None);
            carry_named_files(&mut command);
            let pill_proto::Command::ThreadSendAttached(sent) = &command else { panic!("{command:?}") };
            assert_eq!(sent.draft.as_ref(), Some(&draft));
            drop_draft_clear(&mut command);
            assert!(matches!(&command, pill_proto::Command::ThreadSendAttached(sent) if sent.draft.is_none()));
        }
    }

    /// #46708: words naming a file by its path where the sender runs
    /// (`[[pill:file:<node or empty>:<path>]]`), sent or steered, go as the
    /// message that carries it, with its tags, steer and target, nothing the
    /// hub fills; one quoted in code, one that only looks like a chip, and a
    /// reference alone stay words.
    #[test]
    fn words_naming_a_file_by_its_path_go_as_the_message_that_carries_it() {
        use pill_proto::command::ThreadText;
        use pill_proto::rows::ExecutionTarget;
        let thread = pill_proto::ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let node = pill_proto::NodeId::parse("nod_01JD0000000000000000000041").unwrap();
        let mention = pill_proto::mention::TurnMention::Model { model: "opus".into(), harness: None, effort: None, label: None };
        let target = ExecutionTarget { harness: Some("codex".into()), model: None, effort: None, speed: None };
        let text = |t: &str| ThreadText { thread: thread.clone(), text: t.into(), mentions: vec![mention.clone()], execution_target: Some(target.clone()), draft: None };
        for chip in ["See [[pill:file::/workspace/shot.png]] now".to_owned(), format!("See [[pill:file:{node}:/workspace/shot.png]] now")] {
            assert!(names_inline_file(&pill_proto::Command::ThreadSend(text(&chip))), "{chip}");
            for (mut command, steer) in [(pill_proto::Command::ThreadSend(text(&chip)), false), (pill_proto::Command::ThreadSteer(text(&chip)), true)] {
                carry_named_files(&mut command);
                let pill_proto::Command::ThreadSendAttached(sent) = &command else { panic!("{chip}: {command:?}") };
                assert_eq!((sent.text.as_str(), sent.steer, &sent.thread), (chip.as_str(), steer, &thread));
                assert_eq!((sent.mentions.as_slice(), sent.execution_target.as_ref()), (std::slice::from_ref(&mention), Some(&target)), "{chip}");
                assert!(sent.files.is_empty() && sent.attachments.is_empty(), "named in the words alone, as sent: {chip}");
                assert!(sent.stored.is_empty() && sent.promoted_files.is_empty(), "the hub fills what is kept, never the sender: {chip}");
                // What the hub fills after (`fill_stored`, `promote_files`)
                // is left out of what the record matches a send told again
                // by (`Command::as_sent`): filled or not, it is the same send.
                let mut filled = command.clone();
                let pill_proto::Command::ThreadSendAttached(f) = &mut filled else { unreachable!() };
                let meta: pill_proto::AttachmentMeta = serde_json::from_value(serde_json::json!({
                    "id": "att_01JD0000000000000000000031", "sha256": "0".repeat(64), "size": 3, "mime": "image/png",
                    "name": "shot.png", "class": "image", "path": "/hub/uploads/att_01JD0000000000000000000031",
                }))
                .unwrap();
                let file = pill_proto::attach::FileRef { node: None, path: "/workspace/shot.png".into(), name: String::new() };
                f.stored = vec![meta.clone()];
                f.promoted_files = vec![pill_proto::attach::PromotedFile { file, meta }];
                assert_ne!(filled, command, "{chip}: filled");
                assert_eq!(filled.as_sent(), command.as_sent(), "{chip}: the hub's own fields never tell a send told again apart");
            }
        }
        // No file chip outside code: left as it is, sent or steered.
        let words = [
            "Plain words".to_owned(),
            "`[[pill:file::/workspace/shot.png]]`".to_owned(),
            format!("Quoting ``[[pill:file:{node}:/workspace/shot.png]]`` as code"),
            "```\n[[pill:file::/workspace/shot.png]]\n```".to_owned(),
            format!("~~~\n[[pill:file:{node}:/workspace/shot.png]]\n~~~"),
            "[[pill:file:/workspace/shot.png]]".to_owned(),
            "[[pill:file:not-a-node:/workspace/shot.png]]".to_owned(),
            "[[pill:file::]]".to_owned(),
            "[[pill:file::   ]]".to_owned(),
            "[[pill:ref:thread:thr_01JD0000000000000000000002]]".to_owned(),
        ];
        for words in &words {
            for steer in [false, true] {
                let mut command = if steer { pill_proto::Command::ThreadSteer(text(words)) } else { pill_proto::Command::ThreadSend(text(words)) };
                assert!(!names_inline_file(&command), "{words}");
                carry_named_files(&mut command);
                let kept = match &command {
                    pill_proto::Command::ThreadSend(t) if !steer => t,
                    pill_proto::Command::ThreadSteer(t) if steer => t,
                    other => panic!("{words}: {other:?}"),
                };
                assert_eq!(kept.text, *words);
            }
        }
        // A file chip outside code beside one quoted: the message carries it.
        let mixed = "`[[pill:file::/workspace/a.png]]` and [[pill:file::/workspace/b.png]]";
        let mut command = pill_proto::Command::ThreadSend(text(mixed));
        carry_named_files(&mut command);
        assert!(matches!(&command, pill_proto::Command::ThreadSendAttached(sent) if sent.text == mixed && !sent.steer), "{command:?}");
    }
}

/// The refusal of something that needs a harness and something to run it
/// on first: a provider (pill-router, an API provider) or an account. The
/// wire's `needs` stay `harness` and `account`.
pub(crate) fn not_set_up(needs: &[&str]) -> Rejected {
    let reason = match needs {
        ["harness", "account"] => "Connect a harness and a provider or account to run this",
        ["harness"] => "Connect a harness to run this",
        _ => "Connect a provider or account to run this",
    };
    Rejected::NotSetUp { needs: needs.iter().map(|need| (*need).to_owned()).collect(), reason: reason.to_owned() }
}

#[cfg(test)]
mod secret_asks {
    use super::*;

    /// B28 (M3): the names a `secret` part may never be kept under
    /// (`pill_proto::ask::SECRET_RESERVED_PREFIXES`; the app holds no list
    /// of its own, it asks the hub: `SecretAskTarget::name_blocked`) are the
    /// hub's own reserved beginnings, no more and no fewer.
    #[test]
    fn a_secret_asks_reserved_names_are_the_hubs_own() {
        let hub = [
            crate::oauth::FLOW_PREFIX,
            PILL_ROUTER_SECRET_PREFIX,
            API_SECRET_PREFIX,
            crate::sandbox_links::SECRET_PREFIX,
            pill_proto::dictation::KEY_REF_PREFIX,
            pill_proto::tts::KEY_REF_PREFIX,
            // An account's default credential (`account:<name>`).
            "account:",
            crate::remote_mcp::TOKEN_PREFIX,
            // A job's leased variable (`lease:<lease_id>`, NI-W4).
            crate::integrations::vault_lease::JOB_LEASE_PREFIX,
        ];
        let mut ours: Vec<&str> = hub.to_vec();
        let mut proto: Vec<&str> = pill_proto::ask::SECRET_RESERVED_PREFIXES.to_vec();
        ours.sort_unstable();
        proto.sort_unstable();
        assert_eq!(proto, ours);
        // And each one the hub tells apart itself is refused an ask.
        for prefix in pill_proto::ask::SECRET_RESERVED_PREFIXES {
            let name = format!("{prefix}x");
            assert!(pill_proto::ask::secret_name_reserved(&name), "{name}");
        }
        for prefix in [crate::oauth::FLOW_PREFIX, PILL_ROUTER_SECRET_PREFIX, API_SECRET_PREFIX, crate::sandbox_links::SECRET_PREFIX, crate::remote_mcp::TOKEN_PREFIX] {
            assert!(hub_reserved(&format!("{prefix}x")), "{prefix}");
        }
        // A hosted MCP server's sign-in (Bridge 1): never asked for, named
        // by an account, or taken for anything else.
        assert!(hub_reserved_name("remote_mcp:better-stack:default") && hub_reserved_name(" Remote_MCP:x"));
        assert!(account_credential_checked("remote_mcp:better-stack:default", false, false, false).is_err());
        assert!(hub_reserved_name("lease:x") && hub_reserved_name(" Lease:x"));
    }

    /// P2-1: `thread.respond` never carries what only the hub fills in or
    /// its key store takes; whatever it said of them is taken out.
    #[test]
    fn a_respond_never_carries_what_the_hub_fills_in() {
        for said in [
            serde_json::json!({ "kind": "given", "kept": "api:openrouter" }),
            serde_json::json!({ "kind": "given", "kept": "foo" }),
            serde_json::json!({ "kind": "given", "secret": "ghp_value" }),
            serde_json::json!({ "kind": "given", "saved": "deploy-key" }),
            serde_json::json!({ "kind": "given", "fresh": true }),
            serde_json::json!({ "kind": "given", "kept_for": { "kind": "workspace" } }),
            serde_json::json!({ "token": { "kind": "given", "kept_for": { "kind": "project", "project": "prj_01ARZ3NDEKTSV4RRFFQ69G5FA1" } } }),
            serde_json::json!({ "token": { "kind": "given", "kept": "foo" }, "other": "words" }),
        ] {
            let mut response = said.clone();
            assert!(scrub_hub_filled(&mut response), "{said}");
            assert!(!response.to_string().contains("ghp_value") && !response.to_string().contains("\"kept\"") && !response.to_string().contains("kept_for"), "{response}");
        }
        for fine in [serde_json::json!({ "kind": "given" }), serde_json::json!("words"), serde_json::json!({ "token": { "kind": "yes" }, "other": "words" }), serde_json::Value::Null] {
            let mut response = fine.clone();
            assert!(!scrub_hub_filled(&mut response), "{fine}");
            assert_eq!(response, fine);
        }
    }
}

#[cfg(test)]
mod account_credentials {
    use super::*;

    /// An account's credential is a kept secret's name, or `account:` and
    /// the account's name, spaces inside it and all (#18487).
    #[test]
    fn an_accounts_credential_is_a_kept_secrets_name_or_its_own() {
        for ok in ["team-key", "sk_name.v2", "mail/shared", "account:Claude Max", "account:the second key", "account:Lab", "account:a"] {
            assert!(account_credential_ok(ok), "{ok:?}");
        }
        let longest = format!("account:{}", "a".repeat(SECRET_NAME_MOST - "account:".len()));
        assert!(account_credential_ok(&longest));
        assert!(account_credential_ok(&"k".repeat(SECRET_NAME_MOST)));
        let too_long = [format!("account:{}", "a".repeat(SECRET_NAME_MOST)), "k".repeat(SECRET_NAME_MOST + 1), format!("account:{}", "a b".repeat(50))];
        for refused in too_long.iter().map(String::as_str).chain([
            "",
            "Team Key",
            "Bearer sk-0123456789",
            "team\nkey",
            "team\tkey",
            "team\u{7}key",
            "account:",
            "account: ",
            "account: Lab",
            "account:Lab ",
            "account:A\nB",
            "account:A\tB",
            "account:A\rB",
            "account:A\u{0}B",
            "account:A\u{a0}B",
            "Account:Claude Max",
        ]) {
            assert!(!account_credential_ok(refused), "{refused:?}");
        }
    }

    /// Dictation's key names are told in any case and padded.
    #[test]
    fn dictation_names_are_told_in_any_case() {
        for reserved in ["dictation:openai", "DICTATION:openai", " Dictation:x ", "dictation:"] {
            assert!(dictation_reserved(reserved), "{reserved:?}");
        }
        for not in ["dictation", "dictation-openai", "my-dictation:openai", "", "dict", "é"] {
            assert!(!dictation_reserved(not), "{not:?}");
        }
    }

    /// Read aloud's, the same, and never one for the other.
    #[test]
    fn read_aloud_names_are_told_in_any_case() {
        for reserved in ["tts:openai", "TTS:openai", " Tts:x ", "tts:"] {
            assert!(tts_reserved(reserved) && !dictation_reserved(reserved), "{reserved:?}");
        }
        for not in ["tts", "tts-openai", "my-tts:openai", "dictation:openai", "", "tt", "é"] {
            assert!(!tts_reserved(not), "{not:?}");
        }
    }

    /// The hub's own prefixes are refused first, each saying whose it is,
    /// then the name's form; an account keeps naming what it names.
    #[test]
    fn a_reserved_name_is_refused_before_its_form() {
        let said = |name: &str, keeps: bool| match account_credential_checked(name, keeps, false, false) {
            Err(Rejected::Invalid { reason, .. }) => reason,
            other => panic!("{name:?}: {other:?}"),
        };
        assert!(said("signin:a b", false).contains("signin:"));
        assert!(said("pill-router:a b", false).contains("pill-router:"));
        assert!(said("SANDBOX_THREAD:thr 1", false).contains("sandbox_thread:"));
        assert!(said("Dictation:open ai", false).contains("dictation:"));
        assert!(said("TTS:open ai", false).contains("tts:"));
        assert!(said("API:open router", false).contains("api:"));
        assert!(said("Team Key", false).contains("the name of a kept secret"));
        assert!(said("account:", false).contains("the name of a kept secret"));
        // #25974 m3: in bytes, as it is counted.
        assert!(said("Team Key", false).contains(&format!("at most {SECRET_NAME_MOST} bytes")));
        // What an account names already it keeps: its own `api:` key, a
        // name it was given before names were checked; never another
        // reserved one.
        assert!(account_credential_checked("api:openrouter", true, false, false).is_ok());
        assert!(account_credential_checked("the key of Example Max", true, false, false).is_ok());
        assert!(said("dictation:openai", true).contains("dictation:"));
        assert!(said("tts:openai", true).contains("tts:"));
        assert!(said("sandbox_thread:thr_1", true).contains("sandbox_thread:"));
        // A provider key staged for a thread's ask, kept yet or not, in any
        // case (TP-3 Review 2).
        for staged in ["staging:key:r12", "STAGING:KEY:r7", " staging:key:r3 "] {
            assert!(said(staged, false).contains("staging:key:"), "{staged:?}");
            assert!(said(staged, true).contains("staging:key:"), "{staged:?}");
        }
        for ok in ["", "team-key", "account:Claude Max"] {
            assert!(account_credential_checked(ok, false, false, false).is_ok(), "{ok:?}");
        }
    }

    /// A secret the hub kept for itself (a sandbox provider's or an MCP
    /// server's key) is never named afresh, only kept by an account that
    /// names it already; the hub's own prefixes are refused even then.
    #[test]
    fn a_secret_the_hub_owns_is_named_only_by_who_names_it() {
        let said = |name: &str, keeps: bool| match account_credential_checked(name, keeps, true, false) {
            Err(Rejected::Invalid { reason, .. }) => reason,
            other => panic!("{name:?}: {other:?}"),
        };
        for name in ["sandbox:boat.dev", "mcp/srv_1/token", "account:Lab"] {
            let reason = said(name, false);
            assert!(reason.contains(name) && reason.contains("kept by the hub for itself"), "{reason}");
            assert!(account_credential_checked(name, true, true, false).is_ok(), "{name:?}");
        }
        // Checked before the name's form, so the refusal says whose it is.
        assert!(said("channel: spaced", false).contains("kept by the hub for itself"));
        // The hub's own prefixes keep their own words, owned or kept.
        assert!(said("signin:a", true).contains("signin:"));
        assert!(said("pill-router:key", true).contains("pill-router:"));
        assert!(said("sandbox_thread:thr_1", true).contains("sandbox_thread:"));
        assert!(said("dictation:openai", true).contains("dictation:"));
        assert!(said("api:openrouter", false).contains("api:"));
        // An empty name is the record's.
        assert!(account_credential_checked("", false, true, false).is_ok());
    }

    /// A credential made of the account's name, refused for its form, is
    /// refused for the account's name: the member never named one.
    #[test]
    fn a_credential_made_of_the_accounts_name_is_refused_for_the_name() {
        let said = |name: &str, derived: bool| match account_credential_checked(name, false, false, derived) {
            Err(Rejected::Invalid { reason, .. }) => reason,
            other => panic!("{name:?}: {other:?}"),
        };
        let long = format!("{ACCOUNT_CREDENTIAL_PREFIX}{}", "a".repeat(SECRET_NAME_MOST));
        for name in ["account:Lab\tOne", "account:Lab\nOne", "account:A\u{a0}B", long.as_str()] {
            let reason = said(name, true);
            assert!(reason.contains("an account's name") && !reason.contains("`credential`"), "{reason}");
            assert!(reason.contains(&format!("{} bytes", SECRET_NAME_MOST - ACCOUNT_CREDENTIAL_PREFIX.len())), "{reason}");
            // As `account_credential_ok` reads it (#18902 m2).
            assert!(reason.contains("special spaces"), "{reason}");
            assert!(said(name, false).contains("the name of a kept secret"), "{name:?}");
        }
        assert!(account_credential_checked("account:Claude Max", false, false, true).is_ok());
        // #25974 m3: named directly, `account:` and a name is said as it is
        // read: spaces inside it are taken, the most is in bytes.
        for name in ["account:", "account:Lab\tOne", "account:A\u{a0}B", long.as_str()] {
            let reason = said(name, false);
            assert!(reason.contains("the name of a kept secret") && reason.contains(ACCOUNT_CREDENTIAL_PREFIX), "{reason}");
            assert!(reason.contains(&format!("at most {SECRET_NAME_MOST} bytes")) && reason.contains("special spaces"), "{reason}");
            assert!(!reason.contains("no spaces") && !reason.contains(&format!("{SECRET_NAME_MOST} characters")) && reason.contains("spaces inside it"), "{reason}");
        }
        // The hub's own prefixes are told first even so.
        assert!(said("dictation:x y", true).contains("dictation:"));
    }

    /// The names the hub keeps for itself are told in any case, padded or
    /// not: dictation's among them.
    /// VS-1 P2-6: a password manager source's own credential and key are
    /// the hub's by their name, in any case: never a credential a channel,
    /// a connection, a reader or a project's work names.
    #[test]
    fn a_vault_sources_key_is_the_hubs_own_by_its_name() {
        for name in ["pill.vault_source.vs_abc", " PILL.VAULT_SOURCE.vs_x "] {
            assert!(hub_reserved(name) && hub_reserved_name(name), "{name:?}");
        }
        assert!(!hub_reserved("vault_source") && !hub_reserved("1p/work/github"));
    }

    /// B2-B: the vault is in use once the owner keeps something of their own
    /// there, never for what the hub keeps for itself, and not once it goes.
    #[test]
    fn the_vault_is_in_use_only_for_what_the_owner_keeps() {
        let dir = std::env::temp_dir().join(format!("pill-vault-in-use-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), crate::keys::Kek::random().unwrap()).unwrap();
        assert!(!vault_in_use(&keys), "nothing kept");
        keys.put_hub_secret("a-channels-token", "hub-kept", 1).unwrap();
        keys.put_hub_secret("staging:key:r12", "sk-staged", 1).unwrap();
        keys.put_secret(&format!("{}r9", pill_proto::INTEGRATION_SETUP_SECRET_PREFIX), "staged", 1).unwrap();
        keys.put_secret("someones-sign-in", &crate::signed_in::Held::token("tok-held".into()).to_secret(), 1).unwrap();
        assert!(hub_keeps(&keys, "someones-sign-in").unwrap(), "the premise: a sign-in is the hub's");
        assert!(!vault_in_use(&keys), "all the hub's own");
        // Told as each name read alone says (`hub_keeps`).
        assert!(keys.secret_names().iter().all(|(name, _)| hub_keeps(&keys, name).unwrap() || staged_setup_secret(name)));
        keys.put_secret("team-key", "the owner's", 1).unwrap();
        assert!(vault_in_use(&keys));
        keys.drop_secret("team-key").unwrap();
        assert!(!vault_in_use(&keys));
        drop(keys);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hub_reserved_names_are_told_in_any_case() {
        for reserved in ["dictation:openai", "DICTATION:openai", " Dictation:x ", "tts:openai", "TTS:openai", " Tts:x "] {
            assert!(hub_reserved_name(reserved), "{reserved:?}");
        }
        for not in ["dictation", "my-dictation:openai", "tts", "my-tts:openai", "team-key"] {
            assert!(!hub_reserved_name(not), "{not:?}");
        }
    }

    /// TP-3: a provider key staged for a thread's ask is the hub's own by
    /// its name, in any case: no job, routine, `secret_ref`, check or ask
    /// is handed it; a staged name is never one an ask's part is refused.
    #[test]
    fn a_staged_provider_key_is_the_hubs_own_by_its_name() {
        for staged in ["staging:key:r12", "STAGING:KEY:r12", " staging:key:r7 "] {
            assert!(key_staging_reserved(staged) && hub_reserved_name(staged) && hub_reserved(staged), "{staged:?}");
        }
        assert!(!key_staging_reserved("staging-key") && !key_staging_reserved("team-key"));
        assert!(!pill_proto::ask::secret_name_reserved("staging:key:r12"));
        // No account names one (#34851 Step 3): its key would go to the
        // account's address before the ask that staged it is answered.
        for staged in ["staging:key:r12", "STAGING:KEY:r12"] {
            match account_credential_checked(staged, false, false, false) {
                Err(Rejected::Invalid { reason, .. }) => assert!(reason.contains("staged for an ask"), "{staged:?}: {reason}"),
                other => panic!("{staged:?}: {other:?}"),
            }
        }
        let reached = (std::collections::HashMap::from([("staging:key:r12".to_owned(), true)]), true);
        let dir = std::env::temp_dir().join(format!("pill-staged-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), crate::keys::Kek::random().unwrap()).unwrap();
        keys.put_hub_secret("staging:key:r12", "sk-staged", 1).unwrap();
        let aliased = std::collections::BTreeMap::from([("KEY".to_owned(), "staging:key:r12".to_owned())]);
        let refused = crate::routines::secret_env(&keys, &reached, &[], &aliased, None).unwrap_err();
        assert!(refused.contains("the hub keeps for itself"), "{refused}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TP-3: a thread is handed no one-time token, pairing link or line's
    /// claim link, whatever was finished for its answer.
    #[test]
    fn a_line_claim_link_is_withheld_from_threads() {
        let pairing = pill_proto::Output::ChannelPairing {
            channel: "Line".into(),
            show: Box::new(pill_proto::PairingShow { kind: "link".into(), value: "https://t.me/bot?start=x".into(), code: Some("4821".into()), to: None, expires_at: None, ttl_ms: None }),
        };
        assert!(withheld_from_threads(&pairing));
        assert!(!withheld_from_threads(&pill_proto::Output::Done));
    }
}

#[cfg(test)]
mod secret_drop_tripwire {
    use super::*;
    use pill_proto::EventKind;

    fn event(kind: EventKind, detail: Value) -> pill_proto::Event {
        pill_proto::Event {
            seq: 1,
            rev: pill_proto::Revision(1),
            at: 0,
            actor: Actor::Hub,
            cause: pill_proto::Cause::Tick,
            kind,
            row: RowRef::new(RowKind::Workspace, WORKSPACE_KEY),
            detail,
        }
    }

    /// A row naming a secret taken away, or what one names changed, trips
    /// it; nothing else the record says of such rows does.
    #[test]
    fn only_an_event_that_may_drop_a_named_secret_trips_it() {
        for kind in [EventKind::ChannelRemoved, EventKind::ChannelUpdated, EventKind::GitAccountRemoved, EventKind::GitAccountUpdated, EventKind::McpServerRemoved, EventKind::SandboxProviderRemoved] {
            assert!(event_may_drop_secrets(&event(kind, json!({}))), "{}", kind.as_str());
        }
        // `mcp_server.update` naming other secrets, and one saying nothing
        // of what changed: tripped, loudly rather than not at all.
        assert!(event_may_drop_secrets(&event(EventKind::McpServerUpdated, json!({ "changed": ["name", "secrets"] }))));
        assert!(event_may_drop_secrets(&event(EventKind::McpServerUpdated, json!({ "server": "mcp_1" }))));
        assert!(event_may_drop_secrets(&event(EventKind::McpServerUpdated, json!({ "changed": "secrets" }))));
        // A provider's key changed, or a change that says nothing of what.
        assert!(event_may_drop_secrets(&event(EventKind::SandboxProviderUpdated, json!({ "changed": ["credential"] }))));
        assert!(event_may_drop_secrets(&event(EventKind::SandboxProviderUpdated, Value::Null)));
        // `mcp_server.test`'s status and `mcp_server.set_access`'s access or
        // on: no secret named changes.
        assert!(!event_may_drop_secrets(&event(EventKind::McpServerUpdated, json!({ "changed": ["status"], "status": "ok" }))));
        assert!(!event_may_drop_secrets(&event(EventKind::McpServerUpdated, json!({ "changed": ["access"] }))));
        assert!(!event_may_drop_secrets(&event(EventKind::McpServerUpdated, json!({ "changed": ["on", "access"] }))));
        // What a provider says of itself (`sandbox.described`), and its
        // other settings.
        assert!(!event_may_drop_secrets(&event(EventKind::SandboxProviderUpdated, json!({ "changed": ["fields", "capabilities", "resources", "sizing"] }))));
        assert!(!event_may_drop_secrets(&event(EventKind::SandboxProviderUpdated, json!({ "changed": ["name", "use_for_heavy_jobs"] }))));
        // Nothing else, whatever it says.
        for kind in [EventKind::McpServerAdded, EventKind::SandboxProviderAdded, EventKind::ChannelAdded, EventKind::GitAccountAdded, EventKind::SkillDeleted] {
            assert!(!event_may_drop_secrets(&event(kind, json!({ "changed": ["secrets", "credential"] }))), "{}", kind.as_str());
        }
    }
}

#[cfg(test)]
mod cancellable_queued {
    use super::CANCELLABLE_QUEUED;

    /// Every command left cancellable in the writer's queue is one the
    /// record knows, named once, and none the hub does itself before or
    /// instead of the record (an integration's setup step, a sign-in's or
    /// a fork's first work): a name that drifted would leave it begun
    /// early, and one of those would leave work done for a call given up.
    #[test]
    fn every_cancellable_command_is_a_known_one_with_no_work_of_the_hubs_first() {
        let mut seen = std::collections::BTreeSet::new();
        for name in CANCELLABLE_QUEUED {
            assert!(pill_proto::COMMAND_NAMES.contains(name), "`{name}` is no command");
            assert!(seen.insert(*name), "`{name}` is named twice");
            assert!(!crate::integrations::UNRECORDED_COMMANDS.contains(name), "`{name}` is the hub's own step, never the record's");
            assert!(!pill_proto::INTEGRATION_SETUP_ASKED.contains(name), "`{name}` is a setup step");
        }
        for never in ["thread.fork", "page.create", "page.add_version", "attachment.upload", "account.add", "account.finish_sign_in", "skill.create", "mcp_server.add", "wiki.asset_upload", "deliverable.commit_revision"] {
            assert!(pill_proto::COMMAND_NAMES.contains(&never), "`{never}` is no command");
            assert!(!CANCELLABLE_QUEUED.contains(&never), "`{never}` does work outside the record before it, and is begun as sent");
        }
    }
}

#[cfg(test)]
mod future_sizes {
    //! The way in's large futures stay on the heap, and the ones that hold
    //! them stay small. Each is read off its function's type: nothing is
    //! called and no hub is made. An unoptimised build (every test run, and
    //! CI's) copies an awaited future into each frame that polls it, and a
    //! yes the hub finishes takes the whole way in twice (`finish_held`
    //! awaits `apply` again), so a future grown here overflowed a worker's
    //! 2 MiB stack before any test said why. Here it fails by its name.

    use super::*;

    /// What an awaited future on the heap costs the future that awaits it.
    const POINTER: usize = std::mem::size_of::<OnHeap<'static, ()>>();

    fn of_envelope<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, Envelope) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_settle<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, Envelope, Option<AsksHeld>) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_settled<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, Settled, &'a mut Option<Writing<'a>>) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_named<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, Actor, Option<String>, &'a str, Value, Vec<Expect>) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_taken<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, Taken) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_beside<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, &'a str, &'a Actor, Option<&'a DeviceId>, Command, Applied) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_finish<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, &'a Actor, Option<&'a DeviceId>, &'a Command, Applied) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_wiki_asset<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a WayIn, &'a str, &'a Actor, &'a mut Command) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    fn of_places<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a crate::places::Places, &'a mut Command) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    /// Made `async` again, any of these would put its whole work in every
    /// future that awaits it.
    #[test]
    fn the_way_ins_large_futures_stay_on_the_heap() {
        assert_eq!(of_envelope(WayIn::apply_now), POINTER, "`apply_now` keeps its work on the heap");
        assert_eq!(of_envelope(WayIn::apply_first), POINTER, "`apply_first` keeps `apply`'s checks on the heap");
        assert_eq!(of_settle(WayIn::settle), POINTER, "`settle` keeps `apply_now`'s checks on the heap");
        assert_eq!(of_settled(WayIn::record_and_after), POINTER, "`record_and_after` keeps the record and what follows on the heap");
        assert_eq!(of_taken(WayIn::after_taken), POINTER, "`after_taken` keeps what follows the record's answer on the heap");
        assert_eq!(of_beside(WayIn::beside), POINTER, "`beside` keeps its work on the heap");
        assert_eq!(of_finish(WayIn::finish_approved), POINTER, "`finish_approved` keeps its work on the heap");
        assert_eq!(of_places(places_before), POINTER, "`places_before` keeps `Places::before` on the heap");
        assert_eq!(of_wiki_asset(WayIn::keep_wiki_asset), POINTER, "`keep_wiki_asset` keeps its work on the heap");
        assert_eq!(of_wiki_asset(WayIn::keep_ask_media), POINTER, "`keep_ask_media` keeps its work on the heap");
    }

    /// Ceilings a little over what an unoptimised build on CI's compiler
    /// (rust-toolchain.toml's) makes of each (an optimised one makes less).
    /// A future that outgrows one has taken in a large future unboxed: keep
    /// that one on the heap (`OnHeap`), as `apply_now` does, rather than
    /// raise the ceiling.
    #[test]
    fn the_futures_on_the_way_in_stay_small() {
        let sizes = [
            ("apply_now_unboxed", of_envelope(WayIn::apply_now_unboxed), APPLY_NOW_UNBOXED),
            ("beside_unboxed", of_beside(WayIn::beside_unboxed), BESIDE_UNBOXED),
            ("finish_approved_unboxed", of_finish(WayIn::finish_approved_unboxed), FINISH_APPROVED_UNBOXED),
            ("apply", of_envelope(WayIn::apply), APPLY),
            ("keep_pasted", of_envelope(WayIn::keep_pasted), KEEP_PASTED),
            ("pill_router_keyed", of_envelope(WayIn::pill_router_keyed), PILL_ROUTER_KEYED),
            ("dictation", of_envelope(WayIn::dictation), DICTATION),
            ("tts", of_envelope(WayIn::tts), TTS),
            ("send", of_named(WayIn::send), SEND),
            ("send_now", of_named(WayIn::send_now), SEND_NOW),
        ];
        for (name, size, most) in sizes {
            eprintln!("{name}: {size} bytes, at most {most}");
        }
        let over: Vec<String> = sizes.iter().filter(|(_, size, most)| size > most).map(|(name, size, most)| format!("`{name}` is {size} bytes, over {most}")).collect();
        assert!(over.is_empty(), "{}", over.join("; "));
    }

    // Each beside what rustc 1.100.1 made of it, unoptimised, when last set.
    const APPLY_NOW_UNBOXED: usize = 3 * 1024; // 2456
    const BESIDE_UNBOXED: usize = 3 * 1024; // 2672
    const FINISH_APPROVED_UNBOXED: usize = 1536; // 1392
    const APPLY: usize = 1536; // 1112
    const KEEP_PASTED: usize = 6 * 1024; // 5672
    const PILL_ROUTER_KEYED: usize = 3 * 1024; // 2320
    const DICTATION: usize = 3 * 1024; // 2336
    const TTS: usize = 3 * 1024; // 2896
    const SEND: usize = 3 * 1024; // 2576
    const SEND_NOW: usize = 3 * 1024; // 2416
}

/// A HEIC no converter here makes a preview of, uploaded while the hub's
/// FFmpeg is not in place.
#[cfg(all(test, unix))]
mod heic_uploads {
    use super::*;
    use crate::dictation::tests::HeicFfmpeg;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    /// The upload is answered while the FFmpeg is still being fetched, and
    /// so is the next one; each preview is made once it is in place, and a
    /// message that names the file then carries it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_upload_never_waits_on_the_ffmpeg_its_preview_needs() {
        let dir = std::env::temp_dir().join(format!("pill-hub-heic-upload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let ffmpeg = HeicFfmpeg::new("upload", true).await;
        let fetching = ffmpeg.gate.acquire_many(HeicFfmpeg::GATE).await.unwrap();
        hub.way.places.dictation.pin_ffmpeg(vec![ffmpeg.pin.clone()]);
        let uploads = hub.way.stores.get().unwrap().uploads.clone();

        let mut kept = Vec::new();
        for n in 0..2 {
            let args = json!({ "name": format!("IMG_{n}.heic"), "data": crate::pictures::base64_encode(&ffmpeg.heic) });
            let command: Command = serde_json::from_value(json!({ "name": "attachment.upload", "args": args })).unwrap();
            let sent = hub.way.apply(Envelope::new(format!("upload-{n}"), me.clone(), command));
            // Well within what an install is waited on by those who do wait.
            tokio::time::timeout(Duration::from_secs(10), sent).await.expect("answered while FFmpeg is fetched").unwrap();
            let named = format!("IMG_{n}.heic");
            let mut found = std::fs::read_dir(uploads.join(".index")).unwrap().flatten().filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                crate::attachments::recall(&uploads, &name.strip_suffix(".json")?.parse().ok()?)
            });
            kept.push(found.find(|meta| meta.name == named).expect("kept"));
        }
        assert!(kept.iter().all(|meta| meta.derivatives.is_empty()), "none made yet");

        drop(fetching);
        let ids: Vec<_> = kept.iter().map(|meta| meta.id.clone()).collect();
        let sent = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let now = crate::attachments::kept_for(&uploads, &ids, &crate::attachments::Sender::Owner).unwrap();
                if now.iter().all(|meta| !meta.derivatives.is_empty()) {
                    return now;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("made in the background");
        assert!(sent.iter().all(|meta| meta.derivatives[0].purpose == pill_proto::wire::PREVIEW_VARIANT));
        assert_eq!((ffmpeg.asked.load(Ordering::SeqCst), ffmpeg.ran()), (1, 2), "fetched once, each made once");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod staged_sweeps {
    //! An ask answered, withdrawn, taken back or rewritten sweeps the
    //! secrets staged for asks ([`crate::integrations::drop_ended_staged_secrets`],
    //! [`sweep_key_staging_in`], each of which reads every ask) only when
    //! that ask stages one ([`Staged`]): any other reads no other ask, so it
    //! never waits on a whole-table read. A thread archived sweeps a
    //! profile's staged secrets off the command's lane.
    use super::*;

    fn ask_of(parts: Value) -> pill_proto::Ask {
        serde_json::from_value(json!({
            "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FA1",
            "title": "Set it up?",
            "state": "open",
            "parts": parts,
            "raised": { "by": { "kind": "hub" }, "at": 1 },
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap_or_else(|err| panic!("an ask: {err}"))
    }

    fn setting(name: &str, args: Value) -> Value {
        json!({ "kind": "change", "of": { "kind": "setting", "command": { "name": name, "args": args } } })
    }

    /// What an ask stages is read from its `secret` parts' names alone: a
    /// profile's staged secret, or a staged provider key whether or not its
    /// `api_provider.add` change still names it. A secret of any other
    /// name, or none, stages nothing.
    #[test]
    fn what_an_ask_stages_is_read_from_its_parts() {
        let plain = ask_of(json!([{ "id": "p1", "spec": { "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." } }]));
        assert_eq!(Staged::of(&plain), Staged::default());
        assert!(!Staged::of(&plain).any());

        let setup_name = format!("{}aws:work:secret_access_key:1", pill_proto::INTEGRATION_SETUP_SECRET_PREFIX);
        let setup = ask_of(json!([
            { "id": "p1", "spec": { "kind": "secret", "name": setup_name, "what": "The key" } },
            { "id": "p2", "spec": setting("integration.profile_secret_set", json!({ "integration_id": "aws", "profile_id": "work", "field": "secret_access_key", "secret_ref": setup_name })) },
        ]));
        assert_eq!(Staged::of(&setup), Staged { setup: true, key: false });

        let key_name = format!("{}Team", pill_proto::api::KEY_STAGING_PREFIX);
        let add = json!({ "name": "Team", "preset": "custom", "base_url": "https://example.test/v1", "wire": "openai_compatible", "models": { "m-1": "" }, "secret_ref": key_name });
        let key = ask_of(json!([
            { "id": "p1", "spec": { "kind": "secret", "name": key_name, "what": "The key" } },
            { "id": "p2", "spec": setting("api_provider.add", add) },
        ]));
        assert_eq!(Staged::of(&key), Staged { setup: false, key: true });
        // A staged key's name its change no longer names (an ask
        // rewritten) is still swept for: the key may be done with.
        let unnamed = ask_of(json!([{ "id": "p1", "spec": { "kind": "secret", "name": key_name, "what": "The key" } }]));
        assert_eq!(Staged::of(&unnamed), Staged { setup: false, key: true });
        // A secret of any other name stages nothing.
        let other = ask_of(json!([{ "id": "p1", "spec": { "kind": "secret", "name": "team-key", "what": "The key" } }]));
        assert_eq!(Staged::of(&other), Staged::default());

        let both = [&plain, &setup, &key].into_iter().map(Staged::of).fold(Staged::default(), Staged::or);
        assert_eq!(both, Staged { setup: true, key: true });
        assert!(both.any());
    }

    /// An ask withdrawn as a side effect of a command that did not name it
    /// is told apart from the one an `ask.withdraw` names; any other event,
    /// or none, is not one.
    #[test]
    fn an_ask_withdrawn_as_a_side_effect_is_told_apart() {
        let event = |kind: pill_proto::EventKind, id: &str| pill_proto::Event {
            seq: 1,
            rev: pill_proto::Revision(1),
            at: 1,
            actor: Actor::Hub,
            cause: pill_proto::Cause::Tick,
            kind,
            row: RowRef::new(RowKind::Ask, id),
            detail: Value::Null,
        };
        let applied = |events: Vec<pill_proto::Event>| Applied { revision: pill_proto::Revision(1), events, output: pill_proto::Output::Done, replayed: false };
        let (named, other) = ("ask_01ARZ3NDEKTSV4RRFFQ69G5FA1", "ask_01ARZ3NDEKTSV4RRFFQ69G5FA2");
        let withdraw = Command::AskWithdraw(pill_proto::command::AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: named.parse().unwrap(), note: String::new() });
        let archive = Command::ThreadArchive(pill_proto::command::OnThread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap() });
        assert!(!withdrew_another_ask(&withdraw, &applied(vec![event(pill_proto::EventKind::AskWithdrawn, named)])), "the ask it names");
        assert!(withdrew_another_ask(&withdraw, &applied(vec![event(pill_proto::EventKind::AskWithdrawn, named), event(pill_proto::EventKind::AskWithdrawn, other)])));
        assert!(withdrew_another_ask(&archive, &applied(vec![event(pill_proto::EventKind::AskWithdrawn, named)])));
        assert!(!withdrew_another_ask(&archive, &applied(vec![event(pill_proto::EventKind::AskAnswered, other)])));
        assert!(!withdrew_another_ask(&archive, &applied(Vec::new())));
    }

    /// VP-1 P1-1: a name a locked item has is taken, though the item does
    /// not open; and none is written over, nor let go, under one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_locked_items_name_is_never_taken_for_a_pasted_key() {
        let dir = std::env::temp_dir().join(format!("pill-way-in-locked-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let names = ["sandbox:lab", "mcp/srv/token"];
        for name in names {
            hub.keys.put_secret(name, "the owner's own", 1).unwrap();
        }
        let (lock, ..) = crate::keys::vault_lock::LockRow::make("a vault password", 1).unwrap();
        hub.keys.vault_lock_enable(&lock, &Default::default(), crate::vault_unlock::TypedIn::App).unwrap();
        let sealed = |name: &str| (hub.keys.vault_sealed(name), hub.keys.secret_names().into_iter().find(|(kept, _)| kept == name));
        for name in names {
            let before = sealed(name);
            assert!(before.0, "the premise: {name} is locked");
            assert_eq!(hub.way.fresh_name(name, &Default::default()), format!("{name}-2"));
            let mut kept = Vec::new();
            assert!(matches!(hub.way.keep_one(name, "pasted", &mut kept, &mut None).await, Err(Rejected::Invalid { .. })), "{name}");
            assert!(kept.is_empty(), "nothing for a refusal to put back or let go");
            assert_eq!(sealed(name), before, "{name}");
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// SEC-7A Review 2 and #84908 P2-3: an answer lets go of the vault's key
    /// once the record took it, though a yes of the same ask is still being
    /// finished (a machine may take half a minute to), so neither a change of
    /// the Vault password nor a hub's move waits for that, whatever it wrote
    /// over. Its secret is the answer's from then on: it stands though that
    /// yes fails.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_the_record_took_lets_the_vaults_key_go_and_keeps_its_secret() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Kept {
            Nothing,
            Open,
            Locked,
            /// Under a name of the member's own, which nothing sweeps.
            Own,
        }
        for kept in [Kept::Nothing, Kept::Open, Kept::Locked, Kept::Own] {
            let dir = std::env::temp_dir().join(format!("pill-way-in-rekey-{kept:?}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
            let member = Actor::Member { member: owner };
            let ids = std::sync::atomic::AtomicU32::new(0);
            let record = |actor: &Actor, name: &str, args: Value| {
                let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
                let envelope = Envelope::new(format!("rekey-{}", ids.fetch_add(1, std::sync::atomic::Ordering::Relaxed)), actor.clone(), command);
                let (record, name) = (hub.record.clone(), name.to_owned());
                async move { record.apply(envelope).await.unwrap_or_else(|refused| panic!("{name}: {refused:?}")).output }
            };
            let made = |output: pill_proto::Output| match output {
                pill_proto::Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            };
            // Straight into the record: no machine is here to run any of it.
            record(&member, "integration.connect", json!({ "integration_id": "aws" })).await;
            let profile = made(record(&member, "integration.profile_add", json!({ "integration_id": "aws", "name": "Work", "account_label": "ops" })).await);
            let thread = made(record(&member, "thread.create", json!({ "title": "Set up AWS" })).await);
            let worker = Actor::Thread { thread: thread.parse().unwrap() };
            let raised = record(&worker, "integration.profile_secret_set", json!({ "integration_id": "aws", "profile_id": profile, "field": "secret_access_key" })).await;
            let pill_proto::Output::Raised { ask } = raised else { panic!("{raised:?}") };
            let (secret, mut name) = ask.parts.iter().find_map(|part| match &part.spec {
                pill_proto::PartSpec::Secret { name, .. } => Some((part.id.clone(), name.clone())),
                _ => None,
            }).expect("a secret part");
            if kept == Kept::Own {
                // No setting's ask asks for such a name: written so by hand.
                name = "team-key".to_owned();
                let at = ask.parts.iter().position(|part| part.id == secret).unwrap();
                let db = rusqlite::Connection::open(hub.config.record_path()).unwrap();
                db.busy_timeout(Duration::from_secs(10)).unwrap();
                assert_eq!(db.execute("UPDATE r_ask SET body = json_set(body, ?1, ?2) WHERE id = ?3", rusqlite::params![format!("$.parts[{at}].spec.name"), name, ask.id.as_str()]).unwrap(), 1);
            }
            let change = ask.parts.iter().find(|part| part.id != secret).expect("the change").id.clone();
            record(&member, "ask.answer", json!({ "ask": ask.id, "part": change, "value": { "kind": "yes" } })).await;
            if kept != Kept::Nothing {
                hub.keys.put_secret(&name, "kept-before", 1).unwrap();
            }
            if kept == Kept::Locked {
                // No password locks a name staged for a setup, the one kind
                // an ask with a yes to finish asks for: marked so by hand.
                let db = rusqlite::Connection::open(hub.config.keys_path()).unwrap();
                db.busy_timeout(Duration::from_secs(10)).unwrap();
                assert_eq!(db.execute("UPDATE secret SET vault_sealed = 1 WHERE name = ?1", [&name]).unwrap(), 1);
            }
            assert_eq!(hub.keys.vault_sealed(&name), kept == Kept::Locked, "the premise: {kept:?}");

            // The yes is as slow to finish as a machine may be.
            let finishing = hub.way.lock(&hub.way.finishing).entry(format!("{}:{change}", ask.id)).or_default().clone();
            let slow = finishing.lock().await;
            let (way, by) = (hub.way.clone(), member.clone());
            let args = json!({ "ask": ask.id, "part": secret, "value": { "kind": "given", "secret": "pasted-now-0123456789", "replace": true } });
            let asked = tokio::spawn(async move { way.send(by, None, "ask.answer", args, vec![]).await });
            let mut taken = false;
            for _ in 0..1000 {
                let (id, part) = (ask.id.clone(), secret.clone());
                let now = hub.record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.unwrap().unwrap();
                taken = now.part(&part).is_some_and(|part| part.answer.is_some());
                if taken || asked.is_finished() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(taken, "the record took the answer: {kept:?}");
            drop(tokio::time::timeout(Duration::from_secs(10), hub.keys.vault_rekey.write()).await.unwrap_or_else(|_| panic!("held through what follows: {kept:?}")));
            assert!(!asked.is_finished(), "the premise: its yes is still being finished: {kept:?}");
            drop(slow);
            let finished = tokio::time::timeout(Duration::from_secs(60), asked).await.expect("finished").unwrap();
            if kept == Kept::Own {
                assert!(finished.is_err(), "the premise: its yes could not be done: {finished:?}");
                assert_eq!(hub.keys.secret(&name).expect("kept").0, "pasted-now-0123456789", "the record says it was given");
            }
            hub.stop().await;
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Step 5 P2-1: a secret pasted for one ask, a batch answering another
    /// part of it and an ask that removes a Git account, and a change of the
    /// Vault password or a hub's move queued behind them. Each answer takes
    /// its asks first and the vault after (`hold_asks`), so whoever has the
    /// ask is never kept from the vault by one that waits for the ask.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_pasted_secret_a_batch_and_a_move_never_wait_for_each_other() {
        const WITHIN: Duration = Duration::from_secs(30);
        for moving in [false, true] {
            let dir = std::env::temp_dir().join(format!("pill-way-in-three-ways-{moving}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
            let member = Actor::Member { member: owner };
            let send = |name: &'static str, args: Value| {
                let (way, by) = (hub.way.clone(), member.clone());
                tokio::spawn(async move { way.send(by, None, name, args, vec![]).await })
            };
            let raised = |output: pill_proto::Output| match output {
                pill_proto::Output::Raised { ask } => ask,
                other => panic!("{other:?}"),
            };

            let pasted_in = raised(send("ask.raise", json!({ "title": "A key", "parts": [
                { "id": "key", "kind": "secret", "name": "team-key", "what": "The API key", "secret_kind": "api_key" },
                { "id": "note", "kind": "text", "question": "What is it for?" },
            ] })).await.unwrap().expect("raised").output);
            // Later, so its id sorts after: a batch takes the first ask, then
            // waits for this one.
            clock.advance(1_000);
            send("git_account.add", json!({ "forge": "github", "login": "Ana", "sign_in": { "kind": "app", "how": "token" }, "token": "ghp_pasted0123456789" })).await.unwrap().expect("added");
            let account = hub.record.read(|store| store.all::<pill_proto::GitAccount>()).await.unwrap().remove(0);
            let pill_proto::GitSignIn::App { secret_ref: signs_in, .. } = account.sign_in else { panic!("{account:?}") };
            assert!(hub.keys.hub_owns(&signs_in), "the premise: {signs_in} goes with its account");
            let straight = |id: &str, actor: &Actor, name: &str, args: Value| {
                let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
                let (record, envelope) = (hub.record.clone(), Envelope::new(id.to_owned(), actor.clone(), command));
                async move { record.apply(envelope).await.expect("taken").output }
            };
            let pill_proto::Output::Created { row } = straight("three-thread", &member, "thread.create", json!({ "title": "Tidy up" })).await else { panic!("no thread") };
            let worker = Actor::Thread { thread: row.id.parse().unwrap() };
            let removes = raised(straight("three-remove", &worker, "git_account.remove", json!({ "git_account": account.id })).await);
            assert!(asks_drop_secrets(&removes) && pasted_in.id.as_str() < removes.id.as_str(), "the premise: {removes:?}");

            let paste = || send("ask.answer", json!({ "ask": pasted_in.id, "part": "key", "value": { "kind": "given", "secret": "pasted-now-0123456789" } }));
            let batch = || {
                send("ask.answer_many", json!({ "answers": [
                    { "ask": pasted_in.id, "part": "note", "value": { "kind": "text", "text": "The release job" } },
                    { "ask": removes.id, "part": removes.parts[0].id, "value": { "kind": "yes" } },
                ] }))
            };
            // How many hold the first ask or wait for it, and whether it is held.
            let of_first = || {
                let answering = hub.way.lock(&hub.way.answering);
                answering.get(pasted_in.id.as_str()).map_or((0, false), |one| (one.strong_count(), one.upgrade().is_some_and(|one| one.try_lock().is_err())))
            };
            let until = |what: &'static str, so: &dyn Fn() -> bool| {
                let end = std::time::Instant::now() + WITHIN;
                while !so() {
                    assert!(std::time::Instant::now() < end, "the premise: {what}");
                    std::thread::sleep(Duration::from_millis(5));
                }
            };

            // The batch has the first ask, and is kept from the vault by the
            // second, held here.
            let second = hub.way.hold_asks(&serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": removes.id, "part": removes.parts[0].id, "value": { "kind": "yes" } } })).unwrap()).await;
            let batched = batch();
            until("the batch holds the first ask", &|| of_first() == (1, true));
            // The secret is on its way in, waiting for the first ask.
            let pasted = paste();
            until("the paste waits for the first ask", &|| of_first() == (2, true));
            // The vault is asked for whole: had at once, or queued ahead of
            // the batch by one that holds it.
            let (record, keys) = (hub.record.clone(), hub.keys.clone());
            let whole = tokio::spawn(async move {
                if moving {
                    record.freeze(true).await;
                    keys.closed_for_copy().await;
                } else {
                    drop(keys.vault_rekey.write().await);
                }
            });
            until("the vault is asked for whole", &|| whole.is_finished() || hub.keys.vault_rekey.try_read().is_err());
            drop(second);

            let ended = tokio::time::timeout(WITHIN, async { (whole.await.unwrap(), batched.await.unwrap(), pasted.await.unwrap()) }).await;
            let ((), batched, pasted) = ended.unwrap_or_else(|_| panic!("each waits for another (moving: {moving})"));
            if moving {
                // Neither is half done in the copy; both are taken once it is called off.
                for refused in [batched.unwrap_err(), pasted.unwrap_err()] {
                    assert!(crate::record::is_frozen_out(&refused), "{refused:?}");
                }
                assert!(hub.keys.secret("team-key").is_none() && hub.keys.secret(&signs_in).is_some());
                hub.keys.opened_after_copy();
                hub.record.freeze(false).await;
                batch().await.unwrap().expect("answered");
                paste().await.unwrap().expect("kept");
            } else {
                batched.expect("answered");
                pasted.expect("kept");
            }
            assert_eq!(hub.keys.secret("team-key").expect("kept").0, "pasted-now-0123456789");
            assert!(hub.keys.secret(&signs_in).is_none(), "it went with its account");
            hub.stop().await;
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A secret staged for a yes goes as the yes is done or refused, but never
    /// for one a move overtook: the hub left standing finishes that one, and
    /// is given the secret in the copy.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_yes_a_move_overtakes_keeps_the_secret_staged_for_it() {
        const STAGED: &str = "integration-setup:ask_01JD0000000000000000000001:key";
        let dir = std::env::temp_dir().join(format!("pill-way-in-staged-moving-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        hub.keys.put_hub_secret(STAGED, "a staged one", 1).unwrap();
        let ask: pill_proto::AskId = "ask_01JD0000000000000000000001".parse().unwrap();
        let after = |refused: Rejected| {
            let after = AfterYes { id: "a-yes".into(), again: None, staged: Some(STAGED.into()), job: false, spent: false, name: "integration.profile_secret_set", alone: false };
            hub.way.after_finishing(&ask, "p", true, after, Err(refused))
        };
        // Overtaken, and the copy called off by now.
        after(crate::record::frozen_out()).await.unwrap_err();
        assert!(hub.keys.secret(STAGED).is_some(), "it is tried again");
        // Refused for good, as the hub is copied.
        hub.record.freeze(true).await;
        after(Rejected::invalid("no such profile")).await.unwrap_err();
        assert!(hub.keys.secret(STAGED).is_some(), "the yes is not marked used either");
        hub.record.freeze(false).await;
        after(Rejected::invalid("no such profile")).await.unwrap_err();
        assert!(hub.keys.secret(STAGED).is_none());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An ask that stages nothing, answered or withdrawn, sweeps nothing:
    /// a secret staged for no ask at all (one only a sweep would let go) is
    /// still kept after both. Its thread archived, both a profile's and a
    /// provider key are let go, off the command's lane.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_ask_that_stages_nothing_sweeps_nothing() {
        let dir = std::env::temp_dir().join(format!("pill-way-in-staged-sweeps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let member = Actor::Member { member: owner };
        let command = |name: &str, args: Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}")) };
        let made = std::sync::atomic::AtomicU32::new(0);
        let apply = |actor: Actor, command: Command| {
            let id = format!("staged-{}", made.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let way = hub.way.clone();
            async move { way.apply(Envelope::new(id, actor, command)).await }
        };
        // The thread and its asks straight into the record: no harness or
        // account runs here, and nothing of them is the way in's to do.
        let created = hub.record.apply(Envelope::new("staged-thread", member.clone(), command("thread.create", json!({ "title": "Setting up" })))).await.expect("a thread");
        let pill_proto::Output::Created { row } = created.output else { panic!("{:?}", created.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let worker = Actor::Thread { thread: thread.clone() };
        for (n, title) in ["Ship the release notes?", "Ship the changelog?"].into_iter().enumerate() {
            let raise = json!({
                "thread": thread,
                "title": title,
                "context": "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.",
                "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
            });
            hub.record.apply(Envelope::new(format!("staged-raise-{n}"), worker.clone(), command("ask.raise", raise))).await.expect("raised");
        }
        let asks = hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap();
        assert_eq!(asks.len(), 2, "{asks:?}");
        assert!(asks.iter().all(|ask| !Staged::of(ask).any()));

        // Staged for no ask: only a sweep lets either go.
        let setup = format!("{}orphan", pill_proto::INTEGRATION_SETUP_SECRET_PREFIX);
        let key = format!("{}orphan", pill_proto::api::KEY_STAGING_PREFIX);
        hub.keys.put_secret(&setup, "setup-value", 1_900_000_000_000).unwrap();
        hub.keys.put_secret(&key, "key-value", 1_900_000_000_000).unwrap();
        assert_eq!(Staged::kept(&hub.keys), Staged { setup: true, key: true });

        let (answered, withdrawn) = (asks[0].clone(), asks[1].clone());
        let yes = json!({ "ask": answered.id, "part": answered.parts[0].id, "value": { "kind": "yes" } });
        apply(member.clone(), command("ask.answer", yes)).await.expect("answered");
        assert!(hub.keys.secret(&setup).is_some() && hub.keys.secret(&key).is_some(), "an answer to an ask staging nothing swept: {:?}", hub.keys.secret_names());
        apply(worker.clone(), command("ask.withdraw", json!({ "ask": withdrawn.id }))).await.expect("withdrawn");
        assert!(hub.keys.secret(&setup).is_some() && hub.keys.secret(&key).is_some(), "a withdrawal of an ask staging nothing swept: {:?}", hub.keys.secret_names());

        // The thread archived: the profile's staged secret and the provider
        // key are let go, off the command's lane.
        apply(member.clone(), command("thread.archive", json!({ "thread": thread }))).await.expect("archived");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while hub.keys.secret(&setup).is_some() {
            assert!(std::time::Instant::now() < until, "the archive never swept: {:?}", hub.keys.secret_names());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        while hub.keys.secret(&key).is_some() {
            assert!(std::time::Instant::now() < until, "the archive never swept the provider key: {:?}", hub.keys.secret_names());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(Staged::kept(&hub.keys), Staged::default());

        // A burst of sweeps asked for at once is one sweep and at most one
        // more: it ends, lets go of what is staged for no ask, and is not
        // left running.
        hub.keys.put_secret(&setup, "setup-value", 1_900_000_000_000).unwrap();
        hub.keys.put_secret(&key, "key-value", 1_900_000_000_000).unwrap();
        for _ in 0..32 {
            hub.way.sweep_staged_later();
        }
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while Staged::kept(&hub.keys).any() || hub.way.staged_sweep.running.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(std::time::Instant::now() < until, "the burst never ended: {:?}", hub.keys.secret_names());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod ask_media {
    use super::*;
    use crate::files::FileError;
    use serde_json::json;

    fn raise(args: Value) -> Command {
        Command::AskRaise(serde_json::from_value(args).unwrap())
    }

    /// A thread in a cloud sandbox: any file not read refuses the ask. On a
    /// machine: one too large to keep, or a machine away, leaves the path; a
    /// file not there (or outside what the thread may read) refuses it.
    /// Told apart by what `files` says, never by matching its words here.
    #[test]
    fn what_could_not_be_read_refuses_the_ask_or_leaves_its_path() {
        let gone = FileError::Machine("/workspace/a.png: No such file or directory (os error 2)".into());
        let large = FileError::Said("the file is 40 MiB, over the 25 MiB it may be".into());
        let grew = FileError::Said("the file grew past the 25 MiB it may be while it was read".into());
        let empty = FileError::Said("the file is empty".into());
        let climbs = FileError::Said("a path may not climb out with `..`".into());
        let sandbox = FileError::Machine(crate::files::SANDBOX_AWAY.into());
        assert!(sandbox.sandbox_away() && large.too_large() && grew.too_large() && !empty.too_large() && !gone.machine_away());
        for why in [&gone, &large, &grew, &empty, &climbs, &sandbox] {
            assert_eq!(when_unread(true, why), Unread::Refused, "{why}");
        }
        assert_eq!(when_unread(false, &sandbox), Unread::Refused, "a sandbox away: its files went with it");
        let away = ["the studio is away", crate::files::MACHINE_WENT_AWAY, crate::files::MACHINE_DID_NOT_ANSWER, crate::files::NO_MACHINE_CONNECTED, "more than one machine is connected: say which place", "several machines are connected: choose the one to read on"];
        for why in away {
            let why = FileError::Machine(why.into());
            assert!(why.machine_away(), "{why}");
            assert_eq!(when_unread(true, &why), Unread::Refused, "sandboxed: {why}");
            assert_eq!(when_unread(false, &why), Unread::Left, "{why}");
        }
        assert!(!FileError::Said(crate::files::NO_MACHINE_CONNECTED.into()).machine_away(), "only a machine's word");
        assert_eq!(when_unread(false, &large), Unread::Left);
        assert_eq!(when_unread(false, &grew), Unread::Left);
        for why in [&gone, &empty, &climbs] {
            assert_eq!(when_unread(false, why), Unread::Refused, "{why}");
        }
        let said = ask_file_unread(" /workspace/a.png ", true, false, &gone);
        assert!(said.starts_with("/workspace/a.png could not be read") && said.contains("cloud sandbox") && said.contains("os error 2"), "{said}");
        assert!(!ask_file_unread("a.png", false, false, &gone).contains("sandbox"));
        // A contact's conversation is never told what the machine said.
        let theirs = ask_file_unread("a.png", false, true, &gone);
        assert!(!theirs.contains("/workspace") && theirs.contains("not in this conversation's folder"), "{theirs}");
        // Its machine or sandbox away: told the source is offline, never
        // which machine, nor that the file is outside its folder.
        for why in ["the studio is away", crate::files::MACHINE_WENT_AWAY, crate::files::NO_MACHINE_CONNECTED, crate::files::SANDBOX_AWAY] {
            let why = FileError::Machine(why.into());
            for sandboxed in [false, true] {
                let theirs = ask_file_unread("shots/a.png", sandboxed, true, &why);
                assert!(theirs.starts_with("shots/a.png could not be read") && theirs.contains("(the source is offline)"), "{theirs}");
                assert!(!theirs.contains("studio") && !theirs.contains("not in this conversation's folder") && !theirs.contains("machine") && !theirs.contains(" is away"), "{theirs}");
            }
            // The member's own threads are told what was said, as before.
            assert!(ask_file_unread("a.png", false, false, &why).contains(&why.to_string()));
        }
        // What the hub says itself (empty, too large, climbing out) names
        // no path of the machine's: said as it is.
        let climbs = FileError::Said("a path may not climb out with `..`".into());
        assert!(ask_file_unread("../a.png", false, true, &climbs).contains("a path may not climb out"));
    }

    /// Every path an ask names, each once, with the type it said of it.
    #[test]
    fn every_path_an_ask_names_is_wanted_once() {
        let mut command = raise(json!({
            "title": "Pick the hero",
            "blocks": [
                { "kind": "media", "src": "shots/hero.png" },
                { "kind": "gallery", "items": [{ "src": "shots/hero.png" }, { "src": format!("sha256:{}", "ab".repeat(32)) }, { "src": "clips/walk", "mime": "video/mp4" }] },
                { "kind": "compare", "items": [
                    { "label": "A", "block": { "kind": "media", "src": "/workspace/a.svg" } },
                    { "label": "B", "block": { "kind": "html_view", "path": "mock/b.html" } },
                ] },
            ],
            "parts": [{ "kind": "choice", "question": "Which?", "options": [{ "id": "a", "label": "A", "consequence": "Ships.", "blocks": [{ "kind": "media", "src": "/workspace/a.svg" }] }] }],
            "attachments": [{ "kind": "picture", "at": "shots/hero.png" }, { "kind": "file", "at": "out/report", "media_type": "application/pdf" }, { "kind": "file", "at": "file:///etc/hosts" }],
        }));
        let file = |path: &str, page: bool| AskFile { path: path.into(), page };
        assert_eq!(
            ask_files_wanted(&mut command),
            vec![
                (file("shots/hero.png", false), None),
                (file("clips/walk", false), Some("video/mp4".into())),
                (file("/workspace/a.svg", false), None),
                (file("mock/b.html", true), None),
                (file("out/report", false), Some("application/pdf".into())),
            ]
        );
        assert!(ask_files_wanted(&mut Command::AskWithdraw(serde_json::from_value(json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV" })).unwrap())).is_empty());
    }

    /// Checked as the record checks it, before anything is read: too many
    /// pictures, or an attachment that says nothing, is refused here.
    #[test]
    fn an_ask_is_checked_before_its_files_are_read() {
        let many: Vec<Value> = (0..13).map(|n| json!({ "src": format!("shots/{n}.png") })).collect();
        let gallery = raise(json!({ "title": "Too many", "blocks": [{ "kind": "gallery", "items": many }], "parts": [] }));
        assert!(check_ask_files(&gallery).unwrap_err().contains("a gallery holds 1 to 12 items"));
        let empty = raise(json!({ "title": "Nothing", "attachments": [{ "kind": "picture", "at": " " }], "parts": [] }));
        assert!(check_ask_files(&empty).is_err());
        let fine = raise(json!({ "title": "Fine", "blocks": [{ "kind": "media", "src": "shots/1.png" }], "parts": [] }));
        check_ask_files(&fine).unwrap();
        let update = Command::AskUpdate(serde_json::from_value(json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "reason": "More", "blocks": [{ "kind": "media", "src": "https://example.com/a.png" }] })).unwrap());
        assert!(check_ask_files(&update).unwrap_err().contains("never a web address"));
    }

    /// The project an ask on no thread and no item is raised in
    /// (`AskRaise::project`) is the hub's alone: on the way in it is
    /// dropped from a thread, a member and a View alike, before the record
    /// ever reads it, and kept from the hub itself (F3 post-merge M1,
    /// `waves/reviews #44305`). So is `kept_media`, from everyone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_asks_project_is_dropped_from_every_caller_but_the_hub() {
        let dir = std::env::temp_dir().join(format!("pill-hub-ask-project-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let mut ids = pill_proto::IdGen::new();
        let project: pill_proto::ProjectId = ids.id(1);
        let member: pill_proto::MemberId = ids.id(2);
        let thread: pill_proto::ThreadId = ids.id(3);
        let page: pill_proto::SidebarPageId = ids.id(4);
        let asked = || {
            raise(json!({
                "title": "Confirm a write change from Books",
                "to": member,
                "parts": [],
                "project": project,
                "kept_media": [{ "path": "shots/hero.png", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FAV" }],
            }))
        };
        let parts = |command: &Command| match command {
            Command::AskRaise(raise) => (raise.project.clone(), raise.kept_media.len()),
            other => panic!("not a raise: {other:?}"),
        };
        let callers = [
            ("a thread", Actor::Thread { thread: thread.clone() }, None),
            ("the member", Actor::Member { member: member.clone() }, None),
            ("a View", Actor::Page { page: page.clone(), member: member.clone() }, None),
            ("the hub", Actor::Hub, Some(project.clone())),
        ];
        for (who, actor, kept) in callers {
            let mut command = asked();
            let before = parts(&command);
            assert_eq!(before.0.as_ref(), Some(&project), "{who}: sent with its project");
            hub.way.keep_ask_media(&format!("ask-project-{who}"), &actor, &mut command).await.unwrap_or_else(|why| panic!("{who}: {why:?}"));
            assert_eq!(parts(&command), (kept, 0), "{who}: its project as the hub alone keeps it, and no kept media");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every kept file an ask shows is held as one it names, wherever it
    /// shows it (a block, a gallery, a comparison, a small page, a part's and
    /// an option's blocks, what it brings, by its bare id too), beside its
    /// drafts'; never one its words name, nor a path.
    #[test]
    fn the_kept_files_an_ask_shows_are_named() {
        let ids: Vec<pill_proto::AttachmentId> = (0..9).map(|n| format!("att_0{n}{}", "0".repeat(24)).parse().unwrap()).collect();
        let at = |n: usize| format!("pill-att://{}", ids[n]);
        let media = |n: usize| json!({ "kind": "media", "src": at(n) });
        let blocks = json!([
            media(0),
            { "kind": "gallery", "items": [{ "src": at(1) }, { "src": "shots/a.png" }] },
            { "kind": "compare", "items": [{ "label": "A", "block": media(2) }, { "label": "B", "block": media(0) }] },
            { "kind": "html_view", "path": at(7), "title": "The page" },
        ]);
        let parts = json!([{ "id": "pick", "kind": "choice", "question": format!("Is {} it?", at(8)), "options": [{ "id": "a", "label": "A", "blocks": [media(3)] }, { "id": "b", "label": "B" }] }]);
        let raised = raise(json!({ "title": "T", "blocks": blocks, "parts": parts, "attachments": [{ "kind": "file", "at": at(4) }, { "kind": "picture", "at": ids[5] }, { "kind": "file", "at": "out/report.pdf" }] }));
        let named: std::collections::BTreeSet<_> = kept_files_named(&raised).into_iter().collect();
        assert_eq!(named, ids[..6].iter().chain([&ids[7]]).cloned().collect());
        let update = Command::AskUpdate(serde_json::from_value(json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "reason": "More", "blocks": [media(6)] })).unwrap());
        assert_eq!(kept_files_named(&update), [ids[6].clone()]);
    }

    /// What an ask brings by a path the hub never reads to keep with it: a
    /// picture or a file by a `file://` address (its case aside), a link to
    /// one or to a local path. A bare path (read and kept), a kept file, a
    /// web address (a protocol-relative one too) or a page is none. Only an
    /// ask raised brings attachments.
    #[test]
    fn a_path_the_hub_never_keeps_is_found_among_what_an_ask_brings() {
        let brings = |attachments: Value| local_attachment(&raise(json!({ "title": "T", "attachments": attachments, "parts": [] })));
        let uri = |at: &str, picture: bool| Some(LocalAttachment::FileUri { at: at.into(), picture });
        let link = |at: &str| Some(LocalAttachment::Link { at: at.into() });
        assert_eq!(brings(json!([{ "kind": "picture", "at": " file:///workspace/shot.png " }])), uri("file:///workspace/shot.png", true));
        assert_eq!(brings(json!([{ "kind": "file", "at": "FILE:///workspace/report.pdf" }])), uri("FILE:///workspace/report.pdf", false));
        for at in ["file:///workspace/shot.png", "/workspace/shot.png", "~/shots/a.png", "./a.png", "../a.png", "\\\\server\\share\\a.png", "C:\\shots\\a.png", "c:/shots/a.png"] {
            assert_eq!(brings(json!([{ "kind": "link", "at": at, "title": "Shot" }])), link(at), "{at}");
        }
        for none in [
            json!([{ "kind": "picture", "at": "/workspace/shot.png" }, { "kind": "file", "at": "out/report.pdf" }, { "kind": "file", "at": format!("pill-att://att_{}", "0".repeat(26)) }]),
            json!([{ "kind": "link", "at": "https://example.com/pr/1", "title": "PR" }, { "kind": "link", "at": "//example.com/pr/1" }, { "kind": "link", "at": "pill://outcome/out_1" }]),
            json!([]),
        ] {
            assert_eq!(brings(none.clone()), None, "{none}");
        }
        // A name with no scheme is a file's path as the app reads one: in
        // folders or not, by an ending it knows, its case aside.
        for at in ["shots/a.png", "chart.png", "out/report.md", "assets/icon@2x.png", "shots/A.PNG", "README.md", "demo.mp4", "doc.pdf", "photo.heic"] {
            assert_eq!(brings(json!([{ "kind": "link", "at": at }])), link(at), "{at}");
        }
        // Never a version, an address, a bare reference or a web address.
        for at in ["pill.dev", "v1.2.3", "1.2.3", "ops@example.com", "ABC-123", "example.com/pr/1", "https://example.com/pr/1", "https://example.com/a.png", "//example.com/pr/1", "pill://outcome/out_1", "a b.png", ".env", "notes.dev"] {
            assert_eq!(brings(json!([{ "kind": "link", "at": at }])), None, "{at}");
        }
        // The first, in the order brought.
        assert_eq!(brings(json!([{ "kind": "link", "at": "https://example.com" }, { "kind": "link", "at": "/workspace/a.png" }, { "kind": "file", "at": "file:///b" }])), link("/workspace/a.png"));
        let update = Command::AskUpdate(serde_json::from_value(json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "reason": "More" })).unwrap());
        assert_eq!(local_attachment(&update), None);
        // Told how to bring it instead, naming it.
        let said = LocalAttachment::Link { at: "/workspace/shot.png".into() }.refused();
        assert!(said.starts_with("/workspace/shot.png ") && said.contains("kind: \"file\"") && said.contains("kind: \"picture\"") && said.contains("https://"), "{said}");
        assert!(!said.contains("without `file://`"), "{said}");
        let said = LocalAttachment::Link { at: "file:///workspace/shot.png".into() }.refused();
        assert!(said.contains("kind: \"file\"") && said.contains("bare path without `file://`"), "{said}");
        let said = LocalAttachment::FileUri { at: "file:///workspace/shot.png".into(), picture: true }.refused();
        assert!(said.starts_with("file:///workspace/shot.png ") && said.contains("bare path") && said.contains("without `file://`"), "{said}");
        assert!(!said.contains("/workspace/...") && said.contains("this thread's workspace or folder"), "{said}");
        // One line, cut short: what a link brought is never echoed whole.
        let long = format!("/workspace/{}\n\u{1b}[31mred\r{}", "a".repeat(300), "b".repeat(50));
        let said = LocalAttachment::Link { at: long }.refused();
        assert!(!said.chars().any(char::is_control), "{said:?}");
        let echo = said.split(" is a path").next().unwrap();
        assert!(echo.chars().count() == ECHOED_MOST + 1 && echo.ends_with('\u{2026}') && echo.starts_with("/workspace/aaa"), "{echo:?}");
        assert_eq!(echoed("short\tone"), "short one");
    }
}

#[cfg(test)]
mod short_descs {
    use super::*;
    use pill_proto::command::ThreadCreate;
    use pill_proto::registry::MAX_REG_DESC_CHARS;

    fn create(args: serde_json::Value) -> Command {
        Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(args).unwrap())
    }

    /// What [`default_short_desc`] leaves a `thread.create` of `args` with.
    fn filled(args: serde_json::Value) -> Option<String> {
        let mut command = create(args);
        default_short_desc(&mut command);
        let Command::ThreadCreate(create) = command else { unreachable!() };
        create.short_desc
    }

    /// Only `focus_paths` with no words of its own is given its title's:
    /// trimmed, and cut by characters, never bytes.
    #[test]
    fn focus_paths_without_a_short_desc_take_the_titles_words() {
        let paths = json!(["docs/a.md"]);
        assert_eq!(filled(json!({ "title": "  Fix the pick ", "focus_paths": paths })).as_deref(), Some("Fix the pick"));
        for blank in [json!(null), json!(""), json!(" \n\t")] {
            assert_eq!(filled(json!({ "title": "Fix the pick", "short_desc": blank, "focus_paths": paths })).as_deref(), Some("Fix the pick"), "{blank}");
        }
        assert_eq!(filled(json!({ "title": "é".repeat(MAX_REG_DESC_CHARS + 20), "focus_paths": paths })), Some("é".repeat(MAX_REG_DESC_CHARS)));
        // Its own words, no paths, or no title to take them from: as sent.
        assert_eq!(filled(json!({ "title": "Fix the pick", "short_desc": "Its own.", "focus_paths": paths })).as_deref(), Some("Its own."));
        assert_eq!(filled(json!({ "title": "Fix the pick" })), None);
        assert_eq!(filled(json!({ "title": "Fix the pick", "focus_paths": [] })), None);
        assert_eq!(filled(json!({ "title": "Fix the pick", "short_desc": " ", "focus_paths": [] })).as_deref(), Some(" "));
        assert_eq!(filled(json!({ "title": " ", "focus_paths": paths })), None);
    }

    /// Through the hub: the thread is made and registered with its title's
    /// words, one told again is answered as it was, and what the record
    /// refuses is refused still; sent to the record itself, `focus_paths`
    /// with no `short_desc` is refused as it always was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_made_with_focus_paths_alone_is_registered_under_its_title() {
        let dir = std::env::temp_dir().join(format!("pill-hub-short-desc-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let member = Actor::Member { member: crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap() };
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let made = |applied: Applied| match applied.output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = Command::ProjectCreate(serde_json::from_value(json!({ "name": "Launch" })).unwrap());
        let project = made(hub.way.apply_now(Envelope::new("project", member.clone(), project)).await.unwrap());
        let registration = |id: String| {
            let record = hub.record.clone();
            async move { record.read(move |store| store.registration(&id.parse::<ThreadId>().unwrap())).await.unwrap() }
        };
        let paths = json!(["docs/a.md"]);
        let long = "Fix the pick ".repeat(20);
        let cases = [("left-out", json!({ "title": " Fix the pick " }), "Fix the pick".to_owned()), ("null", json!({ "title": "Fix the pick", "short_desc": null }), "Fix the pick".to_owned()), ("blank", json!({ "title": "Fix the pick", "short_desc": "  " }), "Fix the pick".to_owned()), ("long", json!({ "title": long }), long.chars().take(MAX_REG_DESC_CHARS).collect::<String>().trim().to_owned())];
        for (id, mut args, desc) in cases {
            args["project"] = json!(project);
            args["focus_paths"] = paths.clone();
            let first = made(hub.way.apply_now(Envelope::new(id, member.clone(), create(args.clone()))).await.unwrap_or_else(|why| panic!("{id}: {why:?}")));
            let registered = registration(first.clone()).await.unwrap_or_else(|| panic!("{id}: registered"));
            assert_eq!((registered.current_desc, registered.focus_paths), (desc, vec!["docs/a.md".to_owned()]), "{id}");
            let again = hub.way.apply_now(Envelope::new(id, member.clone(), create(args))).await.unwrap();
            assert!(again.replayed, "{id}");
            assert_eq!(made(again), first, "{id}");
        }
        // No paths: nothing is registered for it.
        let bare = made(hub.way.apply_now(Envelope::new("bare", member.clone(), create(json!({ "project": project, "title": "Fix the pick", "focus_paths": [] })))).await.unwrap());
        assert!(registration(bare).await.is_none());
        // Still checked: no title, a path too broad.
        for (id, args) in [("untitled", json!({ "project": project, "title": " ", "focus_paths": paths })), ("broad", json!({ "project": project, "title": "Fix", "focus_paths": ["."] }))] {
            let refused = hub.way.apply_now(Envelope::new(id, member.clone(), create(args))).await.unwrap_err();
            assert!(matches!(refused, Rejected::Invalid { .. }), "{id}: {refused:?}");
        }
        let refused = hub.record.apply(Envelope::new("direct", member.clone(), create(json!({ "project": project, "title": "Fix the pick", "focus_paths": paths })))).await.unwrap_err();
        assert!(refused.to_string().contains("`focus_paths` go with `short_desc`"), "{refused}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent's own `thread.create`, as it starts a worker: registered
    /// under its title's words just as a member's is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_an_agent_makes_with_focus_paths_alone_is_registered_under_its_title() {
        let dir = std::env::temp_dir().join(format!("pill-hub-short-desc-agent-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let member = Actor::Member { member: crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap() };
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let made = |applied: Applied| match applied.output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = Command::ProjectCreate(serde_json::from_value(json!({ "name": "Launch" })).unwrap());
        let project = made(hub.way.apply_now(Envelope::new("project", member.clone(), project)).await.unwrap());
        let parent = made(hub.way.apply_now(Envelope::new("parent", member, create(json!({ "project": project, "title": "Lead" })))).await.unwrap());
        let agent = Actor::Thread { thread: parent.parse().unwrap() };
        let worker = create(json!({ "project": project, "title": " Fix the pick ", "focus_paths": ["docs/a.md"] }));
        let worker: ThreadId = made(hub.way.apply_now(Envelope::new("worker", agent, worker)).await.unwrap()).parse().unwrap();
        let registered = hub.record.read(move |store| store.registration(&worker)).await.unwrap().expect("registered");
        assert_eq!((registered.current_desc.as_str(), registered.focus_paths), ("Fix the pick", vec!["docs/a.md".to_owned()]));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod command_ids {
    use crate::Clock;
    use std::sync::Arc;

    /// The hub's own command ids (`WayIn::command_id`, `WayIn::fresh_ulid`),
    /// shared by the integrations, hosted MCP sign-ins, owner steps and
    /// Sidebar Pages: within one frozen millisecond each is a ULID of its
    /// own, in the order made, of that millisecond, never the clock alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ids_within_one_millisecond_are_fresh_and_ordered() {
        let dir = std::env::temp_dir().join(format!("pill-hub-command-ids-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let before = clock.now();
        let (a, b) = (hub.way.fresh_ulid(), hub.way.fresh_ulid());
        let (c, d) = (hub.way.command_id("what", "key:one"), hub.way.command_id("what", "key:one"));
        assert_eq!(clock.now(), before, "the same millisecond throughout");
        assert!(a < b, "two ULIDs, in the order made: {a} then {b}");
        assert!(c < d, "two command ids, in the order made: {c} then {d}");
        let prefix = "what:key:one:";
        let ulids = [a, b, c.strip_prefix(prefix).unwrap_or_else(|| panic!("{c}")).to_owned(), d.strip_prefix(prefix).unwrap_or_else(|| panic!("{d}")).to_owned()];
        for ulid in &ulids {
            let made = pill_proto::ItemId::parse(&format!("itm_{ulid}")).unwrap_or_else(|err| panic!("a ULID: {ulid}: {err}"));
            assert_eq!(made.made_at(), before, "a ULID of the frozen millisecond: {ulid}");
        }
        assert!(ulids[1] < ulids[2], "one generator for both: {ulids:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Typed ids (`WayIn::fresh_id`: pairing requests) and kept files' ids
    /// (`Stores::fresh_id(now)`, at the `now` its caller gives) come from the
    /// same generator: bracketed in one frozen millisecond by the hub's
    /// ULIDs, in the order made, made at the hub's clock.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn typed_ids_share_the_hubs_generator_and_clock() {
        let dir = std::env::temp_dir().join(format!("pill-hub-typed-ids-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let before = clock.now();
        let a = hub.way.fresh_ulid();
        let pairing: pill_proto::PairingId = hub.way.fresh_id();
        let b = hub.way.fresh_ulid();
        let file = hub.way.stores.get().expect("the hub's stores").fresh_id(clock.now());
        let c = hub.way.fresh_ulid();
        assert_eq!(clock.now(), before, "the same millisecond throughout");
        assert!(a.as_str() < &pairing.as_str()[4..] && &pairing.as_str()[4..] < b.as_str(), "a pairing id between the hub's: {a}, {pairing}, {b}");
        assert!(b.as_str() < &file.as_str()[4..] && &file.as_str()[4..] < c.as_str(), "a kept file's id between the hub's: {b}, {file}, {c}");
        assert_eq!(pairing.made_at(), before, "made at the hub's clock: {pairing}");
        assert_eq!(file.made_at(), before, "made at the hub's clock: {file}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod assistant_finishing {
    //! #35761 residuals: who a part the owner's assistant thread answered
    //! is finished as ([`assistant_finishes_as`]), the one word its answers
    //! carry ([`ASSISTANT_THROUGH`]), and what the member's Inbox notice
    //! says of a refusal that is his alone to read ([`refused_notice`]).
    use super::*;

    const OWNER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5FA2";

    /// An ask of one part, `p1`, changing `name` with `args`, said yes to
    /// by the owner through `through`.
    fn answered(name: &str, args: Value, through: &str) -> pill_proto::Ask {
        serde_json::from_value(json!({
            "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FA1",
            "title": "Set it up?",
            "state": "open",
            "parts": [{
                "id": "p1",
                "spec": { "kind": "change", "of": { "kind": "setting", "command": { "name": name, "args": args } } },
                "answer": { "value": { "kind": "yes" }, "by": OWNER, "at": 1, "through": through },
            }],
            "raised": { "by": { "kind": "hub" }, "at": 1 },
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap_or_else(|err| panic!("an ask of {name}: {err}"))
    }

    fn owner() -> pill_proto::MemberId {
        pill_proto::MemberId::parse(OWNER).unwrap()
    }

    /// Minor 1: the record's one word for the assistant's answers, which the
    /// hub reads them by, stays the one answers already kept carry.
    #[test]
    fn the_assistants_word_is_the_records() {
        assert_eq!(ASSISTANT_THROUGH, "assistant", "the word answers already kept carry");
    }

    /// Minor 2: a one-time secret is never finished on the assistant's
    /// turn, whoever's yes it is; what is the member's alone is not on the
    /// assistant's own yes, and is on the member's own (the assistant
    /// answered only a later part); anything else is finished as the
    /// member the yes names.
    #[test]
    fn who_an_assistants_answer_is_finished_as() {
        let token = |through: &str| answered("node.join_token", json!({ "name": "Another" }), through);
        let key = |through: &str| answered("account.add", json!({ "name": "A", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": "team-key", "models": { "m-1": "" } }), through);
        let plain = |through: &str| answered("workspace.set_auto_update", json!({ "auto_update": "non_interrupting" }), through);
        // The cases are what they say they are.
        let of = |ask: &pill_proto::Ask| setting_of(ask, "p1").expect("a setting");
        assert!(pill_proto::mints_once(&of(&token("app"))));
        assert!(!pill_proto::mints_once(&of(&key("app"))) && pill_proto::member_answers_alone(&of(&key("app"))));
        assert!(!pill_proto::member_answers_alone(&of(&plain("app"))));

        // `mints_once`: none, the assistant's yes or the member's own.
        assert_eq!(assistant_finishes_as(&token(ASSISTANT_THROUGH), "p1"), None);
        assert_eq!(assistant_finishes_as(&token("app"), "p1"), None);
        // `member_answers_alone`: none on the assistant's own yes; the
        // member, on his own.
        assert_eq!(assistant_finishes_as(&key(ASSISTANT_THROUGH), "p1"), None);
        assert_eq!(assistant_finishes_as(&key("app"), "p1"), Some(owner()));
        // Anything else: the member the yes names, whoever said it.
        assert_eq!(assistant_finishes_as(&plain(ASSISTANT_THROUGH), "p1"), Some(owner()));
        assert_eq!(assistant_finishes_as(&plain("app"), "p1"), Some(owner()));
        // No such part, or no setting: none.
        assert_eq!(assistant_finishes_as(&plain("app"), "p2"), None);
    }

    /// P2 (#35761): the member's Inbox notice of a refused yes is the
    /// workspace's, listed by every open thread, so a refusal that is his
    /// alone to read says only that it was refused, after a restart or
    /// not; any other says why.
    #[test]
    fn a_notice_of_a_refusal_the_member_reads_alone_names_nothing() {
        let detail = || "Your yes in adding an account could not be done: `Vault Claude` already holds a claude sign-in.".to_owned();
        for (restart, when) in [(false, ""), (true, " after the hub restarted")] {
            let said = refused_notice(true, "account.add", restart, detail());
            assert_eq!(said, format!("Your yes in {} could not be done{when}: {SETUP_REFUSED_OPAQUE}. Try it again from Settings to see why.", plain_setting("account.add")));
            assert!(!said.contains("Vault Claude") && !said.contains("already"), "{said}");
            assert_eq!(refused_notice(false, "account.add", restart, detail()), detail());
        }
        for name in ["account.add", "account.update", "provider.add"] {
            assert!(!refused_notice(true, name, false, detail()).contains("Vault"), "{name}");
        }
    }
}

#[cfg(test)]
pub(crate) mod sizing_tries {
    //! A yes to a sandbox provider's job ceilings whose workspace moves on
    //! between the ceilings weighed and the change applied (`finish_held`):
    //! made to happen each time here, where
    //! `a_job_ceilings_yes_racing_another_change_is_weighed_again` (the
    //! `walls` tests) only races for it.
    use super::*;

    /// What is done to the record each time a yes is weighed, just before its
    /// setting is applied, and how many times one was.
    #[derive(Default)]
    pub(crate) struct Weighed {
        meanwhile: Mutex<std::collections::VecDeque<Envelope>>,
        times: std::sync::atomic::AtomicUsize,
    }

    impl Weighed {
        /// A yes weighed: the next change is made, where one is left.
        pub(super) async fn passed(&self, record: &Record) {
            self.times.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let next = self.meanwhile.lock().unwrap().pop_front();
            if let Some(change) = next {
                let id = change.id.clone();
                let made = record.apply(change).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
                assert!(matches!(made.output, pill_proto::Output::Done), "{id} moved nothing: {:?}", made.output);
            }
        }

        fn times(&self) -> usize {
            self.times.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn left(&self) -> usize {
            self.meanwhile.lock().unwrap().len()
        }
    }

    /// One more than a yes is weighed, so one is left where it is given up.
    const ZONES: [&str; SIZING_TRIES + 1] = ["Europe/Paris", "Asia/Dubai", "Asia/Tokyo", "America/New_York", "Europe/Tallinn"];

    /// A hub with a sandbox provider "Builds" (`default · 4c/8G`), and an ask
    /// of a thread's to make its Max job size `xlarge`.
    struct Proposed {
        hub: crate::Hub,
        owner: pill_proto::MemberId,
        thread: String,
        builds: String,
        ask: String,
        part: String,
        dir: PathBuf,
    }

    impl Proposed {
        async fn new(name: &str) -> Proposed {
            let dir = std::env::temp_dir().join(format!("pill-hub-sizing-tries-{name}-{}-{}", std::process::id(), crate::now_ms()));
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            hub.keys.put_secret("insta-key", "ibk_0123456789abcdef0123456789", 1).unwrap();
            let mut p = Proposed { hub, owner, thread: String::new(), builds: String::new(), ask: String::new(), part: String::new(), dir };
            p.his("harness", "harness.add", json!({ "name": "a-harness", "version": "1" })).await.unwrap();
            p.his("provider", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "instabox.sh", "name": "Builds", "credential": "insta-key" })).await.unwrap();
            p.builds = p.workspace().await.sandbox_providers[0].id.to_string();
            let thread = p.his("thread", "thread.create", json!({ "title": "Setting up", "harness": "a-harness" })).await.unwrap();
            let pill_proto::Output::Created { row } = thread.output else { panic!("no thread: {:?}", thread.output) };
            p.thread = row.id;
            let asks = Actor::Thread { thread: ThreadId::parse(&p.thread).unwrap() };
            let proposed = p.hub.way.apply(Envelope::new("proposed", asks, p.sizing("xlarge"))).await.unwrap();
            let said = serde_json::to_value(&proposed.output).unwrap();
            let part = said["ask"]["parts"].as_array().and_then(|parts| parts.iter().find(|part| part["spec"]["kind"] == "change")).unwrap_or_else(|| panic!("not asked: {said}"));
            (p.ask, p.part) = (said["ask"]["id"].as_str().unwrap().to_owned(), part["id"].as_str().unwrap().to_owned());
            p
        }

        fn command(name: &str, args: Value) -> Command {
            serde_json::from_value(json!({ "name": name, "args": args })).unwrap()
        }

        fn sizing(&self, size: &str) -> Command {
            Self::command("sandbox_provider.update", json!({ "provider": self.builds, "max_size": size }))
        }

        fn as_him(&self, id: &str, command: Command) -> Envelope {
            Envelope::new(id, Actor::Member { member: self.owner.clone() }, command)
        }

        async fn his(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
            self.hub.way.apply(self.as_him(id, Self::command(name, args))).await
        }

        fn a_yes(&self) -> Envelope {
            self.as_him("yes", Self::command("ask.answer", json!({ "ask": self.ask, "part": self.part, "value": { "kind": "yes" } })))
        }

        /// `changes`, one made each time the yes is weighed.
        fn meanwhile(&self, changes: Vec<Command>) {
            let made = changes.into_iter().enumerate().map(|(n, change)| self.as_him(&format!("meanwhile-{n}"), change));
            self.hub.way.sizing_weighed.meanwhile.lock().unwrap().extend(made);
        }

        /// A change of something else of the workspace's, each time.
        fn zones(&self, most: usize) -> Vec<Command> {
            ZONES[..most].iter().map(|zone| Self::command("workspace.set_timezone", json!({ "timezone": zone }))).collect()
        }

        async fn workspace(&self) -> Workspace {
            self.hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().expect("the workspace")
        }

        async fn max_size(&self) -> Option<String> {
            self.workspace().await.sandbox_providers[0].sizing.max_size.clone()
        }

        /// Whether the yes was spent, and what the thread was told was not
        /// made.
        async fn spent_and_told(&self) -> (bool, Vec<String>) {
            let (ask, thread) = (self.ask.clone(), self.thread.clone());
            let read = self.hub.record.read(move |store| Ok((store.find::<pill_proto::Ask>(&ask)?.expect("the ask"), store.find::<pill_proto::Thread>(&thread)?.expect("the thread"))));
            let (ask, thread) = read.await.unwrap();
            let spent = ask.parts.iter().find(|part| part.id == self.part).and_then(|part| part.answer.as_ref()).is_some_and(|answer| answer.used.is_some());
            (spent, thread.queued.into_iter().map(|message| message.text).filter(|text| text.contains("was not made")).collect())
        }

        async fn notices(&self) -> String {
            let notices = self.hub.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap();
            serde_json::to_string(&notices).unwrap()
        }

        async fn over(self) {
            self.hub.stop().await;
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn names_it(said: &str) -> bool {
        said.contains("Builds") || said.contains("instabox")
    }

    /// The workspace moved on by something else once the yes was weighed: the
    /// record refuses it, it is weighed again, and it is done.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_yes_overtaken_by_a_change_of_something_else_is_done_on_the_next_try() {
        for overtaken in [1, SIZING_TRIES - 1] {
            let p = Proposed::new(&format!("else-{overtaken}")).await;
            p.meanwhile(p.zones(overtaken));
            p.hub.way.apply(p.a_yes()).await.unwrap_or_else(|why| panic!("overtaken {overtaken}: {why:?}"));
            assert_eq!((p.hub.way.sizing_weighed.times(), p.hub.way.sizing_weighed.left()), (overtaken + 1, 0), "weighed again each time it was overtaken");
            assert_eq!(p.max_size().await.as_deref(), Some("xlarge"), "overtaken {overtaken}");
            assert_eq!(p.workspace().await.timezone, ZONES[overtaken - 1], "the other change stands");
            assert_eq!(p.spent_and_told().await, (true, Vec::new()), "overtaken {overtaken}");
            p.over().await;
        }
    }

    /// Its ceilings moved once the yes was weighed: refused by the record, it
    /// is weighed again, found stale and spent with nothing done. Neither he
    /// nor the thread is told the provider's name.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_yes_overtaken_by_a_change_of_its_ceilings_lapses_on_the_next_try() {
        let p = Proposed::new("ceilings").await;
        p.meanwhile(vec![p.sizing("large")]);
        let refused = p.hub.way.apply(p.a_yes()).await.expect_err("a stale yes was done").to_string();
        assert!(refused.contains("was not done: the provider was changed or removed after this was asked") && !names_it(&refused), "{refused}");
        assert_eq!((p.hub.way.sizing_weighed.times(), p.hub.way.sizing_weighed.left()), (1, 0), "stale before it was applied again");
        assert_eq!(p.max_size().await.as_deref(), Some("large"), "his own change stands");
        let (spent, told) = p.spent_and_told().await;
        assert!(spent, "the yes was not spent");
        assert!(told.len() == 1 && told[0].contains(SIZING_MOVED) && !names_it(&told[0]), "{told:?}");
        p.over().await;
    }

    /// Overtaken at each of its tries, a yes is given up: nothing done, and
    /// spent, so no later start does it unseen. He is told it could not be
    /// done and the thread that it was refused, neither by the provider's
    /// name; so it is as the hub finishes it after a restart.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_yes_overtaken_at_every_try_is_spent_undone() {
        for restarted in [false, true] {
            let p = Proposed::new(&format!("every-{restarted}")).await;
            p.meanwhile(p.zones(ZONES.len()));
            if restarted {
                // Taken by the record alone, the hub stopped before it did
                // anything of it.
                p.hub.record.apply(p.a_yes()).await.unwrap();
                p.hub.way.finish_interrupted().await;
            } else {
                let refused = p.hub.way.apply(p.a_yes()).await.expect_err("done on a workspace that moved on").to_string();
                assert!(refused.contains("could not be done: the hub could not do it") && !names_it(&refused), "{refused}");
            }
            assert_eq!((p.hub.way.sizing_weighed.times(), p.hub.way.sizing_weighed.left()), (SIZING_TRIES, 1), "restarted {restarted}");
            assert_eq!(p.max_size().await, None, "restarted {restarted}: a change was made");
            let (spent, told) = p.spent_and_told().await;
            assert!(spent, "restarted {restarted}: the yes was not spent");
            assert!(told.len() == 1 && told[0].contains(&format!(": {SETUP_REFUSED_OPAQUE}.")) && !names_it(&told[0]), "restarted {restarted}: {told:?}");
            let notices = p.notices().await;
            assert_eq!(notices.contains("could not be done after the hub restarted"), restarted, "{notices}");
            assert!(!names_it(&notices), "{notices}");
            // Nothing is left to do at the next start.
            p.hub.way.finish_interrupted().await;
            assert_eq!((p.hub.way.sizing_weighed.times(), p.max_size().await), (SIZING_TRIES, None), "restarted {restarted}: done again");
            p.over().await;
        }
    }
}

#[cfg(test)]
mod thread_pair_polls {
    use super::*;

    /// A thread polls a line's claim a few times a minute at most, counted
    /// apart from every other thread's (TP-3 Review 2).
    #[test]
    fn a_thread_polls_a_claim_a_few_times_a_minute() {
        let one = ThreadId::parse("thr_01JD00000000000000000000P1").unwrap();
        let other = ThreadId::parse("thr_01JD00000000000000000000P2").unwrap();
        for _ in 0..THREAD_PAIR_POLLS_PER_MINUTE {
            assert!(thread_pair_poll_allowed(&one));
        }
        assert!(!thread_pair_poll_allowed(&one), "one more poll than a minute allows");
        assert!(thread_pair_poll_allowed(&other), "another thread's polls were counted against it");
        // A check is counted apart from a poll.
        assert!(thread_check_allowed(&one));
    }
}

#[cfg(test)]
mod answered_from_a_device {
    //! A yes the member gives from a paired device, to a setting a thread
    //! asked for: it is applied as sent from that device (`finish_one`), so a
    //! device let in by a pairing link it made says so (`Device::paired_by`)
    //! and the notice of that device's key replaced stays out of its reach.
    use pill_proto::{Ask, Device, Enrollment, Notice, NoticeId, Output, DEVICE_KEY_NOTICE, NEW_DEVICE_NOTICE};

    use super::*;

    struct Paired {
        hub: crate::Hub,
        owner: pill_proto::MemberId,
        assistant: ThreadId,
        thread: ThreadId,
        /// Paired first, and by no device.
        desk: DeviceId,
        /// The one the yeses are given from.
        phone: DeviceId,
        sent: std::sync::atomic::AtomicUsize,
        dir: PathBuf,
    }

    fn command(name: &str, args: Value) -> Command {
        serde_json::from_value(json!({ "name": name, "args": args })).unwrap()
    }

    fn created(applied: &Applied) -> String {
        let Output::Created { row } = &applied.output else { panic!("nothing created: {:?}", applied.output) };
        row.id.clone()
    }

    impl Paired {
        async fn new(name: &str) -> Paired {
            let dir = std::env::temp_dir().join(format!("pill-hub-answered-from-{name}-{}-{}", std::process::id(), crate::now_ms()));
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            // A hub screens reach: a pairing link names its address.
            let config = crate::Config { clients: Some("127.0.0.1:0".into()), ..crate::Config::at(&dir) };
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let found = pill_proto::command::ConnectionFound { local: "http://127.0.0.1:7420".into(), ..Default::default() };
            hub.record.hub("found", Command::HubConnectionFound(found)).await.unwrap();
            let none = || ThreadId::parse("thr_01J0000000000000000000000A").unwrap();
            let nobody = || DeviceId::parse("dev_01J0000000000000000000000A").unwrap();
            let mut p = Paired { hub, owner, assistant: none(), thread: none(), desk: nobody(), phone: nobody(), sent: Default::default(), dir };
            p.his(Shown::Unsaid, "harness.add", json!({ "name": "a-harness", "version": "1" })).await.unwrap();
            p.his(Shown::Unsaid, "channel.add", json!({ "name": "Line", "kind": "example", "assistant": true })).await.unwrap();
            p.assistant = p.workspace().await.assistant_thread.expect("the assistant's thread");
            p.thread = ThreadId::parse(&created(&p.his(Shown::Unsaid, "thread.create", json!({ "title": "Set up the tablet", "harness": "a-harness" })).await.unwrap())).unwrap();
            p.desk = p.pair("The desk").await;
            p.phone = p.pair("The phone").await;
            p
        }

        async fn send(&self, actor: Actor, shown: Shown, command: Command) -> Result<Applied, Rejected> {
            let n = self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut envelope = Envelope::new(format!("sent-{n}"), actor, command);
            envelope.shown = shown;
            self.hub.way.apply(envelope).await
        }

        async fn his(&self, shown: Shown, name: &str, args: Value) -> Result<Applied, Rejected> {
            self.send(Actor::Member { member: self.owner.clone() }, shown, command(name, args)).await
        }

        async fn pair(&self, name: &str) -> DeviceId {
            DeviceId::parse(&created(&self.his(Shown::Unsaid, "device.pair", json!({ "name": name, "public_key": crate::keys::digest(name) })).await.unwrap())).unwrap()
        }

        async fn workspace(&self) -> Workspace {
            self.hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().expect("the workspace")
        }

        /// The thread asks for `name`: its ask, and the part to say yes to.
        async fn asked(&self, name: &str, args: Value) -> (String, String) {
            let asked = self.send(Actor::Thread { thread: self.thread.clone() }, Shown::Unsaid, command(name, args)).await.unwrap();
            let said = serde_json::to_value(&asked.output).unwrap();
            let ask = said["ask"]["id"].as_str().unwrap_or_else(|| panic!("`{name}` raised no ask: {said}"));
            (ask.to_owned(), said["ask"]["parts"][0]["id"].as_str().unwrap().to_owned())
        }

        /// The thread's ask for a pairing link, said yes to by `way`, one that
        /// answers asks, as `shown`: the link it made.
        async fn link(&self, shown: Shown, way: &str) -> Enrollment {
            let before = self.workspace().await.enrollments.len();
            let (ask, part) = self.asked("device.pair_link", json!({ "via": "local" })).await;
            let yes = json!({ "kind": "yes" });
            let args = match way {
                "ask.answer" => json!({ "ask": ask, "part": part, "value": yes }),
                "ask.answer_many" => json!({ "answers": [{ "ask": ask, "part": part, "value": yes }] }),
                _ => json!({ "thread": self.thread, "request": ask, "response": yes }),
            };
            self.his(shown, way, args).await.unwrap_or_else(|why| panic!("{way}: {why:?}"));
            let made = self.workspace().await.enrollments;
            assert_eq!(made.len(), before + 1, "{way}: one link made: {:?}", self.row::<Ask>(&ask).await);
            made.into_iter().next_back().unwrap()
        }

        async fn row<T: pill_record::Stored + Send + 'static>(&self, id: &str) -> T {
            let id = id.to_owned();
            self.hub.record.read(move |store| store.find::<T>(&id)).await.unwrap().expect("the row")
        }

        /// A screen that showed `link` and waits: its request.
        async fn waits(&self, link: &Enrollment, name: &str) -> pill_proto::PairingId {
            let request: pill_proto::PairingId = self.hub.way.fresh_id();
            let waiting = pill_proto::command::PairingRequested { request: request.clone(), digest: link.digest.clone(), name: name.into(), os: String::new(), client: String::new(), public_key: crate::keys::digest(name), review: false };
            self.hub.record.hub(format!("waits-{name}"), Command::HubPairingRequested(waiting)).await.unwrap();
            request
        }

        /// The device called `name`, let in.
        async fn let_in(&self, name: &str) -> Device {
            let devices = self.hub.record.read(|store| store.all::<Device>()).await.unwrap();
            devices.into_iter().find(|device| device.name == name).unwrap_or_else(|| panic!("{name} was not let in"))
        }

        /// The hub's notice that the phone's key was replaced.
        async fn told(&self) -> NoticeId {
            let n = self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let post = command("notice.post", json!({ "text": "A device's sign-in key was replaced", "key": format!("{DEVICE_KEY_NOTICE}{}:k1:1900000000000:{n:04x}", self.phone) }));
            NoticeId::parse(&created(&self.hub.record.hub(format!("told-{n}"), post).await.unwrap())).unwrap()
        }

        /// `by`, let in by the phone, never puts its notice away: the desk does.
        async fn held_from(&self, by: &DeviceId) {
            let notice = self.told().await;
            let refused = self.his(Shown::Device(by.clone()), "notice.dismiss", json!({ "notice": notice })).await.unwrap_err();
            assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("let in by the one this notice is about")), "{refused:?}");
            assert!(!self.row::<Notice>(notice.as_str()).await.past);
            self.his(Shown::Device(self.desk.clone()), "notice.dismiss", json!({ "notice": notice })).await.unwrap();
            assert!(self.row::<Notice>(notice.as_str()).await.past);
        }

        async fn over(self) {
            self.hub.stop().await;
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn only_a_paired_device_is_the_one_a_command_came_from() {
        let device = DeviceId::parse("dev_01J0000000000000000000000A").unwrap();
        assert_eq!(device_of(&Shown::Device(device.clone())), Some(device));
        for shown in [Shown::LocalKey, Shown::Unsaid] {
            assert_eq!(device_of(&shown), None, "{shown:?}");
        }
    }

    /// By each way of answering it, the link is the phone's, and so is the
    /// device that joins by it at once; one the assistant lets in by it too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pairing_link_made_by_a_yes_is_the_answering_devices() {
        let p = Paired::new("link").await;
        for way in ["ask.answer", "ask.answer_many", "thread.respond"] {
            let link = p.link(Shown::Device(p.phone.clone()), way).await;
            assert_eq!(link.by_device.as_ref(), Some(&p.phone), "{way}");
            let name = format!("Joined by {way}");
            let joined = pill_proto::command::DeviceJoined { digest: link.digest.clone(), id: None, name: name.clone(), public_key: crate::keys::digest(&name), os: String::new(), client: String::new() };
            p.hub.record.hub(format!("joined-{way}"), Command::HubDeviceJoined(joined)).await.unwrap();
            let joined = p.let_in(&name).await;
            assert_eq!(joined.paired_by.as_ref(), Some(&p.phone), "{way}");
            p.held_from(&joined.id).await;
        }

        let link = p.link(Shown::Device(p.phone.clone()), "ask.answer").await;
        let request = p.waits(&link, "Let in by the assistant").await;
        p.send(Actor::Thread { thread: p.assistant.clone() }, Shown::Unsaid, command("device.approve_pairing", json!({ "request": request }))).await.unwrap();
        let approved = p.let_in("Let in by the assistant").await;
        assert_eq!(approved.paired_by.as_ref(), Some(&p.phone), "the assistant's yes comes from no device: the link's maker");
        p.held_from(&approved.id).await;

        // A yes that came from no device credits none.
        assert_eq!(p.link(Shown::Unsaid, "ask.answer").await.by_device, None);
        p.over().await;
    }

    /// No yes in an ask lets a waiting screen in: a thread that is not the
    /// assistant's is refused before one is raised. It is the member's own
    /// say, and the device he says it from let the screen in, whichever made
    /// the link; said with the local key, the one that made it did.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_waiting_screen_is_the_devices_that_let_it_in_and_no_asks() {
        let p = Paired::new("approve").await;
        let link = p.link(Shown::Device(p.desk.clone()), "ask.answer").await;
        assert_eq!(link.by_device.as_ref(), Some(&p.desk));
        let request = p.waits(&link, "The tablet").await;
        let approve = |request: &pill_proto::PairingId| json!({ "request": request });
        let refused = p.send(Actor::Thread { thread: p.thread.clone() }, Shown::Unsaid, command("device.approve_pairing", approve(&request))).await.unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("the owner's own assistant thread's")), "{refused:?}");

        p.his(Shown::Device(p.phone.clone()), "device.approve_pairing", approve(&request)).await.unwrap();
        let tablet = p.let_in("The tablet").await;
        assert_eq!(tablet.paired_by.as_ref(), Some(&p.phone));
        p.held_from(&tablet.id).await;

        let link = p.link(Shown::Device(p.phone.clone()), "ask.answer").await;
        let request = p.waits(&link, "Let in with the local key").await;
        p.his(Shown::LocalKey, "device.approve_pairing", approve(&request)).await.unwrap();
        let other = p.let_in("Let in with the local key").await;
        assert_eq!(other.paired_by.as_ref(), Some(&p.phone), "the local key is no device: the link's maker");
        p.held_from(&other.id).await;
        p.over().await;
    }

    /// A device signed out by a yes to a thread's ask keeps its notice in the
    /// Inbox, though the yes came from one that could have put it away: a
    /// thread wrote that change.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_signed_out_by_a_yes_keeps_its_notice() {
        let p = Paired::new("revoke").await;
        let (ask, part) = p.asked("device.revoke", json!({ "device": p.phone })).await;
        p.his(Shown::Device(p.desk.clone()), "ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } })).await.unwrap();
        assert!(p.row::<Device>(p.phone.as_str()).await.revoked);
        let key = format!("{}{}", NEW_DEVICE_NOTICE, p.phone);
        let notices = p.hub.record.read(|store| store.all::<Notice>()).await.unwrap();
        let kept = notices.iter().find(|notice| notice.key.as_deref() == Some(&key)).expect("its notice");
        assert!(!kept.past && kept.text.contains("has since been signed out"), "{kept:?}");
        p.over().await;
    }
}
