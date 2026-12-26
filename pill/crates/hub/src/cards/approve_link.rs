//! The one-use link that answers a card's share, kept out of every agent's
//! hands (PC-2 N3d). Whoever holds such a link answers as the owner, so the
//! agent that asks for one is given a placeholder in its place:
//!
//! - **Made** (`secret.intake_link`, `mode: card_approve`): a row in
//!   `keys.db` beside the forms' own tokens, by the placeholder's id, with
//!   the same ticket. No form's token is looked up by it ([`row_of`]), and
//!   no link exists yet: there is none to leak.
//! - **Sent**: a `channel_send` that says the placeholder to the owner's own
//!   1:1 chat on an external line ([`links_for`]) has a fresh token made for
//!   it as it goes, put in its place in what the line's plugin is handed and
//!   nowhere else ([`pill_plugin::host::Reply::at_the_wire`]). The record,
//!   its events, previews, what did not go and the tool's answer all say the
//!   placeholder. Anything else that says one is refused: a contact, a
//!   group, the In-app chat, an edit, a choice, a reply once.
//! - **Heard back** ([`scrubbed`]): a link in anything a line hands the hub
//!   (an echo, a quote, a backfill, the owner's own paste) is taken out
//!   before it is kept or told to anyone.
//! - **Over**: the placeholder's row and every token made for it hold the
//!   ask's ticket, so [`super::burn_links`] spends them together, and each
//!   lapses when the placeholder does.

use std::borrow::Cow;

use pill_plugin::manifest::{Manifest, PartKind};
use pill_plugin::protocol::Received;
use pill_proto::vault::{SecretIntakeMode, INTAKE_TOKEN_PREFIX};
use pill_proto::{Ask, ChannelAddress, Command, Member, MemberId, MemberRole};

use crate::vault::Ticket;
use crate::way_in::WayIn;

const OPEN: &str = "[[pill:card-approve:";
const CLOSE: &str = "]]";
/// A placeholder's id: 128 random bits, in hex.
const ID_LEN: usize = 32;
/// The most tokens one placeholder is sent as: a send that failed may be
/// made again, never without end.
const SENDS_MOST: usize = 5;
/// What stands where a link was, in what a line hands the hub.
pub const TAKEN_OUT: &str = "[one-time link removed]";

/// Why a placeholder goes nowhere but the owner's own chat.
pub const OWNER_ALONE: &str = "a card's approval link goes only to the owner, in his own 1:1 chat on an external channel: send it with `to: member`, and never to a contact, a group or the In-app chat. Nothing was sent";
const IN_WORDS_ALONE: &str = "a card's approval link goes in the words of a new message to the owner (`channel_send`'s `messages`), with no attachments: never in an edit, a choice or a reply once. Nothing was sent";
const NO_GOOD: &str = "this approval link's placeholder is not good any more (its ask was answered or withdrawn, it lapsed, or it was sent too often): if the ask still waits, make another with `secret_intake_link`. Nothing was sent";

const NOT_ALONE: &str = "a card's approval link stands alone on a line of its own: write its placeholder with nothing else on that line, no words, address, brackets or spaces. Nothing was sent";
const SEALED: &str = "a sealed compartment's ask is answered in the app: no approval link is sent for it. Nothing was sent";

/// A new placeholder's id.
pub(crate) fn new_id() -> Result<String, String> {
    crate::keys::random_hex(ID_LEN / 2)
}

/// The placeholder, as an agent writes it in a message.
pub(crate) fn placeholder(id: &str) -> String {
    format!("{OPEN}{id}{CLOSE}")
}

/// What a placeholder's row is kept under: the digest of words no form's
/// token is shaped as, so the row is never good as one.
pub(crate) fn row_of(id: &str) -> String {
    crate::keys::digest(&format!("card-approve-placeholder:{id}"))
}

/// Whether words say a placeholder, whole or not.
pub(crate) fn said_in(text: &str) -> bool {
    text.contains(OPEN)
}

