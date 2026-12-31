//! Cards on a line (`architecture/pill-link-cards` §5, PC-4).
//!
//! An agent sends a card on a channel as it sends one into the In-app chat:
//! its id (`crd_...`) in `channel_send`'s `attachments`. On any other line
//! the card goes one of two ways ([`pill_proto::cards::CardRoute`]):
//!
//! - **A native app card** (Photon's mini app, Sendblue's `app_card`): only
//!   where the line's plugin sends `card` parts and has a card app set
//!   (`card_app`), the recipient has not asked for links, and they have the
//!   app (`cards_app_installed`, `native_card`, or the member himself on
//!   his own line). Its bubble is the card's caption, cleaned of what
//!   iMessage's data detectors turn into a plain text bubble
//!   ([`super::card_layout`]); a locked or hidden-preview card's says only
//!   *Shared via Pill*. Each native send is kept ([`super::store::CardSend`])
//!   so a change to the card updates it in place ([`push_live`]), once its
//!   line is back where the change came while it was away ([`line_up`]).
//! - **Its `pill.link` URL**, in a message of its own, which every line
//!   shows with its rich preview: everywhere else, and whenever a native
//!   send is refused.
//!
//! Either way the card is the sender's own ([`super::reaches`]: a contact's
//! conversation its own alone), active, and a public link: a card kept in
//! Pill (`in_app_only`) is refused on a line, never made public by a send.

use pill_plugin::card_text::CardApp;
use pill_plugin::manifest::{Manifest, PartKind};
use pill_plugin::protocol::{code, CardLayout, CardPart, Part, RpcError, Send, SendState};
use pill_proto::cards::{Card, CardDelivery, CardOgMode, CardRoute, CardStatus, CardVisibility};
use pill_proto::{Actor, CardId, ChannelAddress, ContactChannel, Millis};

use super::http::{LOCKED_DESCRIPTION, LOCKED_TITLE};
use super::store::CardSend;
use super::{blocks, caller_of, card_layout, faces, reaches, CardText};
use crate::way_in::WayIn;

/// What a card shows once its link is turned off or runs out.
pub const ENDED_CAPTION: &str = "This card is no longer shared";

/// The cards a send names among its files (`crd_...`, each once, in
/// order), and the rest.
pub fn split_cards(files: &[String]) -> (Vec<CardId>, Vec<String>) {
    let mut cards: Vec<CardId> = Vec::new();
    let mut rest = Vec::new();
    for file in files {
        match CardId::parse(file.trim()) {
            Ok(id) if !cards.contains(&id) => cards.push(id),
            Ok(_) => {}
            Err(_) => rest.push(file.clone()),
        }
    }
    (cards, rest)
}

/// A card as it goes on a line: its public page and its bubble.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelCard {
    pub id: CardId,
    pub version: u32,
    pub title: String,
    pub url: String,
    pub layout: CardLayout,
}

impl ChannelCard {
    /// The card as a plugin's `card` part: live where the app is, and
    /// changing the card sent before as `update_of` where one is named.
    pub fn part(&self, update_of: Option<String>) -> Part {
        Part::card(CardPart { url: self.url.clone(), id: Some(self.id.to_string()), layout: self.layout.clone(), live: true, update_of })
    }

    /// What a send's previews say of it.
    pub fn preview(&self) -> String {
        format!("(card: {})", self.title)
    }
}

/// A card's bubble words: a locked card's say only that it is shared via
/// Pill and needs its password, one with its preview hidden only that it
/// is shared via Pill (as its link preview does); any other card's are
/// its caption, subcaption and summary.
pub fn bubble_of(card: &Card, now: Millis) -> Result<CardText, String> {
    if card.locked() {
        return Ok(CardText { caption: Some(LOCKED_TITLE.into()), subcaption: Some(LOCKED_DESCRIPTION.into()), summary: Some(LOCKED_TITLE.into()), ..CardText::default() });
    }
    if card.og_mode == CardOgMode::Minimal {
        return Ok(CardText { caption: Some(LOCKED_TITLE.into()), summary: Some(LOCKED_TITLE.into()), ..CardText::default() });
    }
    let (_, caption, subcaption, summary) = faces(&card.payload, now)?;
    Ok(CardText { caption: Some(caption), subcaption: Some(subcaption).filter(|s| !s.trim().is_empty()), summary, ..CardText::default() })
}

