//! The triggers of the monitoring, security, CI and AI-job MCP servers
//! (Wave 3A-MCP): each calls the tool its AUDIT.md names, fills its arguments
//! as that tool takes them, and reads the answer that tool gives.
//!
//! The answers here are cut down from what the pinned servers gave a stand-in
//! for their vendor's API (the `stdio_mcp` ones), or from what the vendor, or
//! a client of the same server, writes down (the hosted ones): AUDIT.md,
//! "Triggers", says which. No account was used.
//!
//! Run with `cargo test -p pill-plugin --test mcp_triggers_w3a`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{IntegrationManifest, TriggerKind, TriggerSpec};
use pill_proto::integrations_exec::fill_tool_args;
use pill_proto::{dedupe_id, json_path, CapabilityTier};
use serde_json::{json, Value};

/// Every trigger of this wave: its integration, its id and the tool it calls.
const SHIPPED: [(&str, &str, &str); 11] = [
    ("buildkite", "builds.status_changed", "list_builds"),
    ("defectdojo", "findings.new", "list_findings"),
    ("dependency-track", "findings.new", "list_project_findings"),
    ("descript", "job.status_changed", "wait_for_job"),
    ("dune", "query.result_changed", "getLatestQueryResult"),
    ("fal-ai", "job.status_changed", "check_job"),
    ("grafana", "alerts.state_changed", "alerting_rules_read"),
    ("grafana", "incidents.changed", "list_incidents"),
    ("new-relic", "issues.open_changed", "list_recent_issues"),
    ("pagerduty", "incidents.changed", "browse_incidents"),
    ("rootly", "incidents.changed", "list_incidents"),
];

const PROJECT: &str = "11111111-2222-4333-8444-555555555555";

/// A built-in's folder, each path whole, for the merge train's guard of what tests read.
fn folder(id: &str) -> PathBuf {
    match id {
        "buildkite" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/buildkite"),
        "defectdojo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/defectdojo"),
        "dependency-track" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/dependency-track"),
        "descript" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/descript"),
        "dune" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/dune"),
        "fal-ai" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/fal-ai"),
        "grafana" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/grafana"),
        "honeycomb" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/honeycomb"),
        "incident-io" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/incident-io"),
        "microsoft-sentinel" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/microsoft-sentinel"),
        "new-relic" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/new-relic"),
        "pagerduty" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/pagerduty"),
        "rootly" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/rootly"),
        "runway" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/runway"),
        "vanta" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/vanta"),
        _ => panic!("{id}: give its folder a line here and in RUNTIME_READS"),
    }
}

fn raw(id: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(folder(id).join("pill-plugin.json")).unwrap()).unwrap()
}

fn manifest(id: &str) -> IntegrationManifest {
    let manifest = IntegrationManifest::from_value(raw(id)).unwrap_or_else(|err| panic!("{id}: {err}"));
    assert_eq!(manifest.check(None, true), Ok(()), "{id}");
    manifest
}

fn trigger<'a>(manifest: &'a IntegrationManifest, id: &str) -> &'a TriggerSpec {
    manifest.subscription_trigger(id).unwrap_or_else(|err| panic!("{id}: {err}"))
}

/// The arguments a first poll calls its tool with, or why there is none.
fn filled(integration: &str, id: &str, given: &[(&str, &str)]) -> Result<Value, String> {
    let manifest = manifest(integration);
    let trigger = trigger(&manifest, id);
    let params: BTreeMap<String, String> = given.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    let call = manifest.trigger_tool(trigger, &params, None, CapabilityTier::ReadOnly)?.expect("a tool's");
    fill_tool_args(&call.tool_args, "", &params, &trigger.params).map(Value::Object)
}

/// The things a tool's answer lists at the trigger's `items_path`, or the one
/// it is.
fn listed(trigger: &TriggerSpec, answer: &Value) -> Vec<Value> {
    let at = trigger.items_path.as_deref().map_or(answer, |path| json_path(answer, path).unwrap_or_else(|| panic!("{}: no `{path}`", trigger.id)));
    at.as_array().cloned().unwrap_or_else(|| vec![at.clone()])
}

