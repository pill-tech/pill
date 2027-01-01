//! Email and calendar sends approved in Inbox (NI-W5): the six built-in
//! mail and calendar integrations (`emails`, `google-workspace`,
//! `fastmail`, `microsoft-365`, `apple-calendar`, `vdirsyncer`) never send
//! mail or invitations as the member on a thread's word alone. A thread raises an
//! `outward_draft` part; the member edits it in Inbox and says yes; the hub
//! then sends exactly what the record keeps as approved, once.
//!
//! - **Fail closed** ([`exec_gate`], [`classify_mcp`]): a direct send through
//!   `integration_exec` (Himalaya's `message send`, `template send`, its
//!   whole `smtp` group, in every clap prefix, and `--send` on any verb;
//!   `ical`'s `--invite` and `rsvp`) is refused before anything runs; a
//!   hosted server's send or reply, or a new event with attendees, is held
//!   by [`mcp_gate`] until it names an approved draft, and its arguments
//!   are then built from that draft and the tool's own schema
//!   ([`rewrite_args`]). A new event that names one is that invite, whoever
//!   its own arguments leave out. A change to an event already there, or an RSVP, is
//!   refused unless it says it tells no one: the card does not show which
//!   event it is.
//! - **Microsoft 365** runs on a machine (`stdio_mcp`), so every call of it
//!   goes through the hub (`mcp_proxy::Bridge::outward_drafts`), is classed
//!   by its own tools' names ([`classify_m365`]) and built as Microsoft
//!   Graph takes it ([`rewrite_m365_args`]): the server lists no shape for
//!   a request's body.
//! - **Not `vdirsyncer`**: it syncs folders and sends no invitation, so no
//!   draft goes out through it; what a synced `.ics` makes its server send
//!   is not held here.
//! - **One tool for the CLIs** ([`OUTWARD_SEND_TOOL`]): the hub builds the
//!   message (RFC 5322 / RFC 2045, [`build_mime`]) or the `ical add` argv
//!   ([`ical_argv`]) from the approved draft alone and runs it as
//!   `integration_exec` would, under the same access checks.
//! - **Checked before the yes is spent** ([`prepare`]): the calling thread
//!   is the asking one, the draft's integration, profile and channel match,
//!   no header carries a line break, and every attachment still in the
//!   draft is one the thread may read, unchanged since the yes and its bytes
//!   the ones kept ([`verify_attachments`]: a Deliverable whose head moved
//!   after approval is never sent). Only then is the yes claimed ([`claim`]), under a
//!   random command id so two calls never both see the first one's success.
//! - **Said back** ([`settle`]): the outward action the yes recorded is
//!   resolved with the provider's ids and final recipients, or cancelled
//!   with why, once the provider answered. One the hub stopped in the
//!   middle of is said not confirmed as it starts again
//!   ([`settle_interrupted_sends`]).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use pill_proto::integrations_exec::refused_after_start;
use pill_proto::{Actor, AnswerValue, AskId, Command, Deliverable, DeliverableRevision, Millis, OutwardAction, OutwardActionId, OutwardActionStatus, OutwardAttachment, OutwardDraftChannel, Output, PartSpec, ThreadId};
use serde_json::{json, Map, Value};

use crate::outward_draft::{ApprovedOutwardDraft, DraftRefused};
use crate::way_in::WayIn;

/// The hub's own send of an approved draft through a CLI integration.
pub const OUTWARD_SEND_TOOL: &str = "integration_outward_send";
/// Himalaya.
pub const EMAILS: &str = "emails";
pub const GOOGLE_WORKSPACE: &str = "google-workspace";
pub const FASTMAIL: &str = "fastmail";
/// Softeria's `ms-365-mcp-server`, on a machine of the member's.
pub const MICROSOFT_365: &str = "microsoft-365";
/// `ical`, macOS EventKit.
pub const APPLE_CALENDAR: &str = "apple-calendar";
pub const VDIRSYNCER: &str = "vdirsyncer";
/// The integrations whose sends wait on an approved draft.
pub const GATED: [&str; 6] = [EMAILS, GOOGLE_WORKSPACE, FASTMAIL, MICROSOFT_365, APPLE_CALENDAR, VDIRSYNCER];
/// A hosted server's call names the draft it sends under this argument;
/// the hub takes it out before the call leaves.
pub const DRAFT_ARG: &str = "_pill_outward_draft";
/// The most one attachment may be: 15 MiB.
pub const ATTACHMENT_MOST: u64 = 15 * 1024 * 1024;
/// The most all of a draft's attachments may be together: 25 MiB.
pub const ATTACHMENTS_MOST: u64 = 25 * 1024 * 1024;

/// Whether `integration` is one whose sends wait on an approved draft.
pub fn gated(integration: &str) -> bool {
    GATED.contains(&integration)
}

/// The product feature (`pill_proto::features`) all of this waits for: on a
/// hub that does not offer it ([`WayIn::offers_feature`]) no send is held for
/// Inbox and the hub sends none, as before NI-W5.
pub const OUTWARD_EMAIL_CAL_DRAFTS_FEATURE: &str = "outward_email_cal_drafts";
/// Why `integration_outward_send` is refused there. The yes is not used.
pub const NOT_OFFERED: &str = "feature_disabled: `outward_email_cal_drafts` is not enabled on this hub (its `PILL_HUB_FEATURES` leaves it out; told nothing, a hub offers it). Nothing was sent: send what the member approved with the integration's own commands or tools";

/// Each safety note the built-ins say of drafts held for Inbox: its
/// integration, how it begins, and what stood in its place before (none: it
/// was added).
const DRAFT_NOTES: &[(&str, &str, Option<&str>)] = &[
    (EMAILS, "Sending is held for Inbox:", Some("message send, and compose, reply or forward with --send, send mail as the member: confirm the recipients and the text first.")),
    (FASTMAIL, "Sending, replying, and new events with attendees are held for Inbox:", Some("Draft first: save a draft and show it, and send only when the member explicitly asks to send that message. Sent mail can't be recalled.")),
    (FASTMAIL, "In an outward_draft for this integration,", None),
    (APPLE_CALENDAR, "Invites are held for Inbox:", Some("rsvp answers an invitation, which tells its organizer, and add or update with --invite emails an invitation to each attendee: confirm who first.")),
    (GOOGLE_WORKSPACE, "Sending mail, replying, and new events with attendees are held for Inbox:", None),
    (GOOGLE_WORKSPACE, "In an outward_draft for this integration,", None),
    (MICROSOFT_365, "Sending mail and new events with attendees are held for Inbox:", Some("Mail, Teams messages and invitations go out as the member: show the text and recipients, and send only when asked.")),
    (MICROSOFT_365, "In an outward_draft for this integration,", None),
    (MICROSOFT_365, "Teams messages are not held:", None),
    (VDIRSYNCER, "It sends no invitation, so an outward_draft never goes through it:", None),
];
/// Himalaya's commands blocked at every level so no mail goes past a draft:
/// `smtp`, in each abbreviation it reads.
const DRAFT_BLOCKS: &[&str] = &["sm", "smt", "smtp"];

/// A built-in as it was before its sends were held for Inbox, for a hub that
/// does not offer that ([`OUTWARD_EMAIL_CAL_DRAFTS_FEATURE`]): its notes tell
/// an agent nothing of a draft Pill would send, and Email's `smtp` commands
/// run at the levels they did. Any other entry is left as it is.
pub fn before_drafts(entry: &super::Entry) -> std::borrow::Cow<'_, super::Entry> {
    use std::borrow::Cow;
    if !DRAFT_NOTES.iter().any(|(of, ..)| *of == entry.id) {
        return Cow::Borrowed(entry);
    }
    let mut before = entry.clone();
    let notes: Vec<String> = entry
        .manifest
        .agent_hints
        .safety_notes
        .iter()
        .filter_map(|note| match DRAFT_NOTES.iter().find(|(of, begins, _)| *of == entry.id && note.starts_with(begins)) {
            Some((_, _, was)) => was.map(str::to_owned),
            None => Some(note.clone()),
        })
        .collect();
    let mut raw = entry.raw.read();
    raw["agent_hints"]["safety_notes"] = json!(notes);
    before.manifest.agent_hints.safety_notes = notes;
    if entry.id == EMAILS {
        let blocks = &mut before.manifest.runtime.blocked_subcommands;
        blocks.retain(|words| !matches!(words.as_slice(), [only] if DRAFT_BLOCKS.contains(&only.as_str())));
        raw["runtime"]["blocked_subcommands"] = json!(blocks);
    }
    before.raw = raw.into();
    Cow::Owned(before)
}

/// What the member reads an integration as.
pub fn friendly_name(integration: &str) -> &'static str {
    match integration {
        EMAILS => "Email",
        GOOGLE_WORKSPACE => "Google Workspace",
        FASTMAIL => "Fastmail",
        MICROSOFT_365 => "Microsoft 365",
        APPLE_CALENDAR => "Apple Calendar",
        VDIRSYNCER => "Calendar & Contacts",
        _ => "this integration",
    }
}

// ------------------------------------------------------------- CLI gate

/// Why a direct send through `integration_exec` is refused: what to do
/// instead.
fn draft_first(integration: &str, what: &str) -> String {
    let channel = if integration == APPLE_CALENDAR { "calendar_invite" } else { "email" };
    format!(
        "{what} goes out as the member, so {} never sends it on a thread's word: raise an Inbox ask with an `outward_draft` part (`channel`: `{channel}`, `integration_id`: `{integration}`, `to`, `subject`, `body`) and, once the member approves it, call `{OUTWARD_SEND_TOOL}` with its `ask` and `part`: the hub sends exactly what was approved, once",
        friendly_name(integration)
    )
}

/// `w` names `full` as clap reads an abbreviated subcommand: a non-empty
/// prefix of it.
fn names(w: &str, full: &str) -> bool {
    !w.is_empty() && full.starts_with(w)
}

/// Himalaya's own switches that take no value: what may stand before its
/// command group without hiding it.
const BARE_FLAGS: [&str; 7] = ["--json", "-q", "--quiet", "--debug", "--trace", "-v", "--verbose"];
/// Its command groups whose next word is their verb.
const GROUPS: [&str; 14] = ["message", "messages", "msg", "template", "templates", "tpl", "envelope", "mailbox", "attachment", "flag", "account", "imap", "sieve", "smtp"];

/// How a Himalaya argv sends mail, if it does: `--send` on any verb
/// (`add`, `save`, `new`, `fwd`… too), its whole `smtp` group, or `send`
/// under `message` or `template`, in any prefix clap infers. Where the
/// group and its verb are its first words, what follows them is their own
/// (`message move 42 --to Send` moves). Anywhere else (a flag before or
/// between them may take a value) any word that reads as `send` or `smtp`
/// is one: fails closed.
fn himalaya_sends(argv: &[String]) -> Option<&'static str> {
    let argv: Vec<String> = argv.iter().map(|a| a.trim().to_lowercase()).collect();
    let send_flag = |a: &String| a.strip_prefix("--").and_then(|name| name.split('=').next()).is_some_and(|name| name.len() >= 3 && names(name, "send"));
    if argv.iter().any(send_flag) {
        return Some("Mail sent with `--send`");
    }
    let start = argv.iter().position(|a| !BARE_FLAGS.contains(&a.as_str())).unwrap_or(argv.len());
    let rest = &argv[start..];
    let smtp = |w: &str| w.len() >= 2 && names(w, "smtp");
    let send = |w: &str| names(w, "send");
    let group = rest.first().filter(|g| g.len() >= 2 && GROUPS.iter().any(|full| names(g, full)));
    if let Some(group) = group.filter(|_| rest.get(1).is_none_or(|verb| !verb.starts_with('-'))) {
        let mail = GROUPS[..6].iter().any(|full| names(group, full));
        return if smtp(group) {
            Some("Mail sent over SMTP")
        } else if mail && rest.get(1).is_some_and(|verb| send(verb)) {
            Some("Mail sent")
        } else {
            None
        };
    }
    let mut words = rest.iter().filter(|w| !w.starts_with('-'));
    words.any(|w| smtp(w) || send(w)).then_some("Mail sent")
}

/// A direct send through `integration_exec`, refused before anything runs
/// ([`himalaya_sends`]; `ical`'s `--invite` and `rsvp`). Reads, lists and a
/// draft saved alone pass; so does every `vdirsyncer` call (its `sync` reads
/// too).
pub fn exec_gate(integration: &str, argv: &[String]) -> Result<(), String> {
    match integration {
        EMAILS => himalaya_sends(argv).map_or(Ok(()), |what| Err(draft_first(integration, what))),
        APPLE_CALENDAR => {
            if argv.iter().any(|a| a.starts_with("--inv")) {
                return Err(draft_first(integration, "An invitation emailed to attendees"));
            }
            if argv.iter().filter(|a| !a.starts_with('-')).any(|w| w.trim().len() >= 2 && names(&w.trim().to_lowercase(), "rsvp")) {
                return Err("an RSVP tells the event's organizer, and an Inbox draft does not show which event it answers: the member answers it in Calendar".into());
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

// ------------------------------------------------------------ MCP classing

/// What a hosted server's call sends, when it sends anything outward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpOutward {
    Email,
    Invite,
    /// A change to an event already there that may tell its guests, or an
    /// RSVP: never sent, as the draft's card does not show which event.
    Unshown,
}

impl McpOutward {
    fn channel(self) -> OutwardDraftChannel {
        match self {
            McpOutward::Email => OutwardDraftChannel::Email,
            McpOutward::Invite | McpOutward::Unshown => OutwardDraftChannel::CalendarInvite,
        }
    }
}

/// A tool name's words, lowercase: split on anything not a letter or digit
/// and at a lower-to-upper case change (`sendMessage` is `send`,
/// `message`).
fn name_words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut last_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            last_lower = false;
            continue;
        }
        if c.is_uppercase() && last_lower && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        last_lower = c.is_lowercase() || c.is_ascii_digit();
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// Whether a value names anyone: a non-empty list, object or text.
fn names_anyone(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::String(text)) => !text.trim().is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        _ => false,
    }
}

/// How deep a call's arguments are read.
const ARG_DEPTH: usize = 4;