/// A card as it goes on a line from `base` (the hub's cards address), or
/// why it may not: it must be an active public link.
pub fn channel_card(card: &Card, base: &str, now: Millis) -> Result<ChannelCard, String> {
    match card.status(now) {
        CardStatus::Active => {}
        CardStatus::Revoked => return Err(format!("{} is turned off: make a new card to share it", card.id)),
        CardStatus::Expired => return Err(format!("{} has run out: give it a new expiry (`card_update` with `expires_in_days`) or make a new one", card.id)),
    }
    if blocks::stays(&card.payload) {
        return Err(format!("{} is a card of blocks, which stays in Pill for now: it has no pill.link page to send on a line, so answer in words, or make one with another `template` (`price`, `stat`, `compare`, `list`, `timeline`, `breakdown`)", card.id));
    }
    if card.visibility != CardVisibility::PublicLink {
        return Err(format!(
            "{} is kept in Pill (`in_app_only`): on a line a card goes by its pill.link, so make it a public link first (`card_update` with `visibility: public_link`), or answer in words",
            card.id
        ));
    }
    let url = card.view(now, Some(base)).url.ok_or_else(|| format!("{} has no public link", card.id))?;
    let text = card_layout(&bubble_of(card, now)?).ok_or_else(|| format!("{} has no caption its bubble can show", card.id))?;
    let layout = CardLayout {
        caption: text.caption,
        subcaption: text.subcaption,
        trailing_caption: text.trailing_caption,
        trailing_subcaption: text.trailing_subcaption,
        summary: text.summary,
        image_url: Some(format!("{url}/og.png")),
    };
    Ok(ChannelCard { id: card.id.clone(), version: card.version, title: card.payload.title().chars().take(120).collect(), url, layout })
}

/// What a card that is no longer shared becomes in place: its page (which
/// now says only that), and a bubble that says so.
fn ended_card(card: &Card, url: String) -> ChannelCard {
    let layout = CardLayout { caption: Some(ENDED_CAPTION.into()), summary: Some(ENDED_CAPTION.into()), ..CardLayout::default() };
    ChannelCard { id: card.id.clone(), version: card.version, title: ENDED_CAPTION.into(), url, layout }
}

/// Each card a send names, as it goes on a line: the sender's own (a
/// thread's; a contact's conversation its own alone), active, and public.
pub async fn for_channel(way: &WayIn, actor: &Actor, ids: &[CardId]) -> Result<Vec<ChannelCard>, String> {
    let Actor::Thread { thread } = actor else {
        return Err("only a thread sends its cards on a line".into());
    };
    let cards = way.cards()?;
    let caller = caller_of(way, thread).await?;
    let mut found = Vec::with_capacity(ids.len());
    for id in ids {
        let key = id.clone();
        let card = cards.blocking(move |store| store.get(&key)).await??.filter(|card| reaches(&caller, card)).ok_or_else(|| format!("{id} names no card of yours"))?;
        // A contact opted out of public cards sends none again (P2-1).
        if caller.contact && !caller.blanket && card.visibility == CardVisibility::PublicLink {
            return Err(super::CONTACT_PUBLIC_KEPT.into());
        }
        found.push(card);
    }
    let base = way.card_base(&cards).await.ok_or("pill.link is off, or this hub's card origin is not enabled: a card cannot go on a line yet, so answer in words")?;
    let now = cards.now();
    found.iter().map(|card| channel_card(card, &base, now)).collect()
}

/// What a line does with cards: whether its plugin sends `card` parts, and
/// whether it has a card app set, as its settings say over its manifest's
/// defaults (`pill_plugin::card_text::CardApp::of_settings`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineCards {
    pub sends_cards: bool,
    pub has_app: bool,
}

pub fn line_cards(manifest: Option<&Manifest>, settings: &pill_proto::ChannelSettings) -> LineCards {
    let Some(manifest) = manifest else { return LineCards::default() };
    let sends_cards = manifest.capabilities.send.contains(&PartKind::Card);
    let declared = manifest.settings.iter().find(|setting| setting.name == "card_app");
    let default = declared.and_then(|setting| setting.default.as_ref()).and_then(|value| value.as_str()).unwrap_or(pill_plugin::card_text::CARD_APP_OFF).to_owned();
    let setting = |name: &str| {
        let set = settings.adapter.get(name).and_then(|value| value.as_str()).map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
        set.or_else(|| manifest.settings.iter().find(|one| one.name == name && name != "card_app").and_then(|one| one.default.as_ref()).and_then(|value| value.as_str()).map(str::to_owned))
    };
    let has_app = sends_cards && CardApp::of_settings(setting, &default).is_ok_and(|app| app.is_some());
    LineCards { sends_cards, has_app }
}

