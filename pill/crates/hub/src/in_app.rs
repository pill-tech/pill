//! The In-app channel (`dev.pill.inapp`), the hub's part.
//!
//! Built into the hub itself: installed on every start as what pill.dev
//! ships ([`install`]), offered in the channels' catalog with its own words
//! and mark ([`dress_catalog`]), and never run as a package beside the hub
//! (`RecordBook::channels` passes it by). Nothing it carries leaves the
//! hub: what the assistant sends there is done in process, each message
//! given an id of its own ([`sent_ids`]), and the member's own messages
//! come in by `channel.in_app_send`. The chat reads it all back in one read
//! ([`feed`], `channel.in_app_feed`), live on the assistant thread's row.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use pill_proto::command::{Command, HealthChecked, PluginInstall};
use pill_proto::reads::{ChannelInAppFeedArgs, IN_APP_FEED_MOST};
use pill_proto::{
    AttachmentId, Audience, Cause, Channel, Event, EventKind, HealthState, Member, MemberId, Millis, Needs, PluginOffers, PluginPermissions, PluginSource, RowKind, RowRef, Thread, ThreadState, Workspace, IN_APP_PLUGIN_ID,
    WORKSPACE_KEY,
};
use pill_record::{RecordStore, SqliteStore};
use serde_json::{json, Value};

use crate::record::Record;

/// The name the In-app channel is offered and added under.
pub const NAME: &str = "In-app";
/// What the catalog says of it.
pub const SUMMARY: &str = "Text your assistant right inside Pill.";
/// Its version: what it offers changes with the hub, never apart from it.
const VERSION: &str = "1.0.0";
/// Where its package is: in the hub's own process.
pub const PACKAGE: &str = "in-process://dev.pill.inapp";
/// Its mark, a speech bubble in the current colour: the icon system's
/// `ui/threads`, exactly as drawn (assets/brand/icon-system).
pub const ICON_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 4h6a6 6 0 0 1 6 6v1a6 6 0 0 1-6 6H9.5L5.7 20.1A.7.7 0 0 1 4.5 19.6V15a6 6 0 0 1-1.5-4v-1A6 6 0 0 1 9 4Z"/><rect fill="currentColor" stroke="none" x="8" y="8.5" width="8" height="4" rx="2"/></svg>"#;
/// The prefix of every message id on it.
pub const ID_PREFIX: &str = "inapp_";

/// Whether a channel's name is one on the In-app plugin, as the record
/// keeps it now.
pub async fn is_channel(record: &Record, channel: &str) -> bool {
    let name = channel.trim().to_owned();
    record.read(move |store| store.find::<Channel>(&name)).await.ok().flatten().is_some_and(|row| row.is_in_app())
}

/// What it offers: only the member's own line, at his own address, with
/// tapbacks, typing, read receipts, replies, edits and messages taken
/// back; text, pictures and files.
pub fn offers() -> PluginOffers {
    let strings = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
    PluginOffers {
        audience: Audience::SelfOnly,
        addresses: strings(&["user_id"]),
        voices: false,
        direct_features: strings(&["reaction", "typing", "read_receipt", "reply_to", "edit", "delete"]),
        group_features: Vec::new(),
        send_parts: strings(&["text", "image", "file", "reaction", "typing", "read_receipt"]),
    }
}

/// Its install, as what pill.dev ships: the hash stands for what it
/// offers at this version, so a hub that offers more brings the row up to
/// date (`channels::built_in_id`).
pub fn install() -> PluginInstall {
    use sha2::Digest;
    let offers = offers();
    let described = json!({ "id": IN_APP_PLUGIN_ID, "name": NAME, "version": VERSION, "package": PACKAGE, "offers": offers });
    let digest = pill_plugin::hex(&sha2::Sha256::digest(described.to_string().as_bytes()));
    PluginInstall {
        id: IN_APP_PLUGIN_ID.to_owned(),
        name: NAME.to_owned(),
        version: VERSION.to_owned(),
        kind: "channel".to_owned(),
        manifest_hash: format!("sha256:{digest}"),
        source: PluginSource::BuiltIn,
        package: PACKAGE.to_owned(),
        permissions: PluginPermissions::default(),
        offers,
    }
}

/// Installs it, or brings it to this hub's version; and says every In-app
/// channel is up, as one with nothing to sign in to always is.
pub async fn install_built_in(record: &Record) -> Result<(), String> {
    let install = install();
    record.hub(crate::channels::built_in_id(&install), Command::HubPluginBuiltIn(install)).await.map_err(|err| err.to_string())?;
    let channels = record.read(|store| store.all::<Channel>()).await.map_err(|err| err.to_string())?;
    for channel in channels.iter().filter(|channel| channel.is_in_app()) {
        healthy(record, &channel.name).await;
    }
    Ok(())
}

/// Says an In-app channel is up: nothing outside it can be down.
pub async fn healthy(record: &Record, channel: &str) {
    let command = Command::HubHealthChecked(HealthChecked { of: Needs::Channel { channel: channel.to_owned() }, state: HealthState::Good, reason: "ok".to_owned(), next_check_at: None, tier: None, error_kind: None });
    // Once each time: the record answers an id it took before with its
    // first result, so a channel added again (or a hub started again) is
    // said up again.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let id = format!("in-app-health:{}:{now}", crate::channels::path_part(channel));
    if let Err(why) = record.hub(id, command).await {
        eprintln!("pill-hub: channel {channel}'s health was not kept: {why}");
    }
}

/// Its catalog entry, given what a package's manifest would have said:
/// its summary and mark, no sign-in, no pairing and no setup steps.
pub fn dress_catalog(entry: &mut Value) {
    entry["summary"] = json!(SUMMARY);
    entry["icon_svg"] = json!(ICON_SVG);
    entry["auth"] = json!([]);
    entry["settings"] = json!([]);
    entry["setup_steps"] = json!([]);
    entry["tips"] = json!([]);
    entry["features"] = json!(["reactions", "typing", "read_receipts", "replies"]);
    entry["pairing"] = json!({ "mode": "none", "required": false, "ttl_ms": null, "hint": null });
}

/// The ids of what one send puts in the chat, in order: one for each of
/// its messages, then one for each file it carries, which names the file
/// (`inapp_<hash>.<att_…>`). Worked out from the command that sent it, so
/// a send told again (after a restart) is answered with the same ids.
pub fn sent_ids(command: &str, messages: usize, files: &[AttachmentId]) -> Vec<String> {
    let parts: Vec<String> = files.iter().map(ToString::to_string).collect();
    sent_ids_with(command, messages, &parts)
}

/// [`sent_ids`] for a send whose parts after its words are files and
/// cards, in order: each by its id (`att_…` or `crd_…`), which its
/// message's id names (`inapp_<hash>.<id>`, [`file_of`], [`card_of`]).
pub fn sent_ids_with(command: &str, messages: usize, parts: &[String]) -> Vec<String> {
    use sha2::Digest;
    let one = |n: usize| {
        let digest = pill_plugin::hex(&sha2::Sha256::digest(format!("{command}\u{0}{n}").as_bytes()));
        format!("{ID_PREFIX}{}", &digest[..26])
    };
    let mut ids: Vec<String> = (0..messages).map(one).collect();
    ids.extend(parts.iter().enumerate().map(|(n, part)| format!("{}.{part}", one(messages + n))));
    ids
}

