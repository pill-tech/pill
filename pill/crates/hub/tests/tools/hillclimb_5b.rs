//! Hill-Climb Wave 5B: the four tools it slims keep to their byte gates as
//! sent, show nothing a model cannot use, and still take every payload they
//! took before, `null`s and the objects their words now stand for included.
//!
//! Run with `cargo test -p pill-hub --test tools hillclimb_5b:: -- --nocapture`.

use pill_hub::tools::{held_to, offered, read_tools, AssistantCaller};
use pill_proto::wire::ToolSpec;
use pill_proto::command::ItemFile;
use pill_proto::{ClosesOn, Command, Holder, WaitOn};
use serde_json::{json, Value};

const ROLE: &str = "rol_01M97EWDP5QCEZDEZM20FGYDE1";
const ITEM: &str = "itm_01M97EWDP5QCEZDEZM20FGYDE1";
const ASK: &str = "ask_01M97EWDP5QCEZDEZM20FGYDE1";
const HOLD: &str = "hld_01M97EWDP5QCEZDEZM20FGYDE1";
const MEMBER: &str = "mem_01M97EWDP5QCEZDEZM20FGYDE1";

/// The most each may be as sent: name, description and input.
const GATES: &[(&str, usize)] = &[("item_file", 3_500), ("item_hold", 800), ("thread_register", 1_150), ("threads_index", 1_600)];

fn sent(tool: &ToolSpec) -> usize {
    serde_json::to_vec(&json!({ "name": tool.name, "description": tool.description, "input": tool.input })).unwrap().len()
}

fn tools(caller: &AssistantCaller) -> Vec<ToolSpec> {
    held_to(offered(None).into_iter().map(|(tool, _)| tool).chain(read_tools(None).into_iter().map(|(tool, _)| tool)).collect(), caller)
}

fn find(all: &[ToolSpec], name: &str) -> ToolSpec {
    all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is no tool")).clone()
}