/// How a card reaches whoever a send goes to on a line: their own way there
/// (`own`, their `ContactChannel`), the member himself (`to_member`).
pub fn delivery(line: LineCards, own: Option<&ContactChannel>, to_member: bool) -> CardDelivery {
    CardRoute {
        line_sends_cards: line.sends_cards,
        line_has_card_app: line.has_app,
        mode: own.and_then(|own| own.cards_mode),
        app_installed: own.and_then(|own| own.cards_app_installed),
        to_member,
    }
    .delivery()
}

/// The send a native card is on a line: to whom, in which conversation,
/// with a key of its own so one sent again never lands twice.
pub fn native_send(card: &ChannelCard, to: &ChannelAddress, key: String, update_of: Option<String>) -> Option<Send> {
    let target = crate::channels::target_of(to)?;
    Some(Send { conversation: crate::channels::conversation_to(to), idempotency_key: Some(key), ..Send::to(target, vec![card.part(update_of)]) })
}

/// Keeps a native send of a card, so a change to it updates it in place.
pub async fn sent_natively(way: &WayIn, card: &ChannelCard, channel: &str, to: &ChannelAddress, provider_id: &str) {
    if provider_id.trim().is_empty() {
        return;
    }
    let Ok(cards) = way.cards() else { return };
    let send = CardSend { card: card.id.clone(), channel: channel.to_owned(), kind: to.kind.clone(), address: to.address.clone(), provider_id: provider_id.trim().to_owned(), version: card.version, at: cards.now() };
    match cards.blocking(move |store| store.record_send(&send)).await {
        Ok(Ok(())) => {}
        Ok(Err(why)) | Err(why) => eprintln!("pill-hub: cards: a native send of {} was not kept for its updates: {why}", card.id),
    }
}

/// How long a card's changes are gathered before its lines are updated:
/// a burst of changes goes as one update, of the newest version.
pub const LIVE_GATHER: std::time::Duration = std::time::Duration::from_secs(2);

/// A card changed, turned off or run out: each native app card it went
/// out as is updated in place, best effort and off the caller's path
/// (PC-4 m3). Changes within [`LIVE_GATHER`] go as one update; one run a
/// card at a time, each reading the card as it is then, so a newer version
/// never lands before an older one; each recipient checked again before
/// it is written to (its line still on, the member or a contact there who
/// is not blocked). One the line can no longer update stays as it was; its
/// link still answers with what the card is now.
pub fn push_live(way: &WayIn, id: &CardId) {
    let (Ok(cards), Ok(runtime), Some(me)) = (way.cards(), tokio::runtime::Handle::try_current(), way.me.get().cloned()) else { return };
    if !cards.live_wanted(id) {
        return;
    }
    let id = id.clone();
    runtime.spawn(async move {
        tokio::time::sleep(LIVE_GATHER).await;
        let Some(way) = me.upgrade() else { return };
        let _one = cards.lock_live(&id).await;
        cards.live_started(&id);
        let held_back = push_live_now(&way, &id).await.unwrap_or_else(|why| {
            eprintln!("pill-hub: cards: {id} was not updated on its lines: {why}");
            None
        });
        let Some(said) = held_back else { return cards.live_unlimited(&id) };
        let after = match cards.live_limited(&id, said) {
            Next::Wait(after) => after,
            // The try that waits already takes this change with it.
            Next::Waits => return,
            Next::Stop => {
                eprintln!("pill-hub: cards: {id} was not updated on a line still, after {AGAIN_TRIES} more tries: left till it changes or the line comes back");
                return;
            }
        };
        // Nothing of the hub is held meanwhile.
        drop((_one, way, cards));
        tokio::time::sleep(after).await;
        if let Some(way) = me.upgrade() {
            if let Ok(cards) = way.cards() {
                cards.live_woke(&id);
            }
            push_live(&way, &id);
        }
    });
}

