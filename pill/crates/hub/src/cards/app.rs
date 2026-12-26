//! The member's app's own reads of cards (`pill_proto::reads::APP_ONLY_READS`,
//! `architecture/pill-link-cards` §4, PC-3): never a tool, never a View's,
//! refused to anyone but the member.
//!
//! - `cards.get {card, thread?}`: what the In-app chat, or a thread or a
//!   discussion it is drawn in (`thread`: only a card that thread may
//!   show, [`shown_in`]), draws for a card: its
//!   [`CardView`] and its `content`. A structured card's template and
//!   data (drawn by the app with its own components), an interactive
//!   card's page (assets put in as `data:` URLs, with the small bridge
//!   that hands its actions to the app: [`page_of`]), a preview's table,
//!   page, picture or the file it came from.
//! - `cards.list {project? | assistant?, public?, status?, limit?}`: the
//!   Active shared links ledger of a project or the Assistant.
//! - `cards.share {card, password?, expires_in_days?, no_expiry?,
//!   hide_preview_metadata?}`: *Share as pill.link*. The member's own
//!   press in the app is the explicit word the gate asks for, so nothing
//!   is asked: a public link from now, seven days unless told.
//! - `cards.revoke {card}`: *Revoke*: the link and every unlock stop.
//! - `cards.action {card, payload, thread?}`: an interactive card's action
//!   from the app's frame (`postMessage`), held to the card's schema and
//!   rate as a `POST /action` is, and handed to the thread or discussion it
//!   is drawn in (`thread`, behind the same wall as `cards.get`), else to
//!   the card's own thread.
//!
//! - `cards.approval {ask}`: the link's terms a share's approval ask asked
//!   about, from the hub's own record of it; refused for any other ask.
//!   Whether the link is out already (`already_public`), and the time left
//!   on an end it keeps (`expires_in_days`, with `expires_in_hours` under
//!   twelve hours, -1 once ended), are the card's as it stands now, where
//!   the hub knows the card it is about (`card_known`). `used`: the answer
//!   was carried out on it.
//! - `cards.approve {ask, choice, password, expect_rev?}`: *Allow once* or
//!   *Always allow* on a share's approval ask, with the password the member
//!   sets for its link: its hash is kept beside the approval, then the ask
//!   is answered as the member. The password reaches neither the record nor
//!   the agent. (An answer with no password is a plain `ask.answer`.)
//!
//! A one-use `secrets.pill.link` form (`SecretIntakeMode::CardApprove`,
//! [`crate::secret_intake`]) shows a share that still waits ([`waiting`])
//! and answers it as the member the ask is to ([`answer_from_form`]), by
//! the same [`approve`].
//!
//! And the In-app feed's card messages are given each card's current view
//! here ([`dress_feed`]), so a bubble redraws when its card's `version`
//! moves on.

use base64::Engine;
use pill_proto::ask::{Ask, AskState, PartSpec};
use pill_proto::cards::{Card, CardOgMode, CardPayload, CardSource, CardStatus, CardView, CardVisibility, PreviewKind, CARD_LIST_MOST};
use pill_proto::{Actor, AskId, CardId, MemberId, Millis, ProjectId, Revision, ThreadId};
use serde::Deserialize;
use serde_json::{json, Value};
use zeroize::Zeroizing;

use super::{expiry_of, http, secret, store, Cards};
use crate::way_in::WayIn;

pub const GET_READ: &str = "cards.get";
pub const LIST_READ: &str = "cards.list";
pub const SHARE_READ: &str = "cards.share";
pub const REVOKE_READ: &str = "cards.revoke";
pub const ACTION_READ: &str = "cards.action";
pub const APPROVAL_READ: &str = "cards.approval";
pub const APPROVE_READ: &str = "cards.approve";
/// The seven, as `pill_proto::reads::APP_ONLY_READS` lists them.
pub const READS: [&str; 7] = [GET_READ, LIST_READ, SHARE_READ, REVOKE_READ, ACTION_READ, APPROVAL_READ, APPROVE_READ];

/// Those that make a card's link public, or say yes to one that is asked.
pub const OPENS_LINKS: [&str; 2] = [SHARE_READ, APPROVE_READ];

/// The most bytes of files a page takes in as `data:` URLs; past it, the
/// rest are left as they are named (and do not load in the app's frame).
pub const PAGE_INLINE_MOST: usize = 8 << 20;
/// The largest picture given whole as a `data:` URL.
pub const PICTURE_INLINE_MOST: u64 = 4 << 20;
/// The most rows a preview's table gives the app.
pub const TABLE_ROWS_MOST: usize = 500;