#[test]
fn each_is_a_poll_of_the_tool_its_audit_names_and_nothing_else() {
    let mut found = Vec::new();
    for integration in SHIPPED.iter().map(|(integration, ..)| *integration).collect::<std::collections::BTreeSet<_>>() {
        let manifest = manifest(integration);
        let audit = std::fs::read_to_string(folder(integration).join("AUDIT.md")).unwrap();
        let (_, section) = audit.split_once("\n## Triggers\n").unwrap_or_else(|| panic!("{integration}: its AUDIT.md says what they call"));
        let section = section.split("\n## ").next().unwrap();
        assert_eq!(raw(integration)["triggers_policy"], "enabled", "{integration}");
        for trigger in &manifest.triggers {
            let tool = trigger.tool_name.clone().unwrap();
            assert_eq!(trigger.kind, TriggerKind::McpPoll, "{integration} {}", trigger.id);
            assert!(section.contains(&format!("`{}`", trigger.id)) && section.contains(&format!("`{tool}`")), "{integration} {}: not in its AUDIT.md", trigger.id);
            found.push((integration.to_owned(), trigger.id.clone(), tool));
        }
    }
    let shipped: Vec<_> = SHIPPED.iter().map(|(a, b, c)| ((*a).to_owned(), (*b).to_owned(), (*c).to_owned())).collect();
    assert_eq!(found, shipped);
}

#[test]
fn a_first_poll_calls_its_tool_with_the_arguments_it_takes() {
    for (integration, id, given, args) in [
        ("buildkite", "builds.status_changed", vec![("org", "acme"), ("pipeline", "app")], json!({ "org_slug": "acme", "pipeline_slug": "app", "per_page": 100 })),
        ("buildkite", "builds.status_changed", vec![("org", "acme"), ("pipeline", "app"), ("branch", "feat/x")], json!({ "org_slug": "acme", "pipeline_slug": "app", "branch": "feat/x", "per_page": 100 })),
        ("buildkite", "builds.status_changed", vec![("org", "acme"), ("pipeline", "app"), ("branch", "octocat:feat/x")], json!({ "org_slug": "acme", "pipeline_slug": "app", "branch": "octocat:feat/x", "per_page": 100 })),
        // An empty `severity` is none given (AUDIT.md).
        ("defectdojo", "findings.new", vec![], json!({ "severity": [], "order_by": ["-id"], "limit": 100 })),
        ("defectdojo", "findings.new", vec![("product", "7"), ("severity", "High")], json!({ "product_id": 7, "severity": ["High"], "order_by": ["-id"], "limit": 100 })),
        ("dependency-track", "findings.new", vec![("project", PROJECT)], json!({ "project_uuid": PROJECT, "limit": 100 })),
        ("dependency-track", "findings.new", vec![("project", PROJECT), ("severity", "HIGH")], json!({ "project_uuid": PROJECT, "min_severity": "HIGH", "limit": 100 })),
        // Never without `wait_seconds`: the tool would hold the call.
        ("descript", "job.status_changed", vec![("job", PROJECT)], json!({ "job_id": PROJECT, "wait_seconds": 0 })),
        ("dune", "query.result_changed", vec![("query", "1847")], json!({ "query_id": 1847, "limit": 1 })),
        ("fal-ai", "job.status_changed", vec![("model", "fal-ai/flux/dev"), ("job", PROJECT)], json!({ "endpoint_id": "fal-ai/flux/dev", "request_id": PROJECT })),
        ("grafana", "alerts.state_changed", vec![], json!({ "operation": "list", "rule_type": "alerting", "rule_limit": 200 })),
        ("grafana", "alerts.state_changed", vec![("folder", "f1"), ("group", "Every minute")], json!({ "operation": "list", "rule_type": "alerting", "folder_uid": "f1", "rule_group": "Every minute", "rule_limit": 200 })),
        ("grafana", "incidents.changed", vec![], json!({ "limit": 50 })),
        ("new-relic", "issues.open_changed", vec![("account", "123456")], json!({ "account_id": 123_456 })),
        ("pagerduty", "incidents.changed", vec![("service", "PABC123")], json!({ "request": { "action": "list", "request_scope": "all", "statuses": ["triggered", "acknowledged"], "service_ids": ["PABC123"], "limit": 100 } })),
        ("rootly", "incidents.changed", vec![], json!({ "sort": "-created_at", "page_size": 100 })),
        ("rootly", "incidents.changed", vec![("team", "t-1"), ("service", "s-1")], json!({ "team_ids": "t-1", "service_ids": "s-1", "sort": "-created_at", "page_size": 100 })),
    ] {
        assert_eq!(filled(integration, id, &given).unwrap_or_else(|err| panic!("{integration} {id}: {err}")), args, "{integration} {id}");
    }
}