/// The least and the most one wait for a line's limit takes, and the most
/// tries in a row before the card is left till it changes or its line comes
/// back: a limit of a day's, or one held till people reply, outlasts them.
const AGAIN_LEAST: std::time::Duration = std::time::Duration::from_secs(1);
const AGAIN_MOST: std::time::Duration = std::time::Duration::from_secs(3_600);
pub(crate) const AGAIN_TRIES: u32 = 8;

/// How a card a line held back (its limit, or its provider failing or not
/// sure) stands: one wait at a time however
/// many of its changes were held back meanwhile, each longer than the last.
#[derive(Debug, Default)]
pub(crate) struct Again {
    /// The tries waited for since one was not held back.
    tries: u32,
    waiting: bool,
}

/// What comes after an update a line's limit held back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Try again after this long.
    Wait(std::time::Duration),
    /// A try waits already.
    Waits,
    /// Enough tries: none more by itself.
    Stop,
}

impl Again {
    /// Held back, the line saying to try again in `said`: that long the
    /// first time, twice as long each time after.
    pub(crate) fn limited(&mut self, said: std::time::Duration) -> Next {
        if self.waiting {
            return Next::Waits;
        }
        if self.tries >= AGAIN_TRIES {
            return Next::Stop;
        }
        let after = said.saturating_mul(1 << self.tries).clamp(AGAIN_LEAST, AGAIN_MOST);
        self.tries += 1;
        self.waiting = true;
        Next::Wait(after)
    }

    pub(crate) fn woke(&mut self) {
        self.waiting = false;
    }

    /// Not held back: counted from the start again. Whether a try waits
    /// still.
    pub(crate) fn unlimited(&mut self) -> bool {
        self.tries = 0;
        self.waiting
    }
}

/// The first wait for a change its provider may not have, or failed at.
const AGAIN_UNSURE: std::time::Duration = std::time::Duration::from_secs(30);
/// A plugin's call that had no answer in time (`pill_plugin::rpc`): the
/// change may have gone.
const NO_ANSWER: i64 = -32001;

/// When a line that did not take a change takes it again: over its limit, as
/// it says (`retry_after_ms`), else in a minute; its provider failing, or not
/// sure to have it, in [`AGAIN_UNSURE`]. A line that stays up has no other
/// sign to go by, and a card turned off no later change to go with. None for
/// any other refusal.
fn again_after(why: &RpcError) -> Option<std::time::Duration> {
    match why.code {
        code::RATE_LIMITED => {}
        code::PROVIDER | code::UNCERTAIN | NO_ANSWER => return Some(AGAIN_UNSURE),
        _ => return None,
    }
    let said = why.data.as_ref().and_then(|data| data.get("retry_after_ms")).and_then(serde_json::Value::as_u64).unwrap_or(60_000);
    Some(std::time::Duration::from_millis(said).clamp(AGAIN_LEAST, AGAIN_MOST))
}

/// A line is up again (started, or well after it was not): each card whose
/// native send there shows an older version than it has now, turned off
/// while the line was away above all, is updated in place ([`push_live`]).
/// With cards off, or pill.link, only what is no longer shared goes.
pub fn line_up(way: &WayIn, channel: &str) {
    let (Some(cards), Ok(runtime), Some(me)) = (way.cards_kept(), tokio::runtime::Handle::try_current(), way.me.get().cloned()) else { return };
    let channel = channel.to_owned();
    runtime.spawn(async move {
        let name = channel.clone();
        let behind = match cards.blocking(move |store| store.behind(&name)).await {
            Ok(Ok(behind)) => behind,
            Ok(Err(why)) | Err(why) => {
                eprintln!("pill-hub: cards: what {channel} missed was not read: {why}");
                return;
            }
        };
        let Some(way) = me.upgrade() else { return };
        for id in behind {
            push_live(&way, &id);
        }
    });
}

/// What a native card shows in place of what it did: the card as it is now
/// at `base`, or, kept in Pill again, turned off or run out, that it is no
/// longer shared (`address`: where its page was). None for a live card
/// where none may go out (`base`: cards or pill.link off): left as it was.
pub(super) fn shown_now(card: &Card, base: Option<&str>, address: &str, now: Millis) -> Option<ChannelCard> {
    let live = card.visibility == CardVisibility::PublicLink && card.status(now) == CardStatus::Active;
    let ended = |at: &str| ended_card(card, card.view(now, Some(at)).url.unwrap_or_else(|| format!("{at}/{}", card.token)));
    match base {
        Some(base) => Some(channel_card(card, base, now).unwrap_or_else(|_| ended(base))),
        None if live => None,
        None => Some(ended(address)),
    }
}

