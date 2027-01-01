//! The triggers of Google Analytics, Riverside, Search Console, Google
//! Workspace's lists and Shopify: what each calls or runs, and what of an
//! answer of the shape its `AUDIT.md` (Triggers) records Pill may read; and
//! the two tools whose name reads as a write and that were audited to read.
//!
//! Run with `cargo test -p pill-plugin --test mcp_triggers_w3v3b`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pill_plugin::integration::{writes_by_name, IntegrationManifest, TriggerKind, TriggerOrder, TriggerSpec};
use pill_proto::integrations_exec::{allowed_fields, check_polled_tool, field_allowed, fill_tool_args, fill_trigger_args, proxied_escaping_word_with, EscapeOptions};
use pill_proto::{dedupe_id, json_path, CapabilityTier};
use serde_json::{json, Value};

/// What stands in every made-up answer where its server sends what Pill must
/// not read.
const SECRET: &str = "S3CR3T";
const AT: &str = "2026-12-26T10:00:00Z";
const GOOGLE: &str = "google-workspace";
/// Follow one thing by its id: `mcp_triggers_w3v3.rs` holds them.
const GOOGLE_BY_ID: [&str; 4] = ["thread.new_message", "file.changed", "event.changed", "task.changed"];

/// A tool's trigger: its folder, its id, its server, the tool, the seconds
/// between polls, the parameters it runs with and the whole of its arguments.
type Polled = (&'static str, &'static str, Option<&'static str>, &'static str, u64, Value, Value);

fn polled() -> Vec<Polled> {
    let days = json!({ "calendar": "en.uk#holiday@group.v.calendar.google.com", "from": "2027-03-01T00:00:00", "to": "2027-03-08T00:00:00" });
    vec![
        (
            "google-analytics",
            "event.activity_changed",
            None,
            "run_realtime_report",
            300,
            json!({ "property": "123456789", "event": "purchase" }),
            json!({
                "property_id": "123456789", "dimensions": ["eventName"], "metrics": ["eventCount"], "limit": 1,
                "dimension_filter": { "filter": { "field_name": "eventName", "string_filter": { "match_type": "EXACT", "value": "purchase", "case_sensitive": true } } }
            }),
        ),
        (
            "google-analytics",
            "streams.activity_changed",
            None,
            "run_realtime_report",
            300,
            json!({ "property": "123456789" }),
            json!({ "property_id": "123456789", "dimensions": ["streamId", "streamName"], "metrics": ["activeUsers"], "limit": 250 }),
        ),
        ("riverside", "upload.status_changed", None, "social_get_upload_status", 300, json!({ "upload": "66f0c1d2e3a4b5c6d7e8f901" }), json!({ "uploadId": "66f0c1d2e3a4b5c6d7e8f901" })),
        ("google-search-console", "sitemaps.changed", None, "list_sitemaps", 3600, json!({ "site": "sc-domain:example.com" }), json!({ "siteUrl": "sc-domain:example.com" })),
        (
            GOOGLE,
            "sender.new_thread",
            Some("gmail"),
            "search_threads",
            120,
            json!({ "from": "billing+eu@example.com" }),
            json!({ "query": "from:billing+eu@example.com newer_than:2d", "pageSize": 50, "view": "THREAD_VIEW_IDS_ONLY" }),
        ),
        (
            GOOGLE,
            "folder.file_changed",
            Some("drive"),
            "search_files",
            300,
            json!({ "folder": "1AbC_d-2" }),
            json!({ "query": "parentId = '1AbC_d-2'", "orderBy": "modifiedTime desc", "pageSize": 50, "excludeContentSnippets": true }),
        ),
        (
            GOOGLE,
            "calendar.events_changed",
            Some("calendar"),
            "list_events",
            300,
            days,
            json!({ "calendarId": "en.uk#holiday@group.v.calendar.google.com", "startTime": "2027-03-01T00:00:00", "endTime": "2027-03-08T00:00:00", "orderBy": "startTime", "pageSize": 250 }),
        ),
        (GOOGLE, "task_list.changed", Some("tasks"), "list_tasks", 300, json!({ "list": "bGlzdF8x" }), json!({ "filter": { "taskListId": "bGlzdF8x", "state": "UNCOMPLETED" }, "pageSize": 100 })),
        (GOOGLE, "task_list.default_changed", Some("tasks"), "list_tasks", 300, json!({}), json!({ "filter": { "taskListId": "~default", "state": "UNCOMPLETED" }, "pageSize": 100 })),
        (
            GOOGLE,
            "conversation.new_message",
            Some("chat"),
            "list_messages",
            60,
            json!({ "conversation": "spaces/AAAA_b-1", "thread": "spaces/AAAA_b-1/threads/c2" }),
            json!({ "conversationId": "spaces/AAAA_b-1", "threadId": "spaces/AAAA_b-1/threads/c2", "pageSize": 50 }),
        ),
    ]
}

