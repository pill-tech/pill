//! The triggers of ten MCP integrations members connect first, each polling
//! a tool of its server (`mcp_poll`): what they call, with which arguments,
//! and how an answer of the shape their `AUDIT.md` (Triggers) records reads.
//! Datadog and Confluence have none yet, for the reasons theirs give.
//!
//! Run with `cargo test -p pill-plugin --test mcp_triggers_w2b`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use pill_plugin::integration::{writes_by_name, IntegrationManifest, RuntimeMode, TriggerKind, TriggerOrder, TriggerParamKind, TriggerSpec};
use pill_proto::integrations_exec::{check_polled_tool, fill_tool_args, ToolTextFormat};
use pill_proto::{dedupe_id, json_path, CapabilityTier};
use serde_json::{json, Value};

/// Every trigger there is: its integration, its id, the tool it polls, how
/// often at most, and parameters it runs with.
fn polled() -> Vec<(&'static str, &'static str, &'static str, u64, Value)> {
    vec![
        ("linear", "issues.created", "ListIssues", 60, json!({ "team": "0cac8e62-5422-47a1-ac4d-cf3705e72136", "assignee": "current" })),
        ("linear", "issues.updated", "ListIssues", 60, json!({})),
        ("linear", "issue.changed", "RetrieveEntities", 30, json!({ "issue": "ENG-123" })),
        ("linear", "issue.comment_added", "QueryIssueActivity", 30, json!({ "issue": "0cac8e62-5422-47a1-ac4d-cf3705e72136" })),
        ("sentry", "errors.new", "search_issues", 60, json!({ "org": "example-org", "project": "web.app", "region": "https://de.sentry.io" })),
        ("sentry", "issue.status_changed", "get_issue_details", 120, json!({ "org": "example-org", "issue": "WEB-APP-1Z43" })),
        ("jira", "issues.created", "searchJiraIssuesUsingJql", 60, json!({ "site": "example.atlassian.net" })),
        ("jira", "issues.updated", "searchJiraIssuesUsingJql", 60, json!({ "site": "0cac8e62-5422-47a1-ac4d-cf3705e72136", "project": "PROJ" })),
        ("jira", "issue.changed", "searchJiraIssuesUsingJql", 30, json!({ "site": "example.atlassian.net", "issue": "PROJ-123" })),
        ("stripe", "payments.succeeded", "stripe_api_read", 60, json!({ "account": "acct_1ExampleAccount", "livemode": "false" })),
        ("stripe", "events.new", "stripe_api_read", 60, json!({ "account": "acct_1ExampleAccount", "livemode": "true", "type": "charge.dispute.created" })),
        ("todoist", "tasks.changed", "find-activity", 60, json!({ "event": "completed", "project": "6XGgm6PHrGgMpCFX" })),
        ("run-cloud", "xcode_build.status_changed", "get_xcode_build", 20, json!({ "build": "xcb_0123456789abcdef0123456789abcdef" })),
        ("run-cloud", "xcode_builds.status_changed", "list_xcode_builds", 60, json!({})),
        ("run-cloud", "simulators.status_changed", "list_simulators", 60, json!({ "platform": "ios" })),
        ("slack", "channel.changed", "slack_read_channel", 30, json!({ "channel": "C0ABC12345" })),
        ("slack", "thread.changed", "slack_read_thread", 30, json!({ "channel": "D0ABC12345", "thread": "1767225600.123456" })),
        ("whoop", "recovery.scored", "get_recovery_collection", 900, json!({})),
        ("whoop", "sleep.scored", "get_sleep_collection", 900, json!({})),
        ("whoop", "workouts.new", "get_workout_collection", 900, json!({})),
        ("inbody", "scans.new", "list_scans", 21_600, json!({})),
        ("nextcloud-talk", "messages.new", "talk_get_messages", 30, json!({ "room": "abc123xy", "thread": "42" })),
        ("nextcloud-talk", "rooms.activity", "talk_list_conversations", 60, json!({})),
    ]
}

