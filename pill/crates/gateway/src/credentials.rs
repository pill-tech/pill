//! Keeping each account's credential: one renewal at a time, and never an
//! older one in a newer one's place.
//!
//! Some providers hand out a new sign-in token with every renewal and stop
//! honouring the old one. Two renewals at once then leave the account with
//! a token that no longer works, and a renewal that comes back late can
//! write over a newer one. So the [`Keeper`] lets one renewal run for an
//! account at a time, makes everyone else wait for its result and use it,
//! and takes a credential only if its version is higher than the one held.
//!
//! Where the credential comes from is the trait [`Credentials`]. A key
//! account's is its key, read from the hub's secrets ([`Keys`]). A
//! signed-in account's needs its provider's plugin, and none ships: the
//! plugin's part is to implement the same trait.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pill_proto::{AccountKind, Millis};

use crate::hub::{AccountView, Credential, CredentialError, Credentials, Fut, Secrets};

/// A failed renewal is not tried again for this long.
const FAILED_FOR_MS: Millis = 5_000;
/// A credential that could not be had is not asked for again for this long.
const NONE_FOR_MS: Millis = 1_000;

/// Which account a credential is held for: an account removed and added
/// again under its name, now naming another credential, or now reached at
/// another address, is not the one it was had for. A credential is given
/// for an address, and is never sent to another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Whose {
    created_rev: pill_proto::Revision,
    kind: Option<AccountKind>,
    credential: String,
    address: String,
}

impl Whose {
    pub(crate) fn of(account: &AccountView) -> Whose {
        Whose {
            created_rev: account.created_rev,
            kind: Some(account.kind),
            credential: account.credential.trim().to_owned(),
            address: account.address.trim().to_owned(),
        }
    }

    /// Whether `account` is the one this was made of.
    pub(crate) fn is(&self, account: &AccountView) -> bool {
        self.created_rev == account.created_rev
            && self.kind == Some(account.kind)
            && self.credential == account.credential.trim()
            && self.address == account.address.trim()
    }

    /// Whether `accounts` still has, under `name`, the one this was made of.
    pub(crate) fn is_in(&self, name: &str, accounts: &[AccountView]) -> bool {
        accounts.iter().any(|account| account.name == name && self.is(account))
    }
}

#[derive(Default)]
struct Slot {
    whose: Whose,
    held: Mutex<Held>,
    /// Held by the one renewal that is running.
    turn: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Held {
    credential: Option<Credential>,
    /// The last renewal that failed: the version it tried to replace, the
    /// error, and when.
    failed: Option<(u64, CredentialError, Millis)>,
    /// The last time there was none to be had at all: the error, and when.
    none: Option<(CredentialError, Millis)>,
}

/// Holds every account's credential for the gateway.
pub struct Keeper {
    source: Arc<dyn Credentials>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// A credential that lapses within this long is renewed before use.
    lead_ms: Millis,
}

impl Keeper {
    pub fn new(source: Arc<dyn Credentials>) -> Self {
        Self {
            source,
            slots: Mutex::new(HashMap::new()),
            lead_ms: 60_000,
        }
    }

    /// The account's slot. One made for an account of that name that is
    /// gone, that named another credential, or that was reached at another
    /// address, is let go and a new one made: what it held is never put on
    /// this account's requests.
    fn slot(&self, account: &AccountView) -> Arc<Slot> {
        let mut slots = self.slots.lock().unwrap();
        match slots.get(&account.name) {
            Some(slot) if slot.whose.is(account) => slot.clone(),
            _ => {
                let slot = Arc::new(Slot { whose: Whose::of(account), ..Slot::default() });
                slots.insert(account.name.clone(), slot.clone());
                slot
            }
        }
    }

    /// How long before a credential lapses it is renewed: the gateway's own
    /// lead, or the account's provider's where that is longer.
    pub fn lead_for(&self, account: &AccountView) -> Millis {
        account.renew_lead_ms.map_or(self.lead_ms, |lead| lead.max(self.lead_ms))
    }

    /// Asks the hub for the account's credential as it is now, and holds it
    /// if it is newer than the one held: what the hub learned since (a
    /// Cloud Code project found) reaches the requests without a renewal.
    pub async fn fetch_again(&self, account: &AccountView) -> Result<Credential, CredentialError> {
        let fresh = self.source.current(account).await?;
        Ok(keep(&self.slot(account), fresh))
    }

    /// Lets go of what is held for one account: its next request asks the
    /// hub again.
    pub fn forget(&self, account: &str) {
        self.slots.lock().unwrap().remove(account);
    }

    /// Lets go of what is held for every account not in `accounts` as it
    /// was held for: an account that is gone, or has moved to another
    /// address, takes its credential with it.
    pub fn keep_only(&self, accounts: &[AccountView]) {
        self.slots.lock().unwrap().retain(|name, slot| slot.whose.is_in(name, accounts));
    }

    /// The credential to put on a request now.
    pub async fn get(
        &self,
        account: &AccountView,
        now: Millis,
    ) -> Result<Credential, CredentialError> {
        let slot = self.slot(account);
        let held = {
            let mut held = slot.held.lock().unwrap();
            // A sign-in that failed for good is held against the account by
            // the hub, which stops offering it. Asked for again a while
            // after, the account has been signed in again as far as the hub
            // knows: what is held here is let go, and asked for anew.
            if matches!(&held.failed, Some((_, CredentialError::SignIn(_), at)) if now - at >= FAILED_FOR_MS)
            {
                held.failed = None;
                held.credential = None;
            }
            held.credential.clone()
        };
        let credential = match held {
            Some(credential) => credential,
            None => self.first(account, &slot, now).await?,
        };
        match credential.expires_at {
            // About to lapse: renewed first. A renewal that cannot be had
            // now leaves the one held in use while it still works.
            Some(at) if at - now <= self.lead_for(account) => match self.renew(account, &credential, now).await {
                Err(CredentialError::Later(_)) if at > now => Ok(credential),
                renewed => renewed,
            },
            _ => Ok(credential),
        }
    }

