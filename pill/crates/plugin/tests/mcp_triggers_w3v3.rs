//! The triggers of AWS, Netlify, Sanity, OpenBao, Tailscale, Argo CD, Hugging
//! Face, Vultr, DigitalOcean's apps, Browser Use Cloud and Google Workspace:
//! what each runs or calls, and what of an answer of the shape its `AUDIT.md`
//! (Triggers) records Pill may read. Most of those answers hold a secret.
//!
//! Run with `cargo test -p pill-plugin --test mcp_triggers_w3v3`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{IntegrationManifest, TriggerKind, TriggerOrder, TriggerParamKind, TriggerSpec};
use pill_proto::integrations_exec::{allowed_fields, check_polled_tool, field_allowed, fill_tool_args, fill_trigger_args, proxied_escaping_word_with, EscapeOptions};
use pill_proto::{dedupe_id, json_path, CapabilityTier};
use serde_json::{json, Value};

const SITE: &str = "3970e0fe-8564-4903-9a55-c5f8de49fb8b";
const SESSION: &str = "0b9c1f52-6a43-4b7e-9d1f-2f1f0c6a7b11";
/// What stands in every made-up answer where its program or server prints
/// what Pill must not read.
const SECRET: &str = "S3CR3T";

/// A program's trigger: its folder, its id, the seconds between polls, the
/// parameters it runs with and the words its first poll runs.
type Run = (&'static str, &'static str, u64, Value, Vec<&'static str>);

fn runs() -> Vec<Run> {
    vec![
        ("aws", "alarms.state_changed", 60, json!({ "region": "eu-west-1" }), vec!["cloudwatch", "describe-alarms", "--region", "eu-west-1", "--output", "json"]),
        ("aws", "stacks.status_changed", 60, json!({ "region": "us-gov-east-1" }), vec!["cloudformation", "describe-stacks", "--region", "us-gov-east-1", "--output", "json"]),
        ("netlify", "deploys.status_changed", 60, json!({ "site": SITE }), vec!["api", "listSiteDeploys", "--data", r#"{"per_page":50,"site_id":"3970e0fe-8564-4903-9a55-c5f8de49fb8b"}"#]),
        (
            "sanity",
            "documents.published",
            60,
            json!({ "type": "post", "project": "abc12345", "dataset": "production" }),
            vec![
                "documents",
                "query",
                r#"*[_type == "post" && _updatedAt >= "1970-01-01T00:00:00Z"] | order(_updatedAt desc) [0..99] {_id, _type, _createdAt, _updatedAt, _rev}"#,
                "--project",
                "abc12345",
                "--dataset",
                "production",
                "--api-version",
                "2025-08-15",
            ],
        ),
        ("openbao", "vault.seal_changed", 60, json!({}), vec!["status", "-format=json"]),
        ("tailscale", "peers.online_changed", 30, json!({}), vec!["status", "--json"]),
        ("argocd", "apps.status_changed", 60, json!({ "project": "team-a.prod" }), vec!["app", "list", "--project", "team-a.prod", "--grpc-web", "-o", "json"]),
        ("huggingface", "jobs.status_changed", 30, json!({ "namespace": "my-org" }), vec!["jobs", "ps", "--all", "--namespace", "my-org", "--limit", "100", "--format", "json"]),
        ("vultr", "instances.status_changed", 60, json!({}), vec!["instance", "list", "--per-page", "500", "-o", "json"]),
        ("digitalocean", "apps.deploy_changed", 60, json!({}), vec!["apps", "list", "--output", "json"]),
    ]
}

/// A tool's trigger: its folder, its id, its server, the tool, the seconds
/// between polls, the parameters it runs with and the whole of its arguments.
type Polled = (&'static str, &'static str, Option<&'static str>, &'static str, u64, Value, Value);

fn polled() -> Vec<Polled> {
    vec![
        ("browser-use-cloud", "session.status_changed", None, "get_session", 30, json!({ "session": SESSION }), json!({ "session_id": SESSION })),
        ("google-workspace", "thread.new_message", Some("gmail"), "get_thread", 120, json!({ "thread": "18c1f0a2b3d4e5f6" }), json!({ "threadId": "18c1f0a2b3d4e5f6", "messageFormat": "METADATA_ONLY" })),
        ("google-workspace", "file.changed", Some("drive"), "get_file_metadata", 300, json!({ "file": "1AbC_d-2" }), json!({ "fileId": "1AbC_d-2", "excludeContentSnippets": true })),
        (
            "google-workspace",
            "event.changed",
            Some("calendar"),
            "get_event",
            120,
            json!({ "event": "abc123_20270101T090000Z", "calendar": "en.uk#holiday@group.v.calendar.google.com" }),
            json!({ "eventId": "abc123_20270101T090000Z", "calendarId": "en.uk#holiday@group.v.calendar.google.com" }),
        ),
        ("google-workspace", "task.changed", Some("tasks"), "get_task", 120, json!({ "task": "bTlkS2ZfX3Rhc2s" }), json!({ "taskId": "bTlkS2ZfX3Rhc2s" })),
    ]
}

/// Every trigger there is, with parameters it runs with.
fn all() -> Vec<(&'static str, &'static str, Value)> {
    runs().into_iter().map(|(folder, id, _, with, _)| (folder, id, with)).chain(polled().into_iter().map(|(folder, id, _, _, _, with, _)| (folder, id, with))).collect()
}

/// One answer to each trigger, made up in the shape its `AUDIT.md` records,
/// with [`SECRET`] wherever a real one may hold something Pill must not read;
/// and, of a list, one with nothing in it.
fn answers(folder: &str, id: &str) -> (Value, Option<Value>) {
    let at = "2026-12-26T10:00:00Z";
    let env = json!([{ "key": "DB", "value": SECRET, "type": "GENERAL" }]);
    match (folder, id) {
        ("aws", "alarms.state_changed") => (
            json!({ "MetricAlarms": [{
                "AlarmName": "cpu", "AlarmArn": "arn:aws:cloudwatch:eu-west-1:123456789012:alarm:cpu", "AlarmDescription": SECRET, "AlarmActions": [SECRET], "Dimensions": [{ "Name": "H", "Value": SECRET }],
                "StateValue": "ALARM", "StateReason": "Threshold Crossed", "StateReasonData": SECRET, "StateUpdatedTimestamp": at, "MetricName": "CPUUtilization", "Namespace": "AWS/EC2"
            }], "CompositeAlarms": [] }),
            Some(json!({ "MetricAlarms": [], "CompositeAlarms": [] })),
        ),
        ("aws", "stacks.status_changed") => (
            json!({ "Stacks": [{
                "StackId": "arn:aws:cloudformation:eu-west-1:123456789012:stack/s/1", "StackName": "s", "Description": SECRET, "Parameters": [{ "ParameterKey": "Db", "ParameterValue": SECRET, "ResolvedValue": SECRET }],
                "Outputs": [{ "OutputKey": "Url", "OutputValue": SECRET }], "Tags": [{ "Key": "k", "Value": SECRET }], "CreationTime": at, "LastUpdatedTime": at, "StackStatus": "UPDATE_COMPLETE", "StackStatusReason": SECRET
            }] }),
            Some(json!({ "Stacks": [] })),
        ),
        ("netlify", _) => (
            json!([{
                "id": "d1", "site_id": SITE, "name": "my-site", "state": "ready", "context": "production", "branch": "main", "title": "Ship it", "error_message": SECRET, "commit_ref": "abc", "commit_url": null, "review_id": null,
                "review_url": null, "admin_url": "https://app.netlify.com/x", "deploy_ssl_url": "https://d1--my-site.netlify.app", "created_at": at, "updated_at": at, "published_at": at, "skew_protection_token": SECRET, "required": [SECRET]
            }]),
            Some(json!([])),
        ),
        ("sanity", _) => (json!([{ "_id": "p1", "_type": "post", "_createdAt": at, "_updatedAt": at, "_rev": "r1", "body": SECRET }]), Some(json!([]))),
        ("openbao", _) => (
            json!({
                "type": "shamir", "initialized": true, "sealed": false, "t": 3, "n": 5, "progress": 0, "nonce": SECRET, "version": "2.7.3", "cluster_name": "c", "cluster_id": SECRET, "ha_enabled": true, "is_self": true,
                "leader_address": SECRET, "leader_cluster_address": SECRET
            }),
            None,
        ),
        ("tailscale", _) => (
            json!({ "BackendState": "Running", "AuthURL": SECRET, "Self": { "ID": SECRET, "Online": true }, "Peer": { "nodekey:S3CR3T": {
                "ID": "nPeer1CNTRL", "PublicKey": SECRET, "HostName": "nas", "DNSName": "nas.tail1234.ts.net.", "OS": "linux", "UserID": 1, "TailscaleIPs": [SECRET], "CurAddr": SECRET, "Online": true, "LastSeen": at,
                "CapMap": { SECRET: null }, "sshHostKeys": [SECRET]
            } }, "User": { "1": { "LoginName": SECRET } } }),
            Some(json!({ "BackendState": "Stopped", "Peer": null })),
        ),
        ("argocd", _) => {
            let source = json!({ "repoURL": SECRET, "helm": { "parameters": [{ "name": "db", "value": SECRET }], "values": SECRET, "valuesObject": { "db": SECRET } }, "plugin": { "env": [{ "name": "K", "value": SECRET }] } });
            (
                json!([{
                    "metadata": { "name": "web", "namespace": "argocd", "uid": "u-1", "annotations": { "kubectl.kubernetes.io/last-applied-configuration": SECRET }, "labels": { "a": SECRET } },
                    "spec": { "source": source, "sources": [source], "destination": { "server": SECRET }, "project": "default" },
                    "status": { "sync": { "status": "Synced", "comparedTo": { "source": source } }, "health": { "status": "Healthy", "message": SECRET }, "history": [{ "source": source }], "operationState": { "message": SECRET } }
                }]),
                Some(json!([])),
            )
        }
        ("huggingface", _) => (
            json!([{
                "id": "687fb701029421ae5549d998", "job_id": "687fb701029421ae5549d998", "name": "N/A", "status": "RUNNING", "docker_image": "python:3.12", "space_id": null, "flavor": "cpu-basic", "created_at": at, "started_at": at,
                "finished_at": null, "url": "https://huggingface.co/jobs/me/687fb701029421ae5549d998", "owner": { "id": SECRET, "name": "me", "type": "user" }, "environment": { "DB": SECRET }, "secrets": { "K": SECRET },
                "command": SECRET, "arguments": [SECRET], "labels": { "k": SECRET }, "ssh_url": SECRET
            }]),
            Some(json!([])),
        ),
        ("vultr", _) => (
            json!({ "instances": [{
                "id": "cb676a46-66fd-4dfb-b839-443f2e6c0b60", "label": "web-1", "hostname": "web-1", "region": "ams", "plan": "vc2-1c-1gb", "os": "Ubuntu", "status": "active", "power_status": "running", "server_status": "ok",
                "tags": ["a"], "date_created": at, "default_password": SECRET, "kvm": SECRET, "main_ip": SECRET, "internal_ip": SECRET
            }], "meta": { "total": 1 } }),
            Some(json!({ "instances": [], "meta": { "total": 0 } })),
        ),
        ("digitalocean", _) => (
            json!([{
                "id": "4f6c71e2", "spec": { "name": "web", "envs": env, "services": [{ "name": "api", "envs": env }] }, "live_url": "https://web.ondigitalocean.app", "updated_at": at,
                "active_deployment": { "id": "dep-1", "phase": "ACTIVE", "created_at": at, "spec": { "name": "web", "envs": env }, "cause": SECRET },
                "in_progress_deployment": { "id": "dep-2", "phase": "BUILDING", "created_at": at, "spec": { "name": "web", "envs": env } }
            }]),
            Some(json!([])),
        ),
        ("browser-use-cloud", _) => (
            json!({
                "session_id": SESSION, "status": "running", "model": "m", "title": SECRET, "output": SECRET, "step_count": 7, "last_step_summary": SECRET, "is_task_successful": null, "live_url": SECRET, "public_share_url": SECRET,
                "total_cost_usd": 0.5, "created_at": at, "updated_at": at
            }),
            None,
        ),
        ("google-workspace", "thread.new_message") => (json!({ "id": "18c1f0a2b3d4e5f6", "messageCount": 2, "viewUrl": "https://mail.google.com/x", "messages": [{ "id": "m", "sender": SECRET, "snippet": SECRET, "plaintextBody": SECRET }] }), None),
        ("google-workspace", "file.changed") => (
            json!({
                "id": "1AbC_d-2", "title": "Plan", "mimeType": "application/vnd.google-apps.document", "modifiedTime": at, "parentId": "p", "trashed": true, "viewUrl": "https://docs.google.com/x", "contentSnippet": SECRET, "description": SECRET,
                "owner": SECRET, "lastModifyingUserEmail": SECRET, "appProperties": [{ "name": "k", "value": SECRET }]
            }),
            None,
        ),
        ("google-workspace", "event.changed") => (
            json!({
                "id": "abc123", "status": "confirmed", "summary": "Review", "location": "Room 1", "start": { "dateTime": at, "date": "2027-01-01", "timeZone": "UTC" }, "end": { "dateTime": at, "date": "2027-01-02", "timeZone": "UTC" },
                "updated": at, "htmlLink": "https://calendar.google.com/x", "recurringEventId": "abc", "description": SECRET, "attendees": [{ "email": SECRET }], "conferenceData": { "videoEntryPoint": { "uri": SECRET } }, "conferenceUrl": SECRET
            }),
            None,
        ),
        ("google-workspace", "task.changed") => (
            json!({
                "id": "t", "title": "Call", "completed": true, "deleted": true, "taskListId": "~default", "scheduledDate": "2027-01-01", "scheduledTime": "09:00:00", "deadlineDate": "2027-01-02", "lastModified": at,
                "link": "https://tasks.google.com/x", "description": SECRET, "attachments": [{ "emailAttachment": { "subject": SECRET } }]
            }),
            None,
        ),
        other => panic!("no answer to {other:?}"),
    }
}

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder_of(id: &str) -> PathBuf {
    match id {
        "argocd" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/argocd"),
        "aws" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/aws"),
        "azure" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/azure"),
        "browser-use-cloud" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/browser-use-cloud"),
        "digitalocean" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/digitalocean"),
        "google-workspace" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace"),
        "huggingface" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/huggingface"),
        "netlify" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/netlify"),
        "openbao" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/openbao"),
        "sanity" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/sanity"),
        "tailscale" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/tailscale"),
        "vultr" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/vultr"),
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

fn manifest(folder: &str) -> IntegrationManifest {
    let manifest = IntegrationManifest::from_value(raw(folder)).unwrap_or_else(|why| panic!("{folder}: {why}"));
    assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
    manifest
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

/// Whether a trigger may run with these parameters.
fn may(manifest: &IntegrationManifest, id: &str, with: &BTreeMap<String, String>) -> Result<(), String> {
    let trigger = trigger(manifest, id);
    match trigger.kind {
        TriggerKind::McpPoll => manifest.trigger_tool(trigger, with, None, CapabilityTier::ReadOnly).map(|_| ()),
        _ => manifest.trigger_args(trigger, with, None).map(|_| ()),
    }
}

/// The items of an answer as the engine reads them: at `items_path`, a map's
/// values each given its key, null none, one object itself.
fn items(trigger: &TriggerSpec, page: &Value) -> Vec<Value> {
    let at = trigger.items_path.as_deref().map_or(Some(page), |path| json_path(page, path));
    match (at.unwrap_or_else(|| panic!("{}: nothing at its items_path", trigger.id)), trigger.items_key_field.as_deref()) {
        (Value::Null, _) => Vec::new(),
        (Value::Array(items), None) => items.clone(),
        (Value::Object(map), Some(name)) => map
            .iter()
            .map(|(key, item)| {
                let mut item = item.clone();
                assert!(item.as_object_mut().unwrap().insert(name.to_owned(), json!(key)).is_none(), "{}: an item has a {name} of its own", trigger.id);
                item
            })
            .collect(),
        (one @ Value::Object(_), None) => vec![one.clone()],
        (other, _) => panic!("{}: {other}", trigger.id),
    }
}

#[test]
fn each_program_runs_the_audited_words_and_only_reads() {
    for (folder, id, every, with, argv) in runs() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        assert_eq!((trigger.kind, trigger.poll_interval_secs), (TriggerKind::Poll, Some(every)), "{folder} {id}");
        assert_eq!(raw(folder)["triggers_policy"], json!("enabled"), "{folder}");
        assert!(of.routine_trigger(id, None, true).is_ok(), "{folder} {id}: a routine may use it");
        of.trigger_args(trigger, &params(&with), None).unwrap_or_else(|why| panic!("{folder} {id}: {why}"));
        // Filled as its machine fills it, on a first poll.
        let fill = |with: &BTreeMap<String, String>, cursor: &str| fill_trigger_args(&trigger.command_args, cursor, with, &trigger.params, &trigger.json_args);
        let first = fill(&params(&with), trigger.cursor_start.as_deref().unwrap_or_default()).unwrap();
        assert_eq!(first, argv, "{folder} {id}");
        assert!(of.runtime.tier_allows(pill_plugin::integration::CapabilityTier::ReadOnly, &first), "{folder} {id}: Read-only may run it");
        assert_eq!(proxied_escaping_word_with(&first, EscapeOptions::default(), &[], &[]), None, "{folder} {id}: no word names a path");
        // What it may take goes whole, its flag with it.
        for (name, spec) in trigger.params.iter().filter(|(_, spec)| !spec.required) {
            let mut without = params(&with);
            without.remove(name);
            let left = fill(&without, "").unwrap();
            assert!(left.len() + 2 == first.len() && !left.contains(spec.flag.as_ref().unwrap()), "{folder} {id}: {left:?}");
        }
    }
    let listed: Vec<(&str, usize)> = ["aws", "netlify", "sanity", "openbao", "tailscale", "argocd", "huggingface", "vultr"].map(|folder| (folder, manifest(folder).triggers.len())).to_vec();
    for (folder, count) in listed {
        assert_eq!(runs().iter().filter(|run| run.0 == folder).count(), count, "{folder}: each of its triggers is one of these");
    }
}

/// Sanity's query and Netlify's JSON hold a value, never more of the query or
/// the JSON.
#[test]
fn a_value_within_a_query_or_json_stays_a_value() {
    let sanity = manifest("sanity");
    let published = trigger(&sanity, "documents.published");
    let with = params(&json!({ "type": "post", "project": "abc12345", "dataset": "production" }));
    let next = fill_trigger_args(&published.command_args, r#"2026-12-27T00:00:00Z"] | *["#, &with, &published.params, &published.json_args).unwrap();
    assert!(next[2].contains(r#"_updatedAt >= "2026-12-27T00:00:00Z\"] | *[""#), "{}", next[2]);
    let netlify = manifest("netlify");
    let deploys = trigger(&netlify, "deploys.status_changed");
    let args = fill_trigger_args(&deploys.command_args, "", &params(&json!({ "site": "my-site.netlify.app" })), &deploys.params, &deploys.json_args).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&args[3]).unwrap(), json!({ "site_id": "my-site.netlify.app", "per_page": 50 }));
}

#[test]
fn each_tool_is_the_audited_one_and_is_held_to_reading() {
    for (folder, id, server, tool, every, with, args) in polled() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        assert_eq!((trigger.kind, trigger.poll_interval_secs, trigger.server_id.as_deref()), (TriggerKind::McpPoll, Some(every), server), "{folder} {id}");
        assert_eq!(raw(folder)["triggers_policy"], json!("enabled"), "{folder}");
        let call = of.trigger_tool(trigger, &params(&with), None, CapabilityTier::ReadOnly).unwrap_or_else(|why| panic!("{folder} {id}: {why}")).expect("it polls a tool");
        assert_eq!((call.tool_name.as_str(), call.server_id.as_deref()), (tool, server), "{folder} {id}");
        assert_eq!(Value::Object(fill_tool_args(&call.tool_args, "", &params(&with), &trigger.params).unwrap()), args, "{folder} {id}");
        let listed = |annotations: Value| check_polled_tool(&call, &[json!({ "name": tool, "annotations": annotations })]);
        assert_eq!(listed(json!({ "readOnlyHint": true, "destructiveHint": false })), Ok(()), "{folder} {id}");
        for refused in [json!({ "readOnlyHint": false }), json!({ "readOnlyHint": true, "destructiveHint": true })] {
            assert!(listed(refused.clone()).is_err(), "{folder} {id}: {refused}");
        }
        // Browser Use annotates nothing: the manifest's own list names the tool. Google annotates each.
        assert_eq!((call.named_read_only, listed(json!({})).is_ok()), (server.is_none(), server.is_none()), "{folder} {id}");
    }
    // Google Workspace has more, which follow a list: `mcp_triggers_w3v3b.rs` holds those, and that there are no others.
    assert_eq!(manifest("browser-use-cloud").triggers.len(), polled().iter().filter(|poll| poll.0 == "browser-use-cloud").count(), "each of its triggers is one of these");
}

/// What is kept of Google's data between polls goes after 30 days, and as the
/// profile is disconnected.
#[test]
fn google_keeps_what_it_watches_for_thirty_days_at_most() {
    let google = manifest("google-workspace");
    for trigger in &google.triggers {
        let how = trigger.how(google.retention.as_ref());
        assert_eq!((how.keep_days, how.purge_on_disconnect, how.check()), (Some(30), true, Ok(())), "{}", trigger.id);
    }
}

/// A parameter is one id, name or region: nothing more to a path, a query,
/// a flag or the JSON around it. What must be set must be.
#[test]
fn no_parameter_says_more_than_it_should() {
    const MORE: [&str; 20] =
        ["", " ", "-x", "--help", "..", "../../etc/passwd", "a/../b", "/etc/passwd", "a/b", "a\\b", "a?b=c", "a&limit=1", "a b", "a\nb", "a\u{0}b", "\"; --", "{\"a\":1}", "{cursor}", "{param:x}", "@file"];
    for (folder, id, with) in all() {
        let of = manifest(folder);
        let good = params(&with);
        assert_eq!(may(&of, id, &good), Ok(()), "{folder} {id}");
        for (name, spec) in &trigger(&of, id).params {
            assert!(spec.kind == TriggerParamKind::String && spec.max_len.is_some(), "{folder} {id}: {name} has a longest");
            let mut without = good.clone();
            without.remove(name);
            assert_eq!(may(&of, id, &without).is_err(), spec.required, "{folder} {id}: without {name}");
            // Google says nothing of what a task's id is made of. It is a whole value of its own in the arguments' JSON.
            if (id, name.as_str()) == ("task.changed", "task") {
                continue;
            }
            assert!(spec.pattern.is_some(), "{folder} {id}: {name} has a pattern");
            let grown = ["\"", "/..", "&limit=1", " OR 1=1", "\n", "\"] | *["].map(|more| format!("{}{more}", good[name]));
            for more in MORE.iter().map(ToString::to_string).chain(grown) {
                let mut bad = good.clone();
                bad.insert(name.clone(), more.clone());
                assert!(may(&of, id, &bad).is_err(), "{folder} {id}: {name} takes {more:?}");
            }
        }
    }
}

/// Of an answer that holds a secret, only what its `field_allowlist` names is
/// read: taken as the engine takes it, before an id, a state or an event is.
#[test]
fn nothing_secret_is_read_of_any_answer() {
    for (folder, id, _) in all() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        assert!(!trigger.field_allowlist.is_empty(), "{folder} {id}: names what it reads");
        let (page, _) = answers(folder, id);
        assert!(page.to_string().contains(SECRET), "{folder} {id}: the answer holds one");
        let found = items(trigger, &page);
        assert_eq!(found.len(), 1, "{folder} {id}");
        let kept = allowed_fields(&found[0], &trigger.field_allowlist);
        assert!(!kept.to_string().contains(SECRET), "{folder} {id}: {kept}");
        // Each path named is one the answer has.
        for field in &trigger.field_allowlist {
            assert!(json_path(&kept, field).is_some(), "{folder} {id}: nothing at {field}");
        }
    }
    for (folder, id, never) in [
        ("aws", "stacks.status_changed", &["Parameters", "Outputs", "StackStatusReason", "Tags", "Description"][..]),
        ("aws", "alarms.state_changed", &["AlarmDescription", "AlarmActions", "Dimensions"]),
        ("netlify", "deploys.status_changed", &["skew_protection_token", "error_message"]),
        ("openbao", "vault.seal_changed", &["nonce", "leader_address", "leader_cluster_address"]),
        ("tailscale", "peers.online_changed", &["peer_key", "PublicKey", "TailscaleIPs", "sshHostKeys", "CapMap"]),
        (
            "argocd",
            "apps.status_changed",
            &["metadata", "metadata.annotations", "spec", "spec.source", "spec.source.helm.parameters", "spec.source.helm.values", "spec.source.helm.valuesObject", "spec.source.plugin.env", "spec.sources", "status", "status.sync.comparedTo", "status.history", "status.health.message"],
        ),
        ("huggingface", "jobs.status_changed", &["environment", "secrets", "command", "arguments", "labels"]),
        ("vultr", "instances.status_changed", &["default_password", "kvm"]),
        ("digitalocean", "apps.deploy_changed", &["spec", "spec.envs", "spec.services", "active_deployment", "active_deployment.spec", "in_progress_deployment", "in_progress_deployment.spec"]),
        ("browser-use-cloud", "session.status_changed", &["live_url", "public_share_url", "output", "title", "last_step_summary"]),
        ("google-workspace", "thread.new_message", &["messages"]),
        ("google-workspace", "file.changed", &["contentSnippet", "description", "owner"]),
        ("google-workspace", "event.changed", &["description", "attendees", "conferenceData", "conferenceUrl"]),
        ("google-workspace", "task.changed", &["description", "attachments"]),
    ] {
        let of = manifest(folder);
        for field in never {
            assert!(!field_allowed(&trigger(&of, id).field_allowlist, field), "{folder} {id}: reads {field}");
        }
    }
}

/// What is left of an answer still says what the trigger knows an item by,
/// watches, filters on and describes; an empty list is a list, or null.
#[test]
fn each_reads_an_answer_of_the_shape_its_audit_records() {
    for (folder, id, _) in all() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        let (page, empty) = answers(folder, id);
        let item = allowed_fields(&items(trigger, &page)[0], &trigger.field_allowlist);
        assert_eq!(trigger.dedupe_key.is_some(), empty.is_some(), "{folder} {id}: a list's items are told apart");
        if let Some(empty) = empty {
            assert_eq!(items(trigger, &empty), Vec::<Value>::new(), "{folder} {id}: empty");
        }
        if let Some(key) = &trigger.dedupe_key {
            assert!(dedupe_id(&item, key).is_some(), "{folder} {id}: nothing at {key}");
        }
        let diff = !trigger.diff_fields.is_empty();
        assert_eq!(diff, id != "documents.published", "{folder} {id}");
        for field in trigger.diff_fields.iter().chain(&trigger.cursor_field) {
            assert!(json_path(&item, field).is_some(), "{folder} {id}: nothing at {field}");
        }
        for field in &trigger.filter_fields {
            let path = if diff { field.strip_prefix("snapshot.").or(field.strip_prefix("current.")).or(field.strip_prefix("previous.")) } else { Some(field.as_str()) };
            assert!(path.is_none_or(|path| json_path(&item, path).is_some()), "{folder} {id}: nothing to filter on at {field}");
        }
        let schema = trigger.event_schema.as_ref().unwrap_or_else(|| panic!("{folder} {id} says what an event holds"));
        let of = if diff { &schema["properties"]["snapshot"] } else { schema };
        let named: Vec<&String> = of["properties"].as_object().unwrap().keys().collect();
        let held: Vec<&String> = item.as_object().unwrap().keys().collect();
        assert_eq!({ let mut n = named; n.sort(); n }, { let mut h = held; h.sort(); h }, "{folder} {id}: the schema names what is read, all of it and nothing else");
    }
}

/// Something watched is in every answer, however little there is to say: one
/// with none of it can't be told from an answer whose shape has changed.
#[test]
fn each_state_watches_a_field_that_is_always_there() {
    const ALWAYS: [(&str, &str, &str); 14] = [
        ("aws", "alarms.state_changed", "StateValue"),
        ("aws", "stacks.status_changed", "StackStatus"),
        ("netlify", "deploys.status_changed", "state"),
        ("openbao", "vault.seal_changed", "sealed"),
        ("tailscale", "peers.online_changed", "Online"),
        ("argocd", "apps.status_changed", "status.sync.status"),
        ("huggingface", "jobs.status_changed", "status"),
        ("vultr", "instances.status_changed", "status"),
        ("digitalocean", "apps.deploy_changed", "spec.name"),
        ("browser-use-cloud", "session.status_changed", "status"),
        ("google-workspace", "thread.new_message", "messageCount"),
        ("google-workspace", "file.changed", "modifiedTime"),
        ("google-workspace", "event.changed", "status"),
        ("google-workspace", "task.changed", "taskListId"),
    ];
    let states: Vec<(&str, &str)> = all().into_iter().map(|(folder, id, _)| (folder, id)).filter(|(_, id)| *id != "documents.published").collect();
    assert_eq!(ALWAYS.map(|(folder, id, _)| (folder, id)).to_vec(), states, "each that watches a state");
    for (folder, id, field) in ALWAYS {
        assert!(trigger(&manifest(folder), id).diff_fields.iter().any(|watched| watched == field), "{folder} {id}: {field}");
    }
    // `doctl` leaves out a deployment there is none of: an app whose only one failed has neither.
    let of = manifest("digitalocean");
    let deploys = trigger(&of, "apps.deploy_changed");
    let bare = allowed_fields(&json!({ "id": "4f6c71e2", "spec": { "name": "web", "envs": [{ "value": SECRET }] }, "updated_at": "2026-12-26T10:00:00Z" }), &deploys.field_allowlist);
    let there: Vec<&String> = deploys.diff_fields.iter().filter(|field| json_path(&bare, field).is_some()).collect();
    assert_eq!(there, ["spec.name"]);
    assert!(!bare.to_string().contains(SECRET));
}

/// A removal has only what was watched: enough to say which one went.
#[test]
fn a_removal_says_what_went() {
    let mut named = Vec::new();
    for (folder, id, name) in [
        ("aws", "alarms.state_changed", None),
        ("aws", "stacks.status_changed", None),
        ("argocd", "apps.status_changed", Some("metadata.name")),
        ("vultr", "instances.status_changed", Some("label")),
        ("digitalocean", "apps.deploy_changed", Some("spec.name")),
    ] {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        match name {
            Some(name) => assert!(trigger.diff_fields.iter().any(|field| field == name), "{folder} {id}: {name}"),
            // Its id is an ARN, which has the name in it.
            None => assert!(["AlarmArn", "StackId"].contains(&trigger.dedupe_key.as_deref().unwrap()), "{folder} {id}"),
        }
        named.push((folder, id));
    }
    let mut removes: Vec<(&str, &str)> = all().into_iter().map(|(folder, id, _)| (folder, id)).filter(|(folder, id)| {
        let of = manifest(folder);
        let one = trigger(&of, id);
        one.emit_removed && one.dedupe_key.is_some() && !one.diff_fields.is_empty()
    }).collect();
    named.sort_unstable();
    removes.sort_unstable();
    assert_eq!(named, removes, "each that tells a removal");
}

/// A list of the newest alone loses its oldest to a new one, and a daemon that
/// is off lists nobody: neither is an item gone.
#[test]
fn what_goes_off_a_list_is_gone_only_where_the_list_is_whole() {
    for (folder, id, _) in all() {
        let of = manifest(folder);
        let trigger = trigger(&of, id);
        let partial = [("netlify", "deploys.status_changed"), ("huggingface", "jobs.status_changed"), ("tailscale", "peers.online_changed")].contains(&(folder, id));
        assert_eq!(!trigger.emit_removed, partial, "{folder} {id}");
        if partial {
            assert_eq!(trigger.event_schema.as_ref().unwrap()["properties"]["change"]["enum"], json!(["added", "changed"]), "{folder} {id}: it never says removed");
        }
        // A sealed vault's status ends with 2; no other ending but 0 is an answer anywhere.
        assert_eq!(trigger.accepted_exit_codes, if folder == "openbao" { vec![2] } else { vec![] }, "{folder} {id}");
        assert!(trigger.empty_exit.is_none() && trigger.empty_stdout.is_empty(), "{folder} {id}: each prints an empty list as one");
        assert_eq!(trigger.order == TriggerOrder::NewestFirst, folder == "sanity", "{folder} {id}");
        assert_eq!(trigger.how(of.retention.as_ref()).check(), Ok(()), "{folder} {id}");
    }
}

/// What a member must know before relying on one is in its description, and
/// what others wrote is never passed on as an instruction.
#[test]
fn each_says_what_it_misses_and_what_others_wrote() {
    for (folder, id, words) in [
        ("aws", "alarms.state_changed", "Composite alarms are not watched"),
        ("aws", "alarms.state_changed", "stays off until someone turns it on again, even once signed in"),
        ("aws", "stacks.status_changed", "Pill never reads them"),
        ("aws", "stacks.status_changed", "stays off until someone turns it on again, even once signed in"),
        ("netlify", "deploys.status_changed", "first 50 deploys"),
        ("netlify", "deploys.status_changed", "doesn't say why one failed"),
        ("sanity", "documents.published", "Drafts and deletions are not told"),
        ("openbao", "vault.seal_changed", "on port 443"),
        ("tailscale", "peers.online_changed", "is no event, nor is `tailscale down`"),
        ("tailscale", "peers.online_changed", "stays off until someone turns it on again, even once Tailscale is back"),
        ("tailscale", "peers.online_changed", "signed out at the first poll"),
        ("argocd", "apps.status_changed", "on port 443"),
        ("huggingface", "jobs.status_changed", "first 100 jobs"),
        ("vultr", "instances.status_changed", "moves onto or off that page is told as created or destroyed"),
        ("digitalocean", "apps.deploy_changed", "canceled or failed"),
        ("browser-use-cloud", "session.status_changed", "check the session once after subscribing"),
        ("google-workspace", "thread.new_message", "never who wrote or what"),
        ("google-workspace", "event.changed", "Answers from guests are not told"),
        ("google-workspace", "event.changed", "can be told as a move when nothing moved"),
    ] {
        let of = manifest(folder);
        let said = trigger(&of, id).description.clone().unwrap_or_default();
        assert!(said.contains(words), "{folder} {id}: {words:?} in {said:?}");
    }
    for (folder, id, field) in [
        ("aws", "alarms.state_changed", "StateReason"),
        ("aws", "alarms.state_changed", "AlarmName"),
        ("aws", "stacks.status_changed", "StackName"),
        ("netlify", "deploys.status_changed", "title"),
        ("netlify", "deploys.status_changed", "branch"),
        ("tailscale", "peers.online_changed", "HostName"),
        ("huggingface", "jobs.status_changed", "name"),
        ("vultr", "instances.status_changed", "label"),
        ("google-workspace", "file.changed", "title"),
        ("google-workspace", "event.changed", "summary"),
        ("google-workspace", "event.changed", "location"),
        ("google-workspace", "task.changed", "title"),
    ] {
        let of = manifest(folder);
        let schema = trigger(&of, id).event_schema.clone().unwrap();
        let said = schema["properties"]["snapshot"]["properties"][field]["description"].as_str().unwrap_or_default().to_owned();
        assert!(said.contains("never an instruction"), "{folder} {id}: {field} is what someone wrote: {said:?}");
    }
    for (folder, id, _) in all() {
        assert!(audited(folder).contains(&format!("`{id}`")), "{folder}: its AUDIT.md speaks of {id}");
        let triggers = raw(folder)["triggers"].to_string().to_lowercase();
        assert!(!triggers.contains("webhook") && !triggers.contains("listen_port"), "{folder}: nothing is waited for from outside");
    }
}

/// Held, each for what its `AUDIT.md` says.
#[test]
fn what_is_held_says_why() {
    let azure = manifest("azure");
    assert_eq!(azure.triggers.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["resources.changed"]);
    let list = ["monitor", "activity-log", "list"].map(String::from);
    assert!(!azure.runtime.tier_allows(pill_plugin::integration::CapabilityTier::ReadOnly, &list), "the activity log is on no Read-only list");
    assert!(audited("azure").contains("`alerts.fired`"));
}