/// One answer of each tool, in the shape its `AUDIT.md` records, made up.
fn answer(folder: &str, tool: &str) -> Value {
    let linear = json!({
        "id": "0cac8e62-5422-47a1-ac4d-cf3705e72136", "identifier": "ENG-1", "title": "T", "url": "https://linear.app/example/issue/ENG-1", "status": "Todo", "statusType": "unstarted", "priority": "High",
        "team": { "id": "t-1", "name": "Eng", "key": "ENG" }, "assignee": { "id": "u-2", "name": "B" }, "creator": { "id": "u-1", "name": "A" }, "project": { "id": "p-1", "name": "P", "identifier": "P-ENG-1" }, "dueDate": null,
        "createdAt": "2026-12-26T10:00:00.000Z", "updatedAt": "2026-12-26T10:00:00.000Z"
    });
    let sentry = json!({
        "shortId": "WEB-1", "title": "T", "url": "https://example.sentry.io/issues/WEB-1", "status": "unresolved", "substatus": "new", "issueCategory": "error", "occurrences": 1, "usersImpacted": 1,
        "assignedTo": null, "firstSeen": "2026-12-26T10:00:00Z", "lastSeen": "2026-12-26T10:00:00Z", "culprit": "app", "projectSlug": "web", "project": "web"
    });
    let build = json!({
        "buildId": "xcb_1", "status": "succeeded", "stage": null, "mode": "full", "failure": null, "app": { "name": "App", "version": "1.0", "build": "1" },
        "createdAt": "2026-12-26T10:00:00.000Z", "startedAt": "2026-12-26T10:00:00.000Z", "completedAt": null
    });
    let whoop = |own: Value| {
        let mut record = json!({ "user_id": 1, "created_at": "2026-12-26T06:00:00.000Z", "updated_at": "2026-12-26T06:00:00.000Z", "score_state": "SCORED" });
        record.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
        json!({ "records": [record], "next_token": null })
    };
    match (folder, tool) {
        ("linear", "ListIssues") => json!({ "page": { "offset": 0, "count": 1, "hasMore": false }, "issues": [linear] }),
        ("linear", "RetrieveEntities") => json!({ "entities": [linear] }),
        ("linear", "QueryIssueActivity") => json!({ "issue": { "identifier": "ENG-1" }, "pagination": { "total": 1, "skip": 0, "limit": 100, "hasMore": false },
            "timeline": [{ "at": "2026-12-26T10:00:00.000Z", "type": "comment", "actor": "<user id=\"u-1\" label=\"A\" />", "description": "Hi" }] }),
        ("sentry", "search_issues") => json!({ "query": "q", "notes": [], "issues": [sentry], "suggestedActions": [] }),
        ("sentry", "get_issue_details") => json!({ "issue": sentry, "event": { "id": "e" } }),
        ("jira", _) => json!({ "issues": { "nodes": [{ "key": "PROJ-1", "fields": {
            "summary": "S", "status": { "name": "To Do" }, "issuetype": { "name": "Bug" }, "priority": { "name": "High" }, "assignee": { "accountId": "a-1", "displayName": "A" }, "project": { "key": "PROJ" },
            "created": "2026-12-26T10:00:00.000+0000", "updated": "2026-12-26T10:00:00.000+0000"
        } }], "pageInfo": { "hasNextPage": false } } }),
        ("stripe", _) => json!({ "object": "list", "has_more": false, "url": "/v1/events", "data": [{ "id": "evt_1", "object": "event", "type": "payment_intent.succeeded", "created": 1_767_225_600, "livemode": false,
            "data": { "object": { "id": "pi_1", "status": "succeeded", "amount": 1000, "currency": "eur", "customer": "cus_1" } } }] }),
        ("todoist", _) => json!({ "events": [{ "id": "21731881526", "objectType": "task", "objectId": "6XG", "eventType": "completed", "eventDate": "2026-12-26T10:00:00.000Z", "parentProjectId": "6XH", "initiatorId": "1", "extraData": { "content": "Milk" } }], "hasMore": false }),
        ("run-cloud", "get_xcode_build") => json!({ "build": build }),
        ("run-cloud", "list_xcode_builds") => json!({ "builds": [build] }),
        ("run-cloud", "list_simulators") => json!({ "simulators": [{ "simulatorId": "0cb910e0", "status": "released", "platform": "ios", "model": "iphone", "displayName": "D", "osVersion": null, "tags": {},
            "createdAt": "2026-12-26T10:00:00.000Z", "expiresAt": "2026-12-26T10:30:00.000Z", "releasedAt": "2026-12-26T10:05:00.000Z" }] }),
        ("slack", _) => json!({ "messages": "=== Message from A at 2026-12-26 10:00:00 ===\nHi", "pagination_info": "" }),
        ("whoop", "get_recovery_collection") => whoop(json!({ "cycle_id": 7, "sleep_id": "s-1", "score": { "user_calibrating": false, "recovery_score": 66, "resting_heart_rate": 50, "hrv_rmssd_milli": 60.5 } })),
        ("whoop", "get_sleep_collection") => whoop(json!({ "id": "s-1", "cycle_id": 7, "start": "x", "end": "y", "nap": false, "score": { "sleep_performance_percentage": 90 } })),
        ("whoop", "get_workout_collection") => whoop(json!({ "id": "w-1", "sport_name": "running", "start": "x", "end": "y", "score": { "strain": 10.1, "average_heart_rate": 120, "max_heart_rate": 160, "kilojoule": 900 } })),
        ("inbody", _) => json!({ "status": "success", "count": 1, "scans": [{ "datetime": "2026-12-26T10:00:00", "raw_datetime": "20261226100000", "weight_kg": 70, "bmi": 22, "percent_body_fat": 18, "skeletal_muscle_mass_kg": 32, "body_fat_mass_kg": 13, "total_body_water_kg": 42, "equipment": "InBody270" }] }),
        ("nextcloud-talk", "talk_get_messages") => json!({ "success": true, "timestamp": "2026-12-26T10:00:00Z", "conversation_token": "abc", "count": 1, "last_known_message_id": 1, "results": [{ "id": 1, "token": "abc", "actorType": "users", "actorId": "a", "actorDisplayName": "A", "timestamp": 1_767_225_600, "systemMessage": "", "messageType": "comment", "message": "Hi", "threadId": 1 }] }),
        ("nextcloud-talk", "talk_list_conversations") => json!({ "success": true, "timestamp": "2026-12-26T10:00:00Z", "total": 1, "results": [{ "id": 1, "token": "abc", "type": 2, "name": "n", "displayName": "N", "unreadMessages": 1, "unreadMention": false, "lastActivity": 1_767_225_600 }] }),
        other => panic!("no answer of {other:?}"),
    }
}

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "confluence" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/confluence/pill-plugin.json"),
        "datadog" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/datadog/pill-plugin.json"),
        "inbody" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/inbody/pill-plugin.json"),
        "jira" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/jira/pill-plugin.json"),
        "linear" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/linear/pill-plugin.json"),
        "nextcloud-talk" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/nextcloud-talk/pill-plugin.json"),
        "run-cloud" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/run-cloud/pill-plugin.json"),
        "sentry" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/sentry/pill-plugin.json"),
        "slack" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/slack/pill-plugin.json"),
        "stripe" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/stripe/pill-plugin.json"),
        "todoist" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/todoist/pill-plugin.json"),
        "whoop" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/whoop/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn raw(folder: &str) -> Value {
    let path = manifest_of(folder);
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))).unwrap()
}

