//! Interactive asks through the hub (Slice 1): the two proposal tools a
//! project's Hive and Home are offered and a worker is not, `ask_raise`
//! and `reply_formats` saying the `model` part, a `model` part raised by a
//! thread and answered by the member through the hub's way in, and a
//! proposal's edit (`ask.edit` with a `patch`) the member's alone.
//!
//! Run with `cargo test -p pill-hub --test asks interactive_asks::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::tools::{allowed, offered, AssistantCaller, HIVE_TOOLS, OWNER_ONLY_TOOLS, SETTINGS_PROPOSE_NAMES, WORKER_TOOLS};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;

const CONTEXT: &str = "The member is setting up a research role and asked which model it should run on; the answer sets it.";

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
}

impl World {
    async fn start(name: &str) -> World {
        Self::start_with(name, None).await
    }

    /// [`World::start`], on a hub told to offer `features` too.
    async fn start_with(name: &str, features: Option<&str>) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        config.features_override = features.map(str::to_owned);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        member.harness("a-harness");
        World { _scratch: scratch, hub, member }
    }

    /// A discussion of a new project, the member's, as its Hive.
    fn discussion(&mut self, title: &str) -> String {
        let (project, _) = self.member.project_with("Research", json!({ "harness": "a-harness" }));
        self.member.created("thread.create", json!({ "project": project, "title": title }))
    }

    fn as_thread(&self, thread: &str) -> Client {
        connect_thread(&self.hub, &ThreadId::parse(thread).unwrap(), T0)
    }
}

fn raised(result: &Value) -> String {
    result["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask raised: {result}")).to_owned()
}

/// `settings_propose` is the Hive's (named in `HIVE_TOOLS`) and Home's;
/// `project_propose` is the Hive's (its `project_` prefix) and Home's.
/// Neither is a worker's, a writer's, or a contact's, nor the owner's
/// alone.
#[test]
fn the_proposal_tools_are_the_hives_and_homes_never_a_workers() {
    let tools: Vec<String> = offered(None).into_iter().map(|(tool, _)| tool.name).collect();
    let contact = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    for name in ["project_propose", "settings_propose"] {
        assert!(tools.iter().any(|tool| tool == name), "`{name}` is offered as a tool");
        assert!(allowed(name, &AssistantCaller::Hive), "the Hive is offered {name}");
        assert!(allowed(name, &AssistantCaller::Work), "a Home thread is offered {name}");
        assert!(allowed(name, &AssistantCaller::Owner), "the owner's assistant is offered {name}");
        assert!(!allowed(name, &AssistantCaller::Worker { drafts_outward: false }), "a worker is offered {name}");
        assert!(!allowed(name, &AssistantCaller::Worker { drafts_outward: true }), "a writer is offered {name}");
        assert!(!allowed(name, &AssistantCaller::Contact(contact.into())), "a contact is offered {name}");
        assert!(!WORKER_TOOLS.contains(&name) && !OWNER_ONLY_TOOLS.contains(&name), "{name}");
    }
    assert!(HIVE_TOOLS.contains(&"settings_propose"));
    // A member's edit of a proposal goes through `ask_edit`, still the
    // owner's assistant's alone among the threads.
    assert!(OWNER_ONLY_TOOLS.contains(&"ask_edit"));
    assert!(!allowed("ask_edit", &AssistantCaller::Hive) && !allowed("ask_edit", &AssistantCaller::Work));
}

/// `settings_propose` shows each change as its command's name and args,
/// the names exactly what the record takes (`ProposedChange`); and
/// `project_propose` shows the fields whose shapes are other tools' in a
/// line each. Both fit 2 KB as sent.
#[test]
fn the_proposal_tools_are_said_small_and_name_what_the_record_takes() {
    let all = offered(None);
    let tool = |name: &str| all.iter().find(|(tool, _)| tool.name == name).map(|(tool, _)| tool.clone()).unwrap_or_else(|| panic!("`{name}` is offered"));
    let bundle = tool("settings_propose");
    let names = &bundle.input["properties"]["changes"]["items"]["properties"]["change"]["properties"]["name"]["enum"];
    assert_eq!(names, &json!(SETTINGS_PROPOSE_NAMES), "{}", bundle.input);
    // The record's own list of what a bundle takes, read from its schema.
    let spec = pill_proto::registry().into_iter().find(|spec| spec.name == "settings.propose").expect("settings.propose");
    let schema = spec.args["$defs"]["ProposedChange"].clone();
    assert!(schema.is_object(), "ProposedChange in {}", spec.args);
    let mut taken: Vec<String> = Vec::new();
    fn consts(schema: &Value, out: &mut Vec<String>) {
        if let Value::Object(map) = schema {
            if let Some(name) = map.get("properties").and_then(|p| p.get("name")) {
                for word in name.get("const").into_iter().chain(name.get("enum").and_then(Value::as_array).into_iter().flatten()) {
                    if let Some(word) = word.as_str() {
                        out.push(word.to_owned());
                    }
                }
            }
            for key in ["oneOf", "anyOf"] {
                for branch in map.get(key).and_then(Value::as_array).into_iter().flatten() {
                    consts(branch, out);
                }
            }
        }
    }
    consts(&schema, &mut taken);
    let mut said: Vec<String> = SETTINGS_PROPOSE_NAMES.iter().map(|name| (*name).to_owned()).collect();
    taken.sort();
    said.sort();
    assert_eq!(taken, said, "the tool's names are the record's");
    let setup = tool("project_propose");
    let text = setup.input.to_string();
    let mut fields: Vec<&str> = setup.input["properties"].as_object().expect("its fields").keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(fields, ["context", "hive", "icon", "metadata", "name", "workhorse"], "its name, icon, team, metadata and why, and no other section: {text}");
    // Object or text: no one type is said of `metadata`.
    assert!(setup.input["properties"]["metadata"].get("type").is_none(), "{text}");
    // No id is chosen through either.
    assert!(setup.input["properties"].get("id").is_none() && bundle.input["properties"].get("id").is_none());
    // A member's edit of a proposal says its `patch` in a line too.
    let edit = tool("ask_edit");
    assert_eq!(edit.input["properties"]["patch"]["type"], "object", "{}", edit.input);
    for tool in [&bundle, &setup, &edit] {
        let bytes = serde_json::to_vec(&json!({ "name": tool.name, "description": tool.description, "input": tool.input })).unwrap().len();
        eprintln!("{} as sent: {bytes} B", tool.name);
        assert!(bytes <= 2_048, "{} is {bytes} B as sent", tool.name);
    }
}

