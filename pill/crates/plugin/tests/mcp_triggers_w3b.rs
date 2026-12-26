//! The `mcp_poll` triggers of the projects, docs, files, meetings, mail and
//! content servers: each calls the tool its AUDIT.md proves, with the
//! arguments proven there, and reads the answer as it is said to come. The
//! rest of them say in their AUDIT.md why they have none yet.
//!
//! Run with `cargo test -p pill-plugin --test mcp_triggers_w3b`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pill_plugin::integration::{IntegrationManifest, TriggerKind, TriggerOrder};
use pill_proto::integrations_exec::fill_tool_args;
use pill_proto::{dedupe_id, json_path, CapabilityTier};
use serde_json::{json, Value};

/// Declares triggers, and has none yet: the 32 of this pack.
const SHIPPED: [&str; 9] = ["airtable", "calendly", "canva", "clickup", "microsoft-365", "monday-com", "nextcloud-files", "notion", "trello"];
const HELD: [&str; 23] = [
    "asana", "box", "buffer", "cal-com", "canny", "dovetail", "dropbox", "fastmail", "fathom", "fireflies", "frame-io", "granola", "miro", "productboard", "readwise", "riverside", "transistor", "typefully", "webflow",
    "zoho-mail", "zoho-projects", "zoho-workdrive", "zoom",
];

const USER: &str = "https://api.calendly.com/users/AAAAAAAAAAAAAAAA";
/// The one that asks its tool for what came since.
const MAIL: (&str, &str) = ("microsoft-365", "mail.received");
const LIST: &str = "ari:cloud:trello::list/workspace/0123456789abcdef01234567/89abcdef0123456789abcdef";
const PAGE: &str = "https://www.notion.so/example/Launch-plan-0123456789abcdef0123456789abcdef";

fn folder(slug: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(slug)
}

fn raw(slug: &str) -> Value {
    let path = folder(slug).join("pill-plugin.json");
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))).unwrap()
}

fn shipped(slug: &str) -> IntegrationManifest {
    let manifest = IntegrationManifest::from_value(raw(slug)).unwrap_or_else(|why| panic!("{slug}: {why}"));
    assert_eq!(manifest.check(None, true), Ok(()), "{slug}");
    manifest
}

/// What an AUDIT.md says under `## Triggers`.
fn audited(slug: &str) -> String {
    let audit = std::fs::read_to_string(folder(slug).join("AUDIT.md")).unwrap();
    let (_, section) = audit.split_once("\n## Triggers\n").unwrap_or_else(|| panic!("{slug}: its AUDIT.md says so under Triggers"));
    section.split("\n## ").next().unwrap().trim().to_owned()
}