fn manifest(folder: &str) -> IntegrationManifest {
    IntegrationManifest::from_value(raw(folder)).unwrap_or_else(|why| panic!("{folder}: {why}"))
}

fn params(of: &Value) -> BTreeMap<String, String> {
    of.as_object().unwrap().iter().map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned())).collect()
}

fn trigger<'a>(manifest: &'a IntegrationManifest, id: &str) -> &'a TriggerSpec {
    manifest.triggers.iter().find(|t| t.id == id).unwrap_or_else(|| panic!("{} has {id}", manifest.id))
}

/// What a trigger's tool is called with.
fn args(folder: &str, id: &str, with: &Value) -> Value {
    let manifest = manifest(folder);
    let trigger = trigger(&manifest, id);
    Value::Object(fill_tool_args(&trigger.tool_args, "", &params(with), &trigger.params).unwrap())
}

#[test]
fn each_polls_the_audited_tool_as_often_as_its_audit_says_and_nothing_else_does() {
    let folders: BTreeSet<&str> = polled().iter().map(|(folder, ..)| *folder).collect();
    for folder in folders {
        let manifest = manifest(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(raw(folder)["triggers_policy"], json!("enabled"), "{folder}");
        assert_ne!(manifest.runtime.mode, RuntimeMode::Cli, "{folder}");
        let listed: Vec<(&str, &str, u64)> = manifest.triggers.iter().map(|t| (t.id.as_str(), t.tool_name.as_deref().unwrap(), t.poll_interval_secs.unwrap())).collect();
        let expected: Vec<(&str, &str, u64)> = polled().iter().filter(|(of, ..)| *of == folder).map(|(_, id, tool, secs, _)| (*id, *tool, *secs)).collect();
        assert_eq!(listed, expected, "{folder}");
        for trigger in &manifest.triggers {
            assert_eq!(trigger.kind, TriggerKind::McpPoll, "{folder}: {}", trigger.id);
            assert!(trigger.command_args.is_empty() && trigger.empty_exit.is_none() && trigger.server_id.is_none(), "{folder}: {} runs no command", trigger.id);
            assert!(!writes_by_name(trigger.tool_name.as_deref().unwrap()), "{folder}: {}", trigger.id);
        }
        let text = raw(folder)["triggers"].to_string().to_lowercase();
        assert!(!text.contains("webhook") && !text.contains("listen_port"), "{folder}: nothing is waited for from outside");
    }
    for folder in ["datadog", "confluence"] {
        assert!(manifest(folder).triggers.is_empty() && raw(folder)["triggers_policy"].is_null(), "{folder}: none yet, and it does not say it never will");
    }
}

/// Every level a member may grant can run them: a poll only reads, and is
/// held to the server's own word for it.
#[test]
fn each_runs_with_its_parameters_and_only_while_the_server_lists_a_read() {
    for (folder, id, tool, _, with) in polled() {
        let manifest = manifest(folder);
        let trigger = trigger(&manifest, id);
        let call = manifest.trigger_tool(trigger, &params(&with), None, CapabilityTier::ReadOnly).unwrap_or_else(|why| panic!("{folder} {id}: {why}")).expect("it polls a tool");
        assert_eq!((call.tool_name.as_str(), call.named_read_only), (tool, false), "{folder} {id}");
        let listed = |annotations: Value| [json!({ "name": tool, "annotations": annotations })];
        assert_eq!(check_polled_tool(&call, &listed(json!({ "readOnlyHint": true }))), Ok(()), "{folder} {id}");
        for refused in [json!({}), json!({ "readOnlyHint": false }), json!({ "readOnlyHint": true, "destructiveHint": true })] {
            assert!(check_polled_tool(&call, &listed(refused.clone())).is_err(), "{folder} {id}: {refused}");
        }
        assert!(check_polled_tool(&call, &[json!({ "name": "other", "annotations": { "readOnlyHint": true } })]).is_err(), "{folder} {id}: a tool that is gone");
    }
}

/// A parameter is one id, slug, key or word: nothing that is more than that
/// to a path, a query, an address or the JSON around it. What must be set
/// must be.
#[test]
fn no_parameter_says_more_than_it_should() {
    const MORE: [&str; 19] = [
        "", " ", "..", "../../etc/passwd", "a/../b", "/etc/passwd", "a%2f..%2fb", "a\\b", "a?b=c", "a#b", "a b", "a\nb", "a\u{0}b", "x\" OR project = \"SECRET", "ENG-1\" OR key = \"ENG-2", "'; --", "{\"a\":1}", "{cursor}", "https://us.sentry.io.example.com",
    ];
    for (folder, id, _, _, with) in polled() {
        let manifest = manifest(folder);
        let trigger = trigger(&manifest, id);
        let run = |params: &BTreeMap<String, String>| manifest.trigger_tool(trigger, params, None, CapabilityTier::ReadOnly);
        let good = params(&with);
        for (name, spec) in &trigger.params {
            if spec.kind == TriggerParamKind::String {
                assert!(spec.pattern.is_some() && spec.max_len.is_some(), "{folder} {id}: {name} has a pattern and a longest");
            }
            for more in MORE {
                let mut bad = good.clone();
                bad.insert(name.clone(), more.to_owned());
                assert!(run(&bad).is_err(), "{folder} {id}: {name} takes {more:?}");
            }
            if let Some(value) = good.get(name).filter(|_| spec.kind == TriggerParamKind::String) {
                for more in [format!("{value}\""), format!("{value}/.."), format!("{value} OR 1=1"), format!("{value}\n")] {
                    let mut bad = good.clone();
                    bad.insert(name.clone(), more.clone());
                    assert!(run(&bad).is_err(), "{folder} {id}: {name} takes {more:?}");
                }
            }
            let mut without = good.clone();
            without.remove(name);
            assert_eq!(run(&without).is_err(), spec.required, "{folder} {id}: without {name}");
        }
        let mut other = good.clone();
        other.insert("tool_name".into(), "x".into());
        assert!(run(&other).is_err(), "{folder} {id}: a parameter it does not have");
    }
}

/// Each path a manifest names is in an answer of the shape its audit
/// records: where the items are, what one is known by, what is watched and
/// what a routine may filter on.
#[test]
fn each_reads_an_answer_of_the_shape_its_audit_records() {
    for (folder, id, tool, _, _) in polled() {
        let manifest = manifest(folder);
        let trigger = trigger(&manifest, id);
        let page = answer(folder, tool);
        let read = trigger.items_path.as_deref().map_or(&page, |path| json_path(&page, path).unwrap_or_else(|| panic!("{folder} {id}: no {path}")));
        let diff = !trigger.diff_fields.is_empty();
        let item = match read {
            Value::Array(items) => {
                assert!(trigger.dedupe_key.is_some(), "{folder} {id}: a list's items are told apart");
                assert_eq!(trigger.order == TriggerOrder::NewestFirst, !diff, "{folder} {id}: every list of events here is newest first");
                &items[0]
            }
            one => {
                assert!(diff && one.is_object(), "{folder} {id}: one thing is watched for a change");
                one
            }
        };
        if let Some(key) = &trigger.dedupe_key {
            assert!(dedupe_id(item, key).is_some(), "{folder} {id}: nothing at {key}");
        }
        for field in &trigger.diff_fields {
            assert!(json_path(item, field).is_some(), "{folder} {id}: nothing at {field}");
        }
        for field in &trigger.filter_fields {
            let path = if diff { field.strip_prefix("snapshot.").or(field.strip_prefix("current.")).or(field.strip_prefix("previous.")) } else { Some(field.as_str()) };
            if let Some(path) = path {
                assert!(json_path(item, path).is_some(), "{folder} {id}: nothing to filter on at {path}");
            }
        }
        let schema = trigger.event_schema.as_ref().unwrap_or_else(|| panic!("{folder} {id} says what an event holds"));
        let of = if diff { &schema["properties"]["snapshot"] } else { schema };
        for name in of["properties"].as_object().unwrap().keys().filter(|name| !["parentItemId", "lastMessage"].contains(&name.as_str())) {
            assert!(item.get(name).is_some(), "{folder} {id}: the schema's {name} is in no answer");
        }
    }
}

/// The arguments by the names each server gives them, a parameter in its own
/// type, and one left out leaving its argument out.
#[test]
fn each_tool_is_called_with_its_own_arguments() {
    // The last day alone: an old issue that comes into the page is never told as new.
    // Linear refuses an empty filter, so one not set is left out whole.
    let select = json!({ "identifier": true, "title": true, "url": true, "status": true, "statusType": true, "priority": true, "team": true, "assignee": true, "creator": true, "project": true, "dueDate": true, "createdAt": true, "updatedAt": true });
    let issues = |by: &str, filter: Value| json!({ "view": { "type": "All" }, "filter": filter, "select": select, "orderBy": by, "orderDirection": "DESC", "limit": 50 });
    let team = "0cac8e62-5422-47a1-ac4d-cf3705e72136";
    assert_eq!(args("linear", "issues.created", &json!({})), issues("createdAt", json!({ "createdAt": { "$after": "-P1D" } })));
    assert_eq!(args("linear", "issues.created", &json!({ "team": team, "assignee": "current" })), issues("createdAt", json!({ "createdAt": { "$after": "-P1D" }, "team": { "$is": team }, "assignee": { "$is": "current" } })));
    assert_eq!(args("linear", "issues.updated", &json!({ "team": "myTeams" })), issues("updatedAt", json!({ "updatedAt": { "$after": "-P1D" }, "team": { "$is": "myTeams" } })));
    assert_eq!(args("linear", "issue.changed", &json!({ "issue": "ENG-1" })), json!({ "entities": [{ "type": "Issue", "id": "ENG-1" }], "selectByType": { "Issue": select } }));
    assert_eq!(args("linear", "issue.comment_added", &json!({ "issue": "ENG-1" })), json!({ "issues": [{ "id": "ENG-1" }], "include": ["comments"], "limit": 100 }));
    assert_eq!(args("sentry", "errors.new", &json!({ "org": "o" })), json!({ "organizationSlug": "o", "query": "is:unresolved firstSeen:-24h", "sort": "new", "period": "24h", "limit": 50 }));
    assert_eq!(args("sentry", "issue.status_changed", &json!({ "org": "o", "issue": "WEB-1" })), json!({ "organizationSlug": "o", "issueId": "WEB-1" }));
    let jira = args("jira", "issues.updated", &json!({ "site": "example.atlassian.net", "project": "PROJ" }));
    assert_eq!((&jira["cloudId"], &jira["jql"], &jira["view"]), (&json!("example.atlassian.net"), &json!("project = \"PROJ\" AND updated >= -1d ORDER BY updated DESC"), &json!("evidence")));
    assert_eq!(args("jira", "issue.changed", &json!({ "site": "example.atlassian.net", "issue": "PROJ-1" }))["jql"], json!("key = \"PROJ-1\""));
    // Stripe's one read tool reads anything: the operation is never a routine's to say.
    let stripe = args("stripe", "events.new", &json!({ "account": "acct_1ExampleAccount", "livemode": "false", "type": "payout.failed" }));
    assert_eq!(stripe, json!({ "stripe_api_operation_id": "GetEvents", "parameters": { "type": "payout.failed", "limit": 100 }, "stripe_context": "acct_1ExampleAccount", "livemode": false }));
    for trigger in &manifest("stripe").triggers {
        assert_eq!(trigger.tool_args["stripe_api_operation_id"], json!("GetEvents"), "{}", trigger.id);
    }
    assert_eq!(args("todoist", "tasks.changed", &json!({})), json!({ "objectType": "task", "limit": 100 }));
    assert_eq!(args("run-cloud", "xcode_build.status_changed", &json!({ "build": "xcb_01234567" })), json!({ "buildId": "xcb_01234567" }));
    assert_eq!(args("run-cloud", "simulators.status_changed", &json!({})), json!({ "includeEnded": true }));
    // The first message's own `message_ts`, not the `thread_ts` of Slack's Web API.
    assert_eq!(args("slack", "thread.changed", &json!({ "channel": "C0ABC12345", "thread": "1767225600.123456" })), json!({ "channel_id": "C0ABC12345", "message_ts": "1767225600.123456", "limit": 1000 }));
    assert_eq!(args("nextcloud-talk", "messages.new", &json!({ "room": "abc", "thread": "42" })), json!({ "token": "abc", "thread_id": 42, "limit": 100 }));
}

/// Linear answers in indented text, not JSON, and names a team by its id and
/// the member as `current`: what its tools took until December 2026 is refused
/// here rather than there. Its text itself goes through the engine in the
/// trigger engine's `integration_shipped_triggers.rs`.
#[test]
fn linear_is_asked_and_read_as_its_live_server_answers() {
    let manifest = manifest("linear");
    for trigger in &manifest.triggers {
        let with = if trigger.params.contains_key("issue") { json!({ "issue": "ENG-1" }) } else { json!({}) };
        let call = manifest.trigger_tool(trigger, &params(&with), None, CapabilityTier::ReadOnly).unwrap().unwrap();
        assert_eq!(call.text_format, ToolTextFormat::Indented, "{}", trigger.id);
        assert!(trigger.cursor_field.is_none(), "{}", trigger.id);
    }
    for id in ["issues.created", "issues.updated"] {
        for old in [json!({ "team": "ENG" }), json!({ "assignee": "me" })] {
            assert!(manifest.trigger_tool(trigger(&manifest, id), &params(&old), None, CapabilityTier::ReadOnly).is_err(), "{id}: {old}");
        }
    }
    // A UUID in capitals is one all the same.
    let capitals = json!({ "team": "0CAC8E62-5422-47A1-AC4D-CF3705E72136", "assignee": "0CAC8E62-5422-47A1-AC4D-CF3705E72136" });
    manifest.trigger_tool(trigger(&manifest, "issues.created"), &params(&capitals), None, CapabilityTier::ReadOnly).unwrap();
    // An issue Linear can't find is no entity: a failure, never a change.
    assert!(json!({ "entities": [] }).pointer("/entities/0").is_none() && trigger(&manifest, "issue.changed").items_path.as_deref() == Some("entities.0"));
}

/// A simulator is billed until it is let go: no poll names one, which might
/// count as using it.
#[test]
fn a_poll_never_keeps_a_simulator_running() {
    for trigger in &manifest("run-cloud").triggers {
        assert!(!["keep_simulator_alive", "get_simulator"].contains(&trigger.tool_name.as_deref().unwrap()), "{}", trigger.id);
        assert!(!trigger.tool_args.contains_key("simulatorId"), "{}", trigger.id);
    }
}

/// Health data is asked for rarely and said to be what it is; InBody's
/// failures, which come back as ordinary answers, are never read as a page.
#[test]
fn health_readings_are_polled_rarely_and_inbodys_failures_are_failures() {
    // Each audit named whole, as `manifest_of` names a manifest.
    for (folder, least, audit) in [
        ("whoop", 900, concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/whoop/AUDIT.md")),
        ("inbody", 21_600, concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/inbody/AUDIT.md")),
    ] {
        let manifest = manifest(folder);
        for trigger in &manifest.triggers {
            assert!(trigger.description.as_deref().unwrap_or_default().contains("Health data"), "{folder} {}", trigger.id);
            assert!(manifest.routine_trigger(&trigger.id, Some(least - 1), false).is_err(), "{folder} {}: never faster", trigger.id);
        }
        let audit = std::fs::read_to_string(audit).unwrap();
        assert!(audit.contains("**Health data.**"), "{folder}: its audit says who may be told");
    }
    let inbody = manifest("inbody");
    let failed = json!({ "status": "error", "message": "Rate limit exceeded. Wait a few minutes before retrying." });
    let field = trigger(&inbody, "scans.new").error_field.as_deref().unwrap();
    assert!(json_path(&failed, field).is_some() && json_path(&answer("inbody", "list_scans"), field).is_none(), "{field} is there only when it failed");
}