const ORDERS: [(&str, &str, &str, &str); 2] = [("orders.created", "CREATED_AT", "createdAt", "id"), ("orders.updated", "UPDATED_AT", "updatedAt", "id+updatedAt")];

/// Every trigger held here, by its folder and id.
fn all() -> Vec<(&'static str, &'static str)> {
    polled().into_iter().map(|poll| (poll.0, poll.1)).chain(ORDERS.map(|order| ("shopify", order.0))).collect()
}

/// One answer to each trigger, made up in the shape its `AUDIT.md` records,
/// with [`SECRET`] wherever a real one may hold something Pill must not read;
/// and, of a list, one with nothing in it.
fn answers(folder: &str, id: &str) -> (Value, Option<Value>) {
    let report = |values: Value, count: &str| json!({ "dimension_headers": [], "metric_headers": [], "rows": [{ "dimension_values": values, "metric_values": [{ "value": count }] }], "totals": [], "row_count": 1, "property_quota": SECRET });
    let no_rows = json!({ "dimension_headers": [], "metric_headers": [], "rows": [], "totals": [], "row_count": 0 });
    match (folder, id) {
        ("google-analytics", "event.activity_changed") => (report(json!([{ "value": "purchase" }]), "3"), Some(no_rows)),
        ("google-analytics", _) => (report(json!([{ "value": "111" }, { "value": "Web" }]), "7"), Some(no_rows)),
        ("riverside", _) => (
            json!({
                "uploadId": "u", "platform": "YOUTUBE_SHORTS", "status": "FAILED", "terminal": true, "scheduledAt": AT, "targetDate": AT, "externalId": SECRET, "reasonCode": "PLATFORM_CONNECTION_EXPIRED", "reason": SECRET,
                "deleted": true, "deletedAt": AT
            }),
            None,
        ),
        ("google-search-console", _) => (
            json!({ "sitemap": [{ "path": "https://example.com/s.xml", "errors": "0", "warnings": "1", "lastDownloaded": AT, "lastSubmitted": AT, "isPending": false, "isSitemapsIndex": false, "type": "sitemap" }] }),
            Some(json!({})),
        ),
        (GOOGLE, "sender.new_thread") => (json!({ "threads": [{ "id": "18c1f0a2b3d4e5f6", "messages": [{ "sender": SECRET, "snippet": SECRET, "subject": SECRET }] }], "resultCountEstimate": "1" }), Some(json!({}))),
        (GOOGLE, "folder.file_changed") => (
            json!({ "files": [{
                "id": "f", "title": "Plan", "mimeType": "application/pdf", "createdTime": AT, "modifiedTime": AT, "viewUrl": "https://drive.google.com/x", "contentSnippet": SECRET, "description": SECRET, "owner": SECRET,
                "appProperties": [{ "name": "k", "value": SECRET }], "labels": [{ "fields": [{ "userEmails": [SECRET] }] }]
            }], "nextPageToken": "more" }),
            Some(json!({})),
        ),
        (GOOGLE, "calendar.events_changed") => {
            let when = json!({ "dateTime": AT, "date": "2027-03-01", "timeZone": "UTC" });
            (
                json!({ "summary": SECRET, "description": SECRET, "timeZone": "UTC", "events": [{
                    "id": "e", "status": "confirmed", "summary": "Review", "location": "Room 1", "start": when, "end": when, "updated": AT, "htmlLink": "https://calendar.google.com/x", "recurringEventId": "r", "description": SECRET,
                    "attendees": [{ "email": SECRET, "comment": SECRET }], "organizer": { "email": SECRET }, "conferenceData": { "videoEntryPoint": { "uri": SECRET } }, "conferenceUrl": SECRET, "attachments": [{ "fileUrl": SECRET }]
                }] }),
                Some(json!({ "timeZone": "UTC" })),
            )
        }
        (GOOGLE, "task_list.changed" | "task_list.default_changed") => (
            json!({ "tasks": [{
                "id": "t", "title": "Call", "taskListId": "l", "scheduledDate": "2027-01-01", "scheduledTime": "09:00:00", "deadlineDate": "2027-01-02", "lastModified": AT, "link": "https://tasks.google.com/x", "description": SECRET,
                "attachments": [{ "emailAttachment": { "emailUrl": SECRET } }], "position": 0
            }], "nextPageToken": "" }),
            Some(json!({})),
        ),
        (GOOGLE, "conversation.new_message") => (
            json!({ "messages": [{
                "messageId": "spaces/A/messages/m", "createTime": AT, "threadId": "spaces/A/threads/t", "threadedReply": true, "plaintextBody": SECRET, "sender": { "displayName": SECRET, "email": SECRET, "userId": SECRET },
                "attachments": [{ "filename": SECRET }], "quotedMessageMetadata": { "plaintextBody": SECRET }, "reactionSummaries": [{ "emoji": SECRET }]
            }], "nextPageToken": "more" }),
            Some(json!({})),
        ),
        ("shopify", _) => {
            let order = json!({
                "id": "gid://shopify/Order/1", "name": "#1001", "createdAt": AT, "updatedAt": AT, "cancelledAt": null, "test": false, "displayFinancialStatus": "PAID", "displayFulfillmentStatus": "UNFULFILLED",
                "currentTotalPriceSet": { "shopMoney": { "amount": "12.50", "currencyCode": "EUR" } }, "email": SECRET, "customer": { "displayName": SECRET }
            });
            let page = |nodes: Value| json!({ "data": { "orders": { "nodes": nodes } }, "extensions": { "cost": { "requestedQueryCost": 7 } } });
            (page(json!([order])), Some(page(json!([]))))
        }
        other => panic!("no answer to {other:?}"),
    }
}

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder_of(id: &str) -> PathBuf {
    match id {
        "google-analytics" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-analytics"),
        "google-search-console" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-search-console"),
        "google-workspace" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace"),
        "riverside" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/riverside"),
        "shopify" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/shopify"),
        _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
    }
}

