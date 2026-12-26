//! The hub's side of a `secrets.pill.link` form (VC-1): a line that opens
//! with [`ClientFrame::SecretIntake`] in place of a hello, through the
//! relay's end-to-end tunnel or straight to the hub. It is told the form's
//! spec (`get_spec`) or hands the secret typed in (`submit`), and is never
//! a device's: no rows, feed, command or pairing.
//!
//! What holds it to that (the spec addendum's Layer 3):
//! - the token: 256 bits, kept as its SHA-256 digest alone, good 15
//!   minutes by default and 60 at most, spent once, in one write, on a
//!   submit that is kept (`keys.db`'s `secret_intake_token`); one that
//!   takes the Vault password (VP-1), also on its third wrong one;
//! - the feed (`pill_sync`): at most 8 such lines at once, one `get_spec`
//!   and one `submit` each, closed at once on a refusal;
//! - here: at most 10 unknown, lapsed or spent tokens a minute, from
//!   anywhere, before every try is refused until the minute passes, so a
//!   token is never guessed by trying.
//!
//! A value goes from the frame to the key store in buffers wiped when
//! dropped; it is never logged, written to the record, or told back.
//!
//! [`ClientFrame::SecretIntake`]: pill_proto::client::ClientFrame::SecretIntake

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_proto::vault::{SecretIntake, SecretIntakeKept, SecretIntakeMode, SecretIntakeReply, SecretIntakeSpec, INTAKE_TOKEN_PREFIX, SECRET_INTAKE_PICTURE_MOST, VAULT_UNLOCK_TRIES_MOST};
use pill_proto::{Actor, Command, Envelope, Member, MemberRole, Workspace, WORKSPACE_KEY};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::keys::vault_lock::Proof;
use crate::vault::Ticket;
use crate::vault_unlock::NotOpened;
use crate::way_in::WayIn;

/// The most unknown, lapsed or spent tokens taken a minute from one peer
/// (a screen's address; every relay stream is one peer, "relay").
pub const FAILED_MOST: usize = 10;
/// And from everyone together: a safety cap over every peer.
pub const FAILED_MOST_ALL: usize = 100;
/// The window both are counted in.
pub const FAILED_WINDOW: Duration = Duration::from_secs(60);

/// What a refused token is told: the same whether it was never made, has
/// lapsed or was spent, so a try learns nothing of which.
pub const EXPIRED: &str = "this link has expired or was used: ask for a new one";
/// The owner keeps unlocking to the app: said to a link made before too.
pub(crate) const IN_THE_APP_ALONE: &str = "the owner unlocks the vault in the app's Inbox alone: no unlock link is made or taken";
/// What every try is told while too many failed.
pub const TOO_MANY: &str = "too many tries with links that are no longer good: wait a minute and try again";

/// Failed tries, by peer and in all, each a list of when.
#[derive(Default)]
struct Failed {
    by_peer: HashMap<String, VecDeque<Instant>>,
    all: VecDeque<Instant>,
}

impl Failed {
    fn forget(list: &mut VecDeque<Instant>, now: Instant) {
        while list.front().is_some_and(|at| now.saturating_duration_since(*at) >= FAILED_WINDOW) {
            list.pop_front();
        }
    }
}

/// The intake: the way in, to keep and answer with, and the failed tries
/// counted over the last minute.
pub struct Intake {
    way: Arc<WayIn>,
    failed: Mutex<Failed>,
}

impl Intake {
    pub fn new(way: Arc<WayIn>) -> Intake {
        Intake { way, failed: Mutex::new(Failed::default()) }
    }

    fn failed(&self) -> std::sync::MutexGuard<'_, Failed> {
        self.failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether `peer`'s tries are refused now (its own ten, or everyone's
    /// hundred), the old ones forgotten first.
    fn shut(&self, peer: &str, now: Instant) -> bool {
        let mut failed = self.failed();
        Failed::forget(&mut failed.all, now);
        failed.by_peer.retain(|_, list| {
            Failed::forget(list, now);
            !list.is_empty()
        });
        failed.all.len() >= FAILED_MOST_ALL || failed.by_peer.get(peer).is_some_and(|list| list.len() >= FAILED_MOST)
    }