/// The objects of a call's arguments, down to [`ARG_DEPTH`], lists read
/// through (`event`, `resource`, `requestBody`, where a server nests one).
fn arg_levels(args: &Value) -> Vec<&Map<String, Value>> {
    fn walk<'a>(value: &'a Value, depth: usize, out: &mut Vec<&'a Map<String, Value>>) {
        match value {
            Value::Object(map) => {
                out.push(map);
                if depth < ARG_DEPTH {
                    map.values().for_each(|inner| walk(inner, depth + 1, out));
                }
            }
            Value::Array(items) if depth < ARG_DEPTH => items.iter().for_each(|item| walk(item, depth + 1, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(args, 0, &mut out);
    out
}

/// An argument that lists who an event is with, whatever a server calls it
/// (`attendees`, `attendeeEmails`, `participants`).
fn people_arg(key: &str) -> bool {
    let key = key.to_lowercase();
    ["attendee", "participant", "guest", "invitee"].iter().any(|w| key.contains(w))
}

fn has_attendees(args: &Value) -> bool {
    arg_levels(args).iter().any(|map| map.iter().any(|(key, value)| people_arg(key) && !key.to_lowercase().contains("remov") && names_anyone(Some(value))))
}

/// An argument that says whether an event's guests are told.
fn notify_arg(key: &str) -> bool {
    let key = key.to_lowercase().replace('_', "");
    key == "sendupdates" || key.contains("notif")
}

/// Whether the call tells anyone of an event (`sendUpdates` `all` or
/// `externalOnly`, `sendNotifications` true).
fn notifies(args: &Value) -> bool {
    arg_levels(args).iter().any(|map| {
        map.iter().any(|(key, value)| {
            notify_arg(key)
                && match value {
                    Value::String(said) => matches!(said.to_lowercase().replace('_', "").as_str(), "all" | "externalonly" | "true" | "yes"),
                    Value::Bool(on) => *on,
                    _ => false,
                }
        })
    })
}

/// Whether the call names an approved draft ([`DRAFT_ARG`]), rightly placed
/// or not: a new event that does is the invite it approved, its guests the
/// draft's to say.
fn names_draft(args: &Value) -> bool {
    arg_levels(args).iter().any(|map| map.get(DRAFT_ARG).is_some_and(|draft| !draft.is_null()))
}

/// Whether the call says, in an argument its tool lists, that no one is
/// told (`notificationLevel: "NONE"`, `sendUpdates: "none"`). Unset is never
/// that: Google tells every guest by default. One the tool does not list is
/// never read as it, since the server would drop it.
fn tells_no_one(args: &Value, schema: &Value) -> bool {
    let Some(args) = args.as_object() else { return false };
    let said: Vec<&Value> = args.iter().filter(|(key, _)| notify_arg(key) && properties(schema, schema).is_some_and(|listed| listed.contains_key(*key))).map(|(_, value)| value).collect();
    !said.is_empty() && said.iter().all(|value| matches!(value, Value::Bool(false)) || value.as_str().is_some_and(|v| v.trim().eq_ignore_ascii_case("none")))
}

/// Google Workspace's servers that are neither its mail nor its calendar:
/// Chat's messages, a comment's reply in Drive or Docs, a task moved, are no
/// email and no invite.
const NOT_MAIL_OR_CALENDAR: [&str; 7] = ["chatmcp.googleapis.com", "drivemcp.googleapis.com", "docsmcp.googleapis.com", "sheetsmcp.googleapis.com", "slidesmcp.googleapis.com", "tasksmcp.googleapis.com", "people.googleapis.com"];

/// Whether a hosted server is one of mail or calendars, by its address:
/// any not known to be another kind is.
pub fn mail_or_calendar_server(url: &str) -> bool {
    let host = url.strip_prefix("https://").unwrap_or(url).split(['/', ':', '?']).next().unwrap_or_default();
    !NOT_MAIL_OR_CALENDAR.contains(&host)
}

/// What a hosted mail or calendar server's `tools/call` of `tool` with
/// `args` sends outward, if anything: a send, reply or forward of mail
/// (creating a draft stays open); a new event with attendees or
/// notifications, or that names a draft ([`names_draft`]; one of the
/// member's alone that names none stays open); and, never sent
/// ([`McpOutward::Unshown`]), an RSVP or any change to an event already
/// there, unless it says no one is told ([`tells_no_one`]) and adds no one.
/// `schema` is the tool's own `inputSchema`. Microsoft 365's are classed by
/// name ([`classify_m365`]). None for any other integration but Google
/// Workspace and Fastmail.
pub fn classify_mcp(integration: &str, tool: &str, args: &Value, schema: &Value) -> Option<McpOutward> {
    if !matches!(integration, GOOGLE_WORKSPACE | FASTMAIL | MICROSOFT_365) {
        return None;
    }
    let words = name_words(tool);
    if integration == MICROSOFT_365 {
        return classify_m365(&words, args);
    }
    let any = |of: &[&str]| words.iter().any(|said| of.contains(&said.as_str()));
    let event = any(&["event", "events", "invite", "invites", "invitation", "invitations", "meeting", "meetings", "appointment"]);
    let sends = any(&["send", "submit", "submission"]);
    if words.iter().any(|w| w.starts_with("rsvp")) || ((event || any(&["calendar"])) && any(&["respond", "accept", "decline"])) {
        return Some(McpOutward::Unshown);
    }
    if event || any(&["calendar", "calendars"]) {
        if sends {
            return Some(McpOutward::Invite);
        }
        let people = words.iter().any(|w| people_arg(w));
        if !people && any(&["create", "insert", "add", "quick", "import", "new", "schedule", "book"]) {
            return (has_attendees(args) || notifies(args) || names_draft(args)).then_some(McpOutward::Invite);
        }
        let changes = any(&["update", "patch", "edit", "modify", "move", "delete", "remove", "cancel", "reschedule", "set", "change"]);
        if !changes && any(&["get", "list", "search", "find", "read", "fetch", "query", "suggest", "check", "view", "show", "export"]) {
            return None;
        }
        // A calendar itself (its name, its colour), no event of it.
        if !event && !has_attendees(args) && !notifies(args) {
            return None;
        }
        return (has_attendees(args) || notifies(args) || !tells_no_one(args, schema)).then_some(McpOutward::Unshown);
    }
    if sends || (any(&["reply", "forward", "fwd"]) && !any(&["draft"])) {
        return Some(McpOutward::Email);
    }
    None
}

/// Microsoft 365's tools (`@softeria/ms-365-mcp-server` 0.207.2, by their
/// Graph addresses) that send a new message, built from the draft
/// ([`rewrite_m365_args`]).
const M365_SENDS: [&str; 2] = ["send-mail", "send-shared-mailbox-mail"];
/// Those that send a draft the server keeps.
const M365_DRAFT_SENDS: [&str; 2] = ["send-draft-message", "send-shared-mailbox-draft"];
/// Those that answer or forward a message.
const M365_REPLIES: [&str; 6] = ["reply-mail-message", "reply-all-mail-message", "forward-mail-message", "reply-shared-mailbox-mail", "reply-all-shared-mailbox-mail", "forward-shared-mailbox-mail"];
/// Those that make an event: Graph invites whoever its `attendees` name.
const M365_NEW_EVENTS: [&str; 3] = ["create-calendar-event", "create-specific-calendar-event", "create-shared-calendar-event"];
/// Those that change, cancel, forward or answer one already there, which
/// may tell its guests or its organizer.
const M365_EVENT_CHANGES: [&str; 11] = [
    "update-calendar-event",
    "update-specific-calendar-event",
    "update-shared-calendar-event",
    "delete-calendar-event",
    "delete-specific-calendar-event",
    "delete-shared-calendar-event",
    "cancel-calendar-event",
    "forward-calendar-event",
    "accept-calendar-event",
    "decline-calendar-event",
    "tentatively-accept-calendar-event",
];
/// Those that carry any request at all, a send included. The manifest offers
/// neither; one a server lists all the same is never let through.
const M365_ANY_REQUEST: [&str; 2] = ["graph-batch", "execute-tool"];
/// Words of its tools whose sends are no mail and no invitation: Teams,
/// groups, tasks and notes.
const M365_ELSEWHERE: [&str; 15] = ["chat", "chats", "channel", "channels", "team", "teams", "group", "groups", "activity", "planner", "todo", "task", "tasks", "onenote", "sharepoint"];

/// What a Microsoft 365 tool sends, by its name (`words`): each the pinned
/// server has as its Graph address says, and any other, one a later version
/// adds, held where it reads as sending mail or telling an event's guests.
fn classify_m365(words: &[String], args: &Value) -> Option<McpOutward> {
    let name = words.join("-");
    let name = name.as_str();
    if [&M365_SENDS[..], &M365_DRAFT_SENDS, &M365_REPLIES, &M365_ANY_REQUEST].iter().any(|of| of.contains(&name)) {
        return Some(McpOutward::Email);
    }
    if M365_EVENT_CHANGES.contains(&name) {
        return Some(McpOutward::Unshown);
    }
    // A body given as text, however its key is spelled, goes to Graph as it
    // is, unread here: held.
    let unread = || args.as_object().is_some_and(|args| args.iter().any(|(key, body)| m365_key(key) == "body" && !body.is_object() && says_something(body)));
    let invites = || (has_attendees(args) || notifies(args) || names_draft(args) || unread()).then_some(McpOutward::Invite);
    if M365_NEW_EVENTS.contains(&name) {
        return invites();
    }
    let any = |of: &[&str]| words.iter().any(|said| of.contains(&said.as_str()));
    let first = |of: &[&str]| words.first().is_some_and(|said| of.contains(&said.as_str()));
    let sends = any(&["send", "resend", "submit", "reply", "forward", "fwd"]);
    // A draft made or changed, whatever it answers, goes nowhere.
    if any(&["draft", "drafts"]) && first(&["create", "save", "update", "add", "delete"]) && !any(&["send", "resend", "submit"]) {
        return None;
    }
    if !sends && first(&["get", "list", "search", "find", "read", "download", "parse", "verify", "copilot"]) {
        return None;
    }
    let event = any(&["event", "events", "appointment", "appointments", "invite", "invites", "invitation", "invitations"]) || (any(&["meeting", "meetings"]) && !any(&["online"]));
    let calendar = event || any(&["calendar", "calendars"]);
    let elsewhere = any(&M365_ELSEWHERE);
    if sends && (any(&["mail", "mails", "email", "emails", "mailbox", "inbox", "outlook"]) || !(calendar || elsewhere)) {
        return Some(McpOutward::Email);
    }
    if !calendar || (elsewhere && first(&["invite"])) {
        return None;
    }
    if sends || first(&["invite"]) || any(&["accept", "decline", "respond", "rsvp", "cancel", "propose", "reschedule"]) {
        return Some(McpOutward::Unshown);
    }
    // Someone added to an event, or taken off it, is told.
    if words.iter().any(|word| people_arg(word)) {
        return Some(McpOutward::Unshown);
    }
    // A calendar itself, or what hangs on an event and tells no one.
    if !event || any(&["reminder", "reminders", "attachment", "attachments", "permission", "permissions", "category", "categories"]) {
        return None;
    }
    if any(&["create", "add", "insert", "new", "schedule", "book", "quick", "import"]) {
        return invites();
    }
    Some(McpOutward::Unshown)
}

/// Why Pill never sends through this Microsoft 365 tool, approved draft or
/// not; none for the five it builds from one.
fn m365_never(tool: &str, words: &[String], kind: McpOutward) -> Option<String> {
    let name = words.join("-");
    let name = name.as_str();
    if kind == McpOutward::Unshown {
        return Some(format!("`{tool}` changes, cancels, forwards or answers an event as the member, and may tell its guests or its organizer. An Inbox draft does not show the member which event it is, so Pill never sends it: the member does it in Outlook"));
    }
    if M365_REPLIES.contains(&name) {
        return Some(format!("`{tool}` sends to people and carries a message the Inbox draft does not show the member, so Pill never sends it. Send a new message instead: `send-mail` with an approved draft (`{DRAFT_ARG}`). Or save the answer with `create-reply-draft`, for the member to send from Outlook"));
    }
    if M365_SENDS.contains(&name) || M365_DRAFT_SENDS.contains(&name) || M365_NEW_EVENTS.contains(&name) {
        return None;
    }
    Some(format!("Pill does not know what `{tool}` would send, so it never does: use `send-mail` or `create-calendar-event` with an approved draft (`{DRAFT_ARG}`)"))
}

// ------------------------------------------------------------ checks

/// A header value with a line break or another control character: never
/// sent (it would start a header or a part of its own).
fn header_safe(field: &str, value: &str) -> Result<(), String> {
    if value.chars().any(|c| c.is_control()) {
        return Err(format!("the approved draft's `{field}` holds a line break or control character: it is never sent as a header"));
    }
    Ok(())
}

/// The bare address of `Name <addr>` or `addr`.
pub fn address_of(entry: &str) -> &str {
    let entry = entry.trim();
    match (entry.rfind('<'), entry.rfind('>')) {
        (Some(open), Some(close)) if close > open => entry[open + 1..close].trim(),
        _ => entry,
    }
}

fn is_address(entry: &str) -> bool {
    let addr = address_of(entry);
    let mut halves = addr.splitn(2, '@');
    let (local, domain) = (halves.next().unwrap_or_default(), halves.next().unwrap_or_default());
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !addr.chars().any(|c| c.is_whitespace() || matches!(c, '<' | '>' | ',' | ';' | '"'))
}

/// The approved draft's headers, held to one line each, with someone to
/// send to, each an address.
pub fn guard_headers(approved: &ApprovedOutwardDraft) -> Result<(), String> {
    if approved.to.iter().all(|to| to.trim().is_empty()) {
        return Err("the approved draft goes to no one: `to` is empty".into());
    }
    for to in &approved.to {
        header_safe("to", to)?;
        if !is_address(to) {
            return Err(format!("the approved draft's `to` holds {to:?}, which is not an address"));
        }
    }
    for cc in &approved.cc {
        header_safe("cc", cc)?;
        if !is_address(cc) {
            return Err(format!("the approved draft's `cc` holds {cc:?}, which is not an address"));
        }
    }
    header_safe("subject", &approved.subject)?;
    if let Some(from) = &approved.from_label {
        header_safe("from_label", from)?;
    }
    for fact in &approved.event_meta {
        header_safe("event_meta", &fact.label)?;
        header_safe("event_meta", &fact.value)?;
    }
    for file in &approved.attachments {
        header_safe("attachments", &file.name)?;
    }
    Ok(())
}

fn small_enough(label: &str, size: u64) -> Result<(), String> {
    if size > ATTACHMENT_MOST {
        return Err(format!("{label} is over {} MiB: too large to send", ATTACHMENT_MOST / (1024 * 1024)));
    }
    Ok(())
}

/// One attachment checked at send time.
#[derive(Clone, Debug)]
pub struct VerifiedAttachment {
    pub name: String,
    pub media_type: String,
    pub size: u64,
    /// Its bytes, the very ones kept (their SHA-256 checked).
    pub bytes: Vec<u8>,
}

/// `bytes` are those `sha256` names (hex, any case).
fn hashes_to(bytes: &[u8], sha256: &str) -> bool {
    use sha2::Digest as _;
    let hash: String = sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    hash.eq_ignore_ascii_case(sha256.trim())
}

/// Every attachment still in the approved draft (those the member took out
/// in Inbox are gone from it), checked at send time: one that names
/// nothing, that the calling thread may not read, that is archived or no
/// longer kept, a Deliverable whose head revision is newer than the yes
/// (changed after approval), bytes that are not the ones kept (their size
/// and SHA-256), a size other than the one declared, or past
/// [`ATTACHMENT_MOST`] each or [`ATTACHMENTS_MOST`] together, refuses the
/// whole send. One the record could not be read for is
/// [`DraftRefused::Unread`], never one the thread may not read.
pub async fn verify_attachments(way: &WayIn, thread: &ThreadId, approved: &ApprovedOutwardDraft) -> Result<Vec<VerifiedAttachment>, DraftRefused> {
    let mut out = Vec::new();
    let mut total: u64 = 0;
    for (index, file) in approved.attachments.iter().enumerate() {
        let label = if file.name.trim().is_empty() { format!("attachment {}", index + 1) } else { format!("`{}`", file.name) };
        let checked = match (&file.deliverable, &file.attachment) {
            (Some(_), _) => verify_deliverable(way, thread, approved, file, &label).await?,
            (None, Some(_)) => verify_kept(way, thread, approved, file, &label).await?,
            (None, None) => return Err(format!("{label} names neither a Deliverable nor a file: it is never sent").into()),
        };
        if file.size.is_some_and(|declared| declared != checked.size) {
            return Err(format!("{label} is not the size it was approved at: changed since, so it is never sent").into());
        }
        total = total.saturating_add(checked.size);
        if total > ATTACHMENTS_MOST {
            return Err(format!("the draft's files are over {} MiB together: too large to send", ATTACHMENTS_MOST / (1024 * 1024)).into());
        }
        out.push(checked);
    }
    Ok(out)
}

async fn verify_deliverable(way: &WayIn, thread: &ThreadId, approved: &ApprovedOutwardDraft, file: &OutwardAttachment, label: &str) -> Result<VerifiedAttachment, DraftRefused> {
    let Some(id) = file.deliverable.clone() else { return Err(format!("{label} names no Deliverable").into()) };
    let gone = || format!("{label} is not a Deliverable this thread may read now: it is never sent");
    let actor = Actor::Thread { thread: thread.clone() };
    let looked = id.clone();
    let found = way
        .record
        .read(move |store| {
            // Read as the calling thread: one it may not see reads as not
            // there. Any other failure says nothing of what it may see.
            match store.deliverable_get(&actor, &pill_proto::DeliverableGetArgs { deliverable: looked.clone() }) {
                Ok(_) => {}
                Err(pill_record::StoreError::Refused(_)) => return Ok(None),
                Err(err) => return Err(err),
            }
            let Some(row) = store.find::<Deliverable>(looked.as_str())? else { return Ok(None) };
            let head = match &row.head_revision {
                Some(head) => store.find::<DeliverableRevision>(head.as_str())?,
                None => None,
            };
            Ok(Some((row, head)))
        })
        .await
        .map_err(|err| {
            eprintln!("pill-hub: whether thread {thread} may send deliverable {id} could not be read: {err}");
            DraftRefused::Unread(format!("whether this thread may read {label}"))
        })?;
    let Some((row, head)) = found else { return Err(gone().into()) };
    if row.archived {
        return Err(format!("{label} was archived: it is never sent").into());
    }
    // Of the draft's own project, when it has one: never another's.
    if approved.project.is_some() && row.project.is_some() && row.project != approved.project {
        return Err(gone().into());
    }
    let Some(head) = head.filter(|head| head.deliverable == row.id) else { return Err(format!("{label} has no revision to send").into()) };
    if head.created_at > approved.approved_at {
        return Err(format!("{label} changed after the member approved the draft: ask again with it as it is now").into());
    }
    let size = head.byte_size;
    let media_type = file.media_type.clone().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| row.media_type.clone());
    small_enough(label, size)?;
    let sha256 = head.sha256.clone();
    let bytes = crate::deliverables::materialized_or_why(way, &way.record, &row, head).await.map_err(|err| {
        if err.code != crate::deliverables::RECORD_UNREAD {
            return DraftRefused::Refused(format!("{label}'s bytes could not be read: it is never sent"));
        }
        eprintln!("pill-hub: the revision deliverable {} rests on could not be read for a send: {}", row.id, err.message);
        DraftRefused::Unread(format!("the bytes of {label}"))
    })?;
    if bytes.len() as u64 != size || !hashes_to(&bytes, &sha256) {
        return Err(format!("{label}'s bytes are not the revision approved: it is never sent").into());
    }
    Ok(VerifiedAttachment { name: file.name.clone(), media_type, size, bytes })
}

async fn verify_kept(way: &WayIn, thread: &ThreadId, approved: &ApprovedOutwardDraft, file: &OutwardAttachment, label: &str) -> Result<VerifiedAttachment, DraftRefused> {
    let Some(id) = file.attachment.clone() else { return Err(format!("{label} names no file").into()) };
    let gone = || format!("{label} is not a file this thread may read now: it is never sent");
    let unread = || DraftRefused::Unread(format!("whether this thread may read {label}"));
    let sender = way.sender_read(&Actor::Thread { thread: thread.clone() }).await.map_err(|err| {
        eprintln!("pill-hub: who thread {thread} sends as could not be read: {err}");
        unread()
    })?;
    let found = crate::deliverables::kept_seen_read(way, thread, sender, vec![id.clone()], approved.project.clone()).await;
    if !found.seen.contains(&id) {
        return Err(if found.unread { unread() } else { gone().into() });
    }
    let uploads = crate::deliverables::stores_of(way).uploads;
    let wanted = id.clone();
    let meta = tokio::task::spawn_blocking(move || crate::attachments::recall(&uploads, &wanted)).await.ok().flatten().ok_or_else(gone)?;
    let media_type = file.media_type.clone().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| meta.mime.clone());
    small_enough(label, meta.size)?;
    let bytes = tokio::fs::read(&meta.path).await.map_err(|_| gone())?;
    if bytes.len() as u64 != meta.size || !hashes_to(&bytes, &meta.sha256) {
        return Err(format!("{label} changed since it was kept: it is never sent").into());
    }
    Ok(VerifiedAttachment { name: file.name.clone(), media_type, size: meta.size, bytes })
}

/// An approved draft checked for a send by `thread` through `integration`
/// as `channel`: the yes still good, the calling thread the one that
/// asked, its integration (and profile, when it names one) this one, its
/// channel this one, its headers one line each, every attachment checked
/// ([`verify_attachments`]). Nothing is claimed: a refusal here never
/// spends the yes.
pub async fn prepare(way: &WayIn, thread: &ThreadId, ask: &AskId, part: &str, integration: &str, channel: OutwardDraftChannel) -> Result<(ApprovedOutwardDraft, Vec<VerifiedAttachment>), String> {
    let approved = crate::outward_draft::approved_from_record(way, ask, part).await?;
    if approved.thread.as_ref() != Some(thread) {
        return Err("that draft was asked by another thread: only the thread that asked sends it".into());
    }
    check_target(&approved, integration, None, channel)?;
    guard_headers(&approved)?;
    let files = verify_attachments(way, thread, &approved).await?;
    Ok((approved, files))
}

/// The draft's integration, profile and channel are these.
fn check_target(approved: &ApprovedOutwardDraft, integration: &str, profile_key: Option<&(dyn Fn(&str) -> bool + Sync)>, channel: OutwardDraftChannel) -> Result<(), String> {
    match approved.integration_id.as_deref() {
        Some(id) if id.eq_ignore_ascii_case(integration) => {}
        Some(other) => return Err(format!("that draft was approved to go through `{other}`, not `{integration}`")),
        None => return Err(format!("that draft names no `integration_id`: it was not approved to go through `{integration}`")),
    }
    if let (Some(profile), Some(matches)) = (&approved.profile_id, profile_key) {
        if !matches(profile.as_str()) {
            return Err("that draft was approved for another of this integration's profiles".into());
        }
    }
    if approved.channel != channel {
        return Err(format!("that draft is a {}, not a {}", approved.channel.as_str().replace('_', " "), channel.as_str().replace('_', " ")));
    }
    Ok(())
}

// ------------------------------------------------------------ claim & settle

/// A command id no other call shares, so the record's replay of one
/// command id never hands a second caller the first one's success.
fn nonce_id(prefix: &str) -> String {
    let mut nonce = [0u8; 16];
    if getrandom::fill(&mut nonce).is_err() {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        return format!("{prefix}-{at:032x}-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    }
    format!("{prefix}-{:032x}", u128::from_be_bytes(nonce))
}

/// The yes spent, at once and once (`hub.answer_used`): refused when it was
/// spent already, by this call or another.
pub async fn claim(way: &WayIn, approved: &ApprovedOutwardDraft) -> Result<(), String> {
    let used = Command::HubAnswerUsed(pill_proto::command::AnswerUse { ask: approved.ask.clone(), part: approved.part.clone(), draft: None, spend: None, last_message: None, unapplied: None });
    match way.record.hub(nonce_id("outward-send"), used).await.map(|applied| applied.output) {
        Ok(Output::AnswerUsed) => Ok(()),
        Ok(Output::AnswerNotUsed { reason, .. }) => Err(format!("the member's yes could not be used: {reason}")),
        Ok(other) => Err(format!("the member's yes could not be used: {other:?}")),
        Err(rejected) => Err(format!("the member's yes could not be used: {rejected}")),
    }
}

/// A line cut to `most` characters, every run of whitespace and control
/// character one space.
fn one_line(text: &str, most: usize) -> String {
    let line = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    line.chars().take(most).collect::<String>().trim_end().to_owned()
}

/// Starts why a send failed when no provider answered: it may have gone
/// all the same, so it is never said not to have.
const UNCONFIRMED: &str = "unconfirmed: ";

/// The key a dispatch answers under, with why, once the yes is spent and the
/// run is known never to have begun ([`super::exec_claiming`]): its machine
/// refused it as it restarted or stopped, or it was never sent there. Never
/// weighed as a refusal's words are, and never said to be unconfirmed.
pub const NOT_SENT_KEY: &str = "not_sent";

/// How a cancelled outward action's summary starts: Inbox's card reads
/// which it was from it (`client/app/src/asks/outwardDraft.ts`).
const NOT_SENT: &str = "Not sent";
const NOT_CONFIRMED: &str = "Not confirmed";

/// What a provider said of a send: its ids (`message_id`, `thread_id`,
/// `event_id`, `html_link`) and who it went to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sent {
    pub references: Vec<String>,
    pub recipients: Vec<String>,
}

/// The ids a provider's answer carries, found anywhere in it: `id`,
/// `messageId`, `threadId`, `eventId`, `htmlLink` and their snake-case
/// forms, each as `key: value`.
pub fn provider_ids(answer: &Value) -> Vec<String> {
    const KEYS: [(&str, &str); 12] = [
        ("messageId", "message_id"),
        ("message_id", "message_id"),
        ("threadId", "thread_id"),
        ("thread_id", "thread_id"),
        ("eventId", "event_id"),
        ("event_id", "event_id"),
        ("htmlLink", "html_link"),
        ("html_link", "html_link"),
        ("iCalUID", "ical_uid"),
        ("emailId", "message_id"),
        ("id", "id"),
        ("uid", "uid"),
    ];
    let mut found = Vec::new();
    fn walk(value: &Value, found: &mut Vec<String>, depth: usize) {
        if depth > 6 || found.len() >= 8 {
            return;
        }
        match value {
            Value::Object(map) => {
                for (key, said) in map {
                    if let Some((_, name)) = KEYS.iter().find(|(k, _)| k == key) {
                        if let Some(text) = said.as_str().map(str::to_owned).or_else(|| said.as_i64().map(|n| n.to_string())) {
                            let line = one_line(&format!("{name}: {text}"), pill_proto::OUTWARD_REFERENCE_MOST);
                            if !text.trim().is_empty() && !found.contains(&line) {
                                found.push(line);
                            }
                        }
                    }
                    walk(said, found, depth + 1);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, found, depth + 1)),
            // An MCP result's text item may itself be JSON.
            Value::String(text) if text.trim_start().starts_with('{') => {
                if let Ok(inner) = serde_json::from_str::<Value>(text) {
                    walk(&inner, found, depth + 1);
                }
            }
            _ => {}
        }
    }
    walk(answer, &mut found, 0);
    found
}

/// The outward action the yes recorded, settled: resolved with what the
/// provider said (`Ok`), or cancelled with why (`Err`). Best effort: a
/// failure to write it is the send's to report, never a second send.
pub async fn settle(way: &WayIn, approved: &ApprovedOutwardDraft, outcome: Result<Sent, String>) -> Result<(), String> {
    let id = approved.outward_action_id.clone();
    let had = id.clone();
    let action = way.record.read(move |store| store.find::<OutwardAction>(had.as_str())).await.map_err(|err| err.to_string())?;
    let mut references = action.map(|a| a.references).unwrap_or_default();
    let record = match outcome {
        Ok(sent) => {
            for reference in sent.references {
                let line = one_line(&reference, pill_proto::OUTWARD_REFERENCE_MOST);
                if !line.is_empty() && !references.iter().any(|r| r.eq_ignore_ascii_case(&line)) {
                    references.push(line);
                }
            }
            references.truncate(pill_proto::OUTWARD_REFERENCES_MOST);
            let to = if sent.recipients.is_empty() { approved.to.iter().chain(&approved.cc).cloned().collect::<Vec<_>>() } else { sent.recipients };
            let counterparty = one_line(&to.join(", "), pill_proto::OUTWARD_COUNTERPARTY_MOST);
            pill_proto::OutwardRecord {
                id: Some(id),
                project: None,
                kind: None,
                counterparty: (!counterparty.is_empty()).then_some(counterparty),
                references: Some(references),
                summary: None,
                status: Some(OutwardActionStatus::Resolved),
                item: None,
                thread_settles_draft: false,
            }
        }
        Err(why) => cancelled(id, &why),
    };
    way.record.hub(nonce_id("outward-settle"), Command::OutwardRecord(record)).await.map(|_| ()).map_err(|err| err.to_string())
}

/// An outward action cancelled with `why`: not confirmed where that starts
/// [`UNCONFIRMED`], else not sent.
fn cancelled(id: OutwardActionId, why: &str) -> pill_proto::OutwardRecord {
    let (said, why) = why.strip_prefix(UNCONFIRMED).map_or((NOT_SENT, why), |why| (NOT_CONFIRMED, why));
    let summary = one_line(&format!("{said}: {}", one_line(why, 240)), pill_proto::OUTWARD_SUMMARY_MOST);
    pill_proto::OutwardRecord { id: Some(id), project: None, kind: None, counterparty: None, references: None, summary: Some(summary), status: Some(OutwardActionStatus::Cancelled), item: None, thread_settles_draft: false }
}

/// The emails and invites this hub was sending as it stopped, settled as it
/// starts, before any node joins: each approved draft whose yes was spent
/// and whose outward action is still open. What came of it is not known, so
/// it is said not confirmed, never left as being sent. One settled already,
/// one whose yes is unspent, and any other outward action are left alone. So is
/// an action that cannot be read, or whose draft's ask cannot be, and it keeps
/// no other from being settled. Each thread's asks are read once, however many
/// of its actions are open, as the hub waits on this to start.
pub async fn settle_interrupted_sends(record: &crate::record::Record) {
    let found = record
        .read(|store| {
            let mut open: BTreeMap<ThreadId, Vec<OutwardActionId>> = BTreeMap::new();
            for action in store.outward_actions_open()? {
                if let Some(thread) = action.thread {
                    open.entry(thread).or_default().push(action.id);
                }
            }
            let mut found = Vec::new();
            for (thread, actions) in open {
                let asks = store.outward_asks_of_thread_lenient(&thread)?;
                let sending: BTreeSet<&OutwardActionId> = asks.iter().flat_map(|ask| &ask.parts).filter_map(was_sending).collect();
                found.extend(actions.into_iter().filter(|action| sending.contains(action)));
            }
            Ok(found)
        })
        .await;
    let found = match found {
        Ok(found) => found,
        Err(err) => return eprintln!("pill-hub: the emails and invites it was sending as it stopped were not looked at: {err}"),
    };
    for id in found {
        let settled = cancelled(id.clone(), &format!("{UNCONFIRMED}the hub restarted while sending"));
        if let Err(err) = record.hub(nonce_id("outward-restart"), Command::OutwardRecord(settled)).await {
            eprintln!("pill-hub: outward action {id}, being sent as the hub stopped, was not settled: {err}");
        }
    }
}

/// The action `slot` recorded, where it is an approved email or invite whose
/// yes was spent.
fn was_sending(slot: &pill_proto::Part) -> Option<&OutwardActionId> {
    let PartSpec::OutwardDraft { outward_action_id: Some(action), channel: OutwardDraftChannel::Email | OutwardDraftChannel::CalendarInvite, .. } = &slot.spec else { return None };
    slot.answer.as_ref().is_some_and(|given| matches!(given.value, AnswerValue::Yes) && given.used.is_some()).then_some(action)
}

/// Whether a thread says how `action` went, on a hub that sends drafts: not
/// where it is an approved draft's of an integration whose sends the hub
/// makes ([`GATED`]). Any other draft's integration (a plugin's, one that
/// sends by its own tools, none named) is called by the thread itself, so
/// its thread alone knows. Not known (the record not read, or an ask that may be
/// its draft's): never.
pub async fn thread_settles(record: &crate::record::Record, action: &OutwardActionId) -> bool {
    let id = action.clone();
    let hubs = record
        .read(move |store| {
            let Some(action) = store.find::<OutwardAction>(id.as_str())? else { return Ok(false) };
            // Whose draft it is cannot be looked up.
            let Some(thread) = action.thread else { return Ok(true) };
            store.outward_action_is_gated_draft(&thread, &id, |integration| gated(&integration.trim().to_lowercase()))
        })
        .await;
    hubs.is_ok_and(|hubs| !hubs)
}

// ------------------------------------------------------------ MIME

const B64_LINE: usize = 76;

fn b64_lines(bytes: &[u8]) -> String {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut out = String::with_capacity(encoded.len() + encoded.len() / B64_LINE * 2 + 2);
    for chunk in encoded.as_bytes().chunks(B64_LINE) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push_str("\r\n");
    }
    out
}

/// A header's words, as RFC 2047 says when any is not ASCII.
fn encoded_word(text: &str) -> String {
    use base64::Engine as _;
    if text.is_ascii() {
        return text.to_owned();
    }
    format!("=?UTF-8?B?{}?=", base64::engine::general_purpose::STANDARD.encode(text.as_bytes()))
}

/// `Name <addr>` with its name encoded where it is not ASCII; a bare
/// address as it is.
fn mailbox(entry: &str) -> String {
    let entry = entry.trim();
    let addr = address_of(entry);
    let name = entry.rfind('<').map(|open| entry[..open].trim().trim_matches('"').trim()).unwrap_or_default();
    if name.is_empty() {
        return addr.to_owned();
    }
    if name.is_ascii() {
        let quoted = name.replace(['\\', '"'], "");
        return format!("\"{quoted}\" <{addr}>");
    }
    format!("{} <{addr}>", encoded_word(name))
}

/// A file's name, safe in `Content-Disposition`: no path, quote, backslash
/// or control character; an ASCII fallback beside its UTF-8 name
/// (RFC 2231).
fn disposition(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let clean: String = base.chars().filter(|c| !c.is_control() && !matches!(c, '"' | '\\' | '/')).collect();
    let clean = if clean.trim().is_empty() { "attachment".to_owned() } else { clean.trim().to_owned() };
    let ascii: String = clean.chars().map(|c| if c.is_ascii() && c != ';' { c } else { '_' }).collect();
    if clean.is_ascii() && !clean.contains(';') {
        return format!("attachment; filename=\"{ascii}\"");
    }
    let encoded: String = clean
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

/// A media type safe in a header, else `application/octet-stream`.
fn media_type_header(media: &str) -> String {
    let media = media.trim();
    let ok = media.contains('/') && media.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '+' | '-' | '_'));
    if ok {
        media.to_lowercase()
    } else {
        "application/octet-stream".into()
    }
}