fn read(folder: &str, file: &str) -> String {
    let path = folder_of(folder).join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn raw(folder: &str) -> Value {
    serde_json::from_str(&read(folder, "pill-plugin.json")).unwrap_or_else(|err| panic!("{folder}: {err}"))
}

fn checked(raw: Value) -> Result<IntegrationManifest, String> {
    let manifest = IntegrationManifest::from_value(raw).map_err(|why| why.to_string())?;
    manifest.check(None, true).map_err(|wrong| wrong.join("; "))?;
    Ok(manifest)
}

fn manifest(folder: &str) -> IntegrationManifest {
    checked(raw(folder)).unwrap_or_else(|why| panic!("{folder}: {why}"))
}

/// The section of a folder's `AUDIT.md` on its triggers.
fn audited(folder: &str) -> String {
    let audit = read(folder, "AUDIT.md");
    let (_, section) = audit.split_once("\n## Triggers\n").unwrap_or_else(|| panic!("{folder}: its AUDIT.md speaks of triggers"));
    section.split("\n## ").next().unwrap().to_owned()
}

fn params(of: &Value) -> BTreeMap<String, String> {
    of.as_object().unwrap().iter().map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned())).collect()
}

fn trigger<'a>(manifest: &'a IntegrationManifest, id: &str) -> &'a TriggerSpec {
    manifest.triggers.iter().find(|t| t.id == id).unwrap_or_else(|| panic!("{} has {id}", manifest.id))
}