/// The card a message id names (`inapp_<hash>.<crd_…>`), if it names one:
/// a card the assistant sent into the chat, drawn there by its id.
pub fn card_of(id: &str) -> Option<pill_proto::CardId> {
    let (head, card) = id.split_once('.')?;
    if !head.starts_with(ID_PREFIX) {
        return None;
    }
    pill_proto::CardId::parse(card).ok()
}

/// The file a message id names (`inapp_<hash>.<att_…>`), if it names one.
pub fn file_of(id: &str) -> Option<AttachmentId> {
    let (head, file) = id.split_once('.')?;
    if !head.starts_with(ID_PREFIX) {
        return None;
    }
    AttachmentId::parse(file).ok()
}

/// The collapse id of the assistant's In-app messages on the member's
/// devices: a later one takes the last one's place, and reading the chat
/// takes it off them. Never a thread's own (`thread:`).
pub fn notification_collapse_id(assistant: &pill_proto::ThreadId) -> String {
    format!("in_app:{assistant}")
}

/// Whether words say nothing as the app reads them: whitespace alone, as
/// JavaScript's `trim` takes it (`blank()` in `client/app/src/chat/inApp.ts`),
/// which strips U+FEFF and keeps U+0085, where `str::trim` does the reverse.
pub(crate) fn says_nothing(words: &str) -> bool {
    words.chars().all(|c| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'))
}

/// Whether the app draws nothing for a message of the assistant's: words
/// that say nothing ([`says_nothing`]), no file and no card. A card's
/// preview is its title, which may be empty: the card is drawn all the same.
/// One kept with no words beside its id is not known to be blank, so it is
/// not.
fn is_blank(id: &str, words: Option<&str>) -> bool {
    file_of(id).is_none() && card_of(id).is_none() && words.is_some_and(says_nothing)
}

/// Whether the app draws nothing for all of an In-app delivery (its
/// `channel.in_app_delivered`), so nothing of it is told of either.
pub(crate) fn delivers_nothing(detail: &Value) -> bool {
    let ids = detail["ids"].as_array().map(Vec::as_slice).unwrap_or_default();
    !ids.is_empty() && ids.iter().enumerate().all(|(n, id)| is_blank(id.as_str().unwrap_or_default(), detail["previews"][n].as_str()))
}

/// How many of the assistant's messages in `history` (the chat row's
/// `channel.in_app_delivered`, `channel.edited` and `channel.unsent`, on
/// `channel`) came after `read_at` and were not taken back, nor are blank:
/// words that say nothing ([`says_nothing`], its last edit's if edited),
/// no file and no card, which the app draws nowhere and never counts
/// (`unreadOf`). A card's preview is its title, which may be empty: the
/// card is drawn all the same, so it counts.
/// One kept with no preview beside its id counts, as before. None kept:
/// none, the first delivery setting the mark just before itself
/// (`member.mark_in_app_read`).
pub(crate) fn unread_in(history: &[Event], channel: &str, read_at: Option<Millis>) -> u32 {
    let Some(read_at) = read_at else { return 0 };
    let on = |event: &&Event| event.detail["channel"].as_str() == Some(channel);
    let unsent: std::collections::HashSet<&str> = history.iter().filter(|e| e.kind == EventKind::ChannelUnsent).filter(on).filter_map(|e| e.detail["message_id"].as_str()).collect();
    // The last word of each edit, as the feed reads it.
    let mut edits: HashMap<&str, &str> = HashMap::new();
    for event in history.iter().filter(|e| e.kind == EventKind::ChannelEdited).filter(on) {
        if let (Some(id), Some(text)) = (event.detail["message_id"].as_str(), event.detail["text"].as_str()) {
            edits.insert(id, text);
        }
    }
    let mut unread = 0u32;
    for event in history.iter().filter(|e| e.kind == EventKind::ChannelInAppDelivered).filter(on) {
        if event.detail["at"].as_i64().unwrap_or(event.at) <= read_at {
            continue;
        }
        let ids = event.detail["ids"].as_array().map(Vec::as_slice).unwrap_or_default();
        let previews = event.detail["previews"].as_array().map(Vec::as_slice).unwrap_or_default();
        let counted = ids.iter().enumerate().filter_map(|(n, id)| Some((id.as_str()?, previews.get(n).and_then(Value::as_str)))).filter(|(id, _)| !unsent.contains(id)).filter(|(id, preview)| !is_blank(id, edits.get(id).copied().or(*preview)));
        unread = unread.saturating_add(counted.count() as u32);
    }
    unread
}

/// The member's In-app channel: the one named, else his own (or one that
/// names no member).
fn members_channel<'a>(channels: &'a [Channel], member: Option<&MemberId>) -> Option<&'a Channel> {
    channels.iter().filter(|c| c.is_in_app()).find(|c| member.is_none_or(|m| c.member.as_ref().is_none_or(|of| of == m)))
}

/// What a member's unread count is read from.
struct Kept {
    channel: String,
    read_at: Millis,
    thread: pill_proto::ThreadId,
    history: Vec<Event>,
}

/// `member`'s In-app chat as his unread count reads it; none before his
/// first delivery set his mark, or with no chat.
fn kept(store: &SqliteStore, member: &MemberId) -> Result<Option<Kept>, pill_record::StoreError> {
    let Some(read_at) = store.find::<Member>(member.as_str())?.and_then(|row| row.in_app_read_at) else { return Ok(None) };
    let channels = store.all::<Channel>()?;
    let Some(channel) = members_channel(&channels, Some(member)) else { return Ok(None) };
    let Some(thread) = store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.assistant_thread) else { return Ok(None) };
    let row = RowRef::new(RowKind::Thread, thread.to_string());
    let history = store.events_of_kinds(&row, &[EventKind::ChannelInAppDelivered, EventKind::ChannelEdited, EventKind::ChannelUnsent])?;
    Ok(Some(Kept { channel: channel.name.clone(), read_at, thread, history }))
}

/// How many of the assistant's In-app messages `member` has not read, as
/// the chat says it (`unread_count`): what his badge counts of the chat.
/// With them, the assistant's thread, when it was read to count them
/// (whose `in_app:` notification a read takes off).
pub(crate) fn unread(store: &SqliteStore, member: &MemberId) -> Result<(u32, Option<pill_proto::ThreadId>), pill_record::StoreError> {
    let Some(kept) = kept(store, member)? else { return Ok((0, None)) };
    Ok((unread_in(&kept.history, &kept.channel, Some(kept.read_at)), Some(kept.thread)))
}

/// `member`'s unread count just before the event `seq` of the chat (an
/// edit or an unsend) and just after it, both past his mark as it is now:
/// apart only when that event moved it.
pub(crate) fn unread_across(store: &SqliteStore, member: &MemberId, seq: u64) -> Result<(u32, u32), pill_record::StoreError> {
    let Some(kept) = kept(store, member)? else { return Ok((0, 0)) };
    // Oldest first: what came before it, then it.
    let before = kept.history.partition_point(|event| event.seq < seq);
    let after = kept.history.partition_point(|event| event.seq <= seq);
    let count = |upto: usize| unread_in(&kept.history[..upto], &kept.channel, Some(kept.read_at));
    Ok((count(before), count(after)))
}

/// Whether one of the channel's own switches (`notifications`,
/// `typing_indicators`, `reactions`) is on: left out, it is.
pub fn switched_on(channel: &Channel, key: &str) -> bool {
    channel.settings.adapter.get(key).and_then(Value::as_bool).unwrap_or(true)
}

/// Where a notification of an In-app delivery kept on `thread` leads: the
/// member's assistant thread, which the app opens as the In-app chat. None
/// for any other row, so no link is ever made to a thread the chat is not.
pub fn notification_link(assistant: Option<&pill_proto::ThreadId>, thread: &str) -> Option<String> {
    assistant.filter(|own| own.as_str() == thread).map(|own| format!("pill://thread/{own}"))
}