/// A list that would be cut, or that upstream says can time out, is never
/// read whole: what narrows it must be given. And no value says more than the
/// one thing it names.
#[test]
fn what_must_be_named_is_and_a_value_is_only_that() {
    for (integration, id, given) in [
        ("buildkite", "builds.status_changed", vec![("org", "acme")]),
        ("buildkite", "builds.status_changed", vec![("org", "acme/../x"), ("pipeline", "app")]),
        ("buildkite", "builds.status_changed", vec![("org", "acme"), ("pipeline", "app"), ("branch", "https://example.com")]),
        ("buildkite", "builds.status_changed", vec![("org", "acme"), ("pipeline", "app"), ("branch", "a:b:c")]),
        ("buildkite", "builds.status_changed", vec![("org", "acme"), ("pipeline", "app"), ("branch", "main&state=failed")]),
        ("buildkite", "builds.status_changed", vec![("org", "acme"), ("pipeline", "app"), ("branch", "main x")]),
        ("defectdojo", "findings.new", vec![("severity", "high")]),
        ("dependency-track", "findings.new", vec![]),
        ("dependency-track", "findings.new", vec![("project", "../metrics")]),
        ("descript", "job.status_changed", vec![]),
        ("dune", "query.result_changed", vec![]),
        ("dune", "query.result_changed", vec![("query", "select 1")]),
        ("fal-ai", "job.status_changed", vec![("model", "fal-ai/flux/dev")]),
        ("fal-ai", "job.status_changed", vec![("model", "https://example.com/x"), ("job", "a")]),
        ("fal-ai", "job.status_changed", vec![("model", "fal-ai/../x"), ("job", "a")]),
        ("grafana", "alerts.state_changed", vec![("folder", "a b")]),
        ("new-relic", "issues.open_changed", vec![]),
        ("pagerduty", "incidents.changed", vec![]),
        ("pagerduty", "incidents.changed", vec![("service", "PABC123,PDEF456")]),
        ("rootly", "incidents.changed", vec![("team", "t-1,t-2")]),
    ] {
        assert!(filled(integration, id, &given).is_err(), "{integration} {id}: {given:?}");
    }
}