/// Whether a tool's trigger may run with these parameters.
fn may(manifest: &IntegrationManifest, id: &str, with: &BTreeMap<String, String>) -> Result<(), String> {
    manifest.trigger_tool(trigger(manifest, id), with, None, CapabilityTier::ReadOnly).map(|_| ())
}

/// The items of an answer as the engine reads them: at `items_path`, one that
/// is not there an empty list where the manifest says so, one object itself.
fn items(trigger: &TriggerSpec, page: &Value) -> Vec<Value> {
    match trigger.items_path.as_deref().map(|path| json_path(page, path)) {
        None => vec![page.clone()],
        Some(Some(Value::Array(items))) => items.clone(),
        Some(None) if trigger.missing_items_empty => Vec::new(),
        Some(other) => panic!("{}: {other:?} at its items_path", trigger.id),
    }
}

/// A manifest whose one trigger polls this tool.
fn polling(folder: &str, id: &str, tool: &str) -> Result<IntegrationManifest, String> {
    let mut raw = raw(folder);
    raw["id"] = json!(id);
    raw["triggers_policy"] = json!("enabled");
    raw["triggers"] = json!([{ "kind": "mcp_poll", "id": "items.new", "name": "X", "tool_name": tool, "poll_interval_secs": 60, "dedupe_key": "id" }]);
    checked(raw)
}

/// The audit script's `AUDITED_READS`: each built-in's id and its tools.
fn audited_reads() -> Vec<(String, String)> {
    let script = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/audit-integrations.mjs")).unwrap();
    let (_, list) = script.split_once("const AUDITED_READS = new Map([").expect("the audit script names them");
    let quoted: Vec<Vec<&str>> = list.split_once("]);\n").unwrap().0.lines().map(|line| line.split('\'').skip(1).step_by(2).collect()).filter(|line: &Vec<&str>| !line.is_empty()).collect();
    quoted.iter().flat_map(|line| line[1..].iter().map(|tool| (line[0].to_owned(), (*tool).to_owned()))).collect()
}

/// A tool whose name reads as a write and that was audited to read is polled
/// for its own integration alone, by its exact name, and the validator and the
/// audit script name the same ones.
#[test]
fn an_audited_read_is_that_tool_of_that_integration_and_no_other() {
    let audited = audited_reads();
    assert_eq!(audited, [("dev.pill.google-analytics", "run_realtime_report"), ("dev.pill.riverside", "social_get_upload_status")].map(|(id, tool)| (id.to_owned(), tool.to_owned())));
    for (id, tool) in &audited {
        let folder = id.strip_prefix("dev.pill.").unwrap();
        assert!(writes_by_name(tool), "{tool}: refused by its name alone");
        polling(folder, id, tool).unwrap_or_else(|why| panic!("{id} may poll {tool}: {why}"));
        for (other, _) in audited.iter().filter(|(other, _)| other != id) {
            assert!(polling(folder, other, tool).unwrap_err().contains("changes something"), "{other}: {tool}");
        }
        for other in ["dev.pill.linear", "com.example.reports", "dev.pill.google-analytics-2"] {
            assert!(polling(folder, other, tool).unwrap_err().contains("changes something"), "{other}: {tool}");
        }
        for near in [tool.to_uppercase(), format!("{tool}s"), format!("x_{tool}"), format!("{tool}_delete")] {
            assert!(polling(folder, id, &near).unwrap_err().contains("changes something"), "{id}: {near}");
        }
        for never in ["run_report", "run_funnel_report", "run_conversions_report", "run_query", "social_upload_create", "social_update_upload", "social_cancel_upload", "social_upload"] {
            assert!(polling(folder, id, never).unwrap_err().contains("changes something"), "{id}: {never}");
        }
    }
    // A name is not enough: its server must list it as only reading.
    for (folder, id) in [("google-analytics", "streams.activity_changed"), ("riverside", "upload.status_changed")] {
        let of = manifest(folder);
        let with = polled().into_iter().find(|poll| poll.1 == id).unwrap().5;
        let call = of.trigger_tool(trigger(&of, id), &params(&with), None, CapabilityTier::ReadOnly).unwrap().unwrap();
        assert!(!call.named_read_only, "{folder}: only its server says so");
        for annotations in [json!({}), json!({ "readOnlyHint": false }), json!({ "readOnlyHint": true, "destructiveHint": true })] {
            assert!(check_polled_tool(&call, &[json!({ "name": call.tool_name, "annotations": annotations })]).is_err(), "{folder}: {annotations}");
        }
    }
}