/// Updates a card's native sends to its version now; answers how long to
/// wait before trying again, where a line's limit held one back or its
/// provider is not sure to have one.
async fn push_live_now(way: &WayIn, id: &CardId) -> Result<Option<std::time::Duration>, String> {
    let cards = way.cards()?;
    let key = id.clone();
    let Some(card) = cards.blocking(move |store| store.get(&key)).await?? else { return Ok(None) };
    let key = id.clone();
    let sends = cards.blocking(move |store| store.sends(&key)).await??;
    let due: Vec<CardSend> = sends.into_iter().filter(|send| send.version < card.version).collect();
    if due.is_empty() {
        return Ok(None);
    }
    let Some(host) = way.channels.get().cloned() else { return Ok(None) };
    let mut again: Option<std::time::Duration> = None;
    let base = way.card_base(&cards).await.filter(|_| way.cards_enabled());
    let address = way.card_address(&cards).await.ok_or("this hub has no address at pill.link")?;
    let now = cards.now();
    let Some(shown) = shown_now(&card, base.as_deref(), &address, now) else { return Ok(None) };
    for send in due {
        let to = ChannelAddress { kind: send.kind.clone(), address: send.address.clone() };
        if !still_reached(way, &send.channel, &to).await {
            eprintln!("pill-hub: cards: {} on {} is no longer written to there: left as it was", card.id, send.channel);
            continue;
        }
        let key = format!("{}:v{}:{}", card.id, card.version, send.provider_id);
        let Some(update) = native_send(&shown, &to, key, Some(send.provider_id.clone())) else { continue };
        match host.send_full(&send.channel, update).await {
            // It may not show there: not kept as shown, and sent again with
            // the same key, which never lands it twice.
            Ok(sent) if sent.state == SendState::Uncertain => {
                eprintln!("pill-hub: cards: {} on {} may or may not have been updated in place: tried again", card.id, send.channel);
                again = again.into_iter().chain([AGAIN_UNSURE]).min();
            }
            Ok(_) => {
                let kept = CardSend { version: card.version, at: now, ..send.clone() };
                cards.blocking(move |store| store.record_send(&kept)).await??;
            }
            // Refused for good (the line keeps no session for it, or it is
            // not a card it may change): forgotten, never tried again (m3).
            // What passes keeps it: a line stopped or starting again is
            // told once it is back ([`line_up`]), one whose messages for
            // the minute are used up once it has room.
            Err(why) if why.is_final() => {
                eprintln!("pill-hub: cards: {} on {} can no longer be changed in place: {}", card.id, send.channel, why.message);
                let gone = send.clone();
                cards.blocking(move |store| store.forget_send(&gone)).await??;
            }
            Err(why) => {
                eprintln!("pill-hub: cards: {} on {} was not updated in place: {}", card.id, send.channel, why.message);
                again = again.into_iter().chain(again_after(&why)).min();
            }
        }
    }
    Ok(again)
}

/// Whether a card sent to `to` on `channel` may still be written to there:
/// the line is in the record and not paused, and `to` is the member's own
/// address on it or a contact's there who is not blocked.
async fn still_reached(way: &WayIn, channel: &str, to: &ChannelAddress) -> bool {
    let (channel, to) = (channel.to_owned(), to.clone());
    way.record
        .read(move |store| {
            let Some(line) = store.find::<pill_proto::Channel>(&channel)? else { return Ok(false) };
            if line.line.paused {
                return Ok(false);
            }
            Ok(may_reach(&line, &store.all::<pill_proto::Contact>()?, &store.all::<pill_proto::ChannelRule>()?, &to))
        })
        .await
        .unwrap_or(false)
}