/// `ask_raise` names the `model` kind and its `suggested`; `reply_formats`
/// gives it whole with an example that reads.
#[test]
fn ask_raise_and_reply_formats_say_the_model_part() {
    let (tool, _) = offered(Some(&["ask.raise".to_owned()])).into_iter().next().expect("ask_raise is offered");
    let kinds = &tool.input["properties"]["parts"]["items"]["properties"]["kind"]["enum"];
    assert!(kinds.as_array().unwrap().iter().any(|kind| kind == "model"), "{kinds}");
    let properties = &tool.input["properties"]["parts"]["items"]["properties"];
    // Said flat as a name alone (its shape, `why`, `allow_clear` and a text
    // part's `initial` are in `ask_parts`), so `ask_raise` stays in 4 KB.
    assert!(properties.get("suggested").is_some(), "ask_raise says `suggested`: {properties}");
    let parts = &pill_proto::attach::reply_formats()["ask_parts"];
    let example = parts["examples"].as_array().unwrap().iter().find(|e| e["kind"] == "model").expect("a model example");
    assert!(example["suggested"]["model"].is_string());
    assert_eq!(parts["needs"]["model"], json!(["question"]));
}

/// A thread raises a `model` part (and one beside it); the member answers
/// through the hub's way in, "Use default" and in words, and the record
/// keeps each as given. `recommended` on a model part is refused with what
/// to say instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_model_part_is_raised_by_a_thread_and_answered_by_the_member() {
    let mut w = World::start("interactive-asks-model").await;
    let thread = w.discussion("Set up research");
    let mut asker = w.as_thread(&thread);
    let refused = asker
        .cmd(
            "ask.raise",
            json!({ "title": "Pick a model", "context": CONTEXT, "parts": [{ "kind": "model", "question": "Which model?", "recommended": "claude-opus-5-5" }] }),
        )
        .expect_err("a model part takes no `recommended`");
    assert!(refused.to_string().contains("suggested"), "{refused}");
    let result = asker.done(
        "ask.raise",
        json!({
            "title": "Models for the new roles",
            "context": CONTEXT,
            "parts": [
                { "id": "research", "kind": "model", "question": "Which model should Research run on?", "suggested": { "model": "claude-opus-5-5", "effort": "high" }, "why": "Long careful reading.", "allow_clear": true },
                { "id": "writer", "kind": "model", "question": "Which model should Writer run on?" },
            ],
        }),
    );
    let ask = raised(&result);
    let row = w.member.ask_row(&ask);
    assert_eq!(row["parts"][0]["spec"]["kind"], "model");
    assert_eq!(row["parts"][0]["spec"]["suggested"]["model"], "claude-opus-5-5");
    assert_eq!(row["parts"][0]["spec"]["allow_clear"], true);
    // "Use default" only where the part allows it.
    let no_default = w.member.cmd("ask.answer", json!({ "ask": ask, "part": "writer", "value": { "kind": "model" } })).expect_err("no default here");
    assert!(no_default.to_string().contains("Use default"), "{no_default}");
    w.member.done("ask.answer", json!({ "ask": ask, "part": "research", "value": { "kind": "model" }, "note": "Keep it cheap for now" }));
    w.member.done("ask.answer", json!({ "ask": ask, "part": "writer", "value": { "kind": "text", "text": "Whatever Research runs on" } }));
    let row = w.member.ask_row(&ask);
    assert_eq!(row["state"], "answered", "{row}");
    assert_eq!(row["parts"][0]["answer"]["value"], json!({ "kind": "model" }));
    assert_eq!(row["parts"][0]["answer"]["note"], "Keep it cheap for now");
    assert_eq!(row["parts"][1]["answer"]["value"]["kind"], "text");
}

