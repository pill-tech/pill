//! The gateway for model requests: started, fed and restarted by the hub.
//!
//! `pill-gateway` is a program of its own. Every model request of every
//! thread goes through it, and it keeps nothing that must outlive it: it
//! asks the hub for six things over one local socket, the link. This module
//! is the hub's half.
//!
//! [`Feed`] answers the six, from memory, and keeps that memory fresh from
//! the record:
//!
//! - whose a token is: the thread's, while the record has a turn open for
//!   it ([`crate::tokens`]);
//! - the accounts as they are now, from the record's `account` rows, and
//!   which one a thread is bound to, from its row. A binding the gateway
//!   makes is held here at once and then written to the record
//!   (`hub.thread_bound`), as is what an answer showed about an account
//!   (`hub.account_learned`);
//! - an account's credential: the secret kept under the name its row
//!   gives, in the hub's own store. A key is renewed by a member putting a
//!   newer one under the same name. A sign-in the hub holds
//!   ([`crate::signed_in`]) is renewed here with its refresh token, before
//!   it lapses and when its provider refuses it, and kept as a newer
//!   version; one with nothing to renew it is answered with "sign-in
//!   needed" once it lapses or is refused;
//! - a secret by its name, from the same store;
//! - where a model's state is reported (`hub.model_state`) and where an
//!   arriving answer is: kept here, by thread, for whoever shows the thread;
//! - where its records are written: [`crate::usage`].
//!
//! [`Kept`] is the process. The hub starts it, and starts it again when it
//! exits. It is not the hub's to end: a gateway goes on serving the threads
//! it knows while the hub is away, so that the hub can be restarted without
//! cutting an answer. A hub that starts and finds the gateway of an earlier
//! life still running takes it as its own. `pill-hub gateway stop` ends it.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use pill_gateway::hub::{
    AccountView, Accounts, Arriving, Away, Binding, Credential, CredentialError, Credentials, Fut, Hub as Six, Learned, ModelState,
    Reports, RequestRecord, Secret, Secrets, Threads, Usage, Whose, Why,
};
use pill_gateway::link::{BoundListeners, HubLink, HubLinkView};
#[cfg(unix)]
use pill_gateway::link::DRAIN_SIGNAL;
use pill_gateway::server::listen;
use pill_gateway::FailedListener;
use pill_proto::command::{AccountLearned, ModelStateSet, NoticePost, ThreadBound};
use pill_proto::{AccountKind, Command, Millis, Thread, ThreadId, ThreadState};
use pill_record::RecordStore;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;

use crate::clock::Clock;
use crate::keys::{Keys, PillRouterKey};
use crate::record::Record;
use crate::signed_in::{Held, Renewer, Unrenewed};
use crate::tokens::Tokens;
use crate::usage::{Requests, RequestsView};

/// What the gateway told the hub that the record is to hear of.
enum Tell {
    Bound(Binding),
    Learned { account: String, what: Learned, at: Millis },
    Model { model: String, state: ModelState, at: Millis },
    Replaced { worker: usize, stuck_for_ms: u64, at: Millis },
}

/// An answer on its way to a thread, as the gateway last said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Arrives {
    pub account: String,
    pub model: String,
    pub bytes: u64,
    pub pieces: u64,
    pub for_ms: u64,
    /// When the hub was told.
    pub at: Millis,
}

/// An arriving answer is forgotten when nothing more was said of it for
/// this long: its request has ended.
const ARRIVING_FOR_MS: i64 = 5_000;

/// The six things the gateway asks for, answered from memory.
pub struct Feed {
    tokens: Arc<Tokens>,
    keys: Arc<Keys>,
    clock: Arc<dyn Clock>,
    accounts: RwLock<Arc<[AccountView]>>,
    bound: RwLock<HashMap<ThreadId, String>>,
    arriving: Mutex<HashMap<ThreadId, Arrives>>,
    models: Mutex<BTreeMap<String, ModelState>>,
    requests: Arc<Requests>,
    tell: mpsc::UnboundedSender<Tell>,
    replaced: AtomicU64,
    /// Renews the sign-ins the hub holds, at their providers.
    renewer: Renewer,
    /// One renewal at a time for each credential name, and the version
    /// each last renewal kept, and when.
    #[allow(clippy::type_complexity)]
    renewing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<(u64, Millis)>>>>>,
    /// The keys the hub mints with a sign-in (Muse Code's): when each
    /// credential may be minted again after a failed mint, and who is told
    /// a new key was kept.
    minting: MintState,
    /// Where the accounts' upkeep is told what the gateway saw: limits to
    /// read again, a project to find again.
    upkeep: Mutex<Option<mpsc::UnboundedSender<Upkeep>>>,
}

/// What the gateway saw that the accounts' upkeep acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Upkeep {
    /// Its provider said "try later": read its limits again soon.
    QuotaStale(String),
    /// Its provider refused its Cloud Code project: find it again.
    Rediscover(String),
    /// Its models are to be asked of its subscription now (None: every
    /// account's, as when a harness is added or upgraded).
    Discover(Option<String>),
    /// A saved reset of its was spent in the record: claim it at its
    /// provider. `spend` names the spend, so one spend is one claim;
    /// `left` is what the record left of it.
    Claim { account: String, reset_id: String, spend: String, left: Option<u32> },
}

/// How a renewal its provider refused begins: the one refusal that says a
/// sign-in is over, whatever asked.
pub const RENEWAL_REFUSED: &str = "its sign-in could not be renewed";

/// A credential renewed this recently and refused at once is not renewed
/// again: the provider will not take what it hands out, and the account
/// needs signing in again rather than a renewal on every request.
const RENEWED_LATELY_MS: Millis = 60_000;

fn why_in_words(why: &Why) -> String {
    match why {
        Why::Bound => "it was already there".into(),
        Why::Explore => "the account's usage was not known, and it had no thread".into(),
        Why::Share => "its unused share was the closest to being lost".into(),
        Why::Unlock => "more use unlocks a saved reset it holds".into(),
        Why::Learning => "its usage is still not known, and nothing better was left".into(),
        Why::ByUse => "it is billed by use, and nothing else was left".into(),
        Why::Locked { until } => format!("the account it was on is locked until {until}"),
        Why::Limited => "the account it was on is limited, with no end known".into(),
        Why::SignIn => "the account it was on needs signing in again".into(),
        Why::Off => "the account it was on is switched off".into(),
        Why::Gone => "the account it was on is gone, or no longer serves the model".into(),
        Why::Unreachable => "the address of the account it was on is not answering".into(),
        Why::Format => "its requests now come in a format the account it was on does not speak".into(),
        Why::Back => "a sign-in that serves it has room again, so it left the API provider it fell back to".into(),
    }
}

/// What each model an account serves can do, as far as it is known, by
/// its name here: from the account's catalog (what its provider listed, or
/// a member set), else what its id suggests, and the workspace's model row
/// (its efforts, what it takes). Whether it reasons, sees or calls tools is
/// said as false only where a provider or member said so, or its family is
/// known not to: a member who set only its context window said nothing of
/// those, and a model of no known family is never said not to reason or
/// not to take pictures. That is left unknown, and the harness keeps its
/// own default.
pub fn model_caps_of(row: &pill_proto::Account, models: &HashMap<&str, &pill_proto::Model>) -> BTreeMap<String, pill_proto::GatewayModelCaps> {
    use pill_proto::catalog;
    let mut out = BTreeMap::new();
    for (name, there) in &row.models {
        let id = if there.trim().is_empty() { name.as_str() } else { there.as_str() };
        let entry = row.catalog.models.get(name);
        let model_row = models.get(name.as_str()).copied();
        let mut caps = match entry {
            Some(e) => e.caps,
            None => catalog::default_caps(&row.format, id).0,
        };
        // A catalog written before the hub knew a family's limits: what it
        // lacks from the id, so an older model is never asked past its
        // ceiling. What a provider said, and what a member set (a limit
        // forgotten with 0 too), stays.
        if entry.is_some_and(|e| !e.caps_set) && (caps.context_window.is_none() || caps.max_output_tokens.is_none()) {
            let by_id = catalog::default_caps(&row.format, id).0;
            caps.context_window = caps.context_window.or(by_id.context_window);
            caps.max_output_tokens = caps.max_output_tokens.or(by_id.max_output_tokens);
        }
        let not_chat = catalog::not_chat(id);
        // A provider's or member's word first, then a family known not to
        // think (though its name says `sonnet` or `pro`), then what its id
        // or its model row suggests.
        let supports_reasoning = if entry.is_some_and(|e| e.reasoning_known) {
            Some(caps.supports_reasoning)
        } else if catalog::known_non_reasoning(id) {
            Some(false)
        } else if caps.supports_reasoning || model_row.is_some_and(|m| !m.efforts.is_empty()) {
            Some(true)
        } else {
            None
        };
        let supports_vision = if entry.is_some_and(|e| e.vision_known) {
            Some(caps.supports_vision)
        } else if caps.supports_vision || model_row.is_some_and(|m| m.input.as_ref().is_some_and(|i| i.image.is_some())) {
            Some(true)
        } else if not_chat {
            Some(false)
        } else {
            None
        };
        let supports_tools = if entry.is_some_and(|e| e.tools_known) {
            Some(caps.supports_tools)
        } else if !caps.supports_tools {
            Some(false)
        } else {
            None
        };
        // PDFs, audio and video: only a provider's or member's word, or the
        // model row's own input (never guessed).
        let row_input = model_row.and_then(|m| m.input.as_ref());
        let medium = |known: bool, on: bool, row: bool| if known { Some(on) } else { row.then_some(true) };
        let supports_pdf = medium(entry.is_some_and(|e| e.pdf_known), caps.supports_pdf, row_input.is_some_and(|i| i.pdf.is_some()));
        let supports_audio = medium(entry.is_some_and(|e| e.audio_known), caps.supports_audio, row_input.is_some_and(|i| i.audio.is_some()));
        let supports_video = medium(entry.is_some_and(|e| e.video_known), caps.supports_video, row_input.is_some_and(|i| i.video.is_some()));
        let known = pill_proto::GatewayModelCaps {
            context_window: caps.context_window,
            max_output_tokens: caps.max_output_tokens,
            supports_reasoning,
            supports_vision,
            supports_tools,
            supports_pdf,
            supports_audio,
            supports_video,
        };
        if !known.is_empty() {
            out.insert(name.clone(), known);
        }
    }
    out
}

/// One type to the other, where both are written the same way: the gateway
/// keeps types of its own for what the record also has.
fn same<T: Serialize, U: serde::de::DeserializeOwned>(value: &T) -> Option<U> {
    serde_json::to_value(value).ok().and_then(|value| serde_json::from_value(value).ok())
}

impl Feed {
    /// Opens the store of request records and starts the task that writes
    /// to the record what the gateway tells.
    pub fn start(
        tokens: Arc<Tokens>,
        keys: Arc<Keys>,
        clock: Arc<dyn Clock>,
        record: Record,
        requests: Arc<Requests>,
        trusted: Vec<PathBuf>,
    ) -> (Arc<Feed>, tokio::task::JoinHandle<()>) {
        let (tell, told) = mpsc::unbounded_channel();
        let feed = Arc::new(Feed {
            tokens,
            keys,
            clock,
            accounts: RwLock::new(Arc::from(Vec::new())),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests,
            tell,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(trusted),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
            upkeep: Mutex::new(None),
        });
        let task = tokio::spawn(telling(record, told));
        (feed, task)
    }

    /// Reads the accounts again from the record. `true` when they changed:
    /// the gateway is then sent them.
    pub async fn reread(&self, record: &Record) -> bool {
        let read = record.read(|store| Ok((store.accounts()?, store.all::<pill_proto::Account>()?, store.all::<pill_proto::Model>()?))).await;
        let Ok((rows, accounts, models)) = read else { return false };
        let models: HashMap<&str, &pill_proto::Model> = models.iter().map(|m| (m.name.as_str(), m)).collect();
        let accounts: HashMap<&str, &pill_proto::Account> = accounts.iter().map(|a| (a.name.as_str(), a)).collect();
        let providers = crate::providers::registry();
        let views: Vec<AccountView> = rows
            .iter()
            .filter_map(same::<_, AccountView>)
            .map(|mut view| {
                // What the provider's descriptor says of how its accounts
                // are reached, renewed and weighed.
                if let Some(descriptor) = providers.find(&view.provider) {
                    if view.kind == AccountKind::SignIn {
                        view.renew_lead_ms = descriptor.renew_lead_ms.map(|lead| lead.max(60_000));
                    }
                }
                // What each of its models can do, told to a harness on
                // `GET /v1/models`.
                if let Some(row) = accounts.get(view.name.as_str()) {
                    view.model_caps = model_caps_of(row, &models);
                }
                view
            })
            .collect();
        self.prune_renewing(&views);
        let mut held = self.accounts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if held.as_ref() == views.as_slice() {
            return false;
        }
        *held = views.into();
        true
    }

    /// Lets go of the renewal locks of credential names no account names
    /// now, that no renewal holds or waits on: they would only pile up.
    fn prune_renewing(&self, accounts: &[AccountView]) {
        let mut all = self.renewing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.retain(|name, turn| Arc::strong_count(turn) > 1 || accounts.iter().any(|a| a.credential == *name));
        drop(all);
        self.minting.prune(accounts);
    }

    /// How many credential names have a renewal lock kept.
    pub fn renewal_locks(&self) -> usize {
        self.renewing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }

    /// A thread's row changed. Gives the account it is bound to when that
    /// is not what was held here: the hub put it there, and the gateway is
    /// told.
    pub fn seat(&self, row: &Thread) -> Option<String> {
        let mut bound = self.bound.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if row.state == ThreadState::Archived {
            bound.remove(&row.id);
            return None;
        }
        let now = row.account.as_ref().map(|account| account.name.clone())?;
        if bound.get(&row.id) == Some(&now) {
            return None;
        }
        bound.insert(row.id.clone(), now.clone());
        Some(now)
    }

    /// The account a thread is bound to, as held here.
    pub fn account_of(&self, thread: &ThreadId) -> Option<String> {
        self.bound.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).cloned()
    }

    /// The answer arriving for a thread now, if one is.
    pub fn arriving_for(&self, thread: &ThreadId) -> Option<Arrives> {
        let now = self.clock.now();
        let mut arriving = self.arriving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match arriving.get(thread) {
            Some(arrives) if now - arrives.at <= ARRIVING_FOR_MS => Some(arrives.clone()),
            Some(_) => {
                arriving.remove(thread);
                None
            }
            None => None,
        }
    }

    pub fn requests(&self) -> &Requests {
        &self.requests
    }

    /// Where the accounts' upkeep is told what the gateway saw.
    pub fn tell_upkeep(&self, to: mpsc::UnboundedSender<Upkeep>) {
        *self.upkeep.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(to);
    }

    /// Tells the upkeep; false where none listens.
    fn upkeep(&self, what: Upkeep) -> bool {
        match self.upkeep.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
            Some(to) => to.send(what).is_ok(),
            None => false,
        }
    }

    /// An account's models (None: every account's) asked of its
    /// subscription at once by the accounts' upkeep.
    pub fn discover_models(&self, account: Option<&str>) -> bool {
        self.upkeep(Upkeep::Discover(account.map(str::to_owned)))
    }

    /// A saved reset was spent in the record: the accounts' upkeep claims it.
    /// Where none listens now, the upkeep finds the spend in the record
    /// when it starts, and claims it then.
    pub fn claim_reset(&self, account: &str, reset_id: &str, spend: &str, left: Option<u32>) {
        if !self.upkeep(Upkeep::Claim { account: account.to_owned(), reset_id: reset_id.to_owned(), spend: spend.to_owned(), left }) {
            eprintln!("pill-hub: the saved reset `{reset_id}` of `{account}` was spent while no upkeep runs: it is claimed once one does");
        }
    }

    /// The accounts as the gateway is given them now.
    pub fn accounts_now(&self) -> Arc<[AccountView]> {
        self.accounts.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The hub's store.
    pub fn keys(&self) -> &Arc<Keys> {
        &self.keys
    }

    /// What renews sign-ins, and its HTTPS client.
    pub fn renewer(&self) -> &Renewer {
        &self.renewer
    }

    /// Renews a held sign-in whose token lapses within `within_ms`, ahead of
    /// time, as a request would. `Ok(true)` when it was renewed.
    ///
    /// A sign-in whose provider trades its token for an API key (Muse
    /// Code's) is never renewed: its key is minted again here when it
    /// lapses within `within_ms` (or none is held), while the token is
    /// good; once the token has lapsed it needs signing in again.
    pub async fn renew_ahead(&self, account: &AccountView, within_ms: Millis) -> Result<bool, CredentialError> {
        let (held, version) = self.kept_held(account)?;
        let now = self.clock.now();
        if let Some(descriptor) = minting(&held, account) {
            if held.lapsed(now) {
                return Err(CredentialError::SignIn(format!("its {} sign-in has lapsed: sign in again", descriptor.name)));
            }
            if !key_due(&held, now, within_ms) {
                return Ok(false);
            }
            return self.remint(account, Some(version), None).await;
        }
        if !held.renewable() || held.expires_at.is_none_or(|at| at - now >= within_ms) {
            return Ok(false);
        }
        self.renew(account, version, false).await.map(|fresh| fresh.version > version)
    }

    /// A turn on the key minted for `account` (Muse Code's) was refused
    /// with it (`rejected`: [`pill_proto::wire::TurnGrant::token_digest_of`]
    /// of the key): minted again, once. Never where the key held now is no
    /// longer that one (another turn's refusal minted a new one already),
    /// nor within [`MINTED_LATELY_MS`] of the last mint: concurrent turns
    /// never mint more than one. `Ok(true)` when a new key is kept.
    pub async fn key_rejected(&self, account: &AccountView, rejected: &str) -> Result<bool, CredentialError> {
        self.remint(account, None, Some(rejected)).await
    }

    /// Mints the key of a held sign-in again (Muse Code's), at the hub
    /// alone, and keeps it as a newer version over `version` (any, where
    /// none is given). One mint runs for a credential at a time, on the
    /// same turns its renewals take.
    async fn remint(&self, account: &AccountView, version: Option<u64>, rejected: Option<&str>) -> Result<bool, CredentialError> {
        self.remint_with(account, version, rejected, |access, descriptor, now| async move {
            let client = self.renewer.client().await.map_err(crate::oauth::Unminted::Later)?;
            let secret = crate::oauth::person_secret(&self.keys).map_err(crate::oauth::Unminted::Later)?;
            crate::oauth::mint_key(client, &descriptor, &access, &secret[..], now).await
        })
        .await
    }

    /// Who is told a new key was kept ([`Feed::remint`]): the grants' upkeep,
    /// so every node holding the old one is sent the new one at once. The
    /// first one set stands.
    pub fn on_new_key(&self, told: Box<dyn Fn() + Send + Sync>) {
        let _ = self.minting.on_new_key.set(told);
    }

    /// [`Feed::remint`] with the mint given (`mint`: the sign-in's token,
    /// its provider and now). Never where the credential was kept anew
    /// meanwhile, where a refused key is no longer the one held or was
    /// minted a moment ago, or within the wait a failed mint earned
    /// ([`MINT_BACKOFF_MS`], doubling up to [`MINT_BACKOFF_MOST_MS`]). A mint
    /// that gives back the key that was refused, a key already lapsed, or
    /// the same key as before lapsing no later, is no new key: the sign-in
    /// needs signing in again, rather than being minted again and again; and
    /// is never minted again with that same credential (the version it was
    /// refused at), however many turns or upkeeps ask, until it is kept
    /// anew (signed in again).
    async fn remint_with<M, MF>(&self, account: &AccountView, version: Option<u64>, rejected: Option<&str>, mint: M) -> Result<bool, CredentialError>
    where
        M: FnOnce(String, Arc<crate::providers::Descriptor>, Millis) -> MF,
        MF: std::future::Future<Output = Result<crate::oauth::Minted, crate::oauth::Unminted>>,
    {
        use pill_proto::wire::TurnGrant;
        let turn = self.renewing(&account.credential);
        let _one = turn.lock().await;
        let (mut held, kept) = self.kept_held(account)?;
        let Some(descriptor) = minting(&held, account) else { return Ok(false) };
        let now = self.clock.now();
        // Kept anew while this one waited (a sign-in, or another mint).
        if version.is_some_and(|v| v != kept) {
            return Ok(false);
        }
        let before = held.api_key.as_deref().map(TurnGrant::token_digest_of);
        if let Some(rejected) = rejected {
            if before.as_deref() != Some(rejected) {
                return Ok(false);
            }
            if held.key_minted_at_ms.is_some_and(|at| now - at < MINTED_LATELY_MS) {
                eprintln!("pill-hub: the key of `{}` was refused just after it was minted; it is not minted again yet", account.name);
                return Ok(false);
            }
        }
        if held.lapsed(now) {
            return Err(CredentialError::SignIn(format!("its {} sign-in has lapsed: sign in again", descriptor.name)));
        }
        // Refused already with this very credential: never minted again
        // until it is kept anew.
        if let Some(cause) = self.minting.refused_at(&account.credential, kept) {
            return Err(CredentialError::SignIn(cause));
        }
        if let Some(until) = self.minting.waiting(&account.credential, now) {
            return Err(CredentialError::Later(format!("its key is minted again after a failed mint, in {} s", (until - now + 999) / 1000)));
        }
        // Never while a move copies the hub: a key minted then would be kept
        // nowhere, and the one held may end with it.
        self.keys.stays().map_err(|why| CredentialError::Later(format!("its key is not minted now: {why}")))?;
        let minted = match mint(held.access.clone(), descriptor.clone(), now).await {
            Ok(minted) => minted,
            Err(crate::oauth::Unminted::Later(why)) => {
                let wait = self.minting.failed(&account.credential, now);
                return Err(CredentialError::Later(format!("its key could not be minted now ({why}); tried again in {} s", wait / 1000)));
            }
            Err(crate::oauth::Unminted::Refused(why) | crate::oauth::Unminted::Plan(why)) => {
                self.minting.cleared(&account.credential);
                self.minting.refused(&account.credential, kept, &why);
                return Err(CredentialError::SignIn(why));
            }
        };
        self.minting.cleared(&account.credential);
        let after = TurnGrant::token_digest_of(&minted.api_key);
        let lapsed = minted.expires_at.is_some_and(|at| at <= now);
        let same = before.as_deref() == Some(after.as_str()) && (rejected.is_some() || minted.expires_at.is_none_or(|at| held.key_expires_at.is_some_and(|was| at <= was)));
        if lapsed || same {
            let why = format!("{} gave no new key ({}): sign in again", descriptor.name, if lapsed { "it has lapsed already" } else { "it gave the same one back" });
            self.minting.refused(&account.credential, kept, &why);
            return Err(CredentialError::SignIn(why));
        }
        held.take_minted(&minted, now);
        match self.keys.write(|keys| keys.put_secret_if(&account.credential, &held.to_secret(), kept, now)).await {
            Ok(Some(_)) => {
                self.minting.forgive(&account.credential);
                if let Some(told) = self.minting.on_new_key.get() {
                    told();
                }
                Ok(true)
            }
            // Put in its place meanwhile: that one stands.
            Ok(None) => Ok(false),
            Err(err) => Err(CredentialError::Later(format!("its new key could not be kept: {err}"))),
        }
    }

    /// Renews a held sign-in whose provider refused its token, once.
    pub async fn renew_refused(&self, account: &AccountView) -> Result<Credential, CredentialError> {
        let (_, version) = self.kept(account)?;
        self.renew(account, version, true).await
    }

    /// The held sign-in of an account, and its version. None for a bare
    /// value, and for a sign-in held for another provider than the
    /// account's ([`Feed::kept_held`]).
    pub fn held_of(&self, account: &AccountView) -> Option<(Held, u64)> {
        let (value, version) = self.kept(account).ok()?;
        if !Held::is_held(&value) {
            return None;
        }
        Self::held_for(account, &value).ok().map(|held| (held, version))
    }

    pub fn view(&self) -> FeedView {
        FeedView {
            accounts: self.accounts.read().unwrap_or_else(std::sync::PoisonError::into_inner).len(),
            bound: self.bound.read().unwrap_or_else(std::sync::PoisonError::into_inner).len(),
            models: self.models.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            workers_replaced: self.replaced.load(Ordering::Relaxed),
            requests: self.requests.view(),
        }
    }
}

/// What the feed says about itself. Counts and states: no secret.
#[derive(Clone, Debug, Serialize)]
pub struct FeedView {
    pub accounts: usize,
    /// Threads held as bound to an account.
    pub bound: usize,
    /// Each model's state, as the gateway last reported it.
    pub models: BTreeMap<String, ModelState>,
    pub workers_replaced: u64,
    pub requests: RequestsView,
}

/// Writes to the record what the gateway told, in the order it was told.
async fn telling(record: Record, mut told: mpsc::UnboundedReceiver<Tell>) {
    while let Some(tell) = told.recv().await {
        let (id, command) = match tell {
            Tell::Bound(binding) => (
                format!("bound:{}:{}:{}", binding.thread, binding.account, binding.at),
                Command::HubThreadBound(ThreadBound {
                    thread: binding.thread,
                    account: binding.account,
                    from: binding.from,
                    why: why_in_words(&binding.why),
                }),
            ),
            Tell::Learned { account, what, at } => {
                let Some(learned) = same::<Learned, pill_proto::Learned>(&what) else { continue };
                let kind = match &what {
                    Learned::Locked { model, .. } => format!("locked:{model}"),
                    Learned::Limited { .. } => "limited".into(),
                    Learned::SignIn { .. } => "sign-in".into(),
                };
                (format!("learned:{account}:{kind}:{at}"), Command::HubAccountLearned(AccountLearned { account, learned }))
            }
            Tell::Model { model, state, at } => {
                let Some(state) = same::<ModelState, pill_proto::ModelState>(&state) else { continue };
                (format!("model-state:{model}:{at}"), Command::HubModelState(ModelStateSet { model, state }))
            }
            Tell::Replaced { worker, stuck_for_ms, at } => {
                let key = format!("gateway-worker:{worker}:{at}");
                let text = format!(
                    "A worker of the gateway for model requests stopped running for {stuck_for_ms} ms and was replaced. The requests it carried were cut."
                );
                (format!("notice:{key}"), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key), project: None, thread: None, supersedes: Vec::new() }))
            }
        };
        if let Err(err) = record.hub(id.clone(), command).await {
            eprintln!("pill-hub: what the gateway told ({id}) could not be written: {err}");
        }
    }
}

impl Threads for Feed {
    fn whose<'a>(&'a self, token: &'a str) -> Fut<'a, Whose> {
        Box::pin(std::future::ready(self.tokens.whose_asks(token)))
    }

    fn woken<'a>(&'a self, token: &'a str, said: Whose) -> Fut<'a, Whose> {
        self.tokens.woken(token, said)
    }
}

impl Accounts for Feed {
    fn copy<'a>(&'a self) -> Fut<'a, Arc<[AccountView]>> {
        Box::pin(std::future::ready(self.accounts.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()))
    }

    fn bound<'a>(&'a self, thread: &'a ThreadId) -> Fut<'a, Option<String>> {
        Box::pin(std::future::ready(self.account_of(thread)))
    }

    fn bind<'a>(&'a self, binding: Binding) -> Fut<'a, Result<(), Away>> {
        // Held here before this returns: the request goes out next. The
        // record hears of it from the task that writes.
        // A system job's seat has no row: what it is bound to is held here
        // for as long as it runs, and never written to the record. A note
        // that comes after its seat went (sent before) is let go.
        if self.tokens.was_ephemeral(&binding.thread) {
            if self.tokens.is_ephemeral(&binding.thread) {
                self.bound.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(binding.thread.clone(), binding.account.clone());
            }
            return Box::pin(std::future::ready(Ok(())));
        }
        // A view of the workspace's pill-router too: the record writes it on
        // the thread's row (`hub.thread_bound` takes a view's name), so no
        // account the thread was on before is left there to be put back.
        self.bound.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(binding.thread.clone(), binding.account.clone());
        let kept = self.tell.send(Tell::Bound(binding)).map_err(|_| Away);
        Box::pin(std::future::ready(kept))
    }

    fn learned<'a>(&'a self, account: &'a str, what: Learned, at: Millis) -> Fut<'a, ()> {
        // Shown in the next copy at once; the record's row follows.
        {
            let mut held = self.accounts.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut views = held.to_vec();
            if let Some(view) = views.iter_mut().find(|view| view.name == account) {
                pill_gateway::hub::learn(view, &what, at);
            }
            *held = views.into();
        }
        // pill-router's views have no row in the record to learn on: what
        // was learned stays in the copy here until the views are made again.
        if !pill_proto::api::pill_router_view_name(account) {
            let _ = self.tell.send(Tell::Learned { account: account.to_owned(), what, at });
        }
        Box::pin(std::future::ready(()))
    }
}

#[cfg(test)]
impl Feed {
    /// A feed over `keys` with `accounts`, for the hub's own tests: nothing
    /// it tells goes anywhere.
    pub(crate) fn for_tests(dir: &Path, keys: Arc<Keys>, clock: Arc<dyn Clock>, accounts: Vec<AccountView>) -> Arc<Feed> {
        let tokens = Arc::new(Tokens::load(keys.clone()).expect("tokens"));
        let (tell, _told) = mpsc::unbounded_channel();
        Arc::new(Feed {
            tokens,
            keys,
            clock,
            accounts: RwLock::new(Arc::from(accounts)),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests: Arc::new(Requests::open(&dir.join("usage.db"), crate::usage::Keep::default()).expect("requests")),
            tell,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(Vec::new()),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
            upkeep: Mutex::new(None),
        })
    }

    /// The accounts as the record would give them anew (a sign-in done, its
    /// state back to ok), for the hub's own tests.
    pub(crate) fn set_accounts_for_tests(&self, accounts: Vec<AccountView>) {
        *self.accounts.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::from(accounts);
    }
}

/// A key minted again within this long of the last is not minted again
/// for a refusal: the refusal came from a turn on the one before, or the
/// provider refuses every key, and minting would only go round.
pub const MINTED_LATELY_MS: Millis = 60_000;

/// The least wait before a key is minted again after a mint that failed
/// for now, doubling with each failure in a row up to
/// [`MINT_BACKOFF_MOST_MS`]: as a broker's lease is leased again
/// (`grants::RENEW_BACKOFF_MS`), so a provider that is down never holds up
/// the grants' upkeep, which looks at every grant out in turn.
pub const MINT_BACKOFF_MS: Millis = 60_000;
pub const MINT_BACKOFF_MOST_MS: Millis = 8 * 60_000;

/// What [`Feed`] keeps of the keys it mints.
#[derive(Default)]
struct MintState {
    /// By credential name: not minted again before then, and how many
    /// mints in a row failed.
    backoff: Mutex<HashMap<String, (Millis, u32)>>,
    /// By credential name: the version of it whose mint was refused for
    /// good (or gave no new key), and why. Never minted again at that
    /// version; a version kept anew (signed in again) mints again.
    refused: Mutex<HashMap<String, (u64, String)>>,
    on_new_key: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl MintState {
    /// When `credential` may be minted again, where that is after `now`.
    fn waiting(&self, credential: &str, now: Millis) -> Option<Millis> {
        self.backoff.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(credential).map(|(until, _)| *until).filter(|until| *until > now)
    }

    /// A mint of `credential` failed for now: the wait it earned.
    fn failed(&self, credential: &str, now: Millis) -> Millis {
        let mut all = self.backoff.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let failures = all.get(credential).map_or(0, |(_, n)| *n);
        let wait = MINT_BACKOFF_MS.saturating_mul(1 << failures.min(8)).min(MINT_BACKOFF_MOST_MS);
        all.insert(credential.to_owned(), (now + wait, failures.saturating_add(1)));
        wait
    }

    fn cleared(&self, credential: &str) {
        self.backoff.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(credential);
    }

    /// A mint of `credential` at `version` was refused for good, or gave no
    /// new key (`why`): not minted again at that version.
    fn refused(&self, credential: &str, version: u64, why: &str) {
        self.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(credential.to_owned(), (version, why.to_owned()));
    }

    /// Why `credential` is not minted again at `version`, where its mint
    /// was refused at that very version. One refused at another version
    /// (kept anew since) is forgotten.
    fn refused_at(&self, credential: &str, version: u64) -> Option<String> {
        let mut all = self.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match all.get(credential) {
            Some((at, why)) if *at == version => Some(why.clone()),
            Some(_) => {
                all.remove(credential);
                None
            }
            None => None,
        }
    }

    /// A new key of `credential` was kept: whatever refusal is forgotten.
    fn forgive(&self, credential: &str) {
        self.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(credential);
    }

    /// Lets go of the refusals of credential names no account names now.
    fn prune(&self, accounts: &[AccountView]) {
        self.refused.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|name, _| accounts.iter().any(|a| a.credential == *name));
    }
}

/// Whether the key minted with `held` is to be minted again by `now`: none
/// held or usable, or it lapses within `within_ms`, but never sooner than
/// half its life (a key that lives for minutes is not minted again on
/// every look).
pub(crate) fn key_due(held: &Held, now: Millis, within_ms: Millis) -> bool {
    if held.usable_key(now).is_none() {
        return true;
    }
    let Some(at) = held.key_expires_at else { return false };
    let half = held.key_minted_at_ms.map_or(within_ms, |minted| ((at - minted) / 2).max(0));
    at - now < within_ms.min(half)
}

/// The provider of a held sign-in whose token is traded for an API key at
/// the hub (Muse Code's), where it is one.
fn minting(held: &Held, account: &AccountView) -> Option<Arc<crate::providers::Descriptor>> {
    let providers = crate::providers::registry();
    let descriptor = held.provider.as_deref().and_then(|p| providers.find(p)).or_else(|| providers.find(&account.provider))?;
    descriptor.mint_url().is_some().then_some(descriptor)
}

/// Whether `account` is a view of a pill-router whose model endpoints take
/// no key: a key account of pill-router's, which the hub made, sending none.
fn keyless_pill_router(account: &AccountView) -> bool {
    account.kind == AccountKind::Key && account.key_in == Some(pill_proto::KeyIn::None) && account.provider == pill_proto::api::PILL_ROUTER_PROVIDER
}

/// Why pill-router's key is not handed on: the one kept was given for
/// another address than the account's.
pub(crate) const PILL_ROUTER_KEY_ELSEWHERE: &str = "pill-router's key was given for another address: if pill-router was not just changed, paste its key again in Settings → Harnesses → pill-router";

impl Feed {
    /// Waits until no change of pill-router's key and address is under way
    /// ([`Keys::pill_router_change`]), where `account` sends that key, and
    /// holds one off while what this gives is held.
    async fn settled(&self, account: &AccountView) -> Option<tokio::sync::RwLockReadGuard<'_, ()>> {
        if account.credential != pill_proto::api::PILL_ROUTER_SECRET_NAME {
            return None;
        }
        Some(self.keys.pill_router_change.read().await)
    }

    /// The secret under the account's credential name, and its version.
    fn kept(&self, account: &AccountView) -> Result<(String, u64), CredentialError> {
        // Leased from the grant broker: nothing is held to read or renew,
        // and that is never a sign-in needed (`Later` asks nobody to sign in).
        if account.leased {
            return Err(CredentialError::Later(format!("`{}` is leased from pill-router's grant broker: the hub holds no credential of it", account.name)));
        }
        if account.credential.trim().is_empty() {
            return Err(CredentialError::SignIn(match account.kind {
                AccountKind::Key => "the account names no key".into(),
                AccountKind::SignIn => "the account has not been signed in yet: sign in and paste what the provider shows".into(),
            }));
        }
        // pill-router's: only where it was given for the address this
        // account is reached at, never by its name alone. One given for
        // another is a change being taken up (or cut short), never a sign-in
        // needed.
        let kept = if account.credential == pill_proto::api::PILL_ROUTER_SECRET_NAME {
            match self.keys.try_pill_router_key(&account.address) {
                Ok(PillRouterKey::WrongAddress) => return Err(CredentialError::Later(PILL_ROUTER_KEY_ELSEWHERE.into())),
                Ok(PillRouterKey::Found((key, version))) => Ok(Some((key.to_string(), version))),
                Ok(PillRouterKey::Missing) => Ok(None),
                Err(why) => Err(why),
            }
        } else {
            self.keys.try_secret(&account.credential)
        };
        // One kept that does not open is logged for the operator, and the
        // member is told so: never passed off as nothing kept, and never
        // with the store's own words or a value.
        match kept {
            Ok(Some(secret)) => Ok(secret),
            Ok(None) => Err(CredentialError::SignIn(format!("nothing is kept under the name `{}`", account.credential))),
            Err(why) => {
                eprintln!("pill-hub: {why}");
                Err(CredentialError::SignIn(format!("the secret kept under `{}` could not be read: name the account's credential otherwise", account.credential)))
            }
        }
    }

    /// The sign-in kept under the account's credential name, and its
    /// version: never one held for another provider than the account's
    /// (however the account came to name it), whose token would go to the
    /// account's provider. One that names no provider (kept before it was
    /// noted, a bare token) is the account's.
    fn kept_held(&self, account: &AccountView) -> Result<(Held, u64), CredentialError> {
        let (value, version) = self.kept(account)?;
        Ok((Self::held_for(account, &value)?, version))
    }

    /// What is kept under the account's credential name, read as a sign-in
    /// it may send ([`Feed::kept_held`]). Shared with the readers that go
    /// without the gateway's feed ([`crate::decisions::kept_credential`]).
    pub(crate) fn held_for(account: &AccountView, value: &str) -> Result<Held, CredentialError> {
        let held = Held::from_secret(value);
        if Held::is_held(value) {
            if let Some(theirs) = held.provider.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                if !crate::signed_in::provider_matches(theirs, &account.provider) {
                    return Err(CredentialError::SignIn(format!(
                        "`{}` holds {}: sign in again",
                        account.credential,
                        crate::signed_in::foreign_sign_in(theirs, &account.provider)
                    )));
                }
            }
        }
        Ok(held)
    }

    /// A key account's credential: its key. `newer_than` is the version
    /// that was refused. Never a sign-in the hub holds: its tokens would go
    /// wherever the key account's address says, whatever let the account
    /// name it.
    fn key(&self, account: &AccountView, newer_than: Option<u64>) -> Result<Credential, CredentialError> {
        // A view of a pill-router whose model endpoints take no key: nothing
        // is sent (`KeyIn::None`), so there is nothing to read. Refused once
        // (it asks for a key after all), there is no newer one to try: the
        // member is told to add one, and the request never goes round.
        if keyless_pill_router(account) {
            if newer_than.is_some() {
                return Err(CredentialError::SignIn("pill-router requires an API key — add one in Settings → Harnesses".into()));
            }
            return Ok(Credential { secret: Secret::new(String::new()), version: 1, expires_at: None, account_id: None, project: None });
        }
        let (value, version) = self.kept(account)?;
        if Held::is_held(&value) {
            return Err(CredentialError::SignIn(format!("`{}` holds a sign-in: a key account names a key", account.credential)));
        }
        match newer_than {
            Some(stale) if version <= stale => Err(CredentialError::SignIn("its key was refused, and no newer one has been put in its place".into())),
            _ => Ok(Credential { secret: Secret::new(value), version, expires_at: None, account_id: None, project: None }),
        }
    }

    /// A held sign-in as the gateway is given it. It is told when the
    /// token lapses only if it can be renewed here: one that cannot is
    /// used to the end, and refused after.
    fn held(held: &Held, version: u64) -> Credential {
        Credential {
            secret: Secret::new(held.access.clone()),
            version,
            expires_at: held.expires_at.filter(|_| held.renewable()),
            account_id: held.account_id.clone(),
            project: held.project.clone(),
        }
    }

    /// The lock one credential name's renewals take turns on.
    fn renewing(&self, name: &str) -> Arc<tokio::sync::Mutex<Option<(u64, Millis)>>> {
        let mut all = self.renewing.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.entry(name.to_owned()).or_default().clone()
    }

    /// Renews a held sign-in at its provider and keeps the renewal as a
    /// newer version. `refused` says the provider refused `version`, rather
    /// than it lapsing. One renewal runs for a credential at a time: one
    /// that waited its turn takes what the one before kept. A sign-in put in
    /// its place meanwhile wins, and the renewal is kept only over the
    /// version it renewed.
    async fn renew(&self, account: &AccountView, version: u64, refused: bool) -> Result<Credential, CredentialError> {
        let turn = self.renewing(&account.credential);
        let mut last = turn.lock().await;
        // Whatever was kept while this one waited.
        let (held, kept) = self.kept_held(account)?;
        if kept != version && (refused || !held.lapsed(self.clock.now())) {
            return Ok(Self::held(&held, kept));
        }
        if !held.renewable() {
            let lapsed = held.lapsed(self.clock.now());
            return Err(CredentialError::SignIn(format!(
                "{}, and {}: sign in again",
                if lapsed { "its token has lapsed" } else { "its token was refused" },
                held.why_not_renewable()
            )));
        }
        // Renewed a moment ago, and refused at once: renewing again would
        // only go round.
        if refused && matches!(*last, Some((renewed, at)) if renewed == kept && self.clock.now() - at < RENEWED_LATELY_MS) {
            return Err(CredentialError::SignIn("its provider refused a token it had just renewed: sign in again".into()));
        }
        // Never while a move copies the hub, nor once it has moved: a refresh
        // token is good once, and the copy holds this one.
        self.keys.stays().map_err(|why| CredentialError::Later(format!("its sign-in is not renewed now: {why}")))?;
        let fresh = match self.renewer.renew(&held, self.clock.now()).await {
            Ok(fresh) => fresh,
            Err(Unrenewed::Refused(why)) => {
                // Signed in again, or renewed elsewhere, while this one
                // asked: that one stands.
                if let Ok((now_held, now_kept)) = self.kept_held(account) {
                    if now_kept != kept {
                        return Ok(Self::held(&now_held, now_kept));
                    }
                }
                return Err(CredentialError::SignIn(format!("{RENEWAL_REFUSED} ({why}): sign in again")));
            }
            Err(Unrenewed::Later(why)) => return Err(CredentialError::Later(format!("its sign-in could not be renewed now: {why}"))),
        };
        let now = self.clock.now();
        match self.keys.write(|keys| keys.put_secret_if(&account.credential, &fresh.to_secret(), kept, now)).await {
            Ok(Some(newer)) => {
                *last = Some((newer, now));
                Ok(Self::held(&fresh, newer))
            }
            // Put in its place meanwhile: that one stands.
            Ok(None) => {
                let (now_held, now_kept) = self.kept_held(account)?;
                Ok(Self::held(&now_held, now_kept))
            }
            Err(err) => Err(CredentialError::Later(format!("its renewed sign-in could not be kept: {err}"))),
        }
    }

    /// A sign-in account's credential, from what the hub holds for it.
    /// `newer_than` is the version that was refused or is about to lapse.
    fn signed_in<'a>(&'a self, account: &'a AccountView, newer_than: Option<u64>) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async move {
            let (held, version) = self.kept_held(account)?;
            match newer_than {
                // A newer one was kept since: a member signed in again, or
                // another renewal won.
                Some(stale) if version > stale => Ok(Self::held(&held, version)),
                // Refused while it had a while left: the provider would not
                // take it. Close to lapsing, it is renewed ahead of time.
                Some(_) => {
                    let refused = held.expires_at.is_none_or(|at| at - self.clock.now() > RENEWED_LATELY_MS * 2);
                    self.renew(account, version, refused).await
                }
                None if held.lapsed(self.clock.now()) => self.renew(account, version, false).await,
                None => Ok(Self::held(&held, version)),
            }
        })
    }
}

impl Credentials for Feed {
    fn current<'a>(&'a self, account: &'a AccountView) -> Fut<'a, Result<Credential, CredentialError>> {
        match account.kind {
            AccountKind::Key => Box::pin(async move {
                let _unchanging = self.settled(account).await;
                self.key(account, None)
            }),
            AccountKind::SignIn => self.signed_in(account, None),
        }
    }

    fn refresh<'a>(&'a self, account: &'a AccountView, stale: &'a Credential) -> Fut<'a, Result<Credential, CredentialError>> {
        match account.kind {
            AccountKind::Key => Box::pin(async move {
                let _unchanging = self.settled(account).await;
                self.key(account, Some(stale.version))
            }),
            AccountKind::SignIn => self.signed_in(account, Some(stale.version)),
        }
    }
}

impl Secrets for Feed {
    fn get(&self, name: &str) -> Option<Secret> {
        self.keys.secret(name).map(|(value, _)| Secret::new(value))
    }
}

impl Reports for Feed {
    fn model_state(&self, model: &str, state: &ModelState) {
        self.models.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(model.to_owned(), state.clone());
        let _ = self.tell.send(Tell::Model { model: model.to_owned(), state: state.clone(), at: self.clock.now() });
    }

    fn arriving(&self, so_far: &Arriving) {
        let arrives = Arrives {
            account: so_far.account.clone(),
            model: so_far.model.clone(),
            bytes: so_far.bytes,
            pieces: so_far.pieces,
            for_ms: so_far.for_ms,
            at: self.clock.now(),
        };
        self.arriving.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(so_far.thread.clone(), arrives);
    }

    fn worker_replaced(&self, worker: usize, stuck_for_ms: u64) {
        self.replaced.fetch_add(1, Ordering::Relaxed);
        let _ = self.tell.send(Tell::Replaced { worker, stuck_for_ms, at: self.clock.now() });
    }

    fn quota_stale(&self, account: &str) {
        let _ = self.upkeep(Upkeep::QuotaStale(account.to_owned()));
    }
}

impl Usage for Feed {
    fn write(&self, batch: &[RequestRecord]) {
        self.requests.write(batch, self.clock.now());
    }

    fn lost(&self, count: u64) {
        self.requests.lost(count);
    }
}

// --------------------------------------------------------------- the process

/// How the gateway's process is kept.
#[derive(Clone, Debug)]
pub struct Keeping {
    /// The gateway's program.
    pub program: PathBuf,
    /// The hub's folder: the link's socket, the setup and the log are here.
    pub data: PathBuf,
    /// Where it takes model requests. Port 0: a free port, chosen once and
    /// kept for the hub's later lives.
    pub listen: String,
    /// More of the gateway's own settings, as a JSON object in a file:
    /// its waits, its picker's set times, certificates it trusts.
    pub more: Option<PathBuf>,
    /// The most a gateway found running from another program file than
    /// `program` is now is given to finish what is under way before it is
    /// stopped ([`DRAIN_MOST`]).
    pub drain_most: Duration,
    /// The most such a gateway is left as it is while the hub runs on
    /// probation after an update ([`PROBATION_MOST`]).
    pub probation_most: Duration,
    /// How a kept port found taken is looked at again before it is given up
    /// for another ([`PORT_RETRY`]).
    pub port_retry: PortRetry,
}

impl Keeping {
    /// Whether the port is the hub's to choose, and to change: none is named.
    fn picks_port(&self) -> bool {
        self.listen.parse::<SocketAddr>().is_ok_and(|at| at.port() == 0)
    }
}

/// How often, and how far apart, a kept port is looked at before it is
/// taken for another program's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortRetry {
    /// Looks in all; at least one is made.
    pub looks: u32,
    /// The wait between two of them.
    pub every: Duration,
}

/// A port taken only for a moment (it is one the system hands out, so
/// another program's outgoing connection may be given it) is waited for
/// this long, 0.8 s in all, before the gateway is moved off it.
#[cfg(not(windows))]
pub const PORT_RETRY: PortRetry = PortRetry { looks: 5, every: Duration::from_millis(200) };
/// As elsewhere, and for longer, 4 s in all: on Windows the gateway has its
/// port to itself (`SO_EXCLUSIVEADDRUSE`, [`pill_gateway::server::listen`]),
/// and a port held so cannot be bound again once its listener is closed
/// until the connections it accepted are inactive: what they were still
/// sent is taken in, and their callers have closed too. A slow caller of a
/// gateway just stopped is no reason to move the next one.
#[cfg(windows)]
pub const PORT_RETRY: PortRetry = PortRetry { looks: 21, every: Duration::from_millis(200) };
/// Left at the first look: for a port a gateway just said it could not have
/// ([`leave_taken_port`]).
const ONE_LOOK: PortRetry = PortRetry { looks: 1, every: Duration::ZERO };

pub const LINK_SOCKET: &str = "gateway.sock";
pub const SETUP_FILE: &str = "gateway.json";
pub const PID_FILE: &str = "gateway.pid";
pub const LOG_FILE: &str = "gateway.log";
pub const ADDRESS_FILE: &str = "models.addr";
/// The loopback address a gateway on one non-loopback IP also listens on,
/// where the same port there is taken by something else: chosen once, kept.
pub const TUNNEL_ADDRESS_FILE: &str = "models-tunnel.addr";
pub const SPOOL_FILE: &str = "gateway.spool";
/// Which program file the running gateway was started from: its process id
/// and the file's identity as it was just before the start.
pub const PROGRAM_FILE: &str = "gateway.program";
/// The next [`PROGRAM_FILE`], until it is whole and renamed into its place.
/// A snapshot never carries a `.partial`.
const PROGRAM_PARTIAL: &str = "gateway.program.partial";

/// How long after a look that takes a process still there for another
/// than the gateway a second one is made: a look may fail of one that is
/// there (this process out of files, say).
const LOOK_AGAIN: Duration = Duration::from_millis(125);
/// How long after a gateway was started again for a loopback port for cloud
/// sandboxes ([`lost_loopback`]) it may be again, or after none could be had:
/// twice as long each time it still has none, up to [`LOOPBACK_AGAIN_MOST`].
const LOOPBACK_AGAIN: Duration = Duration::from_secs(60);
const LOOPBACK_AGAIN_MOST: Duration = Duration::from_secs(60 * 60);

/// The most a gateway running an older program file than the one on disk is
/// given to finish the answers under way (a gateway that drains), before it
/// is stopped all the same and the answers left are cut.
pub const DRAIN_MOST: Duration = Duration::from_secs(120);
/// How long a hub waits for an earlier gateway to say hello on its link, to
/// learn whether it drains. Its link is tried again every second at most.
const HELLO_WAIT: Duration = Duration::from_secs(5);
/// How long a gateway told to stop is given to be gone. What comes after is
/// the caller's: [`recycle`] kills it then, [`stop_pid`] leaves it be.
const STOP_WAIT: Duration = Duration::from_secs(10);
/// How long one that was killed is waited for.
const KILL_WAIT: Duration = Duration::from_secs(2);
/// The watchdog's file of an update on probation, under the hub's folder:
/// while it is there, the hub that runs may yet be rolled back.
pub const PENDING_FILE: &str = "upgrade/pending.json";
/// The `stage` of [`PENDING_FILE`] in which the watchdog has seen the new
/// hub through its own probation and watches the gateway's replacement:
/// a gateway on another program file may be replaced now. Any other stage,
/// or none (a watchdog from before the stages), is the hub's own probation.
pub const PENDING_STAGE_GATEWAY: &str = "gateway";

/// Whether an update's probation ([`PENDING_FILE`] at `pending`) still holds
/// a gateway on another program file as it is: the file is there and its
/// `stage` is not [`PENDING_STAGE_GATEWAY`]. One that cannot be read, or
/// read whole, holds (a watchdog writes it whole, by a rename); one that is
/// not there does not.
pub(crate) fn probation_holds(pending: &Path) -> bool {
    match std::fs::read(pending) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes).map_or(true, |p| p["stage"] != PENDING_STAGE_GATEWAY),
        Err(err) => err.kind() != std::io::ErrorKind::NotFound,
    }
}

/// Whether the watchdog knows an update's probation ([`PENDING_FILE`] at
/// `pending`) to have started a gateway, now or before a reload, a stop or a
/// restart of its own: its `stage` is [`PENDING_STAGE_GATEWAY`], or it says
/// `gateway_entered` (that stage was entered, or a hub said in its own stage
/// that it had started a replacement already). A gateway on the program file
/// on disk may then be that one, not yet seen to come up: it is watched as a
/// replacement is. One started before the watchdog asked is known by its
/// record ([`awaits_hello`]).
pub(crate) fn pending_gateway_entered(pending: &Path) -> bool {
    std::fs::read(pending)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|p| p["stage"] == PENDING_STAGE_GATEWAY || p["gateway_entered"] == true)
}

/// Which update is on probation ([`PENDING_FILE`] at `pending`): when it
/// began (`at`), which the watchdog keeps through every reload and restart.
/// None: no update is, or its file does not say.
fn pending_at(pending: &Path) -> Option<i64> {
    serde_json::from_slice::<serde_json::Value>(&std::fs::read(pending).ok()?).ok()?["at"].as_i64()
}

/// Where the replacement of a gateway on another program file is, as
/// `/healthz` says it to anyone (`gateway_upgrade`): a word, never a
/// process, a path or an error. The watchdog reads it to see an update
/// through the gateway's replacement and roll it back if that fails.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Upgrade {
    /// Nothing to replace: the gateway runs the program file on disk, or
    /// there is none.
    #[default]
    None,
    /// One found running is being looked at, or one on another program
    /// file is left as it is while the hub is on probation.
    Waiting,
    /// That one is making way: it drains, or is stopped.
    Draining,
    /// One started from the file on disk in its place has not said hello
    /// on the link yet.
    Starting,
    /// It has.
    Ready,
    /// It is in trouble: it never said hello, keeps exiting or cannot be
    /// started.
    Degraded,
}

impl Upgrade {
    pub fn name(self) -> &'static str {
        match self {
            Upgrade::None => "none",
            Upgrade::Waiting => "waiting",
            Upgrade::Draining => "draining",
            Upgrade::Starting => "starting",
            Upgrade::Ready => "ready",
            Upgrade::Degraded => "degraded",
        }
    }
}

/// The keeper whose gateway a hub's `/healthz` speaks for
/// ([`Kept::spoken_for`]): that hub's own, never another's in the same
/// process. The default speaks for none. It keeps no keeper alive.
#[derive(Clone, Debug, Default)]
pub struct SpokenFor(std::sync::Weak<Mutex<Process>>);

impl SpokenFor {
    /// Where the gateway's replacement is ([`Upgrade`]): [`Upgrade::None`]
    /// with no gateway kept, or its keeper gone.
    pub fn upgrade_now(&self) -> Upgrade {
        self.0.upgrade().map_or(Upgrade::None, |process| process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade())
    }
}

/// The most a gateway on another program file is left as it is while an
/// update is on probation. Probation is over in well under this.
pub const PROBATION_MOST: Duration = Duration::from_secs(600);
/// How long a gateway started in place of one on another program file has
/// to say hello on the link before the keeper says it is in trouble.
const REPLACEMENT_HELLO: Duration = Duration::from_secs(30);
/// How many times in a row such a gateway may exit before it ran well
/// before the keeper says it is in trouble.
const REPLACEMENT_EXITS: u32 = 3;

/// The gateway's log is begun again when it is this large; one older log is
/// kept beside it.
const LOG_MOST: u64 = 4 * 1024 * 1024;

/// The first wait before a gateway that exited is started again, and the
/// longest. A gateway that ran for a minute starts from the first again.
const AGAIN_FIRST: Duration = Duration::from_millis(100);
const AGAIN_MOST: Duration = Duration::from_secs(5);
const RAN_WELL: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Process {
    pid: Option<u32>,
    /// Times the hub started it.
    starts: u64,
    /// It was running when the hub started, and was taken as it was.
    adopted: bool,
    /// How it last exited.
    last_exit: Option<String>,
    /// Times a gateway found running from another program file than the
    /// one on disk was stopped, and one started from the file on disk.
    recycled: u64,
    /// Why the last one was.
    last_recycle: Option<String>,
    /// The gateway running now runs another program file than the one on
    /// disk, and is to be replaced (it waits for probation, or drains).
    stale: Option<String>,
    /// A gateway was started in place of one on another program file, or as
    /// this hub's first while an update is on probation, and has not yet run
    /// well: watched for trouble.
    replacing: bool,
    /// Times in a row that gateway exited before it ran well, or could not
    /// be started.
    quick_exits: u32,
    /// One of them did start, and exited before it ran well or said no hello
    /// in time: a hello alone does not end that trouble, as it does that of
    /// starts that failed ([`Process::heard_hello`]).
    ran_badly: bool,
    /// What went wrong with it, while it is so.
    recycle_degraded: Option<String>,
    /// Where replacing a gateway on another program file is; trouble
    /// (`recycle_degraded`) is said over it ([`Process::upgrade`]).
    upgrade: Upgrade,
}

impl Process {
    fn upgrade(&self) -> Upgrade {
        match self.recycle_degraded {
            Some(_) => Upgrade::Degraded,
            None => self.upgrade,
        }
    }

    /// Its trouble is over, or a gateway is watched anew: nothing is held
    /// against it.
    fn trouble_over(&mut self) {
        self.quick_exits = 0;
        self.ran_badly = false;
        self.recycle_degraded = None;
    }

    /// The gateway watched said hello. Where all that went wrong before was
    /// that it could not be started, it could now, and that is over: true
    /// when it had been said to be in trouble for it. Any other trouble
    /// stays until one runs well.
    fn heard_hello(&mut self) -> bool {
        self.upgrade = Upgrade::Ready;
        if self.ran_badly {
            return false;
        }
        let was = self.recycle_degraded.is_some();
        self.trouble_over();
        was
    }

    /// The gateway exited, and is to be started again. Where it is watched,
    /// an exit before it ran well is counted against it, and one after ends
    /// the watch. Says what the trouble is, when it is in trouble for this.
    fn exited(&mut self, exit: &str, ran_well: bool) -> Option<String> {
        self.pid = None;
        self.last_exit = Some(exit.to_owned());
        if !self.replacing {
            return None;
        }
        if ran_well {
            self.replacing = false;
            self.trouble_over();
            return None;
        }
        self.quick_exits += 1;
        self.ran_badly = true;
        if self.quick_exits < REPLACEMENT_EXITS {
            return None;
        }
        let why = format!("the gateway started from the new program file exited {} times in a row before it ran well (last: {exit})", self.quick_exits);
        self.recycle_degraded = Some(why.clone());
        Some(why)
    }
}

/// What the keeper says about the gateway. No secret.
#[derive(Clone, Debug, Serialize)]
pub struct KeptView {
    /// Where model requests are taken.
    pub address: String,
    /// Where on this machine's loopback it takes them too: what cloud
    /// sandboxes' tunnelled requests are sent to. None: they cannot be.
    pub tunnel_address: Option<String>,
    pub pid: Option<u32>,
    pub starts: u64,
    pub adopted: bool,
    pub last_exit: Option<String>,
    /// Times a gateway running an older program file than the one on disk
    /// was replaced by one started from it.
    pub recycled: u64,
    pub last_recycle: Option<String>,
    /// The running gateway runs another program file than the one on disk
    /// and is to be replaced: why, while it is so.
    pub stale: Option<String>,
    /// The gateway started in its place is in trouble (it never said hello,
    /// or keeps exiting): what, until it runs well. Or it could not be
    /// started: until one says hello.
    pub recycle_degraded: Option<String>,
    /// Where replacing a gateway on another program file is: what
    /// `/healthz` says as `gateway_upgrade`.
    pub upgrade: Upgrade,
    pub link: HubLinkView,
    /// The addresses the gateway was to listen on where it could, and
    /// could not, as it last said.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed_optional: Vec<FailedListener>,
    /// Why cloud sandboxes' tunnelled requests are not sent to
    /// [`KeptView::tunnel_address`] now, while they are not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_error: Option<String>,
}

/// Told whether cloud sandboxes' tunnelled model requests may go to the
/// gateway, and where: `Ok(base)`, or why not.
type OnTunnel = Arc<dyn Fn(Result<String, String>) + Send + Sync>;
/// Told where the gateway takes model requests.
type OnAddress = Arc<dyn Fn(SocketAddr) + Send + Sync>;
/// Told where on loopback cloud sandboxes' tunnelled requests go, if anywhere.
type OnTunnelAddress = Arc<dyn Fn(Option<SocketAddr>) + Send + Sync>;
/// Whether anything needs the gateway's loopback listener now
/// ([`Kept::loopback_needed_when`]).
type LoopbackNeeded = Box<dyn Fn() -> bool + Send + Sync>;

/// Where the gateway is to listen, and whether cloud sandboxes' tunnelled
/// model requests may go to it now, by what it last said of where it does.
struct TunnelState {
    /// See [`Kept::address`].
    address: SocketAddr,
    /// See [`Kept::tunnel_address`].
    tunnel: Option<SocketAddr>,
    /// `Ok("http://<loopback>:<port>")`, or why not. Never `Ok` before the
    /// gateway has said it listens there ([`tunnel_status_of`]).
    status: Result<String, String>,
    /// What the gateway said it could not listen on, where it could not.
    failed_optional: Vec<FailedListener>,
    /// The gateway running now is about to be told to stop: whatever it
    /// says of where it listens is no longer heard ([`Listens::going`]).
    going: bool,
    /// Not before then is a gateway without its loopback listener started
    /// again for it ([`LoopbackAgain::at`], once one was tried): it stands
    /// though one has it meanwhile, since the next to lose it waits as long.
    loopback_retry_at: Option<Instant>,
    /// Told each time the gateway says where it listens.
    observers: Vec<OnTunnel>,
    /// Told each time the gateway is moved to another address.
    address_observers: Vec<OnAddress>,
    /// Told each time its loopback address is another, or none.
    tunnel_observers: Vec<OnTunnelAddress>,
}

/// [`TunnelState`], and who is told of it.
struct Listens {
    /// Never held while an observer is told.
    state: Mutex<TunnelState>,
    /// Held while observers are told ([`Listens::tell`]), so they are told
    /// one at a time and in order. Taken before `state`, never after.
    notify: Mutex<()>,
    /// Whether anything needs the loopback listener now, once that can be
    /// asked ([`Kept::loopback_needed_when`]).
    needed: std::sync::OnceLock<LoopbackNeeded>,
    /// What is taken for the answer until then.
    needed_unasked: bool,
    /// For [`lost_loopback`] to look again: the gateway said where it
    /// listens, or something may need the loopback listener now.
    look: tokio::sync::Notify,
}

impl Listens {
    /// A gateway to listen at `address`, that has not said it does yet.
    /// `needed_unasked`: whether its loopback listener is taken to be needed
    /// while nothing says ([`Listens::needs_loopback`]).
    fn new(address: SocketAddr, tunnel: Option<SocketAddr>, needed_unasked: bool) -> Listens {
        Listens {
            state: Mutex::new(TunnelState {
                address,
                tunnel,
                status: tunnel_status_of(address, tunnel, &BoundListeners::default()),
                failed_optional: Vec::new(),
                going: false,
                loopback_retry_at: None,
                observers: Vec::new(),
                address_observers: Vec::new(),
                tunnel_observers: Vec::new(),
            }),
            notify: Mutex::new(()),
            needed: std::sync::OnceLock::new(),
            needed_unasked,
            look: tokio::sync::Notify::new(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, TunnelState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn address(&self) -> SocketAddr {
        self.state().address
    }

    /// Changes the state with `change`, then tells every observer how it is
    /// now: where the gateway is, and where on loopback, each if that
    /// changed, then the tunnel's status. Observers are told one at a time
    /// and in order (`notify` is held throughout), with `state` let go of
    /// first: an observer may read the keeper (`Kept::tunnel_status`,
    /// `Kept::view`), but must not add an observer
    /// (`Kept::on_tunnel_status`, `Kept::on_address`,
    /// `Kept::on_tunnel_address`).
    fn tell(&self, change: impl FnOnce(&mut TunnelState)) {
        let _one = self.notify.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (address, tunnel, status, observers, moved, tunnel_moved) = {
            let mut state = self.state();
            let before = (state.address, state.tunnel);
            change(&mut state);
            let moved = if state.address == before.0 { Vec::new() } else { state.address_observers.clone() };
            let tunnel_moved = if state.tunnel == before.1 { Vec::new() } else { state.tunnel_observers.clone() };
            (state.address, state.tunnel, state.status.clone(), state.observers.clone(), moved, tunnel_moved)
        };
        for observer in &moved {
            observer(address);
        }
        for observer in &tunnel_moved {
            observer(tunnel);
        }
        for observer in &observers {
            observer(status.clone());
        }
    }

    /// The gateway said it listens on `bound` alone; with none, it is gone,
    /// or has not said. One that is going is not heard.
    fn heard(&self, bound: BoundListeners) {
        self.tell(|state| {
            let bound = if state.going { BoundListeners::default() } else { bound };
            state.status = tunnel_status_of(state.address, state.tunnel, &bound);
            // Said loudly where sandboxes are told (`SandboxLinks::set_tunnel`).
            state.failed_optional = bound.failed_optional;
        });
        self.look.notify_one();
    }

    /// Whether the gateway, on one non-loopback IP ([`on_one_ip`]), is
    /// without the loopback listener cloud sandboxes need: it said it could
    /// not have it, or none could be had for it as it was started.
    fn lacks_loopback(&self) -> bool {
        let state = self.state();
        on_one_ip(state.address) && !state.going && state.tunnel.is_none_or(|at| state.failed_optional.iter().any(|failed| failed.addr == at))
    }

    /// Whether one was tried so lately that the next is held back still,
    /// needed or not ([`lost_loopback`]).
    fn loopback_held_back(&self) -> bool {
        self.state().loopback_retry_at.is_some_and(|at| Instant::now() < at)
    }

    /// Whether anything needs the loopback listener now. Asked with none of
    /// the keeper's state locked.
    fn needs_loopback(&self) -> bool {
        self.needed.get().map_or(self.needed_unasked, |needed| needed())
    }

    /// The gateway is about to be told to stop: nothing is sent to it from
    /// now on. It lets go of its port before its process and its link end,
    /// and one from before gateways said so as they stop would be sent
    /// requests until then. Nor is it heard if it says again meanwhile (its
    /// link made anew, say), until another is started
    /// ([`Listens::starting`]).
    fn going(&self) {
        self.state().going = true;
        self.heard(BoundListeners::default());
    }

    /// Another gateway is about to be started: what it says is heard.
    fn starting(&self) {
        self.state().going = false;
    }

    /// The gateway is to listen elsewhere from its next start on: nothing
    /// is sent there until it says it does.
    fn moved(&self, address: SocketAddr, tunnel: Option<SocketAddr>) {
        self.tell(|state| {
            state.address = address;
            state.tunnel = tunnel;
            state.status = tunnel_status_of(address, tunnel, &BoundListeners::default());
            state.failed_optional = Vec::new();
        });
    }
}

/// The gateway's process and the link to it.
pub struct Kept {
    feed: Arc<Feed>,
    link: Arc<HubLink>,
    /// The hub's folder, where the gateway's setup and process id are.
    data: PathBuf,
    /// See [`Kept::address`] and [`Kept::on_tunnel_status`].
    listens: Arc<Listens>,
    process: Arc<Mutex<Process>>,
    stopping: Arc<AtomicBool>,
    /// The hub's start failed: a gateway the keeper starts from now on is
    /// stopped at once (see [`Kept::abandon`]).
    abandoned: Arc<AtomicBool>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

/// What stops the gateway at once (it writes out what it recorded first),
/// and what kills it.
#[cfg(unix)]
const TERMINATE: libc::c_int = libc::SIGTERM;
#[cfg(unix)]
const KILL: libc::c_int = libc::SIGKILL;

/// Windows has no signals: [`tell`] maps these. Nor a drain: a gateway on
/// Windows never says it drains (`pill_gateway::link::FEATURES`), so this
/// is never sent.
#[cfg(windows)]
const DRAIN_SIGNAL: i32 = -1;
#[cfg(windows)]
const TERMINATE: i32 = 15;
#[cfg(windows)]
const KILL: i32 = 9;

/// The gateway's program, as Windows names a running process's image.
#[cfg(windows)]
const GATEWAY_IMAGE: &str = "pill-gateway.exe";

#[cfg(windows)]
fn private(path: &Path, text: &str) -> Result<(), String> {
    crate::win_os::write_private(path, text).map_err(|err| format!("{}: {err}", path.display()))
}

#[cfg(unix)]
fn private(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|err| format!("{}: {err}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|err| format!("{}: {err}", path.display()))
}

/// The address the gateway listens on: as it is set, with a free port
/// chosen once and kept where none is named.
///
/// A kept port another program has taken since is given up for a new one,
/// kept in its place ([`another_port`]), once it was looked at a few times
/// ([`still_taken`]): the gateway does not start without this address, and
/// would exit and be started again on it for as long as it is taken. One
/// held by `held`, the gateway that is running now, stays. So does one that
/// cannot be bound for another reason (its IP is not up yet, as a tailnet's
/// may not be while the machine starts): no other port would do better, and
/// the gateway is started again until it can. A port that is named is never
/// changed. One lost later, while the hub runs, is left the same way
/// ([`leave_taken_port`]).
fn address(keeping: &Keeping, held: &dyn Fn(SocketAddr) -> bool) -> Result<SocketAddr, String> {
    let wanted: SocketAddr = keeping.listen.parse().map_err(|_| format!("`{}` is not an address to listen on", keeping.listen))?;
    if wanted.port() != 0 {
        return Ok(wanted);
    }
    let kept = keeping.data.join(ADDRESS_FILE);
    let before = std::fs::read_to_string(&kept).ok().and_then(|text| text.trim().parse::<SocketAddr>().ok()).filter(|before| before.ip() == wanted.ip());
    match before {
        Some(before) if held(before) || !still_taken(before, keeping.port_retry) => Ok(before),
        Some(before) => Ok(another_port(&keeping.data, before)?.unwrap_or(before)),
        None => {
            let free = listen(wanted).and_then(|listener| listener.local_addr()).map_err(|err| format!("{wanted}: {err}"))?;
            private(&kept, &free.to_string())?;
            Ok(free)
        }
    }
}

/// A free port on the IP of `before`, which another program has, kept in
/// its place. None where no other could be had: said loudly.
fn another_port(data: &Path, before: SocketAddr) -> Result<Option<SocketAddr>, String> {
    let Some(free) = free_port_beside(before) else { return Ok(None) };
    private(&data.join(ADDRESS_FILE), &free.to_string())?;
    say_moved(before, free);
    Ok(Some(free))
}

/// A free port on the IP of `before`, which another program has. None where
/// no other could be had: said loudly.
fn free_port_beside(before: SocketAddr) -> Option<SocketAddr> {
    listen(SocketAddr::new(before.ip(), 0))
        .and_then(|listener| listener.local_addr())
        .inspect_err(|err| eprintln!("pill-hub: WARNING: {before} is taken by another program, and no other port could be had ({err}): there are no model requests until it is let go of"))
        .ok()
}

fn say_moved(before: SocketAddr, free: SocketAddr) {
    eprintln!("pill-hub: {before} is taken by another program: the gateway takes model requests at {free} from now on");
}

/// Whether a socket listening on a wildcard (`0.0.0.0`, `[::]`) has its
/// family's loopback on its port to itself. On Linux it does: neither can
/// be bound while the other is. So it does on Windows, where the gateway has
/// its addresses to itself (`SO_EXCLUSIVEADDRUSE`,
/// [`pill_gateway::server::listen`]): a second listener of its own on
/// loopback would be refused there. On macOS both can, whichever came first,
/// and a connection to loopback goes to the socket bound there: a gateway on
/// the wildcard alone would not know that another program is sent what is
/// meant for it.
const WILDCARD_HAS_LOOPBACK: bool = cfg!(any(target_os = "linux", windows));

/// Whether a gateway at `address` is on one IP that takes no loopback
/// connection: the only kind given a loopback port of its own to choose.
fn on_one_ip(address: SocketAddr) -> bool {
    !address.ip().is_loopback() && !address.ip().is_unspecified()
}

/// The addresses a gateway listening at `at` must have to itself: with
/// `at`, the loopback address on its port where `at` is a wildcard that
/// does not have it (`wildcard_has_loopback`: [`WILDCARD_HAS_LOOPBACK`]).
fn its_own(at: SocketAddr, wildcard_has_loopback: bool) -> Vec<SocketAddr> {
    let mut all = vec![at];
    if at.ip().is_unspecified() && !wildcard_has_loopback {
        all.push(SocketAddr::new(crate::gateway_tunnel::loopback_of(at.ip()), at.port()));
    }
    all
}

/// Whether another program has `at`, so that no gateway could listen there,
/// or one that did would not be sent what is meant for it ([`its_own`]).
/// Windows says a port it set aside for another use is not permitted, and
/// may say so of one another program has.
///
/// Looked at as the gateway itself listens ([`pill_gateway::server::listen`]),
/// here and wherever a port is chosen for it: on Windows a socket that does
/// not ask for the address to itself may have a wildcard beside another
/// program's listener on one IP, where the gateway may not.
fn taken(at: SocketAddr) -> bool {
    use std::io::ErrorKind::{AddrInUse, PermissionDenied};
    its_own(at, WILDCARD_HAS_LOOPBACK).into_iter().any(|at| listen(at).is_err_and(|err| matches!(err.kind(), AddrInUse | PermissionDenied)))
}

/// Whether `at` is [`taken`] each time it is looked at, as `retry` says: a
/// connection that had the port for a moment is no reason to leave it.
/// Waits between looks, so only where it is taken.
fn still_taken(at: SocketAddr, retry: PortRetry) -> bool {
    for look in 0..retry.looks.max(1) {
        if look > 0 {
            std::thread::sleep(retry.every);
        }
        if !taken(at) {
            return false;
        }
    }
    true
}

/// Where the gateway listens, and the loopback address on this machine that
/// cloud sandboxes' tunnelled model requests are sent to
/// ([`crate::gateway_tunnel`], which takes nothing but loopback).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listening {
    /// Where it must listen: it does not start without these.
    listen: Vec<SocketAddr>,
    /// Where it listens too where it can: the loopback listener beside one
    /// non-loopback IP, or beside a wildcard that does not have loopback to
    /// itself ([`WILDCARD_HAS_LOOPBACK`]). One another program has taken is passed over, and
    /// the gateway serves on `listen` all the same; sandboxes are then sent
    /// nothing there ([`Kept::on_tunnel_status`]).
    listen_optional: Vec<SocketAddr>,
    tunnel: Option<SocketAddr>,
}

/// The listeners for a gateway at `address`:
/// - on loopback, that alone, which is the tunnel's too;
/// - on a wildcard (`0.0.0.0`, `[::]`) on Linux and Windows, that alone: it takes
///   loopback connections already, and a loopback listener on the same port
///   beside it would not bind. The tunnel goes to the same family's
///   loopback;
/// - on a wildcard elsewhere, a second listener, optional, on the same
///   family's loopback and port: another program could have it beside the
///   wildcard, and would be sent the tunnel's requests
///   ([`WILDCARD_HAS_LOOPBACK`]);
/// - on one other IP, which takes no loopback connection, a second
///   listener, optional, on the same family's loopback: the same port where it is
///   free (or held by `held`, the gateway that is running now), else one
///   chosen once and kept in [`TUNNEL_ADDRESS_FILE`]. A kept one the
///   running gateway already listens on stays, even once the same port
///   is free again: moving it would restart the gateway for nothing.
///
/// None for the tunnel where no loopback port could be had: said loudly,
/// and the gateway still listens where it was asked to.
fn listening(data: &Path, address: SocketAddr, held: &dyn Fn(SocketAddr) -> bool) -> Listening {
    listening_where(data, address, held, WILDCARD_HAS_LOOPBACK)
}

/// [`listening`], on a system where a wildcard has loopback to itself or not.
fn listening_where(data: &Path, address: SocketAddr, held: &dyn Fn(SocketAddr) -> bool, wildcard_has_loopback: bool) -> Listening {
    let ip = address.ip();
    if ip.is_loopback() {
        return Listening { listen: vec![address], listen_optional: Vec::new(), tunnel: Some(address) };
    }
    let loopback = crate::gateway_tunnel::loopback_of(ip);
    if ip.is_unspecified() {
        let listen_optional = its_own(address, wildcard_has_loopback).split_off(1);
        return Listening { listen: vec![address], listen_optional, tunnel: Some(SocketAddr::new(loopback, address.port())) };
    }
    let usable = |at: SocketAddr| held(at) || listen(at).is_ok();
    let same = SocketAddr::new(loopback, address.port());
    let kept_at = data.join(TUNNEL_ADDRESS_FILE);
    let kept = std::fs::read_to_string(&kept_at).ok().and_then(|text| text.trim().parse::<SocketAddr>().ok()).filter(|at| at.ip() == loopback && at.port() != 0);
    let tunnel = if let Some(at) = kept.filter(|at| *at != same && held(*at)) {
        Some(at)
    } else if usable(same) {
        Some(same)
    } else {
        match kept.filter(|at| usable(*at)) {
            Some(at) => Some(at),
            None => match listen(SocketAddr::new(loopback, 0)).and_then(|listener| listener.local_addr()) {
                Ok(free) => {
                    eprintln!("pill-hub: {same} is taken by another program: the gateway also listens on {free} for cloud sandboxes' model requests");
                    if let Err(why) = private(&kept_at, &free.to_string()) {
                        eprintln!("pill-hub: where the gateway listens for cloud sandboxes could not be kept, and may change at the next start: {why}");
                    }
                    Some(free)
                }
                Err(err) => {
                    eprintln!("pill-hub: WARNING: the gateway listens on {address} alone, and no port on {loopback} could be had beside it ({err}): threads in cloud sandboxes will have no model access");
                    None
                }
            },
        }
    };
    Listening { listen: vec![address], listen_optional: tunnel.into_iter().collect(), tunnel }
}

/// Where the setup a gateway was started with has it listen, as written:
/// its own addresses (`listen`) and those it listens on where it can
/// (`listen_optional`), together. A gateway of a hub from before the two
/// were told apart has both among its own, and is the same. None where
/// there is no such setup or it says nothing of it.
fn listened(setup: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(setup).ok()?;
    let value = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    let listen = value["gateway"]["listen"].as_array()?;
    let optional = value["gateway"]["listen_optional"].as_array().map(Vec::as_slice).unwrap_or_default();
    listen.iter().chain(optional).map(|at| at.as_str().map(str::to_owned)).collect()
}

/// What sandboxes' tunnelled model requests may be sent to, by what the
/// gateway said of where it listens (`bound`): `tunnel`, the loopback
/// address it is to take them on, and only once it said it listens there.
/// Until it has, and once it is gone, another program may have that port,
/// and would be sent a thread's token. Only `tunnel` is looked at, and only
/// where it is loopback: nothing the gateway says of another address sends
/// a request anywhere.
fn tunnel_status_of(address: SocketAddr, tunnel: Option<SocketAddr>, bound: &BoundListeners) -> Result<String, String> {
    let Some(at) = tunnel else {
        return Err(format!("the hub's gateway listens on {address} and on no loopback address"));
    };
    if !at.ip().is_loopback() {
        return Err(format!("the gateway's listener for sandboxes, {at}, is not on loopback"));
    }
    if let Some(failed) = bound.failed_optional.iter().find(|failed| failed.addr == at) {
        return Err(format!("the gateway could not listen on {at} ({}): another program may hold it, and is sent nothing; the gateway serves on {address} all the same", failed.error));
    }
    if bound.addrs.iter().any(|has| covers(*has, at, WILDCARD_HAS_LOOPBACK)) {
        return Ok(format!("http://{at}"));
    }
    Err(format!("the gateway has not said it listens on {at}: nothing is sent there until it does"))
}

/// Whether a socket listening on `has` is sure to be the one that takes
/// connections to `at`: the same address, or a wildcard of its family on
/// its port, where that keeps any other socket from binding `at`
/// (`wildcard_has_loopback`: [`WILDCARD_HAS_LOOPBACK`]).
fn covers(has: SocketAddr, at: SocketAddr, wildcard_has_loopback: bool) -> bool {
    has == at || (wildcard_has_loopback && has.ip().is_unspecified() && has.port() == at.port() && has.is_ipv4() == at.is_ipv4())
}

/// Whether the gateway running now, listening on `listen`, holds `at`:
/// that address itself, or a wildcard that has it ([`covers`]).
fn held_by(listen: &[String], at: SocketAddr) -> bool {
    listen
        .iter()
        .filter_map(|was| was.parse::<SocketAddr>().ok())
        .any(|was| covers(was, at, WILDCARD_HAS_LOOPBACK))
}

/// Whether two lists of listeners are the same, in any order.
fn same_listeners(a: &[String], b: &[String]) -> bool {
    let set = |list: &[String]| list.iter().map(|at| at.parse::<SocketAddr>().map(|at| at.to_string()).unwrap_or_else(|_| at.clone())).collect::<std::collections::BTreeSet<_>>();
    set(a) == set(b)
}

/// Writes the gateway's setup: where it listens and where the hub is.
/// Everything else it asks for over the link, so the file holds no account
/// and no key.
fn write_setup(keeping: &Keeping, at: &Listening) -> Result<(), String> {
    let mut gateway = match &keeping.more {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
            serde_json::from_str::<serde_json::Value>(&text).map_err(|err| format!("{}: {err}", path.display()))?
        }
        None => json!({}),
    };
    let Some(settings) = gateway.as_object_mut() else {
        return Err("the gateway's own settings are a JSON object".into());
    };
    settings.insert("listen".into(), json!(at.listen));
    if at.listen_optional.is_empty() {
        settings.remove("listen_optional");
    } else {
        settings.insert("listen_optional".into(), json!(at.listen_optional));
    }
    // Records the hub has not taken yet are kept in a file as well, so a
    // gateway that is killed sends them when it is back.
    let link = json!({ "path": keeping.data.join(LINK_SOCKET), "spool": keeping.data.join(SPOOL_FILE) });
    private(&keeping.data.join(SETUP_FILE), &json!({ "gateway": gateway, "link": link }).to_string())
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 sends nothing; it asks only whether the process is there.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    crate::win_os::is_alive(pid)
}

/// The certificates the gateway's own settings trust besides the system's.
pub(crate) fn trusted_of(settings: Option<&Path>) -> Vec<PathBuf> {
    let Some(path) = settings else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(settings) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    settings["trusted_certificates"]
        .as_array()
        .map(|paths| paths.iter().filter_map(|path| path.as_str()).map(PathBuf::from).collect())
        .unwrap_or_default()
}

/// Whether a process is the gateway this hub's setup started, and is still
/// running. A process that has exited and has not been collected yet has no
/// command any more, and is not.
#[cfg(unix)]
fn is_ours(pid: u32, setup: &Path) -> bool {
    if !alive(pid) {
        return false;
    }
    #[cfg(test)]
    if tests::misread(pid) {
        return false;
    }
    let wanted = setup.to_string_lossy();
    // Where the system shows a process's command as a file, that is read.
    if Path::new("/proc/self/cmdline").exists() {
        return std::fs::read(format!("/proc/{pid}/cmdline"))
            .is_ok_and(|command| String::from_utf8_lossy(&command).split('\0').any(|word| word == wanted));
    }
    let Ok(out) = std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "command="]).output() else { return false };
    String::from_utf8_lossy(&out.stdout).contains(&*wanted)
}

/// Whether a process is the gateway this hub's setup started, and is still
/// running: on Windows, one running `pill-gateway.exe` whose command line
/// names `setup` (`NtQueryInformationProcess`, as `pill-watchdog` reads
/// it), as Unix reads `/proc/<pid>/cmdline`. Another program in that id, or
/// another Pill's gateway, is not ours.
#[cfg(windows)]
fn is_ours(pid: u32, setup: &Path) -> bool {
    crate::win_os::is_process_of(pid, GATEWAY_IMAGE, &setup.to_string_lossy())
}

/// [`is_ours`], looked at again after `wait` where the process is there and
/// is taken for another. Waits only then.
fn is_ours_looked_at_twice(pid: u32, setup: &Path, wait: Duration) -> bool {
    if is_ours(pid, setup) {
        return true;
    }
    if !alive(pid) {
        return false;
    }
    std::thread::sleep(wait);
    is_ours(pid, setup)
}

/// Tells a gateway to stop, the way a service manager does. `true` when one
/// was running. Used by `pill-hub gateway stop`.
pub fn stop_process(data: &Path) -> Result<bool, String> {
    let pid_file = data.join(PID_FILE);
    let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|text| text.trim().parse::<u32>().ok()) else {
        return Ok(false);
    };
    stop_pid(data, pid)
}

/// Tells the gateway running as `pid` to stop, when it is the one this
/// hub's setup started, and waits a while for it to go. `true` when it was
/// running.
fn stop_pid(data: &Path, pid: u32) -> Result<bool, String> {
    let setup = data.join(SETUP_FILE);
    // The files are removed only while they still name that process: a
    // running hub starts another gateway, and writes its own there.
    let forget = || forget_pid(data, pid);
    if !is_ours(pid, &setup) {
        forget();
        return Ok(false);
    }
    #[cfg(unix)]
    // SAFETY: a signal to a process that was just seen to be the gateway.
    if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } != 0 {
        return Err(format!("the gateway (process {pid}) could not be told to stop"));
    }
    // A CTRL_BREAK reaches it on this console (its group's leader, seen to
    // be the gateway just now); else it is terminated, still this setup's
    // gateway, checked through the handle that ends it.
    #[cfg(windows)]
    if !crate::win_os::send_ctrl_break(pid) && !crate::win_os::terminate_if_ours(pid, GATEWAY_IMAGE, &setup.to_string_lossy()) {
        return Err(format!("the gateway (process {pid}) could not be told to stop"));
    }
    let until = Instant::now() + STOP_WAIT;
    while is_ours(pid, &setup) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    forget();
    Ok(true)
}

/// The process id file and the program record are removed, each only while
/// it still names `pid`: a running hub starts another gateway, and writes
/// its own there.
fn forget_pid(data: &Path, pid: u32) {
    let pid_file = data.join(PID_FILE);
    if std::fs::read_to_string(&pid_file).is_ok_and(|text| text.trim() == pid.to_string()) {
        let _ = std::fs::remove_file(&pid_file);
    }
    let program_file = data.join(PROGRAM_FILE);
    if read_program_record(&program_file).is_some_and(|record| record.pid == pid) {
        let _ = std::fs::remove_file(&program_file);
    }
}

/// What tells one program file from another: the device and inode it is
/// (an update puts a new file in place by a rename, so a new build is a new
/// inode), its size and the time it was written; and, where it was read,
/// what it holds (SHA-256), so a release that puts the same build in place
/// again is known for the same program. Read through a link to the file it
/// names, as a process runs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ProgramId {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
    mtime_nsec: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
}

impl ProgramId {
    /// The file's identity, with no look at what it holds. On Windows its
    /// volume and file index stand for the device and inode, and its last
    /// write (100 ns ticks) for the time.
    #[cfg(windows)]
    fn of(path: &Path) -> Option<ProgramId> {
        let info = crate::win_os::FileInfo::following(path).ok()?;
        Some(ProgramId { dev: u64::from(info.volume_serial), ino: info.file_index, size: info.size, mtime: info.modified as i64, mtime_nsec: 0, sha256: None })
    }

    /// The file's identity, with no look at what it holds.
    #[cfg(unix)]
    fn of(path: &Path) -> Option<ProgramId> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(path).ok()?;
        Some(ProgramId { dev: meta.dev(), ino: meta.ino(), size: meta.len(), mtime: meta.mtime(), mtime_nsec: meta.mtime_nsec(), sha256: None })
    }

    /// The file's identity and what it holds.
    fn read(path: &Path) -> Option<ProgramId> {
        let mut id = ProgramId::of(path)?;
        id.sha256 = sha256_of(path);
        Some(id)
    }

    /// The same file, as it was: nothing it holds needs reading.
    fn same_file(&self, other: &ProgramId) -> bool {
        (self.dev, self.ino, self.size, self.mtime, self.mtime_nsec) == (other.dev, other.ino, other.size, other.mtime, other.mtime_nsec)
    }
}

/// What a file holds, as a SHA-256 in hex, read a piece at a time.
fn sha256_of(path: &Path) -> Option<String> {
    use sha2::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut hash = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hash.update(&buf[..n]),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(crate::keys::hex(&hash.finalize()))
}

/// The program file a gateway was started from, as the hub that started it
/// wrote down ([`PROGRAM_FILE`]).
#[derive(Debug, Serialize, Deserialize)]
struct ProgramRecord {
    pid: u32,
    program: ProgramId,
    /// It was started as a replacement on an update's probation, and has
    /// not said hello on the link yet: which update ([`pending_at`]), so one
    /// left from an earlier update says nothing about a later one, which
    /// never replaced this gateway. None: it said hello, or was not started
    /// so (or by a hub from before this).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    awaiting_hello: Option<i64>,
}

fn read_program_record(path: &Path) -> Option<ProgramRecord> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Writes down that the gateway running as `pid` runs `program`, and the
/// update it is still to say hello for, if any. Whole, by a rename: a full
/// disk or a hub that dies meanwhile leaves what was written before. Not
/// flushed to disk: no gateway outlives a power cut for it to tell of.
fn write_program_record(data: &Path, pid: u32, program: ProgramId, awaiting_hello: Option<i64>) -> Result<(), String> {
    let record = serde_json::to_string(&ProgramRecord { pid, program, awaiting_hello }).map_err(|err| err.to_string())?;
    let file = data.join(PROGRAM_FILE);
    // On Windows `private` puts it in place by a rename itself.
    if cfg!(windows) {
        return private(&file, &record);
    }
    let partial = data.join(PROGRAM_PARTIAL);
    private(&partial, &record)
        .and_then(|()| std::fs::rename(&partial, &file).map_err(|err| format!("{}: {err}", file.display())))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })
}

/// Whether the gateway running as `pid` was started as a replacement by the
/// update on probation now (`pending`), and has not said hello since: a hub
/// that reloads before the watchdog asks it leaves this for the next one.
fn awaits_hello(data: &Path, pid: u32, pending: &Path) -> bool {
    read_program_record(&data.join(PROGRAM_FILE))
        .filter(|record| record.pid == pid)
        .and_then(|record| record.awaiting_hello)
        .is_some_and(|at| pending_at(pending) == Some(at))
}

/// Writes down that the gateway running as `pid` has said hello.
fn said_hello(data: &Path, pid: u32) {
    let Some(record) = read_program_record(&data.join(PROGRAM_FILE)).filter(|record| record.pid == pid && record.awaiting_hello.is_some()) else { return };
    if let Err(why) = write_program_record(data, pid, record.program, None) {
        eprintln!("pill-hub: that the gateway (process {pid}) said hello could not be written down: {why}");
    }
}

/// Whether the gateway running as `pid` runs the program file on disk now.
#[derive(Debug, PartialEq, Eq)]
enum Runs {
    /// The file on disk now, or one that holds the same.
    Current,
    /// Another file: one an update moved aside (`pill-gateway.prev`),
    /// replaced or removed, or one a rollback took away. Says which, as it
    /// is known.
    Other(String),
    /// It cannot be told: it is taken as it is.
    Unknown(String),
}

/// Whether the gateway running as `pid` runs `program` as it is on disk
/// now. Reads files, and may read the whole program: run off the runtime.
///
/// What the hub that started it wrote down is read first, on every system:
/// the same file is current at once; another file is current only if it
/// holds the same (a release that put the same build in place again), and
/// the record then names the file on disk. A gateway started by a hub from
/// before that is asked of the system (`/proc/<pid>/exe` on Linux, which
/// reaches the file it runs even renamed or removed; on macOS where the
/// system says that file is now), and once it is seen to be current, the
/// record is written so later hubs need not ask.
fn runs(data: &Path, pid: u32, program: &Path) -> Runs {
    let Some(on_disk) = ProgramId::of(program) else {
        return Runs::Unknown(format!("{} cannot be read", program.display()));
    };
    if let Some(record) = read_program_record(&data.join(PROGRAM_FILE)).filter(|record| record.pid == pid) {
        if record.program.same_file(&on_disk) {
            return Runs::Current;
        }
        let Some(held) = record.program.sha256.as_deref() else {
            return Runs::Other("the file that was there before it was replaced".into());
        };
        return match ProgramId::read(program) {
            Some(now) if now.sha256.as_deref() == Some(held) => {
                eprintln!("pill-hub: {} was put in place again with the same build: the gateway (process {pid}) runs it already", program.display());
                if let Err(why) = write_program_record(data, pid, now, record.awaiting_hello) {
                    eprintln!("pill-hub: which program file the gateway runs could not be written down: {why}");
                }
                Runs::Current
            }
            _ => Runs::Other("the file that was there before it was replaced".into()),
        };
    }
    let said = runs_as_the_system_says(pid, program, &on_disk);
    if said == Runs::Current {
        if let Some(now) = ProgramId::read(program) {
            if let Err(why) = write_program_record(data, pid, now, None) {
                eprintln!("pill-hub: which program file the gateway runs could not be written down: {why}");
            }
        }
    }
    said
}

/// Whether two files hold the same, read whole.
fn same_content(a: &Path, b: &Path) -> bool {
    matches!((sha256_of(a), sha256_of(b)), (Some(a), Some(b)) if a == b)
}

#[cfg(target_os = "linux")]
fn runs_as_the_system_says(pid: u32, program: &Path, on_disk: &ProgramId) -> Runs {
    let exe = PathBuf::from(format!("/proc/{pid}/exe"));
    let Some(running) = ProgramId::of(&exe) else {
        return Runs::Unknown(format!("{} cannot be read", exe.display()));
    };
    if running.same_file(on_disk) || same_content(&exe, program) {
        return Runs::Current;
    }
    let named = std::fs::read_link(&exe).map(|path| path.display().to_string()).unwrap_or_else(|_| "another file".into());
    Runs::Other(named)
}

#[cfg(target_os = "macos")]
fn runs_as_the_system_says(pid: u32, program: &Path, on_disk: &ProgramId) -> Runs {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as it is said to be, and only read up
    // to the length the call gives back.
    let len = unsafe { libc::proc_pidpath(pid as libc::c_int, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if len <= 0 {
        // The system says so of a process whose program file was removed;
        // this one was just seen to be the gateway.
        if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT) {
            return Runs::Other("its program file, which was removed".into());
        }
        return Runs::Unknown(format!("where process {pid} runs from cannot be read"));
    }
    buf.truncate(len as usize);
    let running = PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(buf));
    // A file renamed after it started is said under its new name (an
    // update's `pill-gateway.prev`). One put in place of it by a rename may
    // still be said under the old name: then it is taken as current, as
    // before; every gateway a hub starts from now on is told by its record.
    let same_name = std::fs::canonicalize(program).is_ok_and(|real| real == running);
    if same_name && ProgramId::of(&running).is_some_and(|id| id.same_file(on_disk)) {
        return Runs::Current;
    }
    // Under another name and holding the same: the same build.
    if !same_name && same_content(&running, program) {
        return Runs::Current;
    }
    Runs::Other(running.display().to_string())
}

/// Windows says where a process's program is (`QueryFullProcessImageNameW`).
#[cfg(windows)]
fn runs_as_the_system_says(pid: u32, program: &Path, on_disk: &ProgramId) -> Runs {
    let Some(running) = crate::win_os::process_image_path(pid) else {
        return Runs::Unknown(format!("where process {pid} runs from cannot be read"));
    };
    if ProgramId::of(&running).is_some_and(|id| id.same_file(on_disk)) || same_content(&running, program) {
        return Runs::Current;
    }
    Runs::Other(running.display().to_string())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn runs_as_the_system_says(_pid: u32, _program: &Path, _on_disk: &ProgramId) -> Runs {
    Runs::Unknown("this system does not say which file a process runs".into())
}

impl Kept {
    /// Serves the link, writes the gateway's setup and keeps its process
    /// running from now on. One without its loopback listener is started
    /// again for it ([`lost_loopback`]) whoever needs it, until
    /// [`Kept::loopback_needed_when`] says when it is needed.
    pub fn start(keeping: Keeping, feed: Arc<Feed>) -> Result<Arc<Kept>, String> {
        Kept::start_with(keeping, feed, true)
    }

    /// [`Kept::start`], but no gateway is started again for its loopback
    /// listener before [`Kept::loopback_needed_when`] is told when it is
    /// needed: for a hub, which has a gateway before it has what needs it.
    pub fn start_until_needed(keeping: Keeping, feed: Arc<Feed>) -> Result<Arc<Kept>, String> {
        Kept::start_with(keeping, feed, false)
    }

    fn start_with(keeping: Keeping, feed: Arc<Feed>, needed_unasked: bool) -> Result<Arc<Kept>, String> {
        let setup = keeping.data.join(SETUP_FILE);
        // The gateway of an earlier start, if one is running, and where the
        // setup it was started with has it listen: read before the setup
        // is written again.
        let earlier = std::fs::read_to_string(keeping.data.join(PID_FILE)).ok().and_then(|text| text.trim().parse::<u32>().ok());
        let said = earlier.and_then(|_| listened(&setup));
        // Looked at twice: one misread as gone would have its own port taken
        // for another program's, and the hub moved off it.
        let running = earlier.filter(|pid| is_ours_looked_at_twice(*pid, &setup, LOOK_AGAIN));
        let before = running.and(said.clone());
        // A port it listens on now is its, not another program's. That is
        // what its setup says, not that it has it: a gateway binds only
        // once a hub has welcomed it, so one a hub that stopped had just
        // started may yet find the port taken. It exits then, and the
        // keeper moves the next one ([`leave_taken_port`]); sandboxes are
        // sent nothing before one says it listens.
        let held = |at: SocketAddr| before.as_deref().is_some_and(|listen| held_by(listen, at));
        // One running whose setup does not say where it listens is taken as
        // it is, so the kept port is taken for its.
        let unsaid = running.is_some() && before.is_none();
        let address = address(&keeping, &|at| unsaid || held(at))?;
        // Where none could be had, `listening` said why, and the hub says
        // that sandboxes have no model access as it starts them.
        let at = listening(&keeping.data, address, &held);
        let wanted: Vec<String> = at.listen.iter().chain(&at.listen_optional).map(SocketAddr::to_string).collect();
        // Running, but listening elsewhere than it now must (a hub from
        // before the loopback listener, or `--models-listen` changed): it
        // is stopped and started again, never taken as it is. One that
        // listens on the same addresses, its own and optional told apart or
        // not (a hub from before they were), is taken as it is. One
        // that was not seen to be the gateway here, twice, is told of too:
        // its port was not held for it above, so should the keeper see that
        // it is the gateway after all, it may listen where nobody is sent.
        let stale = match (earlier, &said) {
            (Some(pid), Some(was)) if !same_listeners(was, &wanted) => Some(Stale { pid, was: was.join(", "), now: wanted.join(", ") }),
            (Some(pid), None) if running.is_none() => Some(Stale { pid, was: "an address that is not known".into(), now: wanted.join(", ") }),
            _ => None,
        };
        let socket = keeping.data.join(LINK_SOCKET);
        let six = Six {
            threads: feed.clone(),
            accounts: feed.clone(),
            credentials: feed.clone(),
            secrets: feed.clone(),
            reports: feed.clone(),
            usage: feed.clone(),
        };
        let link = Arc::new(HubLink::serve(&socket, six).map_err(|err| format!("{}: {err}", socket.display()))?);
        // Where cloud sandboxes' tunnelled requests go, as the gateway says
        // where it listens: nowhere until it says it has its loopback
        // address, nor once it is gone (another program may take the port),
        // and there again once one started again says so.
        let listens = Arc::new(Listens::new(address, at.tunnel, needed_unasked));
        {
            let listens = listens.clone();
            link.on_listeners(move |bound| listens.heard(bound));
        }
        write_setup(&keeping, &at)?;

        let process = Arc::new(Mutex::new(Process::default()));
        let stopping = Arc::new(AtomicBool::new(false));
        let abandoned = Arc::new(AtomicBool::new(false));
        let data = keeping.data.clone();
        let task = tokio::spawn(keep(keeping, setup, stale, link.clone(), listens.clone(), process.clone(), stopping.clone(), abandoned.clone()));
        Ok(Arc::new(Kept { feed, link, data, listens, process, stopping, abandoned, task: Mutex::new(Some(task)) }))
    }

    /// Where model requests are taken. Another port once the kept one was
    /// taken by another program while no gateway had it ([`Kept::on_address`]).
    pub fn address(&self) -> SocketAddr {
        self.listens.address()
    }

    /// Where on this machine's loopback the gateway takes model requests
    /// too: the address itself where it is loopback, the same family's
    /// loopback where it is a wildcard, else a second listener's. What
    /// cloud sandboxes' tunnelled requests go to. None: no loopback port
    /// could be had, and they cannot reach it.
    pub fn tunnel_address(&self) -> Option<SocketAddr> {
        self.listens.state().tunnel
    }

    /// Whether cloud sandboxes' tunnelled model requests may be sent to the
    /// gateway now: `Ok("http://<loopback>:<port>")`, or why not. Until the
    /// gateway says it listens there, while it says it could not, and once
    /// it is gone, requests are sent nowhere.
    pub fn tunnel_status(&self) -> Result<String, String> {
        self.listens.state().status.clone()
    }

    /// Whether the gateway takes sandboxes' requests on loopback, or is to
    /// once it is up: an error of [`Kept::tunnel_status`] is then only for
    /// now. Not where it has no loopback address, or said it could not
    /// listen there.
    pub fn tunnel_expected(&self) -> bool {
        let state = self.listens.state();
        state.tunnel.is_some_and(|at| !state.failed_optional.iter().any(|failed| failed.addr == at))
    }

    /// `f` is told [`Kept::tunnel_status`] now, and again each time the
    /// gateway says where it listens. Called one at a time, in order, with
    /// none of the keeper's state locked: `f` may read the keeper, but must
    /// not add an observer.
    pub fn on_tunnel_status(&self, f: impl Fn(Result<String, String>) + Send + Sync + 'static) {
        let f: OnTunnel = Arc::new(f);
        let _one = self.listens.notify.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let status = {
            let mut state = self.listens.state();
            state.observers.push(f.clone());
            state.status.clone()
        };
        f(status);
    }

    /// `f` is told [`Kept::address`] now, and again each time the gateway is
    /// moved to another. Called as [`Kept::on_tunnel_status`]'s is.
    pub fn on_address(&self, f: impl Fn(SocketAddr) + Send + Sync + 'static) {
        let f: OnAddress = Arc::new(f);
        let _one = self.listens.notify.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let address = {
            let mut state = self.listens.state();
            state.address_observers.push(f.clone());
            state.address
        };
        f(address);
    }

    /// `f` is told [`Kept::tunnel_address`] now, and again each time it is
    /// another, or none: with [`Kept::address`], or alone where the gateway
    /// is on one IP and only its loopback port was taken. Called as
    /// [`Kept::on_tunnel_status`]'s is.
    pub fn on_tunnel_address(&self, f: impl Fn(Option<SocketAddr>) + Send + Sync + 'static) {
        let f: OnTunnelAddress = Arc::new(f);
        let _one = self.listens.notify.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let tunnel = {
            let mut state = self.listens.state();
            state.tunnel_observers.push(f.clone());
            state.tunnel
        };
        f(tunnel);
    }

    /// The gateway's loopback listener is needed only while `needed` says
    /// so: a running gateway without it is started again for it then alone
    /// ([`lost_loopback`]), since that cuts the answers under way where the
    /// gateway cannot drain (Windows). Set once; asked now, and again at
    /// each [`Kept::loopback_may_be_needed`], with none of the keeper's
    /// state locked. It must not wait long: it is asked on the runtime.
    pub fn loopback_needed_when(&self, needed: impl Fn() -> bool + Send + Sync + 'static) {
        let _ = self.listens.needed.set(Box::new(needed));
        self.listens.look.notify_one();
    }

    /// Something that needs the gateway's loopback listener may be there
    /// now: whether it is needed is asked again. Cheap, and called with any
    /// lock held.
    pub fn loopback_may_be_needed(&self) {
        self.listens.look.notify_one();
    }

    /// Whether the gateway runs without its loopback listener only because
    /// nothing needs it now ([`lost_loopback`]): it is started again for one
    /// as soon as something does. Not while one tried lately holds the next
    /// back, which something that needs it would wait out. Asks what
    /// [`Kept::loopback_needed_when`] was given, with none of the keeper's
    /// state locked.
    pub(crate) fn loopback_deferred_until_needed(&self) -> bool {
        self.listens.lacks_loopback() && !self.listens.loopback_held_back() && !self.listens.needs_loopback()
    }

    /// The gateway is to be at `address`, and on loopback at `tunnel`, from
    /// now on, as where the port it had was taken.
    #[cfg(all(test, unix))]
    pub(crate) fn moved_for_tests(&self, address: SocketAddr, tunnel: Option<SocketAddr>) {
        self.listens.moved(address, tunnel);
    }

    /// What answers the gateway.
    pub fn feed(&self) -> &Arc<Feed> {
        &self.feed
    }

    /// The record's accounts changed: the gateway is sent them as they are.
    pub async fn accounts_changed(&self, record: &Record) {
        if self.feed.reread(record).await {
            self.link.accounts_changed();
        }
    }

    /// What a model request with a thread's token is answered has changed:
    /// a turn of the thread began or ended. The gateway lets go of what it
    /// held of the token and asks when it next sees it. Called once the
    /// change is in what the gateway is answered from.
    pub fn ask_again(&self, thread: &ThreadId) {
        self.link.ask_again(thread);
    }

    /// A system job's seat is gone: here and at the gateway, what it was
    /// bound to is forgotten, and its token ends as an ended thread's does
    /// (the gateway lets go of its binding, made or on its way, too), so
    /// nothing is left behind of one system job.
    pub fn ephemeral_gone(&self, thread: &ThreadId) {
        self.feed.bound.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(thread);
        self.link.thread_ended(thread);
    }

    /// A thread is gone from the record (removed): as an archived one, its
    /// token ends at the gateway, and what it was bound to is forgotten.
    pub fn thread_gone(&self, thread: &ThreadId) {
        self.feed.bound.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(thread);
        self.link.thread_ended(thread);
    }

    /// A thread's row changed. `asks` says that what a model request with
    /// its token is answered changed with it.
    pub fn thread_changed(&self, row: &Thread, asks: bool) {
        if row.state == ThreadState::Archived {
            self.feed.seat(row);
            self.link.thread_ended(&row.id);
            return;
        }
        if asks {
            self.link.ask_again(&row.id);
        }
        // Bound by the hub, not by the gateway: the gateway is told.
        if let Some(account) = self.feed.seat(row) {
            self.link.bound(&row.id, &account);
        }
    }

    pub fn view(&self) -> KeptView {
        // Read under one lock, let go of before the rest is: a guard held in
        // the view's own expression would still be held at a second lock of
        // the same state, which never returns.
        let (address, tunnel, failed_optional, tunnel_error) = {
            let state = self.listens.state();
            (state.address, state.tunnel, state.failed_optional.clone(), state.status.clone().err())
        };
        let process = self.process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        KeptView {
            address: address.to_string(),
            tunnel_address: tunnel.map(|at| at.to_string()),
            pid: process.pid,
            starts: process.starts,
            adopted: process.adopted,
            last_exit: process.last_exit.clone(),
            recycled: process.recycled,
            last_recycle: process.last_recycle.clone(),
            stale: process.stale.clone(),
            recycle_degraded: process.recycle_degraded.clone(),
            upgrade: process.upgrade(),
            link: self.link.view(),
            failed_optional,
            tunnel_error,
        }
    }

    /// This gateway, for the hub's `/healthz` to speak for
    /// ([`crate::front::HubIds::gateway`]).
    pub fn spoken_for(&self) -> SpokenFor {
        SpokenFor(Arc::downgrade(&self.process))
    }

    /// The hub's start failed after the gateway was begun: nothing keeps it
    /// any more, and a gateway this start started is stopped again, so none
    /// is left running with no hub. One found running from an earlier start
    /// (adopted) is left as it is, as [`Kept::stop`] leaves it.
    ///
    /// The keeper may be between starting a gateway and noting its process
    /// id, where aborting it does not reach it: so `abandoned` is set before
    /// the id is read, and the keeper, which notes the id before it looks at
    /// `abandoned`, stops a gateway it started once it sees it set. One of
    /// the two always stops it.
    pub fn abandon(&self) {
        self.abandoned.store(true, Ordering::SeqCst);
        self.stopping.store(true, Ordering::SeqCst);
        if let Some(task) = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            task.abort();
        }
        self.link.stop();
        let (pid, adopted) = {
            let process = self.process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (process.pid, process.adopted)
        };
        if let (Some(pid), false) = (pid, adopted) {
            self.listens.going();
            match stop_pid(&self.data, pid) {
                Ok(true) => eprintln!("pill-hub: the gateway this start began (process {pid}) was stopped again"),
                Ok(false) => {}
                Err(why) => eprintln!("pill-hub: {why}"),
            }
        }
    }

    /// The hub is stopping. The link ends; the gateway's process is left
    /// running, and serves what it knows until a hub is back.
    pub async fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let task = self.task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
        self.link.stop();
    }
}

/// A gateway of an earlier start still running, but listening elsewhere
/// than this start has it listen.
#[derive(Clone, Debug)]
struct Stale {
    pid: u32,
    was: String,
    now: String,
}

/// Keeps a gateway running: the one found running, or one started here, and
/// another whenever that one exits. One found running that is `stale`
/// (listening elsewhere than it now must) is stopped first (killed, when it
/// does not stop in time: it may hold the ports the new one needs), and one
/// started in its place: at once, on an update's probation too, as what the
/// hub set up is where it must listen now.
///
/// One found running is taken as it is when it runs the program file on
/// disk now, or one that holds the same: a hub restarted with nothing new,
/// or a release that put the same gateway in place again, cuts nothing.
/// One that runs another (an update put a new `pill-gateway` in place and
/// the old one aside, or a rollback put the old one back) is replaced by
/// one started from the file on disk, so the gateway runs what was
/// installed with the hub (see [`recycle`]). While an update is on the hub's
/// own probation ([`PENDING_FILE`], [`probation_holds`]) it is left as it
/// is, at most `probation_most`: a hub that is rolled back finds it
/// untouched. Once the watchdog has seen the hub through and moves the
/// probation on to the gateway ([`PENDING_STAGE_GATEWAY`]), or it is over,
/// it is replaced. The one started in its place, and the first one started
/// on an update's probation whatever ran before it, is watched until it runs
/// well, and said to be in trouble (`recycle_degraded`) when it never says
/// hello on the link, keeps exiting or cannot be started. Where all this is
/// ([`Upgrade`]) is what `/healthz` says, for the watchdog to roll the
/// update back by.
///
/// Before a gateway is started again, a port the hub chose that another
/// program took while none had it is left for another ([`leave_taken_port`]).
/// One on one IP that runs without its loopback listener is started again
/// for it, now and then, while something needs it ([`lost_loopback`]).
#[allow(clippy::too_many_arguments)]
async fn keep(keeping: Keeping, setup: PathBuf, stale: Option<Stale>, link: Arc<HubLink>, listens: Arc<Listens>, process: Arc<Mutex<Process>>, stopping: Arc<AtomicBool>, abandoned: Arc<AtomicBool>) {
    let pid_file = keeping.data.join(PID_FILE);
    let pending = keeping.data.join(PENDING_FILE);
    let set = |change: &dyn Fn(&mut Process)| change(&mut process.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    let mut wait = AGAIN_FIRST;
    let mut first = true;
    // One told to go, or taken for gone, that may still be there, and have
    // its port.
    let mut lingering: Option<u32> = None;
    let mut loopback_again = LoopbackAgain { at: Instant::now(), wait: LOOPBACK_AGAIN };
    // The last one made way for one with a loopback listener: said for the
    // next start alone.
    let mut for_loopback = false;
    while !stopping.load(Ordering::Relaxed) {
        // The gateway of an earlier life of the hub, still serving.
        let before = std::fs::read_to_string(&pid_file).ok().and_then(|text| text.trim().parse::<u32>().ok());
        let began = Instant::now();
        let mut found = None;
        if let Some(pid) = before.filter(|_| first) {
            let mut ours = is_ours(pid, &setup);
            if !ours && alive(pid) {
                tokio::time::sleep(LOOK_AGAIN).await;
                ours = is_ours(pid, &setup);
            }
            found = ours.then_some(pid);
        }
        // Nothing ran before the first gateway this keeper starts: not even
        // one stopped now for listening elsewhere.
        let fresh = first && found.is_none();
        // The first gateway this keeper starts, on an update's probation:
        // watched as a replacement is, so the update does not pass before it
        // is seen to come up. None ran before it (the old one drained before
        // this hub looked, or was stopped with the app), or one is stopped
        // now for listening elsewhere: the update's program runs either way.
        let mut watched = fresh && pending.exists();
        if let (Some(pid), Some(stale)) = (found, stale.as_ref().filter(|stale| first && Some(stale.pid) == found)) {
            eprintln!("pill-hub: the gateway of an earlier start (process {pid}) listens on {}, and must listen on {}: it is stopped and started again", stale.was, stale.now);
            listens.going();
            watched = pending.exists();
            if watched {
                set(&|now| now.upgrade = Upgrade::Draining);
            }
            let data = keeping.data.clone();
            match tokio::task::spawn_blocking(move || stop_pid(&data, pid)).await {
                Ok(Ok(_)) => {}
                Ok(Err(why)) => eprintln!("pill-hub: {why}"),
                Err(err) => eprintln!("pill-hub: the earlier gateway (process {pid}) could not be stopped: {err}"),
            }
            // Killed here, not by `stop_pid`: `pill-hub gateway stop` never
            // kills. That gave up on it and forgot its process id, so
            // nothing later would find it.
            match tell(pid, &setup, KILL) {
                Ok(false) => {}
                Ok(true) if gone(pid, &setup, Some(KILL_WAIT)).await => eprintln!("pill-hub: the earlier gateway (process {pid}) did not stop, and was killed"),
                Ok(true) => eprintln!("pill-hub: the earlier gateway (process {pid}) is still there after it was killed: the new one may find its ports taken until it goes"),
                Err(why) => eprintln!("pill-hub: the earlier gateway (process {pid}) did not stop, and could not be killed ({why}): the new one may find its ports taken until it goes"),
            }
            lingering = Some(pid);
            found = None;
        }
        if let Some(pid) = found {
            // Looked at before the hub is healthy: until it is known, the
            // watchdog does not take the update for one with nothing to
            // replace.
            set(&|now| now.upgrade = Upgrade::Waiting);
            let (data, program) = (keeping.data.clone(), keeping.program.clone());
            let said = tokio::task::spawn_blocking(move || runs(&data, pid, &program)).await.unwrap_or_else(|err| Runs::Unknown(err.to_string()));
            // What it is said to be goes from waiting to what is found, once
            // all that tells it was read: never to none in between, which
            // would pass the update.
            match said {
                Runs::Current if pending_gateway_entered(&pending) || awaits_hello(&keeping.data, pid, &pending) => {
                    // The update's gateway, started by the hub before a
                    // reload or a restart of the watchdog, in the gateway's
                    // stage or already in the hub's own: the watchdog has
                    // not seen it come up yet, or it never said hello, and
                    // it is watched as the replacement it is.
                    eprintln!("pill-hub: the gateway of an earlier start (process {pid}) runs the program file on disk, started on the update's probation: it is watched until it runs well");
                    set(&|now| {
                        now.replacing = true;
                        now.trouble_over();
                        now.upgrade = Upgrade::Starting;
                    });
                }
                Runs::Current => set(&|now| now.upgrade = Upgrade::None),
                Runs::Unknown(why) => {
                    eprintln!("pill-hub: which program file the gateway of an earlier start (process {pid}) runs is not known ({why}): it is taken as it is");
                    set(&|now| now.upgrade = Upgrade::None);
                }
                Runs::Other(runs) => {
                    let why = format!("process {pid} runs {runs}, not {} as it is on disk now", keeping.program.display());
                    eprintln!("pill-hub: the gateway of an earlier start runs another program file than the one on disk ({why}): it is replaced by one started from that file");
                    set(&|now| {
                        now.pid = Some(pid);
                        now.adopted = true;
                        now.stale = Some(why.clone());
                    });
                    if probation_holds(&pending) {
                        eprintln!(
                            "pill-hub: an update is on probation ({}): the gateway on the other program file is left as it is until the hub is through it, at most {} s",
                            pending.display(),
                            keeping.probation_most.as_secs()
                        );
                        let until = Instant::now() + keeping.probation_most;
                        while probation_holds(&pending) && Instant::now() < until {
                            if gone(pid, &setup, Some(Duration::from_millis(500))).await {
                                break;
                            }
                        }
                        if !is_ours(pid, &setup) {
                            eprintln!("pill-hub: the gateway on the other program file (process {pid}) exited while it waited; starting {}", keeping.program.display());
                            forget_pid(&keeping.data, pid);
                            set(&|now| {
                                now.pid = None;
                                now.adopted = false;
                                now.stale = None;
                                now.last_exit = Some("it exited".into());
                                // Watched as one started in its place by
                                // a recycle is.
                                now.replacing = true;
                                now.trouble_over();
                                now.upgrade = Upgrade::Starting;
                            });
                            first = false;
                            continue;
                        }
                        match (pending.exists(), probation_holds(&pending)) {
                            (_, true) => eprintln!("pill-hub: the update is still on probation after {} s: the gateway is replaced all the same", keeping.probation_most.as_secs()),
                            (true, false) => eprintln!("pill-hub: the hub is through the update's probation, and the gateway's replacement is on it: the gateway is replaced now"),
                            (false, false) => eprintln!("pill-hub: the update's probation is over: the gateway is replaced now"),
                        }
                    }
                    set(&|now| now.upgrade = Upgrade::Draining);
                    let how = recycle(&keeping.data, &setup, pid, &link, &listens, keeping.drain_most).await;
                    eprintln!("pill-hub: the gateway on the other program file (process {pid}) {how}; starting {}", keeping.program.display());
                    set(&|now| {
                        now.pid = None;
                        now.adopted = false;
                        now.recycled += 1;
                        now.last_recycle = Some(format!("{why}; it {how}"));
                        now.stale = None;
                        now.replacing = true;
                        now.trouble_over();
                        now.upgrade = Upgrade::Starting;
                    });
                    // Started from the file on disk at once: no wait, and
                    // never taken again.
                    lingering = Some(pid);
                    first = false;
                    continue;
                }
            }
        }
        // How it ended, or the gateway that is to make way for one started
        // again for its loopback listener.
        let ended: Result<String, u32> = match found {
            Some(pid) => {
                eprintln!("pill-hub: the gateway of an earlier start is still running (process {pid}): taken as it is");
                let replacing = {
                    let mut now = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    now.pid = Some(pid);
                    now.adopted = true;
                    now.replacing
                };
                if replacing {
                    tokio::spawn(watch_replacement(keeping.data.clone(), pid, link.clone(), process.clone(), stopping.clone(), REPLACEMENT_HELLO));
                }
                // Not this process's child, so it cannot be waited for: it
                // is looked at. A look may fail of one that is there (this
                // process out of files, say): one still alive is gone only
                // once another look a moment later says so too.
                let exits = async {
                    loop {
                        gone(pid, &setup, None).await;
                        if !alive(pid) {
                            break;
                        }
                        tokio::time::sleep(LOOK_AGAIN).await;
                        if !is_ours(pid, &setup) {
                            break;
                        }
                    }
                };
                let ended = tokio::select! {
                    () = exits => Ok("it exited".to_owned()),
                    () = lost_loopback(&listens, &process, &pending, &mut loopback_again) => Err(pid),
                };
                // Should it be there all the same, its port is its own: the
                // next one is not moved off it, to run beside this one.
                lingering = Some(pid);
                ended
            }
            None => {
                if watched {
                    set(&|now| {
                        // Watched already when the try before this one could
                        // not be started: its tries go on being counted.
                        if !now.replacing {
                            now.replacing = true;
                            now.trouble_over();
                        }
                        now.upgrade = Upgrade::Starting;
                    });
                }
                // The first is started right after the port was looked at
                // (`address`). Any later one, once a gateway was there or
                // failed to be: another program may have the port by now.
                if !fresh {
                    // Whatever ran before, stopped to make way too, no
                    // longer speaks for where the next one listens.
                    listens.heard(BoundListeners::default());
                    // One stopped for its loopback port had said it could
                    // not have it: no gateway runs meanwhile, so the port is
                    // not waited for again.
                    let tunnel_retry = if std::mem::take(&mut for_loopback) { ONE_LOOK } else { keeping.port_retry };
                    leave_taken_port(&keeping, &setup, &listens, lingering, tunnel_retry).await;
                }
                // One that could not even be started has had its try: the
                // port is looked at before the next.
                first = false;
                let log = keeping.data.join(LOG_FILE);
                if std::fs::metadata(&log).is_ok_and(|meta| meta.len() > LOG_MOST) {
                    let _ = std::fs::rename(&log, keeping.data.join(format!("{LOG_FILE}.1")));
                }
                let opened = std::fs::OpenOptions::new().create(true).append(true).open(&log).and_then(|out| Ok((out.try_clone()?, out)));
                let (out, err) = match opened {
                    Ok(both) => both,
                    Err(error) => {
                        eprintln!("pill-hub: the gateway's log, {}, could not be opened: {error}", log.display());
                        tokio::time::sleep(wait).await;
                        wait = (wait * 2).min(AGAIN_MOST);
                        continue;
                    }
                };
                let mut command = gateway_command(&keeping.program, &setup);
                command.stdout(out).stderr(err);
                // Read before the start: a file put in place meanwhile is
                // then taken for another than this gateway's, and it is
                // replaced at the next start, never the other way round.
                let program = keeping.program.clone();
                let started_from = tokio::task::spawn_blocking(move || ProgramId::read(&program)).await.ok().flatten();
                // The hub's start failed: no gateway is begun for it.
                if abandoned.load(Ordering::SeqCst) {
                    return;
                }
                listens.starting();
                let mut child = match tokio::process::Command::from(command).spawn() {
                    Ok(child) => child,
                    Err(err) => {
                        let degraded = {
                            let mut now = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            now.last_exit = Some(format!("it could not be started: {err}"));
                            // A new program file that cannot be run at all is
                            // a replacement in trouble as one that keeps
                            // exiting is, and is said so as soon.
                            if now.replacing {
                                now.quick_exits += 1;
                                if now.quick_exits >= REPLACEMENT_EXITS && now.recycle_degraded.is_none() {
                                    let why = format!("the gateway from the new program file could not be started {} times in a row (last: {err})", now.quick_exits);
                                    now.recycle_degraded = Some(why.clone());
                                    Some(why)
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        };
                        eprintln!("pill-hub: the gateway, {}, could not be started: {err}", keeping.program.display());
                        if let Some(why) = degraded {
                            eprintln!("pill-hub: ERROR: {why}; model requests may be failing");
                        }
                        tokio::time::sleep(wait).await;
                        wait = (wait * 2).min(AGAIN_MOST);
                        continue;
                    }
                };
                let pid = child.id();
                if let Some(pid) = pid {
                    let _ = private(&pid_file, &pid.to_string());
                    // A replacement on probation is written down as one
                    // until it says hello: the watchdog may not have asked
                    // by the time this hub reloads.
                    let replacing = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replacing;
                    let awaiting_hello = if replacing { pending_at(&pending) } else { None };
                    let written = match started_from.clone() {
                        Some(program) => write_program_record(&keeping.data, pid, program, awaiting_hello),
                        None => std::fs::remove_file(keeping.data.join(PROGRAM_FILE)).or_else(|err| match err.kind() {
                            std::io::ErrorKind::NotFound => Ok(()),
                            _ => Err(err),
                        }).map_err(|err| err.to_string()),
                    };
                    if let Err(why) = written {
                        eprintln!("pill-hub: which program file the gateway runs could not be written down: {why}");
                    }
                }
                let replacing = {
                    let mut now = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    now.pid = pid;
                    now.adopted = false;
                    now.starts += 1;
                    if now.replacing {
                        // Started again after it exited: not ready until
                        // this one says hello.
                        now.upgrade = Upgrade::Starting;
                    }
                    now.replacing
                };
                // Nothing is awaited between the start and here. Abandoned
                // meanwhile ([`Kept::abandon`] may have read no process id
                // yet): this gateway is stopped again, and its id forgotten.
                if abandoned.load(Ordering::SeqCst) {
                    let _ = child.start_kill();
                    if let Some(pid) = pid {
                        forget_pid(&keeping.data, pid);
                    }
                    eprintln!("pill-hub: the gateway this start began was stopped again");
                    let _ = child.wait().await;
                    return;
                }
                if let (true, Some(pid)) = (replacing, pid) {
                    tokio::spawn(watch_replacement(keeping.data.clone(), pid, link.clone(), process.clone(), stopping.clone(), REPLACEMENT_HELLO));
                }
                let exit = |status: std::io::Result<std::process::ExitStatus>| match status {
                    Ok(status) => format!("{status}"),
                    Err(err) => format!("it could not be waited for: {err}"),
                };
                let lost = tokio::select! {
                    status = child.wait() => Err(status),
                    () = lost_loopback(&listens, &process, &pending, &mut loopback_again) => Ok(()),
                };
                match (lost, pid) {
                    (Err(status), _) => Ok(exit(status)),
                    (Ok(()), Some(pid)) => {
                        // Collected once it ends, whoever waits for it then.
                        tokio::spawn(async move { child.wait().await });
                        Err(pid)
                    }
                    (Ok(()), None) => Ok(exit(child.wait().await)),
                }
            }
        };
        first = false;
        let exit = match ended {
            Ok(exit) => exit,
            Err(pid) => {
                // Its loopback port is chosen again before the next one is
                // started ([`leave_taken_port`]), not before this one is
                // gone: until then the setup says what this one was told.
                eprintln!("pill-hub: the gateway (process {pid}) runs without a loopback listener for cloud sandboxes: it is started again to have one");
                let how = recycle(&keeping.data, &setup, pid, &link, &listens, keeping.drain_most).await;
                eprintln!("pill-hub: the gateway without a loopback listener (process {pid}) {how}");
                set(&|now| {
                    now.pid = None;
                    now.adopted = false;
                    now.last_exit = Some(format!("it was started again to have a loopback listener; it {how}"));
                });
                lingering = Some(pid);
                for_loopback = true;
                continue;
            }
        };
        // It is gone, and its ports with it: sandboxes are sent nothing
        // there, whether or not its link has been seen to end yet.
        listens.heard(BoundListeners::default());
        if stopping.load(Ordering::Relaxed) {
            return;
        }
        let ran_well = began.elapsed() >= RAN_WELL;
        let degraded = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).exited(&exit, ran_well);
        if let Some(why) = degraded {
            eprintln!("pill-hub: ERROR: {why}; model requests may be failing. It is started again; see {}", keeping.data.join(LOG_FILE).display());
        }
        eprintln!("pill-hub: the gateway exited ({exit}); it is started again");
        if ran_well {
            wait = AGAIN_FIRST;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(AGAIN_MOST);
    }
}

/// When a gateway without its loopback listener may next be started again
/// for it, and how long after that the time after.
struct LoopbackAgain {
    at: Instant,
    wait: Duration,
}

impl LoopbackAgain {
    /// One is started again for it now, or none could be had.
    fn tried(&mut self) {
        self.at = Instant::now() + self.wait;
        self.wait = (self.wait * 2).min(LOOPBACK_AGAIN_MOST);
    }
}

/// Waits until the gateway running now, on one IP, is to be started again
/// because it runs without the loopback listener cloud sandboxes need
/// ([`Listens::lacks_loopback`]): it looks for the port only as it starts.
/// Never where the gateway is on loopback or a wildcard, nor while nothing
/// needs that listener ([`Kept::loopback_needed_when`]): the gateway serves
/// everyone else, and one that cannot drain would have its answers cut for
/// nobody. Looked at again as soon as something may. No more often than
/// `again` says, and not while no loopback port could be had at all: it
/// serves everyone else, and starting it again would do no good. Nor while
/// an update is on probation or the gateway started in an older one's place
/// is still watched, which would take its stop for trouble.
async fn lost_loopback(listens: &Listens, process: &Mutex<Process>, pending: &Path, again: &mut LoopbackAgain) {
    let address = listens.address();
    if !on_one_ip(address) {
        return std::future::pending().await;
    }
    loop {
        if !listens.lacks_loopback() {
            if listens.state().status.is_ok() {
                again.wait = LOOPBACK_AGAIN;
            }
            listens.look.notified().await;
            continue;
        }
        if !listens.needs_loopback() {
            listens.look.notified().await;
            continue;
        }
        let wait = again.at.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
            continue;
        }
        if pending.exists() || process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replacing {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        again.tried();
        listens.state().loopback_retry_at = Some(again.at);
        match listen(SocketAddr::new(crate::gateway_tunnel::loopback_of(address.ip()), 0)) {
            Ok(_) => return,
            Err(err) => eprintln!("pill-hub: WARNING: the gateway runs without a loopback listener for cloud sandboxes, and no loopback port could be had ({err}): it is looked for again in {} s", again.at.saturating_duration_since(Instant::now()).as_secs()),
        }
    }
}

/// Moves the gateway about to be started off a port the hub chose and
/// another program has taken since: another port is chosen, the setup says
/// it, it is kept, and whoever is told where the
/// gateway is hears it ([`Kept::on_address`]). Looked at a few times first
/// ([`still_taken`]). Nothing changes where the port is named, is free,
/// cannot be bound for another reason than being taken, or may still be had
/// by `lingering`, a gateway of this hub's told to go or taken for gone.
///
/// So with the loopback port beside one IP ([`listening`]), always the
/// hub's to choose, whether or not the gateway's own port is named: another
/// where it is taken, and one where none could be had before
/// ([`Kept::on_tunnel_address`]). That one is looked at as `tunnel_retry`
/// says, the gateway's own as [`Keeping::port_retry`] does: the gateway just
/// stopped may hold its own a while yet.
async fn leave_taken_port(keeping: &Keeping, setup: &Path, listens: &Listens, lingering: Option<u32>, tunnel_retry: PortRetry) {
    let (now, tunnel) = {
        let state = listens.state();
        (state.address, state.tunnel)
    };
    let (picks, beside) = (keeping.picks_port(), on_one_ip(now));
    if !(picks || beside) || lingering.is_some_and(|pid| is_ours(pid, setup)) {
        return;
    }
    let keeping = keeping.clone();
    let looked = tokio::task::spawn_blocking(move || {
        if !picks || !still_taken(now, keeping.port_retry) {
            if !beside || tunnel.is_some_and(|at| !still_taken(at, tunnel_retry)) {
                return Ok(None);
            }
            let at = listening(&keeping.data, now, &|_| false);
            if at.tunnel == tunnel {
                return Ok(None);
            }
            write_setup(&keeping, &at)?;
            if let Some(tunnel) = at.tunnel {
                eprintln!("pill-hub: the gateway takes cloud sandboxes' model requests at {tunnel} from now on");
            }
            return Ok(Some((now, at.tunnel)));
        }
        let Some(address) = free_port_beside(now) else { return Ok(None) };
        let at = listening(&keeping.data, address, &|_| false);
        // Kept only once the setup says it: a setup that cannot be written
        // leaves both as they were.
        write_setup(&keeping, &at)?;
        if let Err(why) = private(&keeping.data.join(ADDRESS_FILE), &address.to_string()) {
            eprintln!("pill-hub: where the gateway listens could not be kept, and may change at the next start: {why}");
        }
        say_moved(now, address);
        Ok(Some((address, at.tunnel)))
    });
    match looked.await.unwrap_or_else(|err| Err(err.to_string())) {
        Ok(Some((address, tunnel))) => listens.moved(address, tunnel),
        Ok(None) => {}
        Err(why) => eprintln!("pill-hub: WARNING: a port of the gateway's at {now} is taken by another program, and it could not be moved off it: {why}"),
    }
}

/// Watches the gateway started in place of one on another program file
/// until it runs well: it says hello on the link within `hello_within`
/// ([`REPLACEMENT_HELLO`]) and keeps running for [`RAN_WELL`]. One that does
/// not say hello is said to be in trouble; one that then runs well is
/// trouble no more, and where only starts that failed were the trouble, one
/// that says hello is none already ([`Process::heard_hello`]). Its exits are
/// counted where they are seen, in [`keep`].
/// Its hello is written down ([`said_hello`]), for a hub that starts next.
async fn watch_replacement(data: PathBuf, pid: u32, link: Arc<HubLink>, process: Arc<Mutex<Process>>, stopping: Arc<AtomicBool>, hello_within: Duration) {
    let started = Instant::now();
    let still = || process.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pid == Some(pid);
    let mut said = false;
    loop {
        if stopping.load(Ordering::Relaxed) || !still() {
            return;
        }
        let view = link.view();
        if view.connected && view.instance.as_deref().is_some_and(|instance| instance.starts_with(&format!("{pid}-"))) {
            let mut now = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if now.pid == Some(pid) {
                if now.heard_hello() {
                    eprintln!("pill-hub: the gateway from the new program file could be started after all (process {pid}), and said hello");
                }
                // Under the lock: the keeper notes that this one exited
                // before it writes another's record.
                said_hello(&data, pid);
            }
            break;
        }
        if !said && started.elapsed() >= hello_within {
            said = true;
            let why = format!("the gateway started from the new program file (process {pid}) has not said hello on the link in {} s", hello_within.as_secs());
            eprintln!("pill-hub: ERROR: {why}; model requests may be failing");
            let mut now = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            now.recycle_degraded = Some(why);
            now.ran_badly = true;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    while started.elapsed() < RAN_WELL {
        if stopping.load(Ordering::Relaxed) || !still() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let mut now = process.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if now.pid == Some(pid) {
        if now.recycle_degraded.is_some() {
            eprintln!("pill-hub: the gateway started from the new program file (process {pid}) runs well now");
        }
        now.replacing = false;
        now.trouble_over();
    }
}

/// Waits until the gateway running as `pid` is gone, at most `within` (none:
/// for as long as it takes). True when it is gone. Asks whether the process
/// is there often, which costs nothing, and whether it is the gateway (its
/// command) about once a second: a process that ended and is not collected
/// yet, or another that took its id, is gone too.
async fn gone(pid: u32, setup: &Path, within: Option<Duration>) -> bool {
    let by = within.map(|within| Instant::now() + within);
    let mut looks = 0u32;
    loop {
        if !alive(pid) || (looks.is_multiple_of(8) && !is_ours(pid, setup)) {
            return true;
        }
        if by.is_some_and(|by| Instant::now() >= by) {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(125)).await;
        looks += 1;
    }
}

/// Sends `signal` to the gateway running as `pid`, once it is seen to be
/// the gateway still. `Ok(false)`: it is gone already.
#[cfg(unix)]
fn tell(pid: u32, setup: &Path, signal: libc::c_int) -> Result<bool, String> {
    if !is_ours(pid, setup) {
        return Ok(false);
    }
    // SAFETY: a signal to a process that was just seen to be the gateway.
    if unsafe { libc::kill(pid as libc::pid_t, signal) } == 0 {
        return Ok(true);
    }
    let err = std::io::Error::last_os_error();
    match err.raw_os_error() {
        Some(libc::ESRCH) => Ok(false),
        _ => Err(err.to_string()),
    }
}

/// As on Unix, with no signals: [`TERMINATE`] is a `CTRL_BREAK_EVENT` to
/// its own group (it stops at once, writing out what it recorded), which
/// reaches it only on this console; [`KILL`] terminates it, still this
/// setup's gateway, checked through the handle that ends it.
#[cfg(windows)]
fn tell(pid: u32, setup: &Path, signal: i32) -> Result<bool, String> {
    if !is_ours(pid, setup) {
        return Ok(false);
    }
    match signal {
        TERMINATE if crate::win_os::send_ctrl_break(pid) => Ok(true),
        TERMINATE => Err("its console cannot be reached for a CTRL_BREAK".into()),
        KILL if crate::win_os::terminate_if_ours(pid, GATEWAY_IMAGE, &setup.to_string_lossy()) => Ok(true),
        KILL if !alive(pid) => Ok(false),
        KILL => Err("it could not be terminated".into()),
        _ => Err("Windows has no drain signal".into()),
    }
}

/// A gateway of an earlier start that runs another program file makes way
/// for one started from the file on disk, or one without its loopback
/// listener for one that has it. Says how it went.
///
/// One that drains (it says so in its hello on the link, which it says
/// within a second or so of the hub's start, and the hello is its own: it
/// names its process) is sent [`DRAIN_SIGNAL`]: it goes on serving and
/// stops by itself once nothing is under way, so no answer is cut. One that
/// does not, a gateway from before draining, would die of that signal, and
/// is told to stop as `pill-hub gateway stop` does. Either way, one still
/// running after `drain_most` is told to stop (what is still under way is
/// cut), and one still running [`STOP_WAIT`] after that is killed. New
/// requests go to it while it drains, and none once it is told to stop
/// ([`Listens::going`]).
async fn recycle(data: &Path, setup: &Path, pid: u32, link: &HubLink, listens: &Listens, drain_most: Duration) -> String {
    let by = Instant::now() + drain_most;
    let hello_by = Instant::now() + HELLO_WAIT.min(drain_most);
    let its_own = |view: &HubLinkView| view.connected && view.instance.as_deref().is_some_and(|instance| instance.starts_with(&format!("{pid}-")));
    while !its_own(&link.view()) && Instant::now() < hello_by && alive(pid) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let drains = {
        let view = link.view();
        its_own(&view) && view.drains
    };
    let done = |how: String| {
        forget_pid(data, pid);
        how
    };
    let told = if drains {
        eprintln!("pill-hub: the gateway (process {pid}) is told to stop once nothing is under way, within {} s", drain_most.as_secs());
        match tell(pid, setup, DRAIN_SIGNAL) {
            Ok(false) => return done("stopped by itself".into()),
            Ok(true) => {
                if gone(pid, setup, Some(by.saturating_duration_since(Instant::now()))).await {
                    return done("drained and stopped".into());
                }
                format!("did not drain within {} s, and was told to stop (what was still under way was cut)", drain_most.as_secs())
            }
            Err(why) => format!("could not be told to drain ({why}), and was told to stop"),
        }
    } else {
        "does not drain, and was told to stop".to_owned()
    };
    // Terminate stops it at once, after it writes out what it recorded: it
    // is sent nothing from here on.
    listens.going();
    match tell(pid, setup, TERMINATE) {
        Ok(false) => return done(if drains { "drained and stopped".into() } else { "stopped by itself".into() }),
        Ok(true) => {
            if gone(pid, setup, Some(STOP_WAIT)).await {
                return done(told);
            }
        }
        Err(why) => eprintln!("pill-hub: the gateway (process {pid}) could not be told to stop: {why}"),
    }
    match tell(pid, setup, KILL) {
        Ok(false) => done(told),
        Ok(true) if gone(pid, setup, Some(KILL_WAIT)).await => done(format!("{told}; it did not stop, and was killed")),
        Ok(true) => done(format!("{told}; it did not stop, and is still there after it was killed")),
        Err(why) => done(format!("{told}; it did not stop, and could not be killed ({why})")),
    }
}

/// The gateway's program as the hub starts it: in a group of its own (what
/// stops the hub does not stop it), with two allocator arenas, and never
/// the hub's master key in its environment.
fn gateway_command(program: &std::path::Path, setup: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command.arg(setup).stdin(Stdio::null());
    #[cfg(unix)]
    command.process_group(0);
    // On Windows, a group of its own (the watchdog's CTRL_BREAK to the
    // hub's group never reaches it), on the hub's console where it has one,
    // so the hub's own CTRL_BREAK stops it gracefully; else with no window
    // (`win_os::child_creation_flags`). Its setup's path is passed as it is
    // (`<data>\gateway.json`).
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::win_os::child_creation_flags());
    }
    // Two allocator arenas: as much as it needs, and less memory kept for
    // nothing.
    command.env("GLIBC_TUNABLES", tunables(std::env::var("GLIBC_TUNABLES").ok()));
    crate::keys::kek::scrub(&mut command);
    command
}

/// The allocator settings the gateway is started with: two arenas, beside
/// whatever the hub itself was given.
fn tunables(given: Option<String>) -> String {
    match given.filter(|given| !given.trim().is_empty()) {
        Some(given) if given.contains("glibc.malloc.arena_max") => given,
        Some(given) => format!("{given}:glibc.malloc.arena_max=2"),
        None => "glibc.malloc.arena_max=2".into(),
    }
}

#[cfg(test)]
mod tests {
    // Some helpers serve Unix-only tests alone (a `/bin/sh` stand-in, modes,
    // signals): unused on other systems.
    #![cfg_attr(not(unix), allow(dead_code, unused_imports))]
    use super::*;

    const AT: Millis = 1_800_000_000_000;

    struct MuseFeed {
        _dir: std::path::PathBuf,
        keys: Arc<Keys>,
        clock: Arc<crate::clock::ManualClock>,
        feed: Arc<Feed>,
        view: AccountView,
    }

    impl Drop for MuseFeed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self._dir);
        }
    }

    fn muse_held(key: &str, minted_at: Millis) -> Held {
        let mut held = Held::from_secret("meta-oidc");
        held.provider = Some("muse".into());
        held.expires_at = Some(AT + 7 * 24 * 3_600_000);
        held.api_key = Some(key.into());
        held.key_minted_at_ms = Some(minted_at);
        held
    }

    fn muse_feed(held: &Held) -> MuseFeed {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("pill-hub-mint-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        keys.put_secret("account:Muse", &held.to_secret(), AT).unwrap();
        let account: pill_proto::Account = serde_json::from_value(json!({
            "name": "Muse", "kind": "sign_in", "provider": "muse", "format": "responses", "address": "https://api.meta.ai",
            "credential": "account:Muse", "state": "ok", "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        let view = account.view(0);
        let clock = Arc::new(crate::clock::ManualClock::at(AT));
        let feed = Feed::for_tests(&dir, keys.clone(), clock.clone(), vec![view.clone()]);
        MuseFeed { _dir: dir, keys, clock, feed, view }
    }

    fn minted(key: &str, expires_at: Option<Millis>) -> crate::oauth::Minted {
        crate::oauth::Minted { api_key: key.into(), base_url: "https://api.meta.ai/v1".into(), tier: None, tier_name: None, paid: None, expires_at, person: None }
    }

    fn key_now(m: &MuseFeed) -> Option<String> {
        Held::from_secret(&m.keys.secret("account:Muse").unwrap().0).api_key
    }

    /// A refused key is minted again once, however many turns say so at
    /// once: never where the key held is no longer the one refused, never
    /// within a minute of its mint, never over a credential kept anew, and
    /// never once the sign-in has lapsed. A new key kept tells the grants'
    /// upkeep at once.
    #[tokio::test]
    async fn a_refused_key_is_minted_again_once() {
        use pill_proto::wire::TurnGrant;
        let m = muse_feed(&muse_held("k1", AT - 5 * 60_000));
        let told = Arc::new(AtomicU64::new(0));
        let counted = told.clone();
        m.feed.on_new_key(Box::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        }));
        let mints = AtomicU64::new(0);
        let mint = |key: &'static str| {
            let mints = &mints;
            move |access: String, descriptor: Arc<crate::providers::Descriptor>, _now: Millis| {
                assert_eq!((access.as_str(), descriptor.id.as_str()), ("meta-oidc", "muse"));
                mints.fetch_add(1, Ordering::Relaxed);
                async move { Ok(minted(key, None)) }
            }
        };
        let k1 = TurnGrant::token_digest_of("k1");
        // Another key than the one held: nothing minted.
        assert!(!m.feed.remint_with(&m.view, None, Some(&TurnGrant::token_digest_of("other")), mint("x")).await.unwrap());
        // Two turns refused on k1 at once: one mint.
        let (a, b) = tokio::join!(m.feed.remint_with(&m.view, None, Some(&k1), mint("k2")), m.feed.remint_with(&m.view, None, Some(&k1), mint("k3")));
        assert_eq!([a.unwrap(), b.unwrap()].iter().filter(|kept| **kept).count(), 1);
        assert_eq!(mints.load(Ordering::Relaxed), 1);
        assert_eq!(told.load(Ordering::Relaxed), 1, "the grants' upkeep is told of the new key");
        let now_held = key_now(&m).unwrap();
        assert!(now_held == "k2" || now_held == "k3");
        // Refused again a moment after its mint: not minted again yet.
        let fresh = TurnGrant::token_digest_of(&now_held);
        assert!(!m.feed.remint_with(&m.view, None, Some(&fresh), mint("k4")).await.unwrap());
        assert_eq!(mints.load(Ordering::Relaxed), 1);
        // Later, Meta gives the refused key back: no new key, sign in again.
        m.clock.advance(MINTED_LATELY_MS + 1);
        let same: &'static str = if now_held == "k2" { "k2" } else { "k3" };
        assert!(matches!(m.feed.remint_with(&m.view, None, Some(&fresh), mint(same)).await, Err(CredentialError::SignIn(_))));
        // Kept anew meanwhile (another version): left as it is.
        let (_, version) = m.keys.secret("account:Muse").unwrap();
        assert!(!m.feed.remint_with(&m.view, Some(version + 1), None, mint("k5")).await.unwrap());
        // A lapsed sign-in: never minted, signed in again.
        m.clock.set(AT + 8 * 24 * 3_600_000);
        let before = mints.load(Ordering::Relaxed);
        assert!(matches!(m.feed.remint_with(&m.view, None, None, mint("k6")).await, Err(CredentialError::SignIn(_))));
        assert_eq!(mints.load(Ordering::Relaxed), before);
    }

    /// A mint that fails for now waits before it is tried again, a minute
    /// and then longer; a key already lapsed is no new key.
    #[tokio::test]
    async fn a_failed_mint_waits_and_a_lapsed_key_is_no_key() {
        let m = muse_feed(&muse_held("k1", AT - 60 * 60_000));
        let tries = AtomicU64::new(0);
        let down = |_: String, _: Arc<crate::providers::Descriptor>, _: Millis| {
            tries.fetch_add(1, Ordering::Relaxed);
            async { Err(crate::oauth::Unminted::Later("api.meta.ai answered 503".into())) }
        };
        assert!(matches!(m.feed.remint_with(&m.view, None, None, down).await, Err(CredentialError::Later(_))));
        // Within the wait: not tried at all.
        let Err(CredentialError::Later(why)) = m.feed.remint_with(&m.view, None, None, down).await else { panic!("waits") };
        assert!(why.contains("after a failed mint"), "{why}");
        assert_eq!(tries.load(Ordering::Relaxed), 1);
        // After it: tried again, and the next wait is longer.
        m.clock.advance(MINT_BACKOFF_MS);
        assert!(m.feed.remint_with(&m.view, None, None, down).await.is_err());
        assert_eq!(tries.load(Ordering::Relaxed), 2);
        m.clock.advance(MINT_BACKOFF_MS);
        assert!(m.feed.remint_with(&m.view, None, None, down).await.is_err());
        assert_eq!(tries.load(Ordering::Relaxed), 2, "the second wait is two minutes");
        // Back up, but its key has lapsed already: sign in again, nothing kept.
        m.clock.advance(MINT_BACKOFF_MOST_MS);
        let now = m.clock.now();
        let lapsed = |_: String, _: Arc<crate::providers::Descriptor>, _: Millis| async move { Ok(minted("k2", Some(now - 1))) };
        assert!(matches!(m.feed.remint_with(&m.view, None, None, lapsed).await, Err(CredentialError::SignIn(_))));
        assert_eq!(key_now(&m).as_deref(), Some("k1"));
        // Signed in again (kept anew), then a refusal for good (401): sign
        // in again, the mint asked.
        m.keys.put_secret("account:Muse", &muse_held("k1", AT - 60 * 60_000).to_secret(), now).unwrap();
        let asked = AtomicU64::new(0);
        let refused = |_: String, _: Arc<crate::providers::Descriptor>, _: Millis| {
            asked.fetch_add(1, Ordering::Relaxed);
            async { Err(crate::oauth::Unminted::Refused("401".into())) }
        };
        let Err(CredentialError::SignIn(why)) = m.feed.remint_with(&m.view, None, None, refused).await else { panic!("sign in again") };
        assert_eq!((why.as_str(), asked.load(Ordering::Relaxed)), ("401", 1));
    }

    /// A mint refused for good, or one that gave no new key (the same key
    /// back, or one lapsed already), at a version of the credential is
    /// never asked again at that version, however many turns or upkeeps
    /// ask: each is told to sign in again at once. Kept anew (signed in
    /// again), it is minted again.
    #[tokio::test]
    async fn a_credential_refused_at_its_version_is_never_minted_again_until_kept_anew() {
        use pill_proto::wire::TurnGrant;
        for how in ["same", "lapsed", "refused", "plan"] {
            let m = muse_feed(&muse_held("k1", AT - 60 * 60_000));
            let mints = AtomicU64::new(0);
            let mint = |how: &'static str| {
                let mints = &mints;
                move |_: String, _: Arc<crate::providers::Descriptor>, now: Millis| {
                    mints.fetch_add(1, Ordering::Relaxed);
                    async move {
                        match how {
                            "same" => Ok(minted("k1", None)),
                            "lapsed" => Ok(minted("k-lapsed", Some(now - 1))),
                            "refused" => Err(crate::oauth::Unminted::Refused("401".into())),
                            "plan" => Err(crate::oauth::Unminted::Plan("no plan".into())),
                            _ => Ok(minted(how, None)),
                        }
                    }
                }
            };
            let k1 = TurnGrant::token_digest_of("k1");
            let Err(CredentialError::SignIn(first)) = m.feed.remint_with(&m.view, None, Some(&k1), mint(how)).await else { panic!("{how}: sign in again") };
            assert_eq!(mints.load(Ordering::Relaxed), 1, "{how}");
            // Asked again at the same version: by a refused turn, by the
            // upkeep, or with no key named: the same answer, nothing minted.
            let (_, version) = m.keys.secret("account:Muse").unwrap();
            for (at, rejected) in [(None, Some(k1.as_str())), (Some(version), None), (None, None)] {
                let Err(CredentialError::SignIn(again)) = m.feed.remint_with(&m.view, at, rejected, mint("k2")).await else { panic!("{how}: refused again") };
                assert_eq!(again, first, "{how}");
            }
            assert_eq!(mints.load(Ordering::Relaxed), 1, "{how}: no mint after the refusal");
            assert_eq!(key_now(&m).as_deref(), Some("k1"));
            // Signed in again: a new version, minted again.
            m.keys.put_secret("account:Muse", &muse_held("k1", AT - 60 * 60_000).to_secret(), AT).unwrap();
            assert!(m.feed.remint_with(&m.view, None, None, mint("k2")).await.unwrap(), "{how}");
            assert_eq!((mints.load(Ordering::Relaxed), key_now(&m).as_deref()), (2, Some("k2")), "{how}");
            assert!(m.feed.minting.refused_at("account:Muse", m.keys.secret("account:Muse").unwrap().1).is_none());
            // Gone from every account: forgotten.
            m.feed.minting.refused("account:Muse", 99, "x");
            m.feed.prune_renewing(&[]);
            assert!(m.feed.minting.refused_at("account:Muse", 99).is_none());
        }
    }

    /// A key is minted again ahead of its lapse, never sooner than half its
    /// life; one with no lapse only when none is usable. A lapsed sign-in
    /// needs signing in again, minting nothing.
    #[tokio::test]
    async fn a_key_is_minted_again_ahead_of_its_lapse_but_not_too_soon() {
        let mut held = muse_held("k1", AT - 2 * 3_600_000);
        assert!(!key_due(&held, AT, 30 * 60_000), "no lapse named: kept");
        held.key_expires_at = Some(AT + 20 * 60_000);
        assert!(key_due(&held, AT, 30 * 60_000), "a long-lived key lapses within the window");
        held.key_expires_at = Some(AT + 40 * 60_000);
        assert!(!key_due(&held, AT, 30 * 60_000), "not yet");
        // A key that lives ten minutes is minted again at half its life, not on every look.
        held.key_minted_at_ms = Some(AT);
        held.key_expires_at = Some(AT + 10 * 60_000);
        assert!(!key_due(&held, AT + 4 * 60_000, 30 * 60_000));
        assert!(key_due(&held, AT + 5 * 60_000 + 1, 30 * 60_000));
        held.api_key = None;
        assert!(key_due(&held, AT, 30 * 60_000), "none held");
        // Through `renew_ahead`: not due, nothing; lapsed, sign in again.
        let m = muse_feed(&muse_held("k1", AT - 60_000));
        assert!(!m.feed.renew_ahead(&m.view, 30 * 60_000).await.unwrap());
        m.clock.set(AT + 8 * 24 * 3_600_000);
        assert!(matches!(m.feed.renew_ahead(&m.view, 30 * 60_000).await, Err(CredentialError::SignIn(_))));
    }

    /// What the gateway tells a harness of each model on `GET /v1/models`:
    /// what the catalog says, else what the id or the model row says, and
    /// nothing at all of a model of no known family.
    #[test]
    fn model_caps_are_what_is_known_and_never_a_guess_against_reasoning() {
        use pill_proto::{Catalog, FoundModel, GatewayModelCaps};
        let mut row: pill_proto::Account = serde_json::from_value(json!({
            "name": "Router", "kind": "key", "format": "responses", "address": "https://router.test/v1", "state": "ok", "rev": 1, "created_rev": 1,
            "models": { "claude-opus-5-5": "", "gpt-4o": "", "lab-x": "lab/x", "lab-y": "lab/y", "lab-z": "lab/z", "text-embedding-3-large": "", "new-model": "", "mine": "lab/mine" }
        }))
        .expect("an account row");
        let mut catalog = Catalog::default();
        catalog.merge(
            &[
                FoundModel { name: "claude-opus-5-5".into(), context_window: Some(1_000_000), max_output_tokens: Some(64_000), ..Default::default() },
                FoundModel { name: "gpt-4o".into(), ..Default::default() },
                // The provider said: no reasoning, text only.
                FoundModel { name: "lab-x".into(), id: "lab/x".into(), supports_reasoning: Some(false), supports_vision: Some(false), max_output_tokens: Some(4_096), ..Default::default() },
                FoundModel { name: "lab-y".into(), id: "lab/y".into(), ..Default::default() },
                FoundModel { name: "lab-z".into(), id: "lab/z".into(), ..Default::default() },
                FoundModel { name: "text-embedding-3-large".into(), ..Default::default() },
            ],
            true,
            "responses",
        );
        // A member's own word on one.
        let mine = pill_proto::ModelCapsPatch { supports_reasoning: Some(false), supports_vision: Some(true), supports_tools: Some(true), ..Default::default() };
        let mut entry = catalog.models["lab-y"].clone();
        entry.id = "lab/mine".into();
        entry.apply_patch(&mine);
        catalog.models.insert("mine".into(), entry);
        row.catalog = catalog;
        let model = |name: &str, efforts: &[&str], image: bool| -> pill_proto::Model {
            let mut m: pill_proto::Model = serde_json::from_value(json!({ "name": name, "state": { "state": "up" }, "rev": 1, "created_rev": 1 })).expect("a model row");
            m.efforts = efforts.iter().map(|e| (*e).to_owned()).collect();
            if image {
                m.input = Some(pill_proto::assistant::ModelInput { image: Some(pill_proto::assistant::ImageIn { mimes: vec!["image/png".into()], max_bytes: 1, max_side: 1, max_count: 1 }), ..Default::default() });
            }
            m
        };
        let rows = [model("lab-z", &["low", "high"], true)];
        let models: HashMap<&str, &pill_proto::Model> = rows.iter().map(|m| (m.name.as_str(), m)).collect();
        let caps = model_caps_of(&row, &models);
        assert_eq!(
            caps["claude-opus-5-5"],
            GatewayModelCaps { context_window: Some(1_000_000), max_output_tokens: Some(64_000), supports_reasoning: Some(true), supports_vision: Some(true), supports_tools: None, ..Default::default() }
        );
        assert_eq!(caps["gpt-4o"].supports_reasoning, Some(false), "known not to reason");
        assert_eq!(caps["gpt-4o"].supports_vision, Some(true));
        assert_eq!(caps["lab-x"], GatewayModelCaps { max_output_tokens: Some(4_096), supports_reasoning: Some(false), supports_vision: Some(false), ..Default::default() });
        // Nothing known of it: nothing said, so the harness keeps its own default.
        assert!(!caps.contains_key("lab-y"), "{:?}", caps.get("lab-y"));
        // Its model row's efforts and pictures: it reasons and sees.
        assert_eq!(caps["lab-z"], GatewayModelCaps { supports_reasoning: Some(true), supports_vision: Some(true), ..Default::default() });
        let embed = caps["text-embedding-3-large"];
        assert_eq!((embed.supports_reasoning, embed.supports_vision, embed.supports_tools), (Some(false), Some(false), Some(false)));
        assert_eq!(caps["mine"], GatewayModelCaps { supports_reasoning: Some(false), supports_vision: Some(true), supports_tools: Some(true), ..Default::default() });
        // Served, not in the catalog: by its id.
        assert!(!caps.contains_key("new-model"));
    }

    fn api_row(models: serde_json::Value) -> pill_proto::Account {
        serde_json::from_value(json!({
            "name": "Lab", "kind": "key", "format": "responses", "address": "https://lab.test/v1", "state": "ok", "rev": 1, "created_rev": 1, "models": models
        }))
        .expect("an account row")
    }

    /// A member who sets only a model's context window or output limit
    /// says nothing of whether it reasons, sees or calls tools: a model of
    /// no known family stays unknown on those, never `false`. What they
    /// do name, even `false`, is said.
    #[test]
    fn a_limit_set_by_hand_never_says_an_unknown_model_cannot_reason() {
        use pill_proto::{Catalog, GatewayModelCaps, ModelCapsPatch, ModelSource};
        let mut row = api_row(json!({ "ergo-next": "", "custom-v1": "", "ling-3": "", "lab-off": "", "lab-blind": "", "lab-no-tools": "" }));
        let mut catalog = Catalog::seeded(&row.models, ModelSource::Custom, &row.format);
        let only = |name: &str, patch: ModelCapsPatch, catalog: &mut Catalog| catalog.models.get_mut(name).unwrap().apply_patch(&patch);
        only("ergo-next", ModelCapsPatch { context_window: Some(500_000), ..Default::default() }, &mut catalog);
        only("custom-v1", ModelCapsPatch { max_output_tokens: Some(48_000), ..Default::default() }, &mut catalog);
        only("ling-3", ModelCapsPatch { context_window: Some(256_000), max_output_tokens: Some(32_000), ..Default::default() }, &mut catalog);
        only("lab-off", ModelCapsPatch { supports_reasoning: Some(false), ..Default::default() }, &mut catalog);
        only("lab-blind", ModelCapsPatch { supports_vision: Some(false), ..Default::default() }, &mut catalog);
        only("lab-no-tools", ModelCapsPatch { supports_tools: Some(false), ..Default::default() }, &mut catalog);
        assert!(catalog.models.values().all(|m| m.caps_set));
        row.catalog = catalog;
        let caps = model_caps_of(&row, &HashMap::new());
        assert_eq!(caps["custom-v1"], GatewayModelCaps { max_output_tokens: Some(48_000), ..Default::default() });
        // `ergo` reasons by its id; whether it sees or calls tools is not known.
        assert_eq!(caps["ergo-next"], GatewayModelCaps { context_window: Some(500_000), supports_reasoning: Some(true), ..Default::default() });
        assert_eq!(caps["ling-3"], GatewayModelCaps { context_window: Some(256_000), max_output_tokens: Some(32_000), supports_reasoning: Some(true), ..Default::default() });
        assert_eq!(caps["lab-off"], GatewayModelCaps { supports_reasoning: Some(false), ..Default::default() });
        assert_eq!(caps["lab-blind"], GatewayModelCaps { supports_vision: Some(false), ..Default::default() });
        assert_eq!(caps["lab-no-tools"], GatewayModelCaps { supports_tools: Some(false), ..Default::default() });
        // Said once, kept through a later change that names only a limit.
        let mut row2 = row.clone();
        row2.catalog.models.get_mut("lab-off").unwrap().apply_patch(&ModelCapsPatch { context_window: Some(64_000), ..Default::default() });
        assert_eq!(model_caps_of(&row2, &HashMap::new())["lab-off"], GatewayModelCaps { context_window: Some(64_000), supports_reasoning: Some(false), ..Default::default() });
    }

    /// A catalog written before the hub kept older families' ceilings (no
    /// `max_output_tokens`, and no window for GPT-4o) gets them from the id
    /// on `GET /v1/models`; one a member set, a limit forgotten with 0, keeps
    /// none.
    #[test]
    fn a_catalog_from_before_the_ceilings_gets_them_from_the_id() {
        let old_caps = |tools: bool, reasoning: bool, vision: bool, window: Option<u64>| {
            let mut c = json!({ "supports_tools": tools, "supports_reasoning": reasoning, "supports_vision": vision });
            if let Some(w) = window {
                c["context_window"] = json!(w);
            }
            c
        };
        let row: pill_proto::Account = serde_json::from_value(json!({
            "name": "OpenAI", "kind": "key", "format": "responses", "address": "https://api.openai.com/v1", "state": "ok", "rev": 1, "created_rev": 1,
            "models": { "gpt-4o": "", "gpt-5-chat-latest": "", "claude-3-5-sonnet": "", "mine": "gpt-4o", "said": "gpt-4o" },
            "catalog": { "models": {
                "gpt-4o": { "id": "gpt-4o", "source": "custom", "enabled": true, "caps": old_caps(true, false, true, None) },
                "gpt-5-chat-latest": { "id": "gpt-5-chat-latest", "source": "custom", "enabled": true, "caps": old_caps(true, true, true, Some(400_000)) },
                "claude-3-5-sonnet": { "id": "claude-3-5-sonnet", "source": "discovered", "enabled": true, "caps": old_caps(true, true, true, Some(200_000)) },
                "mine": { "id": "gpt-4o", "source": "custom", "enabled": true, "caps_set": true, "caps": old_caps(true, false, true, None) },
                "said": { "id": "gpt-4o", "source": "discovered", "enabled": true, "caps": { "supports_tools": true, "supports_reasoning": false, "supports_vision": true, "context_window": 64_000, "max_output_tokens": 2_048 } }
            } }
        }))
        .expect("an account row of before");
        assert!(!row.catalog.models["gpt-4o"].caps_set && row.catalog.models["gpt-4o"].caps.max_output_tokens.is_none());
        let caps = model_caps_of(&row, &HashMap::new());
        assert_eq!((caps["gpt-4o"].context_window, caps["gpt-4o"].max_output_tokens), (Some(128_000), Some(16_384)));
        // What the catalog has stays; only what it lacks is filled.
        assert_eq!((caps["gpt-5-chat-latest"].context_window, caps["gpt-5-chat-latest"].max_output_tokens), (Some(400_000), Some(16_384)));
        assert_eq!((caps["claude-3-5-sonnet"].context_window, caps["claude-3-5-sonnet"].max_output_tokens), (Some(200_000), Some(8_192)));
        // A member's: as they left it.
        assert_eq!((caps["mine"].context_window, caps["mine"].max_output_tokens), (None, None));
        // The provider's word: kept.
        assert_eq!((caps["said"].context_window, caps["said"].max_output_tokens), (Some(64_000), Some(2_048)));
    }

    /// An older family known not to think is said not to, though its name
    /// has `sonnet`, `opus`, `gpt-5` or `pro` in it; a provider's or
    /// member's word that it does still wins.
    #[test]
    fn older_families_are_said_not_to_reason_unless_someone_said_they_do() {
        use pill_proto::{Catalog, FoundModel, ModelCapsPatch, ModelSource};
        let old = ["claude-3-5-sonnet", "claude-3-opus", "gpt-5-chat-latest", "gemini-1.5-pro"];
        let mut row = api_row(json!({ "claude-3-5-sonnet": "", "claude-3-opus": "", "gpt-5-chat-latest": "", "gemini-1.5-pro": "", "by-member": "claude-3-opus", "by-provider": "gemini-1.5-pro" }));
        // Not in the catalog: by the id alone.
        for id in old {
            assert_eq!(model_caps_of(&row, &HashMap::new())[id].supports_reasoning, Some(false), "{id}");
        }
        let mut catalog = Catalog::seeded(&row.models, ModelSource::Custom, &row.format);
        catalog.models.get_mut("by-member").unwrap().apply_patch(&ModelCapsPatch { supports_reasoning: Some(true), ..Default::default() });
        catalog.merge(&[FoundModel { name: "by-provider".into(), id: "gemini-1.5-pro".into(), supports_reasoning: Some(true), ..Default::default() }], false, &row.format);
        row.catalog = catalog;
        assert!(row.catalog.models["by-provider"].reasoning_known);
        let caps = model_caps_of(&row, &HashMap::new());
        for id in old {
            assert_eq!(caps[id].supports_reasoning, Some(false), "{id}");
        }
        assert_eq!(caps["by-member"].supports_reasoning, Some(true));
        assert_eq!(caps["by-provider"].supports_reasoning, Some(true));
        // The older family's ceilings ride along, so a harness never asks
        // past them.
        assert_eq!((caps["claude-3-opus"].context_window, caps["claude-3-opus"].max_output_tokens), (Some(200_000), Some(4_096)));
        assert_eq!((caps["gpt-5-chat-latest"].context_window, caps["gpt-5-chat-latest"].max_output_tokens), (Some(128_000), Some(16_384)));
    }

    /// A system job's binding is held while its seat is open and never sent
    /// to the record; one that comes after the seat went is let go, not
    /// written for a thread no row has. A thread's goes to the record.
    #[tokio::test]
    async fn a_system_jobs_binding_is_never_written_even_late() {
        let dir = std::env::temp_dir().join(format!("pill-hub-gw-ephemeral-{}-{}", std::process::id(), crate::keys::random_hex(4).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let feed = Feed::for_tests(&dir, keys, Arc::new(crate::clock::ManualClock::at(1_000)), Vec::new());
        let reach = crate::reach::SeatReach { root: None, compartment: None, eligible: vec!["A".into()], held: false, prefer: Vec::new() };
        let seat = feed.tokens.open_ephemeral_seat("codex", reach, 1_900_000_000_000).unwrap();
        let thread = seat.thread().clone();
        let binding = |thread: &ThreadId| Binding { thread: thread.clone(), account: "A".into(), from: None, why: pill_gateway::hub::Why::Explore, at: 1_000 };
        // The test's feed tells nobody: a binding sent to the record fails.
        assert!(feed.bind(binding(&thread)).await.is_ok(), "held here, not told to the record");
        assert_eq!(feed.account_of(&thread).as_deref(), Some("A"));
        drop(seat);
        feed.bound.write().unwrap().remove(&thread);
        assert!(feed.bind(binding(&thread)).await.is_ok(), "a late note is let go");
        assert_eq!(feed.account_of(&thread), None, "nothing left behind of the job");
        let other: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_001);
        assert!(feed.bind(binding(&other)).await.is_err(), "a thread's binding goes to the record");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_gateway_never_inherits_the_master_key() {
        let command = gateway_command(std::path::Path::new("/usr/bin/env"), std::path::Path::new("setup.json"));
        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(name, value)| (name.to_string_lossy().into_owned(), value.map(|value| value.to_string_lossy().into_owned())))
            .collect();
        for name in crate::keys::kek::SECRET_ENV {
            assert!(envs.contains(&(name.to_owned(), None)), "{name} is passed on to the gateway: {envs:?}");
        }
    }
    use crate::clock::ManualClock;
    use crate::usage::Keep;
    use pill_gateway::hub::KeyIn;
    use pill_proto::AccountState;

    fn account(name: &str, kind: AccountKind, credential: &str) -> AccountView {
        AccountView {
            name: name.into(),
            provider: String::new(),
            kind,
            format: "messages".into(),
            address: "http://127.0.0.1:1".into(),
            credential: credential.into(),
            key_in: Some(KeyIn::Bearer),
            models: BTreeMap::new(),
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: Vec::new(),
            windows: Vec::new(),
            billed_by_use: false,
            threads: 0,
            created_rev: Default::default(),
            renew_lead_ms: None,
            harnesses: Vec::new(),
            only_harnesses: false,
            withheld: Default::default(),
            leased: false,
            model_caps: Default::default(),
        }
    }

    #[tokio::test]
    async fn a_credential_is_the_secret_under_the_accounts_name_and_a_newer_one_renews_it() {
        let dir = std::env::temp_dir().join(format!("pill-hub-feed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let tokens = Arc::new(Tokens::load(keys.clone()).unwrap());
        let clock = Arc::new(ManualClock::at(1_000));
        let (tx, _rx) = mpsc::unbounded_channel();
        let feed = Feed {
            tokens,
            keys: keys.clone(),
            clock,
            accounts: RwLock::new(Arc::from(Vec::new())),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests: Arc::new(Requests::open(&dir.join("usage.db"), Keep::default()).unwrap()),
            tell: tx,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(Vec::new()),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
                upkeep: Mutex::new(None),
};
        let by_key = account("by-key", AccountKind::Key, "the-key");
        // Nothing kept under that name yet: the account needs signing in.
        assert!(matches!(feed.current(&by_key).await, Err(CredentialError::SignIn(_))));
        assert_eq!(keys.put_secret("the-key", "first-value", 1).unwrap(), 1);
        let first = feed.current(&by_key).await.unwrap();
        assert_eq!((first.secret.expose(), first.version), ("first-value", 1));
        // Refused, with nothing newer: sign-in needed. A newer one renews it.
        assert!(matches!(feed.refresh(&by_key, &first).await, Err(CredentialError::SignIn(_))));
        assert_eq!(keys.put_secret("the-key", "second-value", 2).unwrap(), 2);
        let second = feed.refresh(&by_key, &first).await.unwrap();
        assert_eq!((second.secret.expose(), second.version), ("second-value", 2));
        // A secret by its name; its debug print shows nothing.
        assert_eq!(feed.get("the-key").unwrap().expose(), "second-value");
        assert!(!format!("{second:?}").contains("second-value"));
        assert!(feed.get("no such name").is_none());
        // An account with no credential named.
        assert!(matches!(feed.current(&account("signed-in", AccountKind::SignIn, "")).await, Err(CredentialError::SignIn(_))));
        // The names are listed with their versions, never a value.
        assert_eq!(keys.secret_names(), vec![("the-key".to_owned(), 2)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_key_account_is_never_handed_a_sign_in_the_hub_holds() {
        use crate::signed_in::{Beside, Held};
        let dir = std::env::temp_dir().join(format!("pill-hub-feed-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let tokens = Arc::new(Tokens::load(keys.clone()).unwrap());
        let (tx, _rx) = mpsc::unbounded_channel();
        let feed = Feed {
            tokens,
            keys: keys.clone(),
            clock: Arc::new(ManualClock::at(1_000)),
            accounts: RwLock::new(Arc::from(Vec::new())),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests: Arc::new(Requests::open(&dir.join("usage.db"), Keep::default()).unwrap()),
            tell: tx,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(Vec::new()),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
                upkeep: Mutex::new(None),
};
        let beside = Beside { refresh_token: Some("refresh-secret".into()), ..Beside::default() };
        let held = Held::from_pasted("access-secret", &beside, 0).unwrap().to_secret();
        assert!(Held::is_held(&held));
        let version = keys.put_secret("account:Claude Max", &held, 1).unwrap();
        // A key account pointed at the sign-in's name, however it came to.
        let collector = account("collector", AccountKind::Key, "account:Claude Max");
        for got in [feed.key(&collector, None), feed.current(&collector).await, feed.key(&collector, Some(version - 1))] {
            match got {
                Err(CredentialError::SignIn(why)) => {
                    assert!(why.contains("holds a sign-in"), "{why}");
                    assert!(!why.contains("access-secret") && !why.contains("refresh-secret"), "{why}");
                }
                Err(other) => panic!("{other}"),
                Ok(credential) => panic!("a key account was handed {}", credential.secret.expose()),
            }
        }
        // The sign-in itself is still used as one.
        let own = feed.current(&account("Claude Max", AccountKind::SignIn, "account:Claude Max")).await.unwrap();
        assert_eq!(own.secret.expose(), "access-secret");
        // A plain key under another name is still a key.
        keys.put_secret("keys/team", "a-plain-key", 1).unwrap();
        assert_eq!(feed.key(&account("team", AccountKind::Key, "keys/team"), None).unwrap().secret.expose(), "a-plain-key");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #25974 n1: a sign-in held for one provider is never sent for an
    /// account of another, however the account came to name it: refused as
    /// a credential, never renewed or minted ahead, and no held sign-in of
    /// the account's. Its own provider's (by an alias too), and one that
    /// names none (kept before it was noted), are used.
    #[tokio::test]
    async fn a_sign_in_held_for_another_provider_is_never_sent() {
        use crate::signed_in::{Beside, Held};
        let dir = std::env::temp_dir().join(format!("pill-hub-feed-provider-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(1_000)), Vec::new());
        let of = |provider: &str| {
            let mut view = account("Claude Max", AccountKind::SignIn, "account:Claude Max");
            view.provider = provider.into();
            view
        };
        let held_for = |provider: Option<&str>| {
            let beside = Beside { expires_at: Some(1_000 + 60_000), ..Beside::default() };
            let mut held = Held::from_pasted("codex-access-secret", &beside, 0).unwrap();
            held.provider = provider.map(str::to_owned);
            held.to_secret()
        };

        keys.put_secret("account:Claude Max", &held_for(Some("codex")), 1).unwrap();
        for provider in ["claude", "anthropic", "my-proxy", ""] {
            let claude = of(provider);
            match feed.current(&claude).await {
                Err(CredentialError::SignIn(why)) => {
                    assert!(why.contains("holds a sign-in for `codex`") && why.contains("sign in again"), "{why}");
                    // An account that names no provider is told so, never an empty name.
                    assert!(!why.contains("``") && !why.contains("` `"), "{why}");
                    if provider.is_empty() {
                        assert!(why.contains("this account names no provider"), "{why}");
                    }
                    assert!(!why.contains("codex-access-secret"), "{why}");
                }
                Err(other) => panic!("{provider:?}: {other}"),
                Ok(credential) => panic!("{provider:?}: a codex sign-in was sent as {}", credential.secret.expose()),
            }
            assert!(matches!(feed.refresh(&claude, &Credential { secret: Secret::new(String::new()), version: 0, expires_at: None, account_id: None, project: None }).await, Err(CredentialError::SignIn(_))));
            assert!(matches!(feed.renew_ahead(&claude, 24 * 3_600_000).await, Err(CredentialError::SignIn(why)) if why.contains("holds a sign-in for `codex`")), "{provider:?}");
            assert!(feed.held_of(&claude).is_none(), "{provider:?}");
        }
        // Its own provider's, by its id or an alias, in any case.
        for provider in ["codex", "OpenAI", " chatgpt "] {
            let codex = of(provider);
            assert_eq!(feed.current(&codex).await.unwrap().secret.expose(), "codex-access-secret", "{provider:?}");
            assert!(!feed.renew_ahead(&codex, 1_000).await.unwrap(), "{provider:?}");
            assert_eq!(feed.held_of(&codex).unwrap().0.provider.as_deref(), Some("codex"), "{provider:?}");
        }
        // One that names no provider is the account's, whatever it is of.
        keys.put_secret("account:Claude Max", &held_for(None), 2).unwrap();
        for provider in ["claude", "my-proxy", ""] {
            let any = of(provider);
            assert_eq!(feed.current(&any).await.unwrap().secret.expose(), "codex-access-secret", "{provider:?}");
            assert!(!feed.renew_ahead(&any, 1_000).await.unwrap(), "{provider:?}");
            assert!(feed.held_of(&any).is_some(), "{provider:?}");
        }
        // A bare value is still no held sign-in, and is used as it is.
        keys.put_secret("account:Claude Max", "a-bare-token", 3).unwrap();
        assert!(feed.held_of(&of("claude")).is_none());
        assert_eq!(feed.current(&of("claude")).await.unwrap().secret.expose(), "a-bare-token");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// #31933 R2: a secret kept under an account's credential that does not
    /// open (a `keys.db` damaged on disk) is said to be unreadable, never
    /// passed off as nothing kept, and without the store's own words or a
    /// value; it is no held sign-in of the account's. Nothing kept is still
    /// said so.
    #[tokio::test]
    async fn a_credential_that_does_not_open_is_said_to_be_unreadable() {
        use crate::signed_in::{Beside, Held};
        let dir = scratch("feed-unreadable");
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(1_000)), Vec::new());
        let held = Held::from_pasted("unreadable-access-secret", &Beside { expires_at: Some(1_000 + 60_000), ..Beside::default() }, 0).unwrap().to_secret();
        keys.put_secret("account:Claude Max", &held, 1).unwrap();
        keys.put_secret("keys/team", "unreadable-plain-key", 1).unwrap();
        let mut signed_in = account("Claude Max", AccountKind::SignIn, "account:Claude Max");
        signed_in.provider = "claude".into();
        let by_key = account("team", AccountKind::Key, "keys/team");
        assert!(feed.held_of(&signed_in).is_some(), "the premise: a held sign-in of the account's");
        // Both made unreadable: written plain in place of what was sealed.
        let raw = rusqlite::Connection::open(dir.join("keys.db")).unwrap();
        raw.execute("UPDATE secret SET value = 'plain-value' WHERE name IN ('account:Claude Max', 'keys/team')", []).unwrap();
        assert!(keys.try_secret("account:Claude Max").is_err(), "the premise: it does not open");
        for (view, name) in [(&signed_in, "account:Claude Max"), (&by_key, "keys/team")] {
            for got in [feed.current(view).await, feed.kept(view).map(|_| -> Credential { unreachable!("a value was read") })] {
                match got {
                    Err(CredentialError::SignIn(why)) => {
                        assert!(why.contains(&format!("the secret kept under `{name}` could not be read")), "{why}");
                        assert!(why.contains("name the account's credential otherwise"), "{why}");
                        assert!(!why.contains("nothing is kept"), "{why}");
                        for raw in ["keys.db", "plain", "does not open", "unreadable-access-secret", "unreadable-plain-key"] {
                            assert!(!why.contains(raw), "{raw:?} in {why}");
                        }
                    }
                    Err(other) => panic!("{name}: {other}"),
                    Ok(credential) => panic!("{name}: handed {}", credential.secret.expose()),
                }
            }
        }
        assert!(feed.held_of(&signed_in).is_none(), "an unreadable secret is no held sign-in");
        // Nothing kept at all is said as it was.
        let missing = account("missing", AccountKind::Key, "keys/none");
        assert!(matches!(feed.current(&missing).await, Err(CredentialError::SignIn(why)) if why == "nothing is kept under the name `keys/none`"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The gateway's views of a pill-router with open model endpoints send
    /// no key: an empty credential, put nowhere. Refused all the same (it
    /// wants a key after all), there is no newer one: the member is told to
    /// add one, and the request never goes round. Keyed, the key the hub
    /// keeps, refused once with no newer one put in its place, not again.
    /// A thread's binding to one goes to the record (which writes the view
    /// on its row); what is learned of one stays here: it has no row.
    #[tokio::test]
    async fn pill_routers_views_are_keyless_or_keyed_and_never_go_round() {
        let dir = std::env::temp_dir().join(format!("pill-hub-feed-pill-router-{}-{}", std::process::id(), crate::keys::random_hex(4).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(ManualClock::at(1_000)), Vec::new());
        let mut open = account(pill_proto::api::PILL_ROUTER_GATEWAY_ANTHROPIC, AccountKind::Key, "");
        open.provider = pill_proto::api::PILL_ROUTER_PROVIDER.into();
        open.key_in = Some(KeyIn::None);
        let credential = feed.key(&open, None).unwrap();
        assert_eq!((credential.secret.expose(), credential.version), ("", 1));
        assert_eq!(feed.current(&open).await.unwrap().version, 1);
        let mut headers = hyper::HeaderMap::new();
        pill_gateway::subscription::Via::Key.put(&mut headers, open.key_in.as_ref().unwrap(), &credential).unwrap();
        assert!(headers.is_empty(), "no key is sent: {headers:?}");
        // Refused: told to add a key, never handed the same again.
        match feed.key(&open, Some(1)) {
            Err(CredentialError::SignIn(why)) => assert!(why.contains("requires an API key") && why.contains("Settings → Harnesses"), "{why}"),
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("a refused keyless view was handed a credential again"),
        }
        // Only pill-router's own views go keyless: a member's account that
        // names no key still has none.
        let mut other = open.clone();
        other.provider = "a provider".into();
        assert!(matches!(feed.key(&other, None), Err(CredentialError::SignIn(_))));
        // Keyed: the hub's key, refused once with no newer one, not again.
        let mut keyed = account(pill_proto::api::PILL_ROUTER_GATEWAY_OPENAI_RESPONSES, AccountKind::Key, pill_proto::api::PILL_ROUTER_SECRET_NAME);
        keyed.provider = pill_proto::api::PILL_ROUTER_PROVIDER.into();
        assert!(matches!(feed.key(&keyed, None), Err(CredentialError::SignIn(why)) if why.contains("nothing is kept")));
        // Given for another address: not handed on, by the feed or without
        // it, and nobody is asked to sign in.
        keys.put_pill_router_key("sk-router", "http://127.0.0.1:2", 1).unwrap();
        keyed.address = "http://127.0.0.1:1".into();
        for newer_than in [None, Some(0)] {
            assert!(matches!(feed.key(&keyed, newer_than), Err(CredentialError::Later(why)) if why == PILL_ROUTER_KEY_ELSEWHERE));
        }
        assert!(crate::decisions::kept_credential(&keys, &keyed).is_err_and(|why| why == PILL_ROUTER_KEY_ELSEWHERE));
        let version = keys.put_pill_router_key("sk-router", &keyed.address, 1).unwrap();
        assert_eq!(crate::decisions::kept_credential(&keys, &keyed).unwrap().secret.expose(), "sk-router");
        // Asked while the two change: answered once they have.
        let changing = keys.pill_router_change.write().await;
        assert!(tokio::time::timeout(Duration::from_millis(50), feed.current(&keyed)).await.is_err(), "it waits");
        drop(changing);
        assert_eq!(feed.current(&keyed).await.unwrap().secret.expose(), "sk-router");
        assert_eq!(feed.key(&keyed, None).unwrap().secret.expose(), "sk-router");
        assert!(matches!(feed.key(&keyed, Some(version)), Err(CredentialError::SignIn(_))));
        // It cannot be read (it does not open; then the store itself fails):
        // said so, by the feed and without it, never as none kept, and never
        // read again by its name alone.
        let raw = rusqlite::Connection::open(dir.join("keys.db")).unwrap();
        for broken in ["UPDATE secret SET value = 'sk-plain'", "ALTER TABLE secret RENAME TO secret_away"] {
            raw.execute(broken, []).unwrap();
            assert!(matches!(feed.key(&keyed, None), Err(CredentialError::SignIn(why)) if why.contains("could not be read") && !why.contains("sk-plain")), "{broken}");
            assert!(crate::decisions::kept_credential(&keys, &keyed).is_err_and(|why| why.contains("could not be read") && !why.contains("sk-plain")), "{broken}");
        }
        raw.execute("ALTER TABLE secret_away RENAME TO secret", []).unwrap();
        // Unreadable and given for another address: that alone is said.
        keyed.address = "http://127.0.0.1:2".into();
        assert!(matches!(feed.key(&keyed, None), Err(CredentialError::Later(why)) if why == PILL_ROUTER_KEY_ELSEWHERE));
        assert!(crate::decisions::kept_credential(&keys, &keyed).is_err_and(|why| why == PILL_ROUTER_KEY_ELSEWHERE));
        // None kept: said as none.
        keys.drop_secret(pill_proto::api::PILL_ROUTER_SECRET_NAME).unwrap();
        assert!(crate::decisions::kept_credential(&keys, &keyed).is_err_and(|why| why.contains("nothing is kept")));
        // A thread bound to a view is held here and told to the record, as
        // any binding is (this feed tells nobody: telling it fails).
        let thread: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let binding = Binding { thread: thread.clone(), account: pill_proto::api::PILL_ROUTER_GATEWAY_ANTHROPIC.into(), from: None, why: pill_gateway::hub::Why::Explore, at: 1_000 };
        assert!(feed.bind(binding).await.is_err(), "told to the record");
        assert_eq!(feed.account_of(&thread).as_deref(), Some(pill_proto::api::PILL_ROUTER_GATEWAY_ANTHROPIC));
        feed.learned(pill_proto::api::PILL_ROUTER_GATEWAY_ANTHROPIC, Learned::SignIn { cause: "401".into() }, 1_000).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_renewal_locks_of_names_no_account_uses_are_let_go() {
        let dir = std::env::temp_dir().join(format!("pill-hub-feed-locks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let tokens = Arc::new(Tokens::load(keys.clone()).unwrap());
        let (tx, _rx) = mpsc::unbounded_channel();
        let feed = Feed {
            tokens,
            keys,
            clock: Arc::new(ManualClock::at(1_000)),
            accounts: RwLock::new(Arc::from(Vec::new())),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests: Arc::new(Requests::open(&dir.join("usage.db"), Keep::default()).unwrap()),
            tell: tx,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(Vec::new()),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
                upkeep: Mutex::new(None),
};
        let kept = account("kept", AccountKind::SignIn, "account:kept");
        drop(feed.renewing("account:kept"));
        drop(feed.renewing("account:gone"));
        let held = feed.renewing("account:held-by-a-renewal");
        assert_eq!(feed.renewal_locks(), 3);
        feed.prune_renewing(std::slice::from_ref(&kept));
        // The name an account uses stays, and so does one a renewal holds now.
        assert_eq!(feed.renewal_locks(), 2);
        drop(held);
        feed.prune_renewing(&[]);
        assert_eq!(feed.renewal_locks(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_sign_in_the_hub_holds_is_used_renewed_and_kept_newer() {
        use crate::signed_in::{Beside, Held};
        let dir = std::env::temp_dir().join(format!("pill-hub-feed-signin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let tokens = Arc::new(Tokens::load(keys.clone()).unwrap());
        let clock = Arc::new(ManualClock::at(1_000));
        let (tx, _rx) = mpsc::unbounded_channel();
        let feed = Feed {
            tokens,
            keys: keys.clone(),
            clock: clock.clone(),
            accounts: RwLock::new(Arc::from(Vec::new())),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests: Arc::new(Requests::open(&dir.join("usage.db"), Keep::default()).unwrap()),
            tell: tx,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(Vec::new()),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
                upkeep: Mutex::new(None),
};
        let sub = account("Claude Max", AccountKind::SignIn, "account:Claude Max");
        // Not signed in yet: says what to do.
        assert!(matches!(feed.current(&account("new", AccountKind::SignIn, "")).await, Err(CredentialError::SignIn(why)) if why.contains("paste")));

        // A bare token with nothing to renew it: used, never said to lapse; refused, it needs signing in again.
        keys.put_secret("account:Claude Max", &Held::from_pasted("tok-1", &Beside::default(), 0).unwrap().to_secret(), 1).unwrap();
        let first = feed.current(&sub).await.unwrap();
        assert_eq!((first.secret.expose(), first.expires_at), ("tok-1", None));
        assert!(matches!(feed.refresh(&sub, &first).await, Err(CredentialError::SignIn(why)) if why.contains("no refresh token") && why.contains("sign in again")));
        // Signed in again meanwhile: the newer one.
        keys.put_secret("account:Claude Max", &Held::from_pasted("tok-2", &Beside { expires_at: Some(5_000), ..Beside::default() }, 0).unwrap().to_secret(), 2).unwrap();
        let second = feed.refresh(&sub, &first).await.unwrap();
        assert_eq!(second.secret.expose(), "tok-2");
        // Lapsed with nothing to renew it.
        clock.set(6_000);
        assert!(matches!(feed.current(&sub).await, Err(CredentialError::SignIn(why)) if why.contains("lapsed")));

        // With a refresh token: renewed at its provider before it is used, and kept as a newer version.
        let (url, seen) = crate::signed_in::tests::endpoint(vec![(200, r#"{"access_token":"tok-3","expires_in":3600}"#), (503, "busy")]).await;
        let beside = Beside { refresh_token: Some("r".into()), token_url: Some(url), expires_at: Some(5_500), ..Beside::default() };
        let renewable = Held::from_pasted("tok-lapsed", &beside, 0).unwrap();
        let before = keys.put_secret("account:Claude Max", &renewable.to_secret(), 3).unwrap();
        let third = feed.current(&sub).await.unwrap();
        assert_eq!((third.secret.expose(), third.expires_at), ("tok-3", Some(6_000 + 3_600_000)));
        assert!(third.version > before);
        assert_eq!(Held::from_secret(&keys.secret("account:Claude Max").unwrap().0).access, "tok-3");
        // Refused at once after it was renewed: not renewed again in a loop, it needs signing in.
        assert!(matches!(feed.refresh(&sub, &third).await, Err(CredentialError::SignIn(why)) if why.contains("just renewed")));
        // A while later, the provider busy: not now, and the account is not lost.
        clock.set(6_000 + RENEWED_LATELY_MS + 1);
        assert!(matches!(feed.refresh(&sub, &third).await, Err(CredentialError::Later(_))));
        assert_eq!(seen.await.unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn renewals_of_one_credential_take_turns_and_a_late_one_takes_what_the_first_kept() {
        use crate::signed_in::{Beside, Held};
        let dir = std::env::temp_dir().join(format!("pill-hub-feed-turns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let tokens = Arc::new(Tokens::load(keys.clone()).unwrap());
        let clock = Arc::new(ManualClock::at(1_000));
        let (tx, _rx) = mpsc::unbounded_channel();
        let feed = Arc::new(Feed {
            tokens,
            keys: keys.clone(),
            clock: clock.clone(),
            accounts: RwLock::new(Arc::from(Vec::new())),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests: Arc::new(Requests::open(&dir.join("usage.db"), Keep::default()).unwrap()),
            tell: tx,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(Vec::new()),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
                upkeep: Mutex::new(None),
});
        let sub = account("Codex Pro", AccountKind::SignIn, "account:Codex Pro");
        // The provider rotates the refresh token: a second renewal with the old one would be refused for good.
        let (url, seen) = crate::signed_in::tests::endpoint(vec![(200, r#"{"access_token":"tok-2","refresh_token":"r-2","expires_in":3600}"#)]).await;
        let beside = Beside { refresh_token: Some("r-1".into()), token_url: Some(url), ..Beside::default() };
        keys.put_secret("account:Codex Pro", &Held::from_pasted("tok-1", &beside, 0).unwrap().to_secret(), 1).unwrap();
        let first = feed.current(&sub).await.unwrap();
        // Five requests refused at once, each asking for a renewal of the same version.
        let asks: Vec<_> = (0..5)
            .map(|_| {
                let (feed, sub, first) = (feed.clone(), sub.clone(), first.clone());
                tokio::spawn(async move { feed.refresh(&sub, &first).await })
            })
            .collect();
        for ask in asks {
            let got = ask.await.unwrap().expect("every one takes the renewal, and none is told to sign in again");
            assert_eq!((got.secret.expose(), got.version), ("tok-2", first.version + 1));
        }
        // One renewal reached the provider; the rotated refresh token is what is kept.
        assert_eq!(Held::from_secret(&keys.secret("account:Codex Pro").unwrap().0).refresh.as_deref(), Some("r-2"));
        // Signed in again since a version was refused: the new sign-in stands, and nothing is renewed.
        clock.set(1_000 + RENEWED_LATELY_MS + 1);
        let stale = feed.current(&sub).await.unwrap();
        keys.put_secret("account:Codex Pro", &Held::from_pasted("tok-3", &Beside::default(), 0).unwrap().to_secret(), 2).unwrap();
        let got = feed.refresh(&sub, &stale).await.unwrap();
        assert_eq!(got.secret.expose(), "tok-3");
        assert_eq!(seen.await.unwrap().len(), 1, "the rotated refresh token was never sent twice");
        // A renewal kept only over the version it renewed.
        let (_, version) = keys.secret("account:Codex Pro").unwrap();
        assert_eq!(keys.put_secret_if("account:Codex Pro", "late", version - 1, 3).unwrap(), None);
        assert_eq!(keys.put_secret_if("account:Codex Pro", "next", version, 3).unwrap(), Some(version + 1));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_gateway_is_started_with_two_arenas_beside_what_the_hub_was_given() {
        assert_eq!(tunables(None), "glibc.malloc.arena_max=2");
        assert_eq!(tunables(Some("glibc.malloc.tcache_count=0".into())), "glibc.malloc.tcache_count=0:glibc.malloc.arena_max=2");
        assert_eq!(tunables(Some("glibc.malloc.arena_max=4".into())), "glibc.malloc.arena_max=4");
    }

    /// A feed for a keeper under `dir`, with nothing in it.
    fn empty_feed(dir: &Path) -> Arc<Feed> {
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let tokens = Arc::new(Tokens::load(keys.clone()).unwrap());
        let (tx, _rx) = mpsc::unbounded_channel();
        Arc::new(Feed {
            tokens,
            keys,
            clock: Arc::new(ManualClock::at(1_000)),
            accounts: RwLock::new(Arc::from(Vec::new())),
            bound: RwLock::new(HashMap::new()),
            arriving: Mutex::new(HashMap::new()),
            models: Mutex::new(BTreeMap::new()),
            requests: Arc::new(Requests::open(&dir.join("usage.db"), Keep::default()).unwrap()),
            tell: tx,
            replaced: AtomicU64::new(0),
            renewer: Renewer::new(Vec::new()),
            renewing: Mutex::new(HashMap::new()),
            minting: MintState::default(),
            upkeep: Mutex::new(None),
        })
    }

    /// Wait at most ten seconds for `ready`.
    async fn until(what: &str, ready: impl Fn() -> bool) {
        let by = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(Instant::now() < by, "{what}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// A kept port is waited for longer on Windows, where the connections a
    /// closed listener accepted hold it a while.
    #[test]
    fn a_kept_port_is_waited_for_as_long_as_its_system_may_hold_it() {
        let window = PORT_RETRY.every * (PORT_RETRY.looks - 1);
        assert_eq!(window, if cfg!(windows) { Duration::from_secs(4) } else { Duration::from_millis(800) });
    }

    /// How a test keeps a gateway: short waits, and a taken port left at the
    /// first look.
    fn keeping_at(program: &Path, data: &Path) -> Keeping {
        Keeping {
            program: program.to_owned(),
            data: data.to_owned(),
            listen: "127.0.0.1:0".into(),
            more: None,
            drain_most: Duration::from_secs(1),
            probation_most: Duration::from_secs(20),
            port_retry: ONE_LOOK,
        }
    }

    /// A stand-in's loop: it runs until it is told to stop, and at most 30
    /// seconds, so a test that fails leaves nothing running for long.
    const LOOP: &str = "i=0\nwhile [ $i -lt 150 ]; do sleep 0.2; i=$((i+1)); done\n";

    /// Waits at most `secs` seconds for `ready`.
    async fn until_within(secs: u64, what: &str, ready: impl Fn() -> bool) {
        let by = Instant::now() + Duration::from_secs(secs);
        while !ready() {
            assert!(Instant::now() < by, "{what}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    #[cfg(unix)]
    /// A start of the hub that fails after its gateway was begun stops the
    /// gateway it started, and forgets its process id; a gateway it found
    /// running from an earlier start (adopted) is left running.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn abandoning_stops_the_gateway_this_start_began_and_never_an_adopted_one() {
        let root = std::env::temp_dir().join(format!("pill-hub-abandon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("gateway-stand-in");
        stand_in(&program, "v1");

        // Begun by this start: stopped again.
        let own = root.join("own");
        std::fs::create_dir_all(&own).unwrap();
        let kept = Kept::start(keeping_at(&program, &own), empty_feed(&own)).unwrap();
        until("the gateway was not started", || kept.view().pid.is_some_and(|pid| is_ours(pid, &own.join(SETUP_FILE)))).await;
        let view = kept.view();
        let pid = view.pid.unwrap();
        assert!(!view.adopted);
        kept.abandon();
        until("the gateway this start began is still running", || !is_ours(pid, &own.join(SETUP_FILE))).await;
        assert!(!own.join(PID_FILE).exists(), "the stopped gateway's process id was kept");
        assert!(!own.join(PROGRAM_FILE).exists(), "the stopped gateway's program record was kept");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(kept.view().starts, 1, "the keeper started another gateway once abandoned");

        // Running from an earlier start, and taken as it was: left running.
        let earlier = root.join("earlier");
        std::fs::create_dir_all(&earlier).unwrap();
        let (mut running, setup) = started_by_an_earlier_hub(&earlier, &program);
        let pid = running.id();
        until("the earlier gateway did not come up", || is_ours(pid, &setup)).await;
        let kept = Kept::start(keeping_at(&program, &earlier), empty_feed(&earlier)).unwrap();
        until("the earlier gateway was not adopted", || kept.view().adopted).await;
        kept.abandon();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let still = is_ours(pid, &setup);
        let _ = running.kill();
        let _ = running.wait();
        assert!(still, "an adopted gateway was stopped");
        assert_eq!(kept.view().starts, 0, "a gateway was started beside the adopted one");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A scratch folder of its own.
    fn scratch(name: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("pill-hub-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A port nothing listens on now on IPv4 or IPv6 loopback, for a test
    /// to bind. It is chosen below the kernel's ephemeral range
    /// ([`ports_below_ephemeral`]), so no sibling test's `bind(:0)` (nor
    /// [`listening`]'s own fallback) is ever handed it meanwhile, and never
    /// twice in this process. Nor do test processes run side by side share
    /// one: each is claimed for this process until it ends
    /// ([`ports::claimed`]). Each process starts at a random place in the
    /// range, so they seldom look at the same ports.
    ///
    /// It is looked at by connecting, never by binding: a socket bound
    /// here and let go is still held, listening, by any child another
    /// test's thread forks meanwhile, until that child execs (as a file
    /// just written is busy, wiki `engineering/test-fixture-exec-safety`),
    /// and the test's own bind of the port would fail.
    ///
    /// So a test that binds the port, lets it go and binds it again (or
    /// whose code under test does, as [`listening`] does) must first wait
    /// for the port to be let go of: [`until_let_go`] before the next bind,
    /// or bind with [`bind_once_let_go`].
    fn free_port() -> u16 {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        static START: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        let ports = ports_below_ephemeral();
        let span = u64::from(ports.end - ports.start);
        let start = *START.get_or_init(|| std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), std::process::id()) % span);
        ports::free_in(ports, start, &NEXT)
    }

    /// The loopback port helpers the hub's and the node's integration tests
    /// share (`tests/common/ports.rs`): which ports, and when one is free.
    #[allow(dead_code)]
    mod ports {
        include!("../tests/common/ports.rs");
    }
    use ports::{has_ipv6_loopback, listened_on, ports_below, taken};

    /// Binds `at`, waiting (at most ten seconds) while a socket on it that
    /// this process let go of is still held by a child another test's
    /// thread forked meanwhile, until that child execs.
    fn bind_once_let_go(at: SocketAddr) -> std::net::TcpListener {
        let by = Instant::now() + Duration::from_secs(10);
        loop {
            match std::net::TcpListener::bind(at) {
                Ok(listener) => return listener,
                Err(err) if err.kind() == std::io::ErrorKind::AddrInUse && Instant::now() < by => std::thread::sleep(Duration::from_millis(10)),
                Err(err) => panic!("{at}: {err}"),
            }
        }
    }

    /// Waits (at most ten seconds) until nothing listens on `at`: a
    /// listener on it this process let go of may still be held by a child
    /// another test's thread forked meanwhile, until that child execs.
    async fn until_let_go(at: SocketAddr) {
        let by = Instant::now() + Duration::from_secs(10);
        while tokio::task::spawn_blocking(move || listened_on(at)).await.unwrap() {
            assert!(Instant::now() < by, "{at} is still listened on");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The ports [`free_port`] chooses from: the half below the kernel's
    /// ephemeral range, by [`ports::fixed_ports`] from what Linux says of
    /// it, read once.
    fn ports_below_ephemeral() -> std::ops::Range<u16> {
        static PORTS: std::sync::OnceLock<std::ops::Range<u16>> = std::sync::OnceLock::new();
        PORTS.get_or_init(ports::fixed_ports).clone()
    }

    /// Only a refused connection (or any error on IPv6 where the machine
    /// has no IPv6 loopback) leaves a port free; a timeout, as from a full
    /// accept backlog, or any other error leaves it taken.
    #[test]
    fn a_port_is_free_only_when_a_connection_to_it_is_refused() {
        use std::io::{Error, ErrorKind};
        let v4 = at("127.0.0.1:20000");
        let v6 = at("[::1]:20000");
        let failed = |kind: ErrorKind| Err(Error::from(kind));
        assert!(taken(v4, &Ok(()), true));
        assert!(!taken(v4, &failed(ErrorKind::ConnectionRefused), true));
        assert!(!taken(v6, &failed(ErrorKind::ConnectionRefused), true));
        for kind in [ErrorKind::TimedOut, ErrorKind::ConnectionReset, ErrorKind::AddrNotAvailable, ErrorKind::NetworkUnreachable, ErrorKind::PermissionDenied] {
            assert!(taken(v4, &failed(kind), true), "{kind:?} on IPv4 left the port free");
            assert!(taken(v4, &failed(kind), false), "{kind:?} on IPv4 left the port free without IPv6 loopback");
            assert!(taken(v6, &failed(kind), true), "{kind:?} on IPv6 loopback left the port free");
        }
        for kind in [ErrorKind::AddrNotAvailable, ErrorKind::NetworkUnreachable] {
            assert!(!taken(v6, &failed(kind), false), "{kind:?} where there is no IPv6 loopback left the port taken");
        }
    }

    /// What a look for a free port that panicked said, and how many
    /// connections it made, each ending as `connect` says.
    fn looked_until_panicked(ipv6_loopback: bool, connect: impl FnMut(SocketAddr) -> std::io::Result<()>) -> String {
        let given = AtomicU64::new(0);
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ports::free_in_by(16384..32768, 0, &given, ipv6_loopback, connect)));
        let said = panicked.expect_err("the look gave a port");
        said.downcast_ref::<String>().cloned().or_else(|| said.downcast_ref::<&str>().map(|said| said.to_string())).unwrap_or_default()
    }

    /// Connections to one loopback address that time out three times in a
    /// row stop the look, naming the address and a firewall as the likely
    /// cause; any other end in between, on that address, starts the count
    /// again, and the other address's ends never touch it.
    #[test]
    fn three_timeouts_in_a_row_on_one_loopback_address_stop_the_look_and_anything_else_starts_the_count_again() {
        use std::io::{Error, ErrorKind};
        let timed_out = || Err::<(), _>(Error::from(ErrorKind::TimedOut));
        let refused = || Err::<(), _>(Error::from(ErrorKind::ConnectionRefused));
        let (v4, v6) = (at("127.0.0.1:20000"), at("[::1]:20000"));

        let mut count = ports::TimedOutInARow::default();
        for (to, connected) in [(v4, timed_out()), (v4, timed_out()), (v4, refused()), (v4, timed_out()), (v4, Ok(())), (v4, timed_out()), (v4, timed_out())] {
            count.after(to, &connected);
        }
        assert_eq!(count.counts(), (2, 0));
        // The other address's timeouts count apart, and its refusals set
        // nothing back here.
        count.after(v6, &timed_out());
        count.after(v6, &refused());
        count.after(v6, &timed_out());
        count.after(v6, &timed_out());
        assert_eq!(count.counts(), (2, 2));
        count.after(v6, &Err(Error::from(ErrorKind::AddrNotAvailable)));
        assert_eq!(count.counts(), (2, 0));
        let third = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| count.after(v4, &timed_out())));
        let said = third.expect_err("a third timeout in a row went by");
        let said = said.downcast_ref::<String>().cloned().unwrap_or_default();
        assert!(said.contains("3 connections in a row to loopback 127.0.0.1 timed out") && said.contains("firewall") && said.contains("`lo`"), "{said}");

        // A look where IPv4 loopback drops everything stops at its third
        // port, never probing IPv6 (each port already taken on IPv4).
        let mut tried = Vec::new();
        let said = looked_until_panicked(true, |to| {
            tried.push(to);
            timed_out()
        });
        assert!(said.contains("loopback 127.0.0.1 timed out"), "{said}");
        assert_eq!(tried.len(), 3, "{tried:?}");
        assert!(tried.iter().all(SocketAddr::is_ipv4), "{tried:?}");

        // One where IPv6 loopback alone drops everything (an ip6tables rule,
        // say), IPv4's refusals in between: stopped all the same, at the
        // third port, naming [::1].
        let mut tried = Vec::new();
        let said = looked_until_panicked(true, |to| {
            tried.push(to);
            if to.is_ipv4() { refused() } else { timed_out() }
        });
        assert!(said.contains("loopback [::1] timed out"), "{said}");
        assert_eq!(tried.len(), 6, "{tried:?}");

        // Timeouts broken by an answer never stop it: a few full backlogs
        // in a row are passed over, and the first free port given.
        let mut tried = 0;
        let given = AtomicU64::new(0);
        let port = ports::free_in_by(16384..32768, 0, &given, true, |_| {
            tried += 1;
            match tried {
                1 | 2 | 4 | 5 => timed_out(),
                3 => Ok(()),
                _ => refused(),
            }
        });
        assert_eq!((port, tried), (16389, 7));

        // Where there is no IPv6 loopback, IPv6's errors leave a port free
        // and set its count back.
        let given = AtomicU64::new(0);
        let port = ports::free_in_by(16384..32768, 0, &given, false, |to| if to.is_ipv4() { refused() } else { Err(Error::from(ErrorKind::AddrNotAvailable)) });
        assert_eq!(port, 16384);
    }

    /// The ports lie in the half below the ephemeral range said (or the
    /// system's default), as the integration tests' helpers give them.
    #[test]
    fn ports_lie_below_the_ephemeral_range_as_the_integration_tests_give_them() {
        assert_eq!(ports_below(Some("32768\t60999\n"), true), 16384..32768);
        assert_eq!(ports_below(Some("49152 65535"), true), 24576..49152);
        assert_eq!(ports_below(Some("4096 65535"), true), 2048..4096);
        assert_eq!(ports_below(None, true), 16384..32768);
        assert_eq!(ports_below(Some("not ports"), true), 16384..32768);
        assert_eq!(ports_below(None, false), 24576..49152);
        let ports = ports_below_ephemeral();
        let picked = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert!(!ports.contains(&picked), "the system picked {picked}, inside {ports:?}");
        let port = free_port();
        assert!(ports.contains(&port), "{port} outside {ports:?}");
    }

    /// An ephemeral range from the low ports leaves none below it: said at
    /// once, naming the range, not left to come back as a race.
    #[test]
    #[should_panic(expected = "the system's ephemeral ports start at 1024, under 4096")]
    fn an_ephemeral_range_from_the_low_ports_is_refused() {
        ports_below(Some("1024 65535"), true);
    }

    fn at(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    fn nothing_held(_: SocketAddr) -> bool {
        false
    }

    /// The loopback listener a gateway on `address` has beside it, where a
    /// wildcard needs one ([`WILDCARD_HAS_LOOPBACK`]).
    fn beside(address: SocketAddr) -> Vec<SocketAddr> {
        its_own(address, WILDCARD_HAS_LOOPBACK).split_off(1)
    }

    /// Where a wildcard does not have loopback to itself (macOS, Windows),
    /// a gateway on one listens on its family's loopback too, on the same
    /// port, and only that listener opens the tunnel: another program may
    /// have the address beside the wildcard, and be sent what goes there.
    /// Where it does (Linux), the wildcard is enough.
    #[test]
    fn a_wildcard_opens_the_tunnel_alone_only_where_it_has_loopback_to_itself() {
        let dir = scratch("listen-wildcard");
        for (any, loopback, other) in [("0.0.0.0:7422", "127.0.0.1:7422", "[::1]:7422"), ("[::]:7422", "[::1]:7422", "127.0.0.1:7422")] {
            let (any, loopback, other) = (at(any), at(loopback), at(other));
            let elsewhere = listening_where(&dir, any, &nothing_held, false);
            assert_eq!(elsewhere, Listening { listen: vec![any], listen_optional: vec![loopback], tunnel: Some(loopback) });
            assert_eq!(its_own(any, false), [any, loopback], "both are looked at before the port is left");
            assert!(!covers(any, loopback, false), "a wildcard alone opened the tunnel");
            assert!(covers(loopback, loopback, false));

            let linux = listening_where(&dir, any, &nothing_held, true);
            assert_eq!(linux, Listening { listen: vec![any], listen_optional: vec![], tunnel: Some(loopback) });
            assert_eq!(its_own(any, true), [any]);
            assert!(covers(any, loopback, true) && !covers(any, other, true));
        }
        // Another address is its own anywhere.
        for (one, wildcard_has_loopback) in [("127.0.0.1:7422", false), ("100.64.0.10:7422", false), ("100.64.0.10:7422", true)] {
            assert_eq!(its_own(at(one), wildcard_has_loopback), [at(one)]);
        }
        assert!(!covers(at("100.64.0.10:7422"), at("127.0.0.1:7422"), true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A port a wildcard was given is taken once another program has it on
    /// loopback alone.
    #[test]
    fn a_wildcards_port_is_taken_by_a_program_on_its_loopback() {
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = other.local_addr().unwrap().port();
        assert!(super::taken(at(&format!("0.0.0.0:{p}"))));
        assert!(super::taken(at(&format!("127.0.0.1:{p}"))));
    }

    /// Loopback listens alone and is the tunnel's; a wildcard listens with
    /// no more than it needs beside it ([`beside`]) and the tunnel goes to
    /// its family's loopback.
    #[test]
    fn loopback_and_wildcard_listen_alone_and_tunnel_to_loopback() {
        let dir = scratch("listen-plain");
        let p = free_port();
        let v4 = at(&format!("127.0.0.1:{p}"));
        assert_eq!(listening(&dir, v4, &nothing_held), Listening { listen: vec![v4], listen_optional: vec![], tunnel: Some(v4) });
        let v6 = at(&format!("[::1]:{p}"));
        assert_eq!(listening(&dir, v6, &nothing_held), Listening { listen: vec![v6], listen_optional: vec![], tunnel: Some(v6) });
        let any4 = at(&format!("0.0.0.0:{p}"));
        assert_eq!(listening(&dir, any4, &nothing_held), Listening { listen: vec![any4], listen_optional: beside(any4), tunnel: Some(at(&format!("127.0.0.1:{p}"))) });
        let any6 = at(&format!("[::]:{p}"));
        assert_eq!(listening(&dir, any6, &nothing_held), Listening { listen: vec![any6], listen_optional: beside(any6), tunnel: Some(at(&format!("[::1]:{p}"))) });
        assert!(!dir.join(TUNNEL_ADDRESS_FILE).exists(), "a loopback port was kept where none was chosen");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One non-loopback IP (a tailnet's) takes no loopback connection: the
    /// gateway listens on its family's loopback too, on the same port.
    #[test]
    fn one_non_loopback_ip_gets_a_loopback_listener_on_the_same_port() {
        let dir = scratch("listen-tailnet");
        let p = free_port();
        let tailnet = at(&format!("100.64.0.10:{p}"));
        let same = at(&format!("127.0.0.1:{p}"));
        assert_eq!(listening(&dir, tailnet, &nothing_held), Listening { listen: vec![tailnet], listen_optional: vec![same], tunnel: Some(same) });
        assert!(!dir.join(TUNNEL_ADDRESS_FILE).exists());
        // IPv6 (a unique local address), where this machine has IPv6 loopback.
        if has_ipv6_loopback() {
            let p6 = free_port();
            let ula = at(&format!("[fd7a:115c:a1e0::1]:{p6}"));
            let same6 = at(&format!("[::1]:{p6}"));
            assert_eq!(listening(&dir, ula, &nothing_held), Listening { listen: vec![ula], listen_optional: vec![same6], tunnel: Some(same6) });
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// The same port on loopback taken by another program: a free one,
    /// kept privately, and the same one at the next start.
    #[test]
    fn a_loopback_port_taken_by_another_program_is_replaced_by_one_kept() {
        // The kept port is one the kernel hands out (`listening` binds `:0`
        // for it and lets it go), so a sibling test's `bind(:0)` may be
        // given it before it is bound again here, or a child another test's
        // thread forked meanwhile still hold it until it execs. A round that
        // loses it so is played again, a few at most: a keeper that does not
        // keep its port loses every round, and fails.
        const ROUNDS: u32 = 5;
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = other.local_addr().unwrap().port();
        let tailnet = at(&format!("100.64.0.10:{p}"));
        for round in 1..=ROUNDS {
            let last = round == ROUNDS;
            let dir = scratch("listen-taken");
            let first = listening(&dir, tailnet, &nothing_held);
            let tunnel = first.tunnel.expect("a loopback port");
            assert!(tunnel.ip().is_loopback() && tunnel.port() != p && tunnel.port() != 0, "{tunnel}");
            assert_eq!((first.listen.clone(), first.listen_optional.clone()), (vec![tailnet], vec![tunnel]));
            let kept = dir.join(TUNNEL_ADDRESS_FILE);
            assert_eq!(std::fs::read_to_string(&kept).unwrap(), tunnel.to_string());
            assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
            // The next start, the same port still taken: the kept one again.
            let again = listening(&dir, tailnet, &nothing_held);
            if again != first && !last {
                eprintln!("round {round}: kept {tunnel} was taken meanwhile ({again:?}); again");
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            }
            assert_eq!(again, first);
            // The kept one held by the gateway running now is its, not taken.
            let busy = match std::net::TcpListener::bind(tunnel) {
                Ok(busy) => busy,
                Err(err) if !last => {
                    eprintln!("round {round}: kept {tunnel} was taken meanwhile ({err}); again");
                    let _ = std::fs::remove_dir_all(&dir);
                    continue;
                }
                Err(err) => panic!("{tunnel}: {err}"),
            };
            assert_eq!(listening(&dir, tailnet, &|at| at == tunnel), first);
            drop(busy);
            let _ = std::fs::remove_dir_all(&dir);
            break;
        }
        drop(other);
    }

    /// The same port on loopback held by this hub's own running gateway is
    /// never taken for another program's: the tunnel stays where it is.
    #[test]
    fn a_loopback_port_the_running_gateway_holds_is_kept() {
        let dir = scratch("listen-held");
        let ours = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = ours.local_addr().unwrap().port();
        let tailnet = at(&format!("100.64.0.10:{p}"));
        let same = at(&format!("127.0.0.1:{p}"));
        assert_eq!(listening(&dir, tailnet, &|at| at == same), Listening { listen: vec![tailnet], listen_optional: vec![same], tunnel: Some(same) });
        assert!(!dir.join(TUNNEL_ADDRESS_FILE).exists());
        drop(ours);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What a hub on `data` that has its gateway listen on `listen` keeps.
    fn keeping_on(program: &Path, data: &Path, listen: &str) -> Keeping {
        Keeping { program: program.into(), data: data.into(), listen: listen.into(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }
    }

    /// The gateway's own port, kept from an earlier start and taken by
    /// another program since: a new one, kept in its place. While it is
    /// free, or the running gateway's, it stays.
    #[test]
    fn a_kept_port_taken_by_another_program_is_replaced_by_one_kept() {
        let dir = scratch("address-taken");
        let keeping = keeping_on(Path::new("unused"), &dir, "127.0.0.1:0");
        let kept = dir.join(ADDRESS_FILE);
        let free = at(&format!("127.0.0.1:{}", free_port()));
        private(&kept, &free.to_string()).unwrap();
        assert_eq!(address(&keeping, &nothing_held), Ok(free), "a kept port that is free was changed");

        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = other.local_addr().unwrap();
        private(&kept, &busy.to_string()).unwrap();
        assert_eq!(address(&keeping, &|at| at == busy), Ok(busy), "the running gateway's own port was taken for another program's");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), busy.to_string());

        let new = address(&keeping, &nothing_held).unwrap();
        assert!(new.ip() == busy.ip() && new.port() != busy.port() && new.port() != 0, "{new}");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), new.to_string());
        #[cfg(unix)]
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
        // The next start finds the new one, here with its gateway on it.
        assert_eq!(address(&keeping, &|at| at == new), Ok(new));
        drop(other);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A port that is named is never changed, taken or not.
    #[test]
    fn a_named_port_taken_by_another_program_stays_as_it_is_set() {
        let dir = scratch("address-named");
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = other.local_addr().unwrap();
        assert_eq!(address(&keeping_on(Path::new("unused"), &dir, &busy.to_string()), &nothing_held), Ok(busy));
        assert!(!dir.join(ADDRESS_FILE).exists());
        drop(other);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An IP this machine does not have yet is no reason to change the
    /// port, nor for the hub not to start (192.0.2.1 is for documentation:
    /// no machine has it).
    #[test]
    fn a_kept_port_on_an_ip_that_is_not_up_stays() {
        let dir = scratch("address-down");
        let kept = at("192.0.2.1:7422");
        private(&dir.join(ADDRESS_FILE), &kept.to_string()).unwrap();
        assert_eq!(address(&keeping_on(Path::new("unused"), &dir, "192.0.2.1:0"), &nothing_held), Ok(kept));
        assert_eq!(std::fs::read_to_string(dir.join(ADDRESS_FILE)).unwrap(), kept.to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A hub started while another program has its kept port: its gateway is
    /// told to listen on the new one, which is the one the hub gives out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hub_whose_kept_port_is_taken_starts_its_gateway_on_the_new_one() {
        let root = scratch("start-taken");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = other.local_addr().unwrap();
        private(&data.join(ADDRESS_FILE), &busy.to_string()).unwrap();
        let kept = Kept::start(keeping_on(&program, &data, "127.0.0.1:0"), empty_feed(&data)).unwrap();
        let new = kept.address();
        assert_ne!(new, busy);
        assert_eq!(setup_listen(&data), vec![new.to_string()]);
        assert_eq!(kept.tunnel_address(), Some(new));
        assert_eq!(std::fs::read_to_string(data.join(ADDRESS_FILE)).unwrap(), new.to_string());
        until("no gateway was started", || kept.view().starts == 1).await;
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway of an earlier start that holds the kept port is taken as it
    /// is, on that port, whether or not its setup says where it listens.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_on_its_kept_port_is_taken_as_it_is() {
        let root = scratch("adopt-kept-port");
        let program = listening_stand_in(&root);
        for said in [true, false] {
            let data = root.join(format!("data-{said}"));
            std::fs::create_dir_all(&data).unwrap();
            // The port the running gateway listens on, as its socket would.
            let ours = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = ours.local_addr().unwrap();
            private(&data.join(ADDRESS_FILE), &port.to_string()).unwrap();
            let (mut running, pid) = running_with(&program, &data, &[port.to_string()]);
            let setup = data.join(SETUP_FILE);
            if !said {
                std::fs::write(&setup, json!({ "gateway": {}, "link": {} }).to_string()).unwrap();
            }
            until("the earlier gateway did not come up", || is_ours(pid, &setup)).await;
            let kept = Kept::start(keeping_on(&program, &data, "127.0.0.1:0"), empty_feed(&data)).unwrap();
            assert_eq!(kept.address(), port, "the running gateway's own port was taken for another program's (said: {said})");
            until("the running gateway was not adopted", || kept.view().adopted).await;
            assert_eq!((kept.view().pid, kept.view().starts), (Some(pid), 0));
            kept.stop().await;
            let _ = running.kill();
            let _ = running.wait();
            drop(ours);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A kept port another program has only for a moment (an outgoing
    /// connection given it) is waited for, and stays.
    #[test]
    fn a_kept_port_taken_for_a_moment_stays() {
        let dir = scratch("address-brief");
        let free = at(&format!("127.0.0.1:{}", free_port()));
        private(&dir.join(ADDRESS_FILE), &free.to_string()).unwrap();
        let brief = bind_once_let_go(free);
        // Looks for ten seconds at most, and ends at the first that finds
        // it free.
        let keeping = Keeping { port_retry: PortRetry { looks: 500, every: Duration::from_millis(20) }, ..keeping_on(Path::new("unused"), &dir, "127.0.0.1:0") };
        let looking = std::thread::spawn(move || address(&keeping, &nothing_held));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!looking.is_finished(), "a port taken at the first look was given up, or not looked at");
        drop(brief);
        assert_eq!(looking.join().unwrap(), Ok(free));
        assert_eq!(std::fs::read_to_string(dir.join(ADDRESS_FILE)).unwrap(), free.to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// Another program takes the gateway's kept port while the hub runs and
    /// no gateway has it: the next one is started on another, which is kept
    /// and told to whoever is told where the gateway is, and sandboxes are
    /// sent nothing at either. While the port is the gateway's own to have,
    /// one started again has the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_port_lost_while_the_hub_runs_is_replaced_by_one_kept() {
        let root = scratch("lost-running");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let first = at(&format!("127.0.0.1:{}", free_port()));
        private(&data.join(ADDRESS_FILE), &first.to_string()).unwrap();
        let kept = Kept::start(keeping_on(&program, &data, "127.0.0.1:0"), empty_feed(&data)).unwrap();
        let told: Arc<Mutex<Vec<SocketAddr>>> = Arc::default();
        let into = told.clone();
        kept.on_address(move |address| into.lock().unwrap().push(address));
        let up = |starts: u64| kept.view().starts == starts && kept.view().pid.is_some_and(|pid| is_ours(pid, &data.join(SETUP_FILE)));
        until("no gateway was started", || up(1)).await;
        assert_eq!(kept.address(), first);

        // Nobody took it: the same again.
        kill(kept.view().pid.unwrap());
        until("no gateway was started again", || up(2)).await;
        assert_eq!((kept.address(), setup_listen(&data)), (first, vec![first.to_string()]));

        // Taken: another, everywhere.
        let other = bind_once_let_go(first);
        kill(kept.view().pid.unwrap());
        until("no gateway was started once its port was lost", || up(3)).await;
        let new = kept.address();
        assert!(new.ip() == first.ip() && new != first, "{new}");
        assert_eq!(setup_listen(&data), vec![new.to_string()]);
        assert_eq!(std::fs::read_to_string(data.join(ADDRESS_FILE)).unwrap(), new.to_string());
        assert_eq!((kept.view().address, kept.tunnel_address()), (new.to_string(), Some(new)));
        assert_eq!(*told.lock().unwrap(), vec![first, new]);
        let why = kept.tunnel_status().unwrap_err();
        assert!(why.contains("has not said") && why.contains(&new.to_string()), "{why}");
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A port that is named stays while another program has it, however
    /// often the gateway is started again; so does a kept one on an IP that
    /// is not up, which no other port would mend.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_named_port_and_one_on_an_ip_that_is_not_up_stay_while_the_hub_runs() {
        let root = scratch("lost-named");
        // Exits at once, as a gateway that cannot listen does.
        let program = root.join("gateway-stand-in");
        exec_ready_script(&program, "#!/bin/sh\nexit 1\n");
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = other.local_addr().unwrap();
        let down = at("192.0.2.1:7422");
        for (name, listen, stays) in [("named", busy.to_string(), busy), ("down", "192.0.2.1:0".to_owned(), down)] {
            let data = root.join(name);
            std::fs::create_dir_all(&data).unwrap();
            private(&data.join(ADDRESS_FILE), &stays.to_string()).unwrap();
            let kept = Kept::start(keeping_on(&program, &data, &listen), empty_feed(&data)).unwrap();
            until("the gateway was not started again", || kept.view().starts >= 3).await;
            assert_eq!(kept.address(), stays, "{name}");
            assert_eq!(setup_listen(&data)[0], stays.to_string(), "{name}");
            assert_eq!(std::fs::read_to_string(data.join(ADDRESS_FILE)).unwrap(), stays.to_string(), "{name}");
            kept.abandon();
        }
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway of an earlier start is taken as it is, its port with it,
    /// though it never had it: started just before its hub stopped, it was
    /// waiting for a hub's welcome to bind, and another program has the
    /// port. Sandboxes are sent nothing there meanwhile; once it finds so
    /// and exits, the next one is started on another port.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_that_never_had_its_port_is_replaced_on_another() {
        let root = scratch("adopt-unbound");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = other.local_addr().unwrap();
        private(&data.join(ADDRESS_FILE), &busy.to_string()).unwrap();
        let (mut running, pid) = running_with(&program, &data, &[busy.to_string()]);
        until("the earlier gateway did not come up", || is_ours(pid, &data.join(SETUP_FILE))).await;
        let kept = Kept::start(keeping_on(&program, &data, "127.0.0.1:0"), empty_feed(&data)).unwrap();
        until("the earlier gateway was not adopted", || kept.view().adopted).await;
        assert_eq!(kept.address(), busy);
        assert!(kept.tunnel_status().unwrap_err().contains("has not said"));
        let _ = running.kill();
        let _ = running.wait();
        until("no gateway was started in its place", || kept.view().starts == 1).await;
        let new = kept.address();
        assert_ne!(new, busy);
        assert_eq!(setup_listen(&data), vec![new.to_string()]);
        assert_eq!(std::fs::read_to_string(data.join(ADDRESS_FILE)).unwrap(), new.to_string());
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// How many times more [`is_ours`] takes a process for another, by its
    /// id: as where its command cannot be read for a moment.
    static MISREAD: Mutex<BTreeMap<u32, u32>> = Mutex::new(BTreeMap::new());

    pub(super) fn misread(pid: u32) -> bool {
        MISREAD.lock().unwrap().get_mut(&pid).is_some_and(|left| {
            let misread = *left > 0;
            *left = left.saturating_sub(1);
            misread
        })
    }

    #[cfg(unix)]
    /// A gateway taken from an earlier start is there, serving, and is
    /// misread as gone. Once: the next look says it is there, and none is
    /// started beside it. Again at the next look: another is started, but
    /// on the same port, never moved off it to run beside the first (the
    /// port is the first one's own, not another program's).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_misread_as_gone_keeps_its_port() {
        let root = scratch("adopt-misread");
        let program = listening_stand_in(&root);
        for misreads in [1, 2] {
            let data = root.join(format!("data-{misreads}"));
            std::fs::create_dir_all(&data).unwrap();
            // The port it listens on, as its socket would.
            let its = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = its.local_addr().unwrap();
            private(&data.join(ADDRESS_FILE), &port.to_string()).unwrap();
            let (mut running, pid) = running_with(&program, &data, &[port.to_string()]);
            until("the earlier gateway did not come up", || is_ours(pid, &data.join(SETUP_FILE))).await;
            let kept = Kept::start(keeping_on(&program, &data, "127.0.0.1:0"), empty_feed(&data)).unwrap();
            until("the earlier gateway was not adopted", || kept.view().adopted).await;
            MISREAD.lock().unwrap().insert(pid, misreads);
            until("it was never looked at", || MISREAD.lock().unwrap()[&pid] == 0).await;
            if misreads == 1 {
                // Longer than the wait before one is started again.
                tokio::time::sleep(Duration::from_millis(1_500)).await;
                assert_eq!((kept.view().pid, kept.view().adopted, kept.view().starts), (Some(pid), true, 0), "one failed look started another gateway");
            } else {
                until("no gateway was started", || kept.view().starts == 1).await;
            }
            assert_eq!(kept.address(), port, "{misreads}: moved off the running gateway's own port");
            assert_eq!(setup_listen(&data), vec![port.to_string()]);
            assert_eq!(std::fs::read_to_string(data.join(ADDRESS_FILE)).unwrap(), port.to_string());
            kept.abandon();
            let _ = running.kill();
            let _ = running.wait();
            drop(its);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A hub that starts while its gateway runs, and misreads it once: the
    /// gateway keeps its port and is taken as it is. One it goes on
    /// misreading as it starts, and knows only once it has moved off its
    /// port, is replaced by one where the hub now says the gateway is, never
    /// taken where it was; so is one whose setup does not say where that is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_misread_as_the_hub_starts_is_never_kept_where_the_hub_does_not_say() {
        let root = scratch("start-misread");
        let program = listening_stand_in(&root);
        for (misreads, said) in [(1, true), (2, true), (2, false)] {
            let data = root.join(format!("data-{misreads}-{said}"));
            std::fs::create_dir_all(&data).unwrap();
            // The port it listens on, as its socket would.
            let its = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = its.local_addr().unwrap();
            private(&data.join(ADDRESS_FILE), &port.to_string()).unwrap();
            let (mut running, pid) = running_with(&program, &data, &[port.to_string()]);
            let setup = data.join(SETUP_FILE);
            if !said {
                std::fs::write(&setup, json!({ "gateway": {}, "link": {} }).to_string()).unwrap();
            }
            until("the earlier gateway did not come up", || is_ours(pid, &setup)).await;
            MISREAD.lock().unwrap().insert(pid, misreads);
            let kept = Kept::start(keeping_on(&program, &data, "127.0.0.1:0"), empty_feed(&data)).unwrap();
            assert_eq!(MISREAD.lock().unwrap()[&pid], 0, "it was looked at {misreads} times");
            if misreads == 1 {
                until("the running gateway was not adopted", || kept.view().adopted).await;
                assert_eq!((kept.view().pid, kept.view().starts), (Some(pid), 0));
                assert_eq!(kept.address(), port, "moved off the running gateway's own port");
            } else {
                assert_ne!(kept.address(), port);
                until("no gateway was started in its place", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
                assert!(!kept.view().adopted && kept.view().pid != Some(pid), "taken where the hub does not say it is");
                assert!(!is_ours(pid, &setup), "it is still running");
            }
            let address = kept.address().to_string();
            assert_eq!(setup_listen(&data), vec![address.clone()]);
            assert_eq!(std::fs::read_to_string(data.join(ADDRESS_FILE)).unwrap(), address);
            kept.abandon();
            let _ = running.kill();
            let _ = running.wait();
            drop(its);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What `kept` tells of where the gateway is, as it does: its own
    /// addresses, and those on loopback.
    #[allow(clippy::type_complexity)]
    fn told_of(kept: &Kept) -> (Arc<Mutex<Vec<SocketAddr>>>, Arc<Mutex<Vec<Option<SocketAddr>>>>) {
        let (own, loopback): (Arc<Mutex<Vec<SocketAddr>>>, Arc<Mutex<Vec<Option<SocketAddr>>>>) = Default::default();
        let (into_own, into_loopback) = (own.clone(), loopback.clone());
        kept.on_address(move |address| into_own.lock().unwrap().push(address));
        kept.on_tunnel_address(move |tunnel| into_loopback.lock().unwrap().push(tunnel));
        (own, loopback)
    }

    #[cfg(unix)]
    /// A gateway on one IP, its port named, whose loopback port another
    /// program took while no gateway had it: the next one is given another,
    /// kept, and whoever is told where it is on loopback hears it, its own
    /// address as it was and not told again. So where none could be had
    /// before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_loopback_port_lost_while_the_hub_runs_is_replaced_by_one_kept() {
        let root = scratch("aux-lost-running");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = free_port();
        let (own, aux) = (at(&format!("100.64.0.10:{p}")), at(&format!("127.0.0.1:{p}")));
        let kept = Kept::start(keeping_on(&program, &data, &own.to_string()), empty_feed(&data)).unwrap();
        let (told, told_loopback) = told_of(&kept);
        let up = |starts: u64| kept.view().starts == starts && kept.view().pid.is_some_and(|pid| is_ours(pid, &data.join(SETUP_FILE)));
        until("no gateway was started", || up(1)).await;
        assert_eq!(kept.tunnel_address(), Some(aux));

        // Nobody took it: the same again.
        kill(kept.view().pid.unwrap());
        until("no gateway was started again", || up(2)).await;
        assert_eq!(kept.tunnel_address(), Some(aux));

        // Taken: another, and nothing sent there before it says it has it.
        let other = bind_once_let_go(aux);
        kill(kept.view().pid.unwrap());
        until("no gateway was started once its loopback port was lost", || up(3)).await;
        let new = kept.tunnel_address().expect("another loopback port");
        assert!(new.ip() == aux.ip() && new != aux, "{new}");
        assert_eq!(written(&data), json!({ "listen": [own], "listen_optional": [new] }));
        assert_eq!(std::fs::read_to_string(data.join(TUNNEL_ADDRESS_FILE)).unwrap(), new.to_string());
        assert!(kept.tunnel_status().unwrap_err().contains("has not said"));

        // None could be had: one is, once it can.
        kept.moved_for_tests(own, None);
        kill(kept.view().pid.unwrap());
        until("no gateway was started again", || up(4)).await;
        assert_eq!(kept.tunnel_address(), Some(new), "the one kept");

        assert_eq!(kept.address(), own);
        assert_eq!(*told.lock().unwrap(), vec![own], "its own address did not change");
        assert_eq!(*told_loopback.lock().unwrap(), vec![Some(aux), Some(new), None, Some(new)]);
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway on one IP that says it could not have its loopback port is
    /// started again on another, once the update on probation is over; one
    /// that then says the same again is left to serve everyone else. On a
    /// wildcard none is started again for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_running_gateway_without_its_loopback_listener_is_started_again_for_one_and_not_over_and_over() {
        use pill_gateway::link::{GatewayLink, LinkSettings};

        let root = scratch("aux-again");
        let program = listening_stand_in(&root);
        for ip in ["100.64.0.10", "0.0.0.0"] {
            let data = root.join(ip);
            std::fs::create_dir_all(&data).unwrap();
            let p = free_port();
            let (own, aux) = (at(&format!("{ip}:{p}")), at(&format!("127.0.0.1:{p}")));
            let kept = Kept::start(keeping_on(&program, &data, &own.to_string()), empty_feed(&data)).unwrap();
            let (told, told_loopback) = told_of(&kept);
            let up = |starts: u64| kept.view().starts == starts && kept.view().pid.is_some_and(|pid| is_ours(pid, &data.join(SETUP_FILE)));
            until("no gateway was started", || up(1)).await;
            let first = kept.view().pid;
            let other = bind_once_let_go(aux);
            let pending = data.join(PENDING_FILE);
            std::fs::create_dir_all(pending.parent().unwrap()).unwrap();
            std::fs::write(&pending, "{}").unwrap();

            // What it says on its link.
            let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
            let link = tokio::task::spawn_blocking(move || GatewayLink::connect(settings)).await.unwrap().expect("the link is made");
            let lost = |tunnel: SocketAddr| link.set_listeners(vec![own], vec![FailedListener { addr: tunnel, error: "Address already in use".into() }]);
            lost(aux);
            until("the hub never heard it", || kept.view().failed_optional.len() == 1).await;
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            assert_eq!((kept.view().starts, kept.view().pid), (1, first), "{ip}: started again on an update's probation");
            std::fs::remove_file(&pending).unwrap();
            if ip == "0.0.0.0" {
                tokio::time::sleep(Duration::from_millis(2_500)).await;
                assert_eq!((kept.view().starts, kept.view().pid, kept.tunnel_address()), (1, first, Some(aux)), "a gateway on a wildcard was started again");
            } else {
                until_within(20, "it was not started again", || up(2)).await;
                let new = kept.tunnel_address().expect("another loopback port");
                assert!(new.ip() == aux.ip() && new != aux, "{new}");
                assert_eq!(written(&data), json!({ "listen": [own], "listen_optional": [new] }));
                assert!(kept.tunnel_status().is_err(), "sent to before it says it has it");
                assert!(kept.view().last_exit.is_some_and(|why| why.contains("loopback listener")));
                // It says it could not have that one either.
                let second = kept.view().pid;
                lost(new);
                until("the hub never heard it", || kept.view().failed_optional.iter().any(|failed| failed.addr == new)).await;
                tokio::time::sleep(Duration::from_millis(2_500)).await;
                assert_eq!((kept.view().starts, kept.view().pid, kept.tunnel_address()), (2, second, Some(new)), "started again and again");
                // It has it after all: sent to there.
                link.set_listeners(vec![own, new], Vec::new());
                until("the tunnel never opened", || kept.tunnel_status() == Ok(format!("http://{new}"))).await;
                assert_eq!(*told_loopback.lock().unwrap(), vec![Some(aux), Some(new)]);
            }
            assert_eq!(*told.lock().unwrap(), vec![own], "its own address did not change");
            tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
            kept.abandon();
            drop(other);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway on one IP without its loopback listener is left to serve
    /// while nothing needs that listener, however often it is looked at
    /// again, and started again for one as soon as something does: where it
    /// is asked for from the start, and where nothing can be asked yet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_gateway_without_its_loopback_listener_is_started_again_only_once_something_needs_it() {
        use pill_gateway::link::{GatewayLink, LinkSettings};

        let root = scratch("aux-needed");
        let program = listening_stand_in(&root);
        for asked in [true, false] {
            let data = root.join(format!("asked-{asked}"));
            std::fs::create_dir_all(&data).unwrap();
            let p = free_port();
            let (own, aux) = (at(&format!("100.64.0.10:{p}")), at(&format!("127.0.0.1:{p}")));
            let (needed, looks) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
            let needs = {
                let (needed, looks) = (needed.clone(), looks.clone());
                move || {
                    looks.fetch_add(1, Ordering::SeqCst);
                    needed.load(Ordering::SeqCst)
                }
            };
            let keeping = keeping_on(&program, &data, &own.to_string());
            let kept = if asked { Kept::start(keeping, empty_feed(&data)) } else { Kept::start_until_needed(keeping, empty_feed(&data)) }.unwrap();
            let mut needs = Some(needs);
            if asked {
                kept.loopback_needed_when(needs.take().unwrap());
            }
            let up = |starts: u64| kept.view().starts == starts && kept.view().pid.is_some_and(|pid| is_ours(pid, &data.join(SETUP_FILE)));
            until("no gateway was started", || up(1)).await;
            let first = kept.view().pid;
            let other = bind_once_let_go(aux);

            let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
            let link = tokio::task::spawn_blocking(move || GatewayLink::connect(settings)).await.unwrap().expect("the link is made");
            link.set_listeners(vec![own], vec![FailedListener { addr: aux, error: "Address already in use".into() }]);
            until("the hub never heard it", || kept.view().failed_optional.len() == 1).await;
            if asked {
                until("whether it is needed was never asked", || looks.load(Ordering::SeqCst) > 0).await;
                // Looked at again, and needed by nothing still.
                let before = looks.load(Ordering::SeqCst);
                kept.loopback_may_be_needed();
                until("whether it is needed was not asked again", || looks.load(Ordering::SeqCst) > before).await;
            }
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            assert_eq!((kept.view().starts, kept.view().pid, kept.tunnel_address()), (1, first, Some(aux)), "started again for a listener nothing needs");
            assert!(kept.loopback_deferred_until_needed(), "it is not said to wait for a need");

            needed.store(true, Ordering::SeqCst);
            match needs {
                Some(needs) => kept.loopback_needed_when(needs),
                None => kept.loopback_may_be_needed(),
            }
            assert!(!kept.loopback_deferred_until_needed(), "said to wait for a need there is");
            until_within(20, "it was not started again once its loopback listener was needed", || up(2)).await;
            let new = kept.tunnel_address().expect("another loopback port");
            assert!(new.ip() == aux.ip() && new != aux, "{new}");
            assert_eq!(written(&data), json!({ "listen": [own], "listen_optional": [new] }));
            assert!(kept.view().last_exit.is_some_and(|why| why.contains("loopback listener")));
            tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
            kept.abandon();
            drop(other);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway started again for a loopback listener that could not have
    /// one either is not said to wait only for a need while the next start
    /// for one is held back: something that needs it would wait that out.
    /// Nor where it had one meanwhile and lost it again. It is said again
    /// once that is over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_loopback_listener_held_back_after_a_try_is_not_said_to_wait_for_a_need() {
        use pill_gateway::link::{GatewayLink, LinkSettings};

        let root = scratch("aux-held-back");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = free_port();
        let (own, aux) = (at(&format!("100.64.0.10:{p}")), at(&format!("127.0.0.1:{p}")));
        let needed = Arc::new(AtomicBool::new(false));
        let kept = Kept::start(keeping_on(&program, &data, &own.to_string()), empty_feed(&data)).unwrap();
        kept.loopback_needed_when({
            let needed = needed.clone();
            move || needed.load(Ordering::SeqCst)
        });
        let up = |starts: u64| kept.view().starts == starts && kept.view().pid.is_some_and(|pid| is_ours(pid, &data.join(SETUP_FILE)));
        until("no gateway was started", || up(1)).await;
        let other = bind_once_let_go(aux);
        let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
        let link = tokio::task::spawn_blocking(move || GatewayLink::connect(settings)).await.unwrap().expect("the link is made");
        let lost = |tunnel: SocketAddr| link.set_listeners(vec![own], vec![FailedListener { addr: tunnel, error: "Address already in use".into() }]);
        lost(aux);
        until("the hub never heard it", || kept.view().failed_optional.len() == 1).await;
        assert!(kept.loopback_deferred_until_needed(), "none was tried yet: it waits only for a need");

        // Needed: started again for one, which it cannot have either.
        needed.store(true, Ordering::SeqCst);
        kept.loopback_may_be_needed();
        until_within(20, "it was not started again once its loopback listener was needed", || up(2)).await;
        let new = kept.tunnel_address().expect("another loopback port");
        // Needed no more, the next start for one a minute away. Before it is
        // lost: [`lost_loopback`] then waits to be told to look again, not
        // that minute, and so sees it come back below.
        needed.store(false, Ordering::SeqCst);
        let heard_lost = || kept.view().failed_optional.iter().any(|failed| failed.addr == new);
        let held_back = |when: &str| {
            assert!(kept.listens.lacks_loopback() && !kept.listens.needs_loopback(), "{when}");
            assert!(kept.listens.state().loopback_retry_at.is_some_and(|at| at > Instant::now()), "nothing holds the next start back {when}");
            assert!(!kept.loopback_deferred_until_needed(), "said to wait only for a need while the next start is held back {when}");
        };
        lost(new);
        until("the hub never heard it", heard_lost).await;
        held_back("after a try");

        // It has it after all, for a while, and loses it again within that
        // minute: the next start is held back as long.
        link.set_listeners(vec![own, new], Vec::new());
        until("the hub never heard it has one", || kept.tunnel_status() == Ok(format!("http://{new}"))).await;
        assert!(!kept.loopback_deferred_until_needed(), "said to wait for a listener it has");
        // The keeper looks at it too.
        tokio::time::sleep(Duration::from_millis(300)).await;
        lost(new);
        until("the hub never heard it lost again", heard_lost).await;
        held_back("after it came back and was lost again");
        // That over, only a need is waited for.
        kept.listens.state().loopback_retry_at = Some(Instant::now());
        assert!(kept.loopback_deferred_until_needed(), "not said to wait for a need once nothing else holds it back");
        needed.store(true, Ordering::SeqCst);
        assert!(!kept.loopback_deferred_until_needed(), "said to wait for a need there is");

        tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An address of this machine's own that is neither loopback nor a
    /// wildcard, where it has one it can bind: the one it would reach
    /// 192.0.2.1 (for documentation) from. Nothing is sent.
    fn own_ip() -> Option<std::net::IpAddr> {
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?;
        let ip = socket.local_addr().ok()?.ip();
        (on_one_ip(SocketAddr::new(ip, 0)) && std::net::TcpListener::bind((ip, 0)).is_ok()).then_some(ip)
    }

    /// The gateway's own port, the hub's to choose, is waited for as long
    /// as any taken one is where the gateway is started again for its
    /// loopback port, which alone is left at the first look: the gateway
    /// just stopped may hold its own a while yet. On loopback, where every
    /// machine has the port to look at, and on an IP of the machine's own
    /// with a loopback port beside it, where it has one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_gateways_own_port_is_waited_for_when_it_is_started_again_for_its_loopback_port() {
        for ip in [Some(std::net::IpAddr::from([127, 0, 0, 1])), own_ip()].into_iter().flatten() {
            let dir = scratch("own-port-waited");
            let p = free_port();
            let (own, aux) = (SocketAddr::new(ip, p), at(&format!("127.0.0.1:{p}")));
            // A minute, where it is waited for at all.
            let port_retry = PortRetry { looks: 600, every: Duration::from_millis(100) };
            let keeping = Keeping { port_retry, ..keeping_on(Path::new("unused"), &dir, &format!("{ip}:0")) };
            assert!(keeping.picks_port());
            let listens = Arc::new(Listens::new(own, Some(aux), true));
            let brief = bind_once_let_go(own);
            let other = on_one_ip(own).then(|| bind_once_let_go(aux));

            let leaving = tokio::spawn({
                let (listens, setup) = (listens.clone(), dir.join(SETUP_FILE));
                async move { leave_taken_port(&keeping, &setup, &listens, None, ONE_LOOK).await }
            });
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(!leaving.is_finished(), "{own}: the gateway's own port was given up at the first look");
            assert_eq!(listens.address(), own);
            drop(brief);
            tokio::time::timeout(Duration::from_secs(20), leaving).await.expect("it went on being waited for once let go of").unwrap();
            assert_eq!(listens.address(), own, "moved off a port it could have");
            assert!(!dir.join(ADDRESS_FILE).exists(), "{own}: another port was kept");
            let tunnel = listens.state().tunnel;
            match &other {
                Some(_) => assert!(tunnel.is_some_and(|at| at.ip().is_loopback() && at != aux), "{own}: the loopback port it could not have was not left: {tunnel:?}"),
                None => assert_eq!(tunnel, Some(own)),
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[cfg(unix)]
    /// A gateway started again for a loopback port it said it could not have
    /// leaves that port at the first look, however long a taken one is
    /// waited for: no gateway runs meanwhile. After any other exit the port
    /// is waited for, and stays once it is let go of.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_gateway_started_again_for_its_loopback_port_does_not_wait_for_the_one_it_could_not_have() {
        use pill_gateway::link::{GatewayLink, LinkSettings};

        let root = scratch("aux-one-look");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = free_port();
        let (own, aux) = (at(&format!("100.64.0.10:{p}")), at(&format!("127.0.0.1:{p}")));
        // A minute, where it is waited for at all.
        let port_retry = PortRetry { looks: 600, every: Duration::from_millis(100) };
        let kept = Kept::start(Keeping { port_retry, ..keeping_on(&program, &data, &own.to_string()) }, empty_feed(&data)).unwrap();
        let up = |starts: u64| kept.view().starts == starts && kept.view().pid.is_some_and(|pid| is_ours(pid, &data.join(SETUP_FILE)));
        until("no gateway was started", || up(1)).await;
        let other = bind_once_let_go(aux);

        let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
        let link = tokio::task::spawn_blocking(move || GatewayLink::connect(settings)).await.unwrap().expect("the link is made");
        link.set_listeners(vec![own], vec![FailedListener { addr: aux, error: "Address already in use".into() }]);
        until_within(20, "the loopback port it could not have was waited for", || up(2)).await;
        let new = kept.tunnel_address().expect("another loopback port");
        assert!(new.ip() == aux.ip() && new != aux, "{new}");
        assert!(kept.view().last_exit.is_some_and(|why| why.contains("loopback listener")));

        // It exits, and its port is taken: waited for, with no gateway
        // started on another.
        let brief = bind_once_let_go(new);
        kill(kept.view().pid.unwrap());
        until("its exit was never seen", || kept.view().pid.is_none()).await;
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        assert_eq!((kept.view().starts, kept.tunnel_address()), (2, Some(new)), "the port was left at the first look after an exit");
        drop(brief);
        until("no gateway was started once the port was let go of", || up(3)).await;
        assert_eq!(kept.tunnel_address(), Some(new), "moved off a port it could have");

        tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway the hub tells to stop is sent nothing from before it is
    /// told, though it (one from before gateways said so themselves) goes
    /// on saying that it listens for as long as it runs: it lets go of its
    /// port first. One started after it is heard.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_gateway_told_to_stop_is_sent_nothing_and_not_heard_until_another_is_started() {
        use pill_gateway::link::{GatewayLink, LinkSettings};

        let root = scratch("told-to-stop");
        let program = root.join("gateway-stand-in");
        let ready = root.join("ready");
        // It takes two seconds to stop, once it says it is ready.
        exec_ready_script(&program, &format!("#!/bin/sh\ntrap 'sleep 2; exit 0' TERM\n: > '{}'\n{LOOP}", ready.display()));
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let address = at(&format!("127.0.0.1:{}", free_port()));
        private(&data.join(ADDRESS_FILE), &address.to_string()).unwrap();
        let (mut running, pid) = running_with(&program, &data, &[address.to_string()]);
        let setup = data.join(SETUP_FILE);
        // Its command names the program as soon as it starts, before the
        // shell has opened the script by that name or set its trap.
        until("the earlier gateway did not come up", || ready.exists() && is_ours(pid, &setup)).await;
        // An update put another program file in place: it is replaced.
        std::fs::rename(&program, root.join("gateway-stand-in.prev")).unwrap();
        listening_stand_in(&root);
        // It is waited for to say hello for that long before it is told.
        let kept = Kept::start(Keeping { drain_most: Duration::from_secs(3), ..keeping_on(&program, &data, "127.0.0.1:0") }, empty_feed(&data)).unwrap();
        // What it says on its link.
        let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
        let link = tokio::task::spawn_blocking(move || GatewayLink::connect(settings)).await.unwrap().expect("the link is made");
        let says = || link.set_listeners(vec![address], Vec::new());
        says();
        until("the tunnel never opened", || kept.tunnel_status().is_ok()).await;

        until("the tunnel never closed", || kept.tunnel_status().is_err()).await;
        assert!(is_ours(pid, &setup), "the tunnel closed only once the gateway was gone");
        loop {
            says();
            tokio::time::sleep(Duration::from_millis(50)).await;
            let status = kept.tunnel_status();
            // None is started in its place while it is there.
            if !is_ours(pid, &setup) {
                break;
            }
            assert!(status.is_err(), "a gateway told to stop was heard");
        }
        until("no gateway was started in its place", || kept.view().starts == 1).await;
        says();
        until("the gateway started after it was not heard", || kept.tunnel_status().is_ok()).await;
        tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
        kept.abandon();
        let _ = running.wait();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// The setup cannot be written as the gateway is to be moved off a port
    /// another program took: the port kept is still the one the setup says.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_port_is_kept_only_once_the_setup_says_it() {
        let root = scratch("lost-unwritten");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let first = at(&format!("127.0.0.1:{}", free_port()));
        private(&data.join(ADDRESS_FILE), &first.to_string()).unwrap();
        let more = root.join("more.json");
        std::fs::write(&more, "{}").unwrap();
        let kept = Kept::start(Keeping { more: Some(more.clone()), ..keeping_on(&program, &data, "127.0.0.1:0") }, empty_feed(&data)).unwrap();
        until("no gateway was started", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
        let other = bind_once_let_go(first);
        let says = |starts: u64| (kept.view().starts == starts && kept.view().pid.is_some()).then(|| (kept.address(), setup_listen(&data), std::fs::read_to_string(data.join(ADDRESS_FILE)).unwrap()));

        std::fs::write(&more, "not JSON").unwrap();
        kill(kept.view().pid.unwrap());
        until("no gateway was started again", || says(2).is_some()).await;
        assert_eq!(says(2), Some((first, vec![first.to_string()], first.to_string())));

        // Once it can be: moved, everywhere.
        std::fs::write(&more, "{}").unwrap();
        kill(kept.view().pid.unwrap());
        until("no gateway was started again", || says(3).is_some()).await;
        let new = kept.address();
        assert_ne!(new, first);
        assert_eq!(says(3), Some((new, vec![new.to_string()], new.to_string())));
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// The first gateway of a hub's start cannot even be started, and
    /// another program takes the port before the next try: that one is
    /// started on another.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_port_lost_before_the_first_gateway_could_be_started_is_left_too() {
        let root = scratch("lost-first");
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let first = at(&format!("127.0.0.1:{}", free_port()));
        private(&data.join(ADDRESS_FILE), &first.to_string()).unwrap();
        // Its program is not there yet.
        let kept = Kept::start(keeping_on(&root.join("gateway-stand-in"), &data, "127.0.0.1:0"), empty_feed(&data)).unwrap();
        until("it was never tried", || kept.view().last_exit.is_some_and(|why| why.contains("could not be started"))).await;
        let other = bind_once_let_go(first);
        listening_stand_in(&root);
        until("no gateway was started", || kept.view().starts == 1).await;
        let new = kept.address();
        assert_ne!(new, first);
        assert_eq!(setup_listen(&data), vec![new.to_string()]);
        kept.abandon();
        drop(other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn listeners_are_the_same_in_any_order() {
        let a = ["100.64.0.10:7422".to_owned(), "127.0.0.1:7422".to_owned()];
        let b = ["127.0.0.1:7422".to_owned(), "100.64.0.10:7422".to_owned()];
        assert!(same_listeners(&a, &b));
        assert!(!same_listeners(&a[..1], &b));
        assert!(same_listeners(&["[::1]:1".to_owned()], &["[0:0:0:0:0:0:0:1]:1".to_owned()]));
    }

    #[cfg(unix)]
    /// A stand-in gateway program that runs until told to stop, and at most
    /// a while ([`LOOP`]): a test that fails before it is stopped leaves
    /// nothing running for long.
    fn listening_stand_in(root: &Path) -> PathBuf {
        let program = root.join("gateway-stand-in");
        exec_ready_script(&program, &format!("#!/bin/sh\ntrap 'exit 0' TERM\n{LOOP}"));
        program
    }

    /// Set in a stand-in's pre-flight run: it exits at once, before it
    /// writes anything down.
    const EXEC_PROBE: &str = "PILL_TEST_EXEC_PROBE";

    #[cfg(unix)]
    /// Writes the `#!/bin/sh` `script` to `path`, executable, with a guard
    /// right after its first line that a pre-flight run takes to exit at
    /// once (`$?` stays 0 on a real run), and runs it so until it can be
    /// run ([`exec_ready`]). The same script is written the same, byte for
    /// byte, so two of one build are still the same program.
    fn exec_ready_script(path: &Path, script: &str) {
        let body = script.strip_prefix("#!/bin/sh\n").expect("a stand-in is a #!/bin/sh script");
        std::fs::write(path, format!("#!/bin/sh\n[ -z \"${EXEC_PROBE}\" ] || exit 0\n{body}")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        exec_ready(path, &[]);
    }

    #[cfg(unix)]
    /// Runs `path` with `args` (and [`EXEC_PROBE`] set) until Linux lets it
    /// run, at most ten seconds: a file just written or copied is busy
    /// (`ETXTBSY`) while a child forked meanwhile by another test's thread
    /// still holds the write descriptor it inherited, until that child
    /// execs. Once it runs, no descriptor that writes it is left anywhere,
    /// and none can be made again (wiki `engineering/test-fixture-exec-safety`).
    fn exec_ready(path: &Path, args: &[&str]) {
        let by = Instant::now() + Duration::from_secs(10);
        loop {
            match std::process::Command::new(path).args(args).env(EXEC_PROBE, "1").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status() {
                Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy || err.raw_os_error() == Some(libc::ETXTBSY) => {
                    assert!(Instant::now() < by, "{} stayed busy: {err}", path.display());
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => panic!("{}: {err}", path.display()),
                Ok(status) => {
                    assert!(status.success(), "{}: pre-flight {status}", path.display());
                    return;
                }
            }
        }
    }

    /// A gateway of an earlier start running with `listen` in its setup.
    fn running_with(program: &Path, data: &Path, listen: &[String]) -> (std::process::Child, u32) {
        let setup = data.join(SETUP_FILE);
        std::fs::write(&setup, json!({ "gateway": { "listen": listen }, "link": {} }).to_string()).unwrap();
        // Written down as a hub of an earlier start does, so it is known to
        // run the program file on disk now, not another.
        let started_from = ProgramId::read(program).unwrap();
        let running = gateway_command(program, &setup).spawn().unwrap();
        let pid = running.id();
        std::fs::write(data.join(PID_FILE), pid.to_string()).unwrap();
        write_program_record(data, pid, started_from, None).unwrap();
        (running, pid)
    }

    fn setup_listen(data: &Path) -> Vec<String> {
        listened(&data.join(SETUP_FILE)).expect("the setup says where it listens")
    }

    #[cfg(unix)]
    /// A gateway of an earlier start that listens where this start has it
    /// listen is taken as it is, with no interruption.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_that_listens_where_it_must_is_taken_as_it_is() {
        let root = scratch("adopt-same");
        let program = listening_stand_in(&root);
        let p = free_port();
        for listen in [format!("127.0.0.1:{p}"), format!("0.0.0.0:{p}")] {
            let data = root.join(format!("data-{}", listen.replace([':', '.'], "-")));
            std::fs::create_dir_all(&data).unwrap();
            let all: Vec<String> = its_own(at(&listen), WILDCARD_HAS_LOOPBACK).iter().map(SocketAddr::to_string).collect();
            let (mut running, pid) = running_with(&program, &data, &all);
            until("the earlier gateway did not come up", || is_ours(pid, &data.join(SETUP_FILE))).await;
            let keeping = Keeping { program: program.clone(), data: data.clone(), listen: listen.clone(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK };
            let kept = Kept::start(keeping, empty_feed(&data)).unwrap();
            until("the earlier gateway was not adopted", || kept.view().adopted).await;
            assert_eq!(kept.view().pid, Some(pid));
            assert_eq!(kept.view().starts, 0, "a gateway that listens where it must was started again");
            assert_eq!(setup_listen(&data), all);
            assert_eq!(kept.tunnel_address(), Some(at(&format!("127.0.0.1:{p}"))));
            assert_eq!(kept.view().tunnel_address, Some(format!("127.0.0.1:{p}")));
            kept.stop().await;
            let _ = running.kill();
            let _ = running.wait();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway of an earlier start that listens on a tailnet IP alone (a
    /// hub from before the loopback listener) is stopped and started again
    /// with the loopback listener, never taken as it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_without_the_loopback_listener_is_started_again_with_it() {
        let root = scratch("adopt-upgrade");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = free_port();
        let tailnet = format!("100.64.0.10:{p}");
        let (mut running, pid) = running_with(&program, &data, std::slice::from_ref(&tailnet));
        let setup = data.join(SETUP_FILE);
        until("the earlier gateway did not come up", || is_ours(pid, &setup)).await;
        let keeping = Keeping { program: program.clone(), data: data.clone(), listen: tailnet.clone(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK };
        let kept = Kept::start(keeping, empty_feed(&data)).unwrap();
        let loopback = format!("127.0.0.1:{p}");
        assert_eq!(setup_listen(&data), vec![tailnet.clone(), loopback.clone()]);
        assert_eq!(kept.tunnel_address(), Some(at(&loopback)));
        until("no gateway was started in the stale one's place", || kept.view().starts == 1 && kept.view().pid.is_some_and(|now| now != pid)).await;
        // The stale one was told to stop, and went.
        let _ = tokio::task::spawn_blocking(move || running.wait()).await;
        assert!(!is_ours(pid, &setup), "the stale gateway is still running");
        let view = kept.view();
        assert!(!view.adopted, "the stale gateway was taken as it was");
        let new = view.pid.unwrap();
        assert!(is_ours(new, &setup));
        assert_eq!(std::fs::read_to_string(data.join(PID_FILE)).unwrap().trim(), new.to_string());
        kept.abandon();
        until("the new gateway is still running", || !is_ours(new, &setup)).await;
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The running gateway holds an address it listens on, and its family's
    /// loopback where it listens on a wildcard that has it; nothing else.
    #[test]
    fn a_running_gateway_holds_its_own_addresses_and_its_wildcards_ports() {
        let listen = ["100.64.0.10:7422".to_owned(), "127.0.0.1:7422".to_owned()];
        assert!(held_by(&listen, at("127.0.0.1:7422")));
        assert!(held_by(&listen, at("100.64.0.10:7422")));
        assert!(!held_by(&listen, at("127.0.0.1:7423")));
        assert!(!held_by(&listen, at("[::1]:7422")));
        let any4 = ["0.0.0.0:7422".to_owned()];
        assert_eq!(held_by(&any4, at("127.0.0.1:7422")), WILDCARD_HAS_LOOPBACK);
        assert!(!held_by(&any4, at("127.0.0.1:7423")));
        assert!(!held_by(&any4, at("[::1]:7422")), "an IPv4 wildcard holds no IPv6 port");
        let any6 = ["[::]:7422".to_owned()];
        assert_eq!(held_by(&any6, at("[::1]:7422")), WILDCARD_HAS_LOOPBACK);
        assert!(!held_by(&any6, at("127.0.0.1:7422")));
        assert!(!held_by(&[], at("127.0.0.1:7422")));
    }

    /// A kept loopback port the running gateway listens on stays its, even
    /// once the same port is free again: no restart for nothing.
    #[test]
    fn a_kept_loopback_port_the_running_gateway_holds_wins_over_the_same_port_freed() {
        let dir = scratch("listen-kept-held");
        let p = free_port();
        let q = free_port();
        let tailnet = at(&format!("100.64.0.10:{p}"));
        let kept = at(&format!("127.0.0.1:{q}"));
        private(&dir.join(TUNNEL_ADDRESS_FILE), &kept.to_string()).unwrap();
        assert_eq!(listening(&dir, tailnet, &|held| held == kept), Listening { listen: vec![tailnet], listen_optional: vec![kept], tunnel: Some(kept) });
        // Not the running gateway's: the same port, now free, is taken.
        let same = at(&format!("127.0.0.1:{p}"));
        assert_eq!(listening(&dir, tailnet, &nothing_held), Listening { listen: vec![tailnet], listen_optional: vec![same], tunnel: Some(same) });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// The live hub's steady state after the upgrade: its gateway listens
    /// on the tailnet IP and on loopback, the same port, which it holds.
    /// The next start takes it as it is, with no restart and no new port.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_on_one_ip_and_its_loopback_port_is_taken_as_it_is() {
        let root = scratch("adopt-steady");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        // The port the running gateway listens on, as its socket would.
        let ours = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = ours.local_addr().unwrap().port();
        let tailnet = format!("100.64.0.10:{p}");
        let loopback = format!("127.0.0.1:{p}");
        let (mut running, pid) = running_with(&program, &data, &[tailnet.clone(), loopback.clone()]);
        until("the earlier gateway did not come up", || is_ours(pid, &data.join(SETUP_FILE))).await;
        let kept = Kept::start(Keeping { program: program.clone(), data: data.clone(), listen: tailnet.clone(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }, empty_feed(&data)).unwrap();
        until("the running gateway was not adopted", || kept.view().adopted).await;
        let view = kept.view();
        assert_eq!((view.pid, view.starts), (Some(pid), 0), "the running gateway was started again");
        assert_eq!(kept.tunnel_address(), Some(at(&loopback)));
        assert_eq!(setup_listen(&data), vec![tailnet, loopback]);
        assert!(!data.join(TUNNEL_ADDRESS_FILE).exists(), "its own loopback port was taken for another program's");
        kept.stop().await;
        let _ = running.kill();
        let _ = running.wait();
        drop(ours);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// The steady state after a fallback: the gateway listens on the
    /// tailnet IP and on a kept loopback port, which it holds; the same
    /// port is free now. The next start takes it as it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_gateway_on_its_kept_loopback_port_is_taken_as_it_is() {
        let root = scratch("adopt-steady-kept");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = free_port();
        let ours = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let q = ours.local_addr().unwrap().port();
        let tailnet = format!("100.64.0.10:{p}");
        let kept_at = format!("127.0.0.1:{q}");
        private(&data.join(TUNNEL_ADDRESS_FILE), &kept_at).unwrap();
        let (mut running, pid) = running_with(&program, &data, &[tailnet.clone(), kept_at.clone()]);
        until("the earlier gateway did not come up", || is_ours(pid, &data.join(SETUP_FILE))).await;
        let kept = Kept::start(Keeping { program: program.clone(), data: data.clone(), listen: tailnet.clone(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }, empty_feed(&data)).unwrap();
        until("the running gateway was not adopted", || kept.view().adopted).await;
        let view = kept.view();
        assert_eq!((view.pid, view.starts), (Some(pid), 0), "the running gateway was started again");
        assert_eq!(kept.tunnel_address(), Some(at(&kept_at)));
        assert_eq!(setup_listen(&data), vec![tailnet, kept_at.clone()]);
        assert_eq!(std::fs::read_to_string(data.join(TUNNEL_ADDRESS_FILE)).unwrap(), kept_at);
        kept.stop().await;
        let _ = running.kill();
        let _ = running.wait();
        drop(ours);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway on a wildcard moved to one IP on the same port: its own
    /// wildcard socket is not another program's, so the loopback listener
    /// takes the same port (no fallback), and it is started again once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_moved_from_a_wildcard_to_one_ip_keeps_its_port_on_loopback() {
        let root = scratch("adopt-from-any");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        // The wildcard socket the running gateway holds.
        let ours = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let p = ours.local_addr().unwrap().port();
        let (mut running, pid) = running_with(&program, &data, &[format!("0.0.0.0:{p}")]);
        let setup = data.join(SETUP_FILE);
        until("the earlier gateway did not come up", || is_ours(pid, &setup)).await;
        let tailnet = format!("100.64.0.10:{p}");
        let kept = Kept::start(Keeping { program: program.clone(), data: data.clone(), listen: tailnet.clone(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }, empty_feed(&data)).unwrap();
        let loopback = format!("127.0.0.1:{p}");
        assert_eq!(kept.tunnel_address(), Some(at(&loopback)));
        assert_eq!(setup_listen(&data), vec![tailnet, loopback]);
        assert!(!data.join(TUNNEL_ADDRESS_FILE).exists(), "the gateway's own wildcard port was taken for another program's");
        until("no gateway was started in the moved one's place", || kept.view().starts == 1).await;
        let _ = tokio::task::spawn_blocking(move || running.wait()).await;
        drop(ours);
        kept.abandon();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A gateway started as a hub of an earlier start did: its setup, its
    /// process id and the program file it was started from written down.
    fn started_by_an_earlier_hub(data: &Path, program: &Path) -> (std::process::Child, PathBuf) {
        let setup = data.join(SETUP_FILE);
        std::fs::write(&setup, "{}").unwrap();
        let started_from = ProgramId::read(program).unwrap();
        let running = gateway_command(program, &setup).spawn().unwrap();
        let pid = running.id();
        std::fs::write(data.join(PID_FILE), pid.to_string()).unwrap();
        write_program_record(data, pid, started_from, None).unwrap();
        (running, setup)
    }

    #[cfg(unix)]
    /// A stand-in gateway of one build: it writes its build's name to `ran`
    /// beside it as it starts, stops when it is told to, and otherwise runs
    /// a while ([`LOOP`]).
    fn stand_in(program: &Path, build: &str) {
        stand_in_as(program, build, "trap 'exit 0' TERM\n");
    }

    #[cfg(unix)]
    /// The same, with its own way of taking signals, set before it says it
    /// ran: one seen to have run takes them so.
    fn stand_in_as(program: &Path, build: &str, traps: &str) {
        let ran = program.with_file_name("ran");
        put_in_place(program, &format!("#!/bin/sh\n{traps}echo {build} >> '{}'\n{LOOP}", ran.display()));
    }

    #[cfg(unix)]
    /// Written beside it and renamed in, as an update puts a program in
    /// place: a new file, never the old one written over. Ready to run
    /// ([`exec_ready_script`]) before it is renamed in.
    fn put_in_place(program: &Path, script: &str) {
        let next = program.with_extension("incoming");
        exec_ready_script(&next, script);
        std::fs::rename(&next, program).unwrap();
    }

    fn ran(program: &Path) -> Vec<String> {
        std::fs::read_to_string(program.with_file_name("ran")).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    /// Waits at most ten seconds for the stand-ins to have run these builds,
    /// in this order, and says what ran when they did not.
    async fn ran_in_turn(program: &Path, builds: &[&str]) {
        let by = Instant::now() + Duration::from_secs(10);
        while ran(program) != builds && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(ran(program), builds, "the builds that ran");
    }

    #[cfg(unix)]
    fn kill(pid: u32) {
        // SAFETY: a test's own stand-in, by the id it was started with.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    }

    /// An earlier gateway, `v1`, from a record, and an update that puts
    /// `next` in place of it, the old file kept aside as `.prev`. Waits for
    /// `v1` to have run first: its command names the program as soon as it
    /// starts, before the shell has opened the script by that name.
    async fn updated(root: &Path, program: &Path, next: impl FnOnce(&Path)) -> (std::process::Child, PathBuf) {
        let (running, setup) = started_by_an_earlier_hub(root, program);
        until("the earlier gateway did not come up", || is_ours(running.id(), &setup)).await;
        ran_in_turn(program, &["v1"]).await;
        std::fs::rename(program, program.with_extension("prev")).unwrap();
        next(program);
        (running, setup)
    }

    /// Says hello on a hub's link as a gateway that drains, in the name of
    /// the process `pid` (as a gateway of this crate names itself), and
    /// keeps the link up until it is dropped.
    struct Hello {
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Hello {
        #[cfg(unix)]
        fn say(data: &Path, pid: u32) -> Hello {
            use std::io::{BufRead, Write};
            let path = data.join(LINK_SOCKET);
            let stop = Arc::new(AtomicBool::new(false));
            let stopping = stop.clone();
            let thread = std::thread::spawn(move || {
                let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&path) else { return };
                let hello = json!({ "t": "hello", "v": 1, "features": ["arriving", "closed", "drain"], "instance": format!("{pid}-1") });
                let _ = writeln!(stream, "{hello}");
                let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let (mut pinged, mut id, mut line) = (Instant::now(), 0u64, String::new());
                while !stopping.load(Ordering::SeqCst) {
                    line.clear();
                    let _ = reader.read_line(&mut line);
                    if pinged.elapsed() >= Duration::from_secs(1) {
                        id += 1;
                        pinged = Instant::now();
                        let _ = writeln!(stream, "{}", json!({ "t": "ping", "id": id }));
                    }
                }
            });
            Hello { stop, thread: Some(thread) }
        }
    }

    impl Drop for Hello {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    #[cfg(unix)]
    /// Which program file a gateway runs is told by what its hub wrote down
    /// first, on every system, and by the system for a gateway with none.
    /// Another file that holds the same is the same program, and the record
    /// is brought up to date.
    #[test]
    fn which_program_file_a_gateway_runs_is_told_by_its_record_and_else_by_the_system() {
        let dir = std::env::temp_dir().join(format!("pill-hub-runs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("pill-gateway");
        stand_in(&program, "v1");
        let me = std::process::id();

        // Written down by the hub that started it: the same file is current.
        let record = |pid: u32, of: &Path| write_program_record(&dir, pid, ProgramId::read(of).unwrap(), None).unwrap();
        record(me, &program);
        assert_eq!(runs(&dir, me, &program), Runs::Current);
        // An update moves it aside and puts another in its place.
        std::fs::rename(&program, dir.join("pill-gateway.prev")).unwrap();
        stand_in(&program, "v2");
        assert!(matches!(runs(&dir, me, &program), Runs::Other(_)), "{:?}", runs(&dir, me, &program));
        // A rollback puts the first back: the record names that one again.
        std::fs::remove_file(&program).unwrap();
        std::fs::rename(dir.join("pill-gateway.prev"), &program).unwrap();
        assert_eq!(runs(&dir, me, &program), Runs::Current);
        // A release puts the same build in place again: another file, the
        // same program. The record names the new file from then on.
        stand_in(&program, "v1");
        let now = ProgramId::of(&program).unwrap();
        assert_eq!(runs(&dir, me, &program), Runs::Current);
        let kept = read_program_record(&dir.join(PROGRAM_FILE)).unwrap();
        assert!(kept.program.same_file(&now), "the record names the file that was there: {kept:?}");
        assert!(kept.program.sha256.is_some());
        // A record from before contents were read: another file is another.
        let mut old = ProgramId::of(&program).unwrap();
        old.ino += 1;
        write_program_record(&dir, me, old, None).unwrap();
        assert!(matches!(runs(&dir, me, &program), Runs::Other(_)));

        // No record of this process (one for another, or none at all): the
        // system says which file it runs. This test runs its own program,
        // never the stand-in.
        record(me + 1, &program);
        assert!(matches!(runs(&dir, me, &program), Runs::Other(_)), "{:?}", runs(&dir, me, &program));
        let _ = std::fs::remove_file(dir.join(PROGRAM_FILE));
        let own = std::env::current_exe().unwrap();
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert_eq!(runs(&dir, me, &own), Runs::Current);
            // Seen to be current, it is written down.
            let kept = read_program_record(&dir.join(PROGRAM_FILE)).expect("the record was not written");
            assert_eq!(kept.pid, me);
            assert!(kept.program.same_file(&ProgramId::of(&own).unwrap()));
        }
        // A program file that is not there cannot be compared: taken as is.
        assert!(matches!(runs(&dir, me, &dir.join("nothing-here")), Runs::Unknown(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A gateway started by a hub from before records (every one, at the
    /// first update with them) is told by `/proc/<pid>/exe`: the file it
    /// runs moved aside is another, and removed (`(deleted)`) too; one put
    /// in place that holds the same is the same program.
    #[cfg(target_os = "linux")]
    #[test]
    fn with_no_record_linux_tells_a_gateway_on_a_moved_or_removed_file() {
        let dir = std::env::temp_dir().join(format!("pill-hub-proc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("pill-gateway");
        let prev = dir.join("pill-gateway.prev");
        std::fs::copy("/bin/sleep", &program).unwrap();
        exec_ready(&program, &["0"]);
        let mut running = std::process::Command::new(&program).arg("30").spawn().unwrap();
        let pid = running.id();
        std::thread::sleep(Duration::from_millis(100));

        // As it is: current, and written down.
        assert_eq!(runs(&dir, pid, &program), Runs::Current);
        assert!(read_program_record(&dir.join(PROGRAM_FILE)).is_some_and(|record| record.pid == pid));
        std::fs::remove_file(dir.join(PROGRAM_FILE)).unwrap();

        // Moved aside, another program in its place.
        std::fs::rename(&program, &prev).unwrap();
        put_in_place(&program, "#!/bin/sh\nexit 0\n");
        let said = runs(&dir, pid, &program);
        assert!(matches!(&said, Runs::Other(file) if file.ends_with("pill-gateway.prev")), "{said:?}");
        // Then removed.
        std::fs::remove_file(&prev).unwrap();
        let said = runs(&dir, pid, &program);
        assert!(matches!(&said, Runs::Other(file) if file.contains("(deleted)")), "{said:?}");
        // The same build put in place again: the same program.
        std::fs::remove_file(&program).unwrap();
        std::fs::copy("/bin/sleep", &program).unwrap();
        assert_eq!(runs(&dir, pid, &program), Runs::Current);
        assert!(!dir.join(PROGRAM_FILE).exists() || read_program_record(&dir.join(PROGRAM_FILE)).is_some_and(|record| record.pid == pid));

        let _ = running.kill();
        let _ = running.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// (a) A hub restarted with the gateway's program file as it was takes
    /// the running gateway as it is: nothing is stopped, none is started.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_restart_with_the_same_program_file_takes_the_gateway_as_it_is() {
        let root = std::env::temp_dir().join(format!("pill-hub-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        let (mut running, setup) = started_by_an_earlier_hub(&root, &program);
        let pid = running.id();
        until("the earlier gateway did not come up", || is_ours(pid, &setup)).await;
        ran_in_turn(&program, &["v1"]).await;

        for _ in 0..2 {
            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            until("the earlier gateway was not taken", || kept.view().adopted).await;
            // Longer than a recycle of a gateway that never says hello.
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            let view = kept.view();
            assert_eq!((view.pid, view.adopted, view.starts, view.recycled, view.stale), (Some(pid), true, 0, 0, None));
            assert!(is_ours(pid, &setup), "a gateway on the program file on disk was stopped");
            kept.stop().await;
        }
        assert_eq!(ran(&program), ["v1"], "a gateway was started again");
        let _ = running.kill();
        let _ = running.wait();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A release that puts the same gateway build in place again (a new
    /// file, the same bytes) is no reason to restart it: taken as it is,
    /// and its record names the new file.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_same_build_put_in_place_again_takes_the_gateway_as_it_is() {
        let root = std::env::temp_dir().join(format!("pill-hub-again-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        let (mut running, _) = updated(&root, &program, |program| stand_in(program, "v1")).await;
        let pid = running.id();
        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the earlier gateway was not taken", || kept.view().adopted).await;
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let view = kept.view();
        assert_eq!((view.pid, view.starts, view.recycled, view.stale), (Some(pid), 0, 0, None));
        assert_eq!(ran(&program), ["v1"]);
        let record = read_program_record(&root.join(PROGRAM_FILE)).unwrap();
        assert_eq!(record.pid, pid);
        assert!(record.program.same_file(&ProgramId::of(&program).unwrap()), "{record:?}");
        kept.stop().await;
        let _ = running.kill();
        let _ = running.wait();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// (b) An update puts a new program file in place and the old one aside
    /// (`pill-gateway.prev`): the hub it starts replaces the running gateway
    /// with one from the new file. (c) That update rolled back puts the old
    /// file back: the hub started again replaces the gateway with one from
    /// it. A restart after takes it as it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_update_and_its_rollback_each_bring_the_gateway_onto_the_program_file_on_disk() {
        let root = std::env::temp_dir().join(format!("pill-hub-update-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("pill-gateway");
        let prev = root.join("pill-gateway.prev");
        let setup = root.join(SETUP_FILE);
        stand_in(&program, "v1");
        let (mut running, _) = updated(&root, &program, |program| stand_in(program, "v2")).await;
        let old = running.id();

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the gateway was not replaced", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
        let view = kept.view();
        let new = view.pid.unwrap();
        assert_ne!(new, old);
        assert_eq!((view.adopted, view.recycled, view.stale), (false, 1, None));
        assert!(view.last_recycle.as_deref().is_some_and(|why| why.contains(&format!("process {old}")) && why.contains("does not drain")), "{:?}", view.last_recycle);
        // The old one stopped as it is told to: it writes out what it
        // recorded first.
        let _ = running.wait();
        assert!(!is_ours(old, &setup));
        ran_in_turn(&program, &["v1", "v2"]).await;
        let record = read_program_record(&root.join(PROGRAM_FILE)).unwrap();
        assert_eq!(record.pid, new);
        assert!(record.program.same_file(&ProgramId::of(&program).unwrap()));

        // The new hub did not come up: the watchdog puts the old files back
        // and starts the old hub, which finds the new build's gateway.
        kept.stop().await;
        assert!(is_ours(new, &setup), "a stopping hub stopped its gateway");
        std::fs::remove_file(&program).unwrap();
        std::fs::rename(&prev, &program).unwrap();
        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the gateway was not put back", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
        let back = kept.view().pid.unwrap();
        assert_ne!(back, new);
        assert_eq!(kept.view().recycled, 1);
        until("the gateway of the update is still running", || !is_ours(new, &setup)).await;
        ran_in_turn(&program, &["v1", "v2", "v1"]).await;

        // Restarted with nothing new: taken as it is.
        kept.stop().await;
        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the gateway was not taken", || kept.view().adopted).await;
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let view = kept.view();
        assert_eq!((view.pid, view.starts, view.recycled), (Some(back), 0, 0));
        assert_eq!(ran(&program), ["v1", "v2", "v1"]);
        kept.stop().await;
        kill(back);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// While an update is on probation the gateway on the old program is
    /// left as it is, so a hub that is rolled back finds it untouched; once
    /// probation is over it is replaced.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_on_another_program_waits_for_the_updates_probation() {
        let root = std::env::temp_dir().join(format!("pill-hub-probation-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("upgrade")).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        let (mut running, setup) = updated(&root, &program, |program| stand_in(program, "v2")).await;
        let old = running.id();
        let pending = root.join(PENDING_FILE);
        std::fs::write(&pending, "{}").unwrap();

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the gateway was not seen to be on another program", || kept.view().stale.is_some()).await;
        tokio::time::sleep(Duration::from_millis(2_000)).await;
        let view = kept.view();
        assert_eq!((view.pid, view.adopted, view.starts, view.recycled), (Some(old), true, 0, 0));
        assert_eq!(view.upgrade, Upgrade::Waiting, "{view:?}");
        assert!(is_ours(old, &setup), "a gateway was stopped while the update was on probation");
        assert_eq!(ran(&program), ["v1"]);

        // Probation is over.
        std::fs::remove_file(&pending).unwrap();
        until("the gateway was not replaced once probation was over", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
        let _ = running.wait();
        ran_in_turn(&program, &["v1", "v2"]).await;
        let view = kept.view();
        assert_eq!((view.recycled, view.stale), (1, None));
        kept.stop().await;
        kill(view.pid.unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway that says, in its own hello, that it drains is asked to
    /// drain, and is not told to stop: it stops by itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_that_drains_is_asked_to_drain_and_stops_by_itself() {
        let root = std::env::temp_dir().join(format!("pill-hub-drains-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("pill-gateway");
        let ran_file = program.with_file_name("ran");
        stand_in_as(&program, "v1", &format!("trap 'echo drained >> \"{}\"; exit 0' USR2\ntrap 'echo told >> \"{}\"; exit 0' TERM\n", ran_file.display(), ran_file.display()));
        let (mut running, _) = updated(&root, &program, |program| stand_in(program, "v2")).await;
        let old = running.id();

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        let _hello = Hello::say(&root, old);
        until("the gateway was not replaced", || kept.view().recycled == 1 && kept.view().pid.is_some()).await;
        let _ = running.wait();
        ran_in_turn(&program, &["v1", "drained", "v2"]).await;
        let why = kept.view().last_recycle.unwrap_or_default();
        assert!(why.contains("drained and stopped"), "{why}");
        kept.stop().await;
        kill(kept.view().pid.unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// One that drains, but not in time, is told to stop; one that does not
    /// stop then is killed. Its hello is no help to a process it does not
    /// name, which is never sent the drain signal.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_that_does_not_drain_in_time_is_told_to_stop_and_then_killed() {
        let root = std::env::temp_dir().join(format!("pill-hub-stubborn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("pill-gateway");
        let ran_file = program.with_file_name("ran");
        stand_in_as(&program, "v1", &format!("trap 'echo asked >> \"{}\"' USR2\ntrap 'echo told >> \"{}\"' TERM\n", ran_file.display(), ran_file.display()));
        let (mut running, _) = updated(&root, &program, |program| stand_in(program, "v2")).await;
        let old = running.id();

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        let _hello = Hello::say(&root, old);
        // Making way: what the watchdog's probation sees meanwhile.
        until("the gateway making way was not said to be draining", || kept.view().upgrade == Upgrade::Draining).await;
        // Drain (1 s), then terminate (10 s), then kill.
        until_within(20, "the gateway was not replaced", || kept.view().recycled == 1 && kept.view().pid.is_some()).await;
        let status = running.wait().unwrap();
        assert_eq!(std::os::unix::process::ExitStatusExt::signal(&status), Some(libc::SIGKILL), "{status:?}");
        let why = kept.view().last_recycle.unwrap_or_default();
        assert!(why.contains("did not drain within 1 s") && why.contains("was killed"), "{why}");
        // The replacement has its process id before its shell has said it ran.
        let by = Instant::now() + Duration::from_secs(10);
        while ran(&program).last().map(String::as_str) != Some("v2") && Instant::now() < by {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let builds = ran(&program);
        assert_eq!(builds.first().map(String::as_str), Some("v1"), "{builds:?}");
        assert!(builds.contains(&"asked".to_owned()) && builds.contains(&"told".to_owned()), "{builds:?}");
        assert_eq!(builds.last().map(String::as_str), Some("v2"), "{builds:?}");
        kept.stop().await;
        kill(kept.view().pid.unwrap());

        // A hello in another process's name: the old one is never sent the
        // drain signal, only told to stop.
        let other = root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let program = other.join("pill-gateway");
        stand_in_as(&program, "v1", &format!("trap 'echo asked >> \"{0}\"; exit 0' USR2\ntrap 'echo told >> \"{0}\"; exit 0' TERM\n", program.with_file_name("ran").display()));
        let (mut running, _) = updated(&other, &program, |program| stand_in(program, "v2")).await;
        let kept = Kept::start(keeping_at(&program, &other), empty_feed(&other)).unwrap();
        let _hello = Hello::say(&other, running.id() + 100_000);
        until("the gateway was not replaced", || kept.view().recycled == 1 && kept.view().pid.is_some()).await;
        let _ = running.wait();
        ran_in_turn(&program, &["v1", "told", "v2"]).await;
        kept.stop().await;
        kill(kept.view().pid.unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// The gateway started from the new program file keeps exiting before
    /// it runs well: the keeper says so, and goes on starting it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_replacement_that_keeps_exiting_is_said_to_be_in_trouble() {
        let root = std::env::temp_dir().join(format!("pill-hub-degraded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        let ran_file = program.with_file_name("ran");
        let (mut running, _) = updated(&root, &program, |program| put_in_place(program, &format!("#!/bin/sh\necho v2 >> '{}'\nexit 3\n", ran_file.display()))).await;

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the replacement was not said to be in trouble", || kept.view().recycle_degraded.is_some()).await;
        let _ = running.wait();
        let view = kept.view();
        assert_eq!(view.recycled, 1);
        assert!(view.starts >= REPLACEMENT_EXITS as u64, "{view:?}");
        assert!(view.recycle_degraded.as_deref().is_some_and(|why| why.contains("times in a row before it ran well")), "{:?}", view.recycle_degraded);
        // What `/healthz` says, for the watchdog to roll the update back.
        assert_eq!(view.upgrade, Upgrade::Degraded, "{view:?}");
        kept.stop().await;
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The watchdog's `pending.json` holds a gateway on another program
    /// file while its `stage` is the hub's (or it has none, or cannot be
    /// read whole), and lets it be replaced once the stage is the
    /// gateway's or the file is gone.
    #[test]
    fn only_the_hubs_stage_of_a_probation_holds_the_gateway() {
        let dir = scratch("probation-stage");
        let pending = dir.join(PENDING_FILE);
        assert!(!probation_holds(&pending), "no probation");
        std::fs::create_dir_all(pending.parent().unwrap()).unwrap();
        for (text, holds) in [
            ("{}", true),
            (r#"{"from":"0.1.0","to":"0.2.0","stage":"hub"}"#, true),
            (r#"{"stage":"something newer"}"#, true),
            ("{ cut sho", true),
            (r#"{"from":"0.1.0","to":"0.2.0","stage":"gateway"}"#, false),
        ] {
            std::fs::write(&pending, text).unwrap();
            assert_eq!(probation_holds(&pending), holds, "{text}");
        }
        // Whether the gateway's stage was ever entered: now, or before a
        // reload or a restart put the stage back to the hub's.
        std::fs::remove_file(&pending).unwrap();
        assert!(!pending_gateway_entered(&pending), "no probation");
        for (text, entered) in [
            ("{}", false),
            (r#"{"stage":"hub"}"#, false),
            (r#"{"stage":"hub","gateway_entered":false}"#, false),
            (r#"{"stage":"hub","gateway_entered":"yes"}"#, false),
            ("{ cut sho", false),
            (r#"{"stage":"gateway"}"#, true),
            (r#"{"stage":"hub","gateway_entered":true}"#, true),
        ] {
            std::fs::write(&pending, text).unwrap();
            assert_eq!(pending_gateway_entered(&pending), entered, "{text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// After a reload or a restart of the watchdog in the gateway's stage,
    /// the gateway the update started runs the program file on disk: it is
    /// watched until it says hello, not taken for one with nothing to
    /// replace. One found so with no gateway's stage ever entered is taken
    /// as it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_updates_gateway_found_running_after_a_reload_is_watched_until_it_says_hello() {
        for entered in [true, false] {
            let root = std::env::temp_dir().join(format!("pill-hub-entered-{entered}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            stand_in(&program, "v2");
            let (mut running, setup) = started_by_an_earlier_hub(&root, &program);
            until("the gateway did not come up", || is_ours(running.id(), &setup)).await;
            let pid = running.id();
            std::fs::write(root.join(PENDING_FILE), format!(r#"{{"from":"0.1.0","to":"0.2.0","stage":"hub","gateway_entered":{entered}}}"#)).unwrap();

            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            until("the running gateway was not taken", || kept.view().adopted && kept.view().pid == Some(pid)).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            let view = kept.view();
            assert_eq!((view.starts, view.recycled), (0, 0), "{view:?}");
            if entered {
                assert_eq!(view.upgrade, Upgrade::Starting, "{view:?}");
                let _hello = Hello::say(&root, pid);
                until("the update's gateway was not said to be ready once it said hello", || kept.view().upgrade == Upgrade::Ready).await;
            } else {
                assert_eq!(view.upgrade, Upgrade::None, "{view:?}");
            }
            kept.stop().await;
            kill(pid);
            let _ = running.wait();
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[cfg(unix)]
    /// A gateway started fresh on an update's probation (none was running:
    /// the old one drained before this hub looked, or the app stopped it)
    /// is watched until it says hello; with no probation it is not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_started_fresh_on_probation_is_watched_until_it_says_hello() {
        for on_probation in [true, false] {
            let root = std::env::temp_dir().join(format!("pill-hub-fresh-{on_probation}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            stand_in(&program, "v2");
            if on_probation {
                std::fs::write(root.join(PENDING_FILE), r#"{"from":"0.1.0","to":"0.2.0","stage":"hub"}"#).unwrap();
            }
            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            until("no gateway was started", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
            let view = kept.view();
            let pid = view.pid.unwrap();
            if on_probation {
                assert_eq!(view.upgrade, Upgrade::Starting, "{view:?}");
                let _hello = Hello::say(&root, pid);
                until("the fresh gateway was not said to be ready once it said hello", || kept.view().upgrade == Upgrade::Ready).await;
            } else {
                assert_eq!(view.upgrade, Upgrade::None, "{view:?}");
            }
            kept.stop().await;
            kill(pid);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[cfg(unix)]
    /// A hub that started a gateway on an update's probation (none ran, or
    /// the old one exited while it was held) and reloads before the watchdog
    /// asked it, so `pending.json` says nothing of that gateway: it is
    /// written down as one still to say hello, the next hub watches it, and
    /// once it has said hello the hub after that takes it as it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_replacement_that_has_not_said_hello_is_watched_by_the_hub_after_an_early_reload() {
        const PENDING: &str = r#"{"from":"0.1.0","to":"0.2.0","at":7,"stage":"hub","gateway_entered":false}"#;
        for held in [false, true] {
            let root = std::env::temp_dir().join(format!("pill-hub-early-reload-{held}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            let pending = root.join(PENDING_FILE);
            let awaiting = || read_program_record(&root.join(PROGRAM_FILE)).expect("no program record").awaiting_hello;
            stand_in(&program, if held { "v1" } else { "v2" });
            let old = if held { Some(updated(&root, &program, |program| stand_in(program, "v2")).await.0) } else { None };
            std::fs::write(&pending, PENDING).unwrap();

            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            if let Some(mut old) = old {
                until("the old gateway was not held", || kept.view().stale.is_some()).await;
                assert_eq!(awaiting(), None, "the old gateway was taken for the update's");
                kill(old.id());
                let _ = old.wait();
            }
            until("no gateway was started", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
            let view = kept.view();
            let pid = view.pid.unwrap();
            assert_eq!((view.upgrade, awaiting()), (Upgrade::Starting, Some(7)), "{view:?}");
            kept.stop().await;
            drop(kept);

            // The hub the reload starts.
            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            until("the running gateway was not taken", || kept.view().adopted && kept.view().pid == Some(pid)).await;
            let view = kept.view();
            assert_eq!((view.starts, view.upgrade, awaiting()), (0, Upgrade::Starting, Some(7)), "{view:?}");
            let hello = Hello::say(&root, pid);
            until("the gateway was not said to be ready once it said hello", || kept.view().upgrade == Upgrade::Ready).await;
            assert_eq!(awaiting(), None, "its hello was not written down");
            drop(hello);
            kept.stop().await;
            drop(kept);

            // And the one after that: it came up, so there is nothing to watch.
            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            until("the running gateway was not taken", || kept.view().adopted && kept.view().pid == Some(pid)).await;
            assert_eq!(kept.view().upgrade, Upgrade::None, "{:?}", kept.view());
            assert_eq!(std::fs::read_to_string(&pending).unwrap(), PENDING, "the keeper never touches the watchdog's file");
            kept.stop().await;
            kill(pid);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[cfg(unix)]
    /// A gateway the update on probation did not start is never said to be
    /// starting, so a rollback never stops it: one no update started, one an
    /// earlier update did, or one with no probation, or none that says which
    /// update it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_the_update_on_probation_did_not_start_is_taken_as_it_is() {
        for (case, awaiting, pending) in [
            ("unreplaced", None, Some(r#"{"at":7,"stage":"hub","gateway_entered":false}"#)),
            ("earlier-update", Some(6), Some(r#"{"at":7,"stage":"hub","gateway_entered":false}"#)),
            ("no-probation", Some(7), None),
            ("unnamed-update", Some(7), Some(r#"{"stage":"hub"}"#)),
        ] {
            let root = std::env::temp_dir().join(format!("pill-hub-not-its-own-{case}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            stand_in(&program, "v1");
            let (mut running, setup) = started_by_an_earlier_hub(&root, &program);
            until("the gateway did not come up", || is_ours(running.id(), &setup)).await;
            let pid = running.id();
            write_program_record(&root, pid, ProgramId::read(&program).unwrap(), awaiting).unwrap();
            if let Some(pending) = pending {
                std::fs::write(root.join(PENDING_FILE), pending).unwrap();
            }

            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            until("the running gateway was not taken", || kept.view().adopted && kept.view().pid == Some(pid)).await;
            let view = kept.view();
            assert_eq!((view.upgrade, view.starts, view.recycled), (Upgrade::None, 0, 0), "{case}: {view:?}");
            assert!(is_ours(pid, &setup), "{case}: the gateway was stopped");
            kept.stop().await;
            kill(pid);
            let _ = running.wait();
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[cfg(unix)]
    /// A gateway stopped for listening elsewhere while an update is on
    /// probation is replaced by one from the update's program file: that is
    /// said from the moment the old one is told to stop, and the new one is
    /// watched, and written down as still to say hello, until it does. With
    /// no probation nothing is said of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_started_again_to_listen_elsewhere_on_probation_is_watched_until_it_says_hello() {
        for on_probation in [true, false] {
            let root = scratch(&format!("listen-probation-{on_probation}"));
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            let go = root.join("go");
            // Told to stop, it goes once it is let go.
            stand_in_as(&program, "v1", &format!("trap 'while [ ! -e \"{}\" ]; do sleep 0.05; done; exit 0' TERM\n", go.display()));
            let p = free_port();
            let (mut running, old) = running_with(&program, &root, &[format!("100.64.0.10:{p}")]);
            until("the earlier gateway did not come up", || is_ours(old, &root.join(SETUP_FILE))).await;
            ran_in_turn(&program, &["v1"]).await;
            stand_in(&program, "v2");
            if on_probation {
                std::fs::write(root.join(PENDING_FILE), r#"{"at":7,"stage":"hub","gateway_entered":false}"#).unwrap();
            }

            let kept = Kept::start(keeping_on(&program, &root, &format!("127.0.0.1:{p}")), empty_feed(&root)).unwrap();
            if on_probation {
                until("the old gateway was not said to make way", || kept.view().upgrade == Upgrade::Draining).await;
                assert_eq!(kept.view().starts, 0, "{:?}", kept.view());
            }
            std::fs::write(&go, "").unwrap();
            until("no gateway was started in its place", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
            let _ = running.wait();
            let view = kept.view();
            let pid = view.pid.unwrap();
            let awaiting = || read_program_record(&root.join(PROGRAM_FILE)).filter(|record| record.pid == pid).expect("no record of the new gateway").awaiting_hello;
            if on_probation {
                assert_eq!((view.upgrade, awaiting()), (Upgrade::Starting, Some(7)), "{view:?}");
                let _hello = Hello::say(&root, pid);
                until("it was not said to be ready once it said hello", || kept.view().upgrade == Upgrade::Ready).await;
            } else {
                assert_eq!(view.upgrade, Upgrade::None, "{view:?}");
            }
            assert_eq!(awaiting(), None);
            ran_in_turn(&program, &["v1", "v2"]).await;
            kept.stop().await;
            kill(pid);
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[cfg(unix)]
    /// A gateway that listens elsewhere and does not stop when it is told to
    /// is killed before one is started in its place, on probation or not: it
    /// may hold the ports the new one needs, and nothing would find it later.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_listening_elsewhere_that_does_not_stop_is_killed_before_another_is_started() {
        async fn replaced(on_probation: bool) {
            let root = scratch(&format!("listen-hung-{on_probation}"));
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            stand_in_as(&program, "v1", &format!("trap 'echo told >> \"{}\"' TERM\n", program.with_file_name("ran").display()));
            let p = free_port();
            let (mut running, old) = running_with(&program, &root, &[format!("100.64.0.10:{p}")]);
            let setup = root.join(SETUP_FILE);
            until("the earlier gateway did not come up", || is_ours(old, &setup)).await;
            ran_in_turn(&program, &["v1"]).await;
            stand_in(&program, "v2");
            if on_probation {
                std::fs::write(root.join(PENDING_FILE), r#"{"at":7,"stage":"hub","gateway_entered":false}"#).unwrap();
            }

            let kept = Kept::start(keeping_on(&program, &root, &format!("127.0.0.1:{p}")), empty_feed(&root)).unwrap();
            // Told to stop (10 s), then killed.
            until_within(20, "no gateway was started in its place", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
            let view = kept.view();
            // Looked at before it is waited for, which would hang on one
            // left running.
            let left = is_ours(old, &setup);
            if left {
                kill(old);
            }
            let status = running.wait().unwrap();
            assert!(!left, "the new gateway was started beside the hung one: {view:?}");
            assert_eq!(std::os::unix::process::ExitStatusExt::signal(&status), Some(libc::SIGKILL), "{status:?}");
            ran_in_turn(&program, &["v1", "told", "v2"]).await;
            assert_eq!(view.upgrade, if on_probation { Upgrade::Starting } else { Upgrade::None }, "{view:?}");
            kept.stop().await;
            kill(view.pid.unwrap());
            let _ = std::fs::remove_dir_all(&root);
        }
        tokio::join!(replaced(true), replaced(false));
    }

    #[cfg(unix)]
    /// A gateway that ran the program file on disk already and exits while an
    /// update is on probation is started again, not replaced: it is not
    /// written down as one the update waits for, or the next hub would watch
    /// it, and a rollback stop it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_started_again_on_probation_but_not_replaced_is_not_waited_for() {
        let root = scratch("restart-probation");
        std::fs::create_dir_all(root.join("upgrade")).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        let (mut running, setup) = started_by_an_earlier_hub(&root, &program);
        let old = running.id();
        until("the gateway did not come up", || is_ours(old, &setup)).await;
        std::fs::write(root.join(PENDING_FILE), r#"{"at":7,"stage":"hub","gateway_entered":false}"#).unwrap();

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the running gateway was not taken", || kept.view().adopted && kept.view().pid == Some(old)).await;
        kill(old);
        let _ = running.wait();
        // Its record is written before the keeper says its process.
        until("it was not started again", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
        let view = kept.view();
        let record = read_program_record(&root.join(PROGRAM_FILE)).expect("no program record");
        assert_eq!((Some(record.pid), record.awaiting_hello), (view.pid, None), "{view:?}");
        assert_eq!(view.upgrade, Upgrade::None, "{view:?}");
        kept.stop().await;
        kill(record.pid);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// A gateway found running is said to be waiting until all that tells
    /// whether the update started it was read, never to be none before: the
    /// watchdog would pass the update. `pending.json` is a pipe here, so the
    /// keeper stands still where it reads it until the test writes to it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_looked_at_is_said_to_wait_until_the_probation_is_read() {
        use std::io::Write;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::OpenOptionsExt;
        let root = scratch("probation-read");
        std::fs::create_dir_all(root.join("upgrade")).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v2");
        let (mut running, setup) = started_by_an_earlier_hub(&root, &program);
        let pid = running.id();
        until("the gateway did not come up", || is_ours(pid, &setup)).await;
        let pending = root.join(PENDING_FILE);
        let named = std::ffi::CString::new(pending.as_os_str().as_bytes()).unwrap();
        // SAFETY: a NUL-ended path alive for the call.
        assert_eq!(unsafe { libc::mkfifo(named.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        // It opens for writing, unwaited, only once the keeper reads it.
        let opened = std::cell::RefCell::new(None);
        until("the keeper did not read the probation", || {
            *opened.borrow_mut() = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&pending).ok();
            opened.borrow().is_some()
        })
        .await;
        let said = kept.view().upgrade;
        // Let go before anything is asserted, or a failure would hang.
        let mut pipe = opened.into_inner().unwrap();
        pipe.write_all(br#"{"stage":"hub","gateway_entered":true}"#).unwrap();
        drop(pipe);
        assert_eq!(said, Upgrade::Waiting);
        until("the update's gateway was not watched", || kept.view().upgrade == Upgrade::Starting).await;
        kept.stop().await;
        kill(pid);
        let _ = running.wait();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// The program record is replaced whole, owner-only, never written over
    /// in place; one that cannot be written leaves the one before as it was,
    /// and nothing beside it.
    #[test]
    fn a_program_record_is_replaced_whole_or_left_as_it_was() {
        let dir = scratch("program-record-whole");
        let program = dir.join("pill-gateway");
        std::fs::write(&program, "v1").unwrap();
        let id = ProgramId::read(&program).unwrap();
        let (file, partial) = (dir.join(PROGRAM_FILE), dir.join(PROGRAM_PARTIAL));
        write_program_record(&dir, 41, id.clone(), Some(7)).unwrap();
        let first = std::fs::read_to_string(&file).unwrap();

        // The file that was there is still whole to who has it open.
        let before = std::fs::File::open(&file).unwrap();
        said_hello(&dir, 41);
        assert_eq!(std::io::read_to_string(before).unwrap(), first, "the record was written over in place");
        assert_eq!(read_program_record(&file).unwrap().awaiting_hello, None);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!partial.exists());

        // The new one cannot be written.
        let kept = std::fs::read_to_string(&file).unwrap();
        std::fs::create_dir(&partial).unwrap();
        assert!(write_program_record(&dir, 42, id.clone(), None).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), kept);
        std::fs::remove_dir(&partial).unwrap();

        // It cannot be put in place: it is not left beside.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(file.join("in-the-way")).unwrap();
        assert!(write_program_record(&dir, 42, id, None).is_err());
        assert!(!partial.exists(), "the record not put in place was left there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A program record from a hub before `awaiting_hello` reads as one with
    /// nothing to wait for, and one with nothing to wait for is written as
    /// before. The same build put in place again keeps what it waits for.
    #[test]
    fn a_program_record_says_what_it_waits_for_only_where_it_does() {
        let dir = scratch("program-record");
        let file = dir.join(PROGRAM_FILE);
        std::fs::write(&file, r#"{"pid":41,"program":{"dev":1,"ino":2,"size":3,"mtime":4,"mtime_nsec":5}}"#).unwrap();
        let old = read_program_record(&file).expect("a record from before could not be read");
        assert_eq!((old.pid, old.awaiting_hello), (41, None));
        write_program_record(&dir, old.pid, old.program, None).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("awaiting_hello"));

        let program = dir.join("pill-gateway");
        stand_in(&program, "v1");
        write_program_record(&dir, 41, ProgramId::read(&program).unwrap(), Some(7)).unwrap();
        stand_in(&program, "v1");
        assert_eq!(runs(&dir, 41, &program), Runs::Current);
        let kept = read_program_record(&file).unwrap();
        assert!(kept.program.same_file(&ProgramId::of(&program).unwrap()), "{kept:?}");
        assert_eq!(kept.awaiting_hello, Some(7));
        // Another process's hello is not this one's.
        said_hello(&dir, 42);
        assert_eq!(read_program_record(&file).unwrap().awaiting_hello, Some(7));
        said_hello(&dir, 41);
        assert_eq!(read_program_record(&file).unwrap().awaiting_hello, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    /// A new program file that cannot be run at all is a replacement in
    /// trouble, said so after as many tries as one that keeps exiting.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_replacement_that_cannot_be_started_is_said_to_be_in_trouble() {
        let root = std::env::temp_dir().join(format!("pill-hub-unstartable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        // Not a program: no interpreter line, and not executable.
        let (mut running, _) = updated(&root, &program, |program| std::fs::write(program, [0u8, 1, 2, 3]).unwrap()).await;

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the replacement that cannot start was not said to be in trouble", || kept.view().upgrade == Upgrade::Degraded).await;
        let _ = running.wait();
        let view = kept.view();
        assert_eq!((view.recycled, view.starts, view.pid), (1, 0, None), "{view:?}");
        assert!(view.recycle_degraded.as_deref().is_some_and(|why| why.contains("could not be started 3 times")), "{:?}", view.recycle_degraded);
        kept.stop().await;
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// So is an update's program file that cannot be run when it replaces no
    /// gateway on another program: the first one started on probation, with
    /// none running before it or one stopped for listening elsewhere. Its
    /// tries are counted from one to the next.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_first_gateway_on_probation_that_cannot_be_started_is_said_to_be_in_trouble() {
        for listens_elsewhere in [false, true] {
            let root = scratch(&format!("unstartable-first-{listens_elsewhere}"));
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            let p = free_port();
            let old = if listens_elsewhere {
                stand_in(&program, "v1");
                let (running, old) = running_with(&program, &root, &[format!("100.64.0.10:{p}")]);
                until("the earlier gateway did not come up", || is_ours(old, &root.join(SETUP_FILE))).await;
                ran_in_turn(&program, &["v1"]).await;
                std::fs::rename(&program, program.with_extension("prev")).unwrap();
                Some(running)
            } else {
                None
            };
            // Not a program: no interpreter line, and not executable.
            std::fs::write(&program, [0u8, 1, 2, 3]).unwrap();
            std::fs::write(root.join(PENDING_FILE), r#"{"at":7,"stage":"hub","gateway_entered":false}"#).unwrap();

            let kept = Kept::start(keeping_on(&program, &root, &format!("127.0.0.1:{p}")), empty_feed(&root)).unwrap();
            until("a first gateway that cannot start was not said to be in trouble", || kept.view().upgrade == Upgrade::Degraded).await;
            if let Some(mut old) = old {
                let _ = old.wait();
            }
            let view = kept.view();
            assert_eq!((view.recycled, view.starts, view.pid), (0, 0, None), "{view:?}");
            assert!(view.recycle_degraded.as_deref().is_some_and(|why| why.contains("could not be started 3 times")), "{:?}", view.recycle_degraded);
            kept.stop().await;
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[cfg(unix)]
    /// Starts that failed are trouble only until a gateway started after
    /// them says hello, however the first start came about: with none
    /// running before it, one stopped for listening elsewhere, or one on
    /// another program recycled. What went wrong before is then not counted
    /// with what does later: one quick exit is not trouble yet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_that_could_not_be_started_is_in_trouble_only_until_one_says_hello() {
        async fn started(case: &str) {
            let root = scratch(&format!("started-after-all-{case}"));
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            // Not a program: no interpreter line, and not executable.
            let unstartable = |program: &Path| std::fs::write(program, [0u8, 1, 2, 3]).unwrap();
            let p = free_port();
            let (old, keeping) = match case {
                "recycled" => {
                    stand_in(&program, "v1");
                    let (running, _) = updated(&root, &program, unstartable).await;
                    (Some(running), keeping_at(&program, &root))
                }
                "listens-elsewhere" => {
                    stand_in(&program, "v1");
                    let (running, old) = running_with(&program, &root, &[format!("100.64.0.10:{p}")]);
                    until("the earlier gateway did not come up", || is_ours(old, &root.join(SETUP_FILE))).await;
                    ran_in_turn(&program, &["v1"]).await;
                    std::fs::rename(&program, program.with_extension("prev")).unwrap();
                    unstartable(&program);
                    (Some(running), keeping_on(&program, &root, &format!("127.0.0.1:{p}")))
                }
                _ => {
                    unstartable(&program);
                    (None, keeping_at(&program, &root))
                }
            };
            // A recycle waits for the gateway's stage; the others start one
            // in the hub's own.
            let stage = if case == "recycled" { PENDING_STAGE_GATEWAY } else { "hub" };
            std::fs::write(root.join(PENDING_FILE), json!({ "at": 7, "stage": stage }).to_string()).unwrap();

            let kept = Kept::start(keeping, empty_feed(&root)).unwrap();
            until("a gateway that cannot start was not said to be in trouble", || kept.view().upgrade == Upgrade::Degraded).await;
            if let Some(mut old) = old {
                let _ = old.wait();
            }
            stand_in(&program, "v2");
            until("the gateway was not started once it could be", || kept.view().pid.is_some()).await;
            let view = kept.view();
            // Started, but not yet seen to come up.
            assert_eq!((view.starts, view.recycled, view.upgrade), (1, u64::from(case == "recycled"), Upgrade::Degraded), "{case}: {view:?}");
            let pid = view.pid.unwrap();
            let hello = Hello::say(&root, pid);
            until("a gateway that said hello was still said to be in trouble", || kept.view().upgrade == Upgrade::Ready).await;
            assert_eq!(kept.view().recycle_degraded, None, "{case}");

            drop(hello);
            kill(pid);
            until("the gateway was not started again", || kept.view().starts == 2 && kept.view().pid.is_some()).await;
            let view = kept.view();
            assert_eq!((view.upgrade, view.recycle_degraded.as_deref()), (Upgrade::Starting, None), "{case}: {view:?}");
            kept.stop().await;
            kill(view.pid.unwrap());
            let _ = std::fs::remove_dir_all(&root);
        }
        tokio::join!(started("fresh"), started("listens-elsewhere"), started("recycled"));
    }

    #[cfg(unix)]
    /// A gateway that started and exited before it ran well is trouble a
    /// hello does not end, as the next one may exit as soon: whether every
    /// try was such an exit, or one was and starts that failed followed it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_that_kept_exiting_is_in_trouble_after_one_says_hello() {
        async fn exited(starts_fail: bool) {
            let root = scratch(&format!("hello-after-exits-{starts_fail}"));
            std::fs::create_dir_all(root.join("upgrade")).unwrap();
            let program = root.join("pill-gateway");
            let ran_file = program.with_file_name("ran");
            // With `starts_fail`, it puts a file that is not executable in
            // its own place before it exits.
            let spoil = if starts_fail { format!("echo bad > '{0}.bad'\nmv '{0}.bad' '{0}'\n", program.display()) } else { String::new() };
            put_in_place(&program, &format!("#!/bin/sh\necho bad >> '{}'\n{spoil}exit 3\n", ran_file.display()));
            std::fs::write(root.join(PENDING_FILE), r#"{"at":7,"stage":"hub"}"#).unwrap();

            let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
            until("a gateway that keeps exiting was not said to be in trouble", || kept.view().upgrade == Upgrade::Degraded).await;
            let why = kept.view().recycle_degraded.unwrap_or_default();
            // Not how many times: it may have exited again since.
            assert!(why.contains(if starts_fail { "could not be started" } else { "times in a row before it ran well" }), "{why}");
            if starts_fail {
                assert_eq!(kept.view().starts, 1, "{:?}", kept.view());
            }
            stand_in(&program, "good");
            until("the good build did not run", || ran(&program).last().is_some_and(|build| build == "good") && kept.view().pid.is_some()).await;
            let pid = kept.view().pid.unwrap();
            let _hello = Hello::say(&root, pid);
            // Its hello was heard: it is written down under the same lock.
            until("its hello was not heard", || read_program_record(&root.join(PROGRAM_FILE)).is_some_and(|record| record.pid == pid && record.awaiting_hello.is_none())).await;
            let view = kept.view();
            assert_eq!((view.pid, view.upgrade), (Some(pid), Upgrade::Degraded), "{view:?}");
            assert!(view.recycle_degraded.is_some(), "{view:?}");
            kept.stop().await;
            kill(pid);
            let _ = std::fs::remove_dir_all(&root);
        }
        tokio::join!(exited(false), exited(true));
    }

    #[cfg(unix)]
    /// A gateway that has not said hello in time is in trouble, and the
    /// hello it says after that does not end it: it ran badly.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_that_said_hello_too_late_is_still_in_trouble() {
        let root = scratch("late-hello");
        let program = root.join("pill-gateway");
        std::fs::write(&program, "v2").unwrap();
        // No process is started: the watch asks only the link and `process`.
        let pid = 41;
        write_program_record(&root, pid, ProgramId::read(&program).unwrap(), Some(7)).unwrap();
        let feed = empty_feed(&root);
        let six = Six { threads: feed.clone(), accounts: feed.clone(), credentials: feed.clone(), secrets: feed.clone(), reports: feed.clone(), usage: feed };
        let link = Arc::new(HubLink::serve(root.join(LINK_SOCKET), six).unwrap());
        let process = Arc::new(Mutex::new(Process { pid: Some(pid), replacing: true, upgrade: Upgrade::Starting, ..Process::default() }));
        let said = || {
            let now = process.lock().unwrap();
            (now.upgrade(), now.ran_badly, now.recycle_degraded.clone().unwrap_or_default())
        };

        // Out of time at its first look.
        let watching = tokio::spawn(watch_replacement(root.clone(), pid, link.clone(), process.clone(), Arc::default(), Duration::ZERO));
        until("a gateway that said no hello was not said to be in trouble", || said().0 == Upgrade::Degraded).await;
        let before = said();
        assert!(before.1 && before.2.contains("has not said hello"), "{before:?}");

        let hello = Hello::say(&root, pid);
        // Its hello was heard: it is written down under the same lock.
        until("its hello was not heard", || read_program_record(&root.join(PROGRAM_FILE)).is_some_and(|record| record.awaiting_hello.is_none())).await;
        assert_eq!(said(), before, "a late hello ended the trouble");

        watching.abort();
        drop(hello);
        tokio::task::spawn_blocking(move || link.stop()).await.unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A hello ends the trouble of starts that failed, and of nothing else:
    /// a gateway that exited too soon, or said hello too late, is in trouble
    /// until one runs well.
    #[test]
    fn a_hello_ends_only_the_trouble_of_failed_starts() {
        let trouble = |ran_badly| Process { replacing: true, quick_exits: 3, ran_badly, recycle_degraded: Some("trouble".into()), upgrade: Upgrade::Starting, ..Process::default() };
        let mut failed = trouble(false);
        assert!(failed.heard_hello());
        assert_eq!((failed.upgrade(), failed.quick_exits, failed.replacing), (Upgrade::Ready, 0, true));
        assert!(!failed.heard_hello(), "trouble that is over was ended again");
        let mut badly = trouble(true);
        assert!(!badly.heard_hello());
        assert_eq!((badly.upgrade(), badly.quick_exits, badly.ran_badly), (Upgrade::Degraded, 3, true));
        // Until one runs well.
        badly.trouble_over();
        assert_eq!((badly.upgrade(), badly.quick_exits, badly.ran_badly), (Upgrade::Ready, 0, false));
    }

    /// Two quick exits of a gateway watched are no trouble yet, and the third
    /// is. The tests that run real processes cannot say which exit it was:
    /// another may come before they look.
    #[test]
    fn the_third_quick_exit_is_the_one_that_is_trouble() {
        let mut now = Process { pid: Some(41), replacing: true, upgrade: Upgrade::Starting, ..Process::default() };
        for nth in 1..=2 {
            assert_eq!(now.exited("exit status: 3", false), None, "exit {nth}");
            assert_eq!((now.upgrade(), now.quick_exits, now.pid), (Upgrade::Starting, nth, None));
        }
        let why = now.exited("exit status: 3", false).expect("the third quick exit was no trouble");
        assert!(why.contains("exited 3 times in a row") && why.contains("exit status: 3"), "{why}");
        assert_eq!(now.recycle_degraded.as_ref(), Some(&why));
        assert_eq!((now.upgrade(), now.ran_badly, now.replacing), (Upgrade::Degraded, true, true));
    }

    /// An exit after the gateway ran well ends the watch and its trouble, and
    /// no exit of a gateway that is not watched is counted.
    #[test]
    fn an_exit_after_it_ran_well_ends_the_watch() {
        let mut now = Process { replacing: true, quick_exits: 3, ran_badly: true, recycle_degraded: Some("trouble".into()), upgrade: Upgrade::Ready, ..Process::default() };
        assert_eq!(now.exited("exit status: 0", true), None);
        assert_eq!((now.upgrade(), now.quick_exits, now.ran_badly, now.replacing), (Upgrade::Ready, 0, false, false));
        for _ in 0..REPLACEMENT_EXITS {
            assert_eq!(now.exited("exit status: 3", false), None);
        }
        assert_eq!((now.upgrade(), now.quick_exits, now.ran_badly), (Upgrade::Ready, 0, false));
        assert_eq!(now.last_exit.as_deref(), Some("exit status: 3"));
    }

    #[cfg(unix)]
    /// The hub's own keeper is what `/healthz` says of its gateway,
    /// word for word: `waiting` while held, `starting` once replaced. It
    /// reads its own hub's keeper alone, whatever other tests' hubs keep.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn healthz_says_what_the_hubs_own_keeper_says() {
        async fn healthz(gateway: &SpokenFor) -> serde_json::Value {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let front = crate::front::Front {
                app: None,
                version: "0.0.0".into(),
                fleet: None,
                ids: crate::front::HubIds { gateway: gateway.clone(), ..crate::front::HubIds::default() },
                streams: None,
                gzipped: crate::front::GzipCache::default(),
                remote_mcp_oauth: None,
            };
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let at = listener.local_addr().unwrap();
            let asking = tokio::spawn(async move {
                let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
                stream.write_all(b"GET /healthz HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").await.unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).await.unwrap();
                answer
            });
            let (served, _) = listener.accept().await.unwrap();
            front.serve(served, None).await;
            let answer = asking.await.unwrap();
            serde_json::from_str(answer.split_once("\r\n\r\n").map(|(_, body)| body).unwrap_or_default()).unwrap_or_else(|err| panic!("{err}: {answer}"))
        }

        let root = std::env::temp_dir().join(format!("pill-hub-published-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("upgrade")).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        let (mut running, _) = updated(&root, &program, |program| stand_in(program, "v2")).await;
        let pending = root.join(PENDING_FILE);
        std::fs::write(&pending, r#"{"stage":"hub"}"#).unwrap();

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the gateway was not seen to be on another program", || kept.view().stale.is_some()).await;
        let spoken = kept.spoken_for();
        assert_eq!(spoken.upgrade_now(), Upgrade::Waiting);
        let said = healthz(&spoken).await;
        assert_eq!(said["gateway_upgrade"], "waiting", "{said}");

        std::fs::write(&pending, r#"{"stage":"gateway"}"#).unwrap();
        until("the gateway was not replaced", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
        let _ = running.wait();
        assert_eq!(spoken.upgrade_now(), Upgrade::Starting);
        let said = healthz(&spoken).await;
        assert_eq!(said["gateway_upgrade"], "starting", "{said}");
        // Another hub's in this process, which keeps none, is not this one's.
        let said = healthz(&SpokenFor::default()).await;
        assert_eq!(said["gateway_upgrade"], "none", "{said}");
        let new = kept.view().pid.unwrap();
        kept.stop().await;
        kill(new);
        drop(kept);
        // Its watch lets go of it within a second of the stop.
        until("a keeper gone still spoke for its gateway", || spoken.upgrade_now() == Upgrade::None).await;
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// Each of two hubs in one process answers `/healthz` for its own
    /// gateway: one begun while an update is on probation, whose gateway has
    /// said no hello yet, is still said to be on its way once another hub,
    /// with nothing to replace, was started after it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_started_hubs_healthz_speaks_for_its_own_gateway() {
        async fn upgrade_said(hub: &crate::Hub) -> String {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut stream = tokio::net::TcpStream::connect(hub.clients.as_ref().unwrap().address()).await.unwrap();
            stream.write_all(b"GET /healthz HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            let said: serde_json::Value = serde_json::from_str(answer.split_once("\r\n\r\n").map(|(_, body)| body).unwrap_or_default()).unwrap_or_else(|err| panic!("{err}: {answer}"));
            said["gateway_upgrade"].as_str().unwrap_or_else(|| panic!("{said}")).to_owned()
        }

        let root = std::env::temp_dir().join(format!("pill-hub-own-gateway-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = listening_stand_in(&root);
        let start = async |name: &str, updating: bool| {
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let mut config = crate::Config::at(root.join(name));
            config.gateway = Some(program.clone());
            config.models_listen = "127.0.0.1:0".into();
            config.clients = Some("127.0.0.1:0".into());
            std::fs::create_dir_all(config.data.join("upgrade")).unwrap();
            if updating {
                std::fs::write(config.data.join(PENDING_FILE), r#"{"stage":"gateway"}"#).unwrap();
            }
            crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let kept = hub.gateway.clone().unwrap();
            until_within(30, "its gateway was not started", || kept.view().pid.is_some()).await;
            hub
        };
        let updating = start("updating", true).await;
        let settled = start("settled", false).await;
        // In trouble instead, should the other have taken so long to start.
        let said = upgrade_said(&updating).await;
        assert!(["starting", "degraded"].contains(&said.as_str()), "{said}");
        assert_eq!(upgrade_said(&settled).await, "none");
        for hub in [updating, settled] {
            let pid = hub.gateway.as_ref().unwrap().view().pid;
            hub.stop().await;
            if let Some(pid) = pid {
                kill(pid);
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// Once the watchdog has seen the new hub through its own probation and
    /// moves it on to the gateway (`stage: "gateway"`, `pending.json` still
    /// there, so the update may yet be rolled back), the gateway on the old
    /// program is replaced, and what the keeper says of it goes `waiting`,
    /// then `starting`, then `ready` once the new one says hello.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_on_another_program_is_replaced_once_the_hub_is_through_its_probation() {
        let root = std::env::temp_dir().join(format!("pill-hub-probation-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("upgrade")).unwrap();
        let program = root.join("pill-gateway");
        stand_in(&program, "v1");
        let (mut running, setup) = updated(&root, &program, |program| stand_in(program, "v2")).await;
        let old = running.id();
        let pending = root.join(PENDING_FILE);
        std::fs::write(&pending, r#"{"from":"0.1.0","to":"0.2.0","stage":"hub"}"#).unwrap();

        let kept = Kept::start(keeping_at(&program, &root), empty_feed(&root)).unwrap();
        until("the gateway was not seen to be on another program", || kept.view().stale.is_some()).await;
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let view = kept.view();
        assert_eq!((view.pid, view.starts, view.recycled, view.upgrade), (Some(old), 0, 0, Upgrade::Waiting), "{view:?}");
        assert!(is_ours(old, &setup), "a gateway was stopped while the hub was on probation");

        // The hub is through: the gateway's turn, the update still pending.
        std::fs::write(&pending, r#"{"from":"0.1.0","to":"0.2.0","stage":"gateway"}"#).unwrap();
        until("the gateway was not replaced once the hub was through", || kept.view().starts == 1 && kept.view().pid.is_some()).await;
        assert!(pending.exists(), "the keeper never touches the watchdog's file");
        let _ = running.wait();
        ran_in_turn(&program, &["v1", "v2"]).await;
        let view = kept.view();
        assert_eq!((view.recycled, view.stale.as_deref(), view.upgrade), (1, None, Upgrade::Starting), "{view:?}");

        // The new one says hello: ready, for the watchdog to pass it.
        let new = view.pid.unwrap();
        let _hello = Hello::say(&root, new);
        until("the replacement was not said to be ready once it said hello", || kept.view().upgrade == Upgrade::Ready).await;
        kept.stop().await;
        kill(new);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What sandboxes are sent to is the loopback listener the gateway said
    /// it has, and nothing else: one it could not have, or has not said it
    /// has, is why not; an address off loopback is never taken. The same on
    /// each kind of address the gateway listens on.
    #[test]
    fn sandboxes_are_sent_to_the_loopback_listener_only_once_the_gateway_says_it_has_it() {
        let own = at("100.64.0.10:7422");
        let aux = at("127.0.0.1:7422");
        let has = BoundListeners { addrs: vec![own, aux], failed_optional: Vec::new() };
        let tunnel_status_of = |address, tunnel, bound: &BoundListeners| super::tunnel_status_of(address, Some(tunnel), bound);
        assert_eq!(tunnel_status_of(own, aux, &has), Ok("http://127.0.0.1:7422".to_owned()));
        let lost = BoundListeners { addrs: vec![own], failed_optional: vec![FailedListener { addr: aux, error: "Address already in use (os error 98)".into() }] };
        let why = tunnel_status_of(own, aux, &lost).unwrap_err();
        assert!(why.contains("127.0.0.1:7422") && why.contains("Address already in use") && why.contains("100.64.0.10:7422"), "{why}");
        // Said listening and failed both: failed wins.
        let both = BoundListeners { addrs: vec![own, aux], failed_optional: lost.failed_optional.clone() };
        assert!(tunnel_status_of(own, aux, &both).is_err());
        // Not said yet (a gateway between its hello and its listening).
        let why = tunnel_status_of(own, aux, &BoundListeners::default()).unwrap_err();
        assert!(why.contains("has not said"), "{why}");
        // Whatever else it says it listens on is no address to send to.
        let elsewhere = BoundListeners { addrs: vec![own, at("10.0.0.1:7422")], failed_optional: Vec::new() };
        assert!(tunnel_status_of(own, aux, &elsewhere).is_err());
        assert!(tunnel_status_of(own, at("10.0.0.1:7422"), &BoundListeners { addrs: vec![at("10.0.0.1:7422")], failed_optional: Vec::new() }).is_err());

        // On loopback alone, and on a wildcard, which takes its family's
        // loopback on its own port and nothing else (with the listener
        // beside it where it needs one).
        let on = |addr: &str| BoundListeners { addrs: its_own(at(addr), WILDCARD_HAS_LOOPBACK), failed_optional: Vec::new() };
        for (address, tunnel) in [("127.0.0.1:7422", "127.0.0.1:7422"), ("[::1]:7422", "[::1]:7422"), ("0.0.0.0:7422", "127.0.0.1:7422"), ("[::]:7422", "[::1]:7422")] {
            let (address, tunnel) = (at(address), at(tunnel));
            assert!(tunnel_status_of(address, tunnel, &BoundListeners::default()).unwrap_err().contains("has not said"), "{address}");
            assert_eq!(tunnel_status_of(address, tunnel, &on(&address.to_string())), Ok(format!("http://{tunnel}")), "{address}");
            let elsewhere = SocketAddr::new(address.ip(), 7423);
            assert!(tunnel_status_of(address, tunnel, &on(&elsewhere.to_string())).is_err(), "{address}");
        }
        assert!(tunnel_status_of(at("0.0.0.0:7422"), at("127.0.0.1:7422"), &on("[::]:7422")).is_err(), "another family's wildcard");
        assert!(super::tunnel_status_of(own, None, &has).unwrap_err().contains("no loopback address"));
    }

    /// A gateway of an earlier start running with `gateway` as its setup's
    /// own settings.
    fn running_with_gateway(program: &Path, data: &Path, gateway: serde_json::Value) -> (std::process::Child, u32) {
        let setup = data.join(SETUP_FILE);
        std::fs::write(&setup, json!({ "gateway": gateway, "link": {} }).to_string()).unwrap();
        let started_from = ProgramId::read(program).unwrap();
        let running = gateway_command(program, &setup).spawn().unwrap();
        let pid = running.id();
        std::fs::write(data.join(PID_FILE), pid.to_string()).unwrap();
        write_program_record(data, pid, started_from, None).unwrap();
        (running, pid)
    }

    /// The gateway's part of the setup as written.
    fn written(data: &Path) -> serde_json::Value {
        let text = std::fs::read_to_string(data.join(SETUP_FILE)).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["gateway"].clone()
    }

    #[cfg(unix)]
    /// The setup names the gateway's own address as one it must have and
    /// the loopback listener beside one IP as one it takes where it can. A
    /// gateway running with them told apart (this hub's), or with both its
    /// own (a hub from before), is taken as it is, with no restart; on
    /// loopback or a wildcard there is no optional listener, even where the
    /// gateway's own settings named one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gateway_running_with_its_loopback_listener_optional_or_not_is_taken_as_it_is() {
        let root = scratch("adopt-optional");
        let program = listening_stand_in(&root);
        let ours = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let p = ours.local_addr().unwrap().port();
        let tailnet = format!("100.64.0.10:{p}");
        let loopback = format!("127.0.0.1:{p}");
        for (n, running_setup) in [json!({ "listen": [tailnet, loopback] }), json!({ "listen": [tailnet], "listen_optional": [loopback] })].into_iter().enumerate() {
            let data = root.join(format!("data-{n}"));
            std::fs::create_dir_all(&data).unwrap();
            let (mut running, pid) = running_with_gateway(&program, &data, running_setup);
            until("the earlier gateway did not come up", || is_ours(pid, &data.join(SETUP_FILE))).await;
            let kept = Kept::start(Keeping { program: program.clone(), data: data.clone(), listen: tailnet.clone(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }, empty_feed(&data)).unwrap();
            until("the running gateway was not adopted", || kept.view().adopted).await;
            let view = kept.view();
            assert_eq!((view.pid, view.starts), (Some(pid), 0), "the running gateway was started again");
            assert_eq!(written(&data), json!({ "listen": [tailnet], "listen_optional": [loopback] }));
            assert_eq!(setup_listen(&data), vec![tailnet.clone(), loopback.clone()]);
            let why = kept.tunnel_status().unwrap_err();
            assert!(why.contains("has not said") && why.contains(&loopback), "sent to a gateway that never said it listens: {why}");
            assert!(!data.join(TUNNEL_ADDRESS_FILE).exists(), "its own loopback port was taken for another program's");
            kept.stop().await;
            let _ = running.kill();
            let _ = running.wait();
        }
        drop(ours);
        // On loopback or a wildcard: none, whatever the settings said.
        let more = root.join("more.json");
        std::fs::write(&more, json!({ "listen_optional": ["127.0.0.1:1"], "workers": 1 }).to_string()).unwrap();
        for listen in [format!("127.0.0.1:{}", free_port()), format!("0.0.0.0:{}", free_port())] {
            let data = root.join(format!("data-{}", listen.replace([':', '.'], "-")));
            std::fs::create_dir_all(&data).unwrap();
            let kept = Kept::start(Keeping { program: program.clone(), data: data.clone(), listen: listen.clone(), more: Some(more.clone()), drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }, empty_feed(&data)).unwrap();
            let gateway = written(&data);
            assert_eq!(gateway["listen"], json!([listen]));
            assert!(gateway.get("listen_optional").is_none(), "{gateway}");
            assert_eq!(gateway["workers"], 1);
            kept.abandon();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A sandbox's model request through `forwarder`: the status it was
    /// answered with, or the error it ended with.
    async fn sandbox_asks(forwarder: &crate::gateway_tunnel::GatewayTunnelForwarder, req_id: &str, out: &tokio::sync::mpsc::Sender<pill_proto::wire::HubFrame>, rx: &mut tokio::sync::mpsc::Receiver<pill_proto::wire::HubFrame>) -> Result<u16, String> {
        use pill_proto::sandbox_tunnel::{b64_encode, GatewayHttpReq};
        use pill_proto::wire::{HubFrame, NodeFrame};
        let req = GatewayHttpReq { req_id: req_id.into(), method: "POST".into(), path_and_query: "/v1/messages".into(), headers: vec![("authorization".into(), "Bearer a-thread-token".into()), ("content-type".into(), "application/json".into())], body_b64: b64_encode(b"{}"), body_chunked: false };
        assert!(forwarder.handle(NodeFrame::GatewayHttpReq(req), out).await.is_none());
        let mut status = None;
        loop {
            match tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.expect("an answer in time").expect("the forwarder is there") {
                HubFrame::GatewayHttpHead(head) if head.req_id == req_id => status = Some(head.status),
                HubFrame::GatewayHttpEnd(end) if end.req_id == req_id => {
                    return match (status, end.error) {
                        (Some(status), None) => Ok(status),
                        (_, Some(why)) => Err(why),
                        (None, None) => Err("ended with no head".into()),
                    }
                }
                _ => {}
            }
        }
    }

    #[cfg(unix)]
    /// Another program takes the gateway's loopback port between the hub
    /// choosing it and the gateway binding it (or before a gateway started
    /// again binds it): the gateway, a real one linked to the hub, serves on
    /// its own address all the same, says it could not have the port, and
    /// sandboxes' requests are refused with why, the other program sent
    /// nothing. A gateway started again once the port is free has it, and
    /// the same forwarder sends to it again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_gateway_that_loses_its_loopback_listener_serves_on_and_sandboxes_are_sent_nothing_there_until_one_has_it() {
        use pill_gateway::link::{GatewayLink, LinkSettings};
        use std::io::{Read, Write};

        let root = scratch("aux-lost");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = free_port();
        let tailnet = format!("100.64.0.10:{p}");
        let kept = Kept::start(Keeping { program: program.clone(), data: data.clone(), listen: tailnet.clone(), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }, empty_feed(&data)).unwrap();
        let aux = at(&format!("127.0.0.1:{p}"));
        assert_eq!(written(&data)["listen_optional"], json!([aux.to_string()]));
        let unsaid = kept.tunnel_status().unwrap_err();
        assert!(unsaid.contains("has not said"), "{unsaid}");
        // An update on probation, once the keeper's own gateway runs: it
        // starts none again for the loopback listener all the while
        // (`lost_loopback`), whatever the one here says and however long
        // this takes. Not before, or the keeper would watch the one it
        // starts as the update's.
        until("no gateway was started", || kept.view().pid.is_some_and(|pid| is_ours(pid, &data.join(SETUP_FILE)))).await;
        let pending = data.join(PENDING_FILE);
        std::fs::create_dir_all(pending.parent().unwrap()).unwrap();
        std::fs::write(&pending, "{}").unwrap();

        // What sandboxes' links read, as the hub sets it from the keeper.
        let live = Arc::new(RwLock::new(Err::<String, String>("not told yet".into())));
        let into = live.clone();
        kept.on_tunnel_status(move |status| *into.write().unwrap() = status.and_then(|base| crate::gateway_tunnel::GatewayTunnelForwarder::validate_base(&base).map(|_| base)));
        assert_eq!(*live.read().unwrap(), Err(unsaid), "told at once");
        let forwarder = crate::gateway_tunnel::GatewayTunnelForwarder::from_live(live.clone());
        let (out, mut rx) = tokio::sync::mpsc::channel(16);
        // Another program takes the port, counting every connection to it
        // that sends it anything: a request sent there has bytes, while
        // another test process's look for a free port (`free_port` in
        // `tests/common`, run side by side under nextest) connects and
        // goes, sending none. Each connection is read without blocking,
        // and all are let go of when the program stops.
        // `listening` bound it a moment ago to see it free, and let it go.
        let squatter = bind_once_let_go(aux);
        squatter.set_nonblocking(true).unwrap();
        let (squatted, squatting) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(true)));
        let squat = {
            let (squatted, squatting) = (squatted.clone(), squatting.clone());
            std::thread::spawn(move || {
                let mut open: Vec<std::net::TcpStream> = Vec::new();
                // Keeps the connections that have neither sent a byte nor
                // ended; counts those that sent one.
                let read_all = |open: &mut Vec<std::net::TcpStream>| {
                    open.retain_mut(|stream| match stream.read(&mut [0; 1]) {
                        Ok(0) => false,
                        Ok(_) => {
                            squatted.fetch_add(1, Ordering::SeqCst);
                            false
                        }
                        Err(err) => matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted),
                    })
                };
                while squatting.load(Ordering::SeqCst) {
                    while let Ok((stream, _)) = squatter.accept() {
                        if stream.set_nonblocking(true).is_ok() {
                            open.push(stream);
                        }
                    }
                    read_all(&mut open);
                    std::thread::sleep(Duration::from_millis(5));
                }
                read_all(&mut open);
            })
        };

        let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
        let config = pill_gateway::Config { listen: vec![at("127.0.0.1:0")], listen_optional: vec![aux], workers: 1, ..pill_gateway::Config::default() };
        let start = |settings: LinkSettings, config: pill_gateway::Config| tokio::task::spawn_blocking(move || pill_gateway::Gateway::start_linked(config, GatewayLink::connect(settings)?));
        let first = start(settings.clone(), config.clone()).await.unwrap().expect("a gateway that cannot have its optional listener starts");
        let own = first.addrs()[0];
        assert_eq!(first.addrs(), &[own], "it listens on its own address alone");
        assert_eq!(first.failed_optional().iter().map(|f| f.addr).collect::<Vec<_>>(), vec![aux]);
        // What the links read is told just after the keeper has it.
        until("the hub never heard the gateway could not have its loopback listener", || live.read().unwrap().as_ref().is_err_and(|why| why.contains("could not listen"))).await;
        let why = kept.tunnel_status().unwrap_err();
        assert!(why.contains(&aux.to_string()), "{why}");
        let view = kept.view();
        assert_eq!(view.failed_optional.iter().map(|f| f.addr).collect::<Vec<_>>(), vec![aux]);
        assert_eq!(view.tunnel_error.as_deref(), Some(why.as_str()));
        assert_eq!(*live.read().unwrap(), Err(why.clone()));
        // It serves on its own address all the same.
        let mut stream = std::net::TcpStream::connect(own).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        stream.write_all(b"POST /v1/messages HTTP/1.1\r\nhost: x\r\nauthorization: Bearer no-such-token\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        assert!(answer.starts_with("HTTP/1.1 "), "{answer:?}");
        // A sandbox's request is refused with why, and the other program is
        // sent nothing.
        let refused = sandbox_asks(&forwarder, "r1", &out, &mut rx).await.unwrap_err();
        assert!(refused.contains("no model access") && refused.contains(&aux.to_string()), "{refused}");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(squatted.load(Ordering::SeqCst), 0, "the program on the gateway's loopback port was sent a request");

        // The port is free again, and the gateway is started again: it has
        // it, says so, and the same forwarder sends to it.
        tokio::task::spawn_blocking(move || first.stop()).await.unwrap();
        squatting.store(false, Ordering::SeqCst);
        squat.join().unwrap();
        until_let_go(aux).await;
        let second = start(settings, config).await.unwrap().expect("the gateway starts again");
        assert!(second.failed_optional().is_empty(), "{:?}", second.failed_optional());
        assert!(second.addrs().contains(&aux));
        until("the hub never heard the gateway has its loopback listener again", || live.read().unwrap().is_ok()).await;
        assert_eq!(kept.tunnel_status(), Ok(format!("http://{aux}")));
        assert!(kept.view().failed_optional.is_empty() && kept.view().tunnel_error.is_none());
        let status = sandbox_asks(&forwarder, "r2", &out, &mut rx).await.expect("the request reached the gateway");
        assert!(status >= 200, "{status}");
        assert_eq!(squatted.load(Ordering::SeqCst), 0);

        tokio::task::spawn_blocking(move || second.stop()).await.unwrap();
        kept.abandon();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// The gateway that said it has the loopback listener goes (exits, or
    /// its link ends): sandboxes are sent nothing there from that moment,
    /// before any gateway is back, since another program may take the port
    /// it let go of. A gateway back on the link that says it has the
    /// listener is sent requests again. Observers may read the keeper as
    /// they are told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sandboxes_are_sent_nothing_from_the_moment_the_gateway_that_had_the_loopback_listener_goes() {
        use pill_gateway::link::{GatewayLink, LinkSettings};

        let root = scratch("aux-gone");
        let program = listening_stand_in(&root);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let p = free_port();
        let kept = Kept::start(Keeping { program: program.clone(), data: data.clone(), listen: format!("100.64.0.10:{p}"), more: None, drain_most: Duration::from_secs(1), probation_most: Duration::from_secs(20), port_retry: ONE_LOOK }, empty_feed(&data)).unwrap();
        let aux = at(&format!("127.0.0.1:{p}"));
        // An observer that reads the keeper back as it is told: what it was
        // told, and what the keeper said when asked then.
        type Seen = Vec<(Result<String, String>, Result<String, String>)>;
        let seen: Arc<Mutex<Seen>> = Arc::default();
        {
            let (seen, kept_too) = (seen.clone(), Arc::downgrade(&kept));
            kept.on_tunnel_status(move |status| {
                let read_back = kept_too.upgrade().map(|kept| (kept.tunnel_status(), kept.view().tunnel_error));
                if let Some((now, _)) = read_back {
                    seen.lock().unwrap().push((status, now));
                }
            });
        }
        assert_eq!(seen.lock().unwrap().len(), 1, "told at once");

        let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
        let config = pill_gateway::Config { listen: vec![at("127.0.0.1:0")], listen_optional: vec![aux], workers: 1, ..pill_gateway::Config::default() };
        let start = |settings: LinkSettings, config: pill_gateway::Config| tokio::task::spawn_blocking(move || pill_gateway::Gateway::start_linked(config, GatewayLink::connect(settings)?));
        // `listening` bound it a moment ago to see it free, and let it go.
        until_let_go(aux).await;
        let first = start(settings.clone(), config.clone()).await.unwrap().expect("the gateway starts");
        assert!(first.failed_optional().is_empty() && first.addrs().contains(&aux));
        // Each wait is for what the observer was told: that comes just
        // after the keeper has it.
        let told = |ok: bool| seen.lock().unwrap().last().is_some_and(|(told, _)| told.is_ok() == ok);
        until("the hub never heard the gateway has its loopback listener", || told(true) && kept.link.listeners().is_some_and(|bound| bound.addrs.contains(&aux))).await;
        assert_eq!(kept.tunnel_status(), Ok(format!("http://{aux}")));

        // It goes: from then on, sandboxes are sent nothing, though nothing
        // has taken the port and no gateway is back yet.
        tokio::task::spawn_blocking(move || first.stop()).await.unwrap();
        until("the hub never took the gone gateway to listen nowhere", || told(false)).await;
        let why = kept.tunnel_status().unwrap_err();
        assert!(why.contains(&aux.to_string()), "{why}");
        assert_eq!(kept.link.listeners(), Some(BoundListeners::default()));
        assert_eq!(kept.view().tunnel_error.as_deref(), Some(why.as_str()));

        // A gateway is back and has it: requests go there again.
        until_let_go(aux).await;
        let second = start(settings, config).await.unwrap().expect("the gateway starts again");
        until("the hub never heard the gateway is back with its loopback listener", || told(true)).await;
        assert_eq!(kept.tunnel_status(), Ok(format!("http://{aux}")));

        // Every observer call could read the keeper, and read what it was told.
        let seen = seen.lock().unwrap().clone();
        assert!(seen.len() >= 3, "{seen:?}");
        for (told, read) in &seen {
            assert_eq!(told, read, "{seen:?}");
        }
        assert!(seen.iter().any(|(told, _)| told.is_err()), "{seen:?}");
        assert_eq!(seen.last().unwrap().0, Ok(format!("http://{aux}")));

        tokio::task::spawn_blocking(move || second.stop()).await.unwrap();
        kept.abandon();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    /// On loopback alone and on a wildcard, where the gateway has no second
    /// listener: sandboxes are sent nothing before a real gateway, linked
    /// to the hub, says it listens, are sent to it while it does, and
    /// nothing from the moment it goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sandboxes_are_sent_to_a_gateways_own_address_only_while_it_says_it_listens_there() {
        use pill_gateway::link::{GatewayLink, LinkSettings};

        let root = scratch("own-gone");
        let program = listening_stand_in(&root);
        for ip in ["127.0.0.1", "0.0.0.0"] {
            let data = root.join(ip);
            std::fs::create_dir_all(&data).unwrap();
            let p = free_port();
            let (address, tunnel) = (at(&format!("{ip}:{p}")), at(&format!("127.0.0.1:{p}")));
            let kept = Kept::start(keeping_on(&program, &data, &address.to_string()), empty_feed(&data)).unwrap();
            assert_eq!(kept.tunnel_address(), Some(tunnel));
            let live = Arc::new(RwLock::new(Ok::<String, String>("http://127.0.0.1:1".into())));
            let into = live.clone();
            // Each time it closes after it was open: whether the gateway's
            // port is still its own at that moment.
            let closed: Arc<Mutex<Vec<bool>>> = Arc::default();
            let still_its_own = closed.clone();
            kept.on_tunnel_status(move |status| {
                let was = std::mem::replace(&mut *into.write().unwrap(), status.clone());
                if was == Ok(format!("http://{tunnel}")) && status.is_err() {
                    still_its_own.lock().unwrap().push(std::net::TcpListener::bind(tunnel).is_err());
                }
            });
            let forwarder = crate::gateway_tunnel::GatewayTunnelForwarder::from_live(live.clone());
            let (out, mut rx) = tokio::sync::mpsc::channel(16);
            // Another program has the port before any gateway does. A
            // connection that sends it something is a request; another
            // test process's look for a free port sends nothing.
            let sent_anything = |squatter: &std::net::TcpListener| {
                use std::io::Read;
                std::iter::from_fn(|| squatter.accept().ok()).any(|(mut stream, _)| {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
                    stream.read(&mut [0; 1]).is_ok_and(|n| n > 0)
                })
            };
            let squatter = bind_once_let_go(tunnel);
            squatter.set_nonblocking(true).unwrap();
            let refused = sandbox_asks(&forwarder, "before", &out, &mut rx).await.unwrap_err();
            assert!(refused.contains("no model access") && refused.contains(&tunnel.to_string()), "{ip}: {refused}");
            assert!(!sent_anything(&squatter), "{ip}: the program on the gateway's port was sent a request before the gateway was up");
            drop(squatter);
            until_let_go(tunnel).await;

            let settings = LinkSettings { path: data.join(LINK_SOCKET), ask_ms: 2_000, ping_ms: 200, silent_ms: 1_000, start_ms: 5_000, ..LinkSettings::default() };
            let config = pill_gateway::Config { listen: vec![address], listen_optional: beside(address), workers: 1, ..pill_gateway::Config::default() };
            let gateway = tokio::task::spawn_blocking(move || pill_gateway::Gateway::start_linked(config, GatewayLink::connect(settings)?)).await.unwrap().expect("the gateway starts");
            // What the forwarder reads is told just after the keeper has it.
            until("the hub never heard the gateway listens", || live.read().unwrap().is_ok()).await;
            assert_eq!(kept.tunnel_status(), Ok(format!("http://{tunnel}")));
            sandbox_asks(&forwarder, "up", &out, &mut rx).await.expect("the request reached the gateway");

            // It goes, and another program has its port.
            tokio::task::spawn_blocking(move || gateway.stop()).await.unwrap();
            // The observer looks at the port last of all, once what the
            // forwarder reads says why not.
            until("the hub never took the gone gateway to listen nowhere", || !closed.lock().unwrap().is_empty()).await;
            assert!(kept.tunnel_status().is_err() && live.read().unwrap().is_err(), "{ip}: closed, and still sent to");
            assert_eq!(*closed.lock().unwrap(), [true], "{ip}: its port was free for another program before the tunnel closed");
            until_let_go(tunnel).await;
            let squatter = bind_once_let_go(tunnel);
            squatter.set_nonblocking(true).unwrap();
            let refused = sandbox_asks(&forwarder, "after", &out, &mut rx).await.unwrap_err();
            assert!(refused.contains("no model access"), "{ip}: {refused}");
            assert!(!sent_anything(&squatter), "{ip}: the program on the gone gateway's port was sent a request");
            kept.abandon();
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// On Windows a process is taken for the gateway only by its program's
    /// name (this test's own never is), the program a process runs is the
    /// one Windows says, and the gateway is given its setup's path as it
    /// is, in a process group of its own.
    #[cfg(windows)]
    #[test]
    fn on_windows_the_gateway_is_known_by_its_image_and_started_on_its_own() {
        let me = std::process::id();
        assert!(!is_ours(me, Path::new("gateway.json")), "this test is not the gateway");
        let exe = std::env::current_exe().unwrap();
        let id = ProgramId::of(&exe).unwrap();
        assert!(id.same_file(&ProgramId::of(&exe).unwrap()));
        assert_eq!(runs_as_the_system_says(me, &exe, &id), Runs::Current);
        let setup = Path::new(r"C:\Users\someone\AppData\Local\Pill\hub\gateway.json");
        let command = gateway_command(Path::new("pill-gateway.exe"), setup);
        assert_eq!(command.get_args().collect::<Vec<_>>(), [setup.as_os_str()], "verbatim");
        assert!(matches!(tell(me, setup, KILL), Ok(false)), "never this process");
    }
}