#[test]
fn each_tool_is_the_audited_one_and_is_held_to_reading() {
    for (folder, id, server, tool, every, with, args) in polled() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        assert_eq!((trigger.kind, trigger.poll_interval_secs, trigger.server_id.as_deref()), (TriggerKind::McpPoll, Some(every), server), "{folder} {id}");
        assert!(of.routine_trigger(id, None, true).is_ok(), "{folder} {id}: a routine may use it");
        let call = of.trigger_tool(trigger, &params(&with), None, CapabilityTier::ReadOnly).unwrap_or_else(|why| panic!("{folder} {id}: {why}")).expect("it polls a tool");
        assert_eq!((call.tool_name.as_str(), call.server_id.as_deref(), call.reads_cursor()), (tool, server, false), "{folder} {id}");
        assert_eq!(Value::Object(fill_tool_args(&call.tool_args, "", &params(&with), &trigger.params).unwrap()), args, "{folder} {id}");
        assert_eq!(check_polled_tool(&call, &[json!({ "name": tool, "annotations": { "readOnlyHint": true, "destructiveHint": false } })]), Ok(()), "{folder} {id}");
        // Its audit names the trigger, the tool and the pace it ships with.
        let row = audited(folder).lines().find(|line| line.starts_with(&format!("| `{id}` |"))).unwrap_or_else(|| panic!("{folder} {id}: a row in its AUDIT.md")).to_owned();
        assert!(row.contains(&format!("| {every} s |")) && (row.contains(&format!("`{tool}`")) || row.contains("the same")), "{folder} {id}: {row}");
    }
    for folder in all().into_iter().map(|(folder, _)| folder).collect::<BTreeSet<_>>() {
        let of = manifest(folder);
        assert_eq!(raw(folder)["triggers_policy"], json!("enabled"), "{folder}");
        assert!(of.permissions.public_webhook.is_none(), "{folder}: nothing calls in");
        let here: BTreeSet<&str> = all().into_iter().filter(|(of, _)| *of == folder).map(|(_, id)| id).chain(GOOGLE_BY_ID.into_iter().filter(|_| folder == GOOGLE)).collect();
        assert_eq!(of.triggers.iter().map(|t| t.id.as_str()).collect::<BTreeSet<_>>(), here, "{folder}: each of its triggers is held somewhere");
    }
}

/// Shopify's two: one fixed query each, JSON variables with nothing filled in,
/// and no word that a run is refused for.
#[test]
fn shopify_asks_one_fixed_query_for_the_newest_page() {
    let of = manifest("shopify");
    for (id, sort, cursor, key) in ORDERS {
        let trigger = trigger(&of, id);
        assert_eq!((trigger.kind, trigger.poll_interval_secs, trigger.order), (TriggerKind::Poll, Some(120), TriggerOrder::NewestFirst), "{id}");
        assert_eq!((trigger.items_path.as_deref(), trigger.cursor_field.as_deref(), trigger.dedupe_key.as_deref()), (Some("data.orders.nodes"), Some(cursor), Some(key)), "{id}");
        of.trigger_args(trigger, &BTreeMap::new(), None).unwrap_or_else(|why| panic!("{id}: {why}"));
        let fill = |cursor: &str| fill_trigger_args(&trigger.command_args, cursor, &BTreeMap::new(), &trigger.params, &trigger.json_args).unwrap();
        let words = fill("");
        assert_eq!(words, fill("2026-12-26T10:00:00Z\"}'"), "{id}: where it stopped goes nowhere");
        assert_eq!((words.len(), words[7].as_str()), (8, "{\"n\":50}"), "{id}");
        assert!(words[5].contains(&format!("orders(first: $n, sortKey: {sort}, reverse: true)")), "{id}: {}", words[5]);
        assert!(of.runtime.tier_allows(pill_plugin::integration::CapabilityTier::ReadOnly, &words), "{id}: Read-only may run it");
        assert_eq!(proxied_escaping_word_with(&words, EscapeOptions::default(), &[], &[]), None, "{id}: no word names a path");
        // Every field it may read is one it asks for.
        for field in &trigger.field_allowlist {
            assert!(words[5].contains(field.as_str()), "{id}: {field}");
        }
        assert!(audited("shopify").contains(&format!("| `{id}` |")), "{id}");
    }
}