/// Every keyword of a schema, never the name of a field.
fn keywords(schema: &Value, out: &mut Vec<String>) {
    match schema {
        Value::Object(map) => {
            for (key, value) in map {
                out.push(key.clone());
                match value {
                    Value::Object(named) if key == "properties" => named.values().for_each(|inner| keywords(inner, out)),
                    _ => keywords(value, out),
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|inner| keywords(inner, out)),
        _ => {}
    }
}

#[test]
fn wave_5b_tools_keep_to_their_schema_gates() {
    let mut over = Vec::new();
    for (kind, caller) in [("worker", AssistantCaller::Worker { drafts_outward: false }), ("hive", AssistantCaller::Hive), ("home", AssistantCaller::Work)] {
        let all = tools(&caller);
        for (name, most) in GATES {
            let tool = find(&all, name);
            eprintln!("WAVE5B {kind} {name}: {} B as sent (at most {most}): {}", sent(&tool), json!({ "description": tool.description, "input": tool.input }));
            if sent(&tool) > *most {
                over.push(format!("{kind}: `{name}` is {} B as sent, over {most}", sent(&tool)));
            }
            assert!(tool.description.len() <= 500, "`{name}` says {} B", tool.description.len());
            let mut said = Vec::new();
            keywords(&tool.input, &mut said);
            for unwanted in ["$schema", "$defs", "$ref", "title", "format", "examples", "oneOf"] {
                assert!(!said.iter().any(|key| key == unwanted), "{kind}: `{name}` says `{unwanted}`: {}", tool.input);
            }
        }
    }
    assert!(over.is_empty(), "{}", over.join("\n"));
}

/// What may be left out may be sent as `null`, so a harness that checks a
/// call against the shown schema (Pi's) lets it through; who holds a
/// handed-on item is never `null`.
#[test]
fn what_is_read_as_null_is_shown_so() {
    for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work] {
        let all = tools(&caller);
        let (file, hold, register) = (find(&all, "item_file").input, find(&all, "item_hold").input, find(&all, "thread_register").input);
        for (tool, at, types) in [
            (&file, "/properties/holder/type", json!(["string", "object", "null"])),
            (&file, "/properties/closes_on/type", json!(["string", "object", "null"])),
            (&file, "/properties/waits_on/type", json!(["array", "null"])),
            (&file, "/properties/waits_on/items/type", json!(["string", "object", "null"])),
            (&hold, "/properties/note/type", json!(["string", "null"])),
            (&hold, "/properties/handoff/type", json!(["object", "null"])),
            (&hold, "/properties/handoff_post/type", json!(["integer", "null"])),
            (&hold, "/properties/target/type", json!(["string", "null"])),
            (&hold, "/properties/holder/type", json!(["string", "object"])),
            (&register, "/properties/title/type", json!(["string", "null"])),
            (&register, "/properties/short_desc/type", json!(["string", "null"])),
        ] {
            assert_eq!(tool.pointer(at), Some(&types), "{at}: {tool}");
        }
    }
    // Each is read so.
    let filed = file(json!({ "title": "t", "holder": null, "closes_on": null, "waits_on": null })).unwrap();
    assert_eq!((filed.holder, filed.closes_on, filed.waits_on.len()), (None, ClosesOn::Manual, 0));
    let hold = |holder: Value| command("item.hold", json!({ "item": ITEM, "holder": holder, "note": null, "handoff": null, "handoff_post": null, "target": null }));
    assert!(matches!(hold(json!("none")), Ok(Command::ItemHold(hold)) if hold.note.is_none() && hold.handoff.is_none() && hold.handoff_post.is_none()));
    assert!(hold(json!(null)).is_err());
    let registered = command("thread.register", json!({ "title": null, "short_desc": null, "focus_paths": null }));
    assert!(matches!(registered, Ok(Command::ThreadRegister(said)) if said.title.is_empty() && said.short_desc.is_empty() && said.focus_paths.is_none()));
}

/// Hill-Climb 7D: a long `short_desc` is the record's to cut, so no schema
/// says a `maxLength` a harness that checks first (Pi's) would refuse the
/// call by; nor is it required, so an update may leave it out.
#[test]
fn thread_register_leaves_a_long_short_desc_to_the_record() {
    let raw = pill_proto::registry().into_iter().find(|spec| spec.name == "thread.register").expect("a command").args.clone();
    let shown = [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work].map(|caller| find(&tools(&caller), "thread_register").input);
    for (schema, kind) in shown.iter().map(|shown| (shown, json!(["string", "null"]))).chain([(&raw, json!("string"))]) {
        let field = &schema["properties"]["short_desc"];
        assert_eq!(field["type"], kind, "{schema}");
        assert!(field.get("maxLength").is_none(), "{field}");
        assert!(field["description"].as_str().is_some_and(|says| says.contains("180")), "its words still say its most: {field}");
        let required = schema.get("required").and_then(Value::as_array).cloned().unwrap_or_default();
        assert!(!required.contains(&json!("short_desc")), "{schema}");
    }
}

/// Only the Hive (and who is above it) is shown `auto_dispatch`.
#[test]
fn a_worker_is_not_shown_what_only_its_hive_may_say() {
    let shows = |caller: AssistantCaller| find(&tools(&caller), "item_hold").input["properties"].get("auto_dispatch").is_some();
    for drafts_outward in [false, true] {
        assert!(!shows(AssistantCaller::Worker { drafts_outward }));
    }
    assert!(shows(AssistantCaller::Hive) && shows(AssistantCaller::Work));
}

/// A command as the record reads it.
fn command(name: &str, args: Value) -> Result<Command, String> {
    serde_json::from_value(json!({ "name": name, "args": args })).map_err(|why| why.to_string())
}

fn file(args: Value) -> Result<ItemFile, String> {
    match command("item.file", args) {
        Ok(Command::ItemFile(file)) => Ok(file),
        Ok(other) => panic!("item.file: {other:?}"),
        Err(why) => Err(why),
    }
}

/// What the tools showed before is read as it was, and each word stands
/// for the object it names.
#[test]
fn old_payloads_are_read_and_words_say_the_same() {
    let holders = [
        (json!(ROLE), json!({ "kind": "agent", "role": ROLE })),
        (json!("agent"), json!({ "kind": "agent", "role": null })),
        (json!(MEMBER), json!({ "kind": "member", "member": MEMBER })),
        (json!("none"), json!({ "kind": "none" })),
        (json!("outside: the printer"), json!({ "kind": "outside", "who": "the printer" })),
        (json!("system:ci"), json!({ "kind": "system", "name": "ci" })),
        (json!("time:1900000000000"), json!({ "kind": "time", "until": 1_900_000_000_000_i64 })),
    ];
    for (words, object) in holders {
        let said = file(json!({ "title": "t", "holder": words })).unwrap().holder;
        assert_eq!(said, file(json!({ "title": "t", "holder": object })).unwrap().holder, "{words}");
        assert_eq!(serde_json::to_value(&said).unwrap(), object, "{words}: written as ever");
        let hold = |holder: &Value| match command("item.hold", json!({ "item": ITEM, "holder": holder })) {
            Ok(Command::ItemHold(hold)) => hold.holder,
            other => panic!("{holder}: {other:?}"),
        };
        assert_eq!((hold(&words), Some(hold(&object))), (said.clone().unwrap(), said), "{words}: item_hold");
    }
    assert_eq!(file(json!({ "title": "t", "holder": { "kind": "agent" } })).unwrap().holder, Some(Holder::Agent { role: None }));
    let closes = [
        (json!("manual"), json!({ "kind": "manual" })),
        (json!("answer"), json!({ "kind": "answer", "ask": null })),
        (json!(ASK), json!({ "kind": "answer", "ask": ASK })),
        (json!("event:deploy.done"), json!({ "kind": "event", "pattern": "deploy.done" })),
        (json!("check:ci"), json!({ "kind": "check", "name": "ci", "version": null })),
    ];
    for (words, object) in closes {
        let said = file(json!({ "title": "t", "closes_on": words })).unwrap().closes_on;
        assert_eq!(said, file(json!({ "title": "t", "closes_on": object })).unwrap().closes_on, "{words}");
        assert_eq!(serde_json::to_value(&said).unwrap(), object, "{words}: written as ever");
    }
    assert_eq!(file(json!({ "title": "t", "closes_on": null })).unwrap().closes_on, ClosesOn::Manual);
    let waits = [
        (json!(ITEM), json!({ "kind": "item", "item": ITEM })),
        (json!(HOLD), json!({ "kind": "hold", "hold": HOLD })),
        // An event's own name may hold a colon.
        (json!(format!("event:ask.answered:{ASK}")), json!({ "kind": "event", "pattern": format!("ask.answered:{ASK}") })),
        (json!("time:1900000000000"), json!({ "kind": "time", "at": 1_900_000_000_000_i64 })),
    ];
    for (words, on) in waits {
        let said = file(json!({ "title": "t", "waits_on": [words] })).unwrap().waits_on;
        assert_eq!(said, file(json!({ "title": "t", "waits_on": [{ "on": on }] })).unwrap().waits_on, "{words}");
        assert_eq!(serde_json::to_value(&said[0].on).unwrap(), on, "{words}");
    }
    // A wait's other fields, and what only an object says, are kept.
    let whole = file(json!({ "title": "t", "waits_on": [{ "on": { "kind": "capacity", "of": { "kind": "role", "role": ROLE } }, "stuck_after": 5, "on_skip": "cascade_skip" }] })).unwrap();
    assert_eq!(whole.waits_on[0].stuck_after, Some(5));
    assert_eq!(serde_json::from_value::<ItemFile>(serde_json::to_value(&whole).unwrap()).unwrap(), whole, "read back as written");
    // What says nothing is refused, saying what does.
    for (args, says) in [
        (json!({ "title": "t", "holder": "the hive" }), "`rol_...`"),
        (json!({ "title": "t", "holder": "outside:" }), "`outside:<who>`"),
        (json!({ "title": "t", "holder": "time:soon" }), "time:<ms>"),
        (json!({ "title": "t", "closes_on": "done" }), "`manual`"),
        (json!({ "title": "t", "waits_on": ["the review"] }), "`itm_...`"),
        (json!({ "title": "t", "waits_on": [7] }), "`itm_...`"),
    ] {
        let why = file(args.clone()).expect_err("refused");
        assert!(why.contains(says), "{args}: {why}");
    }
}

#[test]
fn nulls_among_waits_are_left_out() {
    let item = WaitOn::Item { item: pill_proto::ItemId::parse(ITEM).unwrap() };
    let on = |waits: Value| file(json!({ "title": "t", "waits_on": waits, "closes_on": null })).unwrap().waits_on.into_iter().map(|wait| wait.on).collect::<Vec<_>>();
    assert_eq!(on(json!([null, ITEM, null, { "on": { "kind": "item", "item": ITEM } }])), [item.clone(), item]);
    for none in [json!(null), json!([]), json!([null]), json!([null, null])] {
        assert_eq!(on(none.clone()), Vec::new(), "{none}");
    }
}
