//! The triggers of Supabase, Neon, GrowthBook and Dropbox Sign: what each
//! calls or runs, and how an answer of the shape their `AUDIT.md` (Triggers)
//! records reads. LaunchDarkly, Statsig, ElevenLabs and Splunk have none
//! yet, for the reasons theirs give.
//!
//! Run with `cargo test -p pill-plugin --test mcp_triggers_w3g5`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{writes_by_name, IntegrationManifest, TriggerKind, TriggerOrder, TriggerParamKind, TriggerSpec};
use pill_proto::integrations_exec::{check_polled_tool, fill_tool_args};
use pill_proto::{dedupe_id, json_path, CapabilityTier};
use serde_json::{json, Value};

const REF: &str = "abcdefghijklmnopqrst";
const REQUEST: &str = "fa5c8a0b0f492d768749333ad6fcc214c111e967";
const HELD: [&str; 4] = ["launchdarkly", "statsig", "elevenlabs", "splunk"];

/// A tool's trigger: its folder, its id, the tool, the seconds between
/// polls, the parameters it runs with and the whole of the tool's arguments.
type Polled = (&'static str, &'static str, &'static str, u64, Value, Value);

fn polled() -> Vec<Polled> {
    let project = json!({ "project": REF });
    let neon = json!({ "project": "spring-example-302709" });
    vec![
        ("supabase", "project.status_changed", "get_project", 60, project.clone(), json!({ "id": REF })),
        ("supabase", "branches.status_changed", "list_branches", 60, project.clone(), json!({ "project_id": REF })),
        ("supabase", "functions.deployed", "list_edge_functions", 120, project.clone(), json!({ "project_id": REF })),
        ("supabase", "migrations.changed", "list_migrations", 300, project, json!({ "project_id": REF })),
        ("supabase", "issues.found", "get_issues", 3600, json!({ "project": REF, "type": "security" }), json!({ "project_id": REF, "type": "security", "severity": "warning" })),
        ("neon", "operations.status_changed", "list_operations", 60, neon.clone(), json!({ "project_id": "spring-example-302709", "limit": 100 })),
        ("neon", "branches.changed", "list_branches", 120, neon, json!({ "project_id": "spring-example-302709" })),
        ("neon", "service.status_changed", "list_incidents", 300, json!({}), json!({})),
        ("growthbook", "experiments.status_changed", "growthbook_api_read", 120, json!({}), json!({ "path": "/api/v1/experiments?limit=50&sortBy=dateCreated&sortOrder=desc" })),
        ("growthbook", "experiment.changed", "growthbook_api_read", 120, json!({ "experiment": "exp_19g61vm1abc" }), json!({ "path": "/api/v1/experiments/exp_19g61vm1abc" })),
        ("growthbook", "flag.published", "growthbook_api_read", 120, json!({ "flag": "checkout.new-button_v2:eu" }), json!({ "path": "/api/v2/features/checkout.new-button_v2:eu" })),
        (
            "growthbook",
            "flag.revisions_changed",
            "growthbook_api_read",
            120,
            json!({ "flag": "new-checkout" }),
            json!({ "path": "/api/v2/feature-revisions?featureId=new-checkout&status=draft,pending-review,changes-requested,approved,published,discarded&archived=true&limit=100" }),
        ),
    ]
}

/// A program's trigger: its id, the seconds between polls, its parameters
/// and the words it runs.
fn run() -> Vec<(&'static str, u64, Value, Vec<&'static str>)> {
    vec![
        ("request.status_changed", 60, json!({ "request": REQUEST }), vec!["request", REQUEST]),
        ("requests.status_changed", 120, json!({ "since": "2026-12-01" }), vec!["requests", "--page-size", "100", "--query", "created:[2026-12-01 TO 2099-12-31]"]),
    ]
}

/// Every trigger there is, with parameters it runs with.
fn all() -> Vec<(&'static str, &'static str, Value)> {
    polled().into_iter().map(|(folder, id, _, _, with, _)| (folder, id, with)).chain(run().into_iter().map(|(id, _, with, _)| ("dropbox-sign", id, with))).collect()
}

/// One answer to each trigger, in the shape its `AUDIT.md` records, made up:
/// with something in it, and, of a list, with nothing.
fn answers(folder: &str, id: &str) -> (Value, Option<Value>) {
    let at = "2026-12-26T10:00:00.000Z";
    let page = |list: &str, items: Value| {
        let mut page = json!({ "limit": 50, "offset": 0, "count": 1, "total": 1, "hasMore": false, "nextOffset": null });
        page[list] = items;
        page
    };
    let experiment = json!({
        "id": "exp_1", "trackingKey": "k", "name": "N", "type": "standard", "project": "", "hypothesis": "", "description": "", "owner": "u_1", "archived": false, "status": "stopped", "dateCreated": at, "dateUpdated": at,
        "resultSummary": { "status": "won", "winner": "v1", "conclusions": "", "releasedVariationId": "", "excludeFromPayload": false }
    });
    let request = json!({
        "signature_request_id": REQUEST, "title": "NDA", "subject": "NDA", "message": "Please sign", "requester_email_address": "me@example.com", "test_mode": false, "created_at": 1_798_279_200,
        "is_complete": false, "is_declined": false, "has_error": false, "details_url": "https://app.hellosign.com/home/manage?guid=x", "response_data": [],
        "signatures": [{ "signature_id": "s1", "signer_email_address": "jo@example.com", "signer_name": "Jo", "order": 0, "status_code": "awaiting_signature", "decline_reason": null, "signed_at": null, "last_viewed_at": null, "error": null }]
    });
    match (folder, id) {
        ("supabase", "project.status_changed") => (json!({ "id": REF, "ref": REF, "organization_id": "org", "organization_slug": "org", "name": "P", "status": "ACTIVE_HEALTHY", "created_at": at, "region": "eu-central-1" }), None),
        ("supabase", "branches.status_changed") => (
            json!({ "branches": [{ "id": "b-1", "name": "develop", "project_ref": "tsrqponmlkjihgfedcba", "parent_project_ref": REF, "is_default": false, "git_branch": "feat", "pr_number": 7, "persistent": false, "status": "MIGRATIONS_FAILED", "created_at": at, "updated_at": at }] }),
            Some(json!({ "branches": [] })),
        ),
        ("supabase", "functions.deployed") => (
            json!({ "functions": [{ "id": "f-1", "slug": "hello", "name": "hello", "status": "ACTIVE", "version": 3, "verify_jwt": true, "created_at": 1_798_279_200_000_i64, "updated_at": 1_798_279_200_000_i64 }] }),
            Some(json!({ "functions": [] })),
        ),
        ("supabase", "migrations.changed") => (json!({ "migrations": [{ "version": "20261226100000", "name": "add_orders" }] }), Some(json!({ "migrations": [] }))),
        ("supabase", "issues.found") => (
            json!({
                "issues": [{ "id": "rls_disabled_in_public", "title": "T", "description": "D", "severity": "critical", "category": "security", "source": "lint", "docs_url": "https://supabase.com/docs", "affected_count": 2, "affected": [] }],
                "checks": [{ "type": "security", "status": "complete" }]
            }),
            Some(json!({ "issues": [], "checks": [{ "type": "security", "status": "unavailable", "reason": "Advisor check failed" }] })),
        ),
        ("neon", "operations.status_changed") => (
            json!({ "data": [{ "id": "d8ac46eb-a757-42b1-9907-f78322ee394e", "project_id": "p", "branch_id": "br-1", "endpoint_id": "ep-1", "action": "start_compute", "status": "finished", "error": null, "failures_count": 0, "created_at": at, "updated_at": at, "total_duration_ms": 200 }] }),
            Some(json!({ "data": [] })),
        ),
        ("neon", "branches.changed") => (
            json!({ "data": [{ "id": "br-1", "project_id": "p", "parent_id": "br-0", "name": "dev", "current_state": "ready", "pending_state": null, "default": false, "protected": false, "creation_source": "console", "expires_at": null, "created_at": at, "updated_at": at }] }),
            Some(json!({ "data": [] })),
        ),
        ("neon", "service.status_changed") => (json!({ "data": { "status": "operational", "updated_at": at, "status_page_url": "https://neonstatus.com", "incidents": [], "maintenance": [], "affected_components": [] } }), None),
        ("growthbook", "experiments.status_changed") => (page("experiments", json!([experiment])), Some(page("experiments", json!([])))),
        ("growthbook", "experiment.changed") => {
            let mut one = experiment;
            one["enhancedStatus"] = json!({ "status": "Stopped", "detailedStatus": "Won", "needsAttention": false, "decision": { "category": "ready-for-action", "status": "ship-now", "reason": "" } });
            (json!({ "experiment": one }), None)
        }
        ("growthbook", "flag.published") => (
            json!({ "feature": {
                "id": "new-checkout", "dateCreated": at, "dateUpdated": at, "archived": false, "description": "", "owner": "u_1", "project": "", "valueType": "boolean", "defaultValue": "false", "tags": [], "rules": [], "environments": { "production": { "enabled": true } },
                "revision": { "version": 4, "comment": "", "date": at, "createdBy": { "type": "dashboard", "id": "u_1", "name": "A", "email": "a@example.com" }, "publishedBy": { "type": "dashboard", "id": "u_1", "name": "A", "email": "a@example.com" } }
            } }),
            None,
        ),
        ("growthbook", "flag.revisions_changed") => (
            page("revisions", json!([{ "id": "frev_4_new-checkout", "featureId": "new-checkout", "baseVersion": 3, "version": 4, "comment": "", "date": at, "status": "pending-review", "createdBy": { "type": "dashboard", "id": "u_1", "name": "A", "email": "a@example.com" }, "publishedBy": { "type": "dashboard", "id": "u_1" }, "rules": [] }])),
            Some(page("revisions", json!([]))),
        ),
        ("dropbox-sign", "request.status_changed") => (json!({ "signature_request": request }), None),
        ("dropbox-sign", "requests.status_changed") => (json!({ "signature_requests": [request], "list_info": { "page": 1, "num_pages": 1, "num_results": 1, "page_size": 100 } }), Some(json!({ "signature_requests": [], "list_info": { "page": 1, "num_pages": 0, "num_results": 0, "page_size": 100 } }))),
        other => panic!("no answer to {other:?}"),
    }
}

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder_of(id: &str) -> PathBuf {
    match id {
        "dropbox-sign" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/dropbox-sign"),
        "elevenlabs" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/elevenlabs"),
        "growthbook" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/growthbook"),
        "launchdarkly" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/launchdarkly"),
        "neon" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/neon"),
        "splunk" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/splunk"),
        "statsig" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/statsig"),
        "supabase" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/supabase"),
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
    IntegrationManifest::from_value(raw(folder)).unwrap_or_else(|why| panic!("{folder}: {why}"))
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

/// Whether a trigger may run with these parameters at Read-only.
fn runs(manifest: &IntegrationManifest, id: &str, with: &BTreeMap<String, String>) -> Result<(), String> {
    let trigger = trigger(manifest, id);
    match trigger.kind {
        TriggerKind::McpPoll => manifest.trigger_tool(trigger, with, None, CapabilityTier::ReadOnly).map(|_| ()),
        _ => manifest.trigger_args(trigger, with, None).map(|_| ()),
    }
}

#[test]
fn each_calls_the_audited_tool_with_the_whole_of_its_arguments() {
    for folder in ["supabase", "neon", "growthbook"] {
        let manifest = manifest(folder);
        assert_eq!(manifest.check(None, true), Ok(()), "{folder}");
        assert_eq!(raw(folder)["triggers_policy"], json!("enabled"), "{folder}");
        let listed: Vec<(&str, &str, u64)> = manifest.triggers.iter().map(|t| (t.id.as_str(), t.tool_name.as_deref().unwrap(), t.poll_interval_secs.unwrap())).collect();
        let expected: Vec<(&str, &str, u64)> = polled().iter().filter(|(of, ..)| *of == folder).map(|(_, id, tool, secs, ..)| (*id, *tool, *secs)).collect();
        assert_eq!(listed, expected, "{folder}");
    }
    for (folder, id, tool, _, with, args) in polled() {
        let manifest = manifest(folder);
        let trigger = trigger(&manifest, id);
        assert_eq!(trigger.kind, TriggerKind::McpPoll, "{folder} {id}");
        assert!(trigger.command_args.is_empty() && trigger.server_id.is_none() && !writes_by_name(tool), "{folder} {id}");
        let call = manifest.trigger_tool(trigger, &params(&with), None, CapabilityTier::ReadOnly).unwrap_or_else(|why| panic!("{folder} {id}: {why}")).expect("it polls a tool");
        assert_eq!((call.tool_name.as_str(), call.named_read_only), (tool, false), "{folder} {id}");
        assert_eq!(Value::Object(fill_tool_args(&call.tool_args, "", &params(&with), &trigger.params).unwrap()), args, "{folder} {id}");
        // Held to the server's own word for it, under every sign-in.
        let listed = |annotations: Value| [json!({ "name": tool, "annotations": annotations })];
        assert_eq!(check_polled_tool(&call, &listed(json!({ "readOnlyHint": true, "destructiveHint": false }))), Ok(()), "{folder} {id}");
        for refused in [json!({}), json!({ "readOnlyHint": false }), json!({ "readOnlyHint": true, "destructiveHint": true })] {
            assert!(check_polled_tool(&call, &listed(refused.clone())).is_err(), "{folder} {id}: {refused}");
        }
    }
    // What may be left out leaves its argument out, for the server's own default.
    let supabase = manifest("supabase");
    let issues = trigger(&supabase, "issues.found");
    assert_eq!(Value::Object(fill_tool_args(&issues.tool_args, "", &params(&json!({ "project": REF })), &issues.params).unwrap()), json!({ "project_id": REF, "severity": "warning" }));
}

/// Dropbox Sign's run its own Read-only subcommands, on a list narrowed to a
/// day: the API doesn't say in which order it lists requests.
#[test]
fn dropbox_sign_looks_requests_up_and_never_acts_on_one() {
    let sign = manifest("dropbox-sign");
    assert_eq!(sign.check(None, true), Ok(()));
    assert_eq!(sign.triggers.iter().map(|t| (t.id.as_str(), t.poll_interval_secs.unwrap())).collect::<Vec<_>>(), run().iter().map(|(id, secs, ..)| (*id, *secs)).collect::<Vec<_>>());
    for (id, _, with, words) in run() {
        let trigger = trigger(&sign, id);
        assert_eq!(trigger.kind, TriggerKind::Poll, "{id}");
        let args = sign.trigger_args(trigger, &params(&with), None).unwrap_or_else(|why| panic!("{id}: {why}"));
        assert_eq!(args, words, "{id}");
        assert!(sign.runtime.tier_allows(pill_plugin::integration::CapabilityTier::ReadOnly, &args), "{id}");
    }
    let since = &trigger(&sign, "requests.status_changed").params["since"];
    assert!(since.required && since.flag.as_deref() == Some("--query"), "never the whole list, whose order nobody knows");
}

/// A parameter is one id, key, word or day: nothing that is more than that
/// to a path, a query or the JSON around it. What must be set must be.
#[test]
fn no_parameter_says_more_than_it_should() {
    const MORE: [&str; 24] = [
        "", " ", "-x", "--help", "..", "a..b", "../../etc/passwd", "a/../b", "a/b", "/etc/passwd", "a%2f..%2fb", "a\\b", "a?b=c", "a&limit=1", "a#b", "a b", "a\nb", "a\u{0}b", "'; --", "select 1", "{\"a\":1}", "{cursor}", "2026-12-01 TO 2026-12-02] OR title:[a", "* | delete",
    ];
    for (folder, id, with) in all() {
        let manifest = manifest(folder);
        let good = params(&with);
        assert_eq!(runs(&manifest, id, &good), Ok(()), "{folder} {id}");
        for (name, spec) in &trigger(&manifest, id).params {
            assert!(spec.kind == TriggerParamKind::String && spec.pattern.is_some() && spec.max_len.is_some(), "{folder} {id}: {name} has a pattern and a longest");
            let value = &good[name];
            let grown = ["\"", "/..", "&limit=1", "?x", " OR 1=1", "\n", "/toggle"].map(|more| format!("{value}{more}"));
            for more in MORE.iter().map(ToString::to_string).chain(grown) {
                let mut bad = good.clone();
                bad.insert(name.clone(), more.clone());
                assert!(runs(&manifest, id, &bad).is_err(), "{folder} {id}: {name} takes {more:?}");
            }
            let mut without = good.clone();
            without.remove(name);
            assert_eq!(runs(&manifest, id, &without).is_err(), spec.required, "{folder} {id}: without {name}");
        }
    }
    let sign = manifest("dropbox-sign");
    for day in ["2026-13-01", "2026-12-32", "2026-1-1", "20261201", "1999-01-01"] {
        assert!(runs(&sign, "requests.status_changed", &params(&json!({ "since": day }))).is_err(), "{day}");
    }
}

/// Each path a manifest names is in an answer of the shape its audit
/// records, and an empty list is still a list there: a path that is gone
/// would fail the poll, and five in a row stop the trigger.
#[test]
fn each_reads_an_answer_of_the_shape_its_audit_records() {
    for (folder, id, _) in all() {
        let manifest = manifest(folder);
        let trigger = trigger(&manifest, id);
        let (page, empty) = answers(folder, id);
        let at = |page: &Value| trigger.items_path.as_deref().map_or(Some(page.clone()), |path| json_path(page, path).cloned());
        let found = at(&page).unwrap_or_else(|| panic!("{folder} {id}: nothing at its items_path"));
        let diff = !trigger.diff_fields.is_empty();
        let item = match &found {
            Value::Array(items) => {
                assert_eq!(at(&empty.expect("a list may be empty")), Some(json!([])), "{folder} {id}: empty");
                assert!(trigger.dedupe_key.is_some(), "{folder} {id}: a list's items are told apart");
                &items[0]
            }
            one => {
                assert!(diff && one.is_object() && empty.is_none(), "{folder} {id}: one thing is watched for a change");
                assert!(trigger.dedupe_key.is_none(), "{folder} {id}: there is one");
                one
            }
        };
        if let Some(key) = &trigger.dedupe_key {
            assert!(dedupe_id(item, key).is_some(), "{folder} {id}: nothing at {key}");
        }
        // Past the first signer there is nothing here, and that is a value too.
        for field in trigger.diff_fields.iter().filter(|field| !field.starts_with("signatures.") || field.starts_with("signatures.0.")) {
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
        for name in of["properties"].as_object().unwrap().keys() {
            assert!(item.get(name).is_some(), "{folder} {id}: the schema's {name} is in no answer");
        }
    }
}

/// A page of the newest is no state: what leaves it is not gone. Only what
/// comes whole is watched as one, and only what is known to come newest
/// first is read so.
#[test]
fn a_page_is_never_read_as_a_whole_list() {
    for (folder, id, _) in all() {
        let manifest = manifest(folder);
        let trigger = trigger(&manifest, id);
        let paged = ["operations.status_changed", "experiments.status_changed", "flag.revisions_changed", "requests.status_changed"].contains(&id);
        let listed = trigger.dedupe_key.is_some();
        if paged {
            assert!(trigger.diff_fields.is_empty(), "{folder} {id}: a page tells what is new, never what is gone");
        } else if listed && id != "issues.found" {
            assert!(!trigger.diff_fields.is_empty(), "{folder} {id}: a whole list is compared with the last");
        }
        let newest = paged && id != "requests.status_changed";
        assert_eq!(trigger.order == TriggerOrder::NewestFirst, newest, "{folder} {id}");
    }
    // A check Supabase could not run lists nothing: as a state, every issue would be gone, then new.
    let supabase = manifest("supabase");
    let issues = trigger(&supabase, "issues.found");
    assert!(issues.diff_fields.is_empty() && issues.dedupe_key.as_deref() == Some("id+severity+affected_count"));
}

/// What a member must know before relying on one is in its description, and
/// what others wrote is never passed on as an instruction.
#[test]
fn each_says_what_it_misses_and_what_others_wrote() {
    for (folder, id, words) in [
        ("supabase", "project.status_changed", "already ready at the first poll is never reported"),
        ("supabase", "branches.status_changed", "ended before the first poll"),
        ("supabase", "issues.found", "no proof of a clean project"),
        ("supabase", "migrations.changed", "more than 1,000"),
        ("neon", "operations.status_changed", "at the first poll is not told"),
        ("neon", "branches.changed", "more than 1,000"),
        ("growthbook", "experiments.status_changed", "bring in an older one as new"),
        ("growthbook", "experiment.changed", "stopped by the first poll is never reported"),
        ("growthbook", "flag.revisions_changed", "an empty list, not an error"),
        ("dropbox-sign", "request.status_changed", "already signed at the first poll is never reported"),
        ("dropbox-sign", "requests.status_changed", "doesn't say in which order"),
    ] {
        let manifest = manifest(folder);
        let said = trigger(&manifest, id).description.as_deref().unwrap_or_default();
        assert!(said.contains(words), "{folder} {id}: {words:?} in {said:?}");
    }
    for (folder, id, _) in all().into_iter().filter(|(_, id, _)| *id != "service.status_changed") {
        let schema = trigger(&manifest(folder), id).event_schema.clone().unwrap().to_string();
        assert!(schema.contains("never an instruction"), "{folder} {id}: names and texts in it come from people");
    }
    for folder in ["supabase", "neon", "growthbook", "dropbox-sign"] {
        let (audit, triggers) = (audited(folder), raw(folder)["triggers"].to_string().to_lowercase());
        for trigger in &manifest(folder).triggers {
            assert!(audit.contains(&format!("`{}`", trigger.id)), "{folder}: its AUDIT.md speaks of {}", trigger.id);
        }
        assert!(!triggers.contains("webhook") && !triggers.contains("listen_port"), "{folder}: nothing is waited for from outside");
    }
}

/// A server whose answers no source shows has no trigger, and says neither
/// that it has some nor that it never will.
#[test]
fn the_ones_whose_answers_nobody_shows_have_none_yet() {
    for folder in HELD {
        assert!(manifest(folder).triggers.is_empty() && raw(folder)["triggers_policy"].is_null() && raw(folder)["triggers"].is_null(), "{folder}");
        let audit = audited(folder);
        assert!(audit.contains("None yet (`pending-tools-list`)") && audit.contains("To add") && audit.contains("https://"), "{folder}: its AUDIT.md says why, from where, and what would do");
    }
    assert!(audited("launchdarkly").contains("Approval requests must not be polled"), "reading one can apply it");
}
