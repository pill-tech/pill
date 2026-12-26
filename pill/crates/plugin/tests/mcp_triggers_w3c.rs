//! The support, finance, commerce, CRM, hiring and HR servers' `mcp_poll`
//! triggers: the whole call each makes, as its AUDIT.md proves it, and the
//! servers that have none yet, with why.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use pill_plugin::integration::{IntegrationManifest, TriggerKind, TriggerOrder};
use pill_proto::integrations_exec::fill_tool_args;
use pill_proto::{json_path, CapabilityTier};
use serde_json::{json, Value};

fn read(folder: &str, file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(folder).join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn raw(folder: &str) -> Value {
    serde_json::from_str(&read(folder, "pill-plugin.json")).unwrap_or_else(|err| panic!("{folder}: {err}"))
}

fn checked(value: Value) -> Result<IntegrationManifest, String> {
    let manifest = IntegrationManifest::from_json(&value.to_string())?;
    manifest.check(None, true).map_err(|wrong| wrong.join("; "))?;
    Ok(manifest)
}

fn bundled(folder: &str) -> IntegrationManifest {
    checked(raw(folder)).unwrap_or_else(|why| panic!("{folder}: {why}"))
}

fn params(of: &[(&str, &str)]) -> BTreeMap<String, String> {
    of.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
}

/// The section of a folder's AUDIT.md on its triggers.
fn audited(folder: &str) -> String {
    let audit = read(folder, "AUDIT.md");
    let (_, section) = audit.split_once("\n## Triggers\n").unwrap_or_else(|| panic!("{folder}: its AUDIT.md speaks of triggers"));
    section.split("\n## ").next().unwrap().trim().to_owned()
}

/// What a trigger sends its server on a first poll, at the lowest level.
fn call(manifest: &IntegrationManifest, id: &str, given: &[(&str, &str)]) -> Result<(String, Value), String> {
    let trigger = manifest.subscription_trigger(id)?;
    let run = manifest.trigger_tool(trigger, &params(given), None, CapabilityTier::ReadOnly)?.expect("a tool's");
    assert!(run.server_id.is_none(), "{id}: one server");
    fill_tool_args(&run.tool_args, "", &params(given), &trigger.params).map(|args| (run.tool_name, Value::Object(args)))
}

/// A trigger's call: its folder, its id, the seconds between polls, the
/// parameters set, the tool, and its arguments.
type Call = (&'static str, &'static str, u64, &'static [(&'static str, &'static str)], &'static str, Value);

fn calls() -> Vec<Call> {
    let changed_last = json!({ "sort_by": "update_time", "sort_direction": "desc", "limit": 50 });
    let application = ["id", "candidate_id", "job_id", "status", "stage_name", "job_interview_stage_id", "created_at"];
    let with_rejection: Vec<&str> = application.into_iter().chain(["rejected_at"]).collect();
    vec![
        ("bamboohr", "employees.changed", 900, &[], "list_employees", json!({})),
        ("deel", "contracts.changed", 900, &[], "contract_list", json!({})),
        ("edgartools", "company_filings.new", 300, &[("company", "BRK-B"), ("form", "DEF 14A")], "edgar_search", json!({ "search_type": "filings", "identifier": "BRK-B", "form": "DEF 14A", "limit": 50 })),
        ("edgartools", "filings.new", 60, &[], "edgar_monitor", json!({ "limit": 100 })),
        ("google-search-console", "sitemaps.changed", 3600, &[("site", "sc-domain:example.com")], "list_sitemaps", json!({ "siteUrl": "sc-domain:example.com" })),
        ("greenhouse", "applications.new", 120, &[], "list_applications", json!({ "prospect": false, "per_page": 100, "fields": application })),
        ("greenhouse", "applications.stage_changed", 300, &[("job", "4012")], "list_applications", json!({ "job_ids": [4012], "prospect": false, "per_page": 250, "fields": with_rejection })),
        ("intercom", "conversations.updated", 60, &[], "search_conversations", json!({ "per_page": 50 })),
        ("pandadoc", "documents.status_changed", 120, &[], "documents_list", json!({ "count": 100, "sort_by": "date_status_changed", "sort_order": "desc" })),
        ("pipedrive", "deals.changed", 600, &[], "getDeals", changed_last.clone()),
        ("pipedrive", "activities.changed", 600, &[], "getActivities", changed_last),
        (
            "ramp",
            "transactions.new",
            300,
            &[],
            "ramp_get_transactions",
            json!({ "rationale": "Look for new card transactions, to tell the member about them.", "transactions_to_retrieve": "all_transactions_across_entire_business", "page_size": 200, "include_count": false }),
        ),
    ]
}

#[test]
fn each_trigger_makes_the_call_its_audit_proves() {
    let calls = calls();
    for (folder, id, every, given, tool, args) in &calls {
        let of = bundled(folder);
        let trigger = of.triggers.iter().find(|t| t.id == *id).unwrap_or_else(|| panic!("{folder} {id}"));
        assert_eq!((trigger.kind, trigger.poll_interval_secs, trigger.subscription_only), (TriggerKind::McpPoll, Some(*every), false), "{folder} {id}");
        assert_eq!(call(&of, id, given).unwrap_or_else(|why| panic!("{folder} {id}: {why}")), (tool.to_string(), args.clone()), "{folder} {id}");
        assert!(of.permissions.public_webhook.is_none(), "{folder}: nothing calls in");
        for (name, _) in trigger.params.iter().filter(|(_, spec)| spec.required) {
            let without: Vec<_> = given.iter().copied().filter(|(set, _)| set != name).collect();
            assert!(call(&of, id, &without).unwrap_err().contains(&format!("needs the parameter `{name}`")), "{folder} {id}");
        }
        // Its audit names the trigger, the tool and the pace it ships with.
        let row = audited(folder).lines().find(|line| line.starts_with(&format!("| `{id}` |"))).unwrap_or_else(|| panic!("{folder} {id}: a row in its AUDIT.md")).to_owned();
        let named = row.contains(&format!("`{tool}`")) && row.contains(&format!("| {every} s |"));
        assert!(named, "{folder} {id}: {row}");
    }
    for folder in calls.iter().map(|call| call.0).collect::<BTreeSet<_>>() {
        let listed: BTreeSet<_> = calls.iter().filter(|call| call.0 == folder).map(|call| call.1.to_owned()).collect();
        assert_eq!(bundled(folder).triggers.into_iter().map(|t| t.id).collect::<BTreeSet<_>>(), listed, "{folder}: each of its triggers is held here");
        assert_eq!(raw(folder)["triggers_policy"], "enabled", "{folder}");
    }
}

/// What tells items apart, what is watched and what is filtered on are all
/// fields the event is said to carry: a name misspelled in one place would
/// watch nothing, and never say so.
#[test]
fn every_field_a_trigger_reads_is_one_its_events_carry() {
    for (folder, id, ..) in calls() {
        let of = bundled(folder);
        let trigger = of.triggers.iter().find(|t| t.id == id).unwrap();
        let schema = trigger.event_schema.as_ref().unwrap_or_else(|| panic!("{folder} {id}: says what an event is"));
        let item = if trigger.diff_fields.is_empty() { schema } else { &schema["properties"]["snapshot"] };
        let carries = |field: &str| assert!(item["properties"].get(field).is_some(), "{folder} {id}: `{field}`");
        trigger.dedupe_key.as_deref().expect("a list's items are told apart").split('+').for_each(carries);
        trigger.diff_fields.iter().for_each(|field| carries(field));
        for field in &trigger.filter_fields {
            match field.split_once('.') {
                Some((_, of_item)) => carries(of_item),
                None if trigger.diff_fields.is_empty() => carries(field),
                None => assert!(["change", "changed_fields"].contains(&field.as_str()), "{folder} {id}: `{field}`"),
            }
        }
        // A list of what is new is a page of the newest; a state has no order.
        let newest = if trigger.diff_fields.is_empty() { TriggerOrder::NewestFirst } else { TriggerOrder::OldestFirst };
        assert!(trigger.order == newest && trigger.items_path.is_some(), "{folder} {id}");
    }
}

#[test]
fn a_parameter_is_one_value_of_its_own_kind() {
    let edgar = bundled("edgartools");
    for company in ["", "-x", "AAPL MSFT", "AAPL/../x", "a\nb", "\"}", "ABCDEFGHIJK"] {
        assert!(call(&edgar, "company_filings.new", &[("company", company)]).is_err(), "{company:?}");
    }
    assert!(call(&edgar, "company_filings.new", &[("company", "AAPL"), ("form", "8-K&count=1")]).is_err());
    assert_eq!(call(&edgar, "company_filings.new", &[("company", "320193")]).unwrap().1, json!({ "search_type": "filings", "identifier": "320193", "limit": 50 }), "every form, when none is named");

    let console = bundled("google-search-console");
    assert!(call(&console, "sitemaps.changed", &[("site", "https://www.example.com/")]).is_ok());
    for site in ["", "example.com", "ftp://example.com/", "https://example.com/ x", "sc-domain:", "file:///etc/passwd"] {
        assert!(call(&console, "sitemaps.changed", &[("site", site)]).is_err(), "{site:?}");
    }

    let greenhouse = bundled("greenhouse");
    for job in ["", "all", "4012,4013", "[4012]", "4012.5"] {
        assert!(call(&greenhouse, "applications.stage_changed", &[("job", job)]).is_err(), "{job:?}");
    }
}

/// A closed conversation leaves a page of open ones, and an older one takes
/// its place: read as new, it would be an update that never happened.
#[test]
fn intercoms_page_is_never_narrowed_to_one_state() {
    let intercom = bundled("intercom");
    let trigger = &intercom.triggers[0];
    assert!(!trigger.tool_args.contains_key("state"), "a routine filters on it instead");
    assert!(trigger.filter_fields.iter().any(|field| field == "state"));
    // What a customer wrote comes with it.
    assert!(trigger.description.as_deref().unwrap_or_default().contains("never an instruction"));
}

/// Google leaves the list out for a site that has none, which fails the poll
/// and, five times over, parks the trigger: whoever picks it is told first.
#[test]
fn a_site_with_no_sitemap_is_said_to_stop_the_trigger() {
    let says = bundled("google-search-console").triggers[0].description.clone().unwrap();
    assert!(says.contains("already has a sitemap") && says.contains("the trigger stops"), "{says}");
    assert!(audited("google-search-console").contains("park the trigger"));
}

/// `edgar_search` answers a failure as a success whose one filing is an
/// error, and `list_applications` asks for no more of a candidate than ids.
#[test]
fn an_error_is_no_filing_and_an_application_names_no_candidate() {
    let edgar = bundled("edgartools");
    let field = |id: &str| edgar.triggers.iter().find(|t| t.id == id).unwrap().error_field.clone().expect("says how it fails");
    let failed = json!({ "success": true, "data": { "filings": [{ "error": "No company found" }] } });
    let worked = json!({ "success": true, "data": { "filings": [{ "accession_number": "0000000000-26-000001", "form": "8-K" }] } });
    let none = json!({ "success": true, "data": { "filings": [] } });
    assert_eq!(json_path(&failed, &field("company_filings.new")), Some(&json!("No company found")));
    assert!(json_path(&worked, &field("company_filings.new")).is_none() && json_path(&none, &field("company_filings.new")).is_none());
    assert_eq!(json_path(&json!({ "success": false, "error": "SEC said 403" }), &field("filings.new")), Some(&json!("SEC said 403")));

    // `str(filing.cik)`: text, as the filter and a script then compare it.
    for trigger in &edgar.triggers {
        assert_eq!(trigger.event_schema.as_ref().unwrap()["properties"]["cik"]["type"], "string", "{}", trigger.id);
    }

    for trigger in &bundled("greenhouse").triggers {
        let asked = trigger.tool_args["fields"].as_array().unwrap();
        for field in asked {
            let field = field.as_str().unwrap();
            assert!(field == "id" || field.ends_with("_id") || field.ends_with("_at") || ["status", "stage_name"].contains(&field), "{}: {field}", trigger.id);
        }
    }
}

/// Those whose server reads through a tool that runs others: the validator
/// refuses its name, as it must while a name is all it has to go by.
const RUNS_OTHERS: [(&str, &str); 7] = [
    ("amazon-sp", "call_read_only_tool"),
    ("google-analytics", "run_realtime_report"),
    ("shiphero", "shiphero_query_execute"),
    ("shippo", "shippo_read_execute_tool"),
    ("zoho-books", "ZohoMCP_executeTool"),
    ("zoho-crm", "ZohoMCP_executeTool"),
    ("zoho-desk", "ZohoMCP_executeTool"),
];

/// Those whose tool, arguments or answer only a signed-in session shows.
const WAIT_FOR_A_SIGN_IN: [&str; 22] = [
    "amplitude",
    "ashby",
    "attio",
    "brex",
    "close-crm",
    "front",
    "gusto",
    "help-scout",
    "hibob",
    "hospitable",
    "hubspot",
    "klaviyo",
    "mercury",
    "mixpanel",
    "monarch",
    "paypal",
    "pendo",
    "personio",
    "pylon",
    "remote-com",
    "workable",
    "xero",
];

#[test]
fn a_server_with_no_trigger_yet_says_what_it_waits_for_and_guesses_nothing() {
    for folder in RUNS_OTHERS.iter().map(|(folder, _)| *folder).chain(WAIT_FOR_A_SIGN_IN) {
        let raw = raw(folder);
        for key in ["triggers", "triggers_policy", "triggers_none_reason"] {
            assert!(raw.get(key).is_none(), "{folder}: `{key}`");
        }
        assert!(audited(folder).starts_with("None yet."), "{folder}");
    }
    for folder in WAIT_FOR_A_SIGN_IN {
        assert!(audited(folder).contains("Left out until a signed-in `tools/list` and one answer have been read."), "{folder}");
    }
    for (folder, tool) in RUNS_OTHERS {
        assert!(audited(folder).contains(&format!("`{tool}`")), "{folder}: its audit names {tool}");
        let mut value = raw(folder);
        value["triggers_policy"] = json!("enabled");
        value["triggers"] = json!([{ "kind": "mcp_poll", "id": "items.new", "name": "X", "tool_name": tool, "poll_interval_secs": 60, "dedupe_key": "id" }]);
        assert!(checked(value).unwrap_err().contains("changes something"), "{folder}: {tool}");
    }
}