/// Whether `to` on a line is the member's own address, or a contact's there
/// who is not blocked (by an address of any kind) and whom the member did
/// not switch the line off for (`channel.rule_set` with `on: false`).
fn may_reach(line: &pill_proto::Channel, contacts: &[pill_proto::Contact], rules: &[pill_proto::ChannelRule], to: &ChannelAddress) -> bool {
    if line.member_address.as_ref().is_some_and(|member| pill_proto::same_handle(member, to)) {
        return true;
    }
    let blocked = |contact: &pill_proto::Contact| {
        contact.tier() == pill_proto::Tier::Blocked && contact.addresses.iter().any(|at| at.channel == line.name && pill_proto::same_handle_text(&at.address, &to.address))
    };
    !contacts.iter().any(blocked) && contacts.iter().any(|contact| reached_at(contact, &line.name, to) && !switched_off(rules, &line.name, to, &contact.name))
}

/// Whether the member switched `channel` off for whoever is at `to` (by
/// their address or their name), as the record holds a send to them.
fn switched_off(rules: &[pill_proto::ChannelRule], channel: &str, to: &ChannelAddress, name: &str) -> bool {
    pill_proto::channel_rule_for(rules, channel, to, name).is_some_and(|rule| !rule.on)
}

/// Whether a contact has `to` as an address on `channel`, however it is
/// written.
fn reached_at(contact: &pill_proto::Contact, channel: &str, to: &ChannelAddress) -> bool {
    contact.addresses.iter().any(|at| at.channel == channel && pill_proto::same_handle(&ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() }, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sends_cards_are_split_from_its_files_each_once_in_order() {
        let a = "crd_01JD0000000000000000000001";
        let b = "crd_01JD0000000000000000000002";
        let files = vec![" att_01JD0000000000000000000001".to_owned(), a.to_owned(), "notes/plan.md".to_owned(), b.to_owned(), a.to_owned()];
        let (cards, rest) = split_cards(&files);
        assert_eq!(cards.iter().map(ToString::to_string).collect::<Vec<_>>(), [a, b]);
        assert_eq!(rest, [" att_01JD0000000000000000000001", "notes/plan.md"]);
    }

    /// The built-in iMessage lines declare no card app setting, so the app
    /// draws none (it draws every one a plugin declares) and cards go as
    /// links. A line that has one set still sends them natively: the
    /// settings are declared again once Pill's own card app is out.
    #[test]
    fn the_built_in_lines_declare_no_card_app_and_send_links() {
        let settings = |pairs: &[(&str, &str)]| pill_proto::ChannelSettings { adapter: pairs.iter().map(|(k, v)| ((*k).to_owned(), serde_json::json!(v))).collect(), ..Default::default() };
        let own = [("card_app", "custom"), ("card_app_name", "Pill Cards"), ("card_extension_bundle_id", "dev.pill.cards.MessagesExtension"), ("card_team_id", "ABCDE12345")];
        // Each path whole and literal, for RUNTIME_READS (pill-merge-train.mjs).
        for (plugin, path) in [
            ("photon", std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/photon/pill-plugin.json")),
            ("sendblue", std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/sendblue/pill-plugin.json")),
        ] {
            let said = std::fs::read_to_string(&path).unwrap();
            for never in ["card_", "card app", "iMessage cards"] {
                assert!(!said.contains(never), "{plugin}'s manifest names {never:?}");
            }
            let manifest: Manifest = serde_json::from_str(&said).unwrap();
            assert_eq!(line_cards(Some(&manifest), &settings(&[])), LineCards { sends_cards: true, has_app: false }, "{plugin}");
            assert!(line_cards(Some(&manifest), &settings(&own)).has_app, "{plugin}: one set is still read");
        }
    }

    #[test]
    fn a_live_update_goes_to_a_contact_still_at_that_address_on_that_line() {
        let contact: pill_proto::Contact = serde_json::from_value(serde_json::json!({
            "id": "ctc_01JD0000000000000000000002", "name": "Noor", "rev": 0, "created_rev": 0,
            "addresses": [{ "channel": "iMessage", "address": "+15550001", "kind": "phone" }],
        }))
        .unwrap();
        let at = |address: &str| ChannelAddress { kind: "phone".into(), address: address.into() };
        assert!(reached_at(&contact, "iMessage", &at("+15550001")));
        assert!(!reached_at(&contact, "iMessage", &at("+15550002")), "an address they no longer have");
        assert!(!reached_at(&contact, "Telegram", &at("+15550001")), "another line");
    }

    #[test]
    fn a_change_over_a_lines_limit_is_tried_again_when_it_says() {
        let limited = |data: Option<serde_json::Value>| RpcError { data, ..RpcError::new(code::RATE_LIMITED, "at most 5 messages a minute") };
        let secs = std::time::Duration::from_secs;
        assert_eq!(again_after(&limited(Some(serde_json::json!({ "retry_after_ms": 20_000 })))), Some(secs(20)));
        assert_eq!(again_after(&limited(Some(serde_json::json!({ "retry_after_ms": 1 })))), Some(AGAIN_LEAST), "never a tight loop");
        assert_eq!(again_after(&limited(Some(serde_json::json!({ "retry_after_ms": u64::MAX })))), Some(AGAIN_MOST));
        assert_eq!(again_after(&limited(None)), Some(secs(60)), "a line that does not say");
        for unsure in [code::PROVIDER, code::UNCERTAIN, NO_ANSWER] {
            assert_eq!(again_after(&RpcError::new(unsure, "it may not have gone")), Some(AGAIN_UNSURE));
        }
        assert_eq!(again_after(&RpcError::new(code::NOT_RUNNING, "not running")), None, "told as it comes back");
    }

    #[test]
    fn a_contact_switched_off_on_a_line_gets_no_live_update_there() {
        let rule = |on: bool, matches: &str| -> pill_proto::ChannelRule {
            serde_json::from_value(serde_json::json!({ "channel": "iMessage", "matches": matches, "on": on, "reply": "", "rev": 0, "created_rev": 0 })).unwrap()
        };
        let at = ChannelAddress { kind: "phone".into(), address: "+15550001".into() };
        assert!(switched_off(&[rule(false, "Noor")], "iMessage", &at, "Noor"), "by name");
        assert!(switched_off(&[rule(false, "+15550001")], "iMessage", &at, "Noor"), "by address");
        assert!(switched_off(&[rule(false, "+1 555-0001")], "iMessage", &at, "Noor"), "by address, written otherwise");
        assert!(!switched_off(&[rule(true, "Noor")], "iMessage", &at, "Noor"), "on");
        assert!(!switched_off(&[rule(false, "Noor")], "Telegram", &at, "Noor"), "another line");
    }

    /// A card is updated only for the member or a contact the line still
    /// reaches, their address matched as a handle is: never one blocked or
    /// switched off, nor a username spelled as the member's number.
    #[test]
    fn a_live_update_reaches_only_whom_the_line_does() {
        let line: pill_proto::Channel = serde_json::from_value(serde_json::json!({ "name": "Line", "kind": "channel", "member_address": { "kind": "phone", "address": "+15550000001" }, "rev": 1, "created_rev": 1 })).unwrap();
        let contact = |kind: &str, address: &str, tier: &str| -> pill_proto::Contact {
            serde_json::from_value(serde_json::json!({
                "id": "ctc_01JD00000000000000000000E1", "name": "Noor", "addresses": [{ "channel": "Line", "address": address, "kind": kind }],
                "access": { "tier": tier, "caps": pill_proto::Capabilities::default() }, "rev": 1, "created_rev": 1
            }))
            .unwrap()
        };
        let off: pill_proto::ChannelRule = serde_json::from_value(serde_json::json!({ "channel": "Line", "matches": "+1 555 000 0002", "on": false, "rev": 1, "created_rev": 1 })).unwrap();
        let to = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
        let noor = [contact("phone", "+1 (555) 000-0002", "trusted")];
        assert!(may_reach(&line, &[], &[], &to("phone", "+1 555 000 0001")), "the member, however it is written");
        assert!(!may_reach(&line, &[], &[], &to("username", "+15550000001")), "a username spelled as the member's number");
        assert!(may_reach(&line, &noor, &[], &to("phone", "+15550000002")), "a contact, however it is written");
        assert!(!may_reach(&line, &noor, &[off], &to("phone", "+15550000002")), "switched off");
        assert!(!may_reach(&line, &[contact("phone", "+15550000002", "blocked")], &[], &to("phone", "+15550000002")), "blocked");
        assert!(!may_reach(&line, &[contact("username", "+15550000002", "blocked"), noor[0].clone()], &[], &to("phone", "+15550000002")), "blocked under another kind");
        assert!(!may_reach(&line, &noor, &[], &to("phone", "+15550000003")), "no one there");
    }
}