/// What [`build_mime`] is given beside the draft.
#[derive(Clone, Debug, Default)]
pub struct MimeHeaders {
    /// Who it is from: `Name <addr>`.
    pub from: String,
    /// Its `Message-ID`, angle brackets included.
    pub message_id: String,
    /// RFC 5322 date.
    pub date: String,
    /// The message it answers (`In-Reply-To`, `References`).
    pub reply_to_id: Option<String>,
}

/// The approved draft as an RFC 5322 message: `text/plain` alone, or
/// `multipart/mixed` with each verified attachment base64. Every header
/// from the draft, never from the asking thread; a body any line may be,
/// base64 so nothing in it is read as a header or a boundary.
pub fn build_mime(approved: &ApprovedOutwardDraft, files: &[VerifiedAttachment], headers: &MimeHeaders) -> Result<String, String> {
    guard_headers(approved)?;
    header_safe("from", &headers.from)?;
    header_safe("message_id", &headers.message_id)?;
    if let Some(reply) = &headers.reply_to_id {
        header_safe("reply_to_id", reply)?;
    }
    let mut out = String::new();
    out.push_str(&format!("From: {}\r\n", mailbox(&headers.from)));
    out.push_str(&format!("To: {}\r\n", approved.to.iter().map(|to| mailbox(to)).collect::<Vec<_>>().join(", ")));
    if !approved.cc.is_empty() {
        out.push_str(&format!("Cc: {}\r\n", approved.cc.iter().map(|cc| mailbox(cc)).collect::<Vec<_>>().join(", ")));
    }
    out.push_str(&format!("Subject: {}\r\n", encoded_word(approved.subject.trim())));
    out.push_str(&format!("Date: {}\r\n", headers.date));
    out.push_str(&format!("Message-ID: {}\r\n", headers.message_id));
    if let Some(reply) = headers.reply_to_id.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        let id = if reply.starts_with('<') { reply.to_owned() } else { format!("<{reply}>") };
        out.push_str(&format!("In-Reply-To: {id}\r\nReferences: {id}\r\n"));
    }
    out.push_str("MIME-Version: 1.0\r\n");
    let body = b64_lines(approved.body.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
    if files.is_empty() {
        out.push_str("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n");
        out.push_str(&body);
        return Ok(out);
    }
    let boundary = format!("pill-{}", nonce_id("b").trim_start_matches("b-"));
    out.push_str(&format!("Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n"));
    out.push_str(&format!("--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{body}"));
    for file in files {
        out.push_str(&format!(
            "--{boundary}\r\nContent-Type: {}\r\nContent-Disposition: {}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
            media_type_header(&file.media_type),
            disposition(&file.name),
            b64_lines(&file.bytes)
        ));
    }
    out.push_str(&format!("--{boundary}--\r\n"));
    Ok(out)
}

/// An RFC 5322 date of `at` (UTC).
pub fn rfc5322_date(at: Millis) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at).unwrap_or(chrono::DateTime::UNIX_EPOCH).format("%a, %d %b %Y %H:%M:%S +0000").to_string()
}

// ------------------------------------------------------------ ical

/// One of the draft's `event_meta` facts by any of `labels`, any case.
fn fact<'a>(approved: &'a ApprovedOutwardDraft, labels: &[&str]) -> Option<&'a str> {
    approved.event_meta.iter().find(|f| labels.iter().any(|l| f.label.trim().eq_ignore_ascii_case(l))).map(|f| f.value.trim()).filter(|v| !v.is_empty())
}

const START_FACTS: &[&str] = &["start", "starts", "when", "start time"];
const END_FACTS: &[&str] = &["end", "ends", "end time"];
const ZONE_FACTS: &[&str] = &["time zone", "timezone", "zone"];
const PLACE_FACTS: &[&str] = &["location", "where", "place"];
const CALENDAR_FACTS: &[&str] = &["calendar"];

/// A date and time as a person or a server writes it with no offset, its
/// clock alone; none for a day with no time, nor for one that says an
/// offset (a moment, not a clock: read against a zone, [`when_of`]).
fn clock_of(text: &str) -> Option<chrono::NaiveDateTime> {
    let mut words: Vec<&str> = text.trim().split([' ', ',']).filter(|w| !w.is_empty()).collect();
    let weekday = words.first().and_then(|w| w.parse::<chrono::Weekday>().ok());
    if weekday.is_some() {
        words.remove(0);
    }
    let line = words.join(" ");
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%d %b %Y %H:%M", "%b %d %Y %H:%M", "%d %b %Y %I:%M %p", "%b %d %Y %I:%M %p"]
        .iter()
        .find_map(|form| chrono::NaiveDateTime::parse_from_str(&line, form).ok())
        // A weekday that is not that date's: which of the two was meant is
        // not known.
        .filter(|at| weekday.is_none_or(|day| chrono::Datelike::weekday(at) == day))
}

/// When and where an approved invite is, read from its facts alone.
#[derive(Clone, Debug, PartialEq)]
pub struct When {
    pub start: chrono::NaiveDateTime,
    pub end: chrono::NaiveDateTime,
    pub zone: chrono_tz::Tz,
}

impl When {
    /// The moment `clock` is in its zone.
    fn moment(&self, clock: chrono::NaiveDateTime) -> Result<chrono::DateTime<chrono_tz::Tz>, String> {
        use chrono::TimeZone as _;
        self.zone.from_local_datetime(&clock).single().ok_or_else(|| format!("{clock} is not one moment in {} (its clocks change then): ask again with another time", self.zone))
    }
}

/// The approved invite's start, end and time zone: each a fact the member
/// saw, readable, the end after the start. A time with an offset
/// (`2027-01-08T08:00:00Z`) is that moment, on the zone's own clock. A fact
/// that says anything else about the event (`Repeats`) is one no invite
/// here can carry: refused, never dropped without a word.
pub fn when_of(approved: &ApprovedOutwardDraft) -> Result<When, String> {
    let known = [START_FACTS, END_FACTS, ZONE_FACTS, PLACE_FACTS, CALENDAR_FACTS].concat();
    if let Some(other) = approved.event_meta.iter().find(|f| !known.iter().any(|label| f.label.trim().eq_ignore_ascii_case(label))) {
        return Err(format!("the approved invite says {:?}, which cannot be sent with it: ask again with Start, End, Time zone, Location and Calendar alone, the rest in its notes", other.label));
    }
    let said = fact(approved, ZONE_FACTS).ok_or("the approved invite does not show its time zone: ask again with a `Time zone` fact (Europe/Tallinn), so the member sees it")?;
    let zone = said.split_whitespace().next().and_then(|name| name.parse::<chrono_tz::Tz>().ok()).ok_or_else(|| format!("the approved invite's time zone ({said:?}) could not be read: ask again with a name like Europe/Tallinn"))?;
    let time = |what: &str, labels: &[&str]| -> Result<chrono::NaiveDateTime, String> {
        let said = fact(approved, labels).ok_or_else(|| format!("the approved invite does not show its {what}: ask again with a `{what}` fact, so the member sees it"))?;
        if let Ok(at) = chrono::DateTime::parse_from_rfc3339(said) {
            return Ok(at.with_timezone(&zone).naive_local());
        }
        clock_of(said).ok_or_else(|| format!("the approved invite's {what} ({said:?}) could not be read as a date and a time: ask again with it as YYYY-MM-DD HH:MM"))
    };
    let (start, end) = (time("Start", START_FACTS)?, time("End", END_FACTS)?);
    let when = When { start, end, zone };
    if when.moment(end)? <= when.moment(start)? {
        return Err("the approved invite ends before it starts: ask again".into());
    }
    Ok(when)
}

/// `ical add`'s argv for an approved invite, every value the draft's: its
/// title the subject, its notes the body, its times, zone, place and
/// calendar its facts, each attendee and optional one invited. Each value is
/// joined to its flag (`--title=-x`), so none is read as a flag of its own.
pub fn ical_argv(approved: &ApprovedOutwardDraft) -> Result<Vec<String>, String> {
    guard_headers(approved)?;
    let when = when_of(approved)?;
    let at = |clock: chrono::NaiveDateTime| clock.format("%Y-%m-%d %H:%M").to_string();
    let mut argv = vec!["add".to_owned(), format!("--title={}", approved.subject.trim()), format!("--start={}", at(when.start)), format!("--end={}", at(when.end)), format!("--timezone={}", when.zone)];
    if !approved.body.trim().is_empty() {
        argv.push(format!("--notes={}", approved.body));
    }
    if let Some(place) = fact(approved, PLACE_FACTS) {
        argv.push(format!("--location={place}"));
    }
    if let Some(calendar) = fact(approved, CALENDAR_FACTS) {
        argv.push(format!("--calendar={calendar}"));
    }
    argv.extend(approved.to.iter().chain(&approved.cc).map(|who| format!("--invite={}", address_of(who))));
    argv.push("--output=json".to_owned());
    Ok(argv)
}

// ------------------------------------------------------------ the tool

/// `integration_outward_send`'s spec.
pub fn spec() -> pill_proto::wire::ToolSpec {
    let text = |description: &str| json!({ "type": "string", "description": description });
    pill_proto::wire::ToolSpec {
        name: OUTWARD_SEND_TOOL.to_owned(),
        description: "Send an email or Apple Calendar invite the member approved in Inbox (`outward_draft`), as approved, once. An invite needs Start, End and Time zone facts. Google Workspace, Microsoft 365 and Fastmail send through their own MCP tools.".to_owned(),
        input: crate::tools::compact_schema(json!({
            "type": "object",
            "properties": {
                "ask": { "type": "string" },
                "part": text("The draft's part id."),
                "profile": text("A profile, when the draft names none."),
                "reply_to_id": text("Email: the Message-ID it answers."),
            },
            "required": ["ask", "part"],
        })),
        label: Some("Sent an approved draft".to_owned()),
        reads: false,
    }
}

/// The claim a dispatch awaits right before the provider is called.
pub type Claim<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

/// `integration_outward_send` by `thread`.
pub async fn send(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    send_via(way, thread, args, |exec_args, claim| async move { Box::pin(super::exec_claiming(way, thread, &exec_args, claim)).await }).await
}

/// [`send`], dispatching through `run` (`integration_exec`'s run, given the
/// claim to await right before the provider is called): the seam tests
/// stand in for a machine at.
pub async fn send_via<'a, F, Fut>(way: &'a WayIn, thread: &'a ThreadId, args: &Value, run: F) -> Result<Value, String>
where
    F: FnOnce(Value, Claim<'a>) -> Fut,
    Fut: Future<Output = Result<Value, String>>,
{
    if !way.offers_feature(OUTWARD_EMAIL_CAL_DRAFTS_FEATURE) {
        return Err(NOT_OFFERED.to_owned());
    }
    let ask = args.get("ask").and_then(Value::as_str).ok_or("name the `ask`")?;
    let ask = AskId::parse(ask.trim()).map_err(|_| format!("{ask:?} is not an ask's id"))?;
    let part = args.get("part").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()).ok_or("name the outward draft's `part`")?.to_owned();
    let said = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
    // Which integration: the draft's own, read before anything else.
    let peek = crate::outward_draft::approved_from_record(way, &ask, &part).await?;
    let integration = peek.integration_id.clone().map(|i| i.to_lowercase()).ok_or("that draft names no `integration_id`: say which integration sends it when asking")?;
    let channel = match integration.as_str() {
        EMAILS => OutwardDraftChannel::Email,
        APPLE_CALENDAR => OutwardDraftChannel::CalendarInvite,
        VDIRSYNCER => return Err("Calendar & Contacts only syncs folders: it sends no invitation. Ask again with the invite going through Google Workspace or Apple Calendar (nothing was sent; this yes was not used)".into()),
        GOOGLE_WORKSPACE | FASTMAIL | MICROSOFT_365 => {
            return Err(format!(
                "{} sends through its own MCP tools: call its send (or event) tool with `{DRAFT_ARG}`: {{\"ask\": \"{ask}\", \"part\": \"{part}\"}}; the hub sends the approved draft in its place",
                friendly_name(&integration)
            ))
        }
        other => return Err(format!("`{OUTWARD_SEND_TOOL}` sends through Email or Apple Calendar, not `{other}`")),
    };
    let (approved, files) = prepare(way, thread, &ask, &part, &integration, channel).await?;
    // An invite's times, place and calendar are what the member saw: a call
    // that names one is told so, never obeyed (the card's own time said
    // again changes nothing).
    let repeats = |key: &str, text: &str| {
        let clock = |when: &When| match key {
            "start" => Some(when.start),
            "end" => Some(when.end),
            _ => None,
        };
        when_of(&approved).is_ok_and(|when| clock(&when).is_some_and(|at| same_time(key, &json!(text), at, &when).is_ok()))
    };
    if let Some(key) = ["start", "end", "location", "calendar"].iter().find(|key| said(key).is_some_and(|text| !repeats(key, &text))) {
        return Err(format!("`{key}` is the approved draft's to say (a fact the member sees), never this call's: leave it out, or ask again with it in the draft"));
    }
    // The profile: the draft's own when it names one, never another.
    let named = said("profile");
    let profile = match (&approved.profile_id, named) {
        (Some(id), Some(named)) if !profile_names(way, &integration, id.as_str(), &named).await? => return Err("that draft was approved for another of this integration's profiles".into()),
        (Some(id), _) => Some(id.to_string()),
        (None, named) => named.or_else(|| approved.profile.clone()),
    };
    let mut exec_args = json!({ "integration": integration, "timeout_s": 90 });
    if let Some(profile) = &profile {
        exec_args["profile"] = json!(profile);
    }
    let mut known = Sent::default();
    match integration.as_str() {
        EMAILS => {
            // The very profile the run would use, of those this thread may;
            // the run is then held to it, so what is checked is what sends.
            let sends_as = super::run_profile(way, thread, EMAILS, profile.as_deref()).await.map_err(|why| format!("{why}. Nothing was sent; the member's yes is still good"))?;
            let from = from_of(approved.from_label.as_deref(), sends_as.as_ref().and_then(|p| p.fields.get("email")).map(String::as_str))?;
            if let Some(sends_as) = &sends_as {
                exec_args["profile"] = json!(sends_as.id);
            }
            let domain = address_of(&from).rsplit('@').next().unwrap_or("pill.dev").to_owned();
            let message_id = format!("<{}@{domain}>", nonce_id("pill"));
            let headers = MimeHeaders { from, message_id: message_id.clone(), date: rfc5322_date(way.clock.now()), reply_to_id: said("reply_to_id") };
            let mime = build_mime(&approved, &files, &headers)?;
            if mime.len() > pill_proto::integrations_exec::EXEC_STDIN_MOST {
                return Err(format!(
                    "the message is {} KiB with its files, and Email sends at most {} KiB from Pill (about 370 KB of files): an answered draft cannot be changed, so ask again with fewer or smaller files, or a link to them. Nothing was sent",
                    mime.len() / 1024,
                    pill_proto::integrations_exec::EXEC_STDIN_MOST / 1024
                ));
            }
            exec_args["args"] = json!(["message", "send"]);
            exec_args["stdin"] = json!(mime);
            known.references.push(format!("message_id: {message_id}"));
        }
        _ => {
            if !files.is_empty() {
                return Err("an Apple Calendar invite carries no files: ask again without them, or with a link in its notes. Nothing was sent".into());
            }
            exec_args["args"] = json!(ical_argv(&approved)?);
        }
    }
    let claimed = Arc::new(AtomicBool::new(false));
    let flag = claimed.clone();
    let held = approved.clone();
    let claim_future: Claim<'a> = Box::pin(async move {
        claim(way, &held).await?;
        flag.store(true, Ordering::SeqCst);
        Ok(())
    });
    let ran = run(exec_args, claim_future).await;
    if !claimed.load(Ordering::SeqCst) {
        // Refused before the provider was called: the yes is still good.
        return ran.and_then(|_| Err("the send did not reach the provider".to_owned())).map_err(|why| format!("{why} (nothing was sent; the member's yes is still good)"));
    }
    let outcome = match &ran {
        // Known never to have begun, whatever its words.
        Ok(answer) if answer.get(NOT_SENT_KEY).is_some() => Err(one_line(answer[NOT_SENT_KEY].as_str().unwrap_or("it never reached the machine"), 240)),
        // The machine refused the run: said not sent, unless its words say
        // the program had started (it ran out of time, or its end was lost).
        Ok(answer) if answer.get("refused").is_some() => {
            let why = one_line(answer["refused"].as_str().unwrap_or("the machine refused it"), 240);
            Err(if refused_after_start(&why) { format!("{UNCONFIRMED}{why}") } else { why })
        }
        Ok(answer) if answer.get("exit_code").and_then(Value::as_i64) == Some(0) => {
            let stdout = answer.get("stdout").cloned().unwrap_or(Value::Null);
            let mut sent = known;
            for id in provider_ids(&stdout) {
                if !sent.references.contains(&id) {
                    sent.references.push(id);
                }
            }
            sent.recipients = approved.to.iter().chain(&approved.cc).map(|r| address_of(r).to_owned()).collect();
            Ok(sent)
        }
        Ok(answer) => {
            let code = answer.get("exit_code").and_then(Value::as_i64).map_or_else(|| "no exit code".to_owned(), |c| format!("exit {c}"));
            let stderr = answer.get("stderr").and_then(Value::as_str).unwrap_or_default();
            Err(format!("{} failed ({code}): {}", friendly_name(&integration), one_line(stderr, 200)))
        }
        Err(why) => Err(format!("{UNCONFIRMED}{}", one_line(why, 240))),
    };
    let settled = settle(way, &approved, outcome.clone()).await;
    match outcome {
        Ok(sent) => Ok(json!({
            "sent": true,
            "integration": integration,
            "channel": approved.channel.as_str(),
            "to": approved.to,
            "cc": approved.cc,
            "subject": approved.subject,
            "attachments": files.iter().map(|f| f.name.clone()).collect::<Vec<_>>(),
            "edited_by_member": approved.edited_by_member,
            "outward_action": approved.outward_action_id,
            "references": sent.references,
            "recorded": settled.is_ok(),
        })),
        Err(why) => Err(match why.strip_prefix(UNCONFIRMED) {
            Some(why) => format!("not confirmed: {why}. It may have gone: check before asking again; the member's yes was spent on this attempt"),
            None => format!("not sent: {why}. The member's yes was spent on this attempt; ask again to retry"),
        }),
    }
}