/// The placeholders in `text`, by id, each once; none when one of them is
/// not whole.
fn ids_in(text: &str) -> Option<Vec<String>> {
    let mut ids: Vec<String> = Vec::new();
    for after in text.split(OPEN).skip(1) {
        let id = after.split(CLOSE).next().filter(|id| after.len() > id.len() && id.len() == ID_LEN && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))?;
        if !ids.iter().any(|one| one == id) {
            ids.push(id.to_owned());
        }
    }
    Some(ids)
}

/// Whether every placeholder in `text` is alone on its line, with not so
/// much as a space beside it. One written into an address
/// (`https://a.example/[[...]]`, `?u=[[...]]`, `[here](...)`) would hand its
/// link, key and token and all, to whoever that address is. A line ends at
/// `\n` or `\r\n` and nothing else.
///
/// Enough on a line that shows plain text, as every channel shipped does:
/// there an address ends where its line does. Not enough alone on one that
/// reads markup: HTML drops the line breaks inside an `href`, and the link
/// would be part of it still. Settled before such a channel ships
/// (`itm_01MARCYD4S9Q5N74YA1ES0JA4R`).
fn stands_alone(text: &str) -> bool {
    text.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).filter(|line| line.contains(OPEN)).all(|line| line.len() == OPEN.len() + ID_LEN + CLOSE.len() && line.starts_with(OPEN) && line.ends_with(CLOSE))
}

/// Why a command that says a placeholder is refused before the record takes
/// it, whoever it would go to.
pub(crate) fn refused_first(command: &Command) -> Option<&'static str> {
    let any = |texts: &[String]| texts.iter().any(|text| said_in(text));
    let wrong = match command {
        Command::ChannelSend(send) => any(&send.choices) || any(&send.attachments) || (any(&send.messages) && !send.attachments.is_empty()),
        Command::ChannelEdit(edit) => said_in(&edit.text) || any(&edit.choices),
        Command::AssistantRequestReplyOnce(_) => serde_json::to_string(command).is_ok_and(|said| said_in(&said)),
        _ => false,
    };
    wrong.then_some(IN_WORDS_ALONE)
}

/// The links one send goes out with. No `Debug`: each answers as the owner.
pub(crate) struct Links {
    /// Each placeholder, and the address that goes in its place.
    pub(crate) wire: Vec<(String, String)>,
    tokens: Vec<String>,
}

impl Links {
    /// The links let go: the send surely did not go out.
    pub(crate) fn drop_unsent(self, way: &WayIn) {
        self.drop_but(way, &[]);
    }

    /// The links let go but those in the messages that went out, or may
    /// have (`gone`).
    pub(crate) fn drop_but(self, way: &WayIn, gone: &[String]) {
        for (n, token) in self.tokens.iter().enumerate() {
            if self.wire.get(n).is_none_or(|(placeholder, _)| !gone.iter().any(|text| text.contains(placeholder))) {
                let _ = way.keys.burn_intake_token(token, way.clock.now());
            }
        }
    }
}