/// What a notification of an In-app delivery says: its words, a message each
/// (none for a message the app draws nothing for), and a file by its name. A
/// blank line between them, which the notification leaves out: each is
/// markdown of its own, so a mark in one never pairs with one in the next.
pub fn notification_body(detail: &Value) -> String {
    let ids: Vec<&str> = detail["ids"].as_array().map(|all| all.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let previews: Vec<&str> = detail["previews"].as_array().map(|all| all.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let lines: Vec<String> = ids
        .iter()
        .enumerate()
        .filter_map(|(n, id)| {
            let said = previews.get(n).map(|p| p.trim()).filter(|p| !p.is_empty() && !says_nothing(p));
            match (file_of(id), said) {
                (Some(_), Some(name)) => Some(name.to_owned()),
                (Some(_), None) => Some("Attachment".to_owned()),
                (None, said) => said.map(str::to_owned),
            }
        })
        .collect();
    if lines.is_empty() { "New message".to_owned() } else { lines.join("\n\n") }
}

/// A kept file as the chat draws it.
fn file_json(root: Option<&Path>, id: &AttachmentId, named: Option<&str>) -> Value {
    match root.and_then(|root| crate::attachments::recall(root, id)) {
        Some(meta) => json!({ "id": meta.id, "name": meta.name, "media_type": meta.mime, "image": meta.class == pill_proto::AttachmentClass::Image }),
        None => json!({ "id": id, "name": named.filter(|n| !n.is_empty()).unwrap_or("Attachment"), "media_type": "application/octet-stream", "image": false }),
    }
}

/// `channel.in_app_feed`: the member's In-app conversation with his
/// assistant, oldest first: the newest [`IN_APP_FEED_MOST`] (or `limit`),
/// after `after` when asked; and how far he has read it, synced across his
/// devices (`in_app_read_at`, `member.mark_in_app_read`), with how many of
/// the assistant's messages since he has not (`unread_count`, of the whole
/// chat whatever `after` and `limit` say). Read from its thread's kept history alone
/// (`retention::HISTORY_KEPT`), in one walk of it: the member's messages
/// (`channel.in_app_received`), what went out to him
/// (`channel.in_app_delivered`, with its send's words and what it answered,
/// `channel.sent`), and the tapbacks, edits and unsends on it. The member's
/// own channel (`member`), or the one named that is his; a thread reads it
/// only from his assistant thread. Files are read of the hub's uploads.
pub(crate) fn feed(store: &SqliteStore, member: Option<&pill_proto::MemberId>, caller: Option<&Thread>, asked: ChannelInAppFeedArgs, uploads: Option<&Path>) -> Result<Value, String> {
    let err = |e: pill_record::StoreError| e.to_string();
    let workspace = store.find::<Workspace>(WORKSPACE_KEY).map_err(err)?;
    let assistant = workspace.as_ref().and_then(|w| w.assistant_thread.clone());
    if let Some(thread) = caller {
        if assistant.as_ref() != Some(&thread.id) {
            return Err("only the member, or his assistant thread, reads his In-app conversation".into());
        }
    }
    let channels = store.all::<Channel>().map_err(err)?;
    let named = asked.channel.as_deref().map(str::trim).filter(|name| !name.is_empty());
    let channel = match named {
        Some(name) => match channels.iter().find(|c| c.name == name) {
            Some(c) if c.is_in_app() => Some(c),
            Some(c) => return Err(format!("{} is not an In-app channel", c.name)),
            None => return Err(format!("there is no channel {name}")),
        },
        None => members_channel(&channels, member),
    };
    if let (Some(channel), Some(member)) = (channel, member) {
        if channel.member.as_ref().is_some_and(|of| of != member) {
            return Err(format!("{} is another member's", channel.name));
        }
    }
    // Whose read mark: the member's, else (his assistant thread reading)
    // the channel's member's.
    let reader = member.cloned().or_else(|| channel.and_then(|c| c.member.clone()));
    let read_at = match &reader {
        Some(reader) => store.find::<Member>(reader.as_str()).map_err(err)?.and_then(|row| row.in_app_read_at),
        None => None,
    };
    let empty = |channel: Option<&Channel>| {
        json!({ "rev": store.revision(), "channel": channel.map(|c| &c.name), "thread": null, "messages": [], "reactions": {}, "typing": false, "newest_in_at": null, "in_app_read_at": read_at, "unread_count": 0 })
    };
    let (Some(channel), Some(thread_id)) = (channel, assistant) else { return Ok(empty(channel)) };
    let Some(thread) = store.find::<Thread>(thread_id.as_str()).map_err(err)? else { return Ok(empty(Some(channel))) };
    let row = RowRef::new(RowKind::Thread, thread.id.to_string());
    let kinds = [
        EventKind::ChannelInAppReceived,
        EventKind::ChannelInAppDelivered,
        EventKind::ChannelSent,
        EventKind::ChannelReacted,
        EventKind::ChannelEdited,
        EventKind::ChannelUnsent,
        EventKind::TurnStarted,
    ];
    let history = store.events_of_kinds(&row, &kinds).map_err(err)?;
    let on = |event: &Event| event.detail["channel"].as_str() == Some(channel.name.as_str());
    // What waits for a turn still, by each part's own id: a message joined
    // onto another keeps its own there.
    let waiting: std::collections::HashSet<String> = thread
        .queued
        .iter()
        .filter(|queued| queued.via.as_deref() == Some(channel.name.as_str()))
        .flat_map(|queued| queued.channel_parts().into_iter().filter_map(|part| part.id))
        .collect();
    // Each send's words and what it answered, by the command that sent it.
    let mut sends: HashMap<String, (Vec<String>, Option<String>)> = HashMap::new();
    for event in history.iter().filter(|e| e.kind == EventKind::ChannelSent && on(e)) {
        let Cause::Command { id } = &event.cause else { continue };
        let words = event.detail["messages"].as_array().map(|all| all.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
        sends.insert(id.clone(), (words, event.detail["reply_to"].as_str().map(str::to_owned)));
    }
    let mut messages: Vec<Value> = Vec::new();
    let mut edits: HashMap<String, String> = HashMap::new();
    let mut unsent: std::collections::HashSet<String> = std::collections::HashSet::new();
    // The tapbacks on each, by whom: the last word of each standing.
    let mut standing: BTreeMap<String, Vec<(String, String, i64)>> = BTreeMap::new();
    let mut turns: Vec<i64> = Vec::new();
    // The newest the assistant thread itself said there: what its typing
    // is read against. Another thread's message (a routine's brief, a
    // helper, Hive) never says the assistant's turn is done.
    let mut newest_own_in_at: i64 = 0;
    for event in &history {
        let d = &event.detail;
        match event.kind {
            EventKind::TurnStarted => turns.push(event.at),
            _ if !on(event) => {}
            EventKind::ChannelInAppReceived => {
                let id = d["message_id"].as_str().unwrap_or_default().to_owned();
                let mut message = json!({
                    "message_id": id,
                    "side": "out",
                    "text": d["text"].as_str().unwrap_or_default(),
                    "attachments": d.get("attachments").cloned().unwrap_or_else(|| json!([])),
                    "at": d["at"].as_i64().unwrap_or(event.at),
                });
                for key in ["reply_to", "client_msg_id"] {
                    if let Some(value) = d[key].as_str() {
                        message[key] = json!(value);
                    }
                }
                if waiting.contains(&id) {
                    message["waiting"] = json!(true);
                }
                messages.push(message);
            }
            EventKind::ChannelInAppDelivered => {
                let send = d["send"].as_str().unwrap_or_default();
                let (words, reply_to) = sends.get(send).cloned().unwrap_or_default();
                let previews: Vec<&str> = d["previews"].as_array().map(|all| all.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                let at = d["at"].as_i64().unwrap_or(event.at);
                // One kept before deliveries named their thread is the assistant's.
                if d["thread"].as_str().is_none_or(|sender| sender == thread.id.as_str()) {
                    newest_own_in_at = newest_own_in_at.max(at);
                }
                let ids: Vec<&str> = d["ids"].as_array().map(|all| all.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                for (n, id) in ids.iter().enumerate() {
                    let card = card_of(id);
                    let (text, attachments) = match (file_of(id), &card) {
                        (Some(file), _) => (String::new(), vec![file_json(uploads, &file, previews.get(n).copied())]),
                        (None, Some(_)) => (String::new(), Vec::new()),
                        (None, None) => (words.get(n).cloned().or_else(|| previews.get(n).map(|p| (*p).to_owned())).unwrap_or_default(), Vec::new()),
                    };
                    let mut message = json!({ "message_id": id, "side": "in", "text": text, "attachments": attachments, "at": at });
                    // A card: drawn by its id, its title as the words a
                    // notification and a quote of it say. Its current
                    // view is put in beside it when the feed is read
                    // (`crate::cards::app::dress_feed`).
                    if let Some(card) = card {
                        message["card"] = json!({ "id": card, "title": previews.get(n).copied().unwrap_or_default() });
                    }
                    // What the send answered: on its first bubble.
                    if let (0, Some(reply_to)) = (n, &reply_to) {
                        message["reply_to"] = json!(reply_to);
                    }
                    messages.push(message);
                }
            }
            EventKind::ChannelEdited => {
                if let (Some(id), Some(text)) = (d["message_id"].as_str(), d["text"].as_str()) {
                    edits.insert(id.to_owned(), text.to_owned());
                }
            }
            EventKind::ChannelUnsent => {
                if let Some(id) = d["message_id"].as_str() {
                    unsent.insert(id.to_owned());
                }
            }
            EventKind::ChannelReacted => {
                let (Some(id), Some(emoji)) = (d["message_id"].as_str(), d["emoji"].as_str()) else { continue };
                let by = d["by"].as_str().unwrap_or("assistant").to_owned();
                let on_it = standing.entry(id.to_owned()).or_default();
                // One tapback a person a message, as on a phone: a new one
                // stands in for the last.
                on_it.retain(|(who, _, _)| *who != by);
                if !d["remove"].as_bool().unwrap_or(false) {
                    on_it.push((by, emoji.to_owned(), event.at));
                }
            }
            _ => {}
        }
    }
    // In time; the same moment keeps the order they were kept in.
    messages.sort_by_key(|m| m["at"].as_i64().unwrap_or_default());
    turns.sort_unstable();
    let ins: Vec<i64> = messages.iter().filter(|m| m["side"] == "in").filter_map(|m| m["at"].as_i64()).collect();
    let newest_in_at = ins.iter().copied().max();
    let newest_out_at = messages.iter().filter(|m| m["side"] == "out").filter_map(|m| m["at"].as_i64()).max().unwrap_or(0);
    for message in &mut messages {
        let id = message["message_id"].as_str().unwrap_or_default().to_owned();
        let at = message["at"].as_i64().unwrap_or_default();
        // His, once a turn took it: read when the first turn after it
        // began; one long gone from the history, when the assistant next
        // answered, else when it was sent.
        if message["side"] == "out" && message.get("waiting").is_none() {
            let turn = turns.get(turns.partition_point(|t| *t < at)).copied();
            let answered = ins.iter().copied().filter(|t| *t >= at).min();
            // The earlier of the two: a message steered into a turn already
            // under way is read no later than its answer.
            let read_at = match (turn, answered) {
                (Some(t), Some(a)) => t.min(a),
                (Some(t), None) | (None, Some(t)) => t,
                (None, None) => at,
            };
            message["read_at"] = json!(read_at);
        }
        if let Some(text) = edits.get(&id) {
            message["edited_text"] = json!(text);
        }
        if unsent.contains(&id) {
            message["unsent"] = json!(true);
        }
        if let Some(object) = message.as_object_mut() {
            object.remove("waiting");
        }
    }
    let unread_count = unread_in(&history, &channel.name, read_at);
    if let Some(after) = asked.after {
        messages.retain(|m| m["at"].as_i64().is_some_and(|at| at > after));
    }
    let most = asked.limit.map_or(IN_APP_FEED_MOST, |n| (n as usize).clamp(1, IN_APP_FEED_MOST));
    let over = messages.len().saturating_sub(most);
    messages.drain(..over);
    let shown: std::collections::HashSet<&str> = messages.iter().filter_map(|m| m["message_id"].as_str()).collect();
    let reactions: serde_json::Map<String, Value> = standing
        .into_iter()
        .filter(|(id, on_it)| !on_it.is_empty() && shown.contains(id.as_str()))
        .map(|(id, on_it)| (id, json!(on_it.into_iter().map(|(by, emoji, at)| json!({ "emoji": emoji, "by": by, "at": at })).collect::<Vec<_>>())))
        .collect();
    // Three dots while the assistant thread runs a turn and has not
    // answered the member's newest message itself yet: by its own turn and
    // its own words, never by whoever wrote on the chat last.
    let typing = thread.state == ThreadState::Running && switched_on(channel, "typing_indicators") && newest_out_at > newest_own_in_at;
    Ok(json!({
        "rev": store.revision(),
        "channel": channel.name,
        "thread": thread.id,
        "paused": channel.line.paused,
        "messages": messages,
        "reactions": reactions,
        "typing": typing,
        "newest_in_at": newest_in_at,
        "in_app_read_at": read_at,
        "unread_count": unread_count,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_is_built_in_and_reaches_only_the_member() {
        let install = install();
        assert_eq!(install.id, IN_APP_PLUGIN_ID);
        assert_eq!(install.source, PluginSource::BuiltIn);
        assert!(install.manifest_hash.starts_with("sha256:"));
        assert_eq!(install.offers.audience, Audience::SelfOnly);
        assert!(install.offers.does(false, "reaction") && install.offers.does(false, "reply_to") && install.offers.does(false, "edit") && install.offers.does(false, "delete"));
        assert!(!install.offers.does(true, "reaction"), "no groups");
        assert_eq!(install, super::install(), "the same each start");
    }

    #[test]
    fn sent_ids_are_one_a_message_then_one_a_file_and_the_same_told_again() {
        let file = AttachmentId::parse("att_01J00000000000000000000000").unwrap();
        let ids = sent_ids("cmd-1", 2, std::slice::from_ref(&file));
        assert_eq!(ids.len(), 3);
        assert!(ids.iter().all(|id| id.starts_with(ID_PREFIX)));
        assert_eq!(file_of(&ids[0]), None);
        assert_eq!(file_of(&ids[2]), Some(file.clone()));
        assert_eq!(ids, sent_ids("cmd-1", 2, &[file]));
        assert_ne!(sent_ids("cmd-2", 1, &[])[0], ids[0]);
    }

    #[test]
    fn a_card_is_named_by_its_part_of_a_send_in_order_with_the_files() {
        let file = AttachmentId::parse("att_01J00000000000000000000000").unwrap();
        let card = pill_proto::CardId::parse("crd_01J00000000000000000000001").unwrap();
        let ids = sent_ids_with("cmd-1", 1, &[card.to_string(), file.to_string()]);
        assert_eq!(ids.len(), 3);
        assert_eq!((card_of(&ids[1]), file_of(&ids[1])), (Some(card.clone()), None));
        assert_eq!((card_of(&ids[2]), file_of(&ids[2])), (None, Some(file.clone())));
        assert_eq!(card_of(&ids[0]), None);
        assert_eq!(card_of("other.crd_01J00000000000000000000001"), None);
        // The same ids as a send of the file alone gives it, at the same place.
        assert_eq!(sent_ids("cmd-1", 2, std::slice::from_ref(&file))[2], sent_ids_with("cmd-1", 2, &[file.to_string()])[2]);
    }

    #[test]
    fn a_file_is_named_only_by_an_in_app_id() {
        assert_eq!(file_of("other.att_01J00000000000000000000000"), None);
        assert_eq!(file_of("inapp_abc.not-an-id"), None);
    }

    use pill_proto::command::{ChannelAdd, ChannelDelivered, ChannelInAppReact, ChannelInAppSend, ChannelReact, ChannelSend};
    use pill_proto::{Actor, Envelope, Output};

    struct Chat {
        store: SqliteStore,
        member: Actor,
        now: i64,
        n: u64,
    }

    impl Chat {
        fn new() -> Chat {
            let mut store = SqliteStore::in_memory().unwrap();
            let owner = store.init("A workspace", "The owner", 1_000).unwrap();
            let mut chat = Chat { store, member: Actor::Member { member: owner }, now: 1_000, n: 0 };
            chat.apply(Actor::Hub, Command::HubPluginBuiltIn(install()));
            let member = chat.member.clone();
            chat.apply(member, Command::ChannelAdd(ChannelAdd { name: NAME.into(), plugin: Some(IN_APP_PLUGIN_ID.into()), ..ChannelAdd::default() }));
            chat
        }

        fn apply(&mut self, actor: Actor, command: Command) -> (String, Output) {
            self.n += 1;
            self.now += 1_000;
            let id = format!("cmd-{}", self.n);
            let applied = self.store.apply(&Envelope::new(id.clone(), actor, command), self.now).unwrap_or_else(|why| panic!("{why}"));
            (id, applied.output)
        }

        fn say(&mut self, text: &str, reply_to: Option<&str>) -> String {
            let member = self.member.clone();
            let send = ChannelInAppSend { channel: NAME.into(), text: text.into(), attachments: Vec::new(), reply_to: reply_to.map(str::to_owned), client_msg_id: Some(format!("echo-{}", text.replace(' ', "-"))), stored: Vec::new() };
            match self.apply(member, Command::ChannelInAppSend(send)).1 {
                Output::ChannelInAppSent { message_id, .. } => message_id,
                other => panic!("{other:?}"),
            }
        }

        fn thread(&self) -> Thread {
            let id = self.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
            self.store.find::<Thread>(id.as_str()).unwrap().unwrap()
        }

        /// The assistant answers, and the hub delivers it in process.
        fn answer(&mut self, words: &[&str]) -> Vec<String> {
            self.answer_to(words, None)
        }

        fn answer_to(&mut self, words: &[&str], reply_to: Option<&str>) -> Vec<String> {
            let thread = self.thread().id;
            let send = ChannelSend { channel: None, to: None, messages: words.iter().map(|w| (*w).to_owned()).collect(), attachments: Vec::new(), reply_to: reply_to.map(str::to_owned), choices: Vec::new() };
            let (id, output) = self.apply(Actor::Thread { thread: thread.clone() }, Command::ChannelSend(send));
            let Output::ChannelSent { to, .. } = output else { panic!("{output:?}") };
            let ids = sent_ids(&id, words.len(), &[]);
            let delivered = ChannelDelivered { channel: NAME.into(), thread: Some(thread), send: id, sent: words.len() as u32, to: Some(to), ids: ids.clone(), previews: words.iter().map(|w| (*w).to_owned()).collect() };
            self.apply(Actor::Hub, Command::HubChannelDelivered(delivered));
            ids
        }

        fn feed(&self) -> Value {
            let Actor::Member { member } = &self.member else { unreachable!() };
            feed(&self.store, Some(member), None, ChannelInAppFeedArgs::default(), None).unwrap()
        }
    }

    /// A card the assistant sends is its own message in the chat: no
    /// words, no file, its id and title under `card`.
    #[test]
    fn a_card_sent_is_a_message_of_its_own_named_by_its_id() {
        let mut chat = Chat::new();
        chat.say("Show me the quarter", None);
        let thread = chat.thread().id;
        let card = pill_proto::CardId::parse("crd_01J00000000000000000000001").unwrap();
        let send = ChannelSend { channel: None, to: None, messages: vec!["Here it is".into()], attachments: vec![card.to_string()], reply_to: None, choices: Vec::new() };
        let (id, output) = chat.apply(Actor::Thread { thread: thread.clone() }, Command::ChannelSend(send));
        let Output::ChannelSent { to, .. } = output else { panic!("{output:?}") };
        let ids = sent_ids_with(&id, 1, &[card.to_string()]);
        let delivered = ChannelDelivered { channel: NAME.into(), thread: Some(thread), send: id, sent: 2, to: Some(to), ids: ids.clone(), previews: vec!["Here it is".into(), "Q3 revenue".into()] };
        chat.apply(Actor::Hub, Command::HubChannelDelivered(delivered));
        let feed = chat.feed();
        let messages = feed["messages"].as_array().unwrap();
        let shown = messages.iter().find(|m| m["message_id"] == ids[1]).expect("the card's message");
        assert_eq!(shown["card"], json!({ "id": card, "title": "Q3 revenue" }));
        assert_eq!(shown["text"], "");
        assert_eq!(shown["attachments"], json!([]));
        let words = messages.iter().find(|m| m["message_id"] == ids[0]).unwrap();
        assert_eq!(words["text"], "Here it is");
        assert!(words.get("card").is_none());
        assert_eq!(notification_body(&json!({ "ids": ids, "previews": ["Here it is", "Q3 revenue"] })), "Here it is\n\nQ3 revenue");
    }

    /// A card has no words, and its preview (its title) may be empty: it
    /// is drawn all the same (`blank()` in the app holds a card never
    /// blank), so the chat's count and the badge's count it unread.
    #[test]
    fn a_card_with_no_title_is_counted_unread_as_the_app_draws_it() {
        let mut chat = Chat::new();
        let Actor::Member { member } = chat.member.clone() else { unreachable!() };
        chat.say("Show me the quarter", None);
        let thread = chat.thread().id;
        let card = pill_proto::CardId::parse("crd_01J00000000000000000000001").unwrap();
        let send = ChannelSend { channel: None, to: None, messages: vec!["Here it is".into()], attachments: vec![card.to_string()], reply_to: None, choices: Vec::new() };
        let (id, output) = chat.apply(Actor::Thread { thread: thread.clone() }, Command::ChannelSend(send));
        let Output::ChannelSent { to, .. } = output else { panic!("{output:?}") };
        let ids = sent_ids_with(&id, 1, &[card.to_string()]);
        let delivered = ChannelDelivered { channel: NAME.into(), thread: Some(thread), send: id, sent: 2, to: Some(to), ids, previews: vec!["Here it is".into(), String::new()] };
        chat.apply(Actor::Hub, Command::HubChannelDelivered(delivered));
        assert_eq!(chat.feed()["unread_count"], 2, "the words and the card");
        assert_eq!(unread(&chat.store, &member).unwrap().0, 2, "and the badge's");
    }

    #[test]
    fn the_feed_reads_both_sides_in_time_with_tapbacks_and_read_cues() {
        let mut chat = Chat::new();
        let empty = chat.feed();
        assert_eq!(empty["channel"], NAME);
        assert_eq!(empty["messages"], json!([]));
        let hello = chat.say("Hello", None);
        let feed = chat.feed();
        let mine = &feed["messages"][0];
        assert_eq!((mine["message_id"].as_str(), mine["side"].as_str(), mine["text"].as_str()), (Some(hello.as_str()), Some("out"), Some("Hello")));
        assert_eq!(mine["client_msg_id"], "echo-Hello");
        assert!(mine.get("read_at").is_none(), "waiting for a turn: delivered, not read: {mine}");
        let answered = chat.answer(&["Hi!", "What can I do?"]);
        let thread = chat.thread().id;
        let member = chat.member.clone();
        chat.apply(member.clone(), Command::ChannelInAppReact(ChannelInAppReact { channel: NAME.into(), message_id: answered[0].clone(), emoji: "love".into(), remove: false }));
        chat.apply(Actor::Thread { thread }, Command::ChannelReact(ChannelReact { channel: None, to: None, emoji: "like".into(), message_id: Some(hello.clone()) }));
        let reply = chat.say("Book a table", Some(&answered[1]));
        let feed = chat.feed();
        let messages = feed["messages"].as_array().unwrap();
        let sides: Vec<(&str, &str)> = messages.iter().map(|m| (m["side"].as_str().unwrap(), m["text"].as_str().unwrap())).collect();
        assert_eq!(sides, vec![("out", "Hello"), ("in", "Hi!"), ("in", "What can I do?"), ("out", "Book a table")], "{feed}");
        assert_eq!(messages[1]["message_id"], answered[0].as_str());
        assert_eq!(messages[3]["message_id"], reply.as_str());
        assert_eq!(messages[3]["reply_to"], answered[1].as_str());
        assert_eq!(feed["reactions"][answered[0].as_str()][0]["emoji"], "love");
        assert_eq!(feed["reactions"][answered[0].as_str()][0]["by"], "member");
        assert_eq!(feed["reactions"][hello.as_str()][0]["by"], "assistant");
        // A tapback taken off is gone; a new one stands in for the last.
        chat.apply(member.clone(), Command::ChannelInAppReact(ChannelInAppReact { channel: NAME.into(), message_id: answered[0].clone(), emoji: "laugh".into(), remove: false }));
        let feed = chat.feed();
        assert_eq!(feed["reactions"][answered[0].as_str()].as_array().unwrap().len(), 1);
        assert_eq!(feed["reactions"][answered[0].as_str()][0]["emoji"], "laugh");
        chat.apply(member, Command::ChannelInAppReact(ChannelInAppReact { channel: NAME.into(), message_id: answered[0].clone(), emoji: "laugh".into(), remove: true }));
        assert!(chat.feed()["reactions"].get(answered[0].as_str()).is_none());
        assert_eq!(chat.feed()["typing"], false, "no turn runs");
    }

    /// P1-1: compaction keeps everything the chat reads. A busy assistant
    /// thread (its newest events all other things) pruned hard leaves the
    /// chat as it was.
    #[test]
    fn the_chat_outlives_compaction_of_a_busy_assistant_thread() {
        let mut chat = Chat::new();
        let hello = chat.say("Hello", None);
        let answered = chat.answer_to(&["Hi!"], Some(&hello));
        let member = chat.member.clone();
        chat.apply(member.clone(), Command::ChannelInAppReact(ChannelInAppReact { channel: NAME.into(), message_id: answered[0].clone(), emoji: "love".into(), remove: false }));
        let before = chat.feed();
        let thread = chat.thread().id;
        for n in 0..200 {
            chat.apply(member.clone(), Command::ThreadRename(pill_proto::command::ThreadRename { thread: thread.clone(), title: format!("Busy {n}") }));
        }
        chat.now += 400 * 24 * 60 * 60 * 1000;
        let hard = pill_record::Retention { commands_for: Some(1), events_for: Some(1), history_for: Some(1), history_per_row: 4, ..pill_record::Retention::default() };
        let pruned = chat.store.prune(&hard, chat.now).unwrap();
        assert!(pruned.total() > 0, "something was compacted");
        let after = chat.feed();
        assert_eq!(after["messages"], before["messages"], "{after}");
        assert_eq!(after["reactions"], before["reactions"]);
    }

    /// P2-A: a thread other than the assistant's (a routine's run, a helper,
    /// Hive) that writes to the member on In-app lands in the chat, words
    /// whole, its tapbacks with it, and the chat's row moves on.
    #[test]
    fn another_threads_message_on_in_app_lands_in_the_chat() {
        let mut chat = Chat::new();
        chat.say("Hello", None);
        let assistant = chat.thread().id;
        let member = chat.member.clone();
        let create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Morning brief" })).unwrap();
        let (_, made) = chat.apply(member, Command::ThreadCreate(create));
        let Output::Created { row } = made else { panic!("{made:?}") };
        let other = pill_proto::ThreadId::parse(&row.id).unwrap();
        let long = "Your day: three meetings, the dentist at four, and the report due Friday. ".repeat(5);
        let send = ChannelSend { channel: Some(NAME.into()), to: Some("member".into()), messages: vec![long.trim().to_owned()], attachments: Vec::new(), reply_to: None, choices: Vec::new() };
        let (id, output) = chat.apply(Actor::Thread { thread: other.clone() }, Command::ChannelSend(send));
        let Output::ChannelSent { to, .. } = output else { panic!("{output:?}") };
        let before = chat.store.find::<Channel>(NAME).unwrap().unwrap().rev;
        let ids = sent_ids(&id, 1, &[]);
        chat.apply(Actor::Hub, Command::HubChannelDelivered(ChannelDelivered { channel: NAME.into(), thread: Some(other.clone()), send: id, sent: 1, to: Some(to), ids: ids.clone(), previews: vec![long.trim().to_owned()] }));
        assert!(chat.store.find::<Channel>(NAME).unwrap().unwrap().rev > before, "the chat's row moved on");
        chat.apply(Actor::Thread { thread: other }, Command::ChannelEdit(pill_proto::command::ChannelEdit { message_id: ids[0].clone(), text: "Your day: two meetings.".into(), choices: Vec::new() }));
        let feed = chat.feed();
        let brief = feed["messages"].as_array().unwrap().iter().find(|m| m["message_id"] == ids[0].as_str()).unwrap_or_else(|| panic!("{feed}"));
        assert_eq!((brief["side"].as_str(), brief["text"].as_str()), (Some("in"), Some(long.trim())), "whole, never a preview");
        assert_eq!(brief["edited_text"], "Your day: two meetings.", "its edit, kept where the chat is read");
        // Kept on the assistant thread, which a notification links to.
        assert_eq!(notification_link(Some(&assistant), assistant.as_str()), Some(format!("pill://thread/{assistant}")));
        assert_eq!(notification_link(Some(&assistant), "thr_01J00000000000000000000000"), None);
        assert_eq!(notification_link(None, assistant.as_str()), None);
    }

    /// P2-1: what the assistant answered is on its first bubble.
    #[test]
    fn the_assistants_reply_says_what_it_answers() {
        let mut chat = Chat::new();
        let hello = chat.say("Hello", None);
        let answered = chat.answer_to(&["Hi!", "And more"], Some(&hello));
        let feed = chat.feed();
        let first = feed["messages"].as_array().unwrap().iter().find(|m| m["message_id"] == answered[0].as_str()).unwrap();
        assert_eq!(first["reply_to"], hello.as_str(), "{feed}");
        let second = feed["messages"].as_array().unwrap().iter().find(|m| m["message_id"] == answered[1].as_str()).unwrap();
        assert!(second.get("reply_to").is_none());
    }

    /// Read after a time, and only the newest few: what the sidebar's count
    /// reads, never the whole chat; the newest of the assistant's always.
    #[test]
    fn after_and_limit_bound_the_read() {
        let mut chat = Chat::new();
        chat.say("One", None);
        let first = chat.answer(&["A"]);
        let seen = chat.feed()["messages"].as_array().unwrap().iter().find(|m| m["message_id"] == first[0].as_str()).unwrap()["at"].as_i64().unwrap();
        chat.answer(&["B", "C"]);
        let Actor::Member { member } = &chat.member else { unreachable!() };
        let since = feed(&chat.store, Some(member), None, ChannelInAppFeedArgs { channel: None, after: Some(seen), limit: Some(100) }, None).unwrap();
        let texts: Vec<&str> = since["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap()).collect();
        assert_eq!(texts, vec!["B", "C"]);
        let newest = feed(&chat.store, Some(member), None, ChannelInAppFeedArgs { channel: None, after: None, limit: Some(1) }, None).unwrap();
        assert_eq!(newest["messages"].as_array().unwrap().len(), 1);
        assert_eq!(newest["messages"][0]["text"], "C");
        assert_eq!(newest["newest_in_at"], since["newest_in_at"]);
        assert!(newest["newest_in_at"].as_i64().is_some_and(|at| at > seen));
    }

    /// n2: the dots stay on while the assistant thread runs, though another
    /// thread (a routine's brief) wrote on the chat since the member's last
    /// message; the assistant's own answer puts them away.
    #[test]
    fn another_threads_message_never_puts_the_typing_dots_away() {
        use pill_proto::command::{TurnStart, TurnWanted};
        let mut chat = Chat::new();
        chat.say("Plan my day", None);
        let member = chat.member.clone();
        let create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Morning brief" })).unwrap();
        let (_, made) = chat.apply(member, Command::ThreadCreate(create));
        let Output::Created { row } = made else { panic!("{made:?}") };
        let other = pill_proto::ThreadId::parse(&row.id).unwrap();
        // The assistant thread's turn is under way.
        let assistant = chat.thread().id;
        chat.apply(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: assistant.clone(), person_waiting: false, move_up_only_if_queued: false }));
        let turn = chat.thread().turn.expect("a turn, running");
        chat.apply(Actor::Hub, Command::HubTurnStarted(TurnStart { thread: assistant, turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false }));
        assert_eq!(chat.thread().state, ThreadState::Running);
        assert_eq!(chat.feed()["typing"], true, "the member's newest is unanswered");
        // A routine's brief lands while the turn still runs.
        let send = ChannelSend { channel: Some(NAME.into()), to: Some("member".into()), messages: vec!["Your brief".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() };
        let (send_id, output) = chat.apply(Actor::Thread { thread: other.clone() }, Command::ChannelSend(send));
        let Output::ChannelSent { to, .. } = output else { panic!("{output:?}") };
        let ids = sent_ids(&send_id, 1, &[]);
        chat.apply(Actor::Hub, Command::HubChannelDelivered(ChannelDelivered { channel: NAME.into(), thread: Some(other), send: send_id, sent: 1, to: Some(to), ids, previews: vec!["Your brief".into()] }));
        let feed = chat.feed();
        assert!(feed["messages"].as_array().unwrap().iter().any(|m| m["text"] == "Your brief"), "{feed}");
        assert_eq!(feed["typing"], true, "another thread's message never says the assistant is done: {feed}");
        // The assistant's own answer does.
        chat.answer(&["Here is your plan"]);
        assert_eq!(chat.feed()["typing"], false);
    }

    /// IM-1: the feed says how far the member has read (his synced mark)
    /// and how many of the assistant's messages since he has not, of the
    /// whole chat whatever it shows; one taken back is not unread; and the
    /// badge's count is the same.
    #[test]
    fn the_feed_counts_what_the_member_has_not_read_whatever_it_shows() {
        let mut chat = Chat::new();
        let Actor::Member { member } = chat.member.clone() else { unreachable!() };
        chat.say("Hello", None);
        let none = chat.feed();
        assert_eq!((none["unread_count"].as_u64(), none["in_app_read_at"].as_i64()), (Some(0), None), "never marked: nothing unread");
        chat.answer(&["A"]);
        let first = chat.feed();
        let seeded = first["in_app_read_at"].as_i64().expect("the first delivery set the mark");
        assert_eq!(first["unread_count"], 1, "{first}");
        let more = chat.answer(&["B", "C"]);
        assert_eq!(chat.feed()["unread_count"], 3);
        assert_eq!(unread(&chat.store, &member).unwrap(), (3, Some(chat.thread().id)), "the badge counts the same, of the assistant's thread");
        // Taken back: not unread.
        let thread = chat.thread().id;
        chat.apply(Actor::Thread { thread }, Command::ChannelUnsend(pill_proto::command::ChannelUnsend { message_id: more[1].clone() }));
        assert_eq!(chat.feed()["unread_count"], 2);
        assert_eq!(unread(&chat.store, &member).unwrap().0, 2);
        // Whatever `after` and `limit` show, the count is the chat's.
        let newest = feed(&chat.store, Some(&member), None, ChannelInAppFeedArgs { channel: None, after: None, limit: Some(1) }, None).unwrap();
        assert_eq!(newest["messages"].as_array().unwrap().len(), 1);
        assert_eq!(newest["unread_count"], 2);
        let later = feed(&chat.store, Some(&member), None, ChannelInAppFeedArgs { channel: None, after: Some(i64::MAX - 1), limit: None }, None).unwrap();
        assert_eq!((later["messages"].as_array().unwrap().len(), later["unread_count"].as_u64()), (0, Some(2)));
        // Read: none; his assistant thread reads his mark too.
        let at = chat.feed()["newest_in_at"].as_i64().unwrap();
        let me = chat.member.clone();
        chat.apply(me, Command::MemberMarkInAppRead(pill_proto::command::MemberMarkInAppRead { read_at: at }));
        let read = chat.feed();
        assert_eq!((read["unread_count"].as_u64(), read["in_app_read_at"].as_i64()), (Some(0), Some(at)));
        assert!(at > seeded);
        assert_eq!(unread(&chat.store, &member).unwrap().0, 0);
        let by_thread = feed(&chat.store, None, Some(&chat.thread()), ChannelInAppFeedArgs::default(), None).unwrap();
        assert_eq!(by_thread["in_app_read_at"].as_i64(), Some(at));
        // A message since: unread.
        chat.answer(&["D"]);
        assert_eq!(chat.feed()["unread_count"], 1);
    }

    /// The words the app draws nothing for, as its `blank()` reads them
    /// (JavaScript's `trim`): the one table both sides' tests read.
    #[test]
    fn says_nothing_reads_words_as_the_app_does() {
        let table: Value = serde_json::from_str(include_str!("../../../client/app/test/fixtures/in-app-blank.json")).unwrap();
        let cases = table["cases"].as_array().unwrap();
        assert!(cases.len() >= 10, "{table}");
        for case in cases {
            let words = case["words"].as_str().unwrap();
            assert_eq!(says_nothing(words), case["blank"].as_bool().unwrap(), "{words:?}");
        }
    }

    /// #41843 R-3 parity: a message the app draws nowhere (words that say
    /// nothing, as sent or as last edited, no file and no card) is never
    /// unread on the hub either, so the chat's count and the badge's are
    /// what the app counts of the feed (`unreadOf`); one edited from
    /// nothing to words, and a file alone, are (a card alone too:
    /// `a_card_with_no_title_is_counted_unread_as_the_app_draws_it`).
    #[test]
    fn a_blank_message_is_never_counted_unread_as_the_app_draws_none() {
        let mut chat = Chat::new();
        let Actor::Member { member } = chat.member.clone() else { unreachable!() };
        chat.say("Hello", None);
        chat.answer(&["A"]);
        assert_eq!(chat.feed()["unread_count"], 1);
        let thread = chat.thread().id;
        let edit = |chat: &mut Chat, id: &str, text: &str| {
            chat.apply(Actor::Thread { thread: thread.clone() }, Command::ChannelEdit(pill_proto::command::ChannelEdit { message_id: id.to_owned(), text: text.into(), choices: Vec::new() }));
        };
        // Kept whole by the record's trim, trimmed away by the app's.
        // The chat's count and the badge's, step by step: each edit moves both.
        let counts = |chat: &Chat| (chat.feed()["unread_count"].as_u64().unwrap(), unread(&chat.store, &member).unwrap().0);
        let said = chat.answer(&["\u{feff}", "Words", "Soon nothing"]);
        assert_eq!(counts(&chat), (3, 3), "A, Words and Soon nothing; the mark alone is blank");
        edit(&mut chat, &said[2], "\u{feff}");
        assert_eq!(counts(&chat), (2, 2), "edited to nothing: no longer counted");
        let later = chat.answer(&["\u{feff}"]);
        assert_eq!(counts(&chat), (2, 2), "blank as sent: never counted");
        edit(&mut chat, &later[0], "Now words");
        assert_eq!(counts(&chat), (3, 3), "edited to words: counted");
        // A file alone, beside no words.
        let file = AttachmentId::parse("att_01J00000000000000000000000").unwrap();
        let send = ChannelSend { channel: None, to: None, messages: vec!["File".into()], attachments: Vec::new(), reply_to: None, choices: Vec::new() };
        let (id, output) = chat.apply(Actor::Thread { thread: thread.clone() }, Command::ChannelSend(send));
        let Output::ChannelSent { to, .. } = output else { panic!("{output:?}") };
        let ids = sent_ids(&id, 0, std::slice::from_ref(&file));
        chat.apply(Actor::Hub, Command::HubChannelDelivered(ChannelDelivered { channel: NAME.into(), thread: Some(thread.clone()), send: id, sent: 1, to: Some(to), ids, previews: vec![String::new()] }));
        // A blank one taken back: neither.
        let gone = chat.answer(&["\u{feff}"]);
        chat.apply(Actor::Thread { thread: thread.clone() }, Command::ChannelUnsend(pill_proto::command::ChannelUnsend { message_id: gone[0].clone() }));
        let feed = chat.feed();
        let read_at = feed["in_app_read_at"].as_i64().unwrap();
        // The app's `unreadOf`, of the feed it is given.
        let blank = |m: &Value| m["attachments"].as_array().is_none_or(Vec::is_empty) && m.get("card").is_none() && says_nothing(m.get("edited_text").unwrap_or(&m["text"]).as_str().unwrap_or_default());
        let app = feed["messages"].as_array().unwrap().iter().filter(|m| m["side"] == "in" && m.get("unsent").is_none() && !blank(m) && m["at"].as_i64().unwrap() > read_at).count();
        assert_eq!(app, 4, "A, Words, Now words and the file: {feed}");
        assert_eq!(feed["unread_count"].as_u64(), Some(app as u64), "the chat's count is the app's: {feed}");
        assert_eq!(unread(&chat.store, &member).unwrap().0, app as u32, "and the badge's");
    }

    #[test]
    fn a_notification_says_the_words_and_names_a_file() {
        let file = AttachmentId::parse("att_01J00000000000000000000000").unwrap();
        let ids = sent_ids("cmd", 1, std::slice::from_ref(&file));
        let detail = json!({ "ids": ids, "previews": ["Here you go", "menu.pdf"] });
        assert_eq!(notification_body(&detail), "Here you go\n\nmenu.pdf");
        assert_eq!(notification_body(&json!({ "ids": [], "previews": [] })), "New message");
        let two = sent_ids("cmd", 2, &[]);
        assert_eq!(notification_body(&json!({ "ids": two, "previews": ["\u{feff}", "Words"] })), "Words", "no line for one the chat draws nothing for");
    }

    /// M2: a delivery is told of nowhere only when the chat draws nothing
    /// for all of it: any words, any file, any card (titled or not), or one
    /// kept with no words beside its id, and it is.
    #[test]
    fn a_delivery_of_nothing_is_only_blank_words_and_no_file_or_card() {
        let file = AttachmentId::parse("att_01J00000000000000000000000").unwrap();
        let nothing = |messages: usize, files: &[AttachmentId], previews: Value| delivers_nothing(&json!({ "ids": sent_ids("cmd", messages, files), "previews": previews }));
        assert!(nothing(1, &[], json!(["\u{feff}"])));
        assert!(nothing(2, &[], json!(["\u{feff}", " \n"])));
        assert!(!nothing(2, &[], json!(["\u{feff}", "Words"])));
        assert!(!nothing(1, std::slice::from_ref(&file), json!(["\u{feff}", ""])), "a file is drawn");
        let card = sent_ids_with("cmd", 1, &["crd_01J00000000000000000000001".to_owned()]);
        assert!(!delivers_nothing(&json!({ "ids": card, "previews": ["\u{feff}", ""] })), "a card with no title is drawn");
        assert!(!nothing(1, &[], json!([])), "not known to be blank");
        assert!(!delivers_nothing(&json!({ "ids": [], "previews": [] })));
        assert!(!delivers_nothing(&json!({})));
    }

    #[test]
    fn only_the_member_or_his_assistant_thread_reads_it() {
        let mut chat = Chat::new();
        chat.say("Hi", None);
        let assistant = chat.thread();
        assert!(feed(&chat.store, None, Some(&assistant), ChannelInAppFeedArgs::default(), None).is_ok());
        let mut other = assistant.clone();
        other.id = pill_proto::ThreadId::parse("thr_01J00000000000000000000000").unwrap();
        assert!(feed(&chat.store, None, Some(&other), ChannelInAppFeedArgs::default(), None).is_err());
        let named = ChannelInAppFeedArgs { channel: Some("Nowhere".into()), ..ChannelInAppFeedArgs::default() };
        let Actor::Member { member } = &chat.member else { unreachable!() };
        assert!(feed(&chat.store, Some(member), None, named, None).is_err());
    }

    #[test]
    fn the_catalog_entry_needs_nothing_to_set_up() {
        let mut entry = json!({ "id": IN_APP_PLUGIN_ID, "summary": null, "icon_svg": null, "auth": [{ "name": "x" }] });
        dress_catalog(&mut entry);
        assert_eq!(entry["summary"], SUMMARY);
        assert_eq!(entry["auth"], json!([]));
        assert_eq!(entry["pairing"]["mode"], "none");
        assert!(entry["icon_svg"].as_str().is_some_and(|svg| svg.starts_with("<svg")));
    }
}
