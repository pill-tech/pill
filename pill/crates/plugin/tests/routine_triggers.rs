//! An integration's trigger as a routine may run it (Integrations Wave C):
//! one of its own `triggers[]`, a `stream`, a `poll` or (an MCP server's) an
//! `mcp_poll`, a stream never slowed by an interval, and a filter script
//! only where the manifest takes one. `{cursor}` is filled the one way the
//! node fills it too.
//!
//! Run with `cargo test -p pill-plugin --test routine_triggers`.

use std::path::{Path, PathBuf};

use std::collections::BTreeMap;

use pill_plugin::integration::{IntegrationManifest, TriggerKind, TriggerOrder};
use pill_plugin::runner::{substitute_cursor, RunnerError};
use serde_json::{json, Value};

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "alibaba-cloud" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/alibaba-cloud/pill-plugin.json"),
        "appdrop" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/appdrop/pill-plugin.json"),
        "apple-calendar" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/apple-calendar/pill-plugin.json"),
        "apple-notes" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/apple-notes/pill-plugin.json"),
        "apple-reminders" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/apple-reminders/pill-plugin.json"),
        "azure" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/azure/pill-plugin.json"),
        "better-stack" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/better-stack/pill-plugin.json"),
        "bigcapital" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/bigcapital/pill-plugin.json"),
        "circleci" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/circleci/pill-plugin.json"),
        "cloudflare" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/cloudflare/pill-plugin.json"),
        "comfyui" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/comfyui/pill-plugin.json"),
        "contabo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/contabo/pill-plugin.json"),
        "digitalocean" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/digitalocean/pill-plugin.json"),
        "docker" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/docker/pill-plugin.json"),
        "emails" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/emails/pill-plugin.json"),
        "firebase" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/firebase/pill-plugin.json"),
        "flighty" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/flighty/pill-plugin.json"),
        "flyctl" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/flyctl/pill-plugin.json"),
        "forgejo" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/forgejo/pill-plugin.json"),
        "gcp" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/gcp/pill-plugin.json"),
        "github" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/github/pill-plugin.json"),
        "gitlab" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/gitlab/pill-plugin.json"),
        "google-workspace" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace/pill-plugin.json"),
        "helm" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/helm/pill-plugin.json"),
        "heroku" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/heroku/pill-plugin.json"),
        "hetzner-cloud" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/hetzner-cloud/pill-plugin.json"),
        "hostinger" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/hostinger/pill-plugin.json"),
        "imessage" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/imessage/pill-plugin.json"),
        "kubectl" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/kubectl/pill-plugin.json"),
        "linode" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/linode/pill-plugin.json"),
        "notion" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/notion/pill-plugin.json"),
        "personio" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/personio/pill-plugin.json"),
        "planetscale" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/planetscale/pill-plugin.json"),
        "proxmox" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/proxmox/pill-plugin.json"),
        "quickbooks" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/quickbooks/pill-plugin.json"),
        "railway" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/railway/pill-plugin.json"),
        "replicate" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/replicate/pill-plugin.json"),
        "resend" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/resend/pill-plugin.json"),
        "stripe-link" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/stripe-link/pill-plugin.json"),
        "telegram" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/telegram/pill-plugin.json"),
        "uber" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/uber/pill-plugin.json"),
        "vercel" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/vercel/pill-plugin.json"),
        "wacli" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/wacli/pill-plugin.json"),
        "wp-cli" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/wp-cli/pill-plugin.json"),
        "zendesk" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zendesk/pill-plugin.json"),
        "zoho-cliq" => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-cliq/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))).unwrap()
}

fn bundled(id: &str) -> Value {
    read(&manifest_of(id))
}

/// Every built-in's folder and manifest, for a sweep of the whole catalog.
fn catalog() -> Vec<(String, Value)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let folders = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
    folders.map(|folder| (folder.clone(), read(&root.join(folder).join("pill-plugin.json")))).collect()
}