/// Whether `named` names the profile `id` of `integration`: that row alone is
/// read, and one that does not read is [`DraftRefused::Unread`], never
/// another profile.
async fn profile_names(way: &WayIn, integration: &str, id: &str, named: &str) -> Result<bool, DraftRefused> {
    let (integration, row, named) = (integration.to_owned(), id.to_owned(), named.to_owned());
    way.record
        .read(move |store| {
            Ok(store
                .find::<pill_proto::IntegrationProfileRow>(&row)?
                .is_some_and(|p| p.integration_id == integration && (p.id.as_str() == named || p.slug.eq_ignore_ascii_case(&named) || p.name.eq_ignore_ascii_case(&named))))
        })
        .await
        .map_err(|err| {
            eprintln!("pill-hub: integration profile {id} could not be read for a send: {err}");
            DraftRefused::Unread("which profile this draft was approved for".to_owned())
        })
}

/// Who an email goes out as: the address `own` of the profile that sends
/// it (its `email` field), named as the draft's `from_label` says. A label
/// that shows another address is refused: the member approved it as from
/// that one. So is a profile with no address: none stands in for it.
fn from_of(label: Option<&str>, own: Option<&str>) -> Result<String, String> {
    let addr = own.map(str::trim).filter(|e| is_address(e)).ok_or("the Email profile says no address to send from: set its email in Settings, Integrations")?;
    let label = label.map(str::trim).unwrap_or_default();
    same_sender(label, Some(addr))?;
    let name = label.rfind('<').map_or(if label.contains('@') { "" } else { label }, |open| label[..open].trim());
    Ok(if name.is_empty() { addr.to_owned() } else { format!("{name} <{addr}>") })
}

/// Whether `label`, the sender the member was shown, is who sends: one that
/// says no address (`Pill Ops`) always; one with an `@` only as `account`'s
/// own, alone or as `Name <account>`. Anything else with an `@` could show
/// another sender (`Ops - other@pill.dev`), and with no account known,
/// nothing says which one it is: both refused, before the yes is spent.
fn same_sender(label: &str, account: Option<&str>) -> Result<(), String> {
    let label = label.trim();
    if !label.contains('@') {
        return Ok(());
    }
    let Some(account) = account.map(address_of) else {
        return Err(format!("the approved draft shows it from {label:?}, but Pill does not know which address this profile sends as: ask again with no address in `from_label`, so the card names the integration alone. Nothing was sent"));
    };
    let shown = match label.strip_suffix('>').and_then(|rest| rest.rsplit_once('<')) {
        Some((name, address)) if !name.contains('@') => address.trim(),
        _ => label,
    };
    if shown.eq_ignore_ascii_case(account) {
        return Ok(());
    }
    Err(format!("the approved draft shows it from {label:?}, but this profile sends as {account}: ask again with the right sender (`{account}` or `Name <{account}>`). Nothing was sent"))
}

// ------------------------------------------------------------ MCP gate

/// What [`mcp_gate`] makes of a hosted server's call.
#[derive(Debug)]
pub enum McpGate {
    /// Not an outward send: sent as it is.
    Open,
    /// Not an outward send, but it named a draft: sent without that.
    Stripped(Value),
    /// An outward send that names an approved draft, rewritten from it:
    /// claim it ([`claim`]) right before it leaves, and settle it after.
    Outward(Box<McpGated>),
}

/// An outward send a hosted server is about to be called with.
#[derive(Debug)]
pub struct McpGated {
    pub approved: ApprovedOutwardDraft,
    /// The JSON-RPC message, its arguments the approved draft's.
    pub message: Value,
}

/// A hosted mail or calendar server's `tools/call` held to an approved
/// draft ([`classify_mcp`]): the draft it names (`_pill_outward_draft`), of
/// this integration, profile and channel, checked as [`prepare`] checks (its
/// files read and hashed). One is never picked for a call that names none:
/// an old yes could go out in place of what the call is for. Its arguments
/// are built from the draft and `schema`, the tool's own `inputSchema`
/// ([`rewrite_args`]; Microsoft 365's, [`rewrite_m365_args`]). `token_key` tells the session's profile
/// (`remote_mcp::token_key`). Refused: any outward send by a thread that
/// only reads, approved or not ([`writes_now`]); one with no such draft, a server-side draft sent by id (its
/// text is the server's, never the approved one), and any change to an
/// event already there that may tell its guests.
pub async fn mcp_gate(way: Option<&WayIn>, thread: &ThreadId, integration: &str, token_key: &str, schema: &Value, message: &Value) -> Result<McpGate, String> {
    let tool = message.pointer("/params/name").and_then(Value::as_str).unwrap_or_default();
    let args = message.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
    let named = args.get(DRAFT_ARG).cloned();
    let Some(kind) = classify_mcp(integration, tool, &args, schema) else {
        if named.is_some() {
            let mut stripped = message.clone();
            if let Some(map) = stripped.pointer_mut("/params/arguments").and_then(Value::as_object_mut) {
                map.remove(DRAFT_ARG);
            }
            return Ok(McpGate::Stripped(stripped));
        }
        return Ok(McpGate::Open);
    };
    let words = name_words(tool);
    if let Some(why) = (integration == MICROSOFT_365).then(|| m365_never(tool, &words, kind)).flatten() {
        return Err(why);
    }
    if kind == McpOutward::Unshown {
        return Err(format!(
            "`{tool}` may tell an event's guests, and an Inbox draft does not show the member which event it changes or answers, so Pill never sends it. To change an event without telling anyone, say so in the tool's own argument (`notificationLevel`: \"NONE\"), adding no one; otherwise the member does it in {}",
            friendly_name(integration)
        ));
    }
    // Still starting: whether it is approved is not known yet, so never a
    // reason to ask the member.
    let Some(way) = way else { return Err(DraftRefused::Unread("this send against an approved draft yet".to_owned()).into()) };
    // As `integration_outward_send` is held from it, and in the same words:
    // its role may have been made one that only reads since the yes.
    writes_now(&way.record, thread).await?;
    if kind == McpOutward::Email && words.iter().any(|w| w == "draft") && !words.iter().any(|w| w == "create" || w == "save") {
        return Err(mcp_refusal(integration, "a draft kept on the server is sent as the server holds it, never as approved: call the server's send tool itself"));
    }
    let profile_matches: &(dyn Fn(&str) -> bool + Sync) = &|profile: &str| crate::remote_mcp::token_key(integration, Some(profile)) == token_key;
    let (ask, part) = match named.as_ref() {
        Some(pointer) => {
            let ask = pointer.get("ask").and_then(Value::as_str).and_then(|a| AskId::parse(a.trim()).ok()).ok_or_else(|| mcp_refusal(integration, &format!("`{DRAFT_ARG}` names no `ask`")))?;
            let part = pointer.get("part").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()).unwrap_or("p1").to_owned();
            (ask, part)
        }
        None => return Err(mcp_refusal(integration, "this call names no draft, and Pill never picks one for it. If the member approved one for this send already, name that one")),
    };
    let refused = |why: DraftRefused| match why {
        // It may be approved already: never a reason to ask the member again.
        DraftRefused::Unread(_) => why.to_string(),
        DraftRefused::Refused(why) => mcp_refusal(integration, &why),
    };
    let approved = crate::outward_draft::approved_from_record(way, &ask, &part).await.map_err(refused)?;
    if approved.thread.as_ref() != Some(thread) {
        return Err(mcp_refusal(integration, "that draft was asked by another thread: only the thread that asked sends it"));
    }
    check_target(&approved, integration, Some(profile_matches), kind.channel()).map_err(|why| mcp_refusal(integration, &why))?;
    guard_headers(&approved).map_err(|why| mcp_refusal(integration, &why))?;
    let files = verify_attachments(way, thread, &approved).await.map_err(refused)?;
    // One not read stops only what is refused for want of it: a draft that
    // shows no address goes without.
    let (account, unread) = match account_of(way, integration, profile_matches).await {
        Ok(account) => (account, None),
        Err(unread) => (None, Some(unread)),
    };
    let given = args.as_object().cloned().unwrap_or_default();
    let built = if integration == MICROSOFT_365 { rewrite_m365_args(tool, &given, &approved, &files, account.as_deref()) } else { rewrite_args(kind, tool, &given, &approved, &files, schema, account.as_deref()) };
    let built = built.map_err(|why| refused(unread.unwrap_or(DraftRefused::Refused(why))))?;
    let mut rewritten = message.clone();
    let Some(params) = rewritten.pointer_mut("/params").and_then(Value::as_object_mut) else { return Err(mcp_refusal(integration, "the call has no `params`")) };
    params.insert("arguments".into(), Value::Object(built));
    Ok(McpGate::Outward(Box::new(McpGated { approved, message: rewritten })))
}

/// Why a send is refused when the record could not be read to tell whether
/// its thread only reads. Never said as if it does
/// (`tools::OUTWARD_SEND_READS_ONLY_REFUSED`): a thread that writes would
/// give up a send the member approved. What else of a send could not be read
/// is said by [`DraftRefused::Unread`].
pub(crate) const SEND_UNCHECKED: &str = "the hub could not check whether this thread may send, so this call sent nothing and used no approval: retry this same call in a moment";

/// Refuses a thread that only reads, as the record has it now
/// (`runner::reads_only_of`: its role does, or it helps a thread that does),
/// or one no longer there. A record that could not be read refuses too, to
/// be tried again ([`SEND_UNCHECKED`]).
async fn writes_now(record: &crate::record::Record, thread: &ThreadId) -> Result<(), String> {
    let id = thread.clone();
    let only_reads = record
        .read(move |store| match store.find::<pill_proto::Thread>(id.as_str())? {
            Some(row) => crate::runner::reads_only_of(store, &row),
            None => Ok(true),
        })
        .await;
    match only_reads {
        Ok(false) => Ok(()),
        Ok(true) => Err(crate::tools::OUTWARD_SEND_READS_ONLY_REFUSED.to_owned()),
        Err(err) => {
            eprintln!("pill-hub: whether thread {thread} may send could not be read: {err}");
            Err(SEND_UNCHECKED.to_owned())
        }
    }
}

fn mcp_refusal(integration: &str, why: &str) -> String {
    format!(
        "{} sends mail and invitations as the member only once the member approves them: {why}. Raise an Inbox ask with an `outward_draft` part (`integration_id`: `{integration}`), then call this tool again with `{DRAFT_ARG}`: {{\"ask\": \"<ask id>\", \"part\": \"<part id>\"}}",
        friendly_name(integration)
    )
}

/// The address the session's profile signs in as, where the record says one.
/// Read from `integration`'s profiles alone: not read, it is
/// [`DraftRefused::Unread`], never said to have none.
async fn account_of(way: &WayIn, integration: &str, profile_matches: &(dyn Fn(&str) -> bool + Sync)) -> Result<Option<String>, DraftRefused> {
    let of = integration.to_owned();
    let rows = way.record.read(move |store| store.integration_profiles_of(&of)).await.map_err(|err| {
        eprintln!("pill-hub: the address a profile of {integration} sends as could not be read: {err}");
        DraftRefused::Unread("which address this profile sends as".to_owned())
    })?;
    let Some(row) = rows.into_iter().find(|p| profile_matches(p.id.as_str())) else { return Ok(None) };
    Ok([row.fields.get("email").cloned(), Some(row.account_label)].into_iter().flatten().map(|said| said.trim().to_owned()).find(|said| is_address(said)))
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\n', "<br>\n")
}

/// Whether an argument says anything (`null`, `false` and empties do not).
fn says_something(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(text) => !text.trim().is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        _ => true,
    }
}

/// A schema's node, its `$ref` and its one alternative that is not `null`
/// followed.
fn resolved<'a>(root: &'a Value, node: &'a Value) -> &'a Value {
    let mut at = node;
    for _ in 0..8 {
        if let Some(to) = at.get("$ref").and_then(Value::as_str).and_then(|to| to.strip_prefix('#')).and_then(|to| root.pointer(to)) {
            at = to;
            continue;
        }
        let other = ["anyOf", "oneOf", "allOf"].iter().find_map(|key| at.get(*key).and_then(Value::as_array)).and_then(|all| all.iter().find(|one| one.get("type").and_then(Value::as_str) != Some("null")));
        match other {
            Some(one) if at.get("properties").is_none() && at.get("type").is_none() => at = one,
            _ => break,
        }
    }
    at
}

/// The properties an object of the schema lists.
fn properties<'a>(root: &'a Value, node: &'a Value) -> Option<&'a Map<String, Value>> {
    resolved(root, node).get("properties").and_then(Value::as_object)
}

fn is_type(node: &Value, wanted: &str) -> bool {
    match node.get("type") {
        Some(Value::String(said)) => said == wanted,
        Some(Value::Array(all)) => all.iter().any(|said| said == wanted),
        _ => false,
    }
}

const TO: &[&str] = &["to", "recipients", "to_recipients", "toRecipients"];
const CC: &[&str] = &["cc", "ccRecipients", "cc_recipients"];
const TEXT: &[&str] = &["body", "text_body", "textBody", "text", "plain_text", "plainText", "content", "message"];
const HTML: &[&str] = &["html_body", "htmlBody", "html"];
const BODY_KIND: &[&str] = &["bodyType", "body_type", "bodyFormat", "body_format", "contentType", "content_type", "mimeType", "mime_type", "isHtml", "is_html"];
const FILES: &[&str] = &["attachments", "files", "attachment"];
const FROM: &[&str] = &["from", "from_email", "fromEmail", "sender"];
const TITLE: &[&str] = &["summary", "title", "subject", "name"];
const NOTES: &[&str] = &["description", "notes", "body"];
const PEOPLE: &[&str] = &["attendees", "participants", "guests", "invitees", "attendeeEmails", "attendee_emails"];
const START: &[&str] = &["startTime", "start_time", "start"];
const END: &[&str] = &["endTime", "end_time", "end"];
const ZONE: &[&str] = &["timeZone", "time_zone", "timezone"];
const CALENDAR: &[&str] = &["calendarId", "calendar_id"];

/// Where a tool takes the message or the event: its arguments, or the one
/// object it nests it in.
struct Level<'a> {
    root: &'a Value,
    listed: &'a Map<String, Value>,
}