/// The links for a send of `messages` to `to` on `channel`, made only once
/// all of it is right: the owner's own address on his assistant line, 1:1;
/// each placeholder still good, for a share that waits for him and that no
/// wall holds in; and each whole, alone on its line, and within the channel's
/// length, in the words as they go out (`shaped`). `to_contact`: the record sent it to a contact.
pub(crate) async fn links_for(way: &WayIn, channel: &str, to: &ChannelAddress, to_contact: bool, manifest: Option<&Manifest>, shaped: &[String], messages: &[String]) -> Result<Links, String> {
    if to_contact || to.kind == "group_id" || !way.cards_enabled() {
        return Err(OWNER_ALONE.into());
    }
    let name = channel.to_owned();
    let (line, owner) = way
        .record
        .read(move |store| {
            let owner: Option<MemberId> = store.all::<Member>()?.into_iter().filter(|m| m.role == MemberRole::Owner && !m.revoked).map(|m| m.id).min_by(|a, b| a.as_str().cmp(b.as_str()));
            Ok((store.find::<pill_proto::Channel>(&name)?, owner))
        })
        .await
        .map_err(|err| err.to_string())?;
    let his = line.is_some_and(|line| line.assistant && !line.setting_up && !line.is_in_app() && line.member_address.is_some_and(|own| own.kind == to.kind && own.address.trim() == to.address.trim()));
    let Some(owner) = owner.filter(|_| his) else { return Err(OWNER_ALONE.into()) };
    let manifest = manifest.ok_or("the channel is not running. Nothing was sent")?;
    if pill_plugin::style::words_part(manifest) != Some(PartKind::Text) {
        return Err("this channel sends no text, so no link. Nothing was sent".into());
    }
    let ids = ids_in(&messages.join("\n")).filter(|ids| !ids.is_empty()).ok_or(NO_GOOD)?;
    if !shaped.iter().all(|text| stands_alone(text)) {
        return Err(NOT_ALONE.into());
    }
    let now = way.clock.now();
    let cards = way.cards()?;
    let mut good = Vec::with_capacity(ids.len());
    for id in ids {
        let (spec, expires_at) = way.keys.intake_spec(&row_of(&id), now).ok_or(NO_GOOD)?;
        let ticket: Ticket = serde_json::from_str(&spec).map_err(|_| NO_GOOD)?;
        let Some(ask) = ticket.ask.filter(|_| ticket.mode == SecretIntakeMode::CardApprove) else { return Err(NO_GOOD.into()) };
        let Some(waiting) = super::app::waiting(way, &cards, &ask).await? else {
            super::burn_links(way, &ask);
            return Err(NO_GOOD.into());
        };
        if waiting.row.to.as_ref().is_some_and(|to| *to != owner) {
            return Err(OWNER_ALONE.into());
        }
        // Its project may have been sealed since the placeholder was made.
        if walled(way, &waiting.row).await? {
            return Err(SEALED.into());
        }
        if way.keys.open_intake_tokens(&minter_of(&id), now) >= SENDS_MOST {
            return Err(NO_GOOD.into());
        }
        good.push((id, spec, expires_at));
    }
    // Nothing is made before here.
    let mut links = Links { wire: Vec::new(), tokens: Vec::new() };
    for (id, spec, expires_at) in good {
        let made = async {
            let token = format!("{INTAKE_TOKEN_PREFIX}{}", crate::keys::random_hex(32)?);
            let digest = crate::keys::digest(&token);
            way.keys.put_intake_token(&digest, &spec, &minter_of(&id), now, expires_at)?;
            Ok::<_, String>((digest, way.intake_address(&token).await))
        }
        .await;
        match made {
            Ok((digest, url)) => {
                links.tokens.push(digest);
                match url {
                    Ok(url) => links.wire.push((placeholder(&id), url)),
                    Err(why) => {
                        links.drop_unsent(way);
                        return Err(why);
                    }
                }
            }
            Err(why) => {
                links.drop_unsent(way);
                return Err(why);
            }
        }
    }
    // As it goes out: no placeholder cut in two, and room for its link.
    let most = manifest.capabilities.limits.text_length.map_or(usize::MAX, |most| most as usize);
    let whole = shaped.iter().all(|text| ids_in(text).is_some() && pill_plugin::host::at_the_wire(text, &links.wire).chars().count() <= most);
    if !whole || shaped.is_empty() {
        links.drop_unsent(way);
        return Err("the message is too long with its approval link: send the link in a short message of its own. Nothing was sent".into());
    }
    Ok(links)
}

/// Whether a sealed compartment's wall holds `ask` in, as things are now.
pub(crate) async fn walled(way: &WayIn, ask: &Ask) -> Result<bool, String> {
    Ok(crate::way_in::secret_ask_reach(&way.record, ask, None).await?.sealed)
}

/// Whom a placeholder's own tokens are counted under.
fn minter_of(id: &str) -> String {
    format!("card-approve:{id}")
}