/// What the app's frame runs before an interactive card's own page: its
/// `POST action` (by `fetch`, `XMLHttpRequest` is not taken, or a form
/// whose action is `action`) and `pillCard.action(...)` go to the app by
/// `postMessage`, and the page's height is told as it changes (its body's
/// bottom, never the frame's own height, so a frame shrinks to a short
/// page as well as growing to a tall one), so the bubble fits it. Nothing else of the app is reachable: the frame is
/// `sandbox="allow-scripts allow-forms"` with an opaque origin.
pub const BRIDGE: &str = r#"<script>(function(){var P=window.parent;function post(m){try{P.postMessage(m,"*")}catch(e){}}
function act(b){var d=b;if(typeof b==="string"){try{d=JSON.parse(b)}catch(e){return false}}if(!d||typeof d!=="object"||Array.isArray(d))return false;post({pillCard:"action",payload:d});return true}
window.pillCard={action:function(p){return Promise.resolve({ok:act(p)})}};
var F=window.fetch;window.fetch=function(u,o){var s=String(u&&u.url||u||"");if(/^(\.\/)?action([?#]|$)/.test(s)&&o&&String(o.method||"GET").toUpperCase()==="POST"){var ok=act(o.body);return Promise.resolve(new Response(ok?'{"ok":true}':'{"error":"an action is a JSON object"}',{status:ok?202:400,headers:{"content-type":"application/json"}}))}return F?F.apply(this,arguments):Promise.reject(new Error("offline"))};
document.addEventListener("submit",function(e){var f=e.target;if(!f||!/^(\.\/)?action([?#]|$)/.test(f.getAttribute("action")||""))return;e.preventDefault();var o={};new FormData(f).forEach(function(v,k){o[k]=typeof v==="string"?v:""});act(o)},true);
function size(){var b=document.body;var h=b?b.getBoundingClientRect().bottom+window.scrollY+(parseFloat(getComputedStyle(b).marginBottom)||0):document.documentElement.scrollHeight;post({pillCard:"size",height:Math.ceil(h)})}
function watch(){size();if(window.ResizeObserver&&document.body){new ResizeObserver(size).observe(document.body)}}
if(document.readyState==="loading"){document.addEventListener("DOMContentLoaded",watch)}else{watch()}window.addEventListener("load",size)})();</script>"#;

/// The policy a card's page carries itself, first in its head (before
/// [`BRIDGE`]): `front.rs`'s `SANDBOX_FRAME_CSP` less what a `<meta>` cannot
/// say (`sandbox`, `frame-ancestors`). The app's sandbox host page has that
/// policy from its response headers wherever a server answers it (the hub,
/// app.pill.link); the iOS, iPad and Android apps load it from their bundle
/// with no headers, so without this a card's page (an agent's, possibly
/// prompt-injected) could fetch, beacon, load remote scripts and post forms
/// anywhere there. As Views, html-view and Mermaid pages do.
pub const PAGE_POLICY: &str = r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'">"#;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListArgs {
    /// A project's cards.
    #[serde(default)]
    pub(crate) project: Option<ProjectId>,
    /// The Assistant's: the cards of no project.
    #[serde(default)]
    pub(crate) assistant: bool,
    /// Only public links (the ledger's).
    #[serde(default)]
    pub(crate) public: bool,
    #[serde(default)]
    pub(crate) status: Option<CardStatus>,
    #[serde(default)]
    pub(crate) limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OnCard {
    card: CardId,
}

/// `cards.get`'s arguments: the card, and the thread or discussion it is
/// drawn in (a `[[pill:card:crd_…]]` in one of its messages, PC-3b), when
/// it is drawn in one.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GetArgs {
    card: CardId,
    #[serde(default)]
    thread: Option<ThreadId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShareArgs {
    pub(crate) card: CardId,
    #[serde(default)]
    pub(crate) password: Option<String>,
    #[serde(default)]
    pub(crate) expires_in_days: Option<u32>,
    #[serde(default)]
    pub(crate) no_expiry: bool,
    #[serde(default)]
    pub(crate) hide_preview_metadata: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionArgs {
    card: CardId,
    payload: Value,
    /// The thread or discussion the card is drawn in (PC-3b): its action
    /// goes there, behind the wall `cards.get` keeps.
    #[serde(default)]
    thread: Option<ThreadId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OnAsk {
    ask: AskId,
}

/// `cards.approve`'s arguments. No `Debug`: it holds a password.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApproveArgs {
    ask: AskId,
    choice: Allow,
    password: String,
    /// The ask's revision as it was read, as `ask.answer` takes it.
    #[serde(default)]
    expect_rev: Option<pill_proto::Revision>,
}

/// The two answers that make a public link, by their options' ids.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Allow {
    AllowOnce,
    Always,
}

impl Allow {
    fn id(self) -> &'static str {
        match self {
            Allow::AllowOnce => super::ALLOW_ONCE,
            Allow::Always => super::ALWAYS,
        }
    }
}

/// An answer to a share's approval ask, as [`approve`] gives it. No
/// `Debug`: it may hold a password.
pub(crate) struct Given {
    pub(crate) ask: AskId,
    /// One of the share's options, by its id.
    pub(crate) choice: &'static str,
    /// The link's, on a yes alone.
    pub(crate) password: Option<Zeroizing<String>>,
    pub(crate) expect_rev: Option<Revision>,
    /// What the answer says it came through.
    pub(crate) through: &'static str,
    /// The digest of the one-use link it came by, which must still be good
    /// as the answer is given.
    pub(crate) link: Option<String>,
}

fn args_of<T: serde::de::DeserializeOwned>(name: &str, args: Value) -> Result<T, String> {
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|err| format!("the arguments of `{name}`: {err}"))
}

fn found(cards: &Cards, id: &CardId) -> Result<Card, String> {
    cards.store.get(id)?.ok_or_else(|| format!("{id} names no card"))
}

/// The seven are the member's alone: a thread, a routine, a View or the hub
/// itself is refused before anything is read.
pub(crate) fn member_only(actor: &Actor) -> Result<(), String> {
    if matches!(actor, Actor::Member { .. }) {
        Ok(())
    } else {
        Err("cards are opened in the member's app".into())
    }
}

/// One of the seven, for the member's app.
pub async fn read(way: &WayIn, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    member_only(actor)?;
    let cards = way.cards()?;
    let now = cards.now();
    let base = way.card_base(&cards).await;
    let base = base.as_deref();
    match name {
        // Store reads (a page and its files can be megabytes) run off the
        // runtime, a bounded number at once (`Cards::blocking`).
        GET_READ => {
            let a: GetArgs = args_of(name, args)?;
            // Drawn in a thread or a discussion: only a card that thread may
            // show, by the rule its own sends keep (its project's cards; with
            // no project, those it made), so no card crosses a project's wall
            // by its id being written in another's words.
            let shown = match a.thread.clone() {
                Some(thread) => Some((thread.clone(), project_of(way, &thread).await?)),
                None => None,
            };
            let c = cards.clone();
            let (card, content) = cards
                .blocking(move |_| {
                    let card = found(&c, &a.card)?;
                    if let Some((thread, project)) = &shown {
                        if !shown_in(thread, project.as_ref(), &card) {
                            return Err(format!("{} is no card of this thread", a.card));
                        }
                    }
                    let content = content(&c, &card)?;
                    Ok::<_, String>((card, content))
                })
                .await??;
            Ok(json!({ "card": card.view(now, base), "content": content }))
        }
        LIST_READ => {
            let a: ListArgs = args_of(name, args)?;
            let (c, base) = (cards.clone(), base.map(str::to_owned));
            cards.blocking(move |_| list(&c, a, now, base.as_deref())).await?
        }
        SHARE_READ => {
            let a: ShareArgs = args_of(name, args)?;
            let card = share(&cards, a, now).await?;
            // Wherever it went out as a native app card, it changes in place.
            super::channel::push_live(way, &card.id);
            let view = card.view(now, base);
            let mut out = json!({ "card": view });
            if view.url.is_none() {
                out["note"] = json!("pill.link is off on this hub, so the link does not answer yet");
            }
            Ok(out)
        }
        REVOKE_READ => {
            let a: OnCard = args_of(name, args)?;
            let card = cards.revoke(&a.card).await?;
            // Its native app cards say it is no longer shared.
            super::channel::push_live(way, &card.id);
            Ok(json!({ "card": card.view(now, base) }))
        }
        ACTION_READ => {
            let a: ActionArgs = args_of(name, args)?;
            let drawn = match a.thread.clone() {
                Some(thread) => Some((thread.clone(), project_of(way, &thread).await?)),
                None => None,
            };
            let (c, id) = (cards.clone(), a.card.clone());
            let card = cards.blocking(move |_| found(&c, &id)).await??;
            let to = drawn_in(drawn.as_ref().map(|(t, p)| (t, p.as_ref())), &card)?;
            if !cards.hears(to.as_ref().or(card.thread.as_ref())).await? {
                return Err("Not sent: this card's thread is settled. Restore it first".into());
            }
            action(&cards, &card, a.payload, now, to).await?;
            Ok(json!({ "ok": true }))
        }
        APPROVAL_READ => {
            let a: OnAsk = args_of(name, args)?;
            let kept = approval_of(&cards, &a.ask).await?;
            ask_of(way, actor, &a.ask).await?;
            let used = kept.used_by.is_some();
            let ask = a.ask;
            let card = cards.blocking(move |store| store.asks_about(&ask)?.map_or(Ok(None), |id| store.get(&id))).await??;
            let terms = kept.asked.map(|asked| super::terms_now(asked, card.as_ref(), now));
            // Of no card it knows, `already_public` is only as it was asked.
            Ok(json!({ "terms": terms, "used": used, "card_known": card.is_some() }))
        }
        APPROVE_READ => {
            let a: ApproveArgs = args_of(name, args)?;
            let way = way.me.get().and_then(std::sync::Weak::upgrade).ok_or("the hub is stopping")?;
            let actor = actor.clone();
            // In a task of its own, which a dropped line does not end: the
            // record finishes an answer whose caller has gone, so the lock
            // it is given under must not go with the caller either.
            let given = Given { ask: a.ask, choice: a.choice.id(), password: Some(a.password.into()), expect_rev: a.expect_rev, through: "web", link: None };
            tokio::spawn(async move { approve(&way, &actor, &cards, given).await }).await.map_err(|err| format!("the approval stopped: {err}"))??;
            Ok(json!({ "ok": true }))
        }
        other => Err(format!("`{other}` is not a card read")),
    }
}

async fn approval_of(cards: &Cards, ask: &AskId) -> Result<store::Approval, String> {
    let key = ask.clone();
    cards.blocking(move |store| store.approval(&key)).await??.ok_or_else(|| format!("{ask} is not an approval this hub asked for a card"))
}

/// The row of a share's approval ask, when it is this member's to answer:
/// never one put to another member, nor one a Hive holds.
async fn ask_of(way: &WayIn, actor: &Actor, ask: &AskId) -> Result<Ask, String> {
    let id = ask.clone();
    let row = way.record.read(move |store| store.find::<Ask>(id.as_str())).await.map_err(|err| err.to_string())?.ok_or_else(|| format!("{ask} names no ask"))?;
    let Actor::Member { member } = actor else { return Err("cards are opened in the member's app".into()) };
    if row.for_hive.is_some() || row.to.as_ref().is_some_and(|to| to != member) {
        return Err("this ask is for another member".into());
    }
    Ok(row)
}

/// Whether a share still waits for its answer: the ask is open and its
/// share part is not answered (an ask given another part stays open after
/// it).
async fn waits(way: &WayIn, actor: &Actor, ask: &AskId) -> Result<(), String> {
    let row = ask_of(way, actor, ask).await?;
    let share = row.parts.iter().find(|p| p.id == super::APPROVAL_PART);
    if row.state == AskState::Withdrawn {
        return Err("this ask was withdrawn: nothing waits on it any more".into());
    }
    if row.state != AskState::Open || share.is_none_or(|p| p.answer.is_some()) {
        return Err("this share was answered already".into());
    }
    Ok(())
}

/// A share's approval that still waits for its answer, as a one-use form
/// shows it.
pub(crate) struct Waiting {
    pub(crate) row: Ask,
    /// The link's terms, as its card stands now ([`super::terms_now`]).
    pub(crate) asked: store::AskedTerms,
    /// The hours left of an end the link keeps, where its days say too
    /// little: -1 once it has ended.
    pub(crate) hours: Option<i64>,
    /// The options its ask offers now, by id, in the gate's order.
    pub(crate) options: Vec<&'static str>,
    /// The share part's revision as read.
    pub(crate) rev: Revision,
}

/// The share `ask` asks about, read now from the record and the hub's own
/// approval: none once it is answered, withdrawn, gone or spent, for an ask
/// a Hive holds, and for one that is no share of the gate's (or whose terms
/// were not kept).
pub(crate) async fn waiting(way: &WayIn, cards: &Cards, ask: &AskId) -> Result<Option<Waiting>, String> {
    let id = ask.clone();
    let row = way.record.read(move |store| store.find::<Ask>(id.as_str())).await.map_err(|err| err.to_string())?;
    let Some(row) = row.filter(|row| row.state == AskState::Open && row.for_hive.is_none() && row.part_is_active(super::APPROVAL_PART)) else { return Ok(None) };
    let Some(part) = row.part(super::APPROVAL_PART).filter(|part| part.answer.is_none()) else { return Ok(None) };
    let PartSpec::Choice { options: offered, .. } = &part.spec else { return Ok(None) };
    let options: Vec<&'static str> = [super::ALLOW_ONCE, super::ALWAYS, super::IN_APP_ONLY, super::DECLINE].into_iter().filter(|id| offered.iter().any(|option| option.id == *id)).collect();
    // The gate's own three stand on every share: an ask rewritten without
    // one is answered in the app, by its own words.
    if ![super::ALLOW_ONCE, super::IN_APP_ONLY, super::DECLINE].iter().all(|id| options.contains(id)) {
        return Ok(None);
    }
    let rev = part.changed_rev();
    let key = ask.clone();
    let (kept, card) = cards.blocking(move |store| Ok::<_, String>((store.approval(&key)?, store.asks_about(&key)?.map_or(Ok(None), |id| store.get(&id))?))).await??;
    let Some(asked) = kept.filter(|kept| kept.used_by.is_none()).and_then(|kept| kept.asked) else { return Ok(None) };
    let (asked, hours) = super::as_it_stands(asked, card.as_ref(), way.clock.now());
    Ok(Some(Waiting { row, asked, hours, options, rev }))
}

/// The answer a one-use form gives a share for `member`, whom its ask is
/// to: his own, as one given in the app is; the form's link is spent with
/// it. Run in a task of its own, as [`APPROVE_READ`]'s is.
pub(crate) async fn answer_from_form(way: &WayIn, cards: &Cards, member: MemberId, given: Given) -> Result<(), String> {
    approve(way, &Actor::Member { member }, cards, given).await
}

/// `cards.approve`, and a one-use form's answer: a share's approval ask
/// answered, on a yes with the password its link gets. The hash is kept before the answer is given, since the
/// answer wakes the agent that then makes the card, and is kept under the
/// id that answer is sent with: whatever happens between the two (the line
/// dropped, the hub stopped), and whatever is answered later, only that
/// very answer has it (`super::gate`). One at a time, on a share that still
/// waits, so a second device never replaces an answered one's password.
/// Run to its end whether or not its caller stays ([`read`]): the lock is
/// held until the answer is in or refused, and the hash with it or gone.
async fn approve(way: &WayIn, actor: &Actor, cards: &Cards, a: Given) -> Result<(), String> {
    if let Some(password) = &a.password {
        secret::password_ok(password)?;
    }
    let kept = approval_of(cards, &a.ask).await?;
    if kept.used_by.is_some() {
        return Err(used_words(cards, kept).await?.into());
    }
    // Before the hash: it is slow by design, and one of few slots.
    waits(way, actor, &a.ask).await?;
    let hash = match a.password {
        // Moved out of its buffer, never copied.
        Some(mut password) => Some(secret::hash_password(std::mem::take(&mut *password)).await?),
        None => None,
    };
    let guarded = hash.is_some();
    let command = format!("card-approve:{}", secret::new_token()?);
    let _one = cards.approving.lock().await;
    // A link spent, burned or lapsed while this waited gives no answer: not
    // even to an ask open again since (its first answer taken back).
    if a.link.as_ref().is_some_and(|link| way.keys.intake_spec(link, way.clock.now()).is_none()) {
        return Err(crate::secret_intake::EXPIRED.into());
    }
    waits(way, actor, &a.ask).await?;
    let open = match hash {
        Some(hash) => {
            let (key, password) = (a.ask.clone(), store::ApprovedPassword { hash, command: command.clone() });
            cards.blocking(move |store| store.set_approval_password(&key, &password)).await??
        }
        None => approval_of(cards, &a.ask).await?.used_by.is_none(),
    };
    if !open {
        let kept = approval_of(cards, &a.ask).await?;
        return Err(used_words(cards, kept).await?.into());
    }
    let mut answer = json!({ "ask": a.ask, "part": super::APPROVAL_PART, "value": { "kind": "chosen", "options": [a.choice] }, "through": a.through });
    if let Some(rev) = a.expect_rev {
        answer["expect_rev"] = json!(rev);
    }
    if let Err(why) = way.send(actor.clone(), Some(command.clone()), "ask.answer", answer, Vec::new()).await {
        // Told no, yet the record may have it: then it stands, password and
        // all. Else the password is let go; nothing before it is put back,
        // for the share had no answer it could belong to.
        if super::answering_command(way, &a.ask).await?.as_ref() == Some(&command) {
            super::burn_links(way, &a.ask);
            return Ok(());
        }
        if guarded {
            let key = a.ask.clone();
            cards.blocking(move |store| store.drop_approval_password(&key, &command)).await??;
        }
        return Err(why.to_string());
    }
    // Before the next answer has its turn: every link that could give one is
    // spent with this one.
    super::burn_links(way, &a.ask);
    Ok(())
}

/// Why a spent approval takes no password: its ask was over, its card was
/// kept in Pill, or its link was made with it.
async fn used_words(cards: &Cards, kept: store::Approval) -> Result<&'static str, String> {
    if kept.retired {
        return Ok("this request was declined or withdrawn, so it is over: the agent has to ask again to share this card");
    }
    let kept_in = match kept.used_by {
        Some(card) => cards.blocking(move |store| store.kept_in(&card)).await??,
        None => false,
    };
    Ok(if kept_in { "this card was kept in Pill, so its link is off: the agent has to ask again to share it" } else { "this share was approved already" })
}

/// The project of a thread or a discussion (none: a thread of no project).
async fn project_of(way: &WayIn, thread: &ThreadId) -> Result<Option<ProjectId>, String> {
    let id = thread.clone();
    let row = way.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.map_err(|err| err.to_string())?;
    Ok(row.ok_or_else(|| format!("{thread} is no thread of this hub"))?.project)
}

/// Whether a card is drawn in `thread` (of `project`): a project's card in
/// that project's threads and discussions; a card of no project in the
/// thread that made it alone. As a thread's own sends are held
/// (`cards::reaches`).
pub(crate) fn shown_in(thread: &ThreadId, project: Option<&ProjectId>, card: &Card) -> bool {
    super::within_wall(thread, project, card)
}

/// Where an action from a card drawn in `drawn` (a thread and its project)
/// goes: that thread, when it may show the card; refused when it may not;
/// with none, nowhere named (the card's own thread).
pub(crate) fn drawn_in(drawn: Option<(&ThreadId, Option<&ProjectId>)>, card: &Card) -> Result<Option<ThreadId>, String> {
    match drawn {
        Some((thread, project)) if shown_in(thread, project, card) => Ok(Some(thread.clone())),
        Some(_) => Err(format!("{} is no card of this thread", card.id)),
        None => Ok(None),
    }
}

/// `cards.list`: a project's cards, or the Assistant's (of no project), or
/// with neither every card; public links alone when asked. Live cards come
/// first (soonest to expire first), then the ended (revoked or expired),
/// newest change first, so no number of ended links pushes a live one past
/// `limit`; `open` and `ended` count them all, whatever `limit` cut.
pub(crate) fn list(cards: &Cards, a: ListArgs, now: Millis, base: Option<&str>) -> Result<Value, String> {
    if a.project.is_some() && a.assistant {
        return Err("list a `project`'s cards or the `assistant`'s, not both".into());
    }
    let limit = a.limit.unwrap_or(CARD_LIST_MOST).clamp(1, CARD_LIST_MOST) as usize;
    let scoped: Vec<Card> = cards
        .store
        .list(a.project.as_ref(), a.status, now, usize::MAX)?
        .into_iter()
        .filter(|c| !a.assistant || c.project.is_none())
        .filter(|c| !a.public || c.visibility == CardVisibility::PublicLink)
        .collect();
    let (mut open, ended): (Vec<Card>, Vec<Card>) = scoped.into_iter().partition(|c| c.status(now) == CardStatus::Active);
    open.sort_by_key(|c| (c.expires_at.unwrap_or(Millis::MAX), std::cmp::Reverse(c.updated_at)));
    let counts = json!({ "open": open.len(), "ended": ended.len() });
    let views: Vec<CardView> = open.iter().chain(ended.iter()).take(limit).map(|c| c.view(now, base)).collect();
    Ok(json!({ "cards": views, "counts": counts, "relay": base.is_some() }))
}

/// *Share as pill.link*: an in-app card made a public link (seven days
/// unless told), or a public one's password, expiry or preview changed.
/// A password is hashed (slowly) before anything is written, and the card
/// is read again after: one revoked or changed meanwhile is never written
/// over (never revived, never two changes at one version).
pub(crate) async fn share(cards: &Cards, a: ShareArgs, now: Millis) -> Result<Card, String> {
    share_inner(cards, a, now, async {}).await
}

/// [`share`], with `while_hashing` run to its end while the password is
/// hashed: after the card is first read, before its lock is taken.
#[cfg(test)]
pub(crate) async fn share_while_hashing<F: std::future::Future<Output = ()>>(cards: &Cards, a: ShareArgs, now: Millis, while_hashing: F) -> Result<Card, String> {
    share_inner(cards, a, now, while_hashing).await
}

async fn share_inner<F: std::future::Future<Output = ()>>(cards: &Cards, a: ShareArgs, now: Millis, while_hashing: F) -> Result<Card, String> {
    let id = a.card.clone();
    let before = cards.blocking(move |store| store.get(&id)).await??.ok_or_else(|| format!("{} names no card", a.card))?;
    match before.status(now) {
        CardStatus::Revoked => return Err(format!("{} was revoked: it cannot be shared again", a.card)),
        CardStatus::Expired if a.expires_in_days.is_none() && !a.no_expiry => return Err(format!("{}'s link expired: give it a new expiry to share it again", a.card)),
        _ => {}
    }
    if let Some(p) = &a.password {
        secret::password_ok(p)?;
    }
    let expires = expiry_of(a.expires_in_days, a.no_expiry, CardVisibility::PublicLink, now)?;
    // The hash first (it takes a while, and one of few slots): never under
    // the card's lock.
    let hash = match a.password {
        Some(p) => Some(tokio::join!(secret::hash_password(p), while_hashing).0?),
        None => {
            while_hashing.await;
            None
        }
    };
    // Then the card's own lock from its read to its write (as every change
    // of a card holds it), and the write checked against the version read:
    // a revoke or another change while hashing is never written over.
    let _held = cards.lock_card(&a.card).await;
    let id = a.card.clone();
    let mut card = cards.blocking(move |store| store.get(&id)).await??.ok_or_else(|| format!("{} names no card", a.card))?;
    if card.revoked_at.is_some() {
        return Err(format!("{} was revoked while it was being shared: nothing was changed", a.card));
    }
    if card.version != before.version {
        return Err(format!("{} changed while it was being shared: nothing was changed, share it again", a.card));
    }
    let read = card.version;
    if card.visibility == CardVisibility::InAppOnly || a.expires_in_days.is_some() || a.no_expiry {
        card.expires_at = expires;
    }
    card.visibility = CardVisibility::PublicLink;
    if let Some(hide) = a.hide_preview_metadata {
        card.og_mode = if hide { CardOgMode::Minimal } else { CardOgMode::Rich };
    }
    if let Some(hash) = hash {
        card.password_hash = Some(hash);
        card.password_by_member = true;
        card.password_epoch = card.password_epoch.saturating_add(1);
    }
    card.version = card.version.saturating_add(1);
    card.updated_at = now;
    let at = cards.now();
    cards
        .blocking(move |store| {
            // Later than any answer before it: none takes this link down.
            store.put_over(&card, Some(read), None, store::Word { yes_at: Some(at), ..store::Word::default() })
        })
        .await?
        .map_err(|err| match err {
            store::PutError::Conflict => format!("{} changed while it was being shared: nothing was changed, share it again", a.card),
            other => other.to_string(),
        })
}

/// An interactive card's action from the app's frame: held exactly as
/// `POST /action` is (a JSON object within [`http::ACTION_BODY_MOST`], its
/// strings, keys and depth within theirs, the actions the card declares (a
/// card kept in Pill need declare none) and its schema, the same
/// per-card minute and day limits) and handed to the card's thread, so the
/// app's frame can never do more than a pill.link page. As there, the rate
/// is taken before anything of the payload is checked, so one that does not
/// fit counts too, and the schema check (one compile, one validation) runs
/// off the runtime.
pub(crate) async fn action(cards: &Cards, card: &Card, payload: Value, now: Millis, to: Option<ThreadId>) -> Result<(), String> {
    let CardPayload::InteractiveHtml { action_schema, actions, .. } = &card.payload else {
        return Err(super::schema::NO_ACTIONS.into());
    };
    if card.status(now) == CardStatus::Revoked {
        return Err("this card was revoked".into());
    }
    match cards.limiter.take(&card.id, now) {
        Ok(()) => {}
        Err(http::Limited::Minute) => return Err("too many actions: try again in a minute".into()),
        Err(http::Limited::Day) => return Err("this card took all its actions for today".into()),
    }
    if serde_json::to_vec(&payload).map(|b| b.len()).unwrap_or(usize::MAX) > http::ACTION_BODY_MOST {
        return Err(format!("an action is at most {} KiB", http::ACTION_BODY_MOST / 1024));
    }
    if !payload.is_object() {
        return Err("an action is a JSON object".into());
    }
    http::action_shape_ok(&payload, 0)?;
    super::schema::declared(&payload, actions, card.visibility)?;
    let schema = action_schema.clone();
    let payload = cards.blocking(move |_| http::action_fits(&payload, schema.as_ref()).map(|()| payload)).await??;
    match to {
        Some(thread) => cards.deliver_action_to(card, thread, payload),
        None => cards.deliver_action(card, payload),
    }
}

/// What the app draws for a card, by its kind.
pub fn content(cards: &Cards, card: &Card) -> Result<Value, String> {
    Ok(match &card.payload {
        CardPayload::Structured { template, title, subtitle, summary, data, accent } => json!({
            "kind": "structured",
            "template": template.as_str(),
            "title": title,
            "subtitle": subtitle,
            "summary": summary,
            "data": data,
            "accent": accent,
        }),
        CardPayload::InteractiveHtml { title, caption, subcaption, summary, .. } => json!({
            "kind": "interactive_html",
            "title": title,
            "caption": caption,
            "subcaption": subcaption,
            "summary": summary,
            "page": page_of(cards, card, "index")?,
        }),
        CardPayload::Preview { preview, title, description, source, .. } => {
            let mut out = json!({ "kind": "preview", "preview": preview.as_str(), "title": title, "description": description });
            match (preview, source) {
                (_, CardSource::Inline { data }) => out["table"] = table_of(data),
                (_, CardSource::Bundle { .. }) => out["page"] = json!(page_of(cards, card, "index")?),
                (PreviewKind::Website, CardSource::Attachment { .. }) => out["page"] = json!(page_of(cards, card, "source")?),
                (_, CardSource::Attachment { attachment }) => {
                    out["source"] = json!({ "kind": "attachment", "attachment": attachment });
                    media(cards, card, &mut out)?;
                }
                (_, CardSource::Deliverable { deliverable }) => {
                    out["source"] = json!({ "kind": "deliverable", "deliverable": deliverable });
                    media(cards, card, &mut out)?;
                }
            }
            out
        }
    })
}

/// Whether a picture of this type is given whole: any image but SVG (which
/// can carry script), its type read case aside and without parameters.
pub fn picture_inline(mime: &str) -> bool {
    let bare = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    bare.starts_with("image/") && bare != "image/svg+xml"
}

/// A preview's own file: its type and size, and a picture whole as a
/// `data:` URL when it is small enough.
fn media(cards: &Cards, card: &Card, out: &mut Value) -> Result<(), String> {
    let Some(file) = cards.store.file(&card.id, "source")? else { return Ok(()) };
    out["media_type"] = json!(file.mime);
    out["size"] = json!(file.size);
    if picture_inline(&file.mime) && file.size <= PICTURE_INLINE_MOST {
        let bytes = cards.store.read(&file)?;
        out["picture"] = json!(format!("data:{};base64,{}", file.mime, base64::engine::general_purpose::STANDARD.encode(bytes)));
    }
    Ok(())
}

/// A card's page for the app's frame (the app's sandbox host page, held to
/// `front.rs`'s `SANDBOX_FRAME_CSP`: inline script and style alone, pictures,
/// fonts and media as `data:` or `blob:`, nothing loaded from anywhere). So
/// each `<script src="assets/…">` becomes the file's text in its `<script>`,
/// each `<link rel="stylesheet" href="assets/…">` a `<style>` of it, and every
/// other `assets/<path>` it names (in quotes or `url(...)`) a `data:` URL,
/// all within [`PAGE_INLINE_MOST`]; and [`PAGE_POLICY`] then [`BRIDGE`] go
/// first, so the policy holds where no header gives it (the mobile apps) and
/// its actions reach the app.
pub fn page_of(cards: &Cards, card: &Card, name: &str) -> Result<String, String> {
    let Some(file) = cards.store.file(&card.id, name)? else { return Err(page_gone(cards, card)?) };
    let html = String::from_utf8_lossy(&cards.store.read(&file)?).into_owned();
    let mut files: Vec<PageAsset> = Vec::new();
    let mut left = PAGE_INLINE_MOST;
    for f in cards.store.files(&card.id)? {
        let Some(path) = f.name.strip_prefix("asset:") else { continue };
        if f.size as usize > left || !html.contains(&format!("assets/{path}")) {
            continue;
        }
        left -= f.size as usize;
        let bytes = cards.store.read(&f)?;
        files.push(PageAsset { path: path.to_owned(), mime: f.mime.split(';').next().unwrap_or("application/octet-stream").trim().to_ascii_lowercase(), bytes });
    }
    Ok(assemble_page(&html, &files))
}

/// Why a card has no page to draw: it expired and its files were let go to
/// make room (`card_released`), or, for any other, the page is not kept. A
/// revoked card is never said to have expired, let go of before or not.
fn page_gone(cards: &Cards, card: &Card) -> Result<String, String> {
    Ok(if card.revoked_at.is_none() && cards.store.released(&card.id)? {
        format!("{} expired, files let go", card.id)
    } else {
        "the card's page is not kept".into()
    })
}

/// One of a page's files, read for [`assemble_page`].
pub struct PageAsset {
    pub path: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// [`page_of`]'s work on a page and its files.
pub fn assemble_page(html: &str, files: &[PageAsset]) -> String {
    let text_of = |path: &str| files.iter().find(|f| f.path == path).map(|f| String::from_utf8_lossy(&f.bytes).into_owned());
    let html = inline_tags(html, &text_of);
    let urls: Vec<(String, String)> = files.iter().map(|f| (f.path.clone(), format!("data:{};base64,{}", f.mime, base64::engine::general_purpose::STANDARD.encode(&f.bytes)))).collect();
    with_bridge(&inline_assets(&html, &urls))
}

/// The asset a URL names (`assets/x`, `./assets/x`), if it names one.
fn asset_named(url: &str) -> Option<&str> {
    let url = url.trim();
    url.strip_prefix("./assets/").or_else(|| url.strip_prefix("assets/")).filter(|p| !p.is_empty())
}

/// A tag's attribute, by name (case aside): `name="v"`, `name='v'` or `name=v`.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at > 0 && (bytes[at - 1] as char).is_ascii_whitespace();
        let mut j = at + name.len();
        while j < bytes.len() && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if !before_ok || j >= bytes.len() || bytes[j] != b'=' {
            continue;
        }
        j += 1;
        while j < bytes.len() && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        let rest = &tag[j..];
        return Some(match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or("").to_owned(),
            _ => rest.split(|c: char| c.is_ascii_whitespace() || c == '>').next().unwrap_or("").trim_end_matches('/').to_owned(),
        });
    }
    None
}

/// `<script src="assets/…"></script>` as the file's text in its script, and
/// `<link rel="stylesheet" href="assets/…">` as a `<style>` of it: what the
/// sandbox frame's policy runs (inline alone). A closing tag inside the text
/// is escaped (`<\/script`, `<\/style`), so the text never ends its element.
fn inline_tags(html: &str, text_of: &dyn Fn(&str) -> Option<String>) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while at < html.len() {
        let next_script = lower[at..].find("<script").map(|i| at + i);
        let next_link = lower[at..].find("<link").map(|i| at + i);
        let Some(start) = [next_script, next_link].into_iter().flatten().min() else { break };
        let Some(end_rel) = lower[start..].find('>') else { break };
        let open_end = start + end_rel + 1;
        let tag = &html[start..open_end];
        let replaced = if Some(start) == next_script {
            let close = lower[open_end..].find("</script").map(|i| open_end + i);
            match (attr(tag, "src").as_deref().and_then(asset_named).and_then(text_of), close) {
                (Some(text), Some(close)) => {
                    let close_end = lower[close..].find('>').map(|i| close + i + 1).unwrap_or(html.len());
                    let kind = attr(tag, "type").filter(|t| t.eq_ignore_ascii_case("module")).map(|_| " type=\"module\"").unwrap_or("");
                    Some((format!("<script{kind}>{}</script>", escape_close(&text, "</script", "<\\/script")), close_end))
                }
                _ => None,
            }
        } else {
            let sheet = attr(tag, "rel").is_some_and(|r| r.split_ascii_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet")));
            match (sheet, attr(tag, "href").as_deref().and_then(asset_named).and_then(text_of)) {
                (true, Some(text)) => Some((format!("<style>{}</style>", escape_close(&text, "</style", "<\\/style")), open_end)),
                _ => None,
            }
        };
        out.push_str(&html[at..start]);
        match replaced {
            Some((text, upto)) => {
                out.push_str(&text);
                at = upto;
            }
            None => {
                out.push_str(tag);
                at = open_end;
            }
        }
    }
    out.push_str(&html[at.min(html.len())..]);
    out
}

/// `text` with every `close` (case aside) written as `with`.
fn escape_close(text: &str, close: &str, with: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(i) = lower[at..].find(close) {
        out.push_str(&text[at..at + i]);
        out.push_str(with);
        at += i + close.len();
    }
    out.push_str(&text[at..]);
    out
}

/// `html` with each `assets/<path>` it names in quotes or `url(...)` put
/// in as the URL given.
pub fn inline_assets(html: &str, assets: &[(String, String)]) -> String {
    let mut out = html.to_owned();
    for (path, url) in assets {
        for prefix in ["./assets/", "assets/"] {
            for (open, close) in [("\"", "\""), ("'", "'"), ("(", ")")] {
                out = out.replace(&format!("{open}{prefix}{path}{close}"), &format!("{open}{url}{close}"));
            }
        }
    }
    out
}

/// The head every card page starts with, before a byte of the page itself.
pub const PAGE_HEAD: &str = "<!doctype html>";

/// `html` behind [`PAGE_HEAD`], [`PAGE_POLICY`] and [`BRIDGE`], put at its
/// very start: nothing of the page is read to find a place (no comment,
/// doctype or `<head>` parsing, so no tokenizer edge such as `<!-->`,
/// `<!--->` or `--!>` can put markup before the policy). A leading byte order
/// mark is dropped. The page keeps standards mode (as html-view does); its
/// own doctype, after ours, is ignored; the parser opens the head for the
/// policy and the bridge and folds the page's own `<html>` in (its
/// attributes kept), while its `<head>` tag, once the head is open, is
/// dropped with its attributes.
pub fn with_bridge(html: &str) -> String {
    format!("{PAGE_HEAD}{PAGE_POLICY}{BRIDGE}{}", html.trim_start_matches('\u{feff}'))
}

/// Inline data as rows the app draws: `{columns, rows}` as given, an array
/// of objects by their keys, an object as name and value, anything else as
/// one column. `total` says how many rows there were, past
/// [`TABLE_ROWS_MOST`].
pub fn table_of(data: &Value) -> Value {
    let cell = |v: &Value| match v {
        Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null => v.clone(),
        other => json!(other.to_string()),
    };
    let name = |c: &Value| c.as_str().map(str::to_owned).unwrap_or_else(|| c.to_string());
    let (columns, rows): (Vec<String>, Vec<Vec<Value>>) = if let (Some(columns), Some(rows)) = (data.get("columns").and_then(Value::as_array), data.get("rows").and_then(Value::as_array)) {
        let columns: Vec<String> = columns.iter().map(name).collect();
        let rows = rows
            .iter()
            .map(|r| match r {
                Value::Array(cells) => cells.iter().map(cell).collect(),
                Value::Object(o) => columns.iter().map(|c| o.get(c).map(cell).unwrap_or(Value::Null)).collect(),
                other => vec![cell(other)],
            })
            .collect();
        (columns, rows)
    } else if let Some(items) = data.as_array().filter(|items| !items.is_empty() && items.iter().all(Value::is_object)) {
        let mut columns: Vec<String> = Vec::new();
        for key in items.iter().filter_map(Value::as_object).flat_map(|o| o.keys()) {
            if !columns.contains(key) {
                columns.push(key.clone());
            }
        }
        let rows = items.iter().map(|item| columns.iter().map(|c| item.get(c).map(cell).unwrap_or(Value::Null)).collect()).collect();
        (columns, rows)
    } else if let Some(o) = data.as_object() {
        (vec!["Name".into(), "Value".into()], o.iter().map(|(k, v)| vec![json!(k), cell(v)]).collect())
    } else if let Some(items) = data.as_array() {
        (vec!["Value".into()], items.iter().map(|v| vec![cell(v)]).collect())
    } else {
        (vec!["Value".into()], vec![vec![cell(data)]])
    };
    let total = rows.len();
    json!({ "columns": columns, "rows": rows.into_iter().take(TABLE_ROWS_MOST).collect::<Vec<_>>(), "total": total })
}

/// The In-app feed's card messages given each card's current view
/// (`card.view`): what the bubble draws, and its `version`, so the bubble
/// reads the card again when it moves on. A card no longer kept is
/// `{"gone": true}`.
pub async fn dress_feed(way: &WayIn, feed: &mut Value) {
    let Some(messages) = feed.get("messages").and_then(Value::as_array) else { return };
    if !messages.iter().any(|m| m.get("card").is_some()) {
        return;
    }
    let Ok(cards) = way.cards() else { return };
    let base = way.card_base(&cards).await;
    // The cards read off the runtime, at once; the feed dressed here.
    let ids: Vec<CardId> = messages.iter().filter_map(|m| m.pointer("/card/id").and_then(Value::as_str).and_then(|id| CardId::parse(id).ok())).collect();
    let read = match cards.blocking(move |store| ids.into_iter().map(|id| (store.get(&id), id)).collect::<Vec<_>>()).await {
        Ok(read) => read,
        Err(why) => return eprintln!("pill-hub: cards: the In-app chat's cards were not read: {why}"),
    };
    dress_with(&read, base.as_deref(), cards.now(), feed);
}

/// [`dress_feed`]'s work on cards already read (each with its id).
fn dress_with(read: &[(Result<Option<Card>, String>, CardId)], base: Option<&str>, now: Millis, feed: &mut Value) {
    let Some(messages) = feed.get_mut("messages").and_then(Value::as_array_mut) else { return };
    for message in messages.iter_mut() {
        let Some(id) = message.pointer("/card/id").and_then(Value::as_str).and_then(|id| CardId::parse(id).ok()) else { continue };
        match read.iter().find(|(_, of)| *of == id).map(|(got, _)| got) {
            Some(Ok(Some(card))) => message["card"]["view"] = json!(card.view(now, base)),
            Some(Ok(None)) => message["card"]["gone"] = json!(true),
            Some(Err(why)) => eprintln!("pill-hub: cards: {id} was not read for the In-app chat: {why}"),
            None => {}
        }
    }
}

/// [`dress_feed`]'s work, given the cards and the link base (read here, on
/// the caller's thread: tests).
#[cfg(test)]
pub(crate) fn dress(cards: &Cards, base: Option<&str>, now: Millis, feed: &mut Value) {
    let Some(messages) = feed.get("messages").and_then(Value::as_array) else { return };
    let read: Vec<_> = messages.iter().filter_map(|m| m.pointer("/card/id").and_then(Value::as_str).and_then(|id| CardId::parse(id).ok())).map(|id| (cards.store.get(&id), id)).collect();
    dress_with(&read, base, now, feed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_asset_named_in_quotes_or_url_is_put_in_and_nothing_else() {
        let html = r#"<img src="assets/a.png"><link href='./assets/s.css'><style>b{background:url(assets/a.png)}</style><a href="assets/a.png.bak">x</a><p>assets/a.png</p>"#;
        let out = inline_assets(html, &[("a.png".into(), "data:image/png;base64,AA".into()), ("s.css".into(), "data:text/css;base64,BB".into())]);
        assert!(out.contains(r#"<img src="data:image/png;base64,AA">"#), "{out}");
        assert!(out.contains("href='data:text/css;base64,BB'"), "{out}");
        assert!(out.contains("url(data:image/png;base64,AA)"), "{out}");
        assert!(out.contains(r#"href="assets/a.png.bak""#), "a longer name is another file: {out}");
        assert!(out.contains("<p>assets/a.png</p>"), "words are left alone: {out}");
    }

    #[test]
    fn the_bridge_goes_first_of_all() {
        let page = with_bridge("<!doctype html><html><HEAD lang=en><title>t</title></HEAD><body></body></html>");
        assert!(page.starts_with(&format!("{PAGE_HEAD}{PAGE_POLICY}<script>(function(){{var P=window.parent")), "our head, the policy, then the bridge: {page}");
        assert!(page.ends_with("<!doctype html><html><HEAD lang=en><title>t</title></HEAD><body></body></html>"), "the page as it was: {page}");
        assert_eq!(with_bridge("<p>hi</p>"), format!("{PAGE_HEAD}{PAGE_POLICY}{BRIDGE}<p>hi</p>"));
        // It posts only to its parent, and only an action or a height.
        assert!(BRIDGE.contains("pillCard:\"action\"") && BRIDGE.contains("pillCard:\"size\""));
        // Its height is its body's, watched on the body: never the frame's own (which would only ever grow).
        assert!(BRIDGE.contains("b.getBoundingClientRect().bottom") && BRIDGE.contains(".observe(document.body)"));
        assert!(!BRIDGE.contains(".observe(document.documentElement)"));
        assert!(!BRIDGE.contains("localStorage") && !BRIDGE.contains("document.cookie"));
    }

    #[test]
    fn inline_data_is_rows_in_every_shape_it_comes_in() {
        let given = table_of(&json!({ "columns": ["Month", "Revenue"], "rows": [["Jul", 41200], { "Month": "Aug", "Revenue": 43950 }] }));
        assert_eq!(given, json!({ "columns": ["Month", "Revenue"], "rows": [["Jul", 41200], ["Aug", 43950]], "total": 2 }));
        let objects = table_of(&json!([{ "a": 1 }, { "b": true, "a": 2 }]));
        assert_eq!(objects["columns"], json!(["a", "b"]));
        assert_eq!(objects["rows"], json!([[1, null], [2, true]]));
        let pairs = table_of(&json!({ "Net": "12.4k", "Margin": { "q": 1 } }));
        assert_eq!(pairs["columns"], json!(["Name", "Value"]));
        assert_eq!(pairs["rows"][0], json!(["Margin", "{\"q\":1}"]));
        let many = table_of(&json!({ "columns": ["n"], "rows": (0..600).map(|n| json!([n])).collect::<Vec<_>>() }));
        assert_eq!((many["rows"].as_array().unwrap().len(), many["total"].as_u64()), (TABLE_ROWS_MOST, Some(600)));
        assert_eq!(table_of(&json!(7))["rows"], json!([[7]]));
    }
}