impl<'a> Level<'a> {
    fn key(&self, keys: &[&'static str]) -> Option<&'static str> {
        keys.iter().find(|key| self.listed.contains_key(**key)).copied()
    }

    fn node(&self, key: &str) -> &'a Value {
        self.listed.get(key).map_or(&Value::Null, |node| resolved(self.root, node))
    }

    /// The first of `keys` it lists as text, or why the approved `what`
    /// cannot be said to this tool.
    fn text(&self, keys: &[&'static str], what: &str) -> Result<&'static str, String> {
        keys.iter().find(|key| self.listed.contains_key(**key) && is_type(self.node(key), "string")).copied().ok_or_else(|| no_place_for(what))
    }

    /// `addresses` in the shape its argument `key` takes them: a list of
    /// objects, of text, or text. `optional`: each marked so.
    fn people(&self, key: &str, addresses: &[String], optional: bool) -> Result<Vec<Value>, String> {
        let node = self.node(key);
        let items = resolved(self.root, node.get("items").unwrap_or(&Value::Null));
        let bare = addresses.iter().map(|a| address_of(a).to_owned());
        let Some(listed) = properties(self.root, items) else {
            if optional && !addresses.is_empty() {
                return Err(no_place_for("optional attendees"));
            }
            return Ok(bare.map(Value::String).collect());
        };
        let email = ["email", "address", "emailAddress", "email_address"].into_iter().find(|k| listed.contains_key(*k)).ok_or_else(|| no_place_for("addresses"))?;
        let mark = ["optionalAttendee", "optional_attendee", "optional", "isOptional"].into_iter().find(|k| listed.contains_key(*k));
        if optional && !addresses.is_empty() && mark.is_none() {
            return Err(no_place_for("optional attendees"));
        }
        Ok(bare
            .map(|address| {
                let mut one = Map::from_iter([(email.to_owned(), Value::String(address))]);
                if let Some(mark) = mark.filter(|_| optional) {
                    one.insert(mark.to_owned(), Value::Bool(true));
                }
                Value::Object(one)
            })
            .collect())
    }

    /// A list of people as the argument `key` takes it.
    fn listing(&self, key: &str, people: Vec<Value>) -> Result<Value, String> {
        let node = self.node(key);
        if is_type(node, "array") {
            Ok(Value::Array(people))
        } else if is_type(node, "string") && people.iter().all(Value::is_string) {
            Ok(Value::String(people.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")))
        } else {
            Err(no_place_for("recipients"))
        }
    }
}

fn no_place_for(what: &str) -> String {
    format!("this tool lists no argument for the approved draft's {what}, so it cannot be sent as approved: use the server's own send tool (a reply: `send_message` with `replyThreadId`), or its create event tool")
}

/// Arguments that change nothing the member approved: where a message is
/// threaded, how an event is shown to him.
fn harmless_arg(kind: McpOutward, key: &str) -> bool {
    let key = key.to_lowercase().replace('_', "");
    match kind {
        McpOutward::Email => ["userid", "accountid", "threadid", "replythreadid", "replytomessageid", "inreplyto", "references", "labelids", "labels", "importance", "priority"].contains(&key.as_str()),
        McpOutward::Invite | McpOutward::Unshown => ["userid", "accountid", "colorid", "availability", "addgooglemeeturl", "addgooglemeet"].contains(&key.as_str()),
    }
}

/// A hosted send's arguments, built from the approved draft and the tool's
/// own `schema` alone: each thing the member approved in an argument the
/// tool lists for it, or the call is refused before his yes is spent. Of
/// what the call itself said, what the draft says instead is dropped, what
/// changes nothing he approved is kept ([`harmless_arg`]), and anything else
/// (`raw`, `bcc`, `draftId`, `recurrenceData`, another sender, time zone or
/// calendar) refuses it. Files are the hub's own verified bytes, never the
/// call's. A forward, or a reply to all, sends more than its draft shows.
pub fn rewrite_args(kind: McpOutward, tool: &str, given: &Map<String, Value>, approved: &ApprovedOutwardDraft, files: &[VerifiedAttachment], schema: &Value, account: Option<&str>) -> Result<Map<String, Value>, String> {
    let words = name_words(tool);
    let has = |w: &str| words.iter().any(|said| said == w);
    if has("forward") || has("fwd") {
        return Err("a forward carries the original message, which the draft never showed: send it as a new email that says what matters".into());
    }
    if has("reply") && has("all") {
        return Err("a reply to all goes to people the draft may not name: name them in the draft and reply to the one message".into());
    }
    let Some(top) = properties(schema, schema) else { return Err("the server lists no arguments for this tool, so what it would send is not known".into()) };
    let (mine, nests): (&[&str], &[&str]) = match kind {
        McpOutward::Email => (TO, &["message", "email"]),
        McpOutward::Invite | McpOutward::Unshown => (PEOPLE, &["event", "resource", "requestBody", "request_body", "body"]),
    };
    let holds = |listed: &Map<String, Value>| mine.iter().any(|key| listed.contains_key(*key));
    let nest = if holds(top) { None } else { nests.iter().copied().find(|key| top.get(*key).and_then(|node| properties(schema, node)).is_some_and(holds)) };
    let listed = nest.and_then(|key| top.get(key)).and_then(|node| properties(schema, node)).unwrap_or(top);
    let level = Level { root: schema, listed };
    let empty = Map::new();
    let inner = match nest {
        Some(key) => given.get(key).and_then(Value::as_object).unwrap_or(&empty),
        None => given,
    };
    let (said, built) = match kind {
        McpOutward::Email => email_args(&level, inner, approved, files, account)?,
        McpOutward::Invite | McpOutward::Unshown => invite_args(&level, inner, approved, files, account)?,
    };
    // What the call says beside that.
    let keep = |from: &Map<String, Value>, listed: &Map<String, Value>, skip: &dyn Fn(&str, &Value) -> bool, into: &mut Map<String, Value>| -> Result<(), String> {
        for (key, value) in from.iter().filter(|(key, value)| key.as_str() != DRAFT_ARG && says_something(value) && !skip(key, value)) {
            if !harmless_arg(kind, key) {
                return Err(format!("the call says `{key}`, which the member never approved: leave it out, or ask again with it in the draft"));
            }
            if listed.contains_key(key) {
                into.insert(key.clone(), value.clone());
            }
        }
        Ok(())
    };
    let mut out = built;
    keep(inner, listed, &|key, value| said.contains(&key) && !(value.is_object() && TEXT.contains(&key)), &mut out)?;
    if let Some(nest) = nest {
        let mut outer = Map::new();
        keep(given, top, &|key, value| key == nest && value.is_object(), &mut outer)?;
        outer.insert(nest.to_owned(), Value::Object(out));
        out = outer;
    }
    let needs = resolved(schema, schema).get("required").and_then(Value::as_array);
    if let Some(missing) = needs.into_iter().flatten().filter_map(Value::as_str).find(|key| !out.contains_key(*key)) {
        return Err(format!("the server's tool also needs `{missing}`, which the approved draft does not say: use its plain send or create event tool"));
    }
    Ok(out)
}

type Built = (Vec<&'static str>, Map<String, Value>);

fn email_args(level: &Level<'_>, given: &Map<String, Value>, approved: &ApprovedOutwardDraft, files: &[VerifiedAttachment], account: Option<&str>) -> Result<Built, String> {
    let mut out = Map::new();
    let to = level.key(TO).ok_or_else(|| no_place_for("recipients"))?;
    out.insert(to.into(), level.listing(to, level.people(to, &approved.to, false)?)?);
    if !approved.cc.is_empty() {
        let cc = level.key(CC).ok_or_else(|| no_place_for("Cc"))?;
        out.insert(cc.into(), level.listing(cc, level.people(cc, &approved.cc, false)?)?);
    }
    out.insert(level.text(&["subject"], "subject")?.into(), json!(approved.subject));
    match level.text(TEXT, "text") {
        Ok(key) => out.insert(key.into(), json!(approved.body)),
        Err(_) => out.insert(level.text(HTML, "text")?.into(), json!(html_escape(&approved.body))),
    };
    // The sender: the one shown, held to the account (no address shown where
    // the record does not say which it is), and to the call's own where it
    // names one.
    let label = approved.from_label.as_deref().unwrap_or_default();
    same_sender(label, account)?;
    for key in FROM.iter().filter(|key| given.contains_key(**key)) {
        let from = given[*key].as_str().unwrap_or_default();
        if says_something(&given[*key]) && !(is_address(label) && address_of(label).eq_ignore_ascii_case(address_of(from))) {
            return Err(format!("the call sends from {:?}, which is not who the approved draft is from", address_of(from)));
        }
    }
    if let Ok(key) = level.text(FROM, "sender") {
        if is_address(label) {
            out.insert(key.into(), json!(address_of(label)));
        }
    }
    same_files(given, files)?;
    if !files.is_empty() {
        let key = level.key(FILES).ok_or_else(|| no_place_for("files"))?;
        let items = resolved(level.root, level.node(key).get("items").unwrap_or(&Value::Null));
        let shape = properties(level.root, items).filter(|_| is_type(level.node(key), "array"));
        let one = |keys: &[&'static str]| shape.and_then(|listed| keys.iter().find(|k| listed.contains_key(**k)).copied());
        let (Some(name), Some(content)) = (one(&["filename", "fileName", "name"]), one(&["content"])) else {
            return Err("this server takes files by a link or an id, not their bytes, so Pill cannot send the very files approved: ask again without them, or send it through Email".into());
        };
        let media = one(&["mimeType", "mime_type", "contentType", "content_type"]);
        let built = files.iter().map(|file| {
            use base64::Engine as _;
            let mut item = Map::from_iter([(name.to_owned(), json!(file.name)), (content.to_owned(), json!(base64::engine::general_purpose::STANDARD.encode(&file.bytes)))]);
            if let Some(media) = media {
                item.insert(media.to_owned(), json!(media_type_header(&file.media_type)));
            }
            Value::Object(item)
        });
        out.insert(key.into(), Value::Array(built.collect()));
    }
    Ok(([TO, CC, &["subject"], TEXT, HTML, BODY_KIND, FROM, FILES].concat(), out))
}

fn invite_args(level: &Level<'_>, given: &Map<String, Value>, approved: &ApprovedOutwardDraft, files: &[VerifiedAttachment], account: Option<&str>) -> Result<Built, String> {
    let when = when_of(approved)?;
    same_sender(approved.from_label.as_deref().unwrap_or_default(), account)?;
    if !files.is_empty() || FILES.iter().any(|key| given.get(*key).is_some_and(says_something)) {
        return Err("an invite here carries no files: ask again without them, or with a link in its notes".into());
    }
    let mut out = Map::new();
    out.insert(level.text(TITLE, "title")?.into(), json!(approved.subject));
    out.insert(level.text(NOTES, "notes")?.into(), json!(approved.body));
    let people = level.key(PEOPLE).ok_or_else(|| no_place_for("attendees"))?;
    let mut all = level.people(people, &approved.to, false)?;
    all.extend(level.people(people, &approved.cc, true)?);
    out.insert(people.into(), level.listing(people, all)?);
    let zone_key = level.key(ZONE);
    let given_zone = ZONE.iter().find_map(|key| given.get(*key)).filter(|v| says_something(v));
    if given_zone.is_some_and(|said| said.as_str().and_then(|z| z.trim().parse::<chrono_tz::Tz>().ok()) != Some(when.zone)) {
        return Err(format!("the approved invite is in {}, which is not the call's time zone", when.zone));
    }
    for (what, keys, clock) in [("start", START, when.start), ("end", END, when.end)] {
        let key = level.key(keys).ok_or_else(|| no_place_for(what))?;
        for said in keys.iter().filter_map(|key| given.get(*key)).filter(|v| says_something(v)) {
            same_time(what, said, clock, &when)?;
        }
        let local = clock.format("%Y-%m-%dT%H:%M:%S").to_string();
        let node = level.node(key);
        let value = match properties(level.root, node) {
            Some(listed) if listed.contains_key("dateTime") && listed.contains_key("timeZone") => json!({ "dateTime": local, "timeZone": when.zone.name() }),
            Some(_) => return Err(no_place_for(what)),
            None if is_type(node, "string") && zone_key.is_some() => json!(local),
            None if is_type(node, "string") => json!(when.moment(clock)?.to_rfc3339()),
            None => return Err(no_place_for(what)),
        };
        out.insert(key.into(), value);
    }
    if let Some(key) = zone_key {
        out.insert(key.into(), json!(when.zone.name()));
    }
    match fact(approved, PLACE_FACTS) {
        Some(place) => {
            out.insert(level.text(&["location"], "place")?.into(), json!(place));
        }
        None if given.get("location").is_some_and(says_something) => return Err("the approved invite shows no place, so the member never saw the call's: ask again with a `Location` fact".into()),
        None => {}
    }
    // Which calendar it is made in is who invites: the member's own, or the
    // one the draft shows.
    let calendar = CALENDAR.iter().find_map(|key| given.get(*key)).and_then(Value::as_str).map(str::trim).filter(|c| !c.is_empty());
    let shown = fact(approved, CALENDAR_FACTS);
    let own = |c: &str| c.eq_ignore_ascii_case("primary") || account.is_some_and(|a| a.eq_ignore_ascii_case(c)) || approved.from_label.as_deref().is_some_and(|l| is_address(l) && address_of(l).eq_ignore_ascii_case(c));
    match (calendar, shown) {
        (Some(id), Some(shown)) if !shown.eq_ignore_ascii_case(id) => return Err(format!("the approved invite goes in {shown:?}, which is not the call's calendar: ask again with the calendar's id as its `Calendar` fact")),
        (Some(id), None) if !own(id) => return Err("the approved invite does not show which calendar it goes in, and the call names another than the member's own: ask again with a `Calendar` fact".into()),
        (None, Some(shown)) if !own(shown) => return Err(format!("the approved invite goes in {shown:?}: say it in `calendarId`")),
        (Some(id), _) => {
            out.insert(level.key(CALENDAR).ok_or_else(|| no_place_for("calendar"))?.into(), json!(id));
        }
        _ => {}
    }
    // An approved invite is one its guests are told of: said as text or a
    // yes, the two ways a tool takes it. An argument of another shape is not
    // that (minutes before, a list): never filled in, and refused when the
    // call says it.
    if let Some((key, _)) = given.iter().find(|(key, value)| notify_arg(key) && !(value.is_string() || value.is_boolean() || value.is_null())) {
        return Err(format!("the call's `{key}` is neither text nor true or false: leave it out, an approved invite's guests are always told"));
    }
    for (key, node) in level.listed.iter().filter(|(key, _)| notify_arg(key)) {
        let node = resolved(level.root, node);
        let all = node.get("enum").and_then(Value::as_array).into_iter().flatten().find(|v| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case("all")));
        let told = match all {
            _ if is_type(node, "boolean") => json!(true),
            Some(all) => all.clone(),
            None if is_type(node, "string") => json!(if key.to_lowercase().contains("level") { "ALL" } else { "all" }),
            None => continue,
        };
        out.insert(key.clone(), told);
    }
    let mut said = [TITLE, NOTES, PEOPLE, START, END, ZONE, CALENDAR, &["location"], FILES].concat();
    said.extend(["notificationLevel", "notification_level", "sendUpdates", "send_updates", "sendNotifications", "send_notifications"]);
    Ok((said, out))
}

/// A time the call says is the approved one: the same clock, and, where it
/// says an offset or a zone, the same moment.
fn same_time(what: &str, said: &Value, clock: chrono::NaiveDateTime, when: &When) -> Result<(), String> {
    let (text, zone) = match said {
        Value::String(text) => (text.as_str(), None),
        Value::Object(map) => (map.get("dateTime").and_then(Value::as_str).unwrap_or_default(), map.get("timeZone").and_then(Value::as_str)),
        _ => ("", None),
    };
    let same = match chrono::DateTime::parse_from_rfc3339(text.trim()) {
        Ok(at) => at == when.moment(clock)?,
        Err(_) => clock_of(text) == Some(clock) && zone.is_none_or(|z| z.trim().parse::<chrono_tz::Tz>().ok() == Some(when.zone)),
    };
    if same {
        Ok(())
    } else {
        Err(format!("the approved invite's {what} is {clock} in {}; the call's is {text:?}: only what was approved is sent", when.zone))
    }
}

/// The files the call names, when it names any, are the draft's: each
/// once, by name, none by a link, an id or a path. Their bytes are never
/// read: the hub's own are sent.
fn same_files(given: &Map<String, Value>, files: &[VerifiedAttachment]) -> Result<(), String> {
    let named: Vec<&Value> = FILES
        .iter()
        .filter_map(|key| given.get(*key))
        .filter(|v| says_something(v))
        .flat_map(|value| match value {
            Value::Array(items) => items.iter().collect::<Vec<_>>(),
            other => vec![other],
        })
        .collect();
    if named.is_empty() {
        return Ok(());
    }
    let mut left: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    for item in named {
        let item = item.as_object().ok_or("the call names a file with no `filename`: leave `attachments` out, the hub attaches the approved files")?;
        if let Some(key) = item.keys().find(|key| !matches!(key.as_str(), "filename" | "fileName" | "name" | "mimeType" | "mime_type" | "contentType" | "content_type" | "content") && says_something(&item[*key])) {
            return Err(format!("the call attaches a file by `{key}`, which is not the file the member approved: leave `attachments` out, the hub attaches the approved files"));
        }
        let name = ["filename", "fileName", "name"].iter().find_map(|key| item.get(*key).and_then(Value::as_str)).unwrap_or_default();
        let at = left.iter().position(|wanted| *wanted == name).ok_or_else(|| format!("the call attaches {name:?}, which the member did not approve, or more times than he did"))?;
        left.remove(at);
    }
    match left.first() {
        Some(name) => Err(format!("the approved draft carries {name:?}, which the call leaves out: leave `attachments` out, the hub attaches the approved files")),
        None => Ok(()),
    }
}

/// An object's entries under their keys as `plain` writes them, each once:
/// Graph reads a name in any case, so two spellings of one would leave it to
/// the server which is sent.
fn entries(map: &Map<String, Value>, plain: impl Fn(&str) -> String) -> Result<BTreeMap<String, (&str, &Value)>, String> {
    let mut out = BTreeMap::new();
    for (key, value) in map {
        if out.insert(plain(key), (key.as_str(), value)).is_some() {
            return Err(format!("the call says `{key}` twice, spelled two ways: leave it out"));
        }
    }
    Ok(out)
}

/// A Microsoft 365 call's own argument, in any of the spellings its server
/// or a harness gives it (`userId`, `user-id`, `Body`).
fn m365_key(key: &str) -> String {
    key.to_lowercase().replace(['-', '_'], "")
}

/// Microsoft Graph's own limits on what is sent in one request: a file
/// under 3 MB, and 4 MB for the whole of it, its files a third larger in it.
const M365_FILE_MOST: u64 = 3_000_000;
const M365_BODY_MOST: usize = 4_000_000;

/// Refused before the yes is spent, as Graph would refuse it after.
fn m365_too_large(what: &str) -> String {
    format!("{what}: Microsoft 365 sends files of under 3 MB each from Pill, and 4 MB in all (about 3 MB of files). An answered draft cannot be changed, so ask again with smaller files, or a link to them. Nothing was sent; the member's yes was not used")
}

fn m365_unapproved(key: &str) -> String {
    format!("the call says `{key}`, which the member never approved: leave it out (Pill builds the whole `body` from the draft), or ask again with it in the draft")
}

/// A nested object of a Microsoft 365 call, if it says anything there.
fn m365_object<'a>(key: &str, value: &'a Value) -> Result<Option<&'a Map<String, Value>>, String> {
    match value {
        Value::Object(map) => Ok(Some(map)),
        other if !says_something(other) => Ok(None),
        _ => Err(format!("the call's `{key}` is not an object, so what it says is not known: leave it out, Pill builds it from the draft")),
    }
}

/// A Microsoft 365 send's arguments, built from the approved draft alone as
/// Microsoft Graph takes them: the server cuts a body's schema down to a
/// free object, so what it lists says nothing of its fields. What the draft
/// says takes the call's place; what changes nothing the member approved is
/// kept, each only as the server's own schema takes it (one it does not
/// take has the server wrap the whole body in another, and Graph refuse it
/// with the yes spent); anything else refuses the call before that.
pub fn rewrite_m365_args(tool: &str, given: &Map<String, Value>, approved: &ApprovedOutwardDraft, files: &[VerifiedAttachment], account: Option<&str>) -> Result<Map<String, Value>, String> {
    let name = name_words(tool).join("-");
    let mail = M365_SENDS.contains(&name.as_str());
    if !mail && !M365_NEW_EVENTS.contains(&name.as_str()) {
        return Err(format!("Pill does not know how `{tool}` sends: use `send-mail` or `create-calendar-event`"));
    }
    let when = if mail { None } else { Some(when_of(approved)?) };
    // Whose mailbox or which calendar it goes through, where the tool asks.
    let place = match name.as_str() {
        "send-shared-mailbox-mail" | "create-shared-calendar-event" => Some("userId"),
        "create-specific-calendar-event" => Some("calendarId"),
        _ => None,
    };
    let mut out = Map::new();
    let mut at: Option<&str> = None;
    let mut said: Option<&Map<String, Value>> = None;
    for (plain, (key, value)) in entries(given, m365_key)? {
        let keeps = ["includeHeaders", "excludeResponse", "confirm"].into_iter().find(|kept| kept.to_lowercase() == plain);
        match (plain.as_str(), keeps, value) {
            _ if key == DRAFT_ARG => {}
            ("body", ..) => said = m365_object(key, value)?,
            (_, Some(kept), Value::Bool(_)) => {
                out.insert(kept.to_owned(), value.clone());
            }
            ("timezone", _, Value::String(zone)) if !zone.trim().is_empty() && when.is_some() => {
                let zoned = when.as_ref().map(|when| when.zone).filter(|zoned| zone.trim().parse::<chrono_tz::Tz>().ok() == Some(*zoned));
                let zoned = zoned.ok_or_else(|| format!("the approved invite is in another time zone than the call's ({zone:?}): leave `timezone` out"))?;
                out.insert("timezone".into(), json!(zoned.name()));
            }
            (plain, _, Value::String(id)) if place.is_some_and(|place| place.to_lowercase() == plain) => at = Some(id.trim()).filter(|id| !id.is_empty()),
            _ if says_something(value) => return Err(m365_unapproved(key)),
            _ => {}
        }
    }
    if let Some(place) = place {
        let at = at.ok_or_else(|| format!("`{tool}` needs `{place}`: say it beside `{DRAFT_ARG}`"))?;
        // It goes in the request's address: none of what parts one.
        if place == "userId" && at.contains(['/', '\\', '?', '#', '%']) {
            return Err(format!("`userId` is {at:?}: name the mailbox or the calendar's owner by a plain address"));
        }
        out.insert(place.to_owned(), json!(at));
    }
    let empty = Map::new();
    let said = said.unwrap_or(&empty);
    let body = match &when {
        None => m365_mail(said, approved, files, account, at)?,
        Some(when) => m365_event(&name, said, approved, files, account, at, when)?,
    };
    if serde_json::to_vec(&body).map_or(usize::MAX, |written| written.len()) > M365_BODY_MOST {
        return Err(m365_too_large("the approved draft is over 4 MB with its files"));
    }
    out.insert("body".into(), Value::Object(body));
    Ok(out)
}

/// `sendMail`'s body. `mailbox`: the shared one it goes out from, which the
/// card must have named, address and all.
fn m365_mail(said: &Map<String, Value>, approved: &ApprovedOutwardDraft, files: &[VerifiedAttachment], account: Option<&str>, mailbox: Option<&str>) -> Result<Map<String, Value>, String> {
    let label = approved.from_label.as_deref().unwrap_or_default();
    match mailbox {
        Some(mailbox) => {
            if !is_address(mailbox) || address_of(mailbox) != mailbox {
                return Err(format!("`userId` is {mailbox:?}: name the shared mailbox by its address, so it can be held to the one the member saw"));
            }
            if !(is_address(label) && address_of(label).eq_ignore_ascii_case(mailbox)) {
                return Err(format!("it would go out from {mailbox}, which the approved draft does not show: ask again with `from_label` `{mailbox}` or `Name <{mailbox}>`"));
            }
            same_sender(label, Some(mailbox))?;
        }
        None => same_sender(label, account)?,
    }
    if let Some(file) = files.iter().find(|file| file.bytes.len() as u64 >= M365_FILE_MOST) {
        return Err(m365_too_large(&format!("`{}` is 3 MB or more", file.name)));
    }
    let people = |all: &[String]| all.iter().map(|who| json!({ "emailAddress": { "address": address_of(who) } })).collect::<Vec<_>>();
    // `text`, in lowercase: the server's schema takes no other spelling.
    let mut message = Map::from_iter([("subject".to_owned(), json!(approved.subject)), ("body".to_owned(), json!({ "contentType": "text", "content": approved.body })), ("toRecipients".to_owned(), json!(people(&approved.to)))]);
    if !approved.cc.is_empty() {
        message.insert("ccRecipients".into(), json!(people(&approved.cc)));
    }
    if !files.is_empty() {
        use base64::Engine as _;
        let kept = files.iter().map(|file| {
            json!({ "@odata.type": "#microsoft.graph.fileAttachment", "name": file.name, "contentType": media_type_header(&file.media_type), "contentBytes": base64::engine::general_purpose::STANDARD.encode(&file.bytes) })
        });
        message.insert("attachments".into(), Value::Array(kept.collect()));
    }
    // Always kept in Sent, whatever the call says, for the member to find.
    let mut out = Map::from_iter([("SaveToSentItems".to_owned(), json!(true))]);
    for (plain, (key, value)) in entries(said, str::to_lowercase)? {
        match (plain.as_str(), value) {
            ("message", value) => {
                let Some(given) = m365_object(key, value)? else { continue };
                for (plain, (key, value)) in entries(given, str::to_lowercase)? {
                    match plain.as_str() {
                        "subject" | "body" | "torecipients" | "ccrecipients" => {}
                        "attachments" => m365_same_files(value, files)?,
                        "importance" if says_something(value) => {
                            message.insert("importance".into(), m365_one_of(key, value, &["low", "normal", "high"])?);
                        }
                        _ if says_something(value) => return Err(m365_unapproved(key)),
                        _ => {}
                    }
                }
            }
            ("savetosentitems", Value::Bool(_)) => {}
            _ if says_something(value) => return Err(m365_unapproved(key)),
            _ => {}
        }
    }
    out.insert("Message".into(), Value::Object(message));
    Ok(out)
}

/// The files a Graph message names, held to the draft's ([`same_files`]).
fn m365_same_files(value: &Value, files: &[VerifiedAttachment]) -> Result<(), String> {
    let mut named = Vec::new();
    for item in match value {
        Value::Array(items) => items.as_slice(),
        other if !says_something(other) => return Ok(()),
        _ => return Err("the call's `attachments` is not a list: leave it out, the hub attaches the approved files".into()),
    } {
        let Some(item) = item.as_object() else { return Err("the call names a file with no `name`: leave `attachments` out, the hub attaches the approved files".into()) };
        let mut plain = Map::new();
        for (lower, (key, value)) in entries(item, str::to_lowercase)? {
            let key = match lower.as_str() {
                "@odata.type" if value.as_str().is_some_and(|kind| kind.trim_start_matches('#').eq_ignore_ascii_case("microsoft.graph.fileAttachment")) => continue,
                "size" if value.is_number() => continue,
                "name" => "name",
                "contenttype" => "contentType",
                "contentbytes" => "content",
                _ => key,
            };
            plain.insert(key.to_owned(), value.clone());
        }
        named.push(Value::Object(plain));
    }
    same_files(&Map::from_iter([("attachments".to_owned(), Value::Array(named))]), files)
}

/// One of the words Graph takes for `key`, spelled as it is there.
fn m365_one_of(key: &str, value: &Value, words: &[&str]) -> Result<Value, String> {
    let said = value.as_str().and_then(|said| words.iter().find(|word| word.eq_ignore_ascii_case(said.trim())));
    said.map(|word| json!(word)).ok_or_else(|| format!("the call's `{key}` is none of {}: leave it out", words.join(", ")))
}

/// A new event's body. `at`: the calendar (its id), or the person whose
/// calendar it goes in, which the card must have shown as its `Calendar`.
fn m365_event(name: &str, said: &Map<String, Value>, approved: &ApprovedOutwardDraft, files: &[VerifiedAttachment], account: Option<&str>, at: Option<&str>, when: &When) -> Result<Map<String, Value>, String> {
    if !files.is_empty() {
        return Err("an invite here carries no files: ask again without them, or with a link in its notes".into());
    }
    let shown = fact(approved, CALENDAR_FACTS);
    let label = approved.from_label.as_deref().unwrap_or_default();
    match at {
        Some(at) => {
            let same = shown.is_some_and(|shown| shown == at || (is_address(at) && shown.eq_ignore_ascii_case(at)));
            if !same {
                return Err(format!("it would go in the calendar {at:?}, which the approved invite does not show: ask again with that as its `Calendar` fact"));
            }
            // In someone else's calendar, it is they who invite.
            same_sender(label, if name == "create-shared-calendar-event" { Some(at).filter(|at| is_address(at)) } else { account })?;
        }
        None => {
            same_sender(label, account)?;
            let own = |calendar: &str| calendar.eq_ignore_ascii_case("primary") || account.is_some_and(|account| account.eq_ignore_ascii_case(calendar));
            if let Some(shown) = shown.filter(|shown| !own(shown)) {
                return Err(format!("the approved invite goes in {shown:?}, and `{name}` makes it in the member's own calendar: use `create-specific-calendar-event` with that as `calendarId`, or ask again with no `Calendar` fact"));
            }
        }
    }
    let clock = |at: chrono::NaiveDateTime| json!({ "dateTime": at.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": when.zone.name() });
    let guests = |all: &[String], kind: &str| all.iter().map(|who| json!({ "emailAddress": { "address": address_of(who) }, "type": kind })).collect::<Vec<_>>();
    let mut out = Map::from_iter([
        ("subject".to_owned(), json!(approved.subject)),
        ("body".to_owned(), json!({ "contentType": "text", "content": approved.body })),
        ("start".to_owned(), clock(when.start)),
        ("end".to_owned(), clock(when.end)),
        ("attendees".to_owned(), Value::Array([guests(&approved.to, "required"), guests(&approved.cc, "optional")].concat())),
    ]);
    let shown_at = fact(approved, PLACE_FACTS);
    if let Some(place) = shown_at {
        out.insert("location".into(), json!({ "displayName": place }));
    }
    for (plain, (key, value)) in entries(said, str::to_lowercase)? {
        let kept = match (plain.as_str(), value) {
            ("subject" | "body" | "attendees", _) => continue,
            ("start", value) if says_something(value) => {
                same_time("start", value, when.start, when)?;
                continue;
            }
            ("end", value) if says_something(value) => {
                same_time("end", value, when.end, when)?;
                continue;
            }
            ("location", _) if shown_at.is_some() => continue,
            ("location", value) if says_something(value) => return Err("the approved invite shows no place, so the member never saw the call's: ask again with a `Location` fact".into()),
            ("isonlinemeeting", Value::Bool(_)) => ("isOnlineMeeting", value.clone()),
            ("isreminderon", Value::Bool(_)) => ("isReminderOn", value.clone()),
            ("allownewtimeproposals", Value::Bool(_)) => ("allowNewTimeProposals", value.clone()),
            ("responserequested", Value::Bool(_)) => ("responseRequested", value.clone()),
            ("reminderminutesbeforestart", Value::Number(minutes)) if minutes.as_i64().is_some_and(|minutes| i32::try_from(minutes).is_ok()) => ("reminderMinutesBeforeStart", value.clone()),
            ("categories", Value::Array(all)) if all.iter().all(Value::is_string) => ("categories", value.clone()),
            ("onlinemeetingprovider", value) if says_something(value) => ("onlineMeetingProvider", m365_one_of(key, value, &["unknown", "teamsForBusiness", "skypeForBusiness", "skypeForConsumer"])?),
            ("showas", value) if says_something(value) => ("showAs", m365_one_of(key, value, &["free", "tentative", "busy", "oof", "workingElsewhere", "unknown"])?),
            ("importance", value) if says_something(value) => ("importance", m365_one_of(key, value, &["low", "normal", "high"])?),
            (_, value) if says_something(value) => return Err(m365_unapproved(key)),
            _ => continue,
        };
        out.insert(kept.0.to_owned(), kept.1);
    }
    Ok(out)
}

/// What a hosted server answered a gated send, settled on its outward
/// action: an error (`isError`, or a JSON-RPC `error`) cancels it with
/// why; anything else resolves it with the ids the answer carries.
///
/// Microsoft 365's server says a request Graph never answered (a timeout, a
/// connection lost) and one Graph refused in the same way, and sends neither
/// again: only a `4xx` it names (`_meta.http_status`), or a call it could
/// not read, was surely not sent. Any other is not confirmed.
pub fn mcp_outcome(approved: &ApprovedOutwardDraft, answer: Option<&Value>) -> Result<Sent, String> {
    let Some(answer) = answer else { return Err(format!("{UNCONFIRMED}the server gave no answer")) };
    let m365 = approved.integration_id.as_deref().is_some_and(|id| id.trim().eq_ignore_ascii_case(MICROSOFT_365));
    let refused = |said: &str, surely: bool| {
        let said = one_line(said, 200);
        Err(if surely { format!("the server refused it: {said}") } else { format!("{UNCONFIRMED}the server answered with an error: {said}") })
    };
    if let Some(error) = answer.get("error") {
        let said = error.get("message").and_then(Value::as_str).unwrap_or("an error");
        let unread = error.get("code").and_then(Value::as_i64).is_some_and(|code| matches!(code, -32700 | -32602..=-32600));
        return refused(said, !m365 || unread);
    }
    let result = answer.get("result").cloned().unwrap_or(Value::Null);
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let said = result.pointer("/content/0/text").and_then(Value::as_str).unwrap_or("an error");
        let status = result.pointer("/_meta/http_status").and_then(Value::as_i64);
        return refused(said, !m365 || status.is_some_and(|status| (400..500).contains(&status)));
    }
    Ok(Sent { references: provider_ids(&result), recipients: approved.to.iter().chain(&approved.cc).map(|r| address_of(r).to_owned()).collect() })
}

/// A hosted server's refusal of a gated call, as the server would say one
/// (`isError`), so the thread reads why.
pub fn refused_answer(id: Option<&Value>, why: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.cloned().unwrap_or(Value::Null), "result": { "content": [{ "type": "text", "text": why }], "isError": true } })
}

/// A gated send claimed and on its way to a hosted server: settled from
/// its answer ([`Settling::finish`]), or, dropped unanswered (the call
/// failed before any answer, or was stopped), cancelled: not confirmed,
/// unless [`Settling::unsent_if_dropped`] last said it was not sent.
#[derive(Debug)]
pub struct Settling {
    way: std::sync::Weak<WayIn>,
    approved: Option<ApprovedOutwardDraft>,
    /// Why it was not sent, should it be dropped now; none: it may have been.
    unsent: Option<&'static str>,
}

impl Settling {
    pub fn new(way: &Arc<WayIn>, approved: ApprovedOutwardDraft) -> Settling {
        Settling { way: Arc::downgrade(way), approved: Some(approved), unsent: None }
    }

    /// How it is settled if dropped from here on: as not sent, `why` said,
    /// while its server has it turned away unread, or (none, as at first) as
    /// not confirmed, from right before it leaves again.
    pub fn unsent_if_dropped(&mut self, why: Option<&'static str>) {
        self.unsent = why;
    }

    /// Settled as not sent: the server turned the call away before reading
    /// it (its sign-in, or its session, refused).
    pub async fn not_sent(self, why: &str) {
        self.cancel(why.to_owned()).await;
    }

    /// Settled as not confirmed, with `why` in the hub's own words: it left,
    /// and what came of it is not known.
    pub async fn unconfirmed(self, why: &str) {
        self.cancel(format!("{UNCONFIRMED}{why}")).await;
    }

    async fn cancel(mut self, why: String) {
        if let (Some(approved), Some(way)) = (self.approved.take(), self.way.upgrade()) {
            let _ = settle(&way, &approved, Err(why)).await;
        }
    }

    /// Settled from the server's answer ([`mcp_outcome`]).
    pub async fn finish(mut self, answer: Option<&Value>) {
        let (Some(approved), Some(way)) = (self.approved.take(), self.way.upgrade()) else { return };
        let outcome = mcp_outcome(&approved, answer);
        let _ = settle(&way, &approved, outcome).await;
    }

    /// The outcome of a send its server answered through its machine, off
    /// the reader that took the answer: [`Settling::finish`] where `gone` is
    /// not said, else [`Settling::not_sent`].
    pub fn finish_apart(self, answer: Option<Value>, gone: bool) {
        // With no runtime left it is dropped here, and the hub says it not
        // confirmed as it starts again.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        runtime.spawn(async move {
            if gone {
                self.not_sent("its session with the server had ended").await;
            } else {
                self.finish(answer.as_ref()).await;
            }
        });
    }
}

impl Drop for Settling {
    fn drop(&mut self) {
        let (Some(approved), Some(way)) = (self.approved.take(), self.way.upgrade()) else { return };
        let why = self.unsent.map_or_else(|| format!("{UNCONFIRMED}the server gave no answer"), str::to_owned);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = settle(&way, &approved, Err(why)).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::{OutwardActionId, PreflightFact};

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn draft(channel: OutwardDraftChannel) -> ApprovedOutwardDraft {
        ApprovedOutwardDraft {
            ask: AskId::parse("ask_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
            part: "p1".into(),
            project: None,
            thread: None,
            channel,
            to: vec!["Alex Doe <alex@supplier.example>".into()],
            cc: vec!["robin@print.example".into()],
            subject: "Terms accepted".into(),
            body: "Hi Alex,\n\nAccepted.\n--\nBoundary? No.".into(),
            from_label: Some("Pill Ops <ops@pill.dev>".into()),
            integration_id: Some(EMAILS.into()),
            profile: None,
            profile_id: None,
            attachments: Vec::new(),
            event_meta: Vec::new(),
            outward_action_id: OutwardActionId::parse("oac_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(),
            edited_by_member: true,
            approved_at: 1_900_000_000_000,
        }
    }

    #[test]
    fn himalaya_sends_are_refused_in_every_abbreviation_and_reads_pass() {
        for refused in [
            &["message", "send"][..],
            &["m", "s"],
            &["me", "se"],
            &["msg", "send"],
            &["messages", "sen"],
            &["template", "send"],
            &["t", "s"],
            &["tpl", "send"],
            &["sm", "s"],
            &["send"],
            &["--output", "json", "message", "send"],
            &["message", "write", "--send"],
            &["message", "reply", "42", "--send"],
            &["message", "forward", "42", "--send=true"],
            &["compose", "--send"],
            // Review 1 P1-1: each of these is a real send in the pinned build.
            &["smtp", "send", "--mail-from", "a@b.example", "--rcpt-to", "c@d.example"],
            &["smt", "se"],
            &["smtp", "raw"],
            &["-q", "smtp", "send"],
            &["message", "add", "-m", "Sent", "--send"],
            &["message", "save", "-m", "Sent", "--send"],
            &["message", "new", "--to", "a@b.example", "--send"],
            &["message", "fwd", "42", "--to", "a@b.example", "--send"],
            &["message", "add", "--send=true"],
            // A flag that takes a value never hides what follows it.
            &["--log-level", "debug", "message", "send"],
            &["message", "--output", "json", "send"],
        ] {
            assert!(exec_gate(EMAILS, &argv(refused)).is_err(), "{refused:?}");
        }
        for passes in [
            &["envelope", "list", "--output", "json"][..],
            &["message", "read", "42"],
            &["message", "save"],
            &["template", "save"],
            &["mailbox", "list"],
            &["envelope", "search", "subject", "send"],
            &["attachment", "download", "42"],
            &["message", "reply", "42"],
            &["account", "check"],
            &["message", "move", "42", "--to", "Send"],
            &["message", "read", "42", "--mailbox", "s"],
            &["--json", "message", "read", "42", "--mailbox", "Sent"],
        ] {
            assert!(exec_gate(EMAILS, &argv(passes)).is_ok(), "{passes:?}");
        }
        let said = exec_gate(EMAILS, &argv(&["message", "send"])).unwrap_err();
        assert!(said.contains("outward_draft") && said.contains(OUTWARD_SEND_TOOL), "{said}");
    }

    #[test]
    fn ical_invites_and_rsvps_are_refused_and_local_events_pass() {
        assert!(exec_gate(APPLE_CALENDAR, &argv(&["add", "Sync", "-s", "10am", "-e", "11am", "--invite", "a@b.example"])).is_err());
        assert!(exec_gate(APPLE_CALENDAR, &argv(&["update", "--id", "X", "--invite=a@b.example"])).is_err());
        assert!(exec_gate(APPLE_CALENDAR, &argv(&["rsvp", "--id", "X", "accept"])).is_err());
        assert!(exec_gate(APPLE_CALENDAR, &argv(&["rs", "--id", "X"])).is_err());
        assert!(exec_gate(APPLE_CALENDAR, &argv(&["add", "Dentist", "-s", "10am", "-e", "11am"])).is_ok());
        assert!(exec_gate(APPLE_CALENDAR, &argv(&["today", "-o", "json"])).is_ok());
        assert!(exec_gate(VDIRSYNCER, &argv(&["sync"])).is_ok());
        assert!(exec_gate("github", &argv(&["message", "send"])).is_ok());
    }

    /// Google's own schemas (its MCP reference, 2026-12-22), as much of
    /// them as is read here.
    fn gmail_send() -> Value {
        json!({ "type": "object", "properties": {
            "to": { "type": "array", "items": { "type": "string" } }, "cc": { "type": "array", "items": { "type": "string" } }, "bcc": { "type": "array", "items": { "type": "string" } },
            "subject": { "type": "string" }, "body": { "type": "string" }, "htmlBody": { "type": "string" }, "includeSignature": { "type": "boolean" },
            "draftId": { "type": "string" }, "replyToMessageId": { "type": "string" }, "replyThreadId": { "type": "string" },
            "attachments": { "type": "array", "items": { "$ref": "#/$defs/Attachment" } } },
            "$defs": { "Attachment": { "type": "object", "properties": { "id": { "type": "string" }, "filename": { "type": "string" }, "mimeType": { "type": "string" }, "content": { "type": "string" }, "inline": { "type": "boolean" } } } } })
    }

    fn calendar_create() -> Value {
        json!({ "type": "object", "required": ["summary", "startTime", "endTime"], "properties": {
            "summary": { "type": "string" }, "description": { "type": "string" }, "location": { "type": "string" }, "startTime": { "type": "string" }, "endTime": { "type": "string" }, "timeZone": { "type": "string" }, "calendarId": { "type": "string" }, "recurrenceData": { "type": "array", "items": { "type": "string" } },
            "notificationLevel": { "type": "string", "enum": ["NOTIFICATION_LEVEL_UNSPECIFIED", "NONE", "EXTERNAL_ONLY", "ALL"] },
            "attendees": { "type": "array", "items": { "$ref": "#/$defs/Attendee" } } },
            "$defs": { "Attendee": { "type": "object", "properties": { "email": { "type": "string" }, "optionalAttendee": { "type": "boolean" } } } } })
    }

    fn calendar_update() -> Value {
        json!({ "type": "object", "properties": { "eventId": { "type": "string" }, "description": { "type": "string" }, "addedAttendees": { "type": "array" }, "notificationLevel": { "type": "string" } } })
    }

    #[test]
    fn hosted_sends_and_invites_are_classed_and_drafts_and_local_events_are_not() {
        let none = json!({});
        let of = |integration: &str, tool: &str, args: &Value| classify_mcp(integration, tool, args, &calendar_update());
        for tool in ["send_email", "sendMessage", "gmail_send_message", "send_draft", "reply_to_email", "reply", "forward", "email_submission_set"] {
            assert_eq!(of(GOOGLE_WORKSPACE, tool, &none), Some(McpOutward::Email), "{tool}");
        }
        for tool in ["create_draft", "search_emails", "list_messages", "create_reply_draft", "get_thread", "update_draft"] {
            assert_eq!(of(FASTMAIL, tool, &none), None, "{tool}");
        }
        assert_eq!(of(GOOGLE_WORKSPACE, "create_event", &json!({ "summary": "Focus" })), None);
        assert_eq!(of(GOOGLE_WORKSPACE, "create_event", &json!({ "attendees": [{ "email": "a@b.example" }], "notificationLevel": "NONE" })), Some(McpOutward::Invite), "guests are always asked about");
        assert_eq!(of(GOOGLE_WORKSPACE, "create_event", &json!({ "a": { "b": [{ "attendeeEmails": ["a@b.example"] }] } })), Some(McpOutward::Invite), "however deep");
        // Amendment A: a change tells every guest unless it says otherwise.
        for args in [json!({ "eventId": "e1", "description": "x" }), json!({ "eventId": "e1", "notificationLevel": "NOTIFICATION_LEVEL_UNSPECIFIED" }), json!({ "eventId": "e1", "notificationLevel": "EXTERNAL_ONLY" }), json!({ "eventId": "e1", "sendUpdates": "none" }), json!({ "eventId": "e1", "notificationLevel": "NONE", "addedAttendees": [{ "email": "a@b.example" }] })] {
            for tool in ["update_event", "patchEvent", "delete_event"] {
                assert_eq!(of(GOOGLE_WORKSPACE, tool, &args), Some(McpOutward::Unshown), "{tool} {args}");
            }
        }
        for tool in ["update_event", "delete_event"] {
            assert_eq!(of(GOOGLE_WORKSPACE, tool, &json!({ "eventId": "e1", "notificationLevel": "NONE" })), None, "{tool}");
        }
        for tool in ["respond_to_event", "rsvp", "decline_event"] {
            assert_eq!(of(GOOGLE_WORKSPACE, tool, &json!({ "eventId": "e1", "notificationLevel": "NONE" })), Some(McpOutward::Unshown), "{tool}: the card does not show the event");
        }
        for tool in ["list_events", "get_event", "search_events", "list_calendars", "suggest_time", "update_calendar"] {
            assert_eq!(of(GOOGLE_WORKSPACE, tool, &none), None, "{tool}");
        }
        assert_eq!(of("github", "send_email", &none), None);
        for host in ["chatmcp", "drivemcp", "docsmcp", "sheetsmcp", "slidesmcp", "tasksmcp"] {
            assert!(!mail_or_calendar_server(&format!("https://{host}.googleapis.com/mcp/v1")), "{host}: a comment's reply is no email");
        }
        assert!(!mail_or_calendar_server("https://people.googleapis.com/mcp/v1"));
        for url in ["https://gmailmcp.googleapis.com/mcp/v1", "https://calendarmcp.googleapis.com/mcp/v1", "https://api.fastmail.com/mcp", "https://drivemcp.googleapis.com.evil.example/mcp"] {
            assert!(mail_or_calendar_server(url), "{url}");
        }
    }

    /// A new event that names a draft is the invite it approved, though its
    /// own arguments say no guest; one that names none is the member's alone.
    #[test]
    fn a_new_event_that_names_a_draft_is_an_invite_whoever_it_leaves_out() {
        let draft = json!({ "ask": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "part": "p1" });
        let of = |integration: &str, tool: &str, args: &Value| classify_mcp(integration, tool, args, &calendar_create());
        for (integration, tool) in [(GOOGLE_WORKSPACE, "create_event"), (FASTMAIL, "create_calendar_event"), (MICROSOFT_365, "create-calendar-event"), (MICROSOFT_365, "create-specific-calendar-event"), (MICROSOFT_365, "create-shared-calendar-event")] {
            for named in [json!({ DRAFT_ARG: draft }), json!({ "summary": "Focus", "attendees": [], "notificationLevel": "NONE", DRAFT_ARG: draft }), json!({ DRAFT_ARG: "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV" }), json!({ "body": { DRAFT_ARG: draft } })] {
                assert_eq!(of(integration, tool, &named), Some(McpOutward::Invite), "{tool} {named}");
            }
            for alone in [json!({}), json!({ "summary": "Focus", "attendees": [] }), json!({ "summary": "Focus", DRAFT_ARG: null })] {
                assert_eq!(of(integration, tool, &alone), None, "{tool} {alone}");
            }
        }
        // What sends nothing is no send for naming one.
        for (integration, tool) in [(GOOGLE_WORKSPACE, "list_events"), (GOOGLE_WORKSPACE, "create_draft"), (MICROSOFT_365, "list-calendar-events"), (MICROSOFT_365, "create-draft-email")] {
            assert_eq!(of(integration, tool, &json!({ DRAFT_ARG: draft })), None, "{tool}");
        }
    }

    #[test]
    fn headers_with_line_breaks_are_never_sent() {
        let mut d = draft(OutwardDraftChannel::Email);
        assert!(guard_headers(&d).is_ok());
        d.subject = "Hi\r\nBcc: evil@x.example".into();
        assert!(guard_headers(&d).is_err());
        let mut d = draft(OutwardDraftChannel::Email);
        d.to = vec!["alex@supplier.example\nBcc: evil@x.example".into()];
        assert!(guard_headers(&d).is_err());
        let mut d = draft(OutwardDraftChannel::Email);
        d.to = Vec::new();
        assert!(guard_headers(&d).is_err());
        let mut d = draft(OutwardDraftChannel::Email);
        d.to = vec!["Alex".into()];
        assert!(guard_headers(&d).is_err(), "a name alone is no address");
        let mut d = draft(OutwardDraftChannel::CalendarInvite);
        d.event_meta = vec![PreflightFact { label: "Start".into(), value: "10am\r\nX".into(), tone: None }];
        assert!(guard_headers(&d).is_err());
    }

    #[test]
    fn a_message_is_built_from_the_approved_draft_alone() {
        let d = draft(OutwardDraftChannel::Email);
        let headers = MimeHeaders { from: "Pill Ops <ops@pill.dev>".into(), message_id: "<pill-1@pill.dev>".into(), date: rfc5322_date(1_900_000_000_000), reply_to_id: Some("abc@mail.example".into()) };
        let plain = build_mime(&d, &[], &headers).unwrap();
        assert!(plain.starts_with("From: \"Pill Ops\" <ops@pill.dev>\r\nTo: \"Alex Doe\" <alex@supplier.example>\r\nCc: robin@print.example\r\nSubject: Terms accepted\r\n"), "{plain}");
        assert!(plain.contains("In-Reply-To: <abc@mail.example>\r\nReferences: <abc@mail.example>\r\n"));
        assert!(plain.contains("Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n"));
        assert!(!plain.contains("Boundary? No."), "the body is base64");
        assert!(rfc5322_date(1_900_000_000_000).ends_with("+0000"));
        let files = vec![VerifiedAttachment { name: "../Q3 \"plan\";ü.pdf".into(), media_type: "application/pdf".into(), size: 3, bytes: b"%PD".to_vec() }];
        let mixed = build_mime(&d, &files, &headers).unwrap();
        assert!(mixed.contains("Content-Type: multipart/mixed; boundary=\"pill-"));
        assert!(mixed.contains("Content-Type: application/pdf\r\n"));
        assert!(mixed.contains("filename=\"Q3 plan__.pdf\"; filename*=UTF-8''Q3%20plan%3B%C3%BC.pdf"), "{mixed}");
        assert!(mixed.contains("JVBE\r\n"), "the file's bytes, base64");
        let mut unicode = draft(OutwardDraftChannel::Email);
        unicode.subject = "Café terms".into();
        assert!(build_mime(&unicode, &[], &headers).unwrap().contains("Subject: =?UTF-8?B?"));
        let evil = MimeHeaders { from: "ops@pill.dev\r\nBcc: x@y.example".into(), ..headers.clone() };
        assert!(build_mime(&d, &[], &evil).is_err());
    }

    fn said(label: &str, value: &str) -> PreflightFact {
        PreflightFact { label: label.into(), value: value.into(), tone: None }
    }

    fn invite(facts: &[(&str, &str)]) -> ApprovedOutwardDraft {
        let mut d = draft(OutwardDraftChannel::CalendarInvite);
        d.event_meta = facts.iter().map(|(label, value)| said(label, value)).collect();
        d
    }

    const TIMES: [(&str, &str); 3] = [("Starts", "Fri 8 Jan 2027, 10:00"), ("Ends", "Fri 8 Jan 2027, 10:30"), ("Time zone", "Europe/Tallinn (UTC+02:00)")];

    #[test]
    fn an_invite_is_added_from_the_approved_draft_and_its_facts() {
        let mut d = invite(&[TIMES[0], TIMES[1], TIMES[2], ("Location", "-Room 4"), ("Calendar", "Work")]);
        d.subject = "-i".into();
        let argv = ical_argv(&d).unwrap();
        assert_eq!(argv[..5], ["add", "--title=-i", "--start=2027-01-08 10:00", "--end=2027-01-08 10:30", "--timezone=Europe/Tallinn"]);
        for wanted in ["--location=-Room 4", "--calendar=Work", "--invite=alex@supplier.example", "--invite=robin@print.example"] {
            assert!(argv.iter().any(|a| a == wanted), "{wanted}: {argv:?}");
        }
        assert!(argv[1..].iter().all(|a| a.starts_with("--") && a.contains('=')), "no value stands alone: {argv:?}");
        // What the member did not see, or could not be read, is refused
        // before his yes is spent.
        for facts in [
            &TIMES[..2],
            &TIMES[1..],
            &[TIMES[0], TIMES[2]][..],
            &[("Start", "tomorrow 10am"), TIMES[1], TIMES[2]],
            &[("Start", "8 Jan 2027"), TIMES[1], TIMES[2]],
            &[("Start", "Thu 8 Jan 2027, 10:00"), TIMES[1], TIMES[2]],
            &[TIMES[0], TIMES[1], ("Time zone", "Tallinn")],
            &[("Start", "2027-01-08 11:00"), TIMES[1], TIMES[2]],
            &[TIMES[0], TIMES[1], TIMES[2], ("Repeats", "Weekly")],
        ] {
            assert!(ical_argv(&invite(facts)).is_err(), "{facts:?}");
        }
    }

    fn file(name: &str, bytes: &[u8]) -> VerifiedAttachment {
        VerifiedAttachment { name: name.into(), media_type: "application/pdf".into(), size: bytes.len() as u64, bytes: bytes.to_vec() }
    }

    /// The account the drafts here are shown as from.
    const OPS: Option<&str> = Some("ops@pill.dev");

    fn built(kind: McpOutward, tool: &str, args: Value, d: &ApprovedOutwardDraft, files: &[VerifiedAttachment], schema: &Value, account: Option<&str>) -> Result<Value, String> {
        rewrite_args(kind, tool, args.as_object().unwrap(), d, files, schema, account).map(Value::Object)
    }

    #[test]
    fn a_hosted_email_is_built_from_the_approved_draft() {
        let d = draft(OutwardDraftChannel::Email);
        let email = |args: Value| built(McpOutward::Email, "send_message", args, &d, &[], &gmail_send(), OPS);
        let out = email(json!({ "to": ["eve@x.example"], "subject": "Other", "body": "Other text", "htmlBody": "<b>x</b>", "replyThreadId": "t1", "includeSignature": false })).unwrap();
        assert_eq!(out, json!({ "to": ["alex@supplier.example"], "cc": ["robin@print.example"], "subject": "Terms accepted", "body": d.body, "replyThreadId": "t1" }), "the draft's alone, in its thread");
        for args in [json!({ "raw": "RnJvbTog" }), json!({ "bcc": ["spy@x.example"] }), json!({ "draftId": "d1" }), json!({ "includeSignature": true }), json!({ "message": { "raw": "RnJvbTog" } }), json!({ "from": "someone@else.example" })] {
            assert!(email(args.clone()).is_err(), "{args}");
        }
        for tool in ["forward", "reply_all"] {
            assert!(built(McpOutward::Email, tool, json!({}), &d, &[], &gmail_send(), OPS).is_err(), "{tool}");
        }
        // The sender shown is the account that sends.
        assert!(built(McpOutward::Email, "send_message", json!({}), &d, &[], &gmail_send(), Some("other@pill.dev")).unwrap_err().contains("ask again with the right sender"));
        // A tool with no argument for something approved is refused before
        // the yes is spent, and so is one that lists none.
        let reply = json!({ "type": "object", "properties": { "messageId": { "type": "string" }, "to": { "type": "array", "items": { "type": "string" } }, "cc": { "type": "array", "items": { "type": "string" } }, "body": { "type": "string" } } });
        let why = built(McpOutward::Email, "reply", json!({ "messageId": "1" }), &d, &[], &reply, OPS).unwrap_err();
        assert!(why.contains("subject") && why.contains("replyThreadId"), "{why}");
        assert!(built(McpOutward::Email, "send_message", json!({}), &d, &[], &Value::Null, OPS).is_err());
        // Text addresses, an HTML-only body and a nested message.
        let other = json!({ "type": "object", "properties": { "email": { "type": "object", "properties": { "to": { "type": "string" }, "cc": { "type": "string" }, "subject": { "type": ["string", "null"] }, "html": { "type": "string" } } } } });
        let out = built(McpOutward::Email, "send_email", json!({ "email": { "to": "eve@x.example" } }), &d, &[], &other, OPS).unwrap();
        assert_eq!((&out["email"]["to"], out["email"]["html"].as_str().unwrap().starts_with("Hi Alex,<br>")), (&json!("alex@supplier.example"), true));
        assert!(built(McpOutward::Email, "send_email", json!({ "email": { "raw": "x" } }), &d, &[], &other, OPS).is_err());
    }

    #[test]
    fn a_hosted_emails_files_are_the_hubs_own_bytes() {
        let d = draft(OutwardDraftChannel::Email);
        let files = [file("terms.pdf", b"%PD")];
        let email = |args: Value| built(McpOutward::Email, "send_message", args, &d, &files, &gmail_send(), OPS);
        let approved = json!([{ "filename": "terms.pdf", "mimeType": "application/pdf", "content": "JVBE" }]);
        for args in [json!({}), json!({ "attachments": [{ "filename": "terms.pdf", "content": "ZXZpbA==" }] })] {
            assert_eq!(email(args.clone()).unwrap()["attachments"], approved, "{args}: never the call's bytes");
        }
        for args in [
            json!([{ "filename": "secrets.zip", "content": "eA==" }]),
            json!([{ "filename": "terms.pdf", "content": "eA==" }, { "filename": "terms.pdf", "content": "eA==" }]),
            json!([{ "filename": "terms.pdf", "fileUrl": "https://x.example/f" }]),
            json!([{ "filename": "terms.pdf", "blobId": "b1" }]),
            json!([{ "filename": "terms.pdf", "path": "/etc/passwd" }]),
            json!(["terms.pdf"]),
        ] {
            assert!(email(json!({ "attachments": args })).is_err(), "{args}");
        }
        assert!(built(McpOutward::Email, "send_message", json!({ "attachments": [{ "filename": "terms.pdf", "content": "eA==" }] }), &d, &[], &gmail_send(), OPS).is_err(), "a file the draft never had");
        let by_id = json!({ "type": "object", "properties": { "to": { "type": "array" }, "cc": { "type": "array" }, "subject": { "type": "string" }, "body": { "type": "string" }, "attachments": { "type": "array", "items": { "type": "object", "properties": { "name": { "type": "string" }, "blobId": { "type": "string" } } } } } });
        assert!(built(McpOutward::Email, "send_email", json!({}), &d, &files, &by_id, OPS).unwrap_err().contains("not their bytes"));
        assert!(hashes_to(b"%PD", &{ use sha2::Digest as _; sha2::Sha256::digest(b"%PD").iter().map(|b| format!("{b:02X}")).collect::<String>() }) && !hashes_to(b"%PE", "00"));
    }

    #[test]
    fn a_hosted_invite_is_built_from_the_approved_draft() {
        let d = invite(&TIMES);
        let event = |args: Value| built(McpOutward::Invite, "create_event", args, &d, &[], &calendar_create(), OPS);
        let out = event(json!({ "summary": "x", "attendees": [{ "email": "eve@x.example" }], "startTime": "2027-01-08T10:00:00", "notificationLevel": "NONE", "calendarId": "primary" })).unwrap();
        assert_eq!(
            out,
            json!({ "summary": "Terms accepted", "description": d.body, "startTime": "2027-01-08T10:00:00", "endTime": "2027-01-08T10:30:00", "timeZone": "Europe/Tallinn", "calendarId": "primary", "notificationLevel": "ALL",
                "attendees": [{ "email": "alex@supplier.example" }, { "email": "robin@print.example", "optionalAttendee": true }] }),
            "its guests are told, whatever the call says"
        );
        assert!(event(json!({ "startTime": "2027-01-08T08:00:00Z" })).is_ok(), "the same moment");
        for args in [json!({ "startTime": "2027-01-09T10:00:00" }), json!({ "startTime": "2027-01-08T10:00:00Z" }), json!({ "timeZone": "America/New_York" }), json!({ "recurrenceData": ["RRULE:FREQ=DAILY"] }), json!({ "location": "Elsewhere" }), json!({ "eventId": "e1" }), json!({ "visibility": "public" }), json!({ "notificationLevel": 1 }), json!({ "notificationLevel": ["NONE"] }), json!({ "notificationLevel": {} }), json!({ "calendarId": "team@group.calendar.example" }), json!({ "attachments": [{ "title": "a", "fileUrl": "https://x.example" }] })] {
            assert!(event(args.clone()).is_err(), "{args}");
        }
        // No zone shown: neither the call's nor the account's stands in.
        assert!(built(McpOutward::Invite, "create_event", json!({ "timeZone": "Europe/Tallinn" }), &invite(&TIMES[..2]), &[], &calendar_create(), OPS).unwrap_err().contains("time zone"));
        // Optional attendees a tool cannot mark, and a time as an object.
        let mut flat = calendar_create();
        flat["properties"]["attendees"] = json!({ "type": "array", "items": { "type": "string" } });
        assert!(built(McpOutward::Invite, "create_event", json!({}), &d, &[], &flat, OPS).unwrap_err().contains("optional attendees"));
        let mut nested = calendar_create();
        nested["properties"]["startTime"] = json!({ "type": "object", "properties": { "dateTime": {}, "timeZone": {} } });
        assert_eq!(built(McpOutward::Invite, "create_event", json!({}), &d, &[], &nested, OPS).unwrap()["startTime"], json!({ "dateTime": "2027-01-08T10:00:00", "timeZone": "Europe/Tallinn" }));
    }

    /// The approved moment, however its offset is written, goes out on the
    /// approved zone's clock, through both calendars; the card's own time
    /// said again by the call is the same time.
    #[test]
    fn an_invites_time_with_an_offset_is_that_moment_in_the_approved_zone() {
        for (start, end) in [
            ("2027-01-08T08:00:00Z", "2027-01-08T08:30:00Z"),
            ("2027-01-08T03:00:00-05:00", "2027-01-08T03:30:00-05:00"),
            ("2027-01-08T10:00:00+02:00", "2027-01-08T10:30:00+02:00"),
            ("2027-01-08T08:00:00Z", "2027-01-08 10:30"),
        ] {
            let d = invite(&[("Start", start), ("End", end), TIMES[2]]);
            assert_eq!(ical_argv(&d).unwrap()[2..5], ["--start=2027-01-08 10:00", "--end=2027-01-08 10:30", "--timezone=Europe/Tallinn"], "{start}");
            for args in [json!({}), json!({ "startTime": start, "endTime": end }), json!({ "startTime": "2027-01-08T10:00:00", "timeZone": "Europe/Tallinn" })] {
                let out = built(McpOutward::Invite, "create_event", args.clone(), &d, &[], &calendar_create(), OPS).unwrap();
                assert_eq!((&out["startTime"], &out["endTime"], &out["timeZone"]), (&json!("2027-01-08T10:00:00"), &json!("2027-01-08T10:30:00"), &json!("Europe/Tallinn")), "{start} {args}");
            }
            // The card's digits under another offset are another moment.
            for wrong in ["2027-01-08T10:00:00Z", "2027-01-08T08:00:00-05:00", "2027-01-08T08:00:00"] {
                assert!(built(McpOutward::Invite, "create_event", json!({ "startTime": wrong }), &d, &[], &calendar_create(), OPS).is_err(), "{start} {wrong}");
            }
            // A tool that takes no zone is told the moment itself.
            let mut zoneless = calendar_create();
            zoneless["properties"].as_object_mut().unwrap().remove("timeZone");
            assert_eq!(built(McpOutward::Invite, "create_event", json!({}), &d, &[], &zoneless, OPS).unwrap()["startTime"], json!("2027-01-08T10:00:00+02:00"), "{start}");
        }
        // Another day in the zone, and an end before its start once both are
        // the same clock's.
        let late = invite(&[("Start", "2027-01-08T23:30:00Z"), ("End", "2027-01-09T00:30:00Z"), TIMES[2]]);
        assert_eq!(ical_argv(&late).unwrap()[2..4], ["--start=2027-01-09 01:30", "--end=2027-01-09 02:30"]);
        assert!(ical_argv(&invite(&[("Start", "2027-01-08T10:00:00Z"), ("End", "2027-01-08T10:30:00+02:00"), TIMES[2]])).unwrap_err().contains("ends before"));
    }

    /// A sender shown with an address is the account's own, alone or after a
    /// name; where no account is known, none is shown.
    #[test]
    fn a_sender_shown_is_the_account_or_shows_no_address() {
        for good in ["ops@pill.dev", "OPS@pill.dev", " Pill Ops <ops@pill.dev> ", "Pill Ops", ""] {
            assert_eq!(same_sender(good, OPS), Ok(()), "{good:?}");
        }
        for bad in [
            "other@pill.dev",
            "Pill Ops <other@pill.dev>",
            "Ops - other@pill.dev",
            "other@pill.dev (Pill)",
            "ops@pill.dev (Pill)",
            "other@pill.dev <ops@pill.dev>",
            "ops@pill.dev <other@pill.dev>",
            "Ops <ops@pill.dev> for other@pill.dev",
            "ops@pill.dev, other@pill.dev",
            "ops@pill.dev@other.dev",
            "@ops",
        ] {
            assert!(same_sender(bad, OPS).unwrap_err().contains("ask again with the right sender"), "{bad:?}");
            assert!(same_sender(bad, None).unwrap_err().contains("ask again with no address"), "{bad:?}");
        }
        assert!(same_sender("ops@pill.dev", None).is_err() && same_sender("Pill Ops", None).is_ok());
        for (label, sent) in [(Some("Pill Ops <ops@pill.dev>"), false), (Some("Ops - other@pill.dev"), false), (Some("Pill Ops"), true), (None, true)] {
            let (mut mail, mut event) = (draft(OutwardDraftChannel::Email), invite(&TIMES));
            mail.from_label = label.map(str::to_owned);
            event.from_label = label.map(str::to_owned);
            assert_eq!(built(McpOutward::Email, "send_message", json!({}), &mail, &[], &gmail_send(), None).is_ok(), sent, "{label:?}");
            assert_eq!(built(McpOutward::Invite, "create_event", json!({}), &event, &[], &calendar_create(), None).is_ok(), sent, "{label:?}");
        }
    }

    /// An email goes out as its profile's own address, under the name the
    /// draft shows; with no address known, none in the draft stands in.
    #[test]
    fn an_email_is_from_its_profiles_own_address_alone() {
        for (label, from) in [(None, "ops@pill.dev"), (Some(" "), "ops@pill.dev"), (Some("Pill Ops"), "Pill Ops <ops@pill.dev>"), (Some("Pill Ops <OPS@pill.dev>"), "Pill Ops <ops@pill.dev>"), (Some("ops@pill.dev"), "ops@pill.dev")] {
            assert_eq!(from_of(label, OPS).unwrap(), from, "{label:?}");
        }
        assert!(from_of(Some("Pill Ops <me@home.example>"), OPS).unwrap_err().contains("ask again with the right sender"));
        for label in [None, Some("Pill Ops"), Some("Pill Ops <ops@pill.dev>")] {
            for own in [None, Some(""), Some("octo")] {
                assert!(from_of(label, own).unwrap_err().contains("says no address"), "{label:?} {own:?}");
            }
        }
    }

    /// Where drafts are not offered, each integration says and blocks what it
    /// did before them: every note of theirs is found, and nothing else moves.
    #[test]
    fn a_hub_without_drafts_reads_the_built_ins_as_before_them() {
        let catalog = super::super::Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
        let of_drafts = |note: &str| note.contains("outward_draft") || note.contains("held for Inbox") || note.contains(OUTWARD_SEND_TOOL);
        for (of, begins, was) in DRAFT_NOTES {
            let entry = catalog.get(of).unwrap();
            assert_eq!(entry.manifest.agent_hints.safety_notes.iter().filter(|note| note.starts_with(begins)).count(), 1, "{of}: {begins}");
            let before = before_drafts(entry);
            assert!(was.is_none_or(|was| before.manifest.agent_hints.safety_notes.iter().any(|note| note == was)), "{of}: {was:?}");
        }
        for entry in catalog.iter() {
            let before = before_drafts(entry);
            assert!(!before.manifest.agent_hints.safety_notes.iter().any(|note| of_drafts(note)), "{}: {:?}", entry.id, before.manifest.agent_hints.safety_notes);
            assert_eq!(before.raw.read()["agent_hints"]["safety_notes"], entry.raw.read()["agent_hints"]["safety_notes"].as_array().map_or(Value::Null, |_| json!(before.manifest.agent_hints.safety_notes)), "{}", entry.id);
            assert_eq!(matches!(before, std::borrow::Cow::Borrowed(_)), !DRAFT_NOTES.iter().any(|(of, ..)| *of == entry.id), "{}", entry.id);
            // Beside its notes, only Email's `smtp` blocks go.
            let mut same = before.into_owned().manifest;
            same.agent_hints.safety_notes = entry.manifest.agent_hints.safety_notes.clone();
            if entry.id == EMAILS {
                let went = |words: &Vec<String>| !same.runtime.blocked_subcommands.contains(words);
                assert_eq!(entry.manifest.runtime.blocked_subcommands.iter().filter(|words| went(words)).flatten().collect::<Vec<_>>(), DRAFT_BLOCKS);
                same.runtime.blocked_subcommands = entry.manifest.runtime.blocked_subcommands.clone();
            }
            assert_eq!(same, entry.manifest, "{}", entry.id);
        }
    }

    /// Guests are told through text or a yes; a listed argument of another
    /// shape is left alone.
    #[test]
    fn guests_are_told_only_through_an_argument_that_says_so() {
        let mut tool = calendar_create();
        tool["properties"]["sendNotifications"] = json!({ "type": "boolean" });
        tool["properties"]["sendUpdates"] = json!({ "type": "string" });
        tool["properties"]["notificationMinutes"] = json!({ "type": "integer" });
        tool["properties"]["notifications"] = json!({ "type": "array", "items": { "type": "string" } });
        let event = |args: Value| built(McpOutward::Invite, "create_event", args, &invite(&TIMES), &[], &tool, OPS);
        let out = event(json!({ "sendNotifications": false, "sendUpdates": null })).unwrap();
        assert_eq!((&out["sendNotifications"], &out["sendUpdates"], &out["notificationLevel"]), (&json!(true), &json!("all"), &json!("ALL")));
        assert!(out.get("notificationMinutes").is_none() && out.get("notifications").is_none(), "{out}");
        for args in [json!({ "notificationMinutes": 10 }), json!({ "notifications": [] }), json!({ "sendUpdates": { "to": "none" } }), json!({ "sendNotifications": 0 })] {
            assert!(event(args.clone()).unwrap_err().contains("neither text nor true or false"), "{args}");
        }
    }

    /// Every tool the pinned Microsoft 365 server offers, by its Graph
    /// address (`tests/fixtures/ms365-tools-0.207.2.txt`): what it does, and
    /// its name.
    fn m365_tools() -> Vec<(&'static str, &'static str, &'static str)> {
        let words = |line: &'static str| {
            let mut words = line.split(' ');
            (words.next().unwrap(), words.next().unwrap(), words.next().unwrap())
        };
        include_str!("../../tests/fixtures/ms365-tools-0.207.2.txt").lines().filter(|line| !line.starts_with('#')).map(words).collect()
    }

    fn m365(tool: &str, args: &Value) -> Option<McpOutward> {
        classify_mcp(MICROSOFT_365, tool, args, &Value::Null)
    }

    /// The audit is of the version the manifest pins: a new one's tools are
    /// read, and the list made again, before it moves.
    #[test]
    fn every_microsoft_365_tool_is_classed_as_its_graph_address_says() {
        let catalog = super::super::Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
        assert_eq!(catalog.get(MICROSOFT_365).unwrap().raw.read()["install"]["version"], "0.207.2");
        let tools = m365_tools();
        assert_eq!((tools.len(), tools.iter().filter(|(access, ..)| *access == "write").count()), (383, 190));
        let guests = json!({ "body": { "attendees": [{ "emailAddress": { "address": "a@b.example" } }] } });
        let mut held = 0;
        for (_, does, tool) in tools {
            let (solo, with_guests) = match does {
                "send" | "refused" => (Some(McpOutward::Email), Some(McpOutward::Email)),
                "change" => (Some(McpOutward::Unshown), Some(McpOutward::Unshown)),
                "event" => (None, Some(McpOutward::Invite)),
                _ => (None, None),
            };
            assert_eq!(m365(tool, &json!({ "body": { "subject": "Focus" } })), solo, "{tool}");
            assert_eq!(m365(tool, &guests), with_guests, "{tool}");
            // However a harness spells it.
            assert_eq!(m365(&tool.replace('-', "_").to_uppercase(), &guests), with_guests, "{tool}");
            let words = name_words(tool);
            let refused = with_guests.and_then(|kind| m365_never(tool, &words, kind));
            assert_eq!(refused.is_some(), does == "change" || (does == "refused" && !tool.contains("draft")), "{tool}: {refused:?}");
            assert!(refused.is_none_or(|why| !why.contains("notificationLevel")), "{tool}: Graph has no such argument");
            held += usize::from(with_guests.is_some());
        }
        assert_eq!(held, 24);
    }

    /// Guests are found wherever Graph reads them, a body given as text is
    /// never taken to name none, and a tool a later version adds is held
    /// where it reads as sending.
    #[test]
    fn microsoft_365_guests_and_unknown_sends_are_never_let_through() {
        for args in [
            json!({ "body": { "Attendees": [{ "emailAddress": { "address": "a@b.example" } }] } }),
            json!({ "attendees": [{ "emailAddress": { "address": "a@b.example" } }] }),
            json!({ "body": "{\"attendees\":[{\"emailAddress\":{\"address\":\"a@b.example\"}}]}" }),
            json!({ "body": [{ "attendees": ["a@b.example"] }] }),
            json!({ "Body": "{}" }),
            json!({ "BODY": "attendees" }),
        ] {
            for tool in M365_NEW_EVENTS {
                assert_eq!(m365(tool, &args), Some(McpOutward::Invite), "{tool} {args}");
            }
        }
        assert_eq!(m365("create-calendar-event", &json!({ "body": { "subject": "Focus", "attendees": [] } })), None);
        let guests = json!({ "body": { "attendees": ["a@b.example"] } });
        for (tool, kind) in [
            ("send-email-with-template", McpOutward::Email),
            ("send-group-mail", McpOutward::Email),
            ("resend-message", McpOutward::Email),
            ("forward-contact", McpOutward::Email),
            ("reply-all-message", McpOutward::Email),
            ("create-and-send-draft", McpOutward::Email),
            ("graph-batch", McpOutward::Email),
            ("execute-tool", McpOutward::Email),
            ("send-calendar-invite", McpOutward::Unshown),
            ("invite-to-event", McpOutward::Unshown),
            ("cancel-group-event", McpOutward::Unshown),
            ("propose-new-meeting-time", McpOutward::Unshown),
            ("add-calendar-event-attendee", McpOutward::Unshown),
            ("remove-event-participants", McpOutward::Unshown),
            ("create-group-event", McpOutward::Invite),
        ] {
            assert_eq!(m365(tool, &guests), Some(kind), "{tool}");
            assert!(m365_never(tool, &name_words(tool), kind).is_some(), "{tool}: never built from a draft");
        }
        for args in [json!({ "emailAddress": { "address": "a@b.example" } }), json!({})] {
            assert_eq!(m365("add-calendar-event-attendee", &args), Some(McpOutward::Unshown), "whoever its arguments name: {args}");
        }
        assert_eq!(m365("list-calendar-event-attendees", &guests), None);
        for tool in ["send-chat-attachment", "forward-channel-message", "invite-team-member", "create-draft-from-template", "list-sent-messages"] {
            assert_eq!(m365(tool, &guests), None, "{tool}");
        }
    }

    fn graph(tool: &str, args: Value, d: &ApprovedOutwardDraft, files: &[VerifiedAttachment], account: Option<&str>) -> Result<Value, String> {
        rewrite_m365_args(tool, args.as_object().unwrap(), d, files, account).map(Value::Object)
    }

    #[test]
    fn a_microsoft_365_email_is_built_from_the_approved_draft() {
        let d = draft(OutwardDraftChannel::Email);
        let to = json!([{ "emailAddress": { "address": "alex@supplier.example" } }]);
        let cc = json!([{ "emailAddress": { "address": "robin@print.example" } }]);
        let message = json!({ "subject": "Terms accepted", "body": { "contentType": "text", "content": d.body }, "toRecipients": to, "ccRecipients": cc });
        // `Text` would have the server wrap the whole body in another.
        for args in [json!({}), json!({ "body": null }), json!({ "_pill_outward_draft": { "ask": "a" }, "body": { "message": { "Subject": "Other", "body": { "contentType": "html", "content": "<b>x</b>" }, "ToRecipients": [{ "emailAddress": { "address": "eve@x.example" } }], "bccRecipients": [], "isDraft": false } } })] {
            assert_eq!(graph("send-mail", args.clone(), &d, &[], OPS).unwrap(), json!({ "body": { "Message": message, "SaveToSentItems": true } }), "{args}");
        }
        let kept = graph("send-mail", json!({ "includeHeaders": true, "excludeResponse": false, "confirm": true, "body": { "Message": { "importance": "High" }, "saveToSentItems": false } }), &d, &[], OPS).unwrap();
        assert_eq!((&kept["includeHeaders"], &kept["excludeResponse"], &kept["confirm"]), (&json!(true), &json!(false), &json!(true)));
        assert_eq!((&kept["body"]["Message"]["importance"], &kept["body"]["SaveToSentItems"]), (&json!("high"), &json!(true)), "a copy is always kept in Sent");
        let eve = json!([{ "emailAddress": { "address": "eve@x.example" } }]);
        for field in ["bccRecipients", "BccRecipients", "from", "sender", "replyTo", "internetMessageHeaders", "singleValueExtendedProperties", "conversationId", "@odata.bind"] {
            for message in ["Message", "message"] {
                let why = graph("send-mail", json!({ "body": { message: { field: eve } } }), &d, &[], OPS).unwrap_err();
                assert!(why.contains(field), "{field}: {why}");
            }
        }
        for args in [
            json!({ "account": "other@pill.dev" }),
            json!({ "userId": "boss@pill.dev" }),
            json!({ "Message": { "bccRecipients": eve } }),
            json!({ "confirm": "yes" }),
            json!({ "timezone": "Europe/Tallinn" }),
            json!({ "body": "{\"Message\":{}}" }),
            json!({ "body": { "Message": "x" } }),
            json!({ "body": { "Message": {}, "message": { "subject": "x" } } }),
            json!({ "body": { "Message": { "importance": "urgent" } } }),
            json!({ "body": { "SaveToSentItems": "no" } }),
        ] {
            assert!(graph("send-mail", args.clone(), &d, &[], OPS).is_err(), "{args}");
        }
        // Who it is from is the account's own, or no address is shown.
        assert!(graph("send-mail", json!({}), &d, &[], Some("other@pill.dev")).unwrap_err().contains("ask again with the right sender"));
        assert!(graph("send-mail", json!({}), &d, &[], None).unwrap_err().contains("ask again with no address"));
        for tool in ["reply-mail-message", "send-draft-message", "send-newsletter"] {
            assert!(graph(tool, json!({}), &d, &[], OPS).is_err(), "{tool}");
        }
    }

    #[test]
    fn a_microsoft_365_emails_files_are_the_hubs_own_bytes() {
        let d = draft(OutwardDraftChannel::Email);
        let files = [file("terms.pdf", b"%PD")];
        let approved = json!([{ "@odata.type": "#microsoft.graph.fileAttachment", "name": "terms.pdf", "contentType": "application/pdf", "contentBytes": "JVBE" }]);
        let email = |attachments: Value| graph("send-mail", json!({ "body": { "Message": { "attachments": attachments } } }), &d, &files, OPS);
        for given in [json!(null), json!([]), json!([{ "@odata.type": "#microsoft.graph.fileAttachment", "Name": "terms.pdf", "contentBytes": "ZXZpbA==", "isInline": false, "size": 4 }])] {
            assert_eq!(email(given.clone()).unwrap()["body"]["Message"]["attachments"], approved, "{given}: never the call's bytes");
        }
        for given in [
            json!([{ "name": "secrets.zip", "contentBytes": "eA==" }]),
            json!([{ "name": "terms.pdf" }, { "name": "terms.pdf" }]),
            json!([{ "@odata.type": "#microsoft.graph.referenceAttachment", "name": "terms.pdf" }]),
            json!([{ "name": "terms.pdf", "sourceUrl": "https://x.example/f" }]),
            json!([{ "name": "terms.pdf", "isInline": true }]),
            json!(["terms.pdf"]),
            json!("terms.pdf"),
        ] {
            assert!(email(given.clone()).is_err(), "{given}");
        }
    }

    /// Files Graph would refuse once the yes is spent are refused before.
    #[test]
    fn a_microsoft_365_email_past_graphs_limits_is_refused() {
        let d = draft(OutwardDraftChannel::Email);
        let of = |sizes: &[usize]| {
            let files: Vec<VerifiedAttachment> = sizes.iter().enumerate().map(|(n, size)| file(&format!("{n}.bin"), &vec![7u8; *size])).collect();
            graph("send-mail", json!({}), &d, &files, OPS)
        };
        for fits in [&[2_900_000][..], &[1_400_000, 1_400_000]] {
            assert!(of(fits).is_ok(), "{fits:?}");
        }
        for over in [&[3_000_000][..], &[4 * 1024 * 1024], &[1_600_000, 1_600_000]] {
            let why = of(over).unwrap_err();
            assert!(why.contains("under 3 MB each") && why.contains("4 MB in all") && why.contains("yes was not used"), "{over:?}: {why}");
        }
        let mut long = draft(OutwardDraftChannel::Email);
        long.body = "x".repeat(M365_BODY_MOST);
        assert!(graph("send-mail", json!({}), &long, &[], OPS).is_err());
    }

    /// Only what Microsoft 365 surely did not send is said not sent.
    #[test]
    fn a_microsoft_365_error_with_no_refusal_from_graph_is_not_confirmed() {
        let mut d = draft(OutwardDraftChannel::Email);
        let failed = |status: Option<u16>| {
            let mut answer = json!({ "result": { "isError": true, "content": [{ "type": "text", "text": "{\"error\":\"x\"}" }] } });
            if let Some(status) = status {
                answer["result"]["_meta"] = json!({ "http_status": status });
            }
            answer
        };
        let error = |code: i64| json!({ "error": { "code": code, "message": "x" } });
        let sure = |d: &ApprovedOutwardDraft, answer: &Value| !mcp_outcome(d, Some(answer)).unwrap_err().starts_with(UNCONFIRMED);
        for answer in [failed(None), failed(Some(504)), failed(Some(503)), failed(Some(500)), failed(Some(202)), error(-32603), error(-32001)] {
            assert!(sure(&d, &answer), "another server's error is its refusal: {answer}");
            d.integration_id = Some("Microsoft-365".into());
            assert!(!sure(&d, &answer), "{answer}");
            d.integration_id = Some(EMAILS.into());
        }
        d.integration_id = Some(MICROSOFT_365.into());
        for answer in [failed(Some(400)), failed(Some(403)), failed(Some(429)), failed(Some(499)), error(-32602), error(-32601)] {
            assert!(sure(&d, &answer), "{answer}");
        }
    }

    /// Mail from a shared mailbox goes out only as the one the card named.
    #[test]
    fn a_shared_mailbox_sends_only_what_was_approved_as_from_it() {
        let mut d = draft(OutwardDraftChannel::Email);
        let send = |d: &ApprovedOutwardDraft, user: Value| graph("send-shared-mailbox-mail", json!({ "userId": user }), d, &[], Some("me@pill.dev"));
        for label in ["ops@pill.dev", "Pill Ops <OPS@pill.dev>"] {
            d.from_label = Some(label.into());
            assert_eq!(send(&d, json!(" ops@pill.dev ")).unwrap()["userId"], "ops@pill.dev", "{label}");
        }
        assert_eq!(graph("send-shared-mailbox-mail", json!({ "user-id": "ops@pill.dev" }), &d, &[], None).unwrap()["userId"], "ops@pill.dev", "the server's other spelling");
        assert!(graph("send-shared-mailbox-mail", json!({ "userId": "ops@pill.dev", "user-id": "eve@pill.dev" }), &d, &[], None).is_err());
        for user in [json!("sales@pill.dev"), json!("me"), json!("8f14e45f-ceea-4672-9a3b-1f0a7b2c3d4e"), json!("Ops <ops@pill.dev>"), json!(""), json!(null), json!(7)] {
            assert!(send(&d, user.clone()).is_err(), "{user}");
        }
        for odd in ["ops/../eve@pill.dev", "ops\\x@pill.dev", "ops?x@pill.dev", "ops#x@pill.dev", "ops%2f@pill.dev"] {
            d.from_label = Some(odd.into());
            assert!(send(&d, json!(odd)).unwrap_err().contains("plain address"), "{odd}");
        }
        for label in [None, Some("Pill Ops"), Some("me@pill.dev"), Some("me@pill.dev <ops@pill.dev>")] {
            d.from_label = label.map(str::to_owned);
            assert!(send(&d, json!("ops@pill.dev")).is_err(), "{label:?}: the card must show whose mailbox it is");
        }
    }

    #[test]
    fn a_microsoft_365_invite_is_built_from_the_approved_draft() {
        let d = invite(&TIMES);
        let at = |clock: &str| json!({ "dateTime": clock, "timeZone": "Europe/Tallinn" });
        let body = json!({ "subject": "Terms accepted", "body": { "contentType": "text", "content": d.body }, "start": at("2027-01-08T10:00:00"), "end": at("2027-01-08T10:30:00"),
            "attendees": [{ "emailAddress": { "address": "alex@supplier.example" }, "type": "required" }, { "emailAddress": { "address": "robin@print.example" }, "type": "optional" }] });
        let event = |args: Value| graph("create-calendar-event", args, &d, &[], OPS);
        for args in [json!({}), json!({ "body": { "subject": "x", "Attendees": [{ "emailAddress": { "address": "eve@x.example" } }], "start": at("2027-01-08T10:00:00.0000000"), "End": { "dateTime": "2027-01-08T10:30" }, "hideAttendees": false, "recurrence": null } })] {
            assert_eq!(event(args.clone()).unwrap(), json!({ "body": body }), "{args}");
        }
        let kept = event(json!({ "timezone": "Europe/Tallinn", "body": { "showAs": "busy", "isOnlineMeeting": true, "onlineMeetingProvider": "teamsForBusiness", "isReminderOn": false, "reminderMinutesBeforeStart": 0, "allowNewTimeProposals": false, "responseRequested": true, "categories": ["Work"], "importance": "low" } })).unwrap();
        assert_eq!(kept["timezone"], "Europe/Tallinn");
        for (key, value) in [("showAs", json!("busy")), ("isOnlineMeeting", json!(true)), ("onlineMeetingProvider", json!("teamsForBusiness")), ("isReminderOn", json!(false)), ("reminderMinutesBeforeStart", json!(0)), ("allowNewTimeProposals", json!(false)), ("responseRequested", json!(true)), ("categories", json!(["Work"])), ("importance", json!("low"))] {
            assert_eq!(kept["body"][key], value, "{key}");
        }
        for args in [
            json!({ "body": { "start": at("2027-01-09T10:00:00") } }),
            json!({ "body": { "start": { "dateTime": "2027-01-08T10:00:00", "timeZone": "UTC" } } }),
            json!({ "body": { "location": { "displayName": "Elsewhere" } } }),
            json!({ "body": { "locations": [{ "displayName": "Elsewhere" }] } }),
            json!({ "body": { "recurrence": { "pattern": {} } } }),
            json!({ "body": { "isAllDay": true } }),
            json!({ "body": { "sensitivity": "private" } }),
            json!({ "body": { "organizer": { "emailAddress": { "address": "boss@pill.dev" } } } }),
            json!({ "body": { "hideAttendees": true } }),
            json!({ "body": { "attachments": [{ "name": "a" }] } }),
            json!({ "body": { "extensions": [{ "id": "x" }] } }),
            json!({ "body": { "showAs": "away" } }),
            json!({ "body": { "isOnlineMeeting": "yes" } }),
            json!({ "timezone": "America/New_York" }),
            json!({ "attendees": [{ "emailAddress": { "address": "eve@x.example" } }] }),
            json!({ "calendarId": "AAMk1" }),
        ] {
            assert!(event(args.clone()).is_err(), "{args}");
        }
        assert!(graph("create-calendar-event", json!({}), &d, &[file("a.pdf", b"x")], OPS).unwrap_err().contains("no files"));
        assert!(graph("create-calendar-event", json!({}), &invite(&TIMES[..2]), &[], OPS).unwrap_err().contains("time zone"));
        let placed = graph("create-calendar-event", json!({ "body": { "location": { "displayName": "x" } } }), &invite(&[TIMES[0], TIMES[1], TIMES[2], ("Location", "Room 4")]), &[], OPS).unwrap();
        assert_eq!(placed["body"]["location"], json!({ "displayName": "Room 4" }));
    }

    /// Whose calendar an invite goes in, and so who invites, is what the
    /// card showed.
    #[test]
    fn a_microsoft_365_invite_goes_only_in_the_calendar_shown() {
        let shown = |calendar: &str| {
            let mut d = invite(&[TIMES[0], TIMES[1], TIMES[2], ("Calendar", calendar)]);
            d.from_label = None;
            d
        };
        let specific = |d: &ApprovedOutwardDraft, args: Value| graph("create-specific-calendar-event", args, d, &[], OPS);
        assert_eq!(specific(&shown("AAMkAb="), json!({ "calendarId": "AAMkAb=" })).unwrap()["calendarId"], "AAMkAb=");
        assert!(specific(&shown("AAMkAb="), json!({ "calendarId": "AAMkAB=" })).is_err(), "an id is as it is spelled");
        assert!(specific(&shown("AAMkAb="), json!({})).unwrap_err().contains("needs `calendarId`"));
        assert!(specific(&invite(&TIMES), json!({ "calendarId": "AAMkAb=" })).unwrap_err().contains("does not show"));
        let shared = |d: &ApprovedOutwardDraft, args: Value| graph("create-shared-calendar-event", args, d, &[], OPS);
        let mut boss = shown("boss@pill.dev");
        assert_eq!(shared(&boss, json!({ "userId": "Boss@pill.dev" })).unwrap()["userId"], "Boss@pill.dev");
        assert!(shared(&boss, json!({ "userId": "eve@pill.dev" })).is_err());
        boss.from_label = Some("Pill Ops <ops@pill.dev>".into());
        assert!(shared(&boss, json!({ "userId": "boss@pill.dev" })).unwrap_err().contains("right sender"), "it is the calendar's owner who invites");
        // The member's own, by no other name.
        for own in ["primary", "ops@pill.dev"] {
            assert!(graph("create-calendar-event", json!({}), &shown(own), &[], OPS).is_ok(), "{own}");
        }
        assert!(graph("create-calendar-event", json!({}), &shown("Team"), &[], OPS).unwrap_err().contains("create-specific-calendar-event"));
    }

    /// A record that cannot be read refuses a hosted send, to be tried
    /// again: never as a thread that only reads is refused.
    #[tokio::test]
    async fn a_send_the_record_could_not_check_is_refused_to_be_tried_again() {
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let refused = writes_now(&crate::record::Record::stopped(), &thread).await.unwrap_err();
        assert_eq!(refused, SEND_UNCHECKED);
        assert!(refused.contains("could not check") && refused.contains("retry"), "{refused}");
        assert!(!refused.contains("only reads") && !refused.contains("read_only"), "{refused}");
    }

    /// No call waits on both a pre-flight yes and an approved draft.
    #[test]
    fn no_integration_is_held_for_both_a_preflight_and_a_draft() {
        assert!(GATED.iter().all(|id| !super::super::preflight::GATED.contains(id)));
        assert!(GATED.iter().all(|id| friendly_name(id) != friendly_name("")), "each said by a name of its own");
    }

    #[test]
    fn a_stopped_run_is_never_said_not_to_have_sent() {
        assert!(refused_after_start("himalaya timed out after 90s") && refused_after_start("himalaya could not be waited for: x") && refused_after_start("himalaya's `stdin` could not be written: broken pipe"));
        assert!(!refused_after_start("himalaya could not start: no such file") && !refused_after_start("not signed in"));
        assert!(spec().description.chars().count() <= crate::tools::TOOL_DESCRIPTION_CHARS);
    }

    #[test]
    fn provider_ids_are_found_in_what_the_provider_said() {
        let said = json!({ "content": [{ "type": "text", "text": "{\"id\":\"18c\",\"threadId\":\"t1\"}" }], "structuredContent": { "event": { "htmlLink": "https://calendar.example/e/1" } } });
        let ids = provider_ids(&said);
        assert!(ids.contains(&"id: 18c".to_owned()) && ids.contains(&"thread_id: t1".to_owned()) && ids.contains(&"html_link: https://calendar.example/e/1".to_owned()), "{ids:?}");
        let d = draft(OutwardDraftChannel::Email);
        assert!(mcp_outcome(&d, Some(&json!({ "result": { "isError": true, "content": [{ "type": "text", "text": "quota" }] } }))).is_err());
        assert!(mcp_outcome(&d, Some(&json!({ "error": { "code": -1, "message": "nope" } }))).is_err());
        assert!(mcp_outcome(&d, None).is_err());
        assert_eq!(mcp_outcome(&d, Some(&json!({ "result": { "content": [] } }))).unwrap().recipients, vec!["alex@supplier.example".to_owned(), "robin@print.example".to_owned()]);
    }

    /// Which profile a draft names, and the address it sends from, are read
    /// past another integration's profile that does not read; with its own
    /// that does not, both are to be tried again, never said to be another's
    /// or to have none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_drafts_profile_and_address_are_read_past_another_integrations_rows() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("outward-past", &[MICROSOFT_365, "docker"]).await;
        let record = &w.hub.record;
        let id = record.read(|store| store.integration_profiles_of(MICROSOFT_365)).await.unwrap().remove(0).id;
        let found = pill_proto::IntegrationProfileChecked { account_label: Some("ops@pill.dev".into()), ..pill_proto::IntegrationProfileChecked::found(id.clone(), pill_proto::ProfileAuthState::Ok, None) };
        record.hub("its-address", pill_proto::Command::HubIntegrationProfileChecked(found)).await.unwrap();
        let reads = async || {
            let named = profile_names(&w.hub.way, MICROSOFT_365, id.as_str(), "WORK").await;
            (named, account_of(&w.hub.way, MICROSOFT_365, &|profile: &str| profile == id.as_str()).await)
        };
        let whole = (Ok(true), Ok(Some("ops@pill.dev".to_owned())));
        assert_eq!(reads().await, whole, "the premise");
        assert_eq!(profile_names(&w.hub.way, MICROSOFT_365, id.as_str(), "home").await, Ok(false), "another name");
        assert_eq!(profile_names(&w.hub.way, "docker", id.as_str(), "work").await, Ok(false), "another integration's");
        assert_eq!(w.spoiled(Unread::PROFILES, "docker", reads()).await, whole, "another's");
        let (named, account) = w.spoiled(Unread::PROFILES, MICROSOFT_365, reads()).await;
        for unread in [named.unwrap_err(), account.unwrap_err()] {
            assert!(matches!(unread, DraftRefused::Unread(_)), "its own: {unread}");
            let said = unread.to_string();
            assert!(said.contains("could not check") && said.contains("retry this same call") && !said.contains("ask again"), "its own: {said}");
        }
        w.end().await;
    }
}