/// Each reads its tool's own answer: what it lists is where `items_path`
/// says, each thing has what it is known by and what is watched, and a good
/// answer never reads as a failure.
#[test]
fn each_reads_the_answer_its_tool_gives() {
    for (integration, id, answer, known) in [
        ("buildkite", "builds.status_changed", json!({ "headers": { "Link": "" }, "items": [{ "id": "b-2", "number": 2, "pipeline_slug": "app", "state": "running", "branch": "main" }, { "id": "b-1", "number": 1, "pipeline_slug": "app", "state": "passed", "branch": "main" }] }), vec!["b-2", "b-1"]),
        ("defectdojo", "findings.new", json!({ "count": 2, "offset": 0, "limit": 100, "returned": 2, "next_offset": null, "results": [{ "id": 2, "severity": "High", "active": true, "title": "<untrusted-data-c5c9b5e236a2a063>SQL injection</untrusted-data-c5c9b5e236a2a063>" }, { "id": 1, "severity": "Low", "active": true }] }), vec!["2", "1"]),
        ("dependency-track", "findings.new", json!({ "complete": true, "findings": [{ "component": "libfoo", "kev": false, "severity": "CRITICAL", "source": "NVD", "version": "1.0", "vuln_id": "CVE-2026-1" }], "matched": 1, "read": 2 }), vec!["NVD\u{1f}CVE-2026-1\u{1f}libfoo\u{1f}1.0"]),
        ("descript", "job.status_changed", json!({ "job_state": "running", "wait_status": "still_running" }), vec![]),
        ("dune", "query.result_changed", json!({ "queryId": 42, "queryUrl": "https://dune.com/queries/42", "executedAt": "2026-11-29T08:00:00Z", "executionId": "01E", "state": "COMPLETED", "resultMetadata": { "totalRowCount": 3 }, "data": { "rows": [{ "n": 7 }] } }), vec![]),
        ("fal-ai", "job.status_changed", json!({ "status": "COMPLETED" }), vec![]),
        ("grafana", "alerts.state_changed", json!({ "rules": [{ "uid": "r1", "title": "Rule r1", "state": "firing", "health": "ok", "folder_uid": "f1", "rule_group": "g" }], "truncated": false }), vec!["r1"]),
        ("grafana", "incidents.changed", json!({ "incidents": [{ "incidentId": "9", "title": "Down", "status": "active", "severity": "Critical" }], "hasMore": false }), vec!["9"]),
        ("new-relic", "issues.open_changed", json!({ "data": { "actor": { "account": { "aiIssues": { "issues": { "issues": [{ "issueId": "i-1", "title": ["Example"], "state": "ACTIVATED", "priority": "CRITICAL" }], "nextCursor": null } } } } } }), vec!["i-1"]),
        ("pagerduty", "incidents.changed", json!({ "response": [{ "id": "PIJ90N5", "incident_number": 42, "status": "triggered", "service": { "id": "PABC123" }, "assignments": [] }], "truncated": false }), vec!["PIJ90N5"]),
        ("rootly", "incidents.changed", json!({ "incidents": [{ "incident_id": "inc-2", "incident_number": "INC-2", "status": "started", "severity": "sev1" }], "returned_incidents": 1, "pagination": { "has_more": false }, "filters": { "status": "" } }), vec!["inc-2"]),
    ] {
        let manifest = manifest(integration);
        let trigger = trigger(&manifest, id);
        let items = listed(trigger, &answer);
        assert_eq!(trigger.dedupe_key.as_deref().map_or_else(Vec::new, |key| items.iter().map(|item| dedupe_id(item, key).unwrap()).collect()), known, "{integration} {id}");
        for field in &trigger.diff_fields {
            assert!(items.iter().all(|item| json_path(item, field).is_some()), "{integration} {id}: no `{field}`");
        }
        // There and `false` says there was no error, as the engine reads it.
        assert!(trigger.error_field.as_deref().and_then(|field| json_path(&answer, field)).is_none_or(|said| said == false), "{integration} {id}");
    }
    // Rootly answers a failure as an ordinary result (AUDIT.md): read as one.
    let rootly = manifest("rootly");
    let failed = json!({ "error": true, "error_type": "client_error", "message": "Client error '429 Too Many Requests'" });
    let why = json_path(&failed, trigger(&rootly, "incidents.changed").error_field.as_deref().unwrap()).and_then(Value::as_str).unwrap();
    assert!(pill_proto::says_rate_limited(why));
}