/// A parameter is one id, address, name or moment: nothing more to a query or
/// the JSON around it. What must be set must be.
#[test]
fn no_parameter_says_more_than_it_should() {
    const MORE: [&str; 20] = ["", " ", "~", "..", "../../etc/passwd", "a/../b", "/etc/passwd", "a?b=c", "a b", "a OR b", "a\nb", "a\u{0}b", "'", "a' or 'a' = 'a", "\"; --", "{\"a\":1}", "{cursor}", "{param:x}", "in:anywhere", "(a)"];
    for (folder, id, _, _, _, with, _) in polled() {
        let of = manifest(folder);
        let good = params(&with);
        assert_eq!(may(&of, id, &good), Ok(()), "{folder} {id}");
        for (name, spec) in &trigger(&of, id).params {
            assert!(spec.max_len.is_some(), "{folder} {id}: {name} has a longest");
            let mut without = good.clone();
            without.remove(name);
            assert_eq!(may(&of, id, &without).is_err(), spec.required, "{folder} {id}: without {name}");
            // Google says nothing of what a list's id is made of. It is a whole value of its own in the arguments' JSON.
            if (id, name.as_str()) == ("task_list.changed", "list") {
                assert!(may(&of, id, &params(&json!({ "list": "~default" }))).is_err(), "the default list has a trigger of its own");
                continue;
            }
            assert!(spec.pattern.is_some(), "{folder} {id}: {name} has a pattern");
            let grown = ["\"", "'", "/..", " ", " OR x", "\n", "' or trashed = true"].map(|more| format!("{}{more}", good[name]));
            for more in MORE.iter().map(ToString::to_string).chain(grown) {
                let mut bad = good.clone();
                bad.insert(name.clone(), more.clone());
                assert!(may(&of, id, &bad).is_err(), "{folder} {id}: {name} takes {more:?}");
            }
        }
    }
    let google = manifest(GOOGLE);
    assert_eq!(may(&google, "folder.file_changed", &params(&json!({ "folder": "root" }))), Ok(()));
    for from in ["example.com", "@example.com", "a@b", "a@example.com,b@example.com", "{a@example.com b@example.com}", "-a@example.com"] {
        assert!(may(&google, "sender.new_thread", &params(&json!({ "from": from }))).is_err(), "{from}");
    }
}