/// A proposal's edit (`ask.edit` with a `patch`) reaches the record from
/// the member through the hub; a thread's is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_proposals_edit_is_the_members_through_the_hub() {
    let mut w = World::start("interactive-asks-edit").await;
    let thread = w.discussion("Evening rule");
    let mut asker = w.as_thread(&thread);
    let result = asker.done(
        "ask.raise",
        json!({
            "title": "A rule for evening drafts",
            "context": "The member said drafts sent late annoy clients; this rule stops evening sends, and a yes adds it.",
            "parts": [{ "kind": "change", "of": { "kind": "rule" }, "before": "", "after": "Never send a draft after 18:00." }],
        }),
    );
    let ask = raised(&result);
    let patch = json!({ "ask": ask, "part": "p1", "patch": { "kind": "change", "after": "Never send a draft after 19:00." } });
    // A thread never edits a proposal it raised, nor any other.
    let refused = asker.cmd("ask.edit", patch.clone()).expect_err("a thread's edit is refused");
    eprintln!("a thread's edit: {refused}");
    // The member's reaches the record whole, `patch` and all.
    w.member.cmd("ask.edit", patch).expect("the member's edit is taken");
    let row = w.member.ask_row(&ask);
    assert_eq!(row["parts"][0]["spec"]["after"], "Never send a draft after 19:00.", "{row}");
    assert_eq!(row["parts"][0]["edited_by_member"], true, "{row}");
    assert_eq!(w.member.ask_row(&ask)["state"], "open");
}

/// A routine a bundle proposes is held to the integrations catalog as
/// `routine_propose` is, before the record reads the bundle: a trigger the
/// catalog does not offer is refused, saying so, and nothing is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bundled_routine_is_held_to_the_catalog() {
    let mut w = World::start("interactive-asks-bundled-routine").await;
    let (project, _) = w.member.project_with("Research", json!({ "harness": "a-harness" }));
    let thread = w.member.created("thread.create", json!({ "project": project, "title": "Weekly reading" }));
    let mut hive = w.as_thread(&thread);
    let routine = json!({
        "scope": { "kind": "project", "project": project },
        "name": "New tool events",
        "when": { "kind": "integration_trigger", "integration_id": "no-such-tool", "profile_id": "x", "trigger_id": "a.b" },
        "does": { "kind": "turn", "text": "Look." }
    });
    let refused = hive
        .cmd(
            "settings.propose",
            json!({ "title": "Set up research", "context": CONTEXT, "changes": [{ "change": { "name": "routine.propose", "args": routine }, "why": "Hear of new events" }] }),
        )
        .expect_err("a bundled routine the catalog refuses is refused");
    assert!(refused.to_string().contains("no integration `no-such-tool`"), "{refused}");
    assert!(w.member.asks_of(&thread).is_empty(), "nothing was asked");
}

/// What a project's Hive is told `settings_propose` takes is as its hub
/// offers it: several projects and thirty-two changes on a hub told nothing,
/// one project and twelve where bundles across them are left out. The record
/// takes such a bundle on either, and says where each change is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hive_is_told_of_bundles_across_projects_only_where_they_are_offered() {
    for (name, features, most) in [("asks-bundle-stable", None, 32), ("asks-bundle-left-out", Some("-cross_project_settings_propose"), 12)] {
        let mut w = World::start_with(name, features).await;
        let hive = w.discussion("Audits");
        // In no list a thread opens with: found with `tool_find`, whole.
        let (found, why) = w.hub.tools.call_as_thread(&ThreadId::parse(&hive).unwrap(), "find-bundle", "tool_find", json!({ "query": "settings_propose" })).await;
        assert_eq!(why, None, "{found}");
        let found: Value = serde_json::from_str(&found).unwrap();
        let tool = found["matches"].as_array().unwrap().iter().find(|tool| tool["name"] == "settings_propose").unwrap_or_else(|| panic!("the Hive's: {found}"));
        let said = tool.to_string();
        assert!(said.contains(&format!("\"maxItems\":{most}")), "{name}: {said}");
        assert_eq!(said.contains("one or more projects"), most == 32, "{name}: {said}");
        assert_eq!(said.contains("All in one project"), most == 12, "{name}: {said}");

        let other = w.member.created("project.create", json!({ "name": "Books" }));
        let rule = |scope: Value| json!({ "change": { "name": "rule.add", "args": { "scope": scope, "text": "Audits name their commit" } }, "why": "" });
        let asked = w.as_thread(&hive).done(
            "settings.propose",
            json!({ "title": "Say how audits go", "context": CONTEXT, "changes": [rule(json!({ "kind": "project", "project": other })), rule(json!({ "kind": "workspace" }))] }),
        );
        let ask = raised(&asked);
        assert!(!ask.is_empty(), "{asked}");
        let said: Vec<&str> = asked["output"]["ask"]["parts"].as_array().unwrap().iter().filter_map(|part| part["blocks"][0]["items"][0]["value"].as_str()).collect();
        assert_eq!(said, ["Add a rule in Books", "Add a rule in Workspace"], "{asked}");
        w.hub.stop().await;
    }
}