    /// The account's credential, the first time it is used. Asked for once:
    /// whoever else needs it meanwhile waits for that answer and takes it,
    /// or its failure, and does not ask again behind it.
    async fn first(
        &self,
        account: &AccountView,
        slot: &Slot,
        now: Millis,
    ) -> Result<Credential, CredentialError> {
        let _turn = slot.turn.lock().await;
        {
            let held = slot.held.lock().unwrap();
            if let Some(credential) = &held.credential {
                return Ok(credential.clone());
            }
            if let Some((error, at)) = &held.none {
                if now - at < NONE_FOR_MS {
                    return Err(error.clone());
                }
            }
        }
        match self.source.current(account).await {
            Ok(fresh) => {
                slot.held.lock().unwrap().none = None;
                Ok(keep(slot, fresh))
            }
            Err(error) => {
                slot.held.lock().unwrap().none = Some((error.clone(), now));
                Err(error)
            }
        }
    }

    /// `seen` was refused, or is about to lapse: a newer one in its place.
    /// One renewal runs for an account at a time. Whoever else asks waits
    /// for it and takes its result.
    pub async fn renew(
        &self,
        account: &AccountView,
        seen: &Credential,
        now: Millis,
    ) -> Result<Credential, CredentialError> {
        let slot = self.slot(account);
        let _turn = slot.turn.lock().await;
        {
            let held = slot.held.lock().unwrap();
            // Someone renewed it while this one waited its turn.
            if let Some(newer) = held
                .credential
                .as_ref()
                .filter(|c| c.version > seen.version)
            {
                return Ok(newer.clone());
            }
            // Or tried and failed a moment ago: do not ask again at once.
            if let Some((version, error, at)) = &held.failed {
                let lasting = matches!(error, CredentialError::SignIn(_));
                if *version == seen.version && (lasting || now - at < FAILED_FOR_MS) {
                    return Err(error.clone());
                }
            }
        }
        match self.source.refresh(account, seen).await {
            Ok(fresh) => {
                slot.held.lock().unwrap().failed = None;
                Ok(keep(&slot, fresh))
            }
            Err(error) => {
                slot.held.lock().unwrap().failed = Some((seen.version, error.clone(), now));
                Err(error)
            }
        }
    }

    /// Takes a credential that came some other way, such as a person
    /// signing the account in again. Kept only if it is newer.
    pub fn install(&self, account: &AccountView, credential: Credential) -> Credential {
        keep(&self.slot(account), credential)
    }

    /// The credential held for an account, if any.
    pub fn held(&self, account: &str) -> Option<Credential> {
        let slot = self.slots.lock().unwrap().get(account).cloned()?;
        let held = slot.held.lock().unwrap().credential.clone();
        held
    }

    /// How many accounts something is held for.
    pub fn holding(&self) -> usize {
        self.slots.lock().unwrap().len()
    }
}

/// Keeps `fresh` unless a newer one is already held, and gives back the one
/// that is held after that.
fn keep(slot: &Slot, fresh: Credential) -> Credential {
    let mut held = slot.held.lock().unwrap();
    match &held.credential {
        Some(current) if current.version >= fresh.version => current.clone(),
        _ => {
            held.credential = Some(fresh.clone());
            held.failed = None;
            fresh
        }
    }
}

/// Credentials for key accounts, read from the hub's secrets, with a
/// plugin's source behind it for accounts that are signed in.
pub struct Keys {
    secrets: Arc<dyn Secrets>,
    signed_in: Option<Arc<dyn Credentials>>,
}

impl Keys {
    pub fn new(secrets: Arc<dyn Secrets>) -> Self {
        Self {
            secrets,
            signed_in: None,
        }
    }

    /// Where the credentials of signed-in accounts come from.
    pub fn with_signed_in(mut self, source: Arc<dyn Credentials>) -> Self {
        self.signed_in = Some(source);
        self
    }

    fn key(&self, account: &AccountView, version: u64) -> Result<Credential, CredentialError> {
        match self.secrets.get(&account.credential) {
            Some(secret) => Ok(Credential {
                secret,
                version,
                expires_at: None,
                account_id: None,
                project: None,
            }),
            None => Err(CredentialError::SignIn(format!(
                "account `{}` has no key stored",
                account.name
            ))),
        }
    }
}

const NO_PLUGIN: &str = "its sign-in needs a provider plugin, and none is installed";

impl Credentials for Keys {
    fn current<'a>(
        &'a self,
        account: &'a AccountView,
    ) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async move {
            match (account.kind, &self.signed_in) {
                (AccountKind::Key, _) => self.key(account, 0),
                (AccountKind::SignIn, Some(source)) => source.current(account).await,
                (AccountKind::SignIn, None) => Err(CredentialError::SignIn(NO_PLUGIN.into())),
            }
        })
    }

    fn refresh<'a>(
        &'a self,
        account: &'a AccountView,
        stale: &'a Credential,
    ) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async move {
            match (account.kind, &self.signed_in) {
                // A key is renewed only by someone storing a new one.
                (AccountKind::Key, _) => {
                    let stored = self.key(account, stale.version + 1)?;
                    if stored.secret == stale.secret {
                        Err(CredentialError::SignIn("its key was refused".into()))
                    } else {
                        Ok(stored)
                    }
                }
                (AccountKind::SignIn, Some(source)) => source.refresh(account, stale).await,
                (AccountKind::SignIn, None) => Err(CredentialError::SignIn(NO_PLUGIN.into())),
            }
        })
    }
}