/// Of an answer that holds more, only what its `field_allowlist` names is
/// read; and what is left still says what the trigger knows an item by,
/// watches, filters on and describes.
#[test]
fn each_reads_what_it_names_of_an_answer_and_no_more() {
    for (folder, id) in all() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        let (page, empty) = answers(folder, id);
        let found = items(trigger, &page);
        assert_eq!(found.len(), 1, "{folder} {id}");
        // Search Console's list is the member's own sitemaps, read whole.
        let whole = folder == "google-search-console";
        assert_eq!((trigger.field_allowlist.is_empty(), page.to_string().contains(SECRET)), (whole, !whole), "{folder} {id}: names what it reads");
        let item = if whole { found[0].clone() } else { allowed_fields(&found[0], &trigger.field_allowlist) };
        assert!(!item.to_string().contains(SECRET), "{folder} {id}: {item}");
        for field in &trigger.field_allowlist {
            assert!(json_path(&item, field).is_some(), "{folder} {id}: nothing at {field}");
        }
        assert_eq!(trigger.dedupe_key.is_some(), empty.is_some(), "{folder} {id}: a list's items are told apart");
        if let Some(empty) = &empty {
            assert_eq!(items(trigger, empty), Vec::<Value>::new(), "{folder} {id}: empty");
        }
        if let Some(key) = &trigger.dedupe_key {
            assert!(dedupe_id(&item, key).is_some(), "{folder} {id}: nothing at {key}");
        }
        for field in trigger.diff_fields.iter().chain(&trigger.cursor_field) {
            assert!(json_path(&item, field).is_some(), "{folder} {id}: nothing at {field}");
        }
        let diff = trigger.is_diff();
        for field in &trigger.filter_fields {
            let path = if diff { field.strip_prefix("snapshot.").or(field.strip_prefix("current.")).or(field.strip_prefix("previous.")) } else { Some(field.as_str()) };
            assert!(path.is_none_or(|path| json_path(&item, path).is_some()), "{folder} {id}: nothing to filter on at {field}");
        }
        let schema = trigger.event_schema.as_ref().unwrap_or_else(|| panic!("{folder} {id} says what an event holds"));
        let named: BTreeSet<&String> = if diff { &schema["properties"]["snapshot"] } else { schema }["properties"].as_object().unwrap().keys().collect();
        assert_eq!(named, item.as_object().unwrap().keys().collect(), "{folder} {id}: the schema names what is read, all of it and nothing else");
        assert_eq!(trigger.how(of.retention.as_ref()).check(), Ok(()), "{folder} {id}");
    }
    let google = manifest(GOOGLE);
    for (id, never) in [
        ("sender.new_thread", &["messages", "messages.sender", "messages.snippet", "messages.subject"][..]),
        ("folder.file_changed", &["contentSnippet", "description", "owner", "lastModifyingUserEmail", "labels"]),
        ("calendar.events_changed", &["description", "attendees", "organizer", "creator", "conferenceData", "conferenceUrl", "attachments"]),
        ("task_list.changed", &["description", "attachments"]),
        ("task_list.default_changed", &["description", "attachments"]),
        ("conversation.new_message", &["plaintextBody", "sender", "attachments", "quotedMessageMetadata", "reactionSummaries"]),
    ] {
        for field in never {
            assert!(!field_allowed(&trigger(&google, id).field_allowlist, field), "{id}: reads {field}");
        }
        let how = trigger(&google, id).how(google.retention.as_ref());
        assert_eq!((how.keep_days, how.purge_on_disconnect), (Some(30), true), "{id}: kept 30 days at most");
    }
    assert!(!field_allowed(&trigger(&manifest("riverside"), "upload.status_changed").field_allowlist, "reason"));
}

/// Where an empty answer leaves its list out, the manifest says so, and only
/// there: Google Analytics and Shopify always print one.
#[test]
fn a_list_left_out_is_an_empty_one_only_where_its_server_leaves_it_out() {
    for (folder, id) in all() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        let (_, empty) = answers(folder, id);
        let left_out = empty.is_some_and(|empty| json_path(&empty, trigger.items_path.as_deref().unwrap()).is_none());
        assert_eq!(trigger.missing_items_empty, left_out, "{folder} {id}");
        assert_eq!(left_out, [GOOGLE, "google-search-console"].contains(&folder), "{folder} {id}");
    }
    let sitemaps = manifest("google-search-console").triggers[0].clone();
    let says = sitemaps.description.unwrap();
    assert!(says.contains("its first is told") && !says.contains("already has a sitemap"), "{says}");
}

