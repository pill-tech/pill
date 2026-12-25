//! An integration's trigger as a routine may run it (Integrations Wave C):
//! one of its own `triggers[]`, a `stream` or a `poll` and never on a remote
//! MCP server, a stream never slowed by an interval, and a filter script
//! only where the manifest takes one. `{cursor}` is filled the one way the
//! node fills it too.
//!
//! Run with `cargo test -p pill-plugin --test routine_triggers`.

use std::path::{Path, PathBuf};

use std::collections::BTreeMap;

use pill_plugin::integration::{IntegrationManifest, TriggerKind, TriggerOrder};
use pill_plugin::runner::{substitute_cursor, RunnerError};
use serde_json::{json, Value};

fn bundled(id: &str) -> Value {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations").join(id).join("pill-plugin.json");
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))).unwrap()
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
fn a_remote_mcp_server_has_no_triggers_and_a_webhook_is_never_one() {
    let notion = manifest(bundled("notion"));
    let refused = notion.routine_trigger("pages.updated", None, false).unwrap_err();
    assert!(refused.contains("remote MCP server: it has no triggers"), "{refused}");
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
    assert_eq!(ids, ["prs.opened", "issues.created", "prs.review_requested", "prs.merged", "issues.assigned"]);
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

/// Every one of GitHub's polls may be narrowed to one repository; with none
/// named, it runs the words it ran before it could be.
#[test]
fn githubs_polls_narrow_to_one_repository_and_run_as_before_without_one() {
    let github = checked(bundled("github")).expect("checks clean");
    for trigger in &github.triggers {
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
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
    let mut read = 0;
    for folder in std::fs::read_dir(root).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()) {
        let raw = bundled(&folder);
        for trigger in raw["triggers"].as_array().into_iter().flatten() {
            for field in trigger["filter_fields"].as_array().into_iter().flatten().chain(trigger["diff_fields"].as_array().into_iter().flatten()) {
                let field = field.as_str().unwrap();
                let watched = trigger["diff_fields"].as_array().is_some_and(|all| all.iter().any(|f| f == field));
                let path = if watched { format!("snapshot.{field}") } else { field.to_owned() };
                // `current` and `previous` are keyed by the watched fields.
                if path.starts_with("current.") || path.starts_with("previous.") {
                    continue;
                }
                let mut at = &trigger["event_schema"];
                for part in path.split('.') {
                    at = &at["properties"][part];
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
    for id in ["wacli", "imessage", "zoho-cliq", "github", "uber"] {
        assert_eq!(bundled(id)["triggers_policy"], "enabled", "{id}");
    }
}