    fn count_failed(&self, peer: &str, now: Instant) {
        let mut failed = self.failed();
        failed.all.push_back(now);
        while failed.all.len() > FAILED_MOST_ALL {
            failed.all.pop_front();
        }
        let list = failed.by_peer.entry(peer.to_owned()).or_default();
        list.push_back(now);
        while list.len() > FAILED_MOST {
            list.pop_front();
        }
    }

    /// A form's frame, answered. Its token is looked up by digest alone.
    /// `peer` is the screen's address, none for a stream through the relay.
    pub async fn answer(&self, frame: SecretIntake, peer: Option<String>) -> SecretIntakeReply {
        // What was typed is wiped whichever way this ends, a link refused
        // before anything of it is read too.
        let mut typed = pill_proto::vault::WipedIntake(frame);
        let frame = &mut typed.0;
        let now = Instant::now();
        let peer = peer.unwrap_or_else(|| "relay".to_owned());
        if self.shut(&peer, now) {
            return SecretIntakeReply::refused(TOO_MANY);
        }
        // A link made by another hub is refused before its token is
        // looked up (or counted against this one's tries).
        if let Some(key) = frame.hub_key().map(str::trim).filter(|key| !key.is_empty()) {
            let places = &self.way.places;
            if key != places.hub_key() && places.relay_key().as_deref() != Some(key) {
                return SecretIntakeReply::refused("this link is for another hub");
            }
        }
        let token = frame.token().trim();
        let shaped = token.strip_prefix(INTAKE_TOKEN_PREFIX).is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()));
        let digest = crate::keys::digest(token);
        let at = self.way.clock.now();
        let kept = if shaped { self.way.keys.intake_spec(&digest, at) } else { None };
        let Some((spec, expires_at)) = kept else {
            self.count_failed(&peer, now);
            return SecretIntakeReply::refused(EXPIRED);
        };
        let Ok(ticket) = serde_json::from_str::<Ticket>(&spec) else {
            return SecretIntakeReply::refused(EXPIRED);
        };
        match frame {
            // Told to unlock in the app alone since it was sent, a link says
            // nothing of the ask it was for.
            SecretIntake::GetSpec { .. } if ticket.mode == SecretIntakeMode::VaultUnlock && self.way.channels_may_unlock().await.is_err() => SecretIntakeReply::refused(IN_THE_APP_ALONE),
            SecretIntake::GetSpec { .. } => SecretIntakeReply { ok: true, spec: Some(self.spec(&ticket, &digest, expires_at).await), kept: None, error: None },
            SecretIntake::Submit { payload, deny, use_recovery_key, .. } if ticket.mode != SecretIntakeMode::Intake => {
                let raw = Zeroizing::new(payload.as_str().unwrap_or_default().to_owned());
                wipe(payload);
                let done = match ticket.mode {
                    SecretIntakeMode::VaultPasswordSetup => self.set_up(&digest, raw).await,
                    _ => self.unlock(&ticket, &digest, *deny, *use_recovery_key, raw).await,
                };
                match done {
                    Ok(kept) => SecretIntakeReply { ok: true, spec: None, kept: Some(kept), error: None },
                    // A wrong password leaves the link good for its other
                    // tries: the form is told how many are left. Told to
                    // unlock in the app alone, it says nothing of its ask
                    // here either, as `GetSpec` does not.
                    Err(why) => {
                        let good = ticket.mode == SecretIntakeMode::VaultUnlock && self.way.keys.intake_spec(&digest, self.way.clock.now()).is_some() && self.way.channels_may_unlock().await.is_ok();
                        let left = if good { Some(self.spec(&ticket, &digest, expires_at).await) } else { None };
                        SecretIntakeReply { ok: false, spec: left, kept: None, error: Some(why) }
                    }
                }
            }
            SecretIntake::Submit { label, payload, .. } => {
                let raw = Zeroizing::new(match &*payload {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                });
                wipe(payload);
                match self.submit(&ticket, &digest, label.take(), raw).await {
                    Ok(kept) => SecretIntakeReply { ok: true, spec: None, kept: Some(kept), error: None },
                    Err(why) => SecretIntakeReply::refused(why),
                }
            }
        }
    }

    /// What a form is shown: what is asked for, and the assistant it goes
    /// to by the name and picture the workspace gives it. A picture not
    /// kept here, or too large for one message of the line, is left out.
    async fn spec(&self, ticket: &Ticket, digest: &str, expires_at: pill_proto::Millis) -> SecretIntakeSpec {
        let workspace = self.way.record.read_fast(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.ok().flatten();
        let assistant_name = workspace.as_ref().map(Workspace::effective_assistant_name).filter(|name| !name.trim().is_empty());
        let assistant_picture = workspace
            .as_ref()
            .and_then(|ws| ws.assistant_picture.as_deref())
            .and_then(|at| self.way.pictures.get(at))
            .filter(|picture| picture.bytes.len() <= SECRET_INTAKE_PICTURE_MOST)
            .map(|picture| format!("data:{};base64,{}", picture.media_type, crate::pictures::base64_encode(&picture.bytes)));
        SecretIntakeSpec {
            title: ticket.title.clone(),
            what: ticket.what.clone(),
            requester: ticket.requester.clone(),
            name: ticket.name.clone(),
            secret_kind: ticket.kind,
            label: ticket.label.clone(),
            fields: ticket.fields.clone(),
            scope: ticket.scope,
            expires_at,
            mode: ticket.mode,
            action: ticket.action,
            target: ticket.target.clone(),
            amount: ticket.amount,
            currency: ticket.currency.clone(),
            card_label: ticket.card_label.clone(),
            attempts_remaining: (ticket.mode == SecretIntakeMode::VaultUnlock).then(|| VAULT_UNLOCK_TRIES_MOST.saturating_sub(self.way.keys.intake_tries(digest))),
            assistant_name,
            assistant_picture,
        }
    }

    /// The Vault password typed for one ask (VP-1): the ask answered yes and
    /// its item unlocked for its thread, once; or, with `deny`, answered no.
    /// The link is spent on either, and on the last of
    /// [`VAULT_UNLOCK_TRIES_MOST`] wrong passwords; each try is counted
    /// before its password is checked, so tries sent at once get no more.
    async fn unlock(&self, ticket: &Ticket, digest: &str, deny: bool, recovery: bool, raw: Zeroizing<String>) -> Result<SecretIntakeKept, String> {
        let (Some(ask), Some(part)) = (&ticket.ask, &ticket.part) else { return Err(EXPIRED.into()) };
        let way = &self.way;
        way.channels_may_unlock().await.map_err(|rejected| said(&rejected))?;
        // One answer to an ask at a time, wherever it is typed: held from
        // reading what is asked to the answer given.
        let _turn = way.keys.unlocks.turn(ask).await;
        // An ask answered, withdrawn or rewritten since is told so before
        // any password is tried.
        let target = way.vault_unlock_target(ask, part, None, deny).await.map_err(|rejected| said(&rejected))?;
        if ticket.part_rev != Some(target.part_rev) {
            return Err("this ask was answered, withdrawn or changed since: ask for a new link".into());
        }
        let member = self.owner().await?;
        let id = format!("vault-unlock:{digest}");
        let kept = |unlocked_until, denied| SecretIntakeKept { name: ticket.name.clone(), kind: ticket.kind, label: ticket.label.clone(), meta: None, unlocked_until, denied, recovery_key: None };
        let burnt = || way.keys.burn_intake_token(digest, way.clock.now()).and_then(|spent| spent.map(|_| ()).ok_or_else(|| EXPIRED.to_owned()));
        if deny {
            burnt()?;
            way.vault_unlock_denied(id, member, &target, "a secret form").await.map_err(|rejected| said(&rejected))?;
            return Ok(kept(None, true));
        }
        if raw.is_empty() {
            return Err("type the Vault password".into());
        }
        let now = way.clock.now();
        let Some(left) = way.keys.intake_try(digest, VAULT_UNLOCK_TRIES_MOST, now)? else { return Err(EXPIRED.into()) };
        let proof = if recovery { Proof::Recovery(raw) } else { Proof::Password(raw) };
        let opened = match way.keys.vault_open(proof, now).await {
            Ok(opened) => opened,
            Err(why @ NotOpened::Wrong { .. }) => {
                if left == 0 {
                    let _ = burnt();
                    return Err(format!("{}: this link is used up; ask for a new one", why.said()));
                }
                return Err(format!("{}: {left} {} left", why.said(), if left == 1 { "try" } else { "tries" }));
            }
            Err(why) => {
                way.keys.intake_try_back(digest);
                return Err(why.said());
            }
        };
        burnt()?;
        let until = way.vault_unlock_given(id, member, &target, opened).await.map_err(|rejected| said(&rejected))?;
        Ok(kept(Some(until), false))
    }

    /// A Vault password set for the first time (VP-1): the vault locked,
    /// and the recovery key told to the form alone, this once.
    async fn set_up(&self, digest: &str, raw: Zeroizing<String>) -> Result<SecretIntakeKept, String> {
        // Checked before the link is spent, so a short one, or one typed
        // while the hub is moving already, leaves it good. It is spent before
        // the password is hashed, so one sent twice at once is taken once: a
        // move that starts during the hash still refuses the password, and
        // the link is used up.
        crate::keys::vault_lock::password_ok(&raw)?;
        self.way.vault_password_offered().map_err(|rejected| said(&rejected))?;
        self.way.vault_password_settable().map_err(|rejected| said(&rejected))?;
        if self.way.keys.burn_intake_token(digest, self.way.clock.now())?.is_none() {
            return Err(EXPIRED.into());
        }
        let recovery_key = self.way.vault_password_set(raw, crate::vault_unlock::TypedIn::Link).await.map_err(|rejected| said(&rejected))?.recovery_key;
        Ok(SecretIntakeKept { name: "vault-password".into(), kind: Default::default(), label: None, meta: None, unlocked_until: None, denied: false, recovery_key: Some(recovery_key) })
    }

    /// A form's secret, checked, its token spent, and kept: as the ask's
    /// answer (through the way an answer pasted in Inbox goes), or as a new
    /// secret. Checked before the token is spent, so a typo leaves the link
    /// good; once spent, it is never good again however the keeping goes.
    async fn submit(&self, ticket: &Ticket, digest: &str, label: Option<String>, raw: Zeroizing<String>) -> Result<SecretIntakeKept, String> {
        let label = label.map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).or_else(|| ticket.label.clone());
        let parsed = crate::vault::parse(ticket.kind, &raw, label.as_deref(), &ticket.fields)?;
        drop(raw);
        let keys = &self.way.keys;
        let name = ticket.name.clone();
        if keys.secret_names().iter().any(|(kept, _)| *kept == name) {
            return Err(format!("a secret is kept under `{name}` already: ask for a new link under another name"));
        }
        // What the ask's path would refuse anyway is refused before the link
        // is spent: an ask answered, withdrawn or rewritten since.
        if let (Some(ask), Some(part)) = (&ticket.ask, &ticket.part) {
            let id = ask.clone();
            let row = self.way.record.read_fast(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.map_err(|err| err.to_string())?;
            let open = row.as_ref().is_some_and(|row| {
                matches!(row.state, pill_proto::AskState::Open | pill_proto::AskState::Answered)
                    && row.part_is_active(part)
                    && row.part(part).is_some_and(|found| found.answer.is_none() && ticket.part_rev.is_none_or(|rev| found.updated_rev == rev))
            });
            if !open {
                return Err("this ask was answered, withdrawn or changed since: ask for a new link".into());
            }
        }
        let now = self.way.clock.now();
        if keys.burn_intake_token(digest, now)?.is_none() {
            return Err(EXPIRED.into());
        }
        match (&ticket.ask, &ticket.part) {
            (Some(ask), Some(part)) => {
                let member = match &ticket.minted_by {
                    Some(member) => member.clone(),
                    None => self.owner().await?,
                };
                // As the member answers it in Inbox: the same checks (the
                // ask's reach, a name kept already, one the hub keeps), the
                // same key store write, the record told the name alone.
                // The answer is built as a command directly: its value goes
                // in once, as the member's pasted key, never through a JSON
                // tree left behind.
                let mut answer: pill_proto::command::AskAnswer = serde_json::from_value(json!({
                    "ask": ask,
                    "part": part,
                    "value": { "kind": "given" },
                    "through": "a secret form",
                }))
                .map_err(|err| err.to_string())?;
                answer.expect_rev = ticket.part_rev;
                if let pill_proto::AnswerValue::Given { secret, .. } = &mut answer.value {
                    *secret = Some(pill_proto::dictation::PastedKey(parsed.value.to_string()));
                }
                let command = Command::AskAnswer(answer);
                let id = format!("secret-intake:{digest}");
                let applied = self.way.apply(Envelope::new(id, Actor::Member { member }, command)).await;
                if let Err(rejected) = applied {
                    return Err(said(&rejected));
                }
                let typed = keys.secret_typed(&name).unwrap_or_default();
                eprintln!("pill-hub: a secret form answered ask {ask}'s `{name}`");
                Ok(SecretIntakeKept { name, kind: typed.kind, label: typed.label, meta: typed.meta, unlocked_until: None, denied: false, recovery_key: None })
            }
            _ => {
                let owner = ticket.owner();
                let kept = async {
                    self.way.stale_policy_dropped(&name).await.map_err(|why| said(&why))?;
                    keys.put_typed_secret(&name, &parsed.value, now, Some(&owner), &parsed.typed, true)
                };
                let kept = self.way.one_secret(&name, Box::pin(kept)).await?;
                if kept.is_none() {
                    return Err(format!("a secret is kept under `{name}` already: ask for a new link under another name"));
                }
                eprintln!("pill-hub: a secret form kept a {} secret as `{name}`", parsed.typed.kind.as_str());
                Ok(SecretIntakeKept { name, kind: parsed.typed.kind, label: parsed.typed.label.clone(), meta: parsed.typed.meta.clone(), unlocked_until: None, denied: false, recovery_key: None })
            }
        }
    }

    /// The workspace's owner, who answers an ask through a form a thread
    /// sent: the lowest id among the owners, the same every time.
    async fn owner(&self) -> Result<pill_proto::MemberId, String> {
        let members = self.way.record.read(|store| store.all::<Member>()).await.map_err(|err| err.to_string())?;
        members
            .into_iter()
            .filter(|m| m.role == MemberRole::Owner && !m.revoked)
            .map(|m| m.id)
            .min_by(|a, b| a.as_str().cmp(b.as_str()))
            .ok_or_else(|| "this workspace has no owner to answer it".to_owned())
    }
}

/// A refusal as a form says it: its reason, never a value (none is in it).
pub(crate) fn said(rejected: &pill_proto::Rejected) -> String {
    match rejected {
        pill_proto::Rejected::SecretExists { reason, .. } => reason.clone(),
        other => serde_json::to_value(other).ok().and_then(|v| v["reason"].as_str().or_else(|| v["error"].as_str()).map(str::to_owned)).unwrap_or_else(|| "it was not kept".into()),
    }
}

/// Writes over every string in a JSON tree before it goes.
pub(crate) use pill_proto::vault::wipe_json as wipe;