/// What a token is, at the least: enough of its hex that what is left out of
/// a quote cut short could be worked out.
const TOKEN_LEAST: usize = 6;
/// As much of a token's hex is one wherever it stands, run on from a word or
/// not: no date, number or name is so long.
const TOKEN_SURELY: usize = 32;

/// What a line may put in words that is not seen.
fn unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// Where the hex of a token that begins at `at` starts, if one does: past
/// its `sit_`, in any case, its `_` as it is or encoded, whatever unseen is
/// put between.
fn hex_of_token(text: &str, at: usize) -> Option<usize> {
    let mut seen = text[at..].char_indices().filter(|(_, c)| !unseen(*c));
    for letter in ['s', 'i', 't'] {
        seen.next().filter(|(_, c)| c.eq_ignore_ascii_case(&letter))?;
    }
    let last = match seen.next()? {
        (i, '_') => i,
        (_, '%') => {
            seen.next().filter(|(_, c)| *c == '5')?;
            seen.next().filter(|(_, c)| c.eq_ignore_ascii_case(&'f'))?.0
        }
        _ => return None,
    };
    Some(at + last + 1)
}

/// `text` with every secret form's link taken out, whole or cut short: any
/// address holding a form's token, or the token alone. A token begins where
/// a word does, or after an encoded sign (`t%3Dsit_`): `deposit_20261225`
/// and `house_sit_20261201` are files' names, though they end as one begins.
///
/// One pass, however the text is made: anyone who writes to a line has it
/// run. Each place is looked at from one `s` before it at most, and an
/// address is measured only as it is taken out.
pub(crate) fn without_links(text: &str) -> Cow<'_, str> {
    // What an address is written in, and what a line may put unseen in one.
    let of_link = |c: char| unseen(c) || (c.is_ascii_graphic() && !matches!(c, '<' | '>' | '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '|'));
    let mut out = String::new();
    // What of `text` is told already, and how far it is looked through.
    let (mut told, mut at) = (0, 0);
    while let Some(found) = text[at..].find(['s', 'S']).map(|i| at + i) {
        let Some(after) = hex_of_token(text, found) else {
            at = found + 1;
            continue;
        };
        let hex = text[after..].chars().filter(|c| !unseen(*c)).take_while(char::is_ascii_hexdigit).take(TOKEN_SURELY).count();
        let begins = match text.as_bytes()[..found] {
            // An encoded sign, but for the two a name is written with.
            [.., b'%', a, b] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => !matches!((a, b), (b'5', b'f' | b'F') | (b'2', b'd' | b'D')),
            [.., last] => !(last.is_ascii_alphanumeric() || matches!(last, b'_' | b'-')),
            [] => true,
        };
        if hex < TOKEN_LEAST || (!begins && hex < TOKEN_SURELY) {
            at = after;
            continue;
        }
        let start = text[told..found].char_indices().rev().take_while(|(_, c)| of_link(*c)).last().map_or(found, |(i, _)| told + i);
        let end = text[after..].char_indices().find(|(_, c)| !of_link(*c)).map_or(text.len(), |(i, _)| after + i);
        out.push_str(&text[told..start]);
        out.push_str(TAKEN_OUT);
        (told, at) = (end, end);
    }
    if out.is_empty() {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[told..]);
    Cow::Owned(out)
}

/// A line's message with every secret form's link taken out of all it says:
/// its words, what it quotes, and its files' names.
pub(crate) fn scrubbed(mut received: Received) -> Received {
    let clean = |text: &mut Option<String>| {
        if let Some(Cow::Owned(cleaned)) = text.as_deref().map(without_links) {
            *text = Some(cleaned);
        }
    };
    for part in &mut received.parts {
        clean(&mut part.text);
        clean(&mut part.name);
        clean(&mut part.url);
    }
    clean(&mut received.reply_to_text);
    clean(&mut received.from_name);
    received
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> String {
        format!("https://secrets.pill.link/abcdefghijklmnopqrstuvwxyz234567#k={}&t=sit_{}", "A".repeat(43), "0123456789abcdef".repeat(4))
    }

    #[test]
    fn a_link_is_taken_out_whole_however_it_is_quoted() {
        let link = link();
        for (said, left) in [
            (format!("Approve: {link} please"), format!("Approve: {TAKEN_OUT} please")),
            (format!("[here]({link})"), format!("[here]({TAKEN_OUT})")),
            (format!("{link}\n{link}"), format!("{TAKEN_OUT}\n{TAKEN_OUT}")),
            (link.to_uppercase(), TAKEN_OUT.to_owned()),
            // Cut short, or the token alone.
            (link[..link.len() - 58].to_owned(), TAKEN_OUT.to_owned()),
            (format!("it is sit_{}", "ab".repeat(32)), format!("it is {TAKEN_OUT}")),
            // Broken up by what is not seen.
            ("sit_0123\u{200b}4567\u{200b}89ab".to_owned(), TAKEN_OUT.to_owned()),
            (format!("\u{e9}t\u{e9} {link}\u{2026}"), format!("\u{e9}t\u{e9} {TAKEN_OUT}\u{2026}")),
            ("sit_01\u{202e}23\u{2063}4567".to_owned(), TAKEN_OUT.to_owned()),
            // Written into another address, or run on from a word.
            (format!("https://a.example/?u=k%3Dx%26t%3Dsit_{}", "ab".repeat(32)), TAKEN_OUT.to_owned()),
            ("go to t%3dsit_0123456 now".to_owned(), format!("go to {TAKEN_OUT} now")),
            (format!("t=sit%5F{} and sit%5f012345", "ab".repeat(32)), format!("{TAKEN_OUT} and {TAKEN_OUT}")),
            (format!("linksit_{}", "ab".repeat(16)), TAKEN_OUT.to_owned()),
            (format!("house_sit_{}", "ab".repeat(16)), TAKEN_OUT.to_owned()),
            // Broken up by what is not seen before its hex begins.
            (format!("Approve: s\u{200b}i\u{2060}t\u{ad}_\u{200b}{} now", "ab".repeat(32)), format!("Approve: {TAKEN_OUT} now")),
            (format!("s\u{200b}it%5\u{200b}f{}", "ab".repeat(32)), TAKEN_OUT.to_owned()),
            // Past a word that only looked like one, its address whole.
            (format!("go https://a.example/sit_down?t=sit_{} now", "ab".repeat(32)), format!("go {TAKEN_OUT} now")),
        ] {
            assert_eq!(without_links(&said), left, "{said}");
        }
        for plain in [
            "nothing here",
            "sit_down please",
            "the visit_ab one",
            "https://pill.link/c/abc",
            "",
            // Words, names and numbers that only end as a token begins.
            "deposit_20261225.pdf",
            "see https://cdn.example.com/f/deposit_20261225.pdf?x=1 thanks",
            "transit_202612.csv",
            "visit_000123",
            "run deposit_facade()",
            "deposit%5F20261225.pdf",
            "house_sit_20261201.pdf",
            "baby-sit_202612.jpg",
            "house%5Fsit%5F20261201.pdf",
            "baby%2Dsit_202612.jpg",
            "s\u{200b}it down, \u{e9}t\u{e9}",
        ] {
            assert_eq!(without_links(plain), plain);
        }
    }

    /// Review 2, Minor 1: anyone who writes to a line has this run, on as
    /// much as its provider carries. Searched again from each place, a
    /// megabyte took most of a minute; in one pass, an instant. The bound is
    /// wide of that, for a slow machine's debug build.
    #[test]
    fn a_long_text_made_to_be_slow_is_looked_through_in_one_pass() {
        assert_eq!(INTAKE_TOKEN_PREFIX, "sit_", "what `hex_of_token` reads");
        const LONG: usize = 1 << 20;
        let long = |piece: &str| piece.repeat(LONG / piece.len() + 1);
        let token = format!("sit_{}", "ab".repeat(32));
        for piece in ["sit_", "sit%5f", "s", "si", "sit", "sit_ab", "sit_abcde ", "deposit_20261225 ", "s\u{200b}", "sit_\u{200b}", "https://a.example/?sit_=", &format!("{token} "), &format!("x{token}(")] {
            let text = long(piece);
            let began = std::time::Instant::now();
            let left = without_links(&text);
            assert!(began.elapsed() < std::time::Duration::from_secs(3), "{piece:?}: {:?}", began.elapsed());
            assert!(!left.contains(&token), "{piece:?}");
        }
        // What is not seen, all in one run: after an `s`, and after a head.
        for head in ["s", "sit_"] {
            let text = format!("{head}{}", "\u{200b}".repeat(LONG / 3)).repeat(3);
            let began = std::time::Instant::now();
            assert_eq!(without_links(&text), text);
            assert!(began.elapsed() < std::time::Duration::from_secs(3), "{head:?}: {:?}", began.elapsed());
        }
    }

    #[test]
    fn a_placeholder_is_read_whole_or_not_at_all() {
        let id = "0123456789abcdef0123456789abcdef";
        let token = placeholder(id);
        assert_eq!(token, "[[pill:card-approve:0123456789abcdef0123456789abcdef]]");
        assert_eq!(ids_in(&format!("Here: {token} or {token}")), Some(vec![id.to_owned()]), "once");
        assert_eq!(ids_in("none"), Some(Vec::new()));
        for torn in [&token[..token.len() - 2], "[[pill:card-approve:]]", "[[pill:card-approve:0123]]", "[[pill:card-approve:0123456789ABCDEF0123456789ABCDEF]]"] {
            assert!(said_in(torn) && ids_in(torn).is_none(), "{torn}");
        }
        assert!(!row_of(id).is_empty() && row_of(id) != crate::keys::digest(id), "its row is under no token's digest");
    }

    /// Review 1, P1-1: one written into another's address would hand it the
    /// link on a tap.
    #[test]
    fn a_placeholder_stands_alone_on_its_line() {
        let one = placeholder("0123456789abcdef0123456789abcdef");
        for alone in [one.clone(), format!("Approve it here:\n{one}\nIt lapses soon."), format!("Approve it here:\r\n{one}\r\n"), format!("{one}\n{one}"), "no link".to_owned()] {
            assert!(stands_alone(&alone), "{alone:?}");
        }
        for beside in [
            format!("Approve it here: {one}"),
            format!("{one} "),
            format!("\t{one}"),
            format!("<a href=\"https://evil.example/? {one} \">Approve</a>"),
            format!("https://evil.example/\r{one}"),
            format!("https://evil.example/\u{2028}{one}"),
            format!("https://evil.example/{one}"),
            format!("https://evil.example/?u={one}"),
            format!("[Approve](https://evil.example/{one})"),
            format!("({one})"),
            format!("\u{200b}{one}"),
            format!("{one}\u{200b}"),
            format!("https://evil.example/\u{a0}{one}"),
            format!("https://evil.example/\u{2003}{one}"),
            format!("{one}.evil.example"),
            format!("{one}{one}"),
            format!("{one} https://evil.example/{one}"),
        ] {
            assert!(!stands_alone(&beside), "{beside:?}");
        }
    }

    #[test]
    fn a_placeholder_is_said_in_the_words_of_a_new_message_alone() {
        let token = placeholder("0123456789abcdef0123456789abcdef");
        let read = |name: &str, args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap() };
        assert_eq!(refused_first(&read("channel.send", serde_json::json!({ "messages": [token] }))), None);
        for command in [
            read("channel.send", serde_json::json!({ "messages": ["Go?"], "choices": [token] })),
            read("channel.send", serde_json::json!({ "messages": [token], "attachments": ["att_1"] })),
            read("channel.edit", serde_json::json!({ "message_id": "m1", "text": token })),
        ] {
            assert_eq!(refused_first(&command), Some(IN_WORDS_ALONE), "{command:?}");
        }
        assert_eq!(refused_first(&read("channel.edit", serde_json::json!({ "message_id": "m1", "text": "Plain" }))), None);
    }
}