fn manifest(value: Value) -> IntegrationManifest {
    IntegrationManifest::from_value(value).expect("the manifest reads")
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_routine_runs_only_a_manifests_own_stream_or_poll() {
    let github = manifest(bundled("github"));
    let poll = github.routine_trigger("prs.opened", None, false).expect("a poll of its own");
    assert_eq!(poll.kind, TriggerKind::Poll);
    assert!(poll.command_args.iter().any(|a| a.contains("{cursor}")), "{:?}", poll.command_args);
    assert!(github.routine_trigger("prs.opened", Some(300), true).is_ok(), "a poll may be slowed and filtered");
    assert!(github.routine_trigger("prs.opened", Some(60), false).is_ok(), "as often as its manifest says");
    let faster = github.routine_trigger("prs.opened", Some(30), false).unwrap_err();
    assert!(faster.contains("polls every 60 s at least (its manifest's)"), "never faster than its manifest: {faster}");
    let missing = github.routine_trigger("prs.deleted", None, false).unwrap_err();
    assert!(missing.contains("has no trigger `prs.deleted`"), "{missing}");

    let imessage = manifest(bundled("imessage"));
    let stream = imessage.routine_trigger("messages.new", None, false).expect("a stream of its own");
    assert_eq!(stream.kind, TriggerKind::Stream);
    let slowed = imessage.routine_trigger("messages.new", Some(60), false).unwrap_err();
    assert!(slowed.contains("is a stream: it has no poll interval"), "{slowed}");
}

#[test]
fn an_mcp_server_runs_no_command_and_a_webhook_is_never_a_trigger() {
    let notion = manifest(bundled("notion"));
    let refused = notion.routine_trigger("pages.updated", None, false).unwrap_err();
    assert!(refused.contains("has no trigger `pages.updated`"), "{refused}");
    // Read without the checks, a command on an MCP server never runs.
    let mut hosted = bundled("notion");
    hosted["triggers"] = json!([{ "kind": "poll", "id": "pages.updated", "name": "X", "command_args": ["x"], "poll_interval_secs": 60, "cursor_field": "at" }]);
    let refused = manifest(hosted).routine_trigger("pages.updated", None, false).unwrap_err();
    assert!(refused.contains("runs no command"), "{refused}");
    // A manifest that says `webhook` is never read at all.
    let mut hooked = bundled("github");
    hooked["triggers"][0]["kind"] = json!("webhook");
    let refused = IntegrationManifest::from_value(hooked).unwrap_err();
    assert!(refused.contains("never opens inbound webhooks"), "{refused}");
}

#[test]
fn a_trigger_that_hands_its_events_on_whole_takes_no_filter_script() {
    let mut whole = bundled("github");
    whole["triggers"][0]["filter_script_supported"] = json!(false);
    let github = manifest(whole);
    assert!(github.routine_trigger("prs.opened", None, false).is_ok(), "without a filter it runs");
    let refused = github.routine_trigger("prs.opened", None, true).unwrap_err();
    assert!(refused.contains("takes no filter script"), "{refused}");
}

#[test]
fn a_cursor_is_filled_as_the_node_fills_it_and_never_as_a_flag() {
    let args = words(&["search", "prs", "--created", ">{cursor}", "--limit", "100"]);
    assert_eq!(substitute_cursor(&args, "2026-12-15T09:00:00Z").unwrap(), words(&["search", "prs", "--created", ">2026-12-15T09:00:00Z", "--limit", "100"]));
    assert_eq!(substitute_cursor(&args, "").unwrap(), words(&["search", "prs", "--limit", "100"]), "no cursor yet: the flag that takes it goes too");
    assert_eq!(substitute_cursor(&args, "").unwrap(), pill_proto::integrations_exec::substitute_cursor(&args, "").unwrap(), "one rule");
    for bad in ["--exec=rm", "-x", "a\nb", "a\0b"] {
        assert!(matches!(substitute_cursor(&args, bad), Err(RunnerError::Invalid(_))), "{bad:?}");
    }
}

fn checked(value: Value) -> Result<IntegrationManifest, String> {
    let parsed = IntegrationManifest::from_value(value)?;
    parsed.check(None, true).map_err(|wrong| wrong.join("; "))?;
    Ok(parsed)
}

#[test]
fn a_poll_reads_its_page_as_an_array_oldest_first_unless_its_manifest_says_otherwise() {
    let github = manifest(bundled("github"));
    let poll = github.routine_trigger("prs.opened", None, false).unwrap();
    assert_eq!((poll.items_path.as_deref(), poll.order), (None, TriggerOrder::OldestFirst), "left out: a plain array or JSON lines, oldest first");
    let written = serde_json::to_value(poll).unwrap();
    assert!(written.get("items_path").is_none() && written.get("order").is_none(), "defaults are never written: {written}");

    // An envelope, newest first: both kept and written back.
    let mut enveloped = bundled("github");
    enveloped["triggers"][0]["items_path"] = json!("result.items");
    enveloped["triggers"][0]["order"] = json!("newest_first");
    let read = checked(enveloped).expect("a poll may read an envelope newest first");
    let poll = read.routine_trigger("prs.opened", None, false).unwrap();
    assert_eq!((poll.items_path.as_deref(), poll.order), (Some("result.items"), TriggerOrder::NewestFirst));
    assert_eq!(serde_json::to_value(poll).unwrap()["order"], "newest_first");

    // A path that is not dotted parts of letters, digits, `_` and `-`.
    for bad in ["", " ", "data.", ".data", "a..b", "$.data", "data[0]", "da ta"] {
        let mut wrong = bundled("github");
        wrong["triggers"][0]["items_path"] = json!(bad);
        let refused = checked(wrong).unwrap_err();
        assert!(refused.contains("items_path") && refused.contains("dotted path"), "{bad:?}: {refused}");
    }
    let mut deep = bundled("github");
    deep["triggers"][0]["items_path"] = json!(vec!["a"; 17].join("."));
    assert!(checked(deep).unwrap_err().contains("at most 16 parts"));
    let mut other = bundled("github");
    other["triggers"][0]["order"] = json!("newest");
    assert!(IntegrationManifest::from_value(other).is_err(), "an order of another word is never read");
}

#[test]
fn a_stream_takes_no_items_path_and_no_order_but_its_own() {
    let stream_at = |b: &Value| b["triggers"].as_array().unwrap().iter().position(|t| t["kind"] == "stream").expect("iMessage's stream");
    let base = bundled("imessage");
    let at = stream_at(&base);
    let mut said = base.clone();
    said["triggers"][at]["order"] = json!("oldest_first");
    assert!(checked(said).is_ok(), "the default may be said");
    let mut path = base.clone();
    path["triggers"][at]["items_path"] = json!("data");
    assert!(checked(path).unwrap_err().contains("a stream trigger takes no items_path"));
    let mut newest = base;
    newest["triggers"][at]["order"] = json!("newest_first");
    assert!(checked(newest).unwrap_err().contains("a stream trigger takes no order"));
}

/// A poll of a newest-first list envelope that pages from its cursor
/// (`{"object": "list", "data": [...]}`, `--ending-before <last id>`), the
/// shape the Stripe CLI's `events list` answers in. No built-in ships one
/// today (Stripe is a hosted server now, with no triggers), so it is written
/// over GitHub's first poll here.
#[test]
fn a_poll_reads_a_list_envelope_newest_first_from_its_cursor() {
    let mut raw = bundled("github");
    // GitHub's view adapters poll by its own triggers.
    raw.as_object_mut().unwrap().remove("provides");
    raw.as_object_mut().unwrap().remove("adapters");
    raw["triggers"] = json!([{
        "kind": "poll",
        "id": "payments.succeeded",
        "name": "Payment succeeded",
        "description": "Events newer than the last one seen.",
        "command_args": ["events", "list", "--type", "payment_intent.succeeded", "--ending-before", "{cursor}", "--limit", "100"],
        "poll_interval_secs": 60,
        "cursor_field": "id",
        "dedupe_key": "id",
        "items_path": "data",
        "order": "newest_first",
        "event_schema": { "type": "object", "properties": { "id": { "type": "string" }, "created": { "type": "integer" } } }
    }]);
    let manifest = checked(raw).expect("a list-envelope poll checks clean");
    let poll = manifest.routine_trigger("payments.succeeded", None, true).expect("its poll, filtered");
    assert_eq!(poll.kind, TriggerKind::Poll);
    assert_eq!((poll.items_path.as_deref(), poll.order), (Some("data"), TriggerOrder::NewestFirst), "`{{\"object\": \"list\", \"data\": [...]}}`, newest first");
    assert_eq!(poll.cursor_field.as_deref(), Some("id"));
    let at = poll.command_args.iter().position(|a| a == "--ending-before").expect("pages newer than its cursor");
    assert_eq!(poll.command_args[at + 1], "{cursor}");
    assert_eq!(substitute_cursor(&poll.command_args, "").unwrap(), words(&["events", "list", "--type", "payment_intent.succeeded", "--limit", "100"]), "no cursor yet: the newest page");
}

/// GitHub's polls (0.3.0, `itm_01MA5HV4QB0NPHNV49QK9ZZG4N`): the two it had
/// and the three it adds, each an outbound poll every 60 s through `gh
/// search`, scoped to the signed-in account, reading where it stopped from a
/// field its own `--json` asks for and its schema requires, deduped by
/// `url`; never a webhook.
#[test]
fn githubs_polls_each_read_their_own_cursor_scoped_to_the_account() {
    let value = bundled("github");
    let github = checked(value.clone()).expect("the bundled GitHub manifest checks clean");
    let ids: Vec<&str> = value["triggers"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["prs.opened", "issues.created", "prs.review_requested", "prs.merged", "issues.assigned", "pr.changed", "runs.status_changed", "releases.new"]);
    for (id, scope, cursor, filter) in [
        ("prs.opened", ["--involves", "@me"], "createdAt", "--created"),
        ("issues.created", ["--involves", "@me"], "createdAt", "--created"),
        ("prs.review_requested", ["--review-requested", "@me"], "updatedAt", "--updated"),
        ("prs.merged", ["--involves", "@me"], "closedAt", "--merged-at"),
        ("issues.assigned", ["--assignee", "@me"], "updatedAt", "--updated"),
    ] {
        let poll = github.routine_trigger(id, None, true).unwrap_or_else(|err| panic!("{id}: {err}"));
        assert_eq!(poll.kind, TriggerKind::Poll, "{id}: never a stream or a webhook");
        assert_eq!(poll.poll_interval_secs, Some(60), "{id}");
        assert_eq!(poll.cursor_field.as_deref(), Some(cursor), "{id}");
        assert_eq!(poll.dedupe_key.as_deref(), Some("url"), "{id}");
        let args = &poll.command_args;
        assert_eq!(args[0], "search", "{id}");
        assert!(args.windows(2).any(|w| w == scope), "{id}: scoped to the account, never all of GitHub: {args:?}");
        let at = args.iter().position(|a| a == filter).unwrap_or_else(|| panic!("{id}: {filter}"));
        assert_eq!(args[at + 1], ">{cursor}", "{id}");
        let fields = &args[args.iter().position(|a| a == "--json").expect("--json") + 1];
        assert!(fields.split(',').any(|f| f == cursor) && fields.split(',').any(|f| f == "url"), "{id}: {fields}");
        let schema = &value["triggers"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap()["event_schema"];
        let required: Vec<&str> = schema["required"].as_array().unwrap().iter().map(|r| r.as_str().unwrap()).collect();
        assert!(required.contains(&cursor) && required.contains(&"url"), "{id}: {required:?}");
        // No cursor yet: the filter that takes it goes, the scope stays.
        let first = substitute_cursor(&github.trigger_args(poll, &params(&[]), None).unwrap(), "").unwrap();
        assert!(!first.iter().any(|a| a == filter) && first.windows(2).any(|w| w == scope), "{id}: {first:?}");
    }
    let merged = github.routine_trigger("prs.merged", None, false).unwrap();
    assert!(merged.command_args.iter().any(|a| a == "--merged"), "merged ones only, before its first cursor too");
}

// ------------------------------------------------- Trigger Engine v2

fn params(of: &[(&str, &str)]) -> BTreeMap<String, String> {
    of.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
}

fn filter(field: &str) -> pill_proto::TriggerMatchFilter {
    serde_json::from_value(json!({ "clauses": [{ "field": field, "op": "eq", "value": "x" }] })).unwrap()
}

/// Every one of GitHub's searches may be narrowed to one repository; with none
/// named, it runs the words it ran before it could be.
#[test]
fn githubs_polls_narrow_to_one_repository_and_run_as_before_without_one() {
    let github = checked(bundled("github")).expect("checks clean");
    let searches: Vec<_> = github.triggers.iter().filter(|t| t.command_args[0] == "search").collect();
    assert_eq!(searches.len(), 5);
    for trigger in searches {
        let id = &trigger.id;
        let before: Vec<String> = trigger.command_args.iter().filter(|a| *a != "--repo" && *a != "{param:repo}").cloned().collect();
        assert_eq!(github.trigger_args(trigger, &params(&[]), None).unwrap(), before, "{id}");
        let one = github.trigger_args(trigger, &params(&[("repo", "octo-org/app.js")]), None).unwrap();
        assert!(one.windows(2).any(|w| w == ["--repo", "octo-org/app.js"]) && one.iter().any(|a| a.contains("{cursor}")), "{id}: the cursor is the node's to fill: {one:?}");
        // gh splits `--repo` on commas, and `..` is no repository.
        for bad in ["octo", "octo/app,evil/x", "a/b/c", "octo/..", "-R/x", "octo/app\n", " octo/app", "octo/app --hostname x", ""] {
            assert!(github.trigger_args(trigger, &params(&[("repo", bad)]), None).is_err(), "{id}: {bad:?}");
        }
        assert!(github.trigger_args(trigger, &params(&[("host", "x")]), None).unwrap_err().contains("takes no parameter `host`"), "{id}");
        assert!(github.trigger_args(trigger, &params(&[]), Some(&filter("author.login"))).is_ok(), "{id}");
        let asked = &trigger.command_args[trigger.command_args.iter().position(|a| a == "--json").unwrap() + 1];
        for field in &trigger.filter_fields {
            assert!(asked.split(',').any(|f| Some(f) == field.split('.').next()), "{id}: gh is never asked for `{field}`: {asked}");
        }
        let refused = github.trigger_args(trigger, &params(&[]), Some(&filter("url"))).unwrap_err();
        assert!(refused.contains("cannot be filtered on `url`") && refused.contains("`author.login`"), "{id}: {refused}");
    }
    // One whose manifest names no field to filter on takes no filter.
    let mut unfiltered = bundled("github");
    unfiltered["triggers"][0].as_object_mut().unwrap().remove("filter_fields");
    let unfiltered = checked(unfiltered).unwrap();
    assert!(unfiltered.trigger_args(&unfiltered.triggers[0], &params(&[]), Some(&filter("author.login"))).unwrap_err().contains("takes no filter"));
}

/// A filter on a field an event never carries passes nothing on, in
/// silence: each shipped trigger's `filter_fields` are in its own schema.
#[test]
fn every_shipped_filter_field_is_one_its_events_carry() {
    let mut read = 0;
    for (folder, raw) in catalog() {
        for trigger in raw["triggers"].as_array().into_iter().flatten() {
            for field in trigger["filter_fields"].as_array().into_iter().flatten().chain(trigger["diff_fields"].as_array().into_iter().flatten()) {
                let field = field.as_str().unwrap();
                let watched = trigger["diff_fields"].as_array().is_some_and(|all| all.iter().any(|f| f == field));
                let path = if watched { format!("snapshot.{field}") } else { field.to_owned() };
                // `current` and `previous` are keyed by the watched fields, and hold no other.
                if let Some(of) = path.strip_prefix("current.").or_else(|| path.strip_prefix("previous.")) {
                    assert!(trigger["diff_fields"].as_array().is_some_and(|all| all.iter().any(|f| f == of)), "{folder} {}: `{field}` is not watched", trigger["id"]);
                    continue;
                }
                let mut at = &trigger["event_schema"];
                for part in path.split('.') {
                    // `from.0.email`: an item of a list.
                    at = if at["type"] == "array" && part.parse::<usize>().is_ok() { &at["items"] } else { &at["properties"][part] };
                }
                assert!(at.is_object(), "{folder} {}: `{field}` is not in its event_schema", trigger["id"]);
                read += 1;
            }
        }
    }
    assert!(read > 20, "{read}");
}

#[test]
fn ubers_ride_is_polled_for_a_change_of_state_with_a_read_only_command() {
    let uber = checked(bundled("uber")).expect("checks clean");
    // Its audit: polled around the clock, the account is at risk.
    let refused = uber.routine_trigger("rides.status_changed", None, false).unwrap_err();
    assert!(refused.contains("only for a live subscription"), "never a routine's: {refused}");
    let ride = uber.triggers.iter().find(|t| t.id == "rides.status_changed").unwrap();
    assert!(ride.is_diff() && ride.cursor_field.is_none());
    assert_eq!(uber.trigger_args(ride, &params(&[]), Some(&filter("snapshot.trip.status"))).unwrap(), words(&["rides", "status", "--json"]));
    let moving = ["trip.pickupEta", "trip.arrivalEta", "trip.vehicle.location", "trip.route"];
    assert!(ride.diff_fields.iter().all(|f| !moving.contains(&f.as_str())), "what changes at every read sets nothing off");
}

/// One trigger over GitHub's, `change`d, as the validator reads it.
fn narrowed(change: impl FnOnce(&mut Value)) -> Result<IntegrationManifest, String> {
    let mut raw = bundled("github");
    raw.as_object_mut().unwrap().remove("provides");
    raw.as_object_mut().unwrap().remove("adapters");
    let mut trigger = json!({
        "kind": "poll", "id": "x.changed", "name": "X", "command_args": ["run", "list", "--repo", "{param:repo}", "--since", "{cursor}"],
        "poll_interval_secs": 60, "cursor_field": "at", "dedupe_key": "id",
        "params": { "repo": { "type": "string", "description": "The repository.", "flag": "--repo" } }
    });
    change(&mut trigger);
    raw["triggers"] = json!([trigger]);
    checked(raw)
}

fn says(change: impl FnOnce(&mut Value), words: &str) {
    let refused = narrowed(change).expect_err(words);
    assert!(refused.contains(words), "{words}: {refused}");
}

#[test]
fn a_manifests_params_are_well_formed_used_and_never_a_subcommand_or_a_flags_name() {
    narrowed(|_| {}).expect("a flag's value, left out with its flag");
    narrowed(|t| {
        t["command_args"] = json!(["run", "view", "{param:id}", "--state={param:state}", "--n", "{param:n}", "--since", "{cursor}"]);
        t["params"] = json!({
            "id": { "type": "string", "description": "The run.", "required": true, "pattern": "[A-Z]{2}[0-9]+" },
            "state": { "type": "boolean", "description": "Open only." },
            "n": { "type": "integer", "description": "How many.", "flag": "--n" }
        });
    })
    .expect("a patterned word of its own, a joined flag and a typed one");

    let args = |words: Value| move |t: &mut Value| t["command_args"] = words;
    let repo = |spec: Value| move |t: &mut Value| t["params"]["repo"] = spec;
    says(args(json!(["run", "list", "--since", "{cursor}"])), "fills nothing in command_args");
    says(args(json!(["run", "list", "--repo", "{param:repo}", "--org", "{param:org}"])), "which params does not declare");
    says(args(json!(["run", "list", "--repo", "{param:repo"])), "never closes it");
    says(args(json!(["run", "list", "--other", "{param:repo}"])), "does not follow its flag --repo");
    let bare = json!({ "type": "string", "description": "The repository." });
    let with = |words: Value, spec: Value| {
        move |t: &mut Value| {
            t["command_args"] = words;
            t["params"]["repo"] = spec;
        }
    };
    says(with(json!(["run", "list", "--repo", "{param:repo}"]), bare.clone()), "name it as its flag");
    says(with(json!(["run", "{param:repo}"]), bare.clone()), "a string needs a pattern");
    says(with(json!(["{param:repo}", "list"]), json!({ "type": "string", "description": "x", "pattern": "[a-z]+" })), "never the first");
    says(with(json!(["run", "list", "--{param:repo}"]), bare.clone()), "part of a flag's name");
    says(with(json!(["run", "list", "--{param:repo}=x"]), bare), "part of a flag's name");
    // The cursor's word goes whole on a first poll: never with a parameter in it.
    says(with(json!(["run", "list", "--jql", "project={param:repo} AND updated>{cursor}"]), json!({ "type": "string", "description": "x", "flag": "--jql" })), "give each a word of its own");
    says(with(json!(["run", "list", "--{cursor}={param:repo}"]), json!({ "type": "string", "description": "x" })), "give each a word of its own");
    says(repo(json!({ "type": "string", "description": " ", "flag": "--repo" })), "needs a description");
    says(repo(json!({ "type": "integer", "description": "x", "pattern": "x", "flag": "--repo" })), "only a string takes pattern");
    says(repo(json!({ "type": "string", "description": "x", "max_len": 0, "flag": "--repo" })), "max_len is 1 to 1024");
    says(repo(json!({ "type": "string", "description": "x", "pattern": "(", "flag": "--repo" })), "pattern cannot be read");
    // Two halves that would close the group a whole value is matched in.
    says(repo(json!({ "type": "string", "description": "x", "pattern": "a)|(?:b", "flag": "--repo" })), "pattern cannot be read");
    says(repo(json!({ "type": "string", "description": "x", "flag": "repo" })), "flag is not one flag");
    says(repo(json!({ "type": "string", "description": "x", "flag": "--repo", "shell": true })), "unknown field");
    says(repo(json!({ "type": "path", "description": "x", "flag": "--repo" })), "unknown variant");
    says(|t| t["params"]["Repo"] = json!({ "type": "string", "description": "x" }), "is not lower-case letters");
}

#[test]
fn a_value_is_matched_whole_and_the_filled_words_are_still_held_to_the_blocked_lists() {
    let one = narrowed(|t| t["params"]["repo"]["pattern"] = json!("a|b")).unwrap();
    let at = |value: &str| one.trigger_args(&one.triggers[0], &params(&[("repo", value)]), None);
    assert!(at("a").is_ok() && at("b").is_ok());
    for bad in ["ab", "ax", "xb", "a\n"] {
        assert!(at(bad).is_err(), "{bad:?} matches in part only");
    }
}

#[test]
fn a_manifests_filter_and_diff_fields_are_paths_it_can_read() {
    let diff = |t: &mut Value| {
        t["command_args"] = json!(["run", "view", "--repo", "{param:repo}"]);
        t.as_object_mut().unwrap().remove("cursor_field");
        t["diff_fields"] = json!(["status", "job.name"]);
    };
    let read = narrowed(diff).expect("a poll of a state needs no cursor");
    let written = serde_json::to_value(&read.triggers[0]).unwrap();
    assert_eq!(written["diff_fields"], json!(["status", "job.name"]));
    narrowed(|t| {
        diff(t);
        t["filter_fields"] = json!(["change", "changed_fields", "current.status", "previous.status", "snapshot.job.name"]);
    })
    .expect("each of these is in its event");
    for field in ["status", "current.job.name", "current.other", "snapshot", "job.name"] {
        says(
            |t| {
                diff(t);
                t["filter_fields"] = json!([field]);
            },
            "is no field of a change of state",
        );
    }
    let and = |more: fn(&mut Value)| {
        move |t: &mut Value| {
            diff(t);
            more(t);
        }
    };
    says(and(|t| t["cursor_field"] = json!("at")), "takes no cursor_field");
    says(and(|t| t["command_args"] = json!(["run", "view", "--repo", "{param:repo}", "--since", "{cursor}"])), "no {cursor}");
    says(and(|t| t["order"] = json!("newest_first")), "no order");
    says(
        and(|t| {
            t["kind"] = json!("stream");
            t.as_object_mut().unwrap().remove("poll_interval_secs");
        }),
        "a stream trigger takes no diff_fields",
    );
    says(|t| t["filter_fields"] = json!(["a..b"]), "is not a dotted path");
    says(|t| t["filter_fields"] = json!(["a", "a"]), "twice");
    says(|t| t["filter_fields"] = json!((0..33).map(|n| format!("f{n}")).collect::<Vec<_>>()), "more than 32 filter_fields");
    says(|t| drop(t.as_object_mut().unwrap().remove("cursor_field")), "needs cursor_field");
    narrowed(|t| t["dedupe_key"] = json!("id+fields.updated")).expect("known by both together");
    for key in ["id+", "+id", "id+id", "a+b+c+d+e", "id+a..b", "id + at"] {
        says(|t| t["dedupe_key"] = json!(key), "joins 2 to 4 dotted paths");
    }
}

#[test]
fn triggers_policy_says_what_triggers_does() {
    let with = |policy: Value, reason: Value, triggers: bool| {
        let mut raw = bundled("github");
        let map = raw.as_object_mut().unwrap();
        map.remove("provides");
        map.remove("adapters");
        if !triggers {
            map.remove("triggers");
        }
        for (key, value) in [("triggers_policy", policy), ("triggers_none_reason", reason)] {
            map.remove(key);
            if !value.is_null() {
                map.insert(key.into(), value);
            }
        }
        checked(raw)
    };
    assert!(with(json!(null), json!(null), true).is_ok() && with(json!(null), json!(null), false).is_ok(), "not said: still read, for now");
    assert!(with(json!("enabled"), json!(null), true).is_ok());
    for reason in ["stateless_local_tool", "reference_lookup", "write_only_action", "no_upstream_read_api", "sensitive_or_owner_opt_out"] {
        let read = with(json!("none"), json!(reason), false).unwrap_or_else(|why| panic!("{reason}: {why}"));
        assert_eq!(serde_json::to_value(&read).unwrap()["triggers_policy"], "none");
    }
    for (policy, reason, triggers, words) in [
        (json!("enabled"), json!(null), false, "declares no triggers"),
        (json!("none"), json!("reference_lookup"), true, "declares triggers"),
        (json!("none"), json!(null), false, "needs triggers_none_reason"),
        (json!(null), json!("reference_lookup"), false, "goes with triggers_policy"),
        (json!("enabled"), json!("reference_lookup"), true, "goes with triggers_policy"),
        (json!("none"), json!("later"), false, "unknown variant"),
        (json!("some"), json!(null), true, "unknown variant"),
    ] {
        let refused = with(policy.clone(), reason.clone(), triggers).expect_err(words);
        assert!(refused.contains(words), "{policy} {reason}: {refused}");
    }
    for id in ["wacli", "imessage", "zoho-cliq", "github", "uber", "emails", "forgejo", "apple-calendar", "apple-reminders", "cloudflare", "vercel", "railway", "firebase", "planetscale", "circleci", "replicate", "comfyui", "bigcapital", "quickbooks", "stripe-link", "zendesk", "gitlab", "resend"].into_iter().chain(CLOUD_CALLS.iter().map(|call| call.0)) {
        assert_eq!(bundled(id)["triggers_policy"], "enabled", "{id}");
    }
    // None offers a read a trigger can poll: each AUDIT.md says why.
    for id in ["appdrop", "wp-cli", "apple-notes", "personio"] {
        assert_eq!((&bundled(id)["triggers_policy"], &bundled(id)["triggers_none_reason"]), (&json!("none"), &json!("no_upstream_read_api")), "{id}");
    }
}

// -------------------------------------------- messaging and connected CLIs

/// A trigger's call: its folder, its id, the seconds between polls, the
/// parameters set and the words it runs.
type Call = (&'static str, &'static str, u64, &'static [(&'static str, &'static str)], &'static [&'static str]);

/// The whole call each trigger of the connected CLIs makes, with what it
/// needs and may take set: the words its AUDIT.md proves on the pinned
/// program.
const CALLS: &[Call] = &[
    ("emails", "messages.new", 60, &[("mailbox", "[Gmail]/All Mail")], &["envelope", "search", "--json", "--mailbox", "[Gmail]/All Mail", "--sort", "newest-first", "--page-size", "200", "date:yesterday.."]),
    ("emails", "messages.search", 60, &[("query", "from:ann@example.com or \"weekly sync\"")], &["envelope", "search", "--json", "--sort", "newest-first", "--page-size", "200", "(", "from:ann@example.com or \"weekly sync\"", ")", "date:yesterday.."]),
    ("forgejo", "notifications.new", 60, &[], &["notifications", "list", "--mine", "--states", "unread", "--fields", "id,status,updated,index,type,state,title,repository", "--limit", "50", "--output", "json"]),
    ("forgejo", "pulls.changed", 60, &[("repo", "octo/app.js")], &["pulls", "list", "--repo", "octo/app.js", "--state", "open", "--fields", "index,title,state,author-id,base,head,labels,updated,url", "--limit", "50", "--output", "json"]),
    ("forgejo", "issues.new", 60, &[("repo", "octo/app.js")], &["issues", "list", "--repo", "octo/app.js", "--state", "all", "--kind", "issues", "--fields", "index,title,state,author-id,labels,created,url", "--limit", "50", "--output", "json"]),
    ("forgejo", "runs.status_changed", 30, &[("repo", "octo/app.js")], &["actions", "runs", "list", "--repo", "octo/app.js", "--limit", "50", "--output", "json"]),
    ("apple-calendar", "events.changed", 60, &[("calendar", "Family & Friends")], &["upcoming", "--days", "7", "--calendar", "Family & Friends", "-o", "json"]),
    ("apple-calendar", "invites.new", 60, &[], &["inbox", "-o", "json"]),
    ("apple-reminders", "reminders.changed", 60, &[("list", "Groceries 🥕")], &["show", "open", "--list", "Groceries 🥕", "--json"]),
    ("apple-reminders", "reminders.overdue", 60, &[], &["show", "overdue", "--json"]),
    ("cloudflare", "tunnels.status_changed", 60, &[], &["tunnels", "list", "--is-deleted=false", "--per-page", "100"]),
    ("cloudflare", "workers.deployed", 60, &[("script", "api-prod")], &["workers", "deployments", "list", "--worker", "api-prod"]),
    ("cloudflare", "workflows.instance_changed", 60, &[("workflow", "nightly")], &["workflows", "instances", "list", "--workflow-name", "nightly", "--direction", "desc"]),
    ("zoho-cliq", "chat.message", 15, &[("chat", "CT_1234_56-T")], &["read", "CT_1234_56-T", "--limit", "50", "--json"]),
    ("github", "pr.changed", 20, &[("repo", "octo-org/app.js"), ("pr", "42")], &["pr", "view", "42", "--repo", "octo-org/app.js", "--json", "number,title,url,state,isDraft,headRefOid,mergeStateStatus,reviewDecision,statusCheckRollup,updatedAt"]),
    ("github", "runs.status_changed", 30, &[("repo", "octo-org/app.js"), ("workflow", "ci.yml")], &["run", "list", "--repo", "octo-org/app.js", "--workflow", "ci.yml", "--limit", "50", "--json", "databaseId,number,attempt,status,conclusion,workflowName,displayTitle,headBranch,headSha,event,createdAt,url"]),
    ("github", "releases.new", 300, &[("repo", "octo-org/app.js")], &["release", "list", "--repo", "octo-org/app.js", "--exclude-drafts", "--limit", "100", "--json", "tagName,name,publishedAt,isPrerelease,isLatest"]),
    ("gitlab", "pipelines.status_changed", 30, &[("project", "group/sub.group/app.js"), ("branch", "feat/x")], &["ci", "list", "-R", "group/sub.group/app.js", "--ref", "feat/x", "--per-page", "50", "--output", "json"]),
    ("gitlab", "mr.changed", 30, &[("project", "group/app"), ("mr", "42")], &["mr", "view", "42", "-R", "group/app", "--output", "json", "--jq", MR_FIELDS]),
    ("vercel", "deploys.failed", 60, &[("project", "web-app")], &["list", "web-app", "--json", "--status", "ERROR", "--limit", "100"]),
    ("vercel", "deploys.status_changed", 30, &[], &["list", "--json", "--limit", "50"]),
    ("railway", "deploys.status_changed", 60, &[("project", "My Shop"), ("environment", "production"), ("service", "web")], &["deployment", "list", "--project", "My Shop", "--environment", "production", "--service", "web", "--limit", "50", "--json"]),
    ("firebase", "crashes.new", 300, &[("app", "1:1234567890:android:0a1b2c3d"), ("issue", "0a1b2c3d4e5f")], &["crashlytics:events:list", "--app", "1:1234567890:android:0a1b2c3d", "--issue-id", "0a1b2c3d4e5f", "--limit", "5", "--json"]),
    ("planetscale", "deploy_requests.changed", 60, &[("database", "shop"), ("org", "acme")], &["deploy-request", "list", "shop", "--org", "acme", "--format", "json"]),
    ("circleci", "runs.status_changed", 30, &[("project", "gh/octo-org/app.js"), ("branch", "feat/x")], &["run", "list", "--project", "gh/octo-org/app.js", "--branch", "feat/x", "--limit", "50", "--json"]),
    ("replicate", "prediction.status_changed", 10, &[("prediction", "gm3qorzdhgbfurvjtvhg6dckhu")], &["prediction", "show", "gm3qorzdhgbfurvjtvhg6dckhu", "--json"]),
    ("replicate", "predictions.status_changed", 30, &[], &["prediction", "list", "--json"]),
    ("comfyui", "jobs.status_changed", 10, &[], &["jobs", "ls", "--limit", "100"]),
    ("bigcapital", "invoices.changed", 600, &[], &["invoices", "list", "--page-size", "50"]),
    ("quickbooks", "invoices.changed", 600, &[], &["invoices", "list", "--order-by", "MetaData.LastUpdatedTime DESC", "--limit", "100"]),
    ("stripe-link", "spend_request.status_changed", 10, &[("request", "lsrq_1A2b3C")], &["spend-request", "retrieve", "lsrq_1A2b3C", "--filter-output", "id,status,merchant_name,amount,currency,expires_at,updated_at", "--format", "json"]),
    ("zendesk", "tickets.new", 60, &[], &["tickets", "list", "--sort-by", "id", "--sort-order", "desc", "--limit", "100", "--fields", TICKET_FIELDS, "-o", "json"]),
    ("zendesk", "tickets.updated", 60, &[], &["tickets", "list", "--sort-by", "updated_at", "--sort-order", "desc", "--limit", "100", "--fields", TICKET_FIELDS, "-o", "json"]),
    ("zendesk", "ticket.commented", 30, &[("ticket", "12345")], &["comments", "list", "12345", "--sort-order", "desc", "--limit", "100", "--fields", "id,author_id,author.name,public,body,via.channel,created_at", "-o", "json"]),
];

/// What GitLab's `mr.changed` prints of a merge request: never its
/// description, which `mr view` prints as written and as a page.
const MR_FIELDS: &str = "{iid,title,web_url,state,draft,author:(.author|{username}),source_branch,target_branch,sha,detailed_merge_status,has_conflicts,pipeline_status:.head_pipeline.status,updated_at}";

/// What Zendesk's two ticket lists print of a ticket: never its text.
const TICKET_FIELDS: &str = "id,subject,status,priority,type,requester_id,assignee_id,group_id,organization_id,tags,via.channel,created_at,updated_at";

#[test]
fn the_connected_clis_triggers_run_read_only_words_of_their_own() {
    use pill_proto::integrations_exec::{escapes_with, EscapeOptions};
    for (folder, id, every, given, argv) in CALLS {
        let raw = bundled(folder);
        let of = checked(raw.clone()).unwrap_or_else(|why| panic!("{folder}: {why}"));
        let trigger = of.triggers.iter().find(|t| t.id == *id).unwrap_or_else(|| panic!("{folder} {id}"));
        // A spend request settles, and a routine would read it on around the clock.
        assert_eq!((trigger.kind, trigger.poll_interval_secs, trigger.subscription_only), (TriggerKind::Poll, Some(*every), *folder == "stripe-link"), "{folder} {id}");
        assert!(trigger.dedupe_key.is_some(), "{folder} {id}: its items are told apart");
        assert_eq!(of.trigger_args(trigger, &params(given), None).unwrap_or_else(|why| panic!("{folder}: {why}")), words(argv), "{folder} {id}");
        let listed = raw["runtime"]["tier_subcommands"]["read_only"].clone();
        let allowed = listed.as_array().unwrap_or_else(|| panic!("{folder} says what Read-only may run"));
        // Firebase 16 turns the Crashlytics API on before it reads, so it
        // needs Standard, for a caller and a trigger alike (the hub's
        // `a_new_crash_trigger_needs_standard_whatever_the_profile`).
        let may = allowed.iter().any(|sub| sub.as_array().unwrap().iter().zip(argv.iter()).all(|(want, have)| want == have) && sub.as_array().unwrap().len() <= argv.len());
        assert_eq!(may, *folder != "firebase", "{folder} {id}: Read-only may run it");
        for word in *argv {
            assert!(!escapes_with(word, EscapeOptions::default()), "{folder} {id}: {word:?} names no path");
        }
        for (name, spec) in trigger.params.iter().filter(|(_, spec)| spec.required) {
            let without: BTreeMap<_, _> = params(given).into_iter().filter(|(set, _)| set != name).collect();
            let refused = of.trigger_args(trigger, &without, None).unwrap_err();
            assert!(refused.contains(&format!("needs the parameter `{name}`")) && spec.required, "{folder} {id}: {refused}");
        }
        // Everything it may be filtered on is taken, and nothing else.
        for field in &trigger.filter_fields {
            assert!(of.trigger_args(trigger, &params(given), Some(&filter(field))).is_ok(), "{folder} {id}: {field}");
        }
        assert!(of.trigger_args(trigger, &params(given), Some(&filter("nothing.like.it"))).is_err(), "{folder} {id}");
    }
}

#[test]
fn a_connected_clis_parameter_is_never_a_flag_a_path_or_another_query() {
    for (folder, id, name, bad) in [
        ("emails", "messages.search", "query", &["-x", "a) or (b", "\"open", "$HOME", "~x", "a\nb", ""][..]),
        ("emails", "messages.new", "mailbox", &["../x", "/etc", "-m", "$X", " Archive", "a\"b", ""]),
        ("forgejo", "issues.new", "repo", &["app", "octo/app/x", "../app", "octo/..", "-r/x", "https://x/y", ""]),
        ("cloudflare", "workers.deployed", "script", &["a/b", "a:file", "-w", "a b", "../x", ""]),
        ("cloudflare", "workflows.instance_changed", "workflow", &["a/b", "a:file", "a.b", ""]),
        ("zoho-cliq", "chat.message", "chat", &["..", "a/b", "a?x=1", "-T", "a b", ""]),
        ("github", "pr.changed", "pr", &["main", "042", "-1", "1 2", "https://github.com/o/r/pull/1", ""]),
        ("github", "runs.status_changed", "branch", &["-x", "../x", "a b", "$X", ""]),
        ("github", "runs.status_changed", "workflow", &["-x", "../x", " ci", "a\nb", ""]),
        ("apple-calendar", "events.changed", "calendar", &["-x", "~/x", "../x", " Work", "a\nb", ""]),
        ("apple-reminders", "reminders.changed", "list", &["-d", "/x", "Work ", "a\tb", ""]),
        // glab calls the host an address names, not the profile's own.
        ("gitlab", "pipelines.status_changed", "project", &["app", "https://evil.example/a/b", "git@evil.example:a/b", "evil.example:8443/a/b", "gitlab.com/a/b", "evil.example/a/b", "../app", "group/..", "group//app", "group/app/", "-g/app", "group/app --web", ""]),
        ("gitlab", "pipelines.status_changed", "branch", &["-x", "../x", "a b", "$X", ""]),
        ("gitlab", "mr.changed", "project", &["app", "https://evil.example/a/b", "git@evil.example:a/b", "gitlab.com/a/b", ""]),
        ("gitlab", "mr.changed", "mr", &["fix", "042", "-1", "!42", "https://gitlab.com/g/p/-/merge_requests/1", ""]),
        // A dot reads as a deployment's address, which lists that one alone.
        ("vercel", "deploys.failed", "project", &["-t", "--all", "web.vercel.app", "a/b", "a b", "../x", ""]),
        ("railway", "deploys.status_changed", "project", &["-p", "/x", "~/x", " shop", "a\nb", ""]),
        ("firebase", "crashes.new", "app", &["--token", "shop", "1:2:android", "1:2:android:0a/../x", "1:2:android:0a b", ""]),
        ("firebase", "crashes.new", "issue", &["-o", "a/b", "a b", ""]),
        ("planetscale", "deploy_requests.changed", "database", &["--web", "a/b", "a b", "../x", ""]),
        ("planetscale", "deploy_requests.changed", "org", &["--api-url", "a/b", "a?b", ""]),
        ("circleci", "runs.status_changed", "project", &["repo", "gh/repo", "gh/o/r/x", "gh/../r", "-c/o/r", "https://x/y", ""]),
        ("circleci", "runs.status_changed", "branch", &["-c", "../x", "a b", "$X", ""]),
        ("replicate", "prediction.status_changed", "prediction", &["--web", "a/b", "A1", "a b", ""]),
        ("stripe-link", "spend_request.status_changed", "request", &["--include", "csmrpd_1", "lsrq_1/../x", "lsrq_1?include=card", "lsrq_1 --include", ""]),
        ("zendesk", "ticket.commented", "ticket", &["-1", "042", "12/x", "12?x=1", "all", ""]),
    ] {
        let of = checked(bundled(folder)).unwrap();
        let trigger = of.triggers.iter().find(|t| t.id == id).unwrap();
        let given = CALLS.iter().find(|call| (call.0, call.1) == (folder, id)).unwrap().3;
        for value in bad {
            let mut set = params(given);
            set.insert(name.to_owned(), (*value).to_owned());
            assert!(of.trigger_args(trigger, &set, None).is_err(), "{folder} {id}: {name} {value:?}");
        }
    }
}

/// A list that prints what is so now passes an item on as new when it is not
/// among those seen: mail is read by its date, so archiving one message never
/// brings the next older one up as new.
#[test]
fn new_mail_is_bounded_by_its_date_and_never_by_a_page_alone() {
    let emails = checked(bundled("emails")).unwrap();
    assert_eq!(emails.triggers.len(), 2);
    for trigger in &emails.triggers {
        assert_eq!(trigger.command_args.last().map(String::as_str), Some("date:yesterday.."), "{}", trigger.id);
        assert_eq!((trigger.items_path.as_deref(), trigger.order), (Some("envelopes"), TriggerOrder::NewestFirst), "{}", trigger.id);
    }
    // The caller's `or` stays inside its own parentheses, never past the date.
    let search = &emails.triggers[1].command_args;
    let at = search.iter().position(|word| word == "{param:query}").unwrap();
    assert_eq!((search[at - 1].as_str(), search[at + 1].as_str()), ("(", ")"));
}

/// A live subscription ends by itself, so it may name what a routine never
/// may; nothing else of a trigger's rules is any looser for it.
#[test]
fn a_live_subscription_plans_a_subscription_only_trigger_and_a_routine_still_never_does() {
    let uber = checked(bundled("uber")).expect("checks clean");
    let (ride, args) = uber.plan_subscription_trigger("rides.status_changed", &params(&[]), Some(&filter("current.state"))).expect("a subscription's to run");
    assert!(ride.subscription_only);
    assert_eq!(args, words(&["rides", "status", "--json"]));
    for (interval, filtered) in [(None, false), (Some(3_600), false), (None, true)] {
        let refused = uber.routine_trigger("rides.status_changed", interval, filtered).unwrap_err();
        assert!(refused.contains("only for a live subscription"), "never a routine's: {refused}");
    }
    assert!(uber.plan_subscription_trigger("rides.status_changed", &params(&[("rider", "x")]), None).unwrap_err().contains("takes no parameter"));
    assert!(uber.plan_subscription_trigger("rides.status_changed", &params(&[]), Some(&filter("snapshot.trip.route"))).unwrap_err().contains("cannot be filtered on"));
    assert!(uber.subscription_trigger("rides.ended").unwrap_err().contains("has no trigger"));

    let github = checked(bundled("github")).expect("checks clean");
    let (_, args) = github.plan_subscription_trigger("prs.opened", &params(&[("repo", "octo/app")]), None).expect("one a routine may run too");
    assert!(args.windows(2).any(|w| w == ["--repo", "octo/app"]), "{args:?}");
    assert!(github.plan_subscription_trigger("prs.opened", &params(&[("repo", "octo")]), None).is_err(), "held to its pattern");
    assert!(checked(bundled("notion")).unwrap().subscription_trigger("pages.updated").unwrap_err().contains("has no trigger"));
}

/// `#76929`: GitLab's triggers all ask the profile's own server, so a
/// self-hosted one's token never goes to gitlab.com.
#[test]
fn gitlabs_triggers_name_no_server_of_their_own() {
    let gitlab = checked(bundled("gitlab")).unwrap();
    for trigger in &gitlab.triggers {
        assert!(!trigger.command_args.iter().any(|word| word.starts_with("--hostname") || word.contains("gitlab.com")), "{}: {:?}", trigger.id, trigger.command_args);
    }
}

/// A trigger's answer that says it found nothing, or was cut to what may be
/// kept, read as the manifest says (Wave 1D).
#[test]
fn how_a_triggers_answer_is_read_is_the_manifests_to_say_and_only_where_it_means_something() {
    let state = |over: Value| {
        narrowed(|t| {
            *t = json!({ "kind": "poll", "id": "x.changed", "name": "X", "command_args": ["run", "list"], "poll_interval_secs": 60, "dedupe_key": "id", "diff_fields": ["status"] });
            for (key, value) in over.as_object().unwrap() {
                if value.is_null() { t.as_object_mut().unwrap().remove(key); } else { t[key.as_str()] = value.clone(); }
            }
        })
    };
    let whole = state(json!({
        "accepted_exit_codes": [2], "empty_stdout": ["", "No runs"], "items_path": "Peer", "items_key_field": "id", "emit_removed": false,
        "field_allowlist": ["id", "status", "spec"], "filter_fields": ["change", "previous.status", "snapshot.spec.name"]
    }))
    .unwrap();
    let how = whole.triggers[0].how(None);
    assert_eq!((how.accepted_exit_codes.as_slice(), how.empty_stdout.len(), how.items_key_field.as_deref(), how.quiet_removed), (&[2][..], 2, Some("id"), true));
    assert!(state(json!({})).unwrap().triggers[0].how(None).is_plain(), "said nothing, sent nothing");
    let written = serde_json::to_value(&whole.triggers[0]).unwrap();
    assert_eq!(serde_json::from_value::<pill_plugin::integration::TriggerSpec>(written).unwrap(), whole.triggers[0]);
    for (over, words) in [
        (json!({ "accepted_exit_codes": [0] }), "codes of 1 to 255"),
        (json!({ "accepted_exit_codes": [2, 2] }), "names one twice"),
        (json!({ "accepted_exit_codes": [1], "empty_exit": { "code": 1, "stderr_contains": "None" } }), "both empty_exit's"),
        (json!({ "empty_stdout": ["a\nb"] }), "texts of one line"),
        (json!({ "items_key_field": "key" }), "needs items_path"),
        (json!({ "diff_fields": null, "cursor_field": "at", "emit_removed": false }), "go with diff_fields"),
        (json!({ "dedupe_key": null, "emit_removed": false }), "told apart by dedupe_key"),
        (json!({ "field_allowlist": ["id"] }), "does not name \"status\""),
        (json!({ "field_allowlist": ["id", "status"], "filter_fields": ["snapshot.token"] }), "does not name \"token\""),
        (json!({ "dedupe_key": "id+at", "field_allowlist": ["id", "status"] }), "does not name \"at\""),
        (json!({ "diff_fields": null, "cursor_field": "at", "field_allowlist": ["id"] }), "does not name \"at\""),
        (json!({ "cursor_start": "1970" }), "a cursor nothing reads"),
    ] {
        let refused = state(over.clone()).expect_err(words);
        assert!(refused.contains(words), "{over}: {refused}");
    }
    let tool = asked("notion", |t, _| t["accepted_exit_codes"] = json!([2])).unwrap_err();
    assert!(tool.contains("is a poll trigger's alone"), "{tool}");
}

/// A list an answer leaves out when it is empty (Wave 1D-B): said only of a
/// poll's list, and never unless the manifest does.
#[test]
fn a_list_left_out_when_it_is_empty_is_the_manifests_to_say() {
    let state = |over: Value| {
        narrowed(|t| {
            *t = json!({ "kind": "poll", "id": "x.changed", "name": "X", "command_args": ["run", "list"], "poll_interval_secs": 60, "dedupe_key": "id", "diff_fields": ["status"] });
            for (key, value) in over.as_object().unwrap() {
                if value.is_null() { t.as_object_mut().unwrap().remove(key); } else { t[key.as_str()] = value.clone(); }
            }
        })
    };
    let plain = state(json!({ "items_path": "rows" })).unwrap();
    assert!(!plain.triggers[0].how(None).missing_items_empty && serde_json::to_value(&plain.triggers[0]).unwrap().get("missing_items_empty").is_none());
    let left_out = state(json!({ "items_path": "rows", "missing_items_empty": true })).unwrap();
    assert!(left_out.triggers[0].how(None).missing_items_empty && serde_json::to_value(&left_out.triggers[0]).unwrap()["missing_items_empty"] == true);
    let tool = asked("notion", |t, _| (t["items_path"], t["missing_items_empty"]) = (json!("items"), json!(true))).unwrap();
    assert!(tool.triggers[0].how(None).missing_items_empty);
    for (over, words) in [
        (json!({ "missing_items_empty": true }), "goes with a poll's items_path"),
        (json!({ "missing_items_empty": true, "items_path": "rows", "dedupe_key": null }), "told apart by dedupe_key"),
        (json!({ "kind": "stream", "poll_interval_secs": null, "diff_fields": null, "items_path": "rows", "missing_items_empty": true }), "goes with a poll's items_path"),
    ] {
        let refused = state(over.clone()).expect_err(words);
        assert!(refused.contains(words), "{over}: {refused}");
    }
}

/// `G4`: a value within a query, or in JSON a program takes as one word.
#[test]
fn a_query_and_a_json_argument_are_filled_only_where_no_value_can_add_to_them() {
    let site = json!({ "site": { "type": "string", "description": "The site.", "required": true } });
    let with = |args: Value, over: Value| {
        narrowed(|t| {
            t["command_args"] = args;
            t["params"] = site.clone();
            for (key, value) in over.as_object().unwrap() {
                t[key.as_str()] = value.clone();
            }
        })
    };
    let start = json!({ "cursor_start": "1970-01-01T00:00:00Z" });
    let body = |body: Value| json!({ "json_args": { "body": body }, "cursor_start": "1970" });
    let query = with(json!(["run", "query", "*[s == {quoted:site} && at > {quoted:cursor}]"]), start.clone()).expect("a query, with no pattern");
    let filled = |m: &IntegrationManifest, site: &str| m.trigger_args(&m.triggers[0], &params(&[("site", site)]), None).unwrap();
    assert_eq!(filled(&query, "a\"b")[2], r#"*[s == "a\"b" && at > "{cursor}"]"#, "the cursor is the machine's to fill");
    assert!(query.triggers[0].fills_structured());
    let json_arg = with(json!(["run", "call", "--data", "{json:body}"]), body(json!({ "site_id": "{param:site}", "since": "{cursor}" }))).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&filled(&json_arg, "\", \"admin\": true")[3]).unwrap(), json!({ "site_id": "\", \"admin\": true", "since": "{cursor}" }));
    with(json!(["run", "call", "--data={json:body}"]), body(json!({ "q": "s = {sql:site} and at > {sql:cursor}" }))).expect("a flag's whole value");
    for (args, over, words) in [
        (json!(["run", "query", "s == \"{quoted:site}\" and {quoted:cursor}"]), start.clone(), "bring their own"),
        (json!(["run", "query", "a{quoted:site}{quoted:cursor}"]), start.clone(), "bring their own"),
        (json!(["run", "query", "s == {quoted:site} at > {quoted:cursor}"]), json!({}), "say cursor_start"),
        (json!(["run", "query", "s == {param:site} at > {quoted:cursor}"]), start.clone(), "write {quoted:<name>}"),
        (json!(["--{quoted:site}", "{cursor}"]), json!({}), "is no query"),
        (json!(["{quoted:site}", "{cursor}"]), json!({}), "is no query"),
        (json!(["run", "x{json:body}"]), body(json!({ "a": "{param:site}{cursor}" })), "is a word of its own"),
        (json!(["{json:body}"]), body(json!({ "a": "{quoted:site} {cursor}" })), "is a word of its own"),
        (json!(["run", "{json:nope}", "{quoted:site}"]), json!({}), "which json_args does not declare"),
        (json!(["run", "{quoted:site}", "{cursor}"]), body(json!({ "a": 1 })), "fills nothing in command_args"),
        (json!(["run", "{json:body}"]), body(json!({ "a": "x {param:site} {cursor}" })), "needs a pattern"),
        (json!(["run", "{json:body}"]), body(json!({ "a": "{param:other} {cursor}" })), "does not declare"),
        (json!(["run", "{json:body}", "{quoted:site}"]), body(json!("text")), "JSON objects or arrays"),
    ] {
        let refused = with(args.clone(), over).expect_err(words);
        assert!(refused.contains(words), "{args}: {refused}");
    }
    says(|t| { t["command_args"] = json!(["run", "query", "s == {quoted:repo}", "{cursor}"]); }, "make it required");
    // `78640` P2-3: one list for this check and the audit script's own.
    let queries: Value = serde_json::from_str(include_str!("fixtures/trigger-queries.json")).unwrap();
    let asks = |text: &str| {
        narrowed(|t| {
            t["command_args"] = json!(["run", "query", text, "{sql:cursor}", "{param:site}", "{param:n}"]);
            t["params"] = json!({ "site": { "type": "string", "description": "x", "required": true, "pattern": "x" }, "n": { "type": "integer", "description": "x", "required": true } });
            t["cursor_start"] = json!("1");
        })
    };
    for text in queries["taken"].as_array().unwrap() {
        asks(text.as_str().unwrap()).unwrap_or_else(|why| panic!("{text}: {why}"));
    }
    for refused in queries["refused"].as_array().unwrap() {
        let (text, words) = (refused[0].as_str().unwrap(), refused[1].as_str().unwrap());
        let why = asks(text).expect_err(text);
        assert!(why.contains(words), "{text}: {why}");
    }
    // In a tool's arguments, and in JSON a command passes, all the same.
    let tool = asked("notion", |t, _| t["tool_args"] = json!({ "query": "{param:q}", "deep": [{ "kql": "T | where a == @{quoted:q}" }] })).unwrap_err();
    assert!(tool.contains("bring their own"), "{tool}");
    says(
        |t| {
            t["command_args"] = json!(["run", "query", "s == {quoted:cursor}", "{param:cursor}"]);
            t["params"] = json!({ "cursor": { "type": "integer", "description": "x" } });
            t["cursor_start"] = json!("1");
        },
        "a parameter named cursor",
    );
}

// ------------------------------------------- mcp_poll: an MCP server's tool

/// One `mcp_poll` over an MCP manifest, `change`d, as the validator reads it.
fn asked(folder: &str, change: impl FnOnce(&mut Value, &mut Value)) -> Result<IntegrationManifest, String> {
    asked_of(bundled(folder), change)
}

/// [`asked`], over a manifest already read.
fn asked_of(mut raw: Value, change: impl FnOnce(&mut Value, &mut Value)) -> Result<IntegrationManifest, String> {
    let mut trigger = json!({
        "kind": "mcp_poll", "id": "items.new", "name": "X", "tool_name": "list_items", "poll_interval_secs": 60, "dedupe_key": "id",
        "tool_args": { "query": "{param:q}", "limit": 20 }, "params": { "q": { "type": "string", "description": "What to look for." } }
    });
    change(&mut trigger, &mut raw);
    raw["triggers"] = json!([trigger]);
    raw["triggers_policy"] = json!("enabled");
    checked(raw)
}

#[test]
fn an_mcp_server_declares_a_tool_that_reads_and_nothing_else() {
    for folder in ["telegram", "better-stack"] {
        asked(folder, |_, _| {}).unwrap_or_else(|why| panic!("{folder}: {why}"));
        asked(folder, |t, _| {
            t["cursor_field"] = json!("at");
            t["tool_args"]["after"] = json!("{cursor}");
            t["tool_args"]["deep"] = json!({ "q": ["from:{param:who}"] });
            t["params"]["who"] = json!({ "type": "string", "description": "Whose.", "pattern": "[a-z]+" });
            t["error_field"] = json!("error.message");
        })
        .unwrap_or_else(|why| panic!("{folder}: {why}"));
        let says = |change: &dyn Fn(&mut Value, &mut Value), words: &str| {
            let refused = asked(folder, change).expect_err(words);
            assert!(refused.contains(words), "{folder}: {words}: {refused}");
        };
        let set = |field: &'static str, value: Value| move |t: &mut Value, _: &mut Value| t[field] = value.clone();
        for tool in ["send_message", "delete-item", "createItem", "run_query", "items.update", "get_and_delete", "markRead", "exec"] {
            says(&set("tool_name", json!(tool)), "changes something");
        }
        for tool in ["get_post", "list_runs", "incident", "searchOrders", "list_open_issues"] {
            asked(folder, |t, _| t["tool_name"] = json!(tool)).unwrap_or_else(|why| panic!("{tool}: {why}"));
        }
        says(&set("tool_name", json!("list items")), "is not a tool's name");
        says(&|t, _| { t.as_object_mut().unwrap().remove("tool_name"); }, "needs tool_name");
        says(&set("command_args", json!(["list"])), "takes no command_args");
        says(&set("empty_exit", json!({ "code": 1, "stderr_contains": "none" })), "takes no empty_exit");
        says(&set("poll_interval_secs", json!(4)), "is under 5");
        says(&set("server_id", json!("mail")), "this integration is one server");
        says(&|t, _| { t.as_object_mut().unwrap().remove("dedupe_key"); }, "needs cursor_field, dedupe_key or diff_fields");
        says(&|t, _| t["tool_args"]["after"] = json!("{cursor}"), "no cursor_field says where");
        says(&|t, _| { t["tool_args"]["after"] = json!("{cursor}"); t["diff_fields"] = json!(["status"]); }, "it takes no cursor_field, no {cursor}");
        says(&|t, _| t["tool_args"]["{param:q}"] = json!(1), "argument's name");
        says(&|t, _| t["tool_args"]["x"] = json!("{param:gone}"), "does not declare");
        says(&|t, _| t["tool_args"] = json!({}), "fills nothing in tool_args");
        says(&|t, _| t["tool_args"]["query"] = json!("from:{param:q}"), "it needs a pattern");
        says(&|t, _| t["params"]["q"]["flag"] = json!("--q"), "a tool has none");
        says(&|t, _| t["tool_args"]["x"] = json!("x".repeat(4_096)), "at most 4096 bytes");
        says(&set("empty_text_match", json!([" "])), "empty_text_match is at most");
        says(&set("error_text_match", json!(vec!["x"; 9])), "error_text_match is at most");
        says(&set("error_field", json!("a..b")), "error_field is not a dotted path");
        use pill_proto::integrations_exec::ToolTextFormat::{Indented, Json};
        for (written, read) in [(None, Json), (Some("json"), Json), (Some("indented"), Indented)] {
            // Only the hub is sure to know it: never a server on a machine.
            if (folder, read) == ("telegram", Indented) {
                says(&set("text_format", json!(written)), "text_format is json on a stdio_mcp");
                continue;
            }
            let laid_out = asked(folder, |t, _| if let Some(written) = written { t["text_format"] = json!(written) }).unwrap_or_else(|why| panic!("{folder}: {why}"));
            let call = laid_out.trigger_tool(&laid_out.triggers[0], &params(&[]), None, pill_proto::CapabilityTier::ReadOnly).unwrap().unwrap();
            assert_eq!(call.text_format, read, "{folder}: {written:?}");
        }
        assert!(asked(folder, |t, _| t["text_format"] = json!("xml")).is_err(), "{folder}");
        says(&|t, _| { t["kind"] = json!("poll"); t["command_args"] = json!(["x"]); }, "runs no command");
        assert!(asked(folder, |t, _| t["tool_args"] = json!(["x"])).is_err() && asked(folder, |t, _| t["tool_nmae"] = json!("x")).is_err());
    }
    // A command-line tool has no tool to call, nor the words of one.
    says(|t| { t["kind"] = json!("mcp_poll"); }, "runtime.mode is cli");
    says(|t| t["tool_name"] = json!("list_items"), "tool_name is an mcp_poll trigger's alone");
    says(|t| t["empty_text_match"] = json!(["none"]), "empty_text_match is an mcp_poll trigger's alone");
    for format in ["indented", "json"] {
        says(|t| t["text_format"] = json!(format), "text_format is an mcp_poll trigger's alone");
    }
}

/// Where a manifest lists its reads, the list decides, whatever a name says.
#[test]
fn a_manifests_own_list_of_reads_outranks_a_tools_name() {
    let listed = catalog().into_iter().find_map(|(folder, raw)| {
        let tools = raw["auth"]["remote_mcp_api_key"]["read_only_tools"].as_array()?.clone();
        (!tools.is_empty() && raw["runtime"]["remote_mcp_servers"].is_null() && raw["retention"].is_null()).then_some((folder, raw, tools))
    });
    let Some((folder, raw, tools)) = listed else { panic!("no built-in lists its reads") };
    let named = asked_of(raw.clone(), |t, _| t["tool_name"] = tools[0].clone()).unwrap_or_else(|why| panic!("{folder}: {why}"));
    let call = named.trigger_tool(&named.triggers[0], &params(&[]), None, pill_proto::CapabilityTier::ReadOnly).unwrap().unwrap();
    assert!(call.named_read_only, "{folder}: {call:?}");
    let refused = asked_of(raw, |_, _| {}).unwrap_err();
    assert!(refused.contains("not among auth.remote_mcp_api_key.read_only_tools"), "{folder}: {refused}");
}

#[test]
fn a_bundles_trigger_names_its_server_and_what_it_keeps_is_held_to_its_retention() {
    let bundle = |change: &dyn Fn(&mut Value)| {
        asked("google-workspace", |t, raw| {
            raw.as_object_mut().unwrap().remove("retention");
            t["server_id"] = json!("gmail");
            change(t);
        })
    };
    let google = bundle(&|_| {}).expect("one of its servers");
    assert_eq!(google.trigger_tool(&google.triggers[0], &params(&[]), None, pill_proto::CapabilityTier::Standard).unwrap().unwrap().server_id.as_deref(), Some("gmail"));
    assert!(bundle(&|t| { t.as_object_mut().unwrap().remove("server_id"); }).unwrap_err().contains("say which with server_id"));
    assert!(bundle(&|t| t["server_id"] = json!("maps")).unwrap_err().contains("none of runtime.remote_mcp_servers"));
    // `G9`: what it keeps between polls is bounded as its data is.
    let kept = asked("google-workspace", |t, _| t["server_id"] = json!("gmail")).expect("beside retention");
    let (how, free) = (kept.triggers[0].how(kept.retention.as_ref()), google.triggers[0].how(google.retention.as_ref()));
    let policy = kept.retention.as_ref().unwrap();
    assert_eq!((how.keep_days, how.purge_on_disconnect), (policy.derived_max_days, policy.purge_on_disconnect));
    assert!(how.is_bound() && free.is_plain());
}

/// The proofs shipped: each checks clean, calls the tool its audit names,
/// and fills its arguments as that tool takes them.
#[test]
fn the_shipped_tool_triggers_call_what_they_were_audited_to() {
    let filled = |m: &IntegrationManifest, id: &str, given: &[(&str, &str)]| {
        let trigger = m.subscription_trigger(id).unwrap();
        let call = m.trigger_tool(trigger, &params(given), None, pill_proto::CapabilityTier::Standard)?.expect("a tool's");
        pill_proto::integrations_exec::fill_tool_args(&call.tool_args, "", &params(given), &trigger.params).map(|args| (call.tool_name, Value::Object(args)))
    };
    let telegram = checked(bundled("telegram")).expect("checks clean");
    let new = |given: &[(&str, &str)]| filled(&telegram, "messages.new", given);
    assert_eq!(new(&[("chat", "-1001234567890"), ("topic", "7")]).unwrap(), ("list_messages".to_owned(), json!({ "chat_id": "-1001234567890", "topic_id": 7, "limit": 50 })));
    assert_eq!(new(&[("chat", "@example_chat")]).unwrap().1, json!({ "chat_id": "@example_chat", "limit": 50 }));
    for bad in ["", "+15550100", "a b", "@x", "https://t.me/example", "1\n2", "\"}"] {
        assert!(new(&[("chat", bad)]).is_err(), "{bad:?}");
    }
    assert!(new(&[]).unwrap_err().contains("needs the parameter `chat`") && new(&[("chat", "1"), ("topic", "x")]).is_err());
    // One chat, named: nothing watches a whole account (AUDIT.md, Triggers).
    assert!(telegram.triggers.iter().all(|t| t.params.get("chat").is_some_and(|chat| chat.required)), "each needs its chat");

    let flighty = checked(bundled("flighty")).expect("checks clean");
    assert_eq!(filled(&flighty, "flight.status_changed", &[("date", "2030-01-31")]).unwrap(), ("list_flights".to_owned(), json!({ "when": "all", "start_date": "2030-01-31", "end_date": "2030-01-31", "limit": 200, "refresh": true })));
    for bad in ["2030-13-01", "2030-1-1", "tomorrow", "2030-01-311"] {
        assert!(filled(&flighty, "flight.status_changed", &[("date", bad)]).is_err(), "{bad}");
    }
    let refused = flighty.routine_trigger("flight.status_changed", None, false).unwrap_err();
    assert!(refused.contains("only for a live subscription"), "a private API is never polled so around the clock: {refused}");
    assert!(flighty.routine_trigger("flights.changed", None, false).unwrap().poll_interval_secs >= Some(600));
    assert!(flighty.routine_trigger("flights.changed", Some(60), false).unwrap_err().contains("polls every 600 s at least"));

    let better = checked(bundled("better-stack")).expect("checks clean");
    assert_eq!(filled(&better, "monitor.status_changed", &[("monitor", "7")]).unwrap(), ("monitor".to_owned(), json!({ "id": "7" })));
    assert_eq!(filled(&better, "incident.status_changed", &[("incident", "12")]).unwrap(), ("incident".to_owned(), json!({ "id": "12" })));
    assert!(filled(&better, "incident.status_changed", &[("incident", "12/../13")]).is_err());
}

/// A spend request's events are kept and read by an agent: they name plain
/// fields alone. link-cli prints a payment token and the approval page
/// without being asked for either (AUDIT.md, Triggers).
#[test]
fn a_spend_requests_events_never_carry_a_card_or_a_payment_token() {
    let link = checked(bundled("stripe-link")).unwrap();
    let [trigger] = link.triggers.as_slice() else { panic!("one trigger") };
    assert_eq!(trigger.command_args[..2], words(&["spend-request", "retrieve"]), "it reads one request, and makes none");
    // Once: incur, link-cli's parser, goes by the last.
    let filters: Vec<usize> = (0..trigger.command_args.len()).filter(|at| trigger.command_args[*at].starts_with("--filter")).collect();
    let [at] = filters[..] else { panic!("it names what it prints, once: {filters:?}") };
    assert_eq!(trigger.command_args[at], "--filter-output");
    let printed: Vec<&str> = trigger.command_args[at + 1].split(',').collect();
    for secret in ["card", "shared_payment_token", "link_pay_token", "approval_url", "status_details", "metadata"] {
        assert!(!printed.contains(&secret), "{secret}");
    }
    assert!(!trigger.command_args.iter().any(|word| word.starts_with("--include")));
    let schema = trigger.event_schema.as_ref().unwrap()["properties"]["snapshot"]["properties"].as_object().unwrap().clone();
    assert_eq!(schema.keys().map(String::as_str).collect::<std::collections::BTreeSet<_>>(), printed.into_iter().collect(), "its schema says the same");
    // It settles, so only what ends by itself waits on it.
    assert!(link.routine_trigger(&trigger.id, None, false).unwrap_err().contains("only for a live subscription"));
    assert!(link.plan_subscription_trigger(&trigger.id, &params(&[("request", "lsrq_1A2b3C")]), Some(&filter("current.status"))).is_ok());
}

/// Resend's list is read whole each time, told apart by id, and says where
/// each email stands; a routine may read it, and narrow either trigger.
#[test]
fn resends_triggers_say_where_an_email_stands_and_who_wrote() {
    use pill_plugin::integration::CapabilityTier;
    let resend = checked(bundled("resend")).unwrap();
    let [received, sent] = resend.triggers.as_slice() else { panic!("two triggers") };
    assert_eq!((received.id.as_str(), received.kind), ("emails.received", TriggerKind::Stream));
    for field in ["from", "to", "subject"] {
        assert!(resend.trigger_args(received, &params(&[]), Some(&filter(field))).is_ok(), "{field}");
    }
    assert_eq!((sent.id.as_str(), sent.kind, sent.poll_interval_secs), ("emails.status_changed", TriggerKind::Poll, Some(120)));
    assert_eq!((sent.items_path.as_deref(), sent.dedupe_key.as_deref(), sent.diff_fields.as_slice()), (Some("data"), Some("id"), words(&["last_event"]).as_slice()));
    let argv = resend.trigger_args(resend.routine_trigger(&sent.id, None, true).unwrap(), &params(&[]), Some(&filter("current.last_event"))).unwrap();
    assert_eq!(argv, words(&["emails", "list", "--limit", "100", "--json"]));
    assert!(resend.runtime.tier_allows(CapabilityTier::ReadOnly, &argv));
}

/// `balance` is what an invoice was for and does not move when it is paid:
/// a payment moves `due_amount`.
#[test]
fn a_bigcapital_payment_is_a_change() {
    let books = checked(bundled("bigcapital")).unwrap();
    assert!(books.triggers[0].diff_fields.iter().any(|field| field == "due_amount"));
}

// --------------------------------------------- cloud and hosting CLIs

/// The whole call each trigger of the cloud and hosting CLIs makes, with
/// what it needs and may take set: the words its AUDIT.md proves on the
/// pinned program.
const CLOUD_CALLS: &[Call] = &[
    ("alibaba-cloud", "instances.status_changed", 60, &[("region", "cn-hangzhou")], &["ecs", "DescribeInstances", "--region", "cn-hangzhou", "--MaxResults", "100", "--pager", "path=Instances.Instance"]),
    ("azure", "resources.changed", 300, &[("group", "my-rg_(eu).1")], &["resource", "list", "--resource-group", "my-rg_(eu).1", "--output", "json"]),
    ("contabo", "instances.status_changed", 60, &[], &["get", "instances", "-o", "json"]),
    ("digitalocean", "droplets.status_changed", 60, &[], &["compute", "droplet", "list", "--output", "json"]),
    ("flyctl", "releases.new", 60, &[("app", "my-app")], &["releases", "-a", "my-app", "--json"]),
    ("heroku", "releases.new", 60, &[("app", "my-app")], &["releases", "--app", "my-app", "--num", "100", "--json"]),
    ("heroku", "dynos.state_changed", 30, &[("app", "my-app")], &["ps", "--app", "my-app", "--json"]),
    ("hetzner-cloud", "servers.status_changed", 60, &[], &["server", "list", "-o", "json"]),
    ("hostinger", "vps.state_changed", 120, &[], &["vps", "virtual-machines", "list", "--format", "json", "--no-input"]),
    ("linode", "linodes.status_changed", 60, &[], &["linodes", "list", "--all-rows", "--json"]),
];

#[test]
fn the_cloud_clis_triggers_run_read_only_words_of_their_own() {
    use pill_plugin::integration::CapabilityTier;
    use pill_proto::integrations_exec::{escapes_with, EscapeOptions};
    for (folder, id, every, given, argv) in CLOUD_CALLS {
        let of = checked(bundled(folder)).unwrap_or_else(|why| panic!("{folder}: {why}"));
        let trigger = of.routine_trigger(id, None, true).unwrap_or_else(|why| panic!("{folder}: {why}"));
        assert_eq!((trigger.kind, trigger.poll_interval_secs), (TriggerKind::Poll, Some(*every)), "{folder} {id}");
        assert!(trigger.dedupe_key.is_some(), "{folder} {id}: its items are told apart");
        assert_eq!(of.trigger_args(trigger, &params(given), None).unwrap_or_else(|why| panic!("{folder}: {why}")), words(argv), "{folder} {id}");
        // Azure's, Fly.io's and Heroku's lists name these; the others keep
        // no list.
        assert!(of.runtime.tier_allows(CapabilityTier::ReadOnly, &words(argv)), "{folder} {id}: Read-only may run it");
        // It runs confined to the hosts its manifest names, so it names some.
        assert!(of.permissions.files.is_empty() && !of.permissions.network.is_empty(), "{folder}: confined, with its vendor's hosts to reach");
        for word in *argv {
            assert!(!escapes_with(word, EscapeOptions::default()), "{folder} {id}: {word:?} names no path");
        }
        // One it needs is asked for; one it may take goes, its flag with it.
        for (name, spec) in &trigger.params {
            let without: BTreeMap<_, _> = params(given).into_iter().filter(|(set, _)| set != name).collect();
            match of.trigger_args(trigger, &without, None) {
                Err(refused) => assert!(spec.required && refused.contains(&format!("needs the parameter `{name}`")), "{folder} {id}: {refused}"),
                Ok(left) => assert!(!spec.required && left.len() + 2 == argv.len(), "{folder} {id}: {left:?}"),
            }
        }
        for field in &trigger.filter_fields {
            assert!(of.trigger_args(trigger, &params(given), Some(&filter(field))).is_ok(), "{folder} {id}: {field}");
        }
        assert!(of.trigger_args(trigger, &params(given), Some(&filter("nothing.like.it"))).is_err(), "{folder} {id}");
    }
    // Every trigger they declare is one of these, or DigitalOcean's of its
    // apps, whose call `mcp_triggers_w3v3.rs` holds. Azure's activity log,
    // whose entries can hold a request's body, is not.
    for folder in CLOUD_CALLS.iter().map(|call| call.0) {
        let mut known: Vec<&str> = CLOUD_CALLS.iter().filter(|call| call.0 == folder).map(|call| call.1).collect();
        known.extend((folder == "digitalocean").then_some("apps.deploy_changed"));
        let of = bundled(folder);
        let declared: Vec<&str> = of["triggers"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
        assert_eq!(declared, known, "{folder}");
    }
}

#[test]
fn a_cloud_clis_parameter_is_never_a_flag_a_path_or_another_word() {
    for (folder, id, name, bad) in [
        ("alibaba-cloud", "instances.status_changed", "region", &["-x", "cn hangzhou", "../x", "CN", "a.b", ""][..]),
        ("azure", "resources.changed", "group", &["-g", "a b", "../x", "a/b", "@file", ""]),
        ("flyctl", "releases.new", "app", &["-x", "a b", "a/b", "../x", ""]),
        ("heroku", "releases.new", "app", &["-x", "a b", "a/b", "a?x=1", "../x", ""]),
        ("heroku", "dynos.state_changed", "app", &["-x", "a b", "a/b", "../x", ""]),
    ] {
        let of = checked(bundled(folder)).unwrap();
        let trigger = of.triggers.iter().find(|t| t.id == id).unwrap();
        for value in bad {
            assert!(of.trigger_args(trigger, &params(&[(name, value)]), None).is_err(), "{folder} {id}: {name} {value:?}");
        }
    }
}

/// An event hands on the whole item its command printed, whatever fields the
/// trigger watches. So a command known to print configured values in clear is
/// not polled; what a kept one prints is said in its AUDIT.md (a dyno's
/// command line is among it). The one exception reads only the fields named
/// here, word for word, and none of them holds a configured value.
#[test]
fn the_cloud_clis_triggers_poll_no_command_known_to_print_configured_values() {
    for (folder, never) in [
        ("azure", &["activity-log"][..]),
        // An app's `spec` holds its environment.
        ("digitalocean", &["apps"]),
        // A Machine's `config` holds its environment and files.
        ("flyctl", &["status", "machine", "machines"]),
        // Every config var.
        ("heroku", &["releases:info", "config"]),
    ] {
        for trigger in &checked(bundled(folder)).unwrap().triggers {
            if (folder, trigger.id.as_str()) == ("digitalocean", "apps.deploy_changed") {
                // Never `spec` or a deployment whole: each holds the environment.
                let read = [
                    "id", "spec.name", "live_url", "updated_at", "active_deployment.id", "active_deployment.phase", "active_deployment.created_at", "in_progress_deployment.id", "in_progress_deployment.phase",
                    "in_progress_deployment.created_at",
                ];
                assert_eq!(trigger.field_allowlist, read, "{folder} {}", trigger.id);
                continue;
            }
            assert!(!trigger.command_args.iter().any(|word| never.contains(&word.as_str())), "{folder} {}: {:?}", trigger.id, trigger.command_args);
        }
    }
}

/// Held back, each for what its AUDIT.md says: it cannot run confined, as a
/// trigger does. Its manifest says nothing of triggers, and never that it has
/// none for good.
#[test]
fn a_cli_whose_triggers_wait_says_so_in_its_audit_alone() {
    for (folder, audit, waits_for) in [
        ("docker", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/docker/AUDIT.md"), "opens no unix socket"),
        ("kubectl", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/kubectl/AUDIT.md"), "kubeconfig is out of reach"),
        ("helm", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/helm/AUDIT.md"), "kubeconfig is out of reach"),
        ("proxmox", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/proxmox/AUDIT.md"), "public addresses on ports 80 and 443 alone"),
        ("gcp", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/gcp/AUDIT.md"), "cannot start gcloud's Python"),
    ] {
        let raw = bundled(folder);
        for key in ["triggers", "triggers_policy", "triggers_none_reason"] {
            assert!(raw.get(key).is_none(), "{folder}: `{key}`");
        }
        let audit = std::fs::read_to_string(audit).unwrap();
        let (_, section) = audit.split_once("\n## Triggers\n").unwrap_or_else(|| panic!("{folder}: its AUDIT.md says why"));
        let section = section.split("\n## ").next().unwrap();
        assert!(section.trim_start().starts_with("None yet.") && section.contains(waits_for), "{folder}: {section}");
    }
}