fn params(of: &[(&str, &str)]) -> BTreeMap<String, String> {
    of.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

fn filter(field: &str) -> pill_proto::TriggerMatchFilter {
    serde_json::from_value(json!({ "clauses": [{ "field": field, "op": "eq", "value": "x" }] })).unwrap()
}

/// One trigger: whose, its id, the seconds between polls, the parameters
/// set, the tool, its arguments filled, and an answer of the shape its
/// AUDIT.md gives (made up).
struct Poll {
    slug: &'static str,
    id: &'static str,
    every: u64,
    given: &'static [(&'static str, &'static str)],
    tool: &'static str,
    args: Value,
    answer: Value,
}

fn polls() -> Vec<Poll> {
    vec![
        Poll {
            slug: "airtable",
            id: "records.new",
            every: 300,
            given: &[("base", "appEXAMPLEbase001"), ("table", "tblEXAMPLEtable01"), ("created_field", "fldEXAMPLEfield01")],
            tool: "list_records_for_table",
            args: json!({ "baseId": "appEXAMPLEbase001", "tableId": "tblEXAMPLEtable01", "sort": [{ "fieldId": "fldEXAMPLEfield01", "direction": "desc" }], "pageSize": 50 }),
            answer: json!({ "records": [{ "id": "recEXAMPLErecord1" }], "nextCursor": null }),
        },
        Poll {
            slug: "calendly",
            id: "meetings.changed",
            every: 300,
            given: &[("user", USER)],
            tool: "meetings-list_events",
            args: json!({ "user": USER, "sort": "start_time:desc", "count": "100" }),
            answer: json!({
                "collection": [{
                    "uri": "https://api.calendly.com/scheduled_events/AAAAAAAAAAAAAAAA", "name": "15 Minute Meeting", "status": "active", "start_time": "2027-01-04T14:15:00.000000Z",
                    "event_type": "https://api.calendly.com/event_types/AAAAAAAAAAAAAAAA", "invitees_counter": { "total": 1, "active": 1, "limit": 1 }
                }],
                "pagination": { "count": 1 }
            }),
        },
        Poll {
            slug: "canva",
            id: "comments.new",
            every: 300,
            given: &[("design", "DAF_EXAMPLE")],
            tool: "list-comments",
            args: json!({ "design_id": "DAF_EXAMPLE", "limit": 100 }),
            answer: json!({
                "items": [{
                    "id": "COMMENT_EXAMPLE", "design_id": "DAF_EXAMPLE",
                    "thread_type": { "type": "comment", "content": { "plaintext": "Can we make the headline bigger?" }, "mentions": {}, "assignee": { "id": "USER_EXAMPLE_2", "display_name": "Example Assignee" } },
                    "author": { "id": "USER_EXAMPLE_1", "display_name": "Example User" }, "created_at": 1758000000, "updated_at": 1758000000
                }],
                "continuation": "EXAMPLE_TOKEN"
            }),
        },
        Poll {
            slug: "canva",
            id: "designs.updated",
            every: 600,
            given: &[("folder", "root")],
            tool: "list-folder-items",
            args: json!({ "folder_id": "root", "item_types": ["design"], "sort_by": "modified_descending" }),
            answer: json!({ "items": [{ "type": "design", "design": { "id": "DAF_EXAMPLE", "title": "Q3 launch deck", "created_at": 1758000000, "updated_at": 1758000000, "page_count": 12 } }] }),
        },
        Poll {
            slug: "clickup",
            id: "task.comment_added",
            every: 1800,
            given: &[("task", "DEV-1234")],
            tool: "clickup_get_task_comments",
            args: json!({ "task_id": "DEV-1234" }),
            answer: json!({ "comments": [{ "id": "90110200", "date": "1798000000000", "reply_count": 0 }], "count": 1 }),
        },
        Poll {
            slug: "microsoft-365",
            id: "mail.received",
            every: 60,
            given: &[("folder", "inbox")],
            tool: "list-mail-folder-messages",
            args: json!({
                "mailFolderId": "inbox", "top": 50, "orderby": "receivedDateTime desc",
                "select": "id,conversationId,receivedDateTime,subject,from,toRecipients,ccRecipients,importance,isRead,hasAttachments,bodyPreview,webLink"
            }),
            answer: json!({ "value": [{
                "id": "AAMkAGI2=", "conversationId": "AAQkAGI2=", "receivedDateTime": "2026-12-26T09:00:00Z", "subject": "Invoice", "bodyPreview": "Attached.", "importance": "normal", "isRead": false, "hasAttachments": true,
                "from": { "emailAddress": { "name": "Alex Example", "address": "alex@example.com" } }
            }] }),
        },
        Poll {
            slug: "monday-com",
            id: "items.updated",
            every: 300,
            given: &[("board", "1234567890")],
            tool: "get_board_items_page",
            args: json!({ "boardId": 1_234_567_890, "limit": 100, "orderBy": [{ "columnId": "__last_updated__", "direction": "desc" }] }),
            answer: json!({
                "board": { "id": "1234567890", "name": "Roadmap" },
                "items": [{ "id": "11", "name": "Launch", "created_at": "2026-12-01T00:00:00Z", "updated_at": "2026-12-26T00:00:00Z", "group": { "id": "topics", "title": "Now" } }],
                "pagination": { "has_more": false, "nextCursor": null, "count": 1 }
            }),
        },
        Poll {
            slug: "monday-com",
            id: "updates.new",
            every: 300,
            given: &[("board", "1234567890")],
            tool: "get_updates",
            args: json!({ "objectId": "1234567890", "objectType": "Board", "includeItemUpdates": true, "limit": 100 }),
            answer: json!({
                "message": "Updates retrieved", "board_id": "1234567890",
                "updates": [{ "id": "21", "text_body": "Shipped", "created_at": "2026-12-26T00:00:00Z", "creator": { "id": "7", "name": "Alex Example" }, "item_id": "11" }]
            }),
        },
        Poll {
            slug: "nextcloud-files",
            id: "files.changed",
            every: 120,
            given: &[("folder", "Documents/Invoices")],
            tool: "nc_webdav_list_directory",
            args: json!({ "path": "Documents/Invoices" }),
            answer: json!({
                "success": true, "path": "Documents/Invoices", "total_count": 1,
                "files": [{ "name": "a.pdf", "path": "Documents/Invoices/a.pdf", "is_directory": false, "size": 9, "content_type": "application/pdf", "etag": "6f1e", "file_id": 42 }]
            }),
        },
        Poll {
            slug: "nextcloud-files",
            id: "file.comment_added",
            every: 60,
            given: &[("file", "Documents/report.pdf")],
            tool: "nc_webdav_list_comments",
            args: json!({ "path": "Documents/report.pdf", "limit": 50 }),
            answer: json!({ "success": true, "results": [{ "id": 5, "message": "Please review", "actor_id": "alex", "actor_type": "users", "actor_display_name": "Alex Example", "verb": "comment", "is_unread": true }], "count": 1 }),
        },
        Poll {
            slug: "notion",
            id: "page.changed",
            every: 120,
            given: &[("page", PAGE)],
            tool: "notion-fetch",
            args: json!({ "id": PAGE }),
            answer: json!({ "title": "Launch plan", "url": PAGE, "text": "...", "page_last_edited_at": "2026-12-26T00:00:00.000Z" }),
        },
        Poll {
            slug: "trello",
            id: "list.cards_changed",
            every: 120,
            given: &[("list", LIST)],
            tool: "trelloReadCard",
            args: json!({ "action": "list_by_list", "listId": LIST, "limit": 50 }),
            answer: json!({ "cards": [{ "id": "ari:cloud:trello::card/workspace/0123456789abcdef01234567/0123456789abcdef89abcdef" }], "pageInfo": { "hasNextPage": false, "endCursor": null } }),
        },
    ]
}

/// The pack, whole: these nine and no other trigger of theirs, each an
/// outbound poll of a tool.
#[test]
fn nine_poll_a_tool_and_listen_to_nothing() {
    let mut declared = BTreeSet::new();
    for slug in SHIPPED {
        let manifest = shipped(slug);
        assert_eq!(raw(slug)["triggers_policy"], "enabled", "{slug}");
        assert!(manifest.permissions.public_webhook.is_none(), "{slug}: no webhook");
        for trigger in &manifest.triggers {
            assert_eq!(trigger.kind, TriggerKind::McpPoll, "{slug} {}", trigger.id);
            assert!(trigger.event_schema.is_some() && trigger.description.as_ref().is_some_and(|text| !text.is_empty()), "{slug} {}: says what it hands on", trigger.id);
            declared.insert((slug.to_owned(), trigger.id.clone()));
        }
    }
    let tabled: BTreeSet<_> = polls().iter().map(|poll| (poll.slug.to_owned(), poll.id.to_owned())).collect();
    assert_eq!(declared, tabled);
}

/// Each calls the audited tool with the audited arguments and nothing more,
/// a parameter in its own type.
#[test]
fn each_calls_the_tool_its_audit_names_with_the_arguments_proven_there() {
    for Poll { slug, id, every, given, tool, args, .. } in polls() {
        let manifest = shipped(slug);
        let trigger = manifest.subscription_trigger(id).unwrap_or_else(|why| panic!("{slug}: {why}"));
        assert_eq!(trigger.poll_interval_secs, Some(every), "{slug} {id}");
        let filled = |given: &BTreeMap<String, String>| {
            let call = manifest.trigger_tool(trigger, given, None, CapabilityTier::Standard)?.expect("a tool's");
            // Mail alone goes on from where it stopped; before the first
            // poll there is nowhere, and what reads it is left out.
            assert_eq!((call.server_id.as_deref(), call.reads_cursor()), (None, (slug, id) == MAIL), "{slug} {id}");
            fill_tool_args(&call.tool_args, "", given, &trigger.params).map(|args| (call.tool_name, Value::Object(args)))
        };
        assert_eq!(filled(&params(given)).unwrap_or_else(|why| panic!("{slug} {id}: {why}")), (tool.to_owned(), args), "{slug} {id}");
        let section = audited(slug);
        assert!(section.contains(&format!("| `{id}` | `{tool}` `{{")) && section.contains(&format!("| {every} s |")), "{slug} {id}: its AUDIT.md says the same");

        // One it needs is asked for; one it may take goes with its argument.
        for (name, spec) in &trigger.params {
            let without: BTreeMap<_, _> = params(given).into_iter().filter(|(set, _)| set != name).collect();
            match filled(&without) {
                Err(refused) => assert!(spec.required && refused.contains(&format!("needs the parameter `{name}`")), "{slug} {id}: {refused}"),
                Ok((_, left)) => assert!(!spec.required && left == json!({}), "{slug} {id}: {left}"),
            }
        }
    }
}

/// The paths each reads are there in an answer of the shape its AUDIT.md
/// gives: a wrong one would fail every poll, or watch a field never there.
#[test]
fn each_reads_an_answer_of_the_shape_its_audit_gives() {
    for Poll { slug, id, given, answer, .. } in polls() {
        let manifest = shipped(slug);
        let trigger = manifest.subscription_trigger(id).unwrap();
        let at = trigger.items_path.as_deref().map_or(&answer, |path| json_path(&answer, path).unwrap_or_else(|| panic!("{slug} {id}: no `{path}`")));
        let item = match at {
            Value::Array(items) => {
                let key = trigger.dedupe_key.as_deref().unwrap_or_else(|| panic!("{slug} {id}: its items are told apart"));
                assert!(dedupe_id(&items[0], key).is_some(), "{slug} {id}: no `{key}`");
                &items[0]
            }
            one => {
                assert!(one.is_object() && trigger.dedupe_key.is_none() && !trigger.diff_fields.is_empty(), "{slug} {id}: one thing, followed");
                one
            }
        };
        // Notion does not say which of two places the time is in: one is.
        let watched = trigger.diff_fields.iter().filter(|field| json_path(item, field).is_some()).count();
        assert_eq!(watched, if slug == "notion" { 1 } else { trigger.diff_fields.len() }, "{slug} {id}: watches {:?}", trigger.diff_fields);
        // A tool's page of what is new comes newest first, but for
        // Canva's comments, whose order is not said; a state has none.
        let unsaid = (slug, id) == ("canva", "comments.new");
        let newest = if trigger.diff_fields.is_empty() && !unsaid { TriggerOrder::NewestFirst } else { TriggerOrder::OldestFirst };
        assert_eq!(trigger.order, newest, "{slug} {id}");
        for field in &trigger.filter_fields {
            assert!(manifest.trigger_tool(trigger, &params(given), Some(&filter(field)), CapabilityTier::Standard).is_ok(), "{slug} {id}: `{field}`");
            let there = match (trigger.diff_fields.is_empty(), field.split_once('.')) {
                (true, _) => json_path(item, field).is_some(),
                (false, Some(("current" | "previous", watched))) => trigger.diff_fields.iter().any(|diff| diff == watched),
                (false, Some(("snapshot", path))) => json_path(item, path).is_some(),
                (false, _) => ["change", "changed_fields"].contains(&field.as_str()),
            };
            assert!(there, "{slug} {id}: a filter on `{field}` would pass nothing on");
        }
        assert!(manifest.trigger_tool(trigger, &params(given), Some(&filter("nothing.of.its")), CapabilityTier::Standard).is_err(), "{slug} {id}");
    }
}

/// A value is one name of one thing: never another address, a path out, or
/// a second argument.
#[test]
fn a_parameter_names_one_thing_and_no_other_place() {
    let elsewhere: [(&str, &str, &str, &[&str]); 14] = [
        ("airtable", "records.new", "base", &["tblEXAMPLEtable01", "appEXAMPLE", "Orders"]),
        ("airtable", "records.new", "table", &["appEXAMPLEbase001", "tblEXAMPLE", "Orders"]),
        ("airtable", "records.new", "created_field", &["Created", "recEXAMPLErecord1"]),
        ("calendly", "meetings.changed", "user", &["me", "https://api.calendly.com/organizations/AAAA", "https://api.calendly.com.example.com/users/AAAA", "https://api.calendly.com/users/AAAA?x=1"]),
        ("canva", "comments.new", "design", &["https://www.canva.com/d/EXAMPLE", "D A"]),
        ("canva", "designs.updated", "folder", &["https://www.canva.com/folder/EXAMPLE", "a/b", "F A"]),
        ("clickup", "task.comment_added", "task", &["https://app.clickup.com/t/1", "a/b"]),
        ("microsoft-365", "mail.received", "folder", &["inbox/messages", "../me", "in box"]),
        ("monday-com", "items.updated", "board", &["Roadmap", "1.5"]),
        ("monday-com", "updates.new", "board", &["Roadmap", "1.5", "1 2"]),
        ("nextcloud-files", "files.changed", "folder", &["/Documents", "../other", "Documents/../../other"]),
        ("nextcloud-files", "file.comment_added", "file", &["/Documents/report.pdf", "../report.pdf", "Documents/../../report.pdf"]),
        ("notion", "page.changed", "page", &["Launch plan", "https://example.com/0123456789abcdef0123456789abcdef", "notion://docs/view-dsl-spec", "self", "memory"]),
        ("trello", "list.cards_changed", "list", &["0123456789abcdef01234567", "https://trello.com/b/AbCd1234/board", "ari:cloud:trello::card/workspace/0123456789abcdef01234567/89abcdef0123456789abcdef"]),
    ];
    let polls = polls();
    for (slug, id, name, values) in elsewhere {
        let poll = polls.iter().find(|poll| (poll.slug, poll.id) == (slug, id)).unwrap();
        let manifest = shipped(slug);
        let trigger = manifest.subscription_trigger(id).unwrap();
        for value in values.iter().chain(&["", "a\nb", "\"}"]) {
            let mut given = params(poll.given);
            given.insert(name.to_owned(), (*value).to_owned());
            assert!(manifest.trigger_tool(trigger, &given, None, CapabilityTier::Standard).is_err() || (slug, *value) == ("nextcloud-files", "\"}"), "{slug} {id}: {name} {value:?}");
        }
    }
}

/// Mail is asked for from the newest one seen: read as the newest 50 alone,
/// archiving one would pass an older one on as new.
#[test]
fn mail_is_asked_for_from_the_newest_one_seen() {
    let manifest = shipped(MAIL.0);
    let [trigger] = manifest.triggers.as_slice() else { panic!("one trigger") };
    assert_eq!((trigger.id.as_str(), trigger.cursor_field.as_deref(), trigger.dedupe_key.as_deref()), (MAIL.1, Some("receivedDateTime"), Some("id")));
    let given = params(&[("folder", "inbox")]);
    let call = manifest.trigger_tool(trigger, &given, None, CapabilityTier::ReadOnly).unwrap().unwrap();
    let asked = |cursor: &str| fill_tool_args(&call.tool_args, cursor, &given, &trigger.params).unwrap();
    assert!(!asked("").contains_key("filter"), "nowhere to go on from yet");
    let since = asked("2026-12-26T09:00:00Z");
    assert_eq!((&since["filter"], &since["orderby"], &since["mailFolderId"]), (&json!("receivedDateTime ge 2026-12-26T09:00:00Z"), &json!("receivedDateTime desc"), &json!("inbox")));
    assert!(since["select"].as_str().unwrap().split(',').any(|field| field == "receivedDateTime"), "it gives what it goes on from");
}

/// ClickUp counts each call toward a day's limit, 100 on its free plan.
#[test]
fn clickup_is_asked_well_within_a_free_plans_day() {
    for trigger in &shipped("clickup").triggers {
        assert!(24 * 60 * 60 / trigger.poll_interval_secs.unwrap() <= 50, "{}", trigger.id);
    }
}

/// Held back until its tools are read signed in: the manifest says nothing
/// of triggers, never that it has none for good, and its AUDIT.md says what
/// was looked at.
#[test]
fn the_rest_wait_and_say_why_in_their_audit() {
    for slug in HELD {
        let manifest = raw(slug);
        for key in ["triggers", "triggers_policy", "triggers_none_reason"] {
            assert!(manifest.get(key).is_none(), "{slug}: `{key}`");
        }
        let section = audited(slug);
        assert!(section.starts_with("None yet.") && section.contains("signed out:") && section.contains("tools/list"), "{slug}: {section}");
    }
}