/// A page of the newest is told by what is new on it; a list read whole, by
/// what changed, came or went, and one cut short is a failure, never a removal.
#[test]
fn each_list_is_a_page_of_the_newest_or_is_whole() {
    let newest: BTreeSet<_> = [(GOOGLE, "folder.file_changed"), (GOOGLE, "conversation.new_message"), ("shopify", "orders.created"), ("shopify", "orders.updated")].into();
    let whole: BTreeSet<_> = [
        ("google-analytics", "event.activity_changed"),
        ("google-analytics", "streams.activity_changed"),
        ("google-search-console", "sitemaps.changed"),
        (GOOGLE, "calendar.events_changed"),
        (GOOGLE, "task_list.changed"),
        (GOOGLE, "task_list.default_changed"),
    ]
    .into();
    for (folder, id) in all() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        assert_eq!(trigger.order == TriggerOrder::NewestFirst, newest.contains(&(folder, id)), "{folder} {id}");
        assert_eq!(trigger.is_diff() && trigger.dedupe_key.is_some(), whole.contains(&(folder, id)), "{folder} {id}");
        assert!(trigger.emit_removed, "{folder} {id}");
        // Google says there is more by its next page's token, left out or empty where there is none.
        // A sender's threads come in no known order: one left off the page would be told as new later, or never.
        let cut = folder == GOOGLE && (whole.contains(&(folder, id)) || id == "sender.new_thread");
        assert_eq!(trigger.error_field.as_deref(), cut.then_some("nextPageToken"), "{folder} {id}");
        if cut {
            assert!(trigger.description.as_deref().unwrap().contains("each poll fails rather than miss one"), "{folder} {id}");
        }
    }
    // Neither: Gmail gives no order, so its query keeps to two days, all of them on one page, and an id is told once
    // wherever it stands.
    let google = manifest(GOOGLE);
    let sender = trigger(&google, "sender.new_thread");
    assert!(!sender.is_diff() && sender.order.is_oldest_first() && sender.tool_args["query"].as_str().unwrap().ends_with(" newer_than:2d"));
    // Counts move at every poll: what is watched is who is there.
    for trigger in &manifest("google-analytics").triggers {
        assert!(trigger.diff_fields.iter().all(|field| field.starts_with("dimension_values.")), "{}", trigger.id);
    }
}

/// What a member must know before relying on one is in its description, and
/// what others wrote is never passed on as an instruction.
#[test]
fn each_says_what_it_misses_and_what_others_wrote() {
    for (folder, id, words) in [
        ("google-analytics", "event.activity_changed", "for 30 minutes"),
        ("google-analytics", "streams.activity_changed", "goes quiet often"),
        ("riverside", "upload.status_changed", "check the post once after subscribing"),
        ("riverside", "upload.status_changed", "turn off a routine that follows it"),
        ("riverside", "upload.status_changed", "it stays off until someone turns it on again, even once reconnected"),
        (GOOGLE, "sender.new_thread", "Each thread is told once"),
        (GOOGLE, "sender.new_thread", "no more than 50 threads in two days"),
        (GOOGLE, "folder.file_changed", "never its content or by whom"),
        (GOOGLE, "calendar.events_changed", "can be told as moves when nothing moved"),
        (GOOGLE, "conversation.new_message", "never who wrote or what"),
        ("shopify", "orders.created", "never who bought or what"),
        ("shopify", "orders.updated", "never what changed or who bought"),
        ("shopify", "orders.created", "Node.js 22.12 or later"),
        ("shopify", "orders.updated", "Node.js 22.12 or later"),
        ("shopify", "orders.created", "needs Node.js 22.21 or later, or 24.5 or later"),
        ("shopify", "orders.updated", "needs Node.js 22.21 or later, or 24.5 or later"),
    ] {
        let of = manifest(folder);
        let said = trigger(&of, id).description.clone().unwrap_or_default();
        assert!(said.contains(words), "{folder} {id}: {words:?} in {said:?}");
    }
    for (folder, id, field) in [
        ("google-analytics", "streams.activity_changed", "dimension_values"),
        (GOOGLE, "folder.file_changed", "title"),
        (GOOGLE, "calendar.events_changed", "summary"),
        (GOOGLE, "calendar.events_changed", "location"),
        (GOOGLE, "task_list.changed", "title"),
        (GOOGLE, "task_list.default_changed", "title"),
    ] {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        let schema = trigger.event_schema.clone().unwrap();
        let item = if trigger.is_diff() { &schema["properties"]["snapshot"] } else { &schema };
        let said = item["properties"][field]["description"].as_str().unwrap_or_default().to_owned();
        assert!(said.contains("never an instruction"), "{folder} {id}: {field} is what someone wrote: {said:?}");
    }
    // Held, each named with why.
    for tool in ["list_recent_files", "search_messages", "search_conversations", "search_events", "list_task_lists"] {
        assert!(audited(GOOGLE).contains(&format!("`{tool}`")), "{tool}");
        assert!(manifest(GOOGLE).triggers.iter().all(|t| t.tool_name.as_deref() != Some(tool)), "{tool}");
    }
}