/// A list that is cut, or that moves for another reason than something new,
/// is never read as what became of the rest (AUDIT.md, Triggers).
#[test]
fn a_list_that_is_cut_or_moves_is_not_read_as_news() {
    // PagerDuty's says it was cut: a failed poll, never incidents resolved.
    let pagerduty = manifest("pagerduty");
    let cut = json!({ "response": [], "truncated": true });
    assert_eq!(json_path(&cut, trigger(&pagerduty, "incidents.changed").error_field.as_deref().unwrap()), Some(&json!(true)));
    // DefectDojo's page of active ones alone would let an old one in for each
    // one closed: every finding is read, and a listener picks the active.
    let defectdojo = manifest("defectdojo");
    let new = trigger(&defectdojo, "findings.new");
    assert!(!new.tool_args.contains_key("active") && new.filter_fields.iter().any(|field| field == "active"));
}

/// What spends, writes or takes an address is never in a trigger's call.
#[test]
fn nothing_is_run_paid_for_or_sent_anywhere() {
    for (integration, id, tool) in SHIPPED {
        let calls = raw(integration)["triggers"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap()["tool_args"].to_string();
        assert!(!pill_plugin::integration::writes_by_name(tool), "{integration}: {tool}");
        assert!(!calls.contains("url") && !calls.contains("://"), "{integration} {id}: {calls}");
        // A parameter is a value of its own, never part of a query.
        for part in calls.split("{param:").skip(1) {
            assert!(part.split_once('}').unwrap().1.starts_with('"'), "{integration} {id}: {calls}");
        }
        for before in calls.split("{param:").collect::<Vec<_>>().split_last().unwrap().1 {
            assert!(before.ends_with('"'), "{integration} {id}: {calls}");
        }
    }
    // Dune reads what is stored, a row of it; running a query costs credits.
    let dune = raw("dune")["triggers"].to_string();
    for runs in ["executeQueryById", "createAndExecuteQuery", "refreshMaterializedView"] {
        assert!(!dune.contains(runs), "{runs}");
    }
}

/// One job ends: only a live subscription, which ends too, may follow it.
#[test]
fn one_job_is_followed_by_a_subscription_and_never_by_a_routine() {
    for (integration, id, _) in SHIPPED {
        let manifest = manifest(integration);
        let one_job = id == "job.status_changed";
        assert_eq!(manifest.routine_trigger(id, None, false).is_err(), one_job, "{integration} {id}");
        assert!(trigger(&manifest, id).poll_interval_secs >= Some(if one_job { 15 } else { 30 }), "{integration} {id}");
        // The first poll only takes note: whoever waits is told to look once.
        let said = trigger(&manifest, id).description.as_deref().unwrap();
        assert!(!one_job || said.contains("already finished when the subscription starts is never reported"), "{integration} {id}: {said}");
    }
}

/// Held back: what its tool takes or answers is not public, or it cannot run
/// confined. The manifest says nothing of triggers, and never that it has none
/// for good.
#[test]
fn a_server_whose_answer_is_not_known_says_so_in_its_audit_alone() {
    for (integration, waits_for) in [
        ("honeycomb", "a table made to be read, not JSON"),
        ("incident-io", "not the name its list is under"),
        ("microsoft-sentinel", "cannot run confined"),
        ("runway", "kept neither its argument's name nor its answer"),
        ("vanta", "Nothing public says how the hosted tool pages"),
    ] {
        let raw = raw(integration);
        for key in ["triggers", "triggers_policy", "triggers_none_reason"] {
            assert!(raw.get(key).is_none(), "{integration}: `{key}`");
        }
        let audit = std::fs::read_to_string(folder(integration).join("AUDIT.md")).unwrap();
        let (_, section) = audit.split_once("\n## Triggers\n").unwrap_or_else(|| panic!("{integration}: its AUDIT.md says why"));
        let section = section.split("\n## ").next().unwrap();
        assert!(section.trim_start().starts_with("None yet.") && section.contains(waits_for), "{integration}: {section}");
    }
}
