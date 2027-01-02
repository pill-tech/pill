//! What a thread's tool list costs: the schemas compacted with nothing a
//! caller sends lost and each description its first paragraph under a cap,
//! every tool within its own budget, and a project's threads offered the
//! tools of their tier (`tools::AssistantCaller`). Each test prints what it
//! measured, with `-- --nocapture`.

use std::collections::HashSet;

use pill_hub::tools::{
    allowed, caller_in, compact_schema, listed_for_as, listed_for_with, Listing, cli_omitted, CHECK_IN_CLI_OMITTED, CHECK_IN_LISTED, CLI_INTEGRATIONS_LISTED, SANDBOX_FILES_LISTED, SANDBOX_PREVIEW, family_of, first_paragraph, flat_only, held_to, hub_tools, listed, listed_for, names_integrations, offered, read_tools, sandbox_read_tools, AssistantCaller, ContactCaller, CHANGES_RAISED_ELSEWHERE, FIELD_DESCRIPTION_CHARS,
    CARDS_SET_OMITTED, find_index_bytes, HIVE_EXCLUDED, HIVE_ONLY_TOOLS, HIVE_TOOLS, HOME_BOARD_TOOLS, ITEM_FILE_OMITTED, ITEM_HOLD_OMITTED, SKILLS_OMITTED, META_TOOLS, OUTWARD_TOOLS, OWNER_ONLY_TOOLS, RETIRED_TOOLS, THREADS_INDEX_ADVERTISED, THREADS_INDEX_FLATTENED, THREADS_INDEX_SAYS, THREAD_CREATE_OMITTED, THREAD_REGISTER_OMITTED,
    TOOL_DESCRIPTION_CHARS, TOOL_FIND, TOOL_RUN, WIKI_REVIEW_CORE, WIKI_REVIEW_HELD, WORKER_TOOLS,
};
use pill_hub::ToolSurface;
use pill_proto::command::{Command, Core, DiscussionCreate, ProjectCreate, RoleCreate, ThreadCreate};
// What a lazy opening and Pi's bare tools may take: the numbers the node
// packs by (`node::lazy_tools` reads these same ones).
use pill_proto::command::{LAZY_BUDGET, LAZY_PER_TOOL_MAX, PI_EAGER_BUDGET, PI_EAGER_MAX_TOOLS, PI_EAGER_PER_TOOL_MAX};
use pill_proto::wire::ToolSpec;
use pill_proto::{Actor, Envelope, Output, ProjectId, Role, RoleId, ThreadId};
use pill_record::{RecordStore, SqliteStore};
use serde_json::{json, Value};

/// Every tool the hub offers threads, compacted as it is sent: the record's
/// commands and reads ([`record_tools`]), and the tools the hub does itself
/// (`consult_model`, written compact).
fn every_tool() -> Vec<ToolSpec> {
    record_tools().into_iter().chain(hub_tools(None)).collect()
}

/// What a project's thread holds of [`every_tool`], with the sandboxes' own
/// tools the hub offers it beside them, wherever it runs
/// (`sandbox_read_tools`: `sandbox_preview` is one).
fn held_with_sandboxes(caller: &AssistantCaller) -> Vec<ToolSpec> {
    held_to(every_tool(), caller).into_iter().chain(sandbox_read_tools().into_iter().map(|(tool, _)| tool)).collect()
}

/// The tools made from the record's commands and reads, compacted as sent.
fn record_tools() -> Vec<ToolSpec> {
    offered(None).into_iter().map(|(tool, _)| tool).chain(read_tools(None).into_iter().map(|(tool, _)| tool)).collect()
}

/// The same list with each input as schemars wrote it, before compaction,
/// and each description whole: `$schema` and `title` off the top, and the
/// fields the hub fills taken out, as the hub did before.
fn every_tool_uncompacted() -> Vec<ToolSpec> {
    let raw: Vec<(String, String, Value)> = pill_proto::registry()
        .into_iter()
        .filter(|spec| pill_proto::offered_to_threads(spec.name, spec.caller))
        .map(|spec| {
            let mut input = spec.args.clone();
            match input.as_object_mut() {
                Some(schema) if schema.get("type").and_then(Value::as_str) == Some("object") => {
                    schema.remove("$schema");
                    schema.remove("title");
                }
                _ => input = json!({ "type": "object", "properties": {} }),
            }
            let filled = pill_proto::hub_filled(spec.name);
            if let Some(Value::Object(properties)) = input.get_mut("properties") {
                properties.retain(|name, _| !filled.contains(&name.as_str()));
            }
            if let Some(Value::Array(required)) = input.get_mut("required") {
                required.retain(|name| !name.as_str().is_some_and(|name| filled.contains(&name)));
            }
            // Nor an `id` the record refuses a thread for choosing (#7648 m7).
            pill_hub::tools::without_chosen_id(&mut input, spec.name);
            // The outward sends say the optional `idempotency_key` beside
            // their own fields, as the hub does before it compacts them.
            pill_hub::tools::with_idempotency_key(&mut input, &pill_hub::tools::tool_name(spec.name));
            // And `job_start` its optional `wait_ms`, the hub's own.
            pill_hub::tools::with_job_wait(&mut input, &pill_hub::tools::tool_name(spec.name));
            // And its optional `secret_leases` (NI-W4), the hub's own too.
            pill_hub::integrations::vault_lease::with_job_leases(&mut input, &pill_hub::tools::tool_name(spec.name));
            let description = match spec.member_only_when {
                Some(when) => format!("{} For a member alone when {when}.", spec.description),
                None => spec.description.to_owned(),
            };
            (pill_hub::tools::tool_name(spec.name), description, input)
        })
        // A cloud sandbox's reads are offered beside a tier's list alone.
        // A read served by the hub's own tool of its name is that tool.
        .chain(pill_proto::reads().into_iter().filter(|spec| !pill_proto::reads::MEMBER_ONLY_READS.contains(&spec.name) && !pill_proto::reads::SANDBOX_ONLY_READS.contains(&spec.name) && !pill_hub::tools::READS_SERVED_BY_HUB_TOOLS.contains(&spec.name)).map(|spec| {
            let mut input = spec.args.clone();
            if let Some(schema) = input.as_object_mut() {
                schema.remove("$schema");
                schema.remove("title");
            }
            (pill_hub::tools::tool_name(spec.name), spec.description.to_owned(), input)
        }))
        .collect();
    let compacted = record_tools();
    raw.into_iter()
        .map(|(name, description, input)| {
            let mut tool = compacted.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name} is not offered")).clone();
            tool.description = description;
            tool.input = input;
            tool
        })
        .collect()
}

fn worker_names_of(list: &[ToolSpec]) -> HashSet<String> {
    list.iter().map(|tool| tool.name.clone()).collect()
}

fn bytes<T: serde::Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).unwrap().len()
}

fn inputs(tools: &[ToolSpec]) -> usize {
    tools.iter().map(|tool| bytes(&tool.input)).sum()
}

/// What the model is sent of one tool: its name, description and input.
fn sent(tool: &ToolSpec) -> usize {
    bytes(&json!({ "name": tool.name, "description": tool.description, "input": tool.input }))
}

/// What the model is sent of a list of tools.
fn as_sent(tools: &[ToolSpec]) -> usize {
    tools.iter().map(sent).sum()
}

/// Bytes and the tokens they are about (a token is about four bytes).
fn told(bytes: usize) -> String {
    format!("{bytes} B (~{} tok)", bytes / 4)
}

/// What a raw input says that its model reads, gathered through every
/// `$ref` it uses and never into a definition nothing reachable uses: each
/// description (with whether it is a type's, said after its place's own,
/// which the cap may cut), and every property name, `required` list,
/// pattern and word. The input's own description is left out (the tool's
/// says what it is for). In `ask_raise`, so are the options of a `change`
/// part's `of` that its tool no longer offers
/// (`tools::CHANGES_RAISED_ELSEWHERE`); in `threads_index`, what each word
/// of a field shown as its words alone says (`THREADS_INDEX_FLATTENED`,
/// the field's own description and every word kept). The fields a thread's
/// tool does not show are taken out of the raw input first
/// ([`as_advertised`]): nothing else, in any tool.
#[derive(Default)]
struct Said {
    descriptions: Vec<(String, bool)>,
    properties: HashSet<String>,
    required: HashSet<Vec<String>>,
    patterns: HashSet<String>,
    words: HashSet<String>,
}

fn said_in(tool: &str, input: &Value) -> Said {
    struct Walk<'a> {
        defs: &'a Value,
        tool: &'a str,
        seen: HashSet<String>,
        out: Said,
        /// Inside a field shown as its words alone: no description said.
        quiet: bool,
    }
    impl Walk<'_> {
        fn value(&mut self, value: &Value, top: bool, site_said: bool, in_change_of: bool) {
            match value {
                Value::Object(map) => self.schema(map, top, site_said, in_change_of),
                Value::Array(items) => items.iter().for_each(|inner| self.value(inner, false, site_said, in_change_of)),
                _ => {}
            }
        }
        fn schema(&mut self, map: &serde_json::Map<String, Value>, top: bool, site_said: bool, in_change_of: bool) {
            let kind = map.get("properties").and_then(|p| p.get("kind")).and_then(|k| k.get("const")).and_then(Value::as_str);
            if in_change_of && kind.is_some_and(|kind| CHANGES_RAISED_ELSEWHERE.contains(&kind)) {
                return;
            }
            let own = map.get("description").and_then(Value::as_str).filter(|text| !text.trim().is_empty());
            if let (Some(text), false, false) = (own, top, self.quiet) {
                self.out.descriptions.push((text.to_owned(), site_said));
            }
            for (key, out) in [("pattern", 0), ("const", 1), ("enum", 1)] {
                let set = if out == 0 { &mut self.out.patterns } else { &mut self.out.words };
                match map.get(key) {
                    Some(Value::String(text)) => {
                        set.insert(text.clone());
                    }
                    Some(Value::Array(items)) => set.extend(items.iter().filter_map(Value::as_str).map(str::to_owned)),
                    _ => {}
                }
            }
            if let Some(Value::Array(required)) = map.get("required") {
                let mut names: Vec<String> = required.iter().filter_map(Value::as_str).map(str::to_owned).collect();
                names.sort();
                self.out.required.insert(names);
            }
            let said_here = site_said || (own.is_some() && !top);
            if let Some(name) = map.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
                if self.seen.insert(name.to_owned()) {
                    let def = self.defs[name].clone();
                    self.value(&def, false, said_here, in_change_of);
                }
            }
            let change = self.tool == "ask_raise" && kind == Some("change");
            for (key, inner) in map {
                match key.as_str() {
                    "$defs" if top => {}
                    "description" | "default" | "examples" | "pattern" | "const" | "enum" | "required" | "$ref" => {}
                    "properties" => {
                        if let Value::Object(properties) = inner {
                            for (name, property) in properties {
                                self.out.properties.insert(name.clone());
                                if top && self.tool == "threads_index" && THREADS_INDEX_FLATTENED.contains(&name.as_str()) {
                                    // Its own description, then its words alone.
                                    if let Some(text) = property.get("description").and_then(Value::as_str).filter(|text| !text.trim().is_empty()) {
                                        self.out.descriptions.push((text.to_owned(), false));
                                    }
                                    self.quiet = true;
                                    self.value(property, false, false, false);
                                    self.quiet = false;
                                    continue;
                                }
                                self.value(property, false, false, change && name == "of");
                            }
                        }
                    }
                    // An option of this place is still this place.
                    "anyOf" | "oneOf" | "allOf" => self.value(inner, false, said_here, in_change_of),
                    _ => self.value(inner, false, false, false),
                }
            }
        }
    }
    let mut walk = Walk { defs: &input["$defs"], tool, seen: HashSet::new(), out: Said::default(), quiet: false };
    walk.value(input, true, false, false);
    walk.out
}

/// A raw input as a thread's tool shows it, before compaction: without the
/// fields that tool leaves out (`THREAD_CREATE_OMITTED`,
/// `ITEM_FILE_OMITTED`, `ITEM_HOLD_OMITTED`, `THREAD_REGISTER_OMITTED`,
/// `CARDS_SET_OMITTED`, every field of `threads_index` but
/// `THREADS_INDEX_ADVERTISED`, the skills' fields their `skill_set_access`
/// tool takes, `SKILLS_OMITTED`) and with nothing inside
/// `item_file`'s `waits_on` and `things`, nor in its `claim` but its own
/// `description` (each said in one line, `ITEM_FILE_OPAQUE_WAITS`,
/// `ITEM_FILE_OPAQUE_THINGS`, `ITEM_FILE_OPAQUE_CLAIM`), nor anything of its
/// `closes_on` and `holder`, and of `item_hold`'s `holder`
/// (`ITEM_FILE_OPAQUE_CLOSES_ON`, `ITEM_HOLDER_WORDS`), nor of its `target`
/// and `threads_index`'s `project` (a line each).
/// Every other tool, and every field kept, as it is.
fn as_advertised(tool: &str, raw: &Value) -> Value {
    let mut input = raw.clone();
    // No speed, at any depth (`tools::without_speed`): the member's alone.
    pill_hub::tools::without_speed(&mut input);
    // A bundle's changes and a setup's sections, each said in a line
    // (`tools::said_in_a_line`).
    if matches!(tool, "settings_propose" | "project_propose" | "ask_edit") {
        pill_hub::tools::said_in_a_line(tool, &mut input);
        return input;
    }
    if let Some((_, omitted)) = SKILLS_OMITTED.iter().find(|(command, _)| pill_hub::tools::tool_name(command) == tool) {
        if let Some(Value::Object(properties)) = input.get_mut("properties") {
            properties.retain(|name, _| !omitted.contains(&name.as_str()));
        }
        if let Some(Value::Array(required)) = input.get_mut("required") {
            required.retain(|name| name.as_str().is_some_and(|name| !omitted.contains(&name)));
        }
        return input;
    }
    let keep: fn(&str) -> bool = match tool {
        "thread_create" => |name| !THREAD_CREATE_OMITTED.contains(&name),
        "item_file" => |name| !ITEM_FILE_OMITTED.contains(&name),
        "item_hold" => |name| !ITEM_HOLD_OMITTED.contains(&name),
        "thread_register" => |name| !THREAD_REGISTER_OMITTED.contains(&name),
        "contact_channel_cards_set" => |name| !CARDS_SET_OMITTED.contains(&name),
        "threads_index" => |name| THREADS_INDEX_ADVERTISED.contains(&name),
        _ => return input,
    };
    if let Some(Value::Object(properties)) = input.get_mut("properties") {
        properties.retain(|name, _| keep(name.as_str()));
    }
    if let Some(Value::Array(required)) = input.get_mut("required") {
        required.retain(|name| name.as_str().is_some_and(keep));
    }
    if tool == "item_file" {
        // Each wait and each thing said in a line; its claim too, the
        // claim's own words first; what closes it by the words it is read by.
        for list in ["waits_on", "things"] {
            if let Some(Value::Object(field)) = input.pointer_mut(&format!("/properties/{list}")) {
                field.remove("items");
            }
        }
        if let Some(Value::Object(shape)) = input.pointer_mut("/properties/claim") {
            shape.retain(|key, _| key == "description");
        }
        if let Some(Value::Object(shape)) = input.pointer_mut("/properties/closes_on") {
            shape.clear();
        }
    }
    // One line of its own (`tools::ITEM_HOLD_TARGET_SAYS`,
    // `tools::THREADS_INDEX_PROJECT_SAYS`), its type's words left out.
    if let Some(name) = [("item_hold", "target"), ("threads_index", "project")].iter().find(|(of, _)| *of == tool).map(|(_, name)| name) {
        if let Some(Value::Object(shape)) = input.pointer_mut(&format!("/properties/{name}")) {
            shape.clear();
        }
    }
    // Who holds it, by the words it is read by (`tools::ITEM_HOLDER_WORDS`).
    if matches!(tool, "item_file" | "item_hold") {
        if let Some(Value::Object(shape)) = input.pointer_mut("/properties/holder") {
            shape.clear();
        }
    }
    input
}

/// Every description anywhere in a compacted input, its kept definitions'
/// too.
fn all_descriptions(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                match (key.as_str(), inner) {
                    ("description", Value::String(text)) => out.push(text.clone()),
                    _ => all_descriptions(inner, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|inner| all_descriptions(inner, out)),
        _ => {}
    }
}

/// Field descriptions whose first paragraph is over the cap on purpose,
/// by how they open: none. A first paragraph is what the model reads, so
/// it is written to fit (`tools::FIELD_DESCRIPTION_CHARS`); one over it
/// would be cut, a default or a rule at its end lost unseen.
const OVER_CAP: &[&str] = &[];

/// A type's words said after its field's own that the cap cut, at most:
/// 9 measured 2026-12-09 (after merging main), each saying again what its
/// field said already: `targets::Target` after a `target` (`thread_create`,
/// `routine_*`), `rows::PicksUp` after `role_create`'s `picks_up`, an
/// account's `serves`, a place's purpose, a connection's `declares` and a
/// usage settings change.
const TYPES_CUT_AFTER_THEIR_FIELD: usize = 9;

#[test]
fn compaction_keeps_what_a_caller_needs_and_cuts_the_catalog() {
    let before = every_tool_uncompacted();
    let after = record_tools();
    assert_eq!(before.len(), after.len());
    let (input_before, input_after) = (inputs(&before), inputs(&after));
    let (sent_before, sent_after) = (as_sent(&before), as_sent(&after));
    let cut = |before: usize, after: usize| 100.0 * (before - after) as f64 / before as f64;
    eprintln!(
        "{} tools. inputs: {input_before} -> {input_after} bytes ({:.1}% cut). as sent (name, description, input), schemars' raw output with every description whole -> as sent now: {} -> {} ({:.1}%)",
        after.len(),
        cut(input_before, input_after),
        told(sent_before),
        told(sent_after),
        cut(sent_before, sent_after),
    );
    assert!(cut(sent_before, sent_after) >= 25.0, "as sent cut by {:.1}%", cut(sent_before, sent_after));
    let mut checked = 0;
    let mut over_cap = Vec::new();
    let mut cut_after_place = Vec::new();
    for (raw, tool) in before.iter().zip(&after) {
        assert_eq!(raw.name, tool.name);
        // What a model reads of the tool: its whole first paragraph, at most
        // 400 characters, never cut (a member's case is said after it).
        assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS && !tool.description.contains('\n'), "{}: {}", tool.name, tool.description);
        let own = raw.description.split(" For a member alone when ").next().unwrap_or_default();
        if tool.name == "threads_index" {
            // Said as its shown filters alone (`tools::THREADS_INDEX_SAYS`).
            assert_eq!(tool.description, THREADS_INDEX_SAYS);
        } else if !tool.description.starts_with(&first_paragraph(own)) {
            over_cap.push(format!("{} (its description, over {TOOL_DESCRIPTION_CHARS}): {}", tool.name, first_paragraph(own)));
        }
        let mut kept = Vec::new();
        all_descriptions(&tool.input, &mut kept);
        for text in &kept {
            assert!(text.chars().count() <= FIELD_DESCRIPTION_CHARS && !text.contains('\n'), "{}: {text:?}", tool.name);
        }
        assert!(tool.input.get("description").is_none(), "{}: the input says again what the tool is for", tool.name);
        let joined = kept.join("\n");
        let raw_input = as_advertised(&tool.name, &raw.input);
        let (raw_said, said) = (said_in(&tool.name, &raw_input), said_in(&tool.name, &tool.input));
        // Every description its model read is there whole: its first
        // paragraph, within the cap, an option's too (glossed after its
        // field, or its option kept).
        for (text, after_its_place) in &raw_said.descriptions {
            let first = first_paragraph(text);
            if first.chars().count() > FIELD_DESCRIPTION_CHARS && !OVER_CAP.iter().any(|opens| first.starts_with(opens)) {
                over_cap.push(format!("{}: {first}", tool.name));
                continue;
            }
            if joined.contains(&first) {
                checked += 1;
            } else if *after_its_place {
                cut_after_place.push(format!("{}: {first}", tool.name));
            } else {
                panic!("{} lost the description {first:?}", tool.name);
            }
        }
        // Nothing a caller must send or may send is lost, however deep: the
        // same fields, the same required ones, the same id patterns, the
        // same words.
        // Through what the input still reaches: a definition only a field
        // the tool no longer shows used names nothing.
        assert_eq!(names_integrations(&compact_schema(raw_input.clone())), names_integrations(&tool.input), "{}", tool.name);
        assert_eq!(raw_input["required"], tool.input["required"], "{}", tool.name);
        assert_eq!(raw_said.properties, said.properties, "{}: fields", tool.name);
        assert_eq!(raw_said.required, said.required, "{}: required", tool.name);
        assert_eq!(raw_said.patterns, said.patterns, "{}: patterns", tool.name);
        assert_eq!(raw_said.words, said.words, "{}: words", tool.name);
        let text = tool.input.to_string();
        for noise in ["\"$schema\"", "\"default\":null", "\"default\":\"\"", "\"default\":false", "\"default\":[]", "\"format\":\"int64\"", "\"format\":\"uint32\"", "\"description\":\"\""] {
            assert!(!text.contains(noise), "{} still has {noise}", tool.name);
        }
        // Every definition left is one something refers to.
        if let Some(defs) = tool.input.get("$defs").and_then(Value::as_object) {
            assert!(!defs.is_empty(), "{}: an empty $defs", tool.name);
            for name in defs.keys() {
                assert!(text.contains(&format!("\"#/$defs/{name}\"")), "{}: `{name}` is defined and never used", tool.name);
            }
        }
        // Each `$ref` names a definition that is there.
        for (at, _) in text.match_indices("\"$ref\":\"#/$defs/") {
            let name: String = text[at + 16..].chars().take_while(|c| *c != '"').collect();
            assert!(tool.input["$defs"].get(&name).is_some(), "{}: `{name}` is referred to and not defined", tool.name);
        }
        // Compacting again changes nothing.
        assert_eq!(compact_schema(tool.input.clone()), tool.input, "{}", tool.name);
    }
    assert!(over_cap.is_empty(), "first paragraphs over {FIELD_DESCRIPTION_CHARS} characters, cut unseen:\n{}", over_cap.join("\n"));
    for cut in &cut_after_place {
        eprintln!("a type's words after its field's, cut by the cap: {cut}");
    }
    assert!(cut_after_place.len() <= TYPES_CUT_AFTER_THEIR_FIELD, "{} types' words cut after their fields'", cut_after_place.len());
    assert!(after.iter().filter(|tool| names_integrations(&tool.input)).count() >= 5);
    eprintln!("{checked} descriptions kept whole; {} of a type, after its field's own, cut by the cap", cut_after_place.len());
    assert!(checked > 1_000, "{checked}");
}

/// Every tool fits 2 KB as sent; five named ones 4 KB; the tools still
/// over (`OVER_BUDGET`, each with its ceiling) may not grow, and leave the
/// list once they fit.
mod budget {
    /// What any tool may take, as sent (name, description, input).
    pub const TOOL: usize = 2_048;
    /// What the five named exceptions may take.
    pub const LARGE: usize = 4_096;
    /// The named exceptions: what asks a person, files work, runs a job, a
    /// routine (the largest of its tools) and a role (the largest of its).
    pub const LARGE_TOOLS: &[&str] = &["ask_raise", "item_file", "job_start", "routine_propose", "role_create"];
    /// Each ceiling is the smallest multiple of 64 B at or over the tool's
    /// measured size (a size that is a multiple of 64 B is its own
    /// ceiling): a tool may grow by less than 64 B and still pass; past
    /// that it fails.
    ///
    /// The tools still over their budget after Phase 1 (first paragraphs,
    /// caps, words as enums, `ask_raise` without the changes other commands
    /// raise), each with a ceiling just over what it measured on Boat
    /// (2026-12-09): a ratchet, never a target. What is left in each is the
    /// shape of what a thread may send (tagged unions the record takes from
    /// a thread: `WaitOn`, an item's `holder`/`source`, `RoutineCreate`, a
    /// connection's reach and backend, a thread's `origin`...), not words.
    /// Fitting them is Phase 2's (Hive, board #2965): smaller tools, or
    /// options hidden by decision. Lower a ceiling, or take a tool off the
    /// list, as it shrinks; never raise one without a new measurement here.
    ///
    /// Measured again on Home Sandbox (2026-12-10, `80a81bf3d` + #3302
    /// residuals): exact multiples of 64 B are their own ceilings now
    /// (`assistant_contact_approve`, `place_update`), and the tools that
    /// shrank since Phase 2 are lowered to theirs (`thread_create`,
    /// `assistant_routine_upsert`).
    ///
    /// Measured again on boat.dev (2026-12-14, #7648 m7): a thread's tools
    /// no longer show the `id` it would choose for a new row
    /// (`tools::CHOSEN_ID_COMMANDS`), so the tools that lost it are lowered
    /// to theirs (`item_file`, the routines', `connection_make`,
    /// `thread_create`, `rule_add`, `role_create`, `place_add`,
    /// `assistant_contact_preapprove`, `playbook_create`, `resource_add`,
    /// `assistant_a2a_send`, `git_account_add`), and the reads that had
    /// shrunk since too (`recall_read`, `board_read`); `project_create` and
    /// `board_post_many` fit 2 KB and are off the list.
    ///
    /// Hill-Climb 13A-1 (2026-12-21, boat.dev): `item_file` fits its 4 KB
    /// (`LARGE_TOOLS`) and is off the list: each thing, what closes it and
    /// its claim said in a line (`tools::ITEM_FILE_OPAQUE_THINGS`,
    /// `ITEM_FILE_OPAQUE_CLOSES_ON`, `ITEM_FILE_OPAQUE_CLAIM`), `holder`
    /// whole, `rank` not shown (`tools::ITEM_FILE_OMITTED`). Was 5568 (5553).
    pub const OVER_BUDGET: &[(&str, usize)] = &[
        // NI-W4 (2026-12-23, boat.dev): `secret_leases`, the approved Inbox
        // leases a job is given: one line and a bare list (134 B; each
        // lease's own fields are checked by the hub, not spelled out here).
        // It measured 4_094 B before, 2 B under its 4 KB.
        // 2026-12-26 (Proxmox Heavy 1, job_01MARKR4TSQEC108S3YRXGZJY6): its
        // sandbox's `keep`, `ttl_s` and `pull` say when a kept one is asked
        // and the least time to live a job needs, +253 B of words. Was 4288
        // (4243).
        // 2026-12-27 (itm_01MAVSJZGXHZCVEH648B08ZH0W): `secret_ask`, the
        // approved ask a vaulted login among its `secrets` is given on: one
        // line and its id's pattern (Proxmox Heavy 1,
        // job_01MAVX7B9S7Z7XQRG76KAS379W). Was 4496 (4496). Its other words
        // then cut by 88 B, to keep a writer's core within its quota. Was
        // 4576 (4576).
        // 2026-12-30 (itm_01MB3PPRXEVZ8NVAKD2G753N3D): `if_allowed`, a
        // boolean and one line (+89 B); its other words cut, to keep a
        // writer's core within its quota.
        // 2026-12-31 (itm_01MAW8Q06985C9KXBSBP5HPR7Z): the most a `pull`
        // brings back and what to do past it, and that a cloud thread's
        // `folder` is persistent (+86 B); its sandbox's other words cut by
        // as much. Was 4608 (4604).
        // 2027-01-01 (itm_01MAJXDM4DYTWWB9GTXB7YJ8FQ): that a running
        // `sandbox` names its `provider` unless kept (+23 B); `place` and
        // `folder` say less by more. Was 4608 (4601).
        // 2027-01-01 (itm_01MAJC2K6XA6ADSGBXFCA1AW8S): its sandbox's
        // `priority`, two words and one line (+108 B); its other words cut by
        // 104 B. Was 4608 (4598).
        // 2027-01-02 (itm_01MB9T472JPTTBWMXZY53CBVDF): that `from` is no kept
        // sandbox's id (+53 B); its sandbox's other words cut by 49 B. Was
        // 4608 (4602).
        ("job_start", 4608), // 4606
        // TP-3 (2026-12-17, boat.dev): tools now, measured as first
        // offered. `api_provider_add` carries a model's caps
        // (`ModelCapsPatch`) per model; the member's UI and notification
        // preferences their whole patch shapes.
        // MM-1 (itm_01MA9HHDQ93VRQ78DQP4VSQRE9, 2026-12-21, boat.dev): a
        // model's caps say whether it reads PDFs, hears audio or watches
        // video (`ModelCapsPatch::supports_pdf/audio/video`, deny by
        // default): three `{"type":["boolean","null"]}` fields with no
        // words, +133 B. Was 3712 (3689).
        ("api_provider_add", 3840), // 3822
        // In-App Messaging Mode IM-1 (2026-12-20, boat.dev,
        // itm_01MA9G3J631DHJ2QWB6DRDW2MB): the `in_app_assistant` category,
        // `badge_source`, `preview_privacy`, `sound` and `category_sounds`
        // for the member and each device (`OverrideChoices`), a project's
        // switches apart (`ProjectOverrideChoices`) and quiet hours'
        // `allow_in_app_assistant`; each choice's values said once on its
        // type, never one by one. Was 2496 (2445). In-app and push apart
        // (itm_01MAESRC2W0KKSCG05QFDC3GS5): `in_app` and `push` on the member
        // and each device (`ChannelOverrideChoices`, said once), and what a
        // name already says no longer said. Was 4672 (4608).
        ("member_set_notification_prefs", 3968), // 3871
        // The member's UI preferences, TP-3's too: since Sidebar sections
        // SB-WAIT-1 (itm_01MA56PJ8ARAPMMF56PP94C7D1) also
        // `show_waiting_section`, `hide_working_section` and
        // `hide_snoozed_threads`. Was 2436.
        // Appearance Wave A1 (2026-12-25): `appearance`, its fonts and a
        // theme's whole palette (`AppearancePrefsPatch`), +2_792 B, sent only
        // by a hub that offers it (`Catalog::without_appearance`). Was 3072
        // (3043). Since the Discussions redesign
        // (itm_01MAN74PGXM2KX29RNV06MJ1VA) also `answers_only`. Was 5888
        // (5835). Since the app's languages (itm_01MAW64BC0D31BR20DYTS27WKZ)
        // also `locale`, sent only by a hub that offers it
        // (`Catalog::without_locale`). Was 6080 (6011).
        ("member_set_ui_prefs", 6400), // 6326
        // Routines S1 (2026-12-09, Boat): a routine's programs (a watcher,
        // a gate, a script action, where each runs and an event's filter)
        // are its new shape, said flat (`RoutineScript`, `RoutineRunsOn`).
        // Was 6592 / 6464 / 6080 (6585 / 6438 / 6065).
        // Secret Ask Track 3 (2026-12-14, boat.dev): `env_secrets` on a
        // watcher, a gate and a script (a kept secret under a variable of
        // another name). Was 9536 / 9344 / 9024 (9477 / 9330 / 9008).
        // `when`'s `integration_trigger` (#76430, 2026-12-26, boat.dev,
        // job_01MAS7M0QDX4DTX7X0Y07WHBWB): its fields and its filter's, no
        // longer left out of the schema. Was 9728 / 9536 / 9280 (9667 / 9476
        // / 9227).
        ("routine_propose", 11200), // 11185
        ("routine_create", 11072), // 11015
        ("routine_update", 10624), // 10619
        ("thread_send_attached", 7808), // 7752
        // Measured again on Boat (2026-12-13, Integrations S2 reader
        // residuals): 6395, after reader runs (was 6368).
        ("connection_make", 6336), // 6322
        // Shown without `origin` and `anywhere`
        // (`tools::THREAD_CREATE_OMITTED`): was 4864 (4854).
        // HC-O1 (2026-12-16, boat.dev): `first_message`, the atomic opening
        // of a delegated thread (`claim => run`). Was 3328 (3296); measured
        // 3466 with a longer field text, trimmed to about 3435.
        // Hive opening headroom (2026-12-23, boat.dev,
        // itm_01MAGDX89RNJQG16B75N5JDPPB): its fields' words shortened. Was
        // 3520 (3486). `threads_index` (was 2112) and `board_read` (was
        // 2176) fit 2 KB since, and are off the list. Its size is no
        // matter to Pi, which never registers it eagerly (`PI_EAGER_SKIP`):
        // it may get shorter.
        // Its sandbox's template (`sandbox_image`): was 3136 (3101).
        ("thread_create", 3264), // 3210
        ("wait_add", 4544), // 4509
        ("rule_add", 4352), // 4333
        // HM-3 Step 4 (2026-12-10, Boat): a role's `auto_dispatch`. Was
        // 4416 (4367) and 4032 (4010).
        // Role.target (2026-12-15, boat.dev, waves/active #15651 Step 4):
        // where a role's threads run, with `ExecTarget`'s words whole after
        // the field's. Was 4416 (4397) and 4160 (4122).
        // Token Efficiency Fix 3 (2026-12-19, boat.dev, waves/active
        // #18434 Step 1): a role's `context_window` (`ContextWindow`) and
        // `auto_compact_cold_over`. Was 4672 (4613).
        // +`prompt_cache_ttl` (opt-in 1h prompt cache): its field and its
        // type, beside the multi-source `source`. Measured with both on
        // boat.dev (#51574, job_01MAG9Q5ST7BZB6CH0TZJHS23V): ~1% over.
        // +`auto_rotate_over` (#51636 Wave B, 2026-12-24, Home Sandbox Heavy 2,
        // job_01MAMRPEX2RKE8E8YG7QHRQBWZ): one number and its line. Was 5100.
        ("role_create", 5248), // 5187
        ("place_add", 4224), // 4205
        ("wait_remove", 4224), // 4208
        // Phase 3.2 (2026-12-18, boat.dev, waves/active #24220 Step 4): a
        // wait on an item takes `when` (`WaitCondition`) and `on_skip`
        // (`OnSkip`), the shape of a conditional step. Was 4224 (4207).
        ("item_wait", 4928), // 4865
        ("usage_set_settings", 4096), // 4080
        // Token Efficiency Fix 3 (2026-12-19, boat.dev, #18434 Step 1): the
        // same two fields, and `clear` naming them. Was 4480 (4474).
        // +`prompt_cache_ttl` and `clear` naming it (#51574), beside the
        // multi-source `source` (+45): the same job, ~1% over.
        // +`auto_rotate_over` and `clear` naming it: the same job. Was 5000.
        ("role_update", 5056), // 5031
        // A reader's text may be sent as `reader` (Integrations S2 follow-up,
        // reader runs). Measured again on Boat (2026-12-13, reader
        // residuals): 3963, lowered to its ceiling. Was 4000 (3993).
        ("connection_update", 3968), // 3963
        // `#7648` P2-3 (2026-12-14, Boat): a resource is a reach's target
        // too. Was 3776 (3744).
        // One-off role placement Slice 1 (#20765, 2026-12-18, boat.dev,
        // itm_01MA5G4A26ZAWTZC7SZPQ47V0N): a machine's Isolated VM and a
        // sandbox provider are a reach's targets too (`node_vm`,
        // `sandbox_provider`), and `inherit` resets either. Was 4032 (3971).
        ("reach_set", 4736), // 4693
        ("assistant_routine_upsert", 3136), // 3136
        ("render_image", 3392), // 3374
        // Contact Wikis S1a (2026-12-14, boat.dev): a contact's `wiki`
        // mode in `Capabilities`. Was 3328.
        // Assistant Hive Mind S1 (2026-12-21, boat.dev): `hive_mind` and
        // `private_from_contacts` in `Capabilities`. Was 3520 (3482).
        ("assistant_contact_approve", 3712), // 3675
        ("rule_edit", 3200), // 3178
        ("recall_read", 3008), // 2947
        ("plugin_install", 3072), // 3015
        // Contact Wikis S1a (2026-12-14, boat.dev): a contact's `wiki`
        // mode in `Capabilities`. Was 2880 (2834).
        // Assistant Hive Mind S1: `hive_mind`, `private_from_contacts`. Was 3008.
        ("assistant_contact_preapprove", 3200), // 3181
        // Phase 3.2 (2026-12-18, boat.dev, #24220 Step 4): a step's
        // `wait_rules` (`PlaybookWaitRule`: a step, `when`, `on_skip`).
        // Was 2816 (2803).
        ("playbook_create", 3584), // 3544
        ("channel_add", 2752), // 2714: `setting_up` (Channels wizard)
        // `#7648` P2-3 (2026-12-14, Boat): who a new resource reaches
        // (`reach`), so a thread's is kept to its own work.
        ("resource_add", 2688), // 2674
        // `idempotency_key` on the outward sends (2026-12-12,
        // itm_01M9MXY2BZ0TRYSZB7WNE294EH): a strict client must see the
        // key a late send's retry passes. Was 2688 (2667). Measured 2806
        // on `5a2ce6679` (Home Sandbox), after #8510's longer description.
        ("assistant_a2a_send", 2752), // 2733
        // Contact Wikis S1a (2026-12-14, boat.dev): a contact's `wiki`
        // mode in `Capabilities`. Was 2624 (2592).
        // Assistant Hive Mind S1: `hive_mind`, `private_from_contacts`. Was 2752.
        ("assistant_contact_update_preapproval", 2944), // 2939
        ("recall_ask", 2496), // 2470
        ("recall_search", 2496), // 2466
        // Interactive Asks S1 (`AnswerValue::Model`) + Ask comment attachments
        // (`note_files`, `note_refs`): combined ceiling over 3024/2656 (+568 B).
        ("ask_answer", 3648), // ~3592
        ("ask_answer_many", 3264), // ~3224
        // Phase 3.2 (2026-12-18, boat.dev, #24220 Step 4): a step's
        // `wait_rules`, as `playbook_create`. Was 2496 (2445).
        ("playbook_update", 3200), // 3186
        // Contact Wikis S1a (2026-12-14, boat.dev): a contact's `wiki`
        // mode in `Capabilities`. Was 2368.
        // Assistant Hive Mind S1: `hive_mind`, `private_from_contacts`. Was 2560.
        ("assistant_contact_set_tier", 2752), // 2711
        ("account_add", 2304), // 2262
        // Contact Wikis S1a (2026-12-14, boat.dev): `contact`, a contact's
        // wiki instead of a project's (its id's pattern alone, no words).
        // Hill-Climb 16B+17 (2026-12-26): `expected_version` said once and
        // shorter. Was 2176 (2121).
        // `watch_paths` in one repository (itm_01MB4AD0D5S2DNQMTS67RQ08F6),
        // paid for by `body`, which said again what the description says.
        ("wiki_write", 2112), // 2102
        ("node_vm_configure", 2176), // 2174
        ("git_account_add", 2112), // 2088
        ("place_update", 2112), // 2112
        ("queue_move", 2112), // 2094
        // MCP tool parity Wave 1 (2026-12-17, boat.dev): an integration's
        // profiles and a place's access, offered to the owner's assistant
        // and Home alone and never core (found with `tool_find`), each as
        // its member command's schema (`IntegrationProfileAdd` and
        // `IntegrationProfileUpdate` carry a forge's Git settings and a
        // way in's values). Slimming them is a residual.
        ("integration_profile_add", 6528), // 6444
        // Wave AMN-2 adds `allow_agent_managed_nodes`: measured 6761 B on boat.dev.
        // A new slug signs it out: one short sentence, 72 B.
        ("integration_profile_update", 6848), // 6833
        ("integration_set_access", 3072), // 3038
        // Foundations F1-B (#27706, 2026-12-19, boat.dev): `contracts` slots
        // (lazy tool, never core; `Option<Vec<Value>>` schema like `actions`).
        // Was under 2 KB. Sidebar-pinned wiki docs (#30646, 2026-12-19,
        // boat.dev job_01MA7C60XDH8VJS3MCSXYHWPRK): `wiki_page`, its id's
        // pattern and one line, measured 2350 B.
        // Publish from a file (itm_01MAEJND48VMEW87H25EBHDE8D, 2026-12-22,
        // boat.dev job_01MAF510WQ6FBV8TRJHGXDHTES): `path` and
        // `expected_sha256`, one line each, measured 2542 B.
        // `custom_icon` (a brand, a file, an SVG or a picture), offered by a
        // hub that draws it (`Catalog::without_view_badges`). Was 2560.
        // `takes_update`, one line, sent only by a hub that offers it
        // (`Catalog::without_stock_view_edits`). Was 3072 (3039).
        ("sidebar_page_upsert", 3200), // 3137
        // Deliverable outcome linking (#44641, 2026-12-21, boat.dev
        // job_01MACNQ96NNCC4JR5HEPM2TJAC): `outcome`'s one line (link, or
        // move with `deliverable`), measured 2125 B. Was under 2 KB. Step 4
        // (boat.dev job_01MACTQQRKE9B5YYJWG07GYCC2): `deliverable` says
        // other fields are ignored, measured 2148 B.
        ("deliverable_register", 2176), // 2148
        // Hive check-in coalescing (#51636 Wave B, 2026-12-24, Home Sandbox
        // Heavy 2): the window between event check-ins, owner routing, which
        // stale work wakes idle threads, and the pause after empty ones, a
        // line each. The Hive's alone and never core. Was under 2 KB. Then
        // `additionalProperties: false`: an unknown key is refused.
        ("project_set_check_in_policy", 2624), // 2600
        // Cloud Sandboxes capacity limits (#73311, itm_01MAKDJZM0GTH0KSJ7ER5YV92Y):
        // `max_sandboxes` and `max_threads` alongside main's per-provider
        // sizing fields (`max_size`, `max_vcpu`, `max_ram_gb`); lazy tool,
        // never core. Measured 2228 B on boat.dev.
        // Its default template (`default_image`): was 2240 (2228).
        // Kept to pinned jobs (#92347, itm_01MB36E04NGTVZ45HXXNXNNBDK,
        // 2026-12-30): `routing`, its one line said by its type alone, and
        // `pinned_for_s`. Was 2368.
        ("sandbox_provider_update", 2624), // 2623
        // Cards v2 V2 (itm_01MARBXCY83PS7WVX8DXQG2KB5, 2026-12-28): `data`'s
        // `blocks`, what each of the ten kinds is for and takes, and three
        // worked examples; offered by a hub that says `feat:cards_ux_v2`
        // alone (`Catalog::without_card_blocks`), never core. Under what
        // `tool_find` tells whole of a tool looked up by name (`FIND_CAP`).
        // Was under 2 KB, and is without them.
        // V5's card kit (`kit`, and what a page is for beside `blocks`) is said
        // in the same room: one of the three examples made way for it.
        ("card_create", 3648), // 3640
    ];
}

#[test]
fn every_tool_fits_its_budget() {
    let all = every_tool();
    let mut sizes: Vec<(usize, &str)> = all.iter().map(|tool| (sent(tool), tool.name.as_str())).collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    eprintln!("largest as sent: {:?}", &sizes[..10]);
    for (size, name) in &sizes {
        if *size > budget::TOOL {
            eprintln!("over 2 KB: {name} {size}");
        }
    }
    for name in budget::LARGE_TOOLS {
        assert!(all.iter().any(|tool| tool.name == *name), "`{name}` is no tool");
    }
    let mut seen = HashSet::new();
    for (name, ceiling) in budget::OVER_BUDGET {
        assert!(seen.insert(*name), "`{name}` is listed twice");
        let tool = all.iter().find(|tool| tool.name == *name).unwrap_or_else(|| panic!("`{name}` is no tool"));
        let own = if budget::LARGE_TOOLS.contains(name) { budget::LARGE } else { budget::TOOL };
        assert!(sent(tool) > own, "`{name}` fits its budget now ({} B of {own}): take it off OVER_BUDGET", sent(tool));
        assert!(*ceiling > own, "`{name}`'s ceiling {ceiling} is under its budget {own}");
    }
    let mut over_ceiling = Vec::new();
    for tool in &all {
        let size = sent(tool);
        let ceiling = match budget::OVER_BUDGET.iter().find(|(name, _)| *name == tool.name) {
            Some((_, ceiling)) => *ceiling,
            None if budget::LARGE_TOOLS.contains(&tool.name.as_str()) => budget::LARGE,
            None => budget::TOOL,
        };
        if size > ceiling {
            over_ceiling.push(format!("`{}` is {size} B as sent, over its {ceiling} B", tool.name));
        }
    }
    assert!(over_ceiling.is_empty(), "{}", over_ceiling.join("\n"));
    let over = sizes.iter().filter(|(size, _)| *size > budget::TOOL).count();
    eprintln!("{} tools; {over} over 2 KB ({} on the ratchet, {} named for 4 KB)", all.len(), budget::OVER_BUDGET.len(), budget::LARGE_TOOLS.len());
}

/// What `sidebar_page_guide` answers with is read whole by every agent that
/// makes a View. What `pill.call` carries is written in from the bridge's
/// own lists (about 4.5 KB), so it is held apart from the words written by
/// hand: those stay under 40 KB, on either kit.
#[test]
fn the_view_guide_fits_its_budget_on_either_kit() {
    const WRITTEN_MOST: usize = 40 * 1024;
    const WHOLE_MOST: usize = 46 * 1024;
    use pill_hub::sidebar_pages::{guide_text, guide_text_with_links};
    for (kit, whole) in [(2, guide_text(2)), (3, guide_text(3)), (3, guide_text_with_links(3))] {
        let (before, rest) = whole.split_once("\n- `pill.call(tool, args)`: ").expect("what a View may call");
        let (call, after) = rest.split_once("\n- `pill.data.list(").expect("what follows it");
        let written = before.len() + after.len();
        eprintln!("the View guide, kit {kit}: {} bytes ({written} written, {} from the bridge's lists)", whole.len(), call.len());
        assert!(written <= WRITTEN_MOST, "kit {kit}'s guide is {written} bytes by hand, over {WRITTEN_MOST}: say it once, or cut");
        assert!(whole.len() <= WHOLE_MOST, "kit {kit}'s guide is {} bytes whole, over {WHOLE_MOST}", whole.len());
    }
}

#[test]
fn a_worker_is_offered_its_tier_within_its_budget() {
    let all = every_tool();
    let worker = held_to(all.clone(), &AssistantCaller::Worker { drafts_outward: false });
    let hive = held_to(all.clone(), &AssistantCaller::Hive);
    let home = held_to(all.clone(), &AssistantCaller::Work);
    let owner = held_to(all.clone(), &AssistantCaller::Owner);
    for (kind, list) in [("worker", &worker), ("hive", &hive), ("home", &home), ("owner", &owner)] {
        eprintln!("{kind}: {} tools, {} bytes as sent, {} bytes as a ToolSpec list", list.len(), as_sent(list), bytes(list));
    }
    assert_eq!(worker.len(), WORKER_TOOLS.len(), "every tool named for a worker is offered");
    // 79 since `entities_resolve` (ids named in a message, read at once,
    // as compartment-safe as `record_rows`) became a worker's tool.
    // 80 since `ask_update` (an open ask changed by its asker, which names
    // `ask_raise`'s parts and brief rather than repeating them, about
    // 1.5 KB) became one too.
    // 82 since `consult_model` (Slice 1B, +1) and `wiki_asset_upload` +
    // `wiki_asset_list` (Spec Wiki S2, +2) became a worker's tools.
    // 86 since `board_task_move` (+1, MCP Surface Phase 3) and Quick Go-To's
    // reads (`files_volumes`, `files_find`, `files_recent`, +3) sit in every tier.
    // 88 since `outward_record` and `outward_list` (an outward action a
    // reply may follow, with its correlation ids; Assistant Cross-Project
    // Context Slice 2, +2) became every tier's.
    // 98 since a worker manages its own helper threads (+12:
    // `thread_create`, `thread_send`, … `thread_queued_edit`;
    // itm_01M9FBT71B51DMVZ7Q2BDF7PQ3), all deferred, none in its core.
    // Wakes, renames, links and queue moves stayed the Hive's until the
    // record guarded them (#6799 P1-2; back at 108 below).
    // 100 with both (+12 helper-thread tools, +2 outward).
    // 101 since `thread_wait_helpers` (how a worker is woken by its own
    // helpers: as each ends or once all have, or parked with no end;
    // itm_01M98045TV9FYK56RZMQFP1FAQ) became a worker's tool, deferred,
    // not in its core.
    // 102 since `threads_search` (Search over thread text, beside
    // `threads_index`; deferred, not core) became every tier's.
    // 108 once `#5942` guards renames, links, queue moves and wakes and
    // they are a worker's again (+6, itm_01M9J10QD35VJF4EHBX9MZXRN1).
    // 120 since Sidebar Pages S1's twelve (`sidebar_page_guide`, `_list`,
    // `_read`, `_upsert`, `_update_meta`, `_archive`, `_unarchive`,
    // `_revert`, `_diagnostics`, `_store_get`, `_store_set`,
    // `_dataset_put`) are every tier's, none core.
    // 124 since the Layer-2 integration tools (`integration_catalog`,
    // `integration_exec`, `integration_suggest`,
    // `integration_request_access`; Wave A3) are every tier's, none core.
    // 130 since DL-3A's hub tools (`deliverable_inspect`,
    // `deliverable_patch`, `deliverable_propose`, `deliverable_diff`) and a
    // deliverable's notes, read and answered by the thread its wake tells
    // (`deliverables_notes`, `deliverable_note_update`), are a worker's
    // (+6), deferred, none in a core list; 131 since S2's
    // `sidebar_page_action_preflight` is every tier's too, not core.
    // 137 since DL-3P's deliverable lifecycle (`deliverable_register`,
    // `deliverable_pin`, `deliverables_list`, `deliverables_get`,
    // `deliverables_revisions`, `deliverables_pins`) is a worker's (+6),
    // deferred, none in a core list.
    // 138 since `consult_cancel` (a consult running cancelled by its id or
    // its thread's; deferred, not core) sits beside `consult_model`.
    // 139 since `notify_user` (Mobile M3 device push ping; deferred, not core)
    // sits in `WORKER_TOOLS`.
    // 142 since branch handoffs (`branch_publish`, `branch_fetch`,
    // `branch_list`; deferred, not core) sit in `WORKER_TOOLS`; 146 since
    // DL-4's four cloud provider deliverable tools (`72460c73a6`) sit there;
    // 147 since `branch_push` does too (a worker's to `wip/<slug>` alone).
    // 149 since Detachable Ops Phase 1's `op_wait` and `op_cancel` (waiting
    // on or stopping a consult gone on in the background) are every tier's
    // through `WORKER_TOOLS` (+2), deferred, none in a core list.
    // 151 since `decision_record` and `decision_retract` (Wave HM-5, the
    // decision ledger; deferred, never core) became every tier's.
    // 152 since `discussion_create` is a worker's (HM-10: another project's
    // Hive told what bears on it; deferred, not core, held from a reader).
    // 153 since `thread_find` (Wave B1, Find inside a thread and those
    // linked to it, beside `threads_search`; deferred, not core).
    // 155 since `integration_routing_get` and `integration_routing_set`
    // (First-Class Stripe Link UX: read and set a thread's own default
    // integration profile/card; deferred, not core) sit in `WORKER_TOOLS`.
    // 156 since `thread_rotate` (a session rotated or its context cleared
    // in place, `include_recent: false`; deferred, not core) is a worker's.
    // 159 since Wave AMN-2's `agent_node_attach`, `agent_node_list` and
    // `agent_node_detach` (Agent-Managed nodes; deferred, never core) did.
    // Interactive Asks S1 adds no worker tool.
    // 160 since `files_grep` (RF-1: a folder on a machine searched as
    // ripgrep does, beside `files_read_from_node`; deferred, not core,
    // listed outright only to a thread in a cloud sandbox) did.
    // 161 since `deliverable_commit` (a revision from its bytes, from a
    // cloud sandbox too; deferred, not core) sits beside the DL-3A four.
    // 162 since P0-B's `job_find_verified` (verification receipts by job
    // or tree; deferred, never core) sits in `WORKER_TOOLS`.
    // 163 since Foundations F1-A's `workflow_guide` (Pill's built-in
    // workflow guides, read on demand; deferred, never core) is a worker's.
    // 165 since Foundations F2's `sidebar_page_contract_store_list` and
    // `_upsert` (its project's Kept-in-Pill contract rows; deferred, never
    // core) sit in `WORKER_TOOLS`.
    // 168 since AppDrop Slice 1's `integration_appdrop_publish`, `_drops`
    // and `_crashes` (deferred, not core) sit in `WORKER_TOOLS` too.
    // 169 since `branch_delete` (a `wip/<slug>` deleted on origin: a
    // worker's own, the Hive's any; deferred, not core) sits beside
    // `branch_push`.
    // 172 since origin itself is reached through the hub (`git_remote_refs`,
    // `git_fetch`, `git_tag`; #27605, deferred, never core) beside them.
    // 174 since usage and its prices are read (`usage_dashboard`,
    // `usage_settings`; ask_01MAA0Z0XNARZZETKACVMH992Y, deferred, never
    // core); changing them (`usage_set_settings`) is still no worker's.
    // 185 since Wave PB-4D offers a worker what the record already lets it
    // do (+11, deferred, never core): its resources taken and given back,
    // a board task's leases and its own channel pin or mute, a kept file
    // or picture read, and the record's deliverable revision, proposal,
    // note and archive commands (the eight that write held from a thread
    // that only reads, `READS_ONLY_HELD`).
    // 186 since RC-1's `node_remote_commands_configure` (the ask a remote
    // command's refusal names while a machine's are off; deferred, never
    // core, held from a reader) does.
    // 190 since VC-1's vault tools (`secret_intake_link`,
    // `secret_totp_code`, `secret_card_fill`, and `secrets_list` moved
    // from the Hive's; deferred, never core) are a worker's.
    // 191 since what threads spent is read too (`usage_thread`, beside
    // `usage_dashboard`; ask_01MAA0Z0XNARZZETKACVMH992Y, deferred, never
    // core), held to the threads the worker sees.
    // 192 since VS-1's `secret_login_fill` (a vaulted login's field filled,
    // origin-pinned; deferred, never core) is a worker's.
    // 196 since PC-2's pill.link cards (`card_create`, `card_update`,
    // `card_revoke`, `card_list`; deferred, never core) are a worker's
    // too (195 before VS-1).
    // 199 since save-to-folder's `deliverable_save`, `attachment_save` and
    // `files_save_from_node` (#41852; deferred, never core, held from a
    // reader) are a worker's.
    // 200 since Foundations F4-A's `workflow_match` (the reviewed workflows
    // matched to some work, beside `workflow_guide`; deferred, never core,
    // never a contact's) is a worker's too.
    // 201 since `project_check_in_state` (its project's check-in state,
    // read only, for a diagnostic thread; deferred, never core) is a
    // worker's; the ledger and policy writers stay the Hive's.
    // 202 since `files_download_link` (a temporary pill.link download
    // link to a file of its own or a kept one; deferred, never core, held
    // from a reader) is a worker's.
    // 207 since the five writes of the owner's files on his machines
    // (`files_write_on_node`, `_edit_`, `_move_`, `_delete_`, `_mkdir_`;
    // hub-owned, deferred, never core) are a worker's.
    // 213 since NI-W7's metered renders (`media_render_estimate`,
    // `_start`, `_update`, `_status`, `_cancel`) and `deliverable_promote`
    // (+6; deferred, never core) sit there too.
    // 214 since Track 1A's `thread_rewind_preview` (what rewinding a thread
    // would do, changing nothing, beside `thread_changes`; deferred, never
    // core) is a worker's too.
    // Measured 212 once Integration Routing's two left; 214 again since a
    // wiki picture is seen and saved (`wiki_asset_read`, `wiki_asset_save`;
    // deferred, never core, the save held from a reader).
    // 216 since NI-W2's pull request cards (`integration_pr_snapshot`,
    // `integration_pr_refresh`; deferred, never core, held from a reader)
    // are a worker's.
    // 217 since `thread_allow_paths` (more folders for itself, always asked
    // of the member; deferred, never core) does: what a files tool's refusal
    // names under fine-grained folder access.
    // 219 since the composer's `snippet_save` and `snippet_remove` (C12;
    // deferred, never core, held from a reader).
    // 220 since AVW-1's `secret_store` (deferred, never core, held from a
    // reader, on a hub that offers `agent_vault_writes`) is a worker's too.
    // 221 since NI-W5's `integration_outward_send` (an email or invite the
    // member approved in Inbox, sent once; deferred, never core, held from a
    // reader).
    // 224 since a thread's live subscriptions (`integration_subscribe`,
    // `integration_unsubscribe`, `integration_subscriptions`; +3; deferred,
    // never core, listed by a hub that offers them alone).
    // 225 since a View's status badge (`sidebar_page_badge_set`; deferred,
    // never core, listed by a hub that offers `sidebar_view_badges` alone).
    // 227 since a queue's `thread_queued_list` (a read) and
    // `thread_queued_clear` (held by the record as `thread_queued_cancel`
    // is) are a worker's; deferred, never core.
    // 228 since TP-4's `deliverable_note_send_batch` (its own drafts sent as
    // one batch, beside the note tools above; deferred, never core, held from
    // a reader).
    // 229 since `sidebar_page_allow_paths` (folders a View it publishes may
    // read, always asked of the machine's owner; deferred, never core).
    // 230 since `files_send_to_node` (a file sent to a machine, beside the
    // writes above; deferred, never core, held from a reader).
    // 233 since a cloud sandbox's screen (`sandbox_screen_start`, `_action`,
    // `_stop`; +3; deferred, never core, held from a reader, listed by a hub
    // that offers `sandbox_screens` alone).
    // 234 since `wiki_clear_review` (a review mark made by mistake withdrawn,
    // beside `wiki_check_watch_paths`; deferred, never core, held from a
    // reader).
    // 235 since a View's settings (`sidebar_page_customize`; deferred, never
    // core, listed by a hub that offers `view_customize` alone).
    // 236 since `item_update` (an open item's title or body edited in
    // place; deferred, never core, held from a reader) sits beside
    // `item_stuck`.
    // 237 since `sidebar_page_patch` (part of a View's page edited; deferred,
    // never core).
    assert!(worker.len() <= 237, "{} worker tools", worker.len());
    assert!(WORKER_TOOLS.contains(&"project_check_in_state") && worker_names_of(&worker).contains("project_check_in_state"));
    for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }] {
        assert!(allowed("project_check_in_state", &caller) && !listed("project_check_in_state", &caller), "deferred for {caller:?}");
        for write in ["project_set_check_in_ledger", "project_set_check_in_policy"] {
            assert!(!allowed(write, &caller) && HIVE_ONLY_TOOLS.contains(&write), "{write} for {caller:?}");
        }
    }
    // What its model is sent: each tool's name, description and input
    // (a ToolSpec's `label` and `reads` are for the app's list, not the
    // model).
    // 118 KB since `render_image` (its table, cards, brief and chart
    // schema, about 6 KB) became a worker's tool.
    // 119.5 KB since `entities_resolve` (about 1.1 KB) became one too.
    // 121.5 KB since an ask's review `blocks` (`ReviewBlock`'s compact
    // schema, about 560 B, in `ask_raise`) and main's `command.rs` notes:
    // 119_681 B measured 2026-12-09; with `ask_update` and parts' `when`,
    // 121_218 B the same day, under it still.
    // 123 KB once main's `sandboxes_list` notes and an answer's
    // `expect_rev` came too: 121_421 B measured 2026-12-09, 79 B under the
    // old ceiling.
    // MCP Surface Phase 1 + Slice 1B (`consult_model`): `ceilings::WORKER_BYTES`.
    assert!(as_sent(&worker) <= ceilings::WORKER_BYTES, "the worker's list is {} bytes as sent", as_sent(&worker));
    // About a third of the catalog: 34% since DL-3P's deliverable
    // lifecycle (six tools, about 7 KB as sent) is a worker's too; 35%
    // since branch handoffs, `branch_push` with them, are (measured
    // 149_135 of 437_672 B, 34.07%). 36% since Wave HM-5's decision tools,
    // HM-10's `discussion_create`, Wave B1's `thread_find`, Wave AMN-2's
    // three Agent-Managed node tools, and `deliverable_commit` are every tier's.
    // 37% since save-to-folder (+3), F4-A `workflow_match` (+1) and seamless
    // node file writes (`files_*_on_node`, +5, deferred, never core) are every
    // tier's (measured 213_195 of 588_982 B, 36.20%).
    // Still 37% with NI-W7's five metered render tools and
    // `deliverable_promote` (+6, deferred, never core) every tier's too
    // (measured 221_608 of 599_355 B, 36.97%, `-r27`).
    // 38% since NI-W2's two pull request card tools (deferred, never core)
    // are every tier's (measured 223_077 of 600_824 B, 37.13%).
    // Still 38% with NI-W5's `integration_outward_send` (+1, deferred, never
    // core) every tier's too.
    eprintln!("worker share: {} of {} bytes as sent", as_sent(&worker), as_sent(&all));
    assert!(as_sent(&worker) * 100 <= as_sent(&all) * 38, "the worker's list is {} of {} bytes", as_sent(&worker), as_sent(&all));
    let names = |list: &[ToolSpec]| list.iter().map(|tool| tool.name.clone()).collect::<HashSet<_>>();
    let (worker_names, hive_names, home_names) = (names(&worker), names(&hive), names(&home));
    // The Hive's own (`HIVE_ONLY_TOOLS`, refused outside a project) and the
    // board's (Home has no project, so no board: Hill-Climb 20C) apart, each
    // tier's list holds the one below it.
    let hive_only: HashSet<String> = HIVE_ONLY_TOOLS.iter().map(|name| name.to_string()).collect();
    let of_no_board = |name: &str| name.starts_with("board_") && !HOME_BOARD_TOOLS.contains(&name);
    assert!(worker_names.is_subset(&hive_names) && hive_names.difference(&hive_only).all(|name| home_names.contains(name) != of_no_board(name)) && home.len() < all.len());
    assert!(!home_names.iter().any(|name| of_no_board(name)), "Home is offered no board tool but who may use one");
    assert!(hive_only.is_subset(&hive_names) && hive_only.is_disjoint(&home_names));
    for wanted in ["item_claim", "item_close", "item_file", "item_stuck", "board_post", "board_reply", "board_task_claim", "board_watch", "board_unwatch", "board_watches", "board_schedule", "board_schedule_cancel", "board_schedules", "wiki_write", "wiki_asset_upload", "wiki_asset_list", "recall_ask", "thread_register", "thread_ask_peer", "ask_raise", "job_start", "page_create", "assistant_a2a_send", "entities_resolve"] {
        assert!(worker_names.contains(wanted), "a worker is offered {wanted}");
    }
    // Usage, what threads spent and its prices, read by a worker (and a
    // writer, a tier above), deferred: in no tier's core list. Changing
    // them stays the owner's.
    for read in ["usage_dashboard", "usage_settings", "usage_thread"] {
        assert!(WORKER_TOOLS.contains(&read) && worker_names.contains(read), "a worker is offered {read}");
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work] {
            assert!(allowed(read, &caller) && !listed(read, &caller), "`{read}` is deferred for {caller:?}");
        }
    }
    assert!(!WORKER_TOOLS.contains(&"usage_set_settings") && !worker_names.contains("usage_set_settings") && HIVE_EXCLUDED.contains(&"usage_set_settings"));
    // A worker manages its own helper threads and their wakes
    // (itm_01M9FBT71B51DMVZ7Q2BDF7PQ3; renames, links, queue moves and
    // wakes once `#5942` guards them, itm_01M9J10QD35VJF4EHBX9MZXRN1):
    // deferred, never in its core.
    for wanted in ["thread_create", "thread_send", "thread_steer", "thread_interrupt", "thread_archive", "thread_handoff", "thread_move", "thread_rename", "thread_link", "thread_queued_move", "thread_queued_cancel", "wake_set", "wake_cancel"] {
        assert!(worker_names.contains(wanted), "a worker is offered {wanted}");
    }
    assert!(worker_names.contains("discussion_create"), "a worker opens a discussion in another project (HM-10)");
    for never in ["project_set_description", "outcome_propose", "playbook_create", "rule_add", "role_create", "routine_propose", "item_rank", "item_move", "board_task_assign", "project_create", "node_pair", "source_rescan", "channel_send", "channel_sent", "wiki_move"] {
        assert!(!worker_names.contains(never), "a worker is offered {never}");
    }
    // A worker whose role writes outside: a channel's tools too, no more.
    let writer = held_to(all.clone(), &AssistantCaller::Worker { drafts_outward: true });
    eprintln!("worker that drafts outward: {} tools, {} bytes as sent", writer.len(), as_sent(&writer));
    let writer_names = names(&writer);
    assert_eq!(writer_names.difference(&worker_names).map(String::as_str).collect::<HashSet<_>>(), OUTWARD_TOOLS.iter().copied().collect::<HashSet<_>>());
    assert!(worker_names.is_subset(&writer_names) && writer_names.contains("thread_create") && writer_names.contains("discussion_create"));
}

/// CI ceilings on each tier's list. Tool counts are exact, so a tool
/// added to any tier fails here; bytes as sent (name, description, input)
/// have ~2% headroom over what was measured, so a schema or description
/// that grows past it fails too (`-- --nocapture` prints today's
/// numbers). Raise one only on purpose, with the new measurement beside
/// it. A thread's list is its tier's, held to its channels, and never
/// names the integrations it is offered: the list a thread is sent (the
/// socket's `tools` for a thread) is no larger than its tier's.
mod ceilings {
    // Measured 2026-12-08 on Boat (de81b3f7a + W8b), as sent: worker 78
    // tools / 117_853 B, writer 83 / 124_442, Hive 211 / 278_338, home
    // 331 / 378_243, owner (the catalog) 360 / 410_617.
    // Again 2026-12-09, once `entities_resolve` was every tier's (one tool
    // more each): worker 79 / 118_712, writer 84 / 125_301, Hive 212 /
    // 281_335, home 332 / 381_240, owner 361 / 413_614.
    // Again 2026-12-09, with an ask's review `blocks` (`ReviewBlock`, about
    // 560 B in `ask_raise`) and main's `command.rs` notes: worker 79 /
    // 119_681, writer 84 / 126_270, Hive 212 / 282_392, home 332 /
    // 382_297, owner 361 / 414_671. Only the worker's ceiling moved.
    // Again 2026-12-09, once `ask_update` was every tier's (one tool more
    // each) and a part could carry `when`: worker 80 / 121_218, writer 85
    // / 127_807, Hive 213 / 284_103, home 333 / 384_008, owner 362 /
    // 416_382. Only the tool counts moved.
    // Again 2026-12-09, with main's `sandboxes_list` notes and an answer's
    // `expect_rev`: worker 80 / 121_421, writer 85 / 128_010, Hive 213 /
    // 284_693, home 333 / 384_598, owner 362 / 416_972. Only the worker's
    // ceiling moved (above, to 123_000).
    // Again 2026-12-09, merged on main @ a9ff758e4 (with B89 approve schema,
    // B95 id aliases, Wave M1 recall and Redpill S1): worker 79 / 122_277,
    // writer 84 / 129_032, Hive 213 / 288_039, home 333 / 388_417, owner
    // 362 / 420_791. Writer (131_000) and Hive (291_000) ceilings moved.
    // Again 2026-12-09 on Boat (Batch 33: pill-router S1 +3 home/owner
    // tools, Spec Wiki S1 `wiki_move` +1 Hive/home/owner & `prefix` on wiki
    // reads): worker 79 / 122_623, writer 84 / 129_494, Hive 214 / 290_027,
    // home 337 / 391_760, owner 366 / 424_134.
    // MCP Surface Phase 1, on main as merged (562d96f37), as sent. Before
    // (that main, Boat 2026-12-09): worker 79 / 122_623, writer 84 /
    // 129_494, Hive 214 / 290_027, home 337 / 392_022, owner 366 /
    // 424_396; at run time `narrow()` then added each thread's offered
    // integrations to its list. After (first paragraphs within 400/160,
    // words as enums with their options' words glossed or kept, no empty
    // defaults or input descriptions, `ask_raise` without the changes other
    // commands raise, no integrations listed), Boat 2026-12-09: worker 79 /
    // 97_705, writer 84 / 102_006, Hive 214 / 248_800, home 337 /
    // 339_422, owner 366 / 369_538. Ceilings ~2% over, to the next 500 B.
    // Batch 39 adds `picture_upload` to HIVE_TOOLS (+1 Hive tool -> 215)
    // and Wave A (`3e575c323`) adds `sandbox_provider_reorder` (+1 home/owner
    // tool -> 338/367). Slice 1B (`consult_model`, +1) and Spec Wiki S2
    // (`wiki_asset_upload` + `wiki_asset_list`, +2) add +3 to every tier:
    // worker 82, writer 87, Hive 218, home 341, owner 370.
    // Routines S1 (2026-12-09, Boat, merged on main @ 467c6baed): the three
    // routine tools carry a routine's programs (about 2.9 KB each, said
    // flat; `assistant_routine_upsert` leaves the watcher out and stays
    // within its own): worker 79 / 98_029, writer 84 / 102_330, Hive 215 /
    // 258_445, home 338 / 349_143, owner 367 / 379_007. Hive, home and owner
    // ceilings ~2% over, to the next 500 B, as above.
    // Batch 41 merged on Boat 2026-12-10 (`consult_model` + Spec Wiki S2
    // `wiki_asset_upload`/`wiki_asset_list` + Routines S1): worker 82 /
    // 100_768 B, writer 87 / 105_069 B, Hive 218 / 261_184 B, home 341 /
    // 352_999 B, owner 370 / 382_863 B. Worker and writer ceilings ~2% over,
    // to the next 500 B.
    // First-party computer use adds `node_cua_configure`, `node_cua_restart`,
    // `node_cua_release_lease` and `thread_cua_stop` (+4 home/owner tools ->
    // 345/374; `thread_cua_stop` +1 Hive tool -> 219). Approved by Hive
    // (#4273); byte ceilings unchanged.
    // Batch 46b combined: MCP Surface Phase 3 (+1 all), Quick Go-To (+3 all),
    // CUA Slice 3 (+3 home/owner), Agent-Mediated Channel Asks S2 (+5 owner),
    // Auto-settle (`workspace_set_auto_settle`, +1 home/owner):
    // worker 86, writer 91, Hive 223, home 353, owner 387.
    // MCP Surface pre-Phase 4 (`feat/mcp-surface-slim-ask-raise`): `ask_raise`
    // says a part flat, 3_959 B as sent, full and tiered alike (was 8_889 /
    // 9_266; each kind whole in `reply_formats`' `ask_parts`). Byte ceilings
    // unchanged: the ~5 KB freed gives headroom for Batch 47 waves.
    // Workers manage their own helper threads and wakes (+18 worker and
    // writer tools), 2026-12-11
    // on main @ 1b66c0956 (slim `ask_raise` in): worker 104 / 125_000 B,
    // writer 109 / 129_301 B, Hive 223 / 262_990, home 353 / 357_875, owner
    // 387 / 391_875. Worker and writer ceilings ~2% over, to the next
    // 500 B; the others unchanged.
    // Fix round (#6799 P1-2: wake_set, wake_cancel, thread_rename,
    // thread_link, thread_queued_move and thread_queued_cancel are not a
    // worker's yet, -6 each), boat.dev 2026-12-11 on main @ 7ab714cbb:
    // worker 98 / 122_971 B, writer 103 / 127_730 B, Hive 223 / 263_680,
    // home 353 / 358_565, owner 387 / 392_565. Worker and writer ceilings
    // ~2% over, to the next 500 B; the others unchanged.
    // Assistant Cross-Project Context Slice 2 adds `outward_record` and
    // `outward_list` to every tier (+2 each: worker 88, writer 93, Hive 225,
    // home 355, owner 389), neither core, so the tiered quotas are as they
    // were. Measured 2026-12-11 on Home Sandbox, as sent: worker 88 /
    // 102_736 B, writer 93 / 107_037, Hive 225 / 264_937, home 355 /
    // 359_822, owner 389 / 393_822; tiered worker 15 / 19_410, writer 19 /
    // 23_142, Hive 26 / 44_504, home 29 / 49_274, owner 30 / 50_252, as
    // before. Byte ceilings unchanged.
    // B52 follow-up adds `ask_escalate` (an ask raised to Hive passed on to
    // the member's Needs you; deferred, not in `COMMAND_CORE`): +1 Hive/home/
    // owner tool -> 226/356/390. Byte ceilings unchanged.
    // `fleet_check` (2026-12-11, Redpill update polling): a look for a
    // release now, beside `fleet_status` (+1 Hive/home/owner tool -> 227 /
    // 357 / 391); byte ceilings unchanged.
    // Helper-thread tools (`#7818`): worker 100 / 125_086 B, writer 105 /
    // 129_845 B; worker and writer ceilings ~2% over to the next 500 B.
    // Hive Check-In v2 Slice 2 adds `project_check_in_state` to the Hive,
    // home and owner tiers and `project_set_check_in_ledger` to the Hive's
    // alone (`HIVE_ONLY_TOOLS`: the record refuses it outside a project):
    // Hive +2 -> 229, home +1 -> 358, owner +1 -> 392. Neither is core, so
    // the tiered quotas (`quotas::HIVE` 40 / 49 KiB among them) are as they
    // were. Byte ceilings unchanged.
    // Hive Check-In v2 Slice 3 adds `item_batch`, `item_set_scope` and
    // `project_set_check_in_policy`, the Hive's alone (`HIVE_ONLY_TOOLS`:
    // the record refuses them to every other thread): Hive +3 -> 232; home
    // and owner unchanged in count. `item_file` gains `lanes` and
    // `touches`. None is core, so the tiered quotas are as they were.
    // Measured on Boat over main @ `fcddf27d8` (helper-thread tools in),
    // as sent: worker 100 / 125_324, writer 105 / 130_083, Hive 232 /
    // 273_289 (its byte ceiling 272_500 -> 276_500), home 358 / 364_059,
    // owner 392 / 398_069.
    // Helper wake as each ends / indefinite wait adds `thread_wait_helpers`
    // to every tier (+1 each, itm_01M98045TV9FYK56RZMQFP1FAQ; the Hive has
    // it by its `thread_` tools): worker 101, writer 106, Hive 233, home
    // 359, owner 393. Not core, so the tiered quotas are as they were. Byte
    // ceilings unchanged (measured below them).
    // Search & Sidebar prefs adds `threads_search` (full-text search over
    // what was said in the threads a caller may see; deferred, not core)
    // to every tier: +1 each -> worker 102, writer 107, Hive 234, home 360,
    // owner 394.
    // Files Reveal Wave 3a adds `files_reveal` (a path shown in a machine's
    // file manager; the owner's and Home's alone, never a worker's, a
    // writer's or the Hive's): home +1 -> 361, owner +1 -> 395. Not core,
    // so the tiered quotas are as they were.
    // Measured 2026-12-12 on boat.dev over Batch 59 merged tree (`a4ad01083`),
    // as sent: worker 102 / 128_330 B, writer 107 / 133_089 B, Hive 234 /
    // 276_297 B, home 361 / 368_041 B, owner 395 / 402_051 B; tiered worker
    // 15 / 19_047, writer 19 / 22_770, Hive 26 / 44_584, home 29 / 49_805,
    // owner 30 / 50_783. Worker and writer ceilings ~2% over to the next
    // 500 B (`131_000`, `136_000`); Hive/home/owner ceilings unchanged.
    // Renames, links, queue moves and wakes are a worker's again once
    // `#5942` guards them (+6 worker and writer tools, all deferred, none
    // in `Core::Worker`; itm_01M9J10QD35VJF4EHBX9MZXRN1). Sendblue live
    // location (#10371) adds `channel_location` (a read) and
    // `channel_location_request` (not core, lazy: found with `tool_find`)
    // to the writer's (`OUTWARD_TOOLS`), the Hive's (`HIVE_TOOLS`), home's
    // and the owner's lists: +2 each -> writer 115, Hive 236, home 363,
    // owner 397; the worker's unchanged at 108.
    // Sidebar Pages S1 adds twelve tools to every tier (`sidebar_page_*`:
    // the guide, list, read, upsert, update_meta, archive, unarchive,
    // revert, diagnostics, store_get, store_set, dataset_put), none core,
    // so the tiered quotas are as they were; the app's own (its bridge,
    // a dataset's bytes, ready, errors, delete) are no thread's. Measured
    // on Home Sandbox over Batch 69 merged tree (`14b96d504` + S1), as
    // sent: worker 120 / 128_966 B, writer 127 / 135_830 B, Hive 248 /
    // 276_938 B, home 375 / 368_682 B, owner 409 / 402_944 B. Ceilings
    // ~2% over, to the next 500 B.
    // Wave A3 adds the four Layer-2 integration tools (`integration_catalog`,
    // `integration_exec`, `integration_suggest`, `integration_request_access`,
    // ~1_900 B) to every tier, none core (found with `tool_find`): +4 each ->
    // worker 124, writer 131, Hive 252, home 394, owner 428.
    // DL-3A (itm_01M9QCG8033DX0QPHPMN00T0F8) adds the hub's own deliverable
    // tools (`deliverable_inspect`, `deliverable_patch`,
    // `deliverable_propose`, `deliverable_diff`: 682, 1_711, 1_537 and
    // 737 B as sent) to every tier through `WORKER_TOOLS`, and the note
    // tools a wake names (`deliverables_notes`, `deliverable_note_update`,
    // about 2_215 B) to the worker, writer and Hive (home and owner had
    // them): worker +6 -> 130, writer +6 -> 137, Hive +6 -> 258, home +4 ->
    // 398, owner +4 -> 432. Sidebar Pages S2 adds `sidebar_page_action_preflight`
    // (+1 to every tier): worker 131, writer 138, Hive 259, home 399, owner 433.
    // None is core, so the tiered quotas are as they were. Byte ceilings ~2%
    // over the combined totals, to the next 500 B.
    // DL-3P adds a deliverable's lifecycle (`deliverable_register`,
    // `deliverable_pin`, `deliverables_list`, `deliverables_get`,
    // `deliverables_revisions`, `deliverables_pins`) to the worker, writer
    // and Hive through `WORKER_TOOLS` (home and owner had them): +6 each ->
    // worker 137, writer 144, Hive 265. None is core, so the tiered quotas
    // are as they were. Measured on boat.dev (rustc 1.100.1), as sent:
    // worker 137 / 144_112 B, writer 144 / 150_976 B, Hive 265 / 292_412 B,
    // home 399 / 389_814 B, owner 433 / 424_549 B; tiered worker 15 /
    // 19_438, writer 19 / 23_729, Hive 26 / 39_101, home 29 / 44_343, owner
    // 30 / 45_447. Worker, writer and Hive byte ceilings ~2% over, to the
    // next 500 B; home and owner unchanged.
    // `consult_cancel` (`consult.cancel`: a consult running cancelled by its
    // id or every one of a thread's; deferred, not in `COMMAND_CORE`) sits
    // beside `consult_model` in every tier through `WORKER_TOOLS`: +1 each
    // -> worker 138, writer 145, Hive 266, home 400, owner 434. Not core,
    // so the tiered quotas are as they were; about 750 B as sent, within
    // every byte ceiling's headroom.
    // `notify_user` (Mobile M3: ping the member's devices, deferred, not in
    // `COMMAND_CORE`) sits in `WORKER_TOOLS`: +1 each -> worker 139, writer
    // 146, Hive 267, home 401, owner 435. Measured on boat.dev as sent:
    // worker 145_490 B, writer 152_354 B, Hive 293_015 B, home 392_604 B,
    // owner 427_266 B — all within existing byte ceilings.
    // Branch handoffs (`git_handoff.rs`): `branch_publish`, `branch_fetch`
    // and `branch_list` sit in `WORKER_TOOLS` (+3 to every tier) and
    // `branch_push` is the Hive's alone (`HIVE_TOOLS`, `HIVE_ONLY_TOOLS`):
    // worker 142, writer 149, Hive 271, home 404, owner 438. None is core,
    // so the tiered quotas are as they were. Measured on boat.dev as sent:
    // worker 147_573 B, writer 154_437 B, Hive 295_979 B, home 394_954 B,
    // owner 429_616 B. Worker and writer byte ceilings ~2% over, to the
    // next 500 B; Hive, home and owner within theirs, unchanged.
    // DL-4 (`72460c73a6`, 4 cloud provider deliverable tools in `WORKER_TOOLS`)
    // + `branch_push` moving into `WORKER_TOOLS` (a worker's to `wip/<slug>`
    // alone, `git_handoff::PushPolicy`): worker 147, writer 154, Hive 275,
    // home 409, owner 443. None is core.
    // Measured on boat.dev as sent over `30c7f87d6a`:
    // worker 151_534 B, writer 158_398 B, Hive 300_536 B, home 400_352 B,
    // owner 435_630 B. Byte ceilings ~2% over measured, to the next 500 B.
    // Detachable Ops Phase 1 adds `op_wait` and `op_cancel` (about 1.2 KB
    // together as sent) to every tier through `WORKER_TOOLS`: +2 each ->
    // worker 149, writer 156, Hive 277, home 411, owner 445. None is core,
    // so the tiered quotas are as they were; within every byte ceiling's
    // headroom, and every tier's `tool_find` index well under
    // `FIND_INDEX_BYTES`.
    // Wave HM-5 adds `decision_record` and `decision_retract` to every tier
    // through `WORKER_TOOLS` (+2 each), neither core, so the tiered quotas
    // are as they were: worker 151, writer 158, Hive 279, home 413, owner
    // 447. Measured on boat.dev as sent over `33f18c847d`: worker 155_554 B,
    // writer 162_418 B, Hive 305_260 B, home 405_617 B, owner 441_338 B.
    // Worker and writer byte ceilings ~2% over measured, to the next 500 B;
    // Hive, home and owner within theirs, unchanged.
    // HM-10: `discussion_create` is a worker's (`WORKER_TOOLS`; deferred,
    // core Home only) and `project_set_description` the Hive's alone
    // (`HIVE_ONLY_TOOLS`; deferred): worker 152, writer 159, Hive 280, home
    // and owner unchanged; tiered lists unchanged. Measured on boat.dev over
    // `e1c264fa13`, as sent: worker 158_034 B, writer 164_898 B, Hive 306_215
    // B, home 406_100 B, owner 441_821 B: every byte ceiling unchanged.
    // `notice_withdraw` (Proactive Stale-Notice Withdrawal, itm_01M9ZFB7QKD607NFCF6ERRE4M9):
    // a Hive's tool (`HIVE_TOOLS`), Home's and the owner's as every
    // other, never a worker's nor a contact's, and never core: Hive 281,
    // home 419, owner 453 over HM-10 + Skills S4a; HIVE_BYTES -> 308_500.
    // In-thread Find (`thread_find`, Wave B1; a read every tier is offered,
    // not core, ~2 KB as sent): +1 each -> worker 153, writer 160, Hive 282,
    // home 420, owner 454; worker/writer/Hive byte ceilings +2_500 B to the
    // next 500 B (home/owner unchanged).
    // Channel session rotation adds `thread_rotate` (+1 Hive/home/owner, by
    // the `thread_` prefix; a project worker's allowlist is unchanged) and
    // `workspace_set_session_rotation` (+1 home/owner): Hive 283, home 422,
    // owner 456. Neither is core, so the tiered quotas are as they were.
    // First-Class Stripe Link UX adds `integration_routing_get` and
    // `integration_routing_set` to every tier through `WORKER_TOOLS` (+2
    // each; deferred, not core, ~1.4 KB together as sent): worker 155,
    // writer 162, Hive 285, home 446, owner 481. Measured on boat.dev as
    // sent over `22cdd7ffc7` (`job_01MA3R5P0BY0B2C989VTVK6X47`): worker
    // 160_088 B, writer 166_952 B, Hive 310_269 B, home 444_809 B, owner
    // 481_420 B — all within existing byte ceilings (`HIVE_BYTES` given
    // ~1.5% headroom at `315_000`).
    // Agent context clear (itm_01M9X07B3SYJ06AE4HW397FEVK) puts
    // `thread_rotate` in `WORKER_TOOLS` (+1 worker and writer; Hive, home
    // and owner had it): worker 156, writer 163. Not core: every core
    // prompt and tiered quota is as it was.
    // Wave AMN-2 adds `agent_node_attach`, `agent_node_list` and
    // `agent_node_detach` to every tier through `WORKER_TOOLS` (+3 each),
    // none core: worker 159, writer 166, Hive 288, home 449, owner 484.
    // Interactive Asks S1 (`itm_01M9XRQH6D7AYD7V1Y1R8WYVWX`, merged with
    // `origin/main` `0a4b3838`) adds `project_propose` (`project_` prefix)
    // and `settings_propose` (`HIVE_TOOLS`) to Hive, home and owner (+2
    // each; +0 worker/writer) and the `model` part to `ask_raise`/`ask_answer`:
    // worker 159, writer 166, Hive 290, home 451, owner 486.
    // Every byte ceiling ~2% over measured, to the next 500 B.
    // RF-1 adds `files_grep` to every tier through `WORKER_TOOLS` (+1 each,
    // deferred, not core; about 1.4 KB as sent): worker 160, writer 167,
    // Hive 291, home 473, owner 509. Byte ceilings as merged.
    // `deliverable_commit` (+1 to every tier through `WORKER_TOOLS`, none
    // core, ~1.56 KB as sent) + `deliverable_pin` hint -> worker 161,
    // writer 168, Hive 292, home 474, owner 510 (+2_000 B per tier).
    // P0-B adds `job_find_verified` to every tier through `WORKER_TOOLS`
    // (+1 each, never core) and `job_start`'s sandbox gains
    // `reuse_verified` and `force`: worker 162, writer 169, Hive 293, home
    // 475, owner 511 (over TP-3: home 495, owner 535). Measured on
    // boat.dev as sent over `e946f5fb5b` (`job_01MA6JBPF3D9XVJCMSGFZVP9GG`):
    // worker 171_692 B, writer 178_556 B, Hive 327_020 B, home 497_352 B,
    // owner 537_205 B (worker share 31.6%): every byte ceiling holds, none
    // raised.
    // Unify Playbooks onto Wiki `playbooks/` retires the five playbook
    // tools (`tools::RETIRED_TOOLS`) from every caller (-5): Hive 288,
    // home 490, owner 530.
    // Foundations F1-A (2026-12-19, itm_01MA5JM4FFME8ZC5T66ZFYAJMS) adds
    // `workflow_guide` (Pill's built-in workflow guides, read on demand) to
    // every tier through `WORKER_TOOLS` (+1 each; a hub tool, never core,
    // never a contact's, about 0.7 KB as sent): worker 163, writer 170, Hive
    // 289, home 491, owner 531. Byte ceilings unchanged: every tier measured
    // under its own on boat.dev (F1-A's rebase receipt on `waves/active`).
    // Foundations F2 adds `sidebar_page_contract_store_list` and
    // `sidebar_page_contract_store_upsert` to every tier through
    // `WORKER_TOOLS` (+2 each, deferred, never core: every core prompt,
    // tiered quota and `FIND_INDEX_BYTES` as they were): worker 165, writer
    // 172, Hive 291, home 493, owner 533.
    // Remote GitHub access (#34188, 9e65b6974) adds `stdin` (~140 B) to
    // `integration_exec` (deferred in `WORKER_TOOLS`): measured 174_587 B.
    // DL-2C follow-up (#31502) adds `path` on `deliverables_list` and `after`
    // cursor on `deliverables_notes` (+519 B): measured 175_106 B worker /
    // 181_970 B writer (ceilings 176_000 / 182_500).
    // AppDrop Slice 1 (#32221) then adds `integration_appdrop_publish`,
    // `_drops` and `_crashes` to every tier through `WORKER_TOOLS` (+3
    // each, none core): worker 168, writer 175, Hive 294, home 497, owner
    // 537. Measured on boat.dev as sent over F2 (`job_01MA8PR3SH8MRV6NWQXZ1DFAZV`):
    // worker 176_516 B, writer 183_380 B, Hive 324_099 B, home 495_846 B,
    // owner 535_699 B (plus ~659 B from #34188 & #31502). Worker and writer
    // byte ceilings raised to 180_500 / 187_500; Hive, home and owner
    // unchanged.
    // `branch_delete` (+1 to every tier through `WORKER_TOOLS`, beside
    // `branch_push`; not core, under 1 KB as sent) and `branch_push`'s
    // `force_with_lease`: worker 169, writer 176, Hive 295, home 498, owner
    // 538; byte ceilings as they were.
    // Expanded hub-mediated Git (#27605): `git_remote_refs`, `git_fetch` and
    // `git_tag` (+3 to every tier through `WORKER_TOOLS`, never core, each
    // within 1.5 KB as sent), `branch_delete`'s batch and `branch_push`'s
    // wider branches: worker 172, writer 179, Hive 298, home 501, owner 541;
    // with `branch_delete`, about +3_500 B to worker and writer as sent
    // (178_598 B and 185_462 B over 175_106 B and 181_970 B at DL-2C on
    // boat.dev), worker and writer ceilings +500 to the next 500 B over
    // AppDrop's; the Hive's unchanged.
    // CB-3A (itm_01MA82YTFZCDC0BF530SF1DB90) gives the Hive
    // `thread_member_messages` (off `HIVE_EXCLUDED`; a lazy read, never
    // core): Hive 299 (+1; worker, writer, home and owner unchanged). Byte
    // ceilings unchanged.
    // `item_resume` (`item_` prefix: Hive, home and owner, never a
    // worker's or a writer's; +1 each): Hive 300, home 502, owner 542.
    // Worker usage reads (ask_01MAA0Z0XNARZZETKACVMH992Y): `usage_dashboard`
    // and `usage_settings` (+2 to worker and writer through `WORKER_TOOLS`;
    // deferred, never core; the Hive, home and owner had them already):
    // worker 174, writer 181. Measured on boat.dev as sent over main
    // `d392062685` (`job_01MAA5EVNWRG0FEKXT9CCVNEX1`): worker 183_036 B,
    // writer 189_900 B (+~4.4 KB each), Hive 330_291 B, home 501_295 B,
    // owner 541_161 B (worker share 32.9%). Worker and writer byte ceilings
    // raised to the next 500 B (183_500 / 190_000); Hive, home and owner
    // unchanged.
    // Wave PB-4D: the eleven record commands a worker may already send
    // (`resource_take`, `resource_give_back`, `board_leases`,
    // `board_channel_pref`, `attachment_file`, `attachment_picture`,
    // `deliverable_commit_revision`, `_resolve_proposal`, `_note_add`,
    // `_note_discard`, `_archive`) join `WORKER_TOOLS` (+11 to worker and
    // writer, none core), and the Hive gains them with the `resource_`
    // prefix (`resource_add`, `_update`, `_remove`) and
    // `deliverable_answer_review` (+13): worker 185, writer 192, Hive 313;
    // home and owner had every one already (502, 542). `deliverable_register`,
    // `notice_post` and `ask_raise` carry a short hint each (`ask_raise`
    // still within its 4 KB). Measured on boat.dev as sent, rebased onto
    // `61cb92d` (CB-3A, `item_resume` and the worker usage reads in):
    // worker 192_516 B, writer 199_380 B, Hive 343_762 B, home 502_136 B,
    // owner 542_178 B. Worker, writer and Hive byte ceilings ~2% over
    // measured, to the next 500 B; home and owner unchanged.
    // `usage_thread` (a parity read, `usage_` prefix: +1 Hive, home and
    // owner; +0 worker/writer): Hive 314, home 503, owner 543. With it,
    // `usage_dashboard`'s thread and outcome filters and splits (longer
    // description, `group_by` and filter schema) reach the worker and the
    // writer too now that they read it.
    // RC-1 Step 4 puts `node_remote_commands_configure` in `WORKER_TOOLS`
    // (+1 worker, writer and Hive; home and owner had it since RC-1), deferred,
    // never core: worker 186, writer 193, Hive 315. Byte ceilings unchanged.
    // VC-1 vault (itm_01MA80A5RA3E4WFZ8FZYAAR0G2): `secret_intake_link`,
    // `secret_totp_code` and `secret_card_fill` join every tier through
    // `WORKER_TOOLS`, and `secrets_list` moves there from `HIVE_TOOLS`
    // (deferred, never core): worker +4, writer +4, Hive +3, home +3,
    // owner +3: worker 190, writer 197, Hive 318, home 508, owner 548.
    // Rebased onto main `6164b07d84` (VC-1 r13) with RC-1 and fleet
    // auto-update, measured on boat.dev as sent
    // (`job_01MABAKQ9GMBHQBKBB35R6RPX8`): worker 197_590 B, writer 204_454 B,
    // Hive 349_815 B, home 509_020 B, owner 549_062 B. Every byte ceiling
    // ~1% over measured, to the next 500 B.
    // Wave #38733: `usage_thread` is a worker's read too (deferred, never
    // core; +1 worker and writer): worker 191, writer 198. With the shared
    // schemas grown since VC-1, measured on boat.dev as sent: worker
    // 199_698 B (35.4% of all 563_788 B), writer 206_562 B, Hive 350_888 B,
    // home 508_683 B, owner 548_725 B. Worker and writer byte ceilings ~2%
    // over measured, to the next 500 B; the others unchanged, each within it.
    // #36396 (Deliverable V2 + threaded notes): `deliverables_notes` takes
    // `note` and `include_replies`, and `deliverable_note_update` says when to
    // resolve and when to reply alone (+~0.5 KB to every tier), within the
    // ceilings above (re-measured on the rebased head).
    // `item_decide_overlap` (itm_01MAC5SD6TDGZH4MNACA5M0MGP: an undecided
    // overlap settled `parallel`, `queue` or `yield`), the Hive's alone
    // (`HIVE_ONLY_TOOLS`), deferred, never core: Hive +1; worker, writer,
    // home and owner unchanged. Byte ceilings unchanged.
    // VS-1 (itm_01MACYYJ4JERQW738PTZHKDRHR): `secret_login_fill` joins
    // every tier through `WORKER_TOOLS` (deferred, never core; +1 each):
    // worker 192, writer 199, Hive 319. Measured on boat.dev as sent with
    // VS-1 Step 4's `secret_totp_code` `ask`
    // (`job_01MAD6K71ZME88KWYHCKTMMTM2`): worker 202_415 B, writer
    // 209_279 B, Hive 353_604 B, home 512_537 B, owner 552_579 B. The
    // Hive's byte ceiling ~1% over measured, to the next 500 B; the others
    // within theirs.
    // PC-2 pill.link cards: `card_create`, `card_update`, `card_revoke` and
    // `card_list` join every tier through `WORKER_TOOLS` (deferred, never
    // core), and `card_set_public_links` is the owner's and Home's: worker
    // 195, writer 202, Hive 322, home 514, owner 554. Rebased onto main
    // `e2c9883d`, measured on boat.dev as sent
    // (`job_01MACYW525Q4S18P1HZBKTZB8N`): worker 203_569 B, writer
    // 210_433 B, Hive 354_758 B, home 514_229 B, owner 554_271 B. Every
    // byte ceiling ~1% over measured, to the next 500 B.
    // PC-2 rebased onto main `f5aba129` with VS-1 (`-r8`): worker 196,
    // writer 203; byte ceilings ~1.5 KB over measured as sent (r8 job).
    // Save-to-folder (#41852, itm_01MABNDFH12PZDCDT0B652SK36):
    // `deliverable_save`, `attachment_save` and `files_save_from_node`
    // join every tier through `WORKER_TOOLS` (+3 each, ~2_115 B).
    // Foundations F4-A (#40235) adds `workflow_match` to every tier through
    // `WORKER_TOOLS` (+1 each, <1 KB) and `workflow_guide`'s optional
    // `section` (~120 B): worker 200, writer 207, Hive 330, home 521,
    // owner 564. Ceilings +1_500 B over save-to-folder's measured values.
    // `project_check_in_state` joins the worker and writer through
    // `WORKER_TOOLS` (deferred, never core; the Hive, home and owner had
    // it): worker 201, writer 208.
    // `files_download_link` (pill.link download links,
    // itm_01MAFBS5CRC3TAT8EXXZZ6SC8Y) joins every tier through
    // `WORKER_TOOLS` (deferred, never core; +1 each): worker 202, writer
    // 209, Hive 331, home 524, owner 567 (with `inbox_history` and
    // `harness_set_sources` on main).
    // Seamless writes (itm_01MAACFWKFTPW8V4DV1FPQD6JT): the five hub-owned
    // `files_*_on_node` writes (`file_write::AGENT_WRITE_TOOLS`, each under
    // 1.1 KB as sent, deferred, never core) join every tier through
    // `WORKER_TOOLS`: worker 207, writer 214, Hive 336, home 529, owner 572.
    // NI-W7 (2026-12-19, itm_01MA7PE24M1J2W6G53YDEVE4NP) adds the five
    // metered render tools (`integrations::media_render`) and
    // `deliverable_promote` to every tier through `WORKER_TOOLS` (+6 each;
    // hub tools and a command, never core): worker 213, writer 220, Hive
    // 342, home 536, owner 579. Every byte ceiling ~2% over what is measured
    // as sent on boat.dev (`-r27`), to the next 500 B.
    // Built-in Integration Routing removed (ask_01MAEVZ66A72XBWT3GDZJCTFD4):
    // `integration_routing_get` and `integration_routing_set` leave every
    // tier through `WORKER_TOOLS` (-2 each): worker 211, writer 218, Hive
    // 340, home 534, owner 577. Byte ceilings unchanged (each list only shrinks).
    // Track 1A adds `thread_rewind_preview` to every tier through
    // `WORKER_TOOLS` and `thread_rewind` to the Hive, home and owner
    // (deferred, never core): worker 212, writer 219, Hive 342, home 541,
    // owner 584. No byte ceiling is raised for them.
    // A wiki picture seen and saved (itm_01MAMHCKM533JTZDH0MY091267):
    // `wiki_asset_read` joins the worker, writer and Hive through
    // `WORKER_TOOLS` (off `HIVE_EXCLUDED`; home and owner had it), and
    // `wiki_asset_save` every tier (both deferred, never core): +2 worker
    // (214), writer (221) and Hive, +1 home and owner. Measured as sent,
    // over main `5061e0b8`: worker 223_284 B, writer 230_133, Hive 380_540,
    // home 548_975, owner 593_116 (they add about 2.1 KB to a worker, a
    // writer and the Hive, 1.4 KB to home and owner). No byte ceiling is
    // raised.
    // NI-W2's pull request cards (`integration_pr_snapshot`,
    // `integration_pr_refresh`) join every tier through `WORKER_TOOLS` (+2
    // each, deferred, never core): worker 216, writer 223, Hive 347.
    // Folder access policy: `thread_allow_paths` joins the worker and the
    // writer through `WORKER_TOOLS` (deferred, never core; the Hive, home
    // and owner had it): worker 217, writer 224; byte ceilings unchanged.
    // The composer's `snippet_save` and `snippet_remove` (C12, +2 to every
    // tier through `WORKER_TOOLS`, deferred, never core): worker 219, writer
    // 226, Hive 349, home 551, owner 594. Offered only where
    // `synced_snippets` is; counted here as the most there is.
    // AVW-1's `secret_store` (+1 to every tier through `WORKER_TOOLS`,
    // deferred, never core; only on a hub that offers `agent_vault_writes`,
    // counted here as the most there is): worker 220, writer 227, Hive 350,
    // home 552, owner 595.
    // + NI-W5's `integration_outward_send` (+1 to every tier through
    // `WORKER_TOOLS`, under 1 KB as sent): worker 221, writer 228, Hive 351,
    // home 553, owner 596. Worker/owner byte ceilings rise to the next 500 B
    // step for the combined AVW-1 + NI-W5 surface.
    // A thread's live subscriptions (`integrations::subscriptions`, +3 to
    // every tier through `WORKER_TOOLS`; deferred, never core; only on a hub
    // that offers `integration_subscriptions`, counted here as the most there
    // is): worker 224, writer 231, Hive 354, home 556, owner 599. They add
    // 1_774 B as sent to each (`job_01MAQJX14597XAMXG4Q0X01ZN4`), so each byte
    // ceiling rises by 2_000 B: worker 229_000 -> 231_000, writer 235_500 ->
    // 237_500, Hive 386_000 -> 388_000, home 560_000 -> 562_000, owner
    // 604_500 -> 606_500.
    // Dismissal-note attachments (`AskWithdraw`'s `note_files` and `note_refs`,
    // #65003): adds ~1_500 B across all 5 tiers.
    // A View's status badge and its own icon (`sidebar_page_badge_set`, +1 to
    // every tier through `WORKER_TOOLS`, deferred, never core; `custom_icon`
    // on `sidebar_page_upsert` and `sidebar_page_update_meta`; only on a hub
    // that offers `sidebar_view_badges`, counted here as the most there is):
    // worker 225, writer 232, Hive 355, home 557, owner 600. Measured worker
    // 232_776 B, writer 239_625 B, Hive 393_938 B, home 568_927 B, owner
    // 613_632 B (`job_01MASH3S7Q5ZDD3ZN48T0V1HDV`), each ceiling to the next
    // 500 B: 232_500 -> 233_000, 239_000 -> 240_000, 392_000 -> 394_000,
    // 567_000 -> 569_000, 612_000 -> 614_000.
    // `thread_queued_list` and `thread_queued_clear` (+2 to every tier through
    // `WORKER_TOOLS` and the Hive's `thread_` prefix; deferred, never core):
    // worker 227, writer 234, Hive 357, home 523, owner 604. Measured as sent
    // over main `de65e69f` (`job_01MAVTQF7SJ2DV9A5A0KJ4AVV0`): worker
    // 231_246 B, writer 238_095 B, Hive 391_407 B, home 541_478 B, owner
    // 617_136 B, each ceiling to the next 500 B. All but the owner's come
    // down, main having cut its lists since they were last set (no `project`
    // on a project thread's board and wiki tools, no board tools for Home):
    // 233_000 -> 231_500, 240_000 -> 238_500, 394_000 -> 391_500,
    // 570_500 -> 541_500, 615_500 -> 617_500.
    // Vault passwords anywhere (itm_01MAVSJZGXHZCVEH648B08ZH0W):
    // `secret_login_fill`'s computer use target and `job_start`'s
    // `secret_ask`, in every tier (no new tool). Measured as sent over main
    // `88358663` (`job_01MAWFFA8TWA6QWGZPHY6FAVKM`): worker 232_088 B, writer
    // 238_937 B, Hive 392_243 B, home 542_314 B, owner 618_027 B (each 6 B
    // less since, by `job_start`), each ceiling to the next 500 B:
    // 231_500 -> 232_500, 238_500 -> 239_000, 392_000 -> 392_500,
    // 542_000 -> 542_500, 617_500 -> 618_500.
    // TP-4's `deliverable_note_send_batch` (+1 to worker, writer and the Hive,
    // deferred, never core): worker 228, writer 235. Measured over main `1fcb3d2c`
    // (`job_01MAWWZ9H6QMGFK42KCCAC67GC`): worker 233_055 B, writer 239_904 B,
    // each ceiling to the next 500 B (232_500 -> 233_500, 239_000 -> 240_000).
    // Cards v2 V2 (itm_01MARBXCY83PS7WVX8DXQG2KB5): `card_create`'s `blocks`
    // and their guidance, in every tier (no new tool; deferred, never core).
    // Measured as sent over main `bbde7cc41`
    // (`job_01MAXNN1B52H56QJJ6EA4WTRC6`): worker 234_530 B, writer
    // 241_379 B, Hive 552_935 B, home 545_798 B, owner 621_268 B, each
    // ceiling to the next 500 B: 233_500 -> 235_000, 240_000 -> 241_500,
    // 551_500 -> 553_000, 544_500 -> 546_000, 620_000 -> 621_500.
    // `sidebar_page_allow_paths` (security audit C-1): +1 to every tier
    // through `WORKER_TOOLS`, deferred, never core: worker 229, writer 236,
    // Hive 532, home 529, owner 610. Measured as sent over main `3572941f`
    // (`job_01MAY9E7VDP8Y0QHN5ZC8QWNW1`): worker 231_716 B, writer 238_565 B,
    // Hive 550_238 B, home 543_101 B, owner 618_569 B, each within its ceiling.
    // `files_send_to_node` (itm_01MB3CDF9ET4J81MNCSFQ5TBX0): +1 to every tier
    // through `WORKER_TOOLS`, deferred, never core: worker 230, writer 237,
    // Hive 533, home 530, owner 611. Measured as sent over main `dddcb68f`
    // (`job_01MB3HEYJYQX5J9R4RTVARTB3B`; +1_276 B each, 52 of them where
    // `files_write_on_node` names it): worker 233_923 B, writer 240_772 B,
    // each within its ceiling; Hive 553_867 B, home 546_734 B, owner
    // 622_200 B, each ceiling to the next 500 B: 553_000 -> 554_000,
    // 546_000 -> 547_000, 621_500 -> 622_500.
    // A cloud sandbox's screen (itm_01MB1PMPM2N3SK7TYPTJGNZHVW; +3 to every
    // tier, deferred, never core): worker 233, writer 240. Its ceilings are
    // those it was reviewed with, its words cut to fit beside
    // `files_send_to_node`: 235_000 -> 236_500, 241_500 -> 243_000,
    // 554_000 -> 556_500, 547_000 -> 549_000, 622_500 -> 624_500.
    // `wiki_clear_review` and `repo` on `wiki_check_watch_paths`
    // (itm_01MB4AD0D5S2DNQMTS67RQ08F6): +1 to every tier through
    // `WORKER_TOOLS`, deferred, never core: worker 234, writer 241, Hive 537,
    // home 534, owner 615. Measured as sent over main `1a3dddab`
    // (`job_01MB4WYQW9XAK89H48TYCZZ2SP`): worker 237_259 B, writer 244_108 B,
    // Hive 556_467 B, home 549_396 B, owner 624_662 B, each ceiling to the
    // next 500 B: 236_500 -> 237_500, 243_000 -> 244_500, Hive unchanged at
    // 556_500, 549_000 -> 549_500, 624_500 -> 625_000.
    // `sidebar_page_customize` (itm_01MB4770DT7CQMF2N5W08RC0Z4): +1 to every
    // tier through `WORKER_TOOLS`, deferred, never core, 858 B; only on a hub
    // that offers `view_customize`, counted here as the most there is: worker
    // 235, writer 242, Hive 538, home 535, owner 616. Each ceiling to the next
    // 500 B: 237_500 -> 238_500, 244_500 -> 245_000, 556_500 -> 557_500,
    // 549_500 -> 550_500, 625_000 -> 626_000.
    // `item_update` (itm_01MAAGYZRMQS1K29B7ZMNS3JQ7): +1 to every tier
    // through `WORKER_TOOLS`, deferred, never core: worker 236, writer 243,
    // Hive 539, home 536, owner 617. +762 B as sent to each
    // (`job_01MB4FDR7M6YSZ9S047343VYCD`, with and without it).
    // Measured over main `c4f83620` (`job_01MB5BPJ63GCX4QX2Z8D1XH2MH`):
    // worker 238_845 B, writer 245_694 B, Hive 558_053 B, home 550_982 B,
    // owner 626_248 B, each ceiling to the next 500 B: 238_500 -> 239_000,
    // 245_000 -> 246_000, 557_500 -> 558_500, 550_500 -> 551_500 (551_000
    // left 18 B), 626_000 -> 626_500.
    // `takes_update` on `sidebar_page_upsert`
    // (itm_01MB477DEGPKADJPQWAM5HY95K): 98 B, only on a hub that offers
    // `stock_view_edits`, counted here as the most there is. Added to
    // `item_update`'s sizes above, every tier stays within its ceiling, so
    // none moves.
    // `sidebar_page_patch`, `outline` and `section` on `sidebar_page_read`, and
    // `part` on `sidebar_page_guide` (itm_01MB477HT3NZVE5891VPDYFAAJ): +1 to
    // every tier through `WORKER_TOOLS`, deferred, never core: worker 237,
    // writer 244. Measured beside `node_diagnostics`
    // (job_01MB6F5Q4AJ5EG8Z3RTAAH704C): 240,431 / 247,280 B, each ceiling the
    // next 500 B; the Hive's, home's and owner's are in the Hive's note.
    // `tts_status` (Hub-Served TTS-2) is every Hive's, a project's too
    // (which `dictation_status` is not), home's and the owner's: no worker
    // or writer has it, so neither moves.
    // `decision_record` says Pill itself tells the threads it finds a decision
    // bears on, so none messages those (itm_01MARBYV4BCM2XE05W31M5MYF4):
    // 119 B, deferred, never core. Measured over main `2063c98120`: worker
    // 240_580 B, writer 247_429 B, Hive 564_426 B, home 557_355 B, owner
    // 632_618 B. Only the worker's is over, so to the next 500 B:
    // 240_500 -> 241_000.
    // `message` and `text_offset` on `thread_queued_list`, to read the rest
    // of a queued message too long for a page
    // (itm_01MB10ZKVD5TWVT05NN0EQW0TQ): 331 B, deferred, never core. Measured
    // over main `2b4e9d874a` (`job_01MB9D1S72X732H3XDGR015VVZ`): worker
    // 240_911 B, within its ceiling, writer 247_760 B, Hive 564_781 B, home
    // 557_764 B, owner 633_027 B, each of those four to the next 500 B:
    // 247_500 -> 248_000, 564_500 -> 565_000, 557_500 -> 558_000,
    // 633_000 -> 633_500.
    pub const WORKER_BYTES: usize = 241_000;
    pub const WRITER_TOOLS: usize = 244;
    pub const WRITER_BYTES: usize = 248_000;
    // `thread_set_auto_settle` (+1 through the Hive's `thread_` prefix; never
    // a worker's or a writer's; deferred, never core, under 1 KB as sent).
    // WB-3F `wiki_split` (`wiki_` prefix, never a worker's, never core):
    // +1 Hive, home and owner: Hive 320. Measured on boat.dev as sent over
    // main `ceaa816` (`job_01MADB34B7T9VKA3RBRMHE0S63`): worker 200_070 B,
    // writer 206_934 B, Hive 353_879 B, home 512_801 B, owner 552_843 B.
    // The Hive's ceiling rises to the next 500 B (353_500 -> 354_000); the
    // rest are unchanged, each within it.
    // Again over main `d1cc2ff` with #36396's notes (+~0.5 KB to every tier),
    // as sent (`job_01MADFA3EMWKY97FK5N20XS5JX`): worker 200_333 B, writer
    // 207_197 B, Hive 354_142 B, home 515_137 B, owner 555_179 B. Hive, home
    // and owner rise to the next 500 B (354_500, 515_500, 555_500); worker
    // and writer are within theirs.
    // With `item_decide_overlap` (Hive-only, above): Hive 321, measured
    // over main `0a5aace` as sent (`job_01MADM96NWWY1215MB9NMA83FA`): Hive
    // 355_625 B; its ceiling rises to the next 500 B (354_500 -> 356_000).
    // With VS-1's `secret_login_fill` (+1, every tier through
    // `WORKER_TOOLS`): Hive 322. Its byte ceiling ~1% over main's 355_625 B
    // with VS-1's share (about 2 KB, `job_01MADM93M3CM5RPFZSRBPGXT1J`), to
    // the next 500 B.
    // +1 Hive, home and owner. Measured on boat.dev as sent over main
    // `ceaa816` (`job_01MADB34B7T9VKA3RBRMHE0S63`, before PC-2): worker
    // 200_070 B, writer 206_934 B, Hive 353_879 B, home 512_801 B, owner
    // 552_843 B; again over main `d1cc2ff` with #36396's notes (+~0.5 KB to
    // every tier, `job_01MADFA3EMWKY97FK5N20XS5JX`): worker 200_333 B,
    // writer 207_197 B, Hive 354_142 B, home 515_137 B, owner 555_179 B.
    // PC-2 rebased onto main `0a5aace9` with both (`-r6`): Hive 324, home
    // 516, owner 556; measured on boat.dev as sent
    // (`job_01MADM703Q6XD4605SJJTZHTBZ`): worker 204_152 B, writer
    // 211_016 B, Hive 357_961 B, home 519_494 B, owner 559_536 B. Worker and
    // writer are within theirs; Hive, home and owner ~1 KB over measured, to
    // the next 500 B (359_000, 520_500, 560_500).
    // `-r7` over main `d0a6ee9` with `item_decide_overlap`: Hive 325,
    // measured 359_176 B (`job_01MAE7VPQGJ1VHMCVPG9Z3C4G0`).
    // `-r8` over main `f5aba129` with VS-1's `secret_login_fill`: Hive 326;
    // its ceiling ~1.5 KB over measured as sent (r8 job).
    // With save-to-folder's three (+3), F4-A `workflow_match` (+1),
    // `files_download_link` (+1), seamless writes (+5, see the
    // worker's note), NI-W7's six (+6), and built-in Integration Routing
    // removed (-2): Hive 340 (byte ceiling from NI-W7).
    // With Track 1A's two (see the worker's note): Hive 342.
    // `thread_set_prompt_cache_ttl` (+1 through the Hive's `thread_`
    // prefix; deferred, never core): Hive 343, within main's byte ceiling.
    // With a wiki picture seen and saved (+2, see the worker's note): Hive 345.
    // With NI-W2's two (see the worker's note): Hive 347.
    // With the composer's snippets (+2) over main `50ea907e37` (#51636 Wave B):
    // Hive 349, measured 383_505 B (`job_01MAQ0JWM3C8QHTGP4WFYVBYJ3`); ceiling
    // rises to the next 500 B (383_500 -> 384_000).
    // AVW-1's `secret_store` (+1) + NI-W5's `integration_outward_send` (+1): Hive 351.
    // Live subscriptions (+3, see the worker's note): Hive 354.
    // Dismissal-note attachments (`AskWithdraw`'s `note_files` and `note_refs`, #65003): +1_500 B.
    // `when`'s `integration_trigger` in the three routine tools (#76430):
    // measured 391_859 B (`job_01MAS7M0QDX4DTX7X0Y07WHBWB`); ceiling rises to
    // the next 500 B (389_500 -> 392_000). No worker or writer has them.
    // A View's status badge (+1, see the worker's note): Hive 355.
    // A queue's two tools (+2, see the worker's note): Hive 357.
    // Everything Home has but the walls (`HIVE_EXCLUDED`), lazily (TP-4,
    // `hive_full_lazy`): Hive 529, measured 551_086 B over main `1fcb3d2c`
    // (`job_01MAWWZ9H6QMGFK42KCCAC67GC`), to the next 500 B.
    // `sidebar_page_action_run`, `integration_plugin_check`,
    // `dictation_vocab`, `dictation_status` and `memory_import_sessions` are
    // walls too. Its core list, all it is sent unasked, is not a byte longer
    // (`a_hives_core_is_no_larger_for_what_it_finds`).
    // 551_500 -> 553_000 for cards' `blocks` (see the worker's note).
    // models.dev searched (`models_search`, +1, see home's note): Hive 530.
    // `device_set_node` (+1 to the Hive, home and owner, a member's setting
    // beside `device_rename`, deferred, never core; no worker or writer has
    // it): Hive 531, inside the same bytes.
    // `sidebar_page_allow_paths` (+1, see the worker's note): Hive 532.
    // `files_send_to_node` (+1, see the worker's note): Hive 533.
    // In-app and push apart in `member_set_notification_prefs` (no new tool,
    // itm_01MAESRC2W0KKSCG05QFDC3GS5): that tool is 3_871 B as sent, and the
    // Hive's, home's and owner's lists stay within their ceilings.
    // A cloud sandbox's screen (+3, see the worker's note): Hive 536.
    // `wiki_clear_review` (+1, see the worker's note): Hive 537.
    // `sidebar_page_customize` (+1, see the worker's note): Hive 538.
    // `item_update` (+1, see the worker's note): Hive 539.
    // `node_diagnostics` (DUR-3d: +1 to the Hive, home and owner, a parity
    // read, deferred, never core; no worker or writer has it): Hive 540, home
    // 537, owner 618. Measured over main `2226ab44`
    // (`job_01MB5TY5HPRSEPE0QDF0M6V5V4`), before `item_update`'s 762 B: Hive
    // 557_840 B, home 550_769 B, owner 626_035 B. With those, each ceiling to
    // the next 500 B: 558_500 -> 559_000, 551_500 -> 552_000, 626_500 ->
    // 627_000.
    // `sidebar_page_patch` (+1, see the worker's note): Hive 541, home 538,
    // owner 619. Measured beside `node_diagnostics` (the same job): 560_182 /
    // 553_111 / 628_377 B, each ceiling to the next 500 B:
    // 559_000 -> 560_500, 552_000 -> 553_500, 627_000 -> 628_500.
    // Hub-Served TTS-1 (+3, see home's note): Hive 544.
    // Hub-Served TTS-2 (`tts_status`, +1, see home's note): Hive 545.
    // `node_telemetry` (+1, see home's note): Hive 546.
    pub const HIVE_TOOLS: usize = 546;
    // `thread_queued_list`'s `message` and `text_offset`: see the worker's note.
    pub const HIVE_BYTES: usize = 565_500;
    // Deliverable Layer DL-1C (+15 to home and owner), Wave A3 (+4 to every
    // tier), DL-3A (+4 to home and owner), Sidebar Pages S2 (+1 to every
    // tier), `consult_cancel` (+1), `notify_user` (+1), DL-4 (+4), branch
    // handoffs (+4), Detachable Ops Phase 1 (+2) and Wave HM-5's two
    // decision tools (+2): home 413, owner 447. Skills & MCP S4: the hub's
    // five skill setting tools (`tools::SKILLS_TOOLS`, deferred, none core)
    // are the owner's and Home's (+5): home 418, owner 452. The MCP
    // servers' are no thread's (Integrations manages them, `unify_clean`).
    // Before them under ceilings of 408_500 B and 444_500 B; each skill tool
    // is within 2 KB, so at most 10_240 B more: 419_000 B and 455_000 B.
    // `notice_withdraw` (+1): home 419, owner 453; Wave B1 `thread_find`
    // (+1): home 420, owner 454, within those ceilings. Channel session
    // rotation (+2 home and owner): home 422, owner 456.
    // MCP tool parity Wave 1: an integration's connection, profiles, access
    // and Allow once grants and the owner's setup steps (14 settings), a
    // profile's kept secrets read and the hub's seven setup tools, none
    // core and none a project's: home +22, owner +23 (the access request's
    // answer, `OWNER_ONLY_TOOLS`): home 444, owner 479. The Hive's list is
    // untouched (`HIVE_EXCLUDED`). First-Class Stripe Link UX (+2 to every
    // tier via `WORKER_TOOLS`): home 446, owner 481.
    // Wave AMN-2 (+3): home 449, owner 484.
    // TP-2: a harness's sign-in and updates on the member's machines and
    // his sign-ins for Views (`harness_sign_in`, `harness_updates`,
    // `sidebar_page_auth`: `sign_in_tools.rs`) are the owner's and Home's
    // (+3 each), deferred, none core, so the tiered quotas are as they
    // were. Each is under 1 KB as sent: at most 3_000 B more.
    // TP-2 too: the 17 reads once the member's or his app's alone are lazy
    // read tools, none core (Home +16, all but the held file the owner's
    // assistant reads; the owner +17; the Hive none until TP-4): home 468,
    // owner 504.
    // TP-2 rebased onto `5558acee23` (r7), measured on boat.dev as sent
    // before `record_rows`' `project` and `id` lost their doc comments
    // (about 120 B each list): home 468 / 465_461 B, owner 504 / 502_710 B.
    // Interactive Asks S1 (+2): home 470, owner 506.
    // Per-harness model toggles add `harness_set_model` and
    // `harness_set_models` (Settings → Harnesses, beside `harness_set_auth`;
    // not core, and not the Hive's): home and owner +2 -> 472 / 508. Byte
    // ceilings unchanged (they add about 1.5 KB as sent to each tier).
    // RF-1 (`files_grep`, +1): home 473, owner 509.
    // `deliverable_commit` (+1): home 474, owner 510 (+2_000 B).
    // TP-3 (`architecture/mcp-tool-parity` Wave 3): the member commands
    // that were his alone are tools now, every one deferred, none core
    // (found with `tool_find`): the key setups (`api_provider_add`,
    // `_update`, `pill_router_connect`, `_update`), `channel_check`,
    // `channel_pair_*`, `sandbox_wake`, `sidebar_page_delete`, the
    // member's marks, order, screens and notifications, `rule_mark` (+20
    // home and owner), and the owner's assistant's three admin tools with
    // `device_pairing_requests` (+4 owner alone). None is the Hive's
    // (`HIVE_EXCLUDED`: Wave 4 decides its lazy tools), so the Hive's
    // ceilings are as they were. Over `deliverable_commit`: home 494, owner 534. Byte
    // ceilings ~1.5% over measured as sent on boat.dev, to the next 500 B
    // (TP-3 r7, rebased onto `2b03c9588a`).
    // P0-B's `job_find_verified` (+1): home 495, owner 535.
    // Unify Playbooks onto Wiki `playbooks/` (`tools::RETIRED_TOOLS`, -5): home 490, owner 530.
    // Foundations F1-A (`workflow_guide`, +1): home 491, owner 531.
    // The In-app chat's feed (`channel_in_app_feed`, a parity read, lazy and
    // never core, +1): home 492, owner 532; byte ceilings unchanged (it
    // adds well under 1 KB as sent).
    // Foundations F2 (+2): home 494, owner 534.
    // AppDrop Slice 1 (+3): home 497, owner 537.
    // `branch_delete` (+1): home 498, owner 538; byte ceilings unchanged.
    // `git_remote_refs`, `git_fetch`, `git_tag` (+3, #27605): home 501,
    // owner 541; byte ceilings unchanged.
    // `item_resume` (+1): home 502, owner 542.
    // `usage_thread` (+1): home 503, owner 543. Measured on boat.dev as
    // sent over main `a408a3b6` with PB-4D (`job_01MAAC47KCJ1EHFBJCS4JHGSYG`):
    // worker 192_697 B, writer 199_561 B, Hive 345_133 B, home 503_507 B,
    // owner 543_549 B. Home and owner byte ceilings raised to the next
    // 500 B (504_000 / 544_000); worker, writer and Hive unchanged.
    // RC-1's `node_remote_commands_configure` (+1 home and owner; every
    // tier's since RC-1 Step 4 through `WORKER_TOOLS`): home 504, owner 544.
    // RC-1's tool adds 680-854 B as sent to every tier, so over main's
    // home 503_507 B and owner 543_549 B it crosses 504_000 / 544_000:
    // both raised to the next 500 B, as main's own home and owner raises
    // (rebase onto `099aa53270`); worker, writer and Hive within theirs.
    // Short-dictation skip (#37672) adds `skip_short` & `short_max_words`
    // to `dictation_set_cleanup` (home 504_726 B, owner 544_768 B as sent),
    // and `workspace_set_auto_update` (+1 home and owner, #36971 fleet
    // auto-update) adds ~611 B as sent (~505_337 B / ~545_379 B):
    // both raised to the next 500 B (505_500 / 545_500).
    // VC-1 vault (`secret_*`, +3): home 508, owner 548.
    // Wave N10's `threads_settle_idle` (+1, a member's setting, deferred):
    // home 509, owner 549.
    // `thread_set_auto_settle` (+1, a thread's `Don't auto settle`; under
    // 1 KB as sent): home 510, owner 550, within their byte ceilings.
    // WB-3F `wiki_split` (+1): home 511, owner 551.
    // VS-1's `secret_login_fill` (+1, deferred): home 512, owner 552. Byte
    // ceilings as VS-1 measured them over main `67ce86da7c`
    // (`job_01MADGWW90DKSZ2PJQG278QFVN`: home 515_778 B, owner 555_820 B),
    // ~1% over measured, to the next 500 B.
    // Assistant Hive Mind S1's `assistant_note_write`, `_resolve` and
    // `_list` (+3, the owner's assistant's alone, as every `assistant_*`
    // tool): owner 555. S1 adds 3_976 B to the owner's list alone (three
    // tools and the two `Capabilities` fields in the owner's contact tools),
    // measured on boat.dev over main `67ce86da7c` (main alone 553_430 B,
    // `job_01MADJQ18H6N4FKG6VX1QHBSPB`; with S1 557_406 B,
    // `job_01MADGVC97YVESCMQ3E82YDE6Q`). Owner byte ceiling raised by that
    // alone over main's: 561_500 + 3_976, to the next 500 B (565_500); home
    // unchanged (S1 adds it nothing).
    // PC-2 pill.link cards (+5; see the note above the worker's ceilings)
    // with S1 (`-r9`): home 517, owner 560; byte ceilings ~1.5 KB over
    // measured as sent (r9 job).
    // Save-to-folder (#41852, +3) + Foundations F4-A (#40235, `workflow_match` +1):
    // home 521, owner 564 (+1_500 B over save-to-folder's ceilings).
    // Inbox History's `inbox_history` (+1, a parity read, lazy and never
    // core; neither a worker's nor the Hive's): home 522, owner 565
    // (+2_000 B over the ceilings above for `inbox_history`'s schema).
    // `harness_set_sources` (+1 home and owner, multi-source OpenCode and
    // Pi) and a `source` on thread and role choices (~950 B as sent):
    // home 523, owner 566; byte ceilings raised by 1_500 B each over
    // Inbox History's.
    // + `files_download_link` (+1 through `WORKER_TOOLS`): home 524, owner 567.
    // Assistant picture Wave 1's `workspace_set_assistant_picture` (+1, a
    // member's setting beside `workspace_name_assistant`, deferred, ~700 B
    // as sent): home 525, owner 568; byte ceilings each raised 1_000 B over
    // main's to keep their headroom.
    // Seamless writes (+5, see the worker's note): home 530, owner 573.
    // NI-W7 (`media_render_*`, `deliverable_promote`, +6): home 536, owner
    // 579; byte ceilings with the worker's note above.
    // Telegram sign-in's `integration_owner_step_input` (+1, one of
    // `SETUP_TOOLS`, deferred, never core; neither a worker's nor the
    // Hive's): home 537, owner 580; byte ceilings unchanged.
    // GC-2 node disk retention (`node_retention_configure`,
    // `node_storage_refresh`, `node_gc_run`, +3 home/owner, member
    // settings, ~2.5 KB as sent): home 540, owner 583; byte ceilings
    // +3_000 B over the ones above.
    // Built-in Integration Routing removed (ask_01MAEVZ66A72XBWT3GDZJCTFD4, -2):
    // home 538, owner 581.
    // PC-4's `contact_channel_cards_set` (+1, a member's setting, how cards
    // reach a contact; deferred, never core): home 539, owner 582. Offered
    // by a hub with cards on alone; counted here as the most there is.
    // + Track 1A's `thread_rewind_preview` and `thread_rewind` (+2): home
    // 541, owner 584, within the byte ceilings above.
    // `thread_set_prompt_cache_ttl` and `workspace_set_idle_compact` (+2,
    // opt-in 1h prompt cache and pre-expiry idle compaction; deferred):
    // home 543, owner 586, within main's byte ceilings.
    // + `wiki_asset_save` (+1, see the worker's note): home 544, owner 587.
    // NI-W2 (+2, see the worker's note): home 546, owner 589.
    // Folder access policy (`workspace_set_folder_access`,
    // `node_set_folder_access`, `project_set_folder_access`, +3 home/owner,
    // the member's settings, deferred, never core; the last kept from the
    // Hive, `HIVE_EXCLUDED`): home 549, owner 592; byte ceilings +2_000 B
    // after NI-W2 (+2) and folder access (+3) together reached 553_309 B.
    // Sidebar Views from a file (`sidebar_page_upsert`'s `path` and
    // `expected_sha256`, itm_01MAEJND48VMEW87H25EBHDE8D) add 192 B to every
    // tier, within every tier's byte ceiling: none raised.
    // + the composer's snippets (C12, +2, see the worker's note): home 551,
    // owner 594.
    // AVW-1's `secret_store` (+1) + NI-W5's `integration_outward_send` (+1):
    // home 553, owner 596.
    // Appearance Wave A1: `member_set_ui_prefs`'s `appearance` adds 2_792 B
    // (neither a worker's nor the Hive's), on a hub that offers it alone;
    // home and owner byte ceilings raised by +3_000 B over AVW-1 + NI-W5.
    // Measured with it at main `229f891e1e`: home 557_294 B, owner 601_599 B.
    // Live subscriptions (+3, see the worker's note): home 556, owner 599.
    // Dismissal-note attachments (`AskWithdraw`'s `note_files` and `note_refs`, #65003): +1_500 B.
    // The routine tools' `integration_trigger` (see the Hive's note): home
    // 566_848 B, owner 611_553 B, each to the next 500 B (563_500 -> 567_000,
    // 608_000 -> 612_000).
    // A View's status badge (+1, see the worker's note): home 557, owner 600.
    // Rebased onto main `053cba86`: home measured 569_029 B -> next 500 B (569_500).
    // A Mac's Spotlight exclusions (`node_spotlight_configure`,
    // `node_spotlight_refresh`, +2 home/owner, member settings, deferred,
    // never core): home 559, owner 602. Measured with them on main
    // `7afd3ad918`: home 570_339 B, owner 615_024 B, each to the next 500 B
    // (569_500 -> 570_500, 614_000 -> 615_500).
    // A queue's two tools (+2, see the worker's note): owner 604; home 523 as
    // counted, without the board tools it is no longer offered.
    // A hosted server's sign-in started for the owner
    // (`integration_remote_mcp_oauth_start`, `_poll`, `_cancel`, +3 home and
    // owner, deferred, never core): home 526, owner 607. Measured as sent over
    // main `1fcb3d2c` (`job_01MAWWZ6HP1D23PHJFEPYNR72D`): home 543_949 B,
    // owner 619_662 B, each ceiling to the next 500 B (542_500 -> 544_000,
    // 618_500 -> 620_000).
    // `member_set_ui_prefs`'s `locale` (+315 B, the Hive's, home's and the
    // owner's, as measured by job_01MAWNX810K2XC968T8BF6TNSB) over those:
    // home to the next 500 B (544_000 -> 544_500), Hive and owner within theirs.
    // Cards' `blocks` (see the worker's note): home 544_500 -> 546_000, owner
    // 620_000 -> 621_500.
    // models.dev searched (`models_search`, +1 to the Hive, home and owner,
    // deferred, never core, none of a worker's): home 527, owner 608.
    // `device_set_node` (+1, see the Hive's note): home 528, owner 609.
    // `sidebar_page_allow_paths` (+1, see the worker's note): home 529,
    // owner 610. `files_send_to_node` (+1, too): home 530, owner 611.
    // A cloud sandbox's screen (+3, see the worker's note): home 533, owner 614.
    // `wiki_clear_review` (+1, too): home 534, owner 615.
    // `sidebar_page_customize` (+1, too): home 535, owner 616.
    // `item_update` (+1, see the worker's note): home 536, owner 617.
    // `node_diagnostics` (+1, see the Hive's note): home 537, owner 618.
    // `sidebar_page_patch` (+1, see the Hive's note): home 538, owner 619.
    // Hub-Served TTS-1 (`tts_set_config`, `tts_local_model_download`,
    // `tts_local_model_remove`, +3 Member commands): home 541, owner 622.
    // Measured with them over main `00fe6e3b` (`job_01MB6QDHQ8YPHFVE7RP4MPH42A`):
    // Hive 563,753 B, home 556,682 B, owner 631,948 B, so each ceiling is the
    // next 500 B.
    // `wiki_split`'s `overview_watch_paths` (+188 B, its schema alone over the
    // owner's 52 B of room; `job_01MB7T78HN12MFXT9B1RZQW7BR`): Hive 563,941 B
    // and home 556,870 B, within theirs, owner 632,136 B, to the next 500 B:
    // 632_000 -> 632_500.
    // Hub-Served TTS-2 (`tts_status`, +1 read, deferred, never core, 367 B as
    // sent): home 542, owner 623. Over `wiki_split`'s figures above: Hive
    // 564,308 B, home 557,237 B, owner 632,503 B, so each ceiling is the next
    // 500 B.
    // `node_telemetry` (+1 read to the Hive, home and owner, deferred, never
    // core; no worker or writer has it): home 543, owner 624. Measured with it
    // (`job_01MBA731WJ1FNNFZCBRHJM3201`): Hive 565,086 B, home 558,069 B,
    // owner 633,332 B, so the Hive's and home's are the next 500 B and the
    // owner's stays: 565_000 -> 565_500, 558_000 -> 558_500.
    pub const HOME_TOOLS: usize = 543;
    // `thread_queued_list`'s `message` and `text_offset`: see the worker's note.
    pub const HOME_BYTES: usize = 558_500;
    pub const OWNER_TOOLS: usize = 624;
    pub const OWNER_BYTES: usize = 633_500;
}

/// The hub's own deliverable tools (DL-3A): each within 2 KB as sent, its
/// description and fields within their caps, compact already; the two
/// that read offered as reads, the two that write never.
#[test]
fn the_deliverable_tools_fit_their_budget_and_say_whether_they_read() {
    let hub = hub_tools(None);
    for (name, reads) in [("deliverable_inspect", true), ("deliverable_patch", false), ("deliverable_propose", false), ("deliverable_diff", true), ("deliverable_commit", false)] {
        let tool = hub.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is no tool"));
        eprintln!("{name}: {} B as sent", sent(tool));
        assert!(sent(tool) <= budget::TOOL, "`{name}` is {} B as sent", sent(tool));
        assert_eq!(tool.reads, reads, "{name}");
        assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS && !tool.description.contains('\n'), "{name}");
        let mut said = Vec::new();
        all_descriptions(&tool.input, &mut said);
        for text in &said {
            assert!(text.chars().count() <= FIELD_DESCRIPTION_CHARS && !text.contains('\n'), "{name}: {text:?}");
        }
        assert!(tool.input.get("description").is_none(), "{name}");
        assert_eq!(compact_schema(tool.input.clone()), tool.input, "{name}");
        assert!(WORKER_TOOLS.contains(&name), "`{name}` is a worker's");
    }
    for name in ["deliverable_patch", "deliverable_propose"] {
        let tool = hub.iter().find(|tool| tool.name == name).unwrap();
        let required: Vec<&str> = tool.input["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(required.contains(&"base_revision"), "`{name}` names its base");
    }
}

/// The hub's operation tools (Detachable Ops Phase 1): each within its
/// budget as sent, together under 1.5 KB, its description and fields
/// within their caps, compact already; the wait offered as a read, the
/// cancel never; every tier's (a worker's), none core, never a contact's.
#[test]
fn the_op_tools_fit_their_budget_and_say_whether_they_read() {
    let hub = hub_tools(None);
    let mut together = 0;
    for (name, reads) in [("op_wait", true), ("op_cancel", false)] {
        let tool = hub.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is no tool"));
        eprintln!("{name}: {} B as sent", sent(tool));
        together += sent(tool);
        assert!(sent(tool) <= budget::TOOL, "`{name}` is {} B as sent", sent(tool));
        assert_eq!(tool.reads, reads, "{name}");
        assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS && !tool.description.contains('\n'), "{name}");
        let mut said = Vec::new();
        all_descriptions(&tool.input, &mut said);
        for text in &said {
            assert!(text.chars().count() <= FIELD_DESCRIPTION_CHARS && !text.contains('\n'), "{name}: {text:?}");
        }
        assert!(tool.input.get("description").is_none(), "{name}");
        assert_eq!(compact_schema(tool.input.clone()), tool.input, "{name}");
        assert!(WORKER_TOOLS.contains(&name), "`{name}` is a worker's");
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
            assert!(!listed(name, &caller), "`{name}` is deferred, in no core list: {caller:?}");
        }
    }
    assert!(together <= 1_536, "the op tools are {together} B as sent together");
}

#[test]
fn every_tier_stays_under_its_ceiling_and_the_hive_and_home_each_sit_under_the_owner() {
    let all = every_tool();
    let worker = held_to(all.clone(), &AssistantCaller::Worker { drafts_outward: false });
    let writer = held_to(all.clone(), &AssistantCaller::Worker { drafts_outward: true });
    let hive = held_to(all.clone(), &AssistantCaller::Hive);
    let home = held_to(all.clone(), &AssistantCaller::Work);
    let owner = held_to(all.clone(), &AssistantCaller::Owner);
    let tiers = [("worker", &worker), ("writer", &writer), ("hive", &hive), ("home", &home), ("owner", &owner)];
    for (kind, list) in tiers {
        eprintln!("budget {kind}: {} tools, {} bytes as sent", list.len(), as_sent(list));
    }
    for (kind, list, tools, bytes) in [
        ("a writer", &writer, ceilings::WRITER_TOOLS, ceilings::WRITER_BYTES),
        ("the Hive", &hive, ceilings::HIVE_TOOLS, ceilings::HIVE_BYTES),
        ("a home thread", &home, ceilings::HOME_TOOLS, ceilings::HOME_BYTES),
        ("the owner", &owner, ceilings::OWNER_TOOLS, ceilings::OWNER_BYTES),
    ] {
        assert!(list.len() <= tools, "{kind} is offered {} tools, ceiling {tools}", list.len());
        assert!(as_sent(list) <= bytes, "{kind}'s list is {} bytes as sent, ceiling {bytes}", as_sent(list));
    }
    // Each tier is offered strictly more than the one below it: more tools,
    // and more bytes. Since TP-4 (`hive_full_lazy`) the Hive reaches all
    // Home does but its walls, and its own beside: it and Home are each
    // under the owner, and the Hive's list but its own, and its board (Home
    // has none), is Home's.
    let hive_only: HashSet<&str> = HIVE_ONLY_TOOLS.iter().copied().collect();
    let home_names: HashSet<&str> = home.iter().map(|tool| tool.name.as_str()).collect();
    assert!(hive.iter().all(|tool| tool.name.starts_with("board_") || hive_only.contains(tool.name.as_str()) || home_names.contains(tool.name.as_str())));
    for ((below, low), (above, high)) in [(("worker", &worker), ("writer", &writer)), (("writer", &writer), ("hive", &hive)), (("hive", &hive), ("owner", &owner)), (("home", &home), ("owner", &owner))] {
        assert!(low.len() < high.len(), "{below} ({} tools) is not under {above} ({} tools)", low.len(), high.len());
        assert!(as_sent(low) < as_sent(high), "{below} ({} bytes) is not under {above} ({} bytes)", as_sent(low), as_sent(high));
    }
}

/// The Hive's tier (TP-4, `architecture/mcp-tool-parity` §1.2,
/// `hive_full_lazy`): every orchestration tool, and every workspace,
/// integration, skill, node, harness and settings tool Home has, but its
/// walls (`HIVE_EXCLUDED`: compartments, folder access, the owner's contacts,
/// one-time pairing secrets, what would be done at once as the owner or
/// unasked) and the owner's own (`OWNER_ONLY_TOOLS`). What it
/// gained is found with `tool_find`, never in its core list.
#[test]
fn the_hive_has_every_orchestration_tool_and_all_homes_setup_lazily() {
    let all = every_tool();
    let hive: HashSet<String> = held_to(all.clone(), &AssistantCaller::Hive).into_iter().map(|tool| tool.name).collect();
    let home: HashSet<String> = held_to(all.clone(), &AssistantCaller::Work).into_iter().map(|tool| tool.name).collect();
    let prefixes = [
        "outcome_", "thread_", "rule_", "role_", "routine_", "ask_", "hold_", "wait_", "wake_", "thing_", "project_", "queue_", "usage_", "board_", "wiki_", "item_", "resource_",
    ];
    for tool in &all {
        let named = prefixes.iter().any(|prefix| tool.name.starts_with(prefix)) || HIVE_TOOLS.contains(&tool.name.as_str()) || WORKER_TOOLS.contains(&tool.name.as_str()) || home.contains(&tool.name);
        if named && !HIVE_EXCLUDED.contains(&tool.name.as_str()) && !OWNER_ONLY_TOOLS.contains(&tool.name.as_str()) && !RETIRED_TOOLS.contains(&tool.name.as_str()) {
            assert!(hive.contains(&tool.name), "the Hive is not offered {}", tool.name);
        }
    }
    for wanted in ["resource_add", "resource_update", "resource_remove", "resource_take", "resource_give_back", "deliverable_answer_review", "wiki_move", "wiki_archive", "thread_create", "discussion_create", "picture_upload", "project_set_icon", "notice_post", "channel_sent", "accounts_list", "hub_status", "node_capacity", "fleet_status", "fleet_check", "lifecycle_preflight", "channels_catalog", "providers_list", "settings_defaults", "plugins_available", "harness_versions", "secrets_list", "settings_list"] {
        assert!(hive.contains(wanted), "the Hive is not offered {wanted}");
    }
    for name in HIVE_EXCLUDED.iter().chain(OWNER_ONLY_TOOLS) {
        assert!(all.iter().any(|tool| tool.name == *name), "`{name}` is no tool");
        assert!(!hive.contains(*name), "the Hive is offered {name}");
    }
    // The workspace's setup, the Hive's lazily: none listed in its core.
    let setup = ["workspace_", "node_pair", "node_rename", "node_revoke", "node_vm_", "account_", "api_provider_", "pill_router_", "dictation_", "device_", "provider_add", "provider_install", "provider_remove", "plugin_install", "plugin_remove", "plugin_update", "plugin_attach", "git_account_", "connection_", "harness_set", "harness_add", "model_", "sandbox_provider_", "fleet_update_", "integration_", "skill_"];
    let mut lazily = 0;
    for tool in &hive {
        // Its own is never the owner's assistant's; the rest, but its
        // board (Home has none), always Home's too.
        assert!(allowed(tool, &AssistantCaller::Owner) != HIVE_ONLY_TOOLS.contains(&tool.as_str()), "{tool}");
        assert!(tool.starts_with("board_") || HIVE_ONLY_TOOLS.contains(&tool.as_str()) || home.contains(tool), "the Hive is offered {tool}, which Home is not");
        if setup.iter().any(|prefix| tool.starts_with(prefix)) {
            lazily += 1;
            if !["connection_make", "connection_update", "connection_test"].contains(&tool.as_str()) {
                assert!(!listed(tool, &AssistantCaller::Hive), "the Hive is listed {tool}, the workspace's setup, in its core");
            }
        }
    }
    assert!(lazily > 60, "{lazily} setup tools are the Hive's lazily");
    for never in ["compartment_create", "project_set_compartment", "contact_add", "node_set_folder_access", "usage_set_settings", "workspace_rename", "device_pair_link", "node_join_token", "assistant_contact_approve"] {
        assert!(!hive.contains(never), "the Hive is offered {never}");
    }
}

/// The owner's own say on asks and notices (`OWNER_ONLY_TOOLS`) is his
/// assistant's alone: allowed and listed (or reached through `tool_run`)
/// for it, and for no other caller under either surface, though `ask_` is
/// one of the Hive's prefixes and Home has every other tool.
#[test]
fn the_owners_ask_and_notice_tools_are_his_assistants_alone() {
    let all = every_tool();
    let contact = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    let others = [
        ("home", AssistantCaller::Work),
        ("hive", AssistantCaller::Hive),
        ("worker", AssistantCaller::Worker { drafts_outward: false }),
        ("writer", AssistantCaller::Worker { drafts_outward: true }),
        ("contact", AssistantCaller::Contact((contact).into())),
    ];
    // MCP tool parity Wave 1: an integration access request's answer (+1),
    // and TP-3's three admin tools (a waiting screen let in or turned away,
    // a stranger said not to be who a name-only pre-approval names) with
    // the read that finds the screens (+4).
    assert_eq!(OWNER_ONLY_TOOLS.len(), 10);
    for name in OWNER_ONLY_TOOLS {
        assert!(all.iter().any(|tool| tool.name == *name), "`{name}` is no tool");
        assert!(allowed(name, &AssistantCaller::Owner), "{name} is the owner's");
        assert!(held_to(all.clone(), &AssistantCaller::Owner).iter().any(|tool| tool.name == *name), "the owner is not offered {name}");
        for (kind, caller) in &others {
            assert!(!allowed(name, caller) && !listed(name, caller), "{kind} is offered {name}");
            assert!(!held_to(all.clone(), caller).iter().any(|tool| tool.name == *name), "{kind} holds {name}");
            for surface in [ToolSurface::Full, ToolSurface::Tiered] {
                let list = listed_for(held_to(all.clone(), caller), caller, surface);
                assert!(!list.iter().any(|tool| tool.name == *name), "{kind} is listed {name} under {surface:?}");
                if let Some(find) = list.iter().find(|tool| tool.name == TOOL_FIND) {
                    assert!(!find.description.contains(name), "{kind}'s `tool_find` names {name}");
                }
            }
        }
    }
    // Under the tiered surface the owner reaches them through `tool_run`:
    // none is in a core list, so Home's core and quotas stay as they were.
    for name in OWNER_ONLY_TOOLS {
        assert!(!listed(name, &AssistantCaller::Owner), "{name} is in a core list");
        assert!(pill_proto::command::command_core(&name.replacen('_', ".", 1)).is_none(), "{name} is declared core");
    }
}

/// `notice_withdraw` (a stale notice withdrawn) is the Hive's, Home's and
/// the owner's assistant's, never a worker's, a writer's or a contact's,
/// under either surface; never core, so it is found with `tool_find` by
/// the words a thread would use, and `notice_post` names `supersedes`,
/// opens on a sentence a tiered blurb holds whole, and says "documents"
/// as `deliverable_pin` does.
#[test]
fn notice_withdraw_is_the_hive_homes_and_owners_and_found_never_core() {
    let all = every_tool();
    let name = "notice_withdraw";
    let tool = all.iter().find(|tool| tool.name == name).expect("`notice_withdraw` is a tool");
    assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS, "{}", tool.description);
    assert!(HIVE_TOOLS.contains(&name) && !WORKER_TOOLS.contains(&name) && !OWNER_ONLY_TOOLS.contains(&name));
    assert!(pill_proto::command::command_core("notice.withdraw").is_none(), "declared core");
    let contact = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    for (kind, caller, offered) in [
        ("hive", AssistantCaller::Hive, true),
        ("home", AssistantCaller::Work, true),
        ("owner", AssistantCaller::Owner, true),
        ("worker", AssistantCaller::Worker { drafts_outward: false }, false),
        ("writer", AssistantCaller::Worker { drafts_outward: true }, false),
        ("contact", AssistantCaller::Contact(contact.into()), false),
    ] {
        assert_eq!(allowed(name, &caller), offered, "{kind}");
        assert_eq!(held_to(all.clone(), &caller).iter().any(|tool| tool.name == name), offered, "{kind}");
        assert!(!listed(name, &caller), "{kind}: core");
        let tiered = tiered(&caller);
        assert!(!tiered.iter().any(|tool| tool.name == name), "{kind}: listed under the tiered surface");
        if offered {
            let unlisted: Vec<ToolSpec> = held_to(all.clone(), &caller).into_iter().filter(|tool| !tiered.iter().any(|listed| listed.name == tool.name)).collect();
            for query in ["withdraw notice", "withdraw a stale notice", "stale notice"] {
                let found = pill_hub::tools::find(&unlisted, &tiered, query, None);
                let names: Vec<&str> = found["matches"].as_array().unwrap().iter().filter_map(|one| one["name"].as_str()).collect();
                assert!(names.contains(&name), "{kind}: `{query}` finds {names:?}");
            }
        }
    }
    let post = all.iter().find(|tool| tool.name == "notice_post").unwrap();
    assert!(post.input["properties"].get("supersedes").is_some(), "{}", post.input);
    assert!(post.description.contains("`supersedes`"), "{}", post.description);
    // Its first sentence fits a tiered `tool_find` blurb whole, so neither
    // the `BLURB_MOST` blurb nor the `SENTENCE_MOST` call line cuts a word.
    let blurb = pill_hub::tools::blurb(post);
    assert!(!blurb.ends_with('…'), "{blurb}");
    // "documents", never "docs", which reads as a Wiki doc.
    let pin = all.iter().find(|tool| tool.name == "deliverable_pin").unwrap();
    for tool in [post, pin] {
        assert!(tool.description.contains("documents") && !tool.description.contains("docs"), "{}: {}", tool.name, tool.description);
    }
}

/// `job_start` tells its model, whole, that a `pull` runs unasked only
/// into the thread's own or working folder (`pull_lands_unasked`), its
/// `pull.to` that landing elsewhere is asked first, and its whole
/// description that a read-only `paths` folder is never such a folder.
#[test]
fn job_start_says_where_a_pull_lands_unasked() {
    let all = every_tool();
    let job = all.iter().find(|tool| tool.name == "job_start").expect("`job_start` is a tool");
    assert!(job.description.contains("`pull` to own/working folder; else asked."), "{}", job.description);
    assert!(job.description.chars().count() <= TOOL_DESCRIPTION_CHARS && !job.description.ends_with('…'), "{}", job.description);
    let input = job.input.to_string();
    assert!(input.contains("Outside own/working folder: asked."), "{input}");
    // Nor is what a kept sandbox is asked for, a running one needs, or that
    // a warm base is no kept sandbox, cut.
    for whole in ["every provider it may run on destroys on TTL (custom plugins always ask).", "A running sandbox's id; name `provider` unless kept.", "not a kept sandbox id; use `sandbox`"] {
        assert!(input.contains(whole), "{whole:?} in {input}");
    }
    let whole = every_tool_uncompacted().into_iter().find(|tool| tool.name == "job_start").unwrap();
    assert!(whole.description.contains("its cloud sandbox's workspace, never a read-only `paths` folder"), "{}", whole.description);
}

/// Both `touches` fields are served whole (never cut), saying the depth the
/// record takes a folder at (`MIN_TOUCH_DIR_DEPTH`).
#[test]
fn touches_say_the_depth_a_folder_needs() {
    let all = every_tool();
    let deep = format!("files or folders {}+ levels deep", pill_proto::registry::MIN_TOUCH_DIR_DEPTH);
    for name in ["item_file", "item_set_scope"] {
        let tool = all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is no tool"));
        let said = tool.input["properties"]["touches"]["description"].as_str().unwrap_or_default();
        eprintln!("TOUCHES {name}: {} B said, {} B as sent", said.len(), sent(tool));
        assert!(said.to_lowercase().contains(&deep) && !said.ends_with('…'), "{name}: {said}");
    }
}

/// `branch_delete` (a `wip/<slug>` deleted on origin: a worker's own, the
/// Hive's any) sits beside `branch_push`: a hub tool every tier that is
/// offered `branch_push` is offered too, deferred, never core, a write,
/// and compact; `branch_push` says `force_with_lease`.
#[test]
fn branch_delete_sits_beside_branch_push_deferred_and_compact() {
    let all = every_tool();
    let name = "branch_delete";
    let tool = all.iter().find(|tool| tool.name == name).expect("`branch_delete` is a tool");
    eprintln!("{name}: {} B as sent", sent(tool));
    assert!(sent(tool) <= 1_024, "`{name}` is {} B as sent", sent(tool));
    assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS, "{}", tool.description);
    assert!(!tool.reads, "a deletion is no read");
    assert_eq!(compact_schema(tool.input.clone()), tool.input);
    // One branch, or a batch of up to 50: neither field required alone.
    assert!(tool.input.get("required").is_none_or(|r| r.as_array().is_some_and(Vec::is_empty)), "{}", tool.input);
    for field in ["remote_branch", "remote_branches", "repo", "expected_sha", "expected_shas"] {
        assert!(tool.input["properties"].get(field).is_some(), "{field}: {}", tool.input);
    }
    let push = all.iter().find(|tool| tool.name == "branch_push").unwrap();
    assert!(push.input["properties"].get("force_with_lease").is_some(), "{}", push.input);
    assert!(sent(push) <= 2_048, "`branch_push` is {} B as sent", sent(push));
    assert!(WORKER_TOOLS.contains(&name) && pill_proto::tool_run::HUB_OWN_TOOLS.contains(&name));
    assert!(!HIVE_ONLY_TOOLS.contains(&name) && !OWNER_ONLY_TOOLS.contains(&name));
    let contact = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    for (kind, caller) in [
        ("worker", AssistantCaller::Worker { drafts_outward: false }),
        ("writer", AssistantCaller::Worker { drafts_outward: true }),
        ("hive", AssistantCaller::Hive),
        ("home", AssistantCaller::Work),
        ("owner", AssistantCaller::Owner),
        ("contact", AssistantCaller::Contact(contact.into())),
    ] {
        assert_eq!(allowed(name, &caller), allowed("branch_push", &caller), "{kind}: offered as branch_push is");
        assert_eq!(held_to(all.clone(), &caller).iter().any(|tool| tool.name == name), allowed("branch_push", &caller), "{kind}");
        assert!(!listed(name, &caller), "{kind}: core");
    }
    assert!(allowed(name, &AssistantCaller::Worker { drafts_outward: false }), "a worker deletes its own wip branch");
}

/// Origin reached through the hub (#27605): `git_remote_refs` and
/// `git_fetch` read (a reader is offered them), `git_tag` writes (held
/// from a reader); each a hub tool every tier offered `branch_push` is
/// offered too, deferred, never core, and compact.
#[test]
fn the_origin_tools_sit_beside_the_branch_tools_deferred_and_compact() {
    let all = every_tool();
    for (name, reads, fields) in [
        ("git_remote_refs", true, &["kind", "prefix", "repo", "limit"][..]),
        ("git_fetch", true, &["branch", "tag", "commit", "repo", "folder", "target_ref", "checkout", "unshallow"][..]),
        ("git_tag", false, &["action", "tag", "handoff_id", "commit", "message", "expected_sha", "prefix", "repo", "limit"][..]),
    ] {
        let tool = all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is a tool"));
        eprintln!("{name}: {} B as sent", sent(tool));
        assert!(sent(tool) <= 1_536, "`{name}` is {} B as sent", sent(tool));
        assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS, "{}", tool.description);
        assert_eq!(tool.reads, reads, "{name}");
        assert_eq!(compact_schema(tool.input.clone()), tool.input);
        for field in fields {
            assert!(tool.input["properties"].get(*field).is_some(), "{name} {field}: {}", tool.input);
        }
        assert!(WORKER_TOOLS.contains(&name) && pill_proto::tool_run::HUB_OWN_TOOLS.contains(&name), "{name}");
        assert!(!HIVE_ONLY_TOOLS.contains(&name) && !OWNER_ONLY_TOOLS.contains(&name), "{name}");
        let contact = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
        for (kind, caller) in [
            ("worker", AssistantCaller::Worker { drafts_outward: false }),
            ("writer", AssistantCaller::Worker { drafts_outward: true }),
            ("hive", AssistantCaller::Hive),
            ("home", AssistantCaller::Work),
            ("owner", AssistantCaller::Owner),
            ("contact", AssistantCaller::Contact(contact.into())),
        ] {
            assert_eq!(allowed(name, &caller), allowed("branch_push", &caller), "{name} {kind}: offered as branch_push is");
            assert!(!listed(name, &caller), "{name} {kind}: core");
        }
    }
}

/// A worker whose `ask_raise` timed out checks whether it was kept with
/// `record_rows`, listed to it (core): `tool_find` points it there first
/// (`core: true`) by the words it would use ("list open asks", "open
/// items", "list wakes", "list jobs"); `record_rows`' first paragraph names
/// the collections it reads; "withdraw ask" leads with `ask_withdraw`,
/// unlisted and found; and "list files" or "list accounts" never promote
/// `record_rows`. Within the description cap, with no budget raised for it.
#[test]
fn a_worker_finds_record_rows_and_ask_withdraw() {
    let caller = AssistantCaller::Worker { drafts_outward: false };
    let all = every_tool();
    let rows = all.iter().find(|tool| tool.name == "record_rows").expect("`record_rows` is a tool");
    assert!(!rows.description.contains('\n'), "one paragraph: {}", rows.description);
    assert!(rows.description.chars().count() <= TOOL_DESCRIPTION_CHARS, "{}", rows.description);
    for collection in ["asks", "items", "outcomes", "notices", "wakes", "jobs", "threads", "projects", "roles", "rules", "routines", "channels"] {
        assert!(rows.description.contains(&format!("`{collection}`")), "names `{collection}`: {}", rows.description);
    }
    assert!(!budget::OVER_BUDGET.iter().any(|(name, _)| *name == "record_rows"), "`record_rows` fits the plain budget");
    let tiered = tiered(&caller);
    let unlisted: Vec<ToolSpec> = held_to(all.clone(), &caller).into_iter().filter(|tool| !tiered.iter().any(|listed| listed.name == tool.name)).collect();
    assert!(tiered.iter().any(|tool| tool.name == "record_rows"), "`record_rows` is listed to a worker (core)");
    assert!(unlisted.iter().any(|tool| tool.name == "ask_withdraw"), "`ask_withdraw` is the worker's, unlisted");
    let found_core = |query: &str| -> Vec<(String, bool)> {
        let found = pill_hub::tools::find(&unlisted, &tiered, query, None);
        found["matches"].as_array().unwrap().iter().filter_map(|one| one["name"].as_str().map(|name| (name.to_owned(), one["core"] == serde_json::json!(true)))).collect()
    };
    let found = |query: &str| -> Vec<String> { found_core(query).into_iter().map(|(name, _)| name).collect() };
    for query in ["list open asks", "open items", "list wakes", "list jobs", "record rows", "read record rows", "record_rows"] {
        let names = found_core(query);
        assert_eq!(names.first(), Some(&("record_rows".to_owned(), true)), "`{query}` finds {names:?}");
    }
    for query in ["withdraw ask", "withdraw my ask"] {
        let names = found(query);
        assert_eq!(names.first().map(String::as_str), Some("ask_withdraw"), "`{query}` finds {names:?}");
    }
    for query in ["list files", "list accounts"] {
        let names = found(query);
        assert!(!names.iter().any(|name| name == "record_rows"), "`{query}` finds {names:?}");
    }
    // `tool_find` leads with `threads_index` for a read of threads, however
    // it is said; a search of them keeps its own tool.
    for query in ["list threads", "open threads", "show threads", "get threads", "read threads", "fetch threads", "threads list", "list my threads", "list active threads", "list running threads", "list all threads", "list project threads", "show project threads", "list threads across projects", "list threads with open asks", "show threads with running jobs", "list closed threads", "show finished threads", "thread list", "list thread", "list new threads", "show threads touching this file"] {
        let names = found(query);
        assert_eq!(names.first().map(String::as_str), Some("threads_index"), "`{query}` finds {names:?}");
    }
    for (query, tool) in [("find threads", "thread_find"), ("search threads", "threads_search")] {
        let names = found(query);
        assert_eq!(names.first().map(String::as_str), Some(tool), "`{query}` finds {names:?}");
    }
    // Another collection said before the threads is the one read.
    for query in ["list jobs of my threads", "list asks of my threads"] {
        let names = found(query);
        assert_eq!(names.first().map(String::as_str), Some("record_rows"), "`{query}` finds {names:?}");
    }
    // A word saying which rows (`updated`, `raised`) is no write.
    let names = found("list updated items");
    assert_eq!(names.first().map(String::as_str), Some("record_rows"), "{names:?}");
    let names = found("list asks raised today");
    assert!(names.iter().any(|name| name == "record_rows"), "{names:?}");
    // A verb of another tool's (`open an item`, `change item status`) never
    // leads with `record_rows`.
    for query in ["open an item", "open an ask", "change item status", "change the job status", "add item description", "updating item status", "starting a full job", "creating an item spec", "setting job status"] {
        let names = found(query);
        assert_ne!(names.first().map(String::as_str), Some("record_rows"), "`{query}` finds {names:?}");
    }
}

/// `caller_in` reads a project's Hive, its workers and readers, and a
/// thread outside every project from the record.
#[test]
fn caller_in_tells_a_projects_hive_from_its_workers() {
    let mut store = SqliteStore::in_memory().unwrap();
    let now = 1_800_000_000_000;
    let member = store.init("A workspace", "The owner", now).unwrap();
    let me = Actor::Member { member };
    let mut n = 0;
    let mut made = |store: &mut SqliteStore, by: Actor, command: Command| -> String {
        n += 1;
        match store.apply(&Envelope::new(format!("c{n}"), by, command), now).unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        }
    };
    let project: ProjectId = made(&mut store, me.clone(), Command::ProjectCreate(ProjectCreate { id: None, name: "Engineering".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).parse().unwrap();
    let workhorse = store
        .all::<Role>()
        .unwrap()
        .into_iter()
        .find(|r| r.project_role == Some(pill_proto::ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project: of } if *of == project))
        .unwrap()
        .id;
    let reader: RoleCreate = serde_json::from_value(json!({ "scope": { "kind": "project", "project": project }, "name": "Auditor", "text": "When code needs a careful read.", "reads_only": true })).unwrap();
    let reader: RoleId = made(&mut store, me.clone(), Command::RoleCreate(reader)).parse().unwrap();
    let talk: ThreadId = made(&mut store, me.clone(), Command::DiscussionCreate(DiscussionCreate { project: project.clone(), title: "Launch".into(), first_message: "Plan it".into(), mentions: vec![], from_thread: None })).parse().unwrap();
    let hive = Actor::Thread { thread: talk.clone() };
    let thread = |project: Option<&ProjectId>, role: Option<&RoleId>| -> ThreadCreate { serde_json::from_value(json!({ "project": project, "title": "A thread", "role": role })).unwrap() };
    let writer: RoleCreate = serde_json::from_value(json!({ "scope": { "kind": "project", "project": project }, "name": "Writer", "text": "When text goes outside.", "drafts_outward": true })).unwrap();
    let writer: RoleId = made(&mut store, me.clone(), Command::RoleCreate(writer)).parse().unwrap();
    let task: ThreadId = made(&mut store, hive.clone(), Command::ThreadCreate(thread(Some(&project), Some(&workhorse)))).parse().unwrap();
    let drafts: ThreadId = made(&mut store, hive.clone(), Command::ThreadCreate(thread(Some(&project), Some(&writer)))).parse().unwrap();
    let audit: ThreadId = made(&mut store, hive, Command::ThreadCreate(thread(Some(&project), Some(&reader)))).parse().unwrap();
    let plain: ThreadId = made(&mut store, me.clone(), Command::ThreadCreate(thread(Some(&project), None))).parse().unwrap();
    let home: ThreadId = made(&mut store, me, Command::ThreadCreate(thread(None, None))).parse().unwrap();
    assert_eq!(caller_in(&store, &talk).unwrap(), AssistantCaller::Hive);
    assert_eq!(caller_in(&store, &task).unwrap(), AssistantCaller::Worker { drafts_outward: false });
    assert_eq!(caller_in(&store, &audit).unwrap(), AssistantCaller::Worker { drafts_outward: false });
    // Its role writes outside: a worker that may send on a channel.
    let drafting = caller_in(&store, &drafts).unwrap();
    assert_eq!(drafting, AssistantCaller::Worker { drafts_outward: true });
    assert!(allowed("channel_send", &drafting) && allowed("channel_sent", &drafting) && allowed("thread_create", &drafting) && allowed("discussion_create", &drafting));
    let plain_worker = caller_in(&store, &task).unwrap();
    assert!(!allowed("channel_send", &plain_worker) && !allowed("channel_sent", &plain_worker));
    // A member's own thread in a project, made without a role, is given
    // the project's Hive role by the record: its Hive, as the runner seats
    // it.
    let hive_role = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(pill_proto::ProjectRole::Hive) && matches!(&r.scope, pill_proto::Scope::Project { project: of } if *of == project)).unwrap().id;
    let plain_row = store.find::<pill_proto::Thread>(plain.as_str()).unwrap().unwrap();
    assert_eq!(plain_row.role.as_ref(), Some(&hive_role));
    assert_eq!(caller_in(&store, &plain).unwrap(), AssistantCaller::Hive);
    // A helper of the Hive in the workhorse role is a worker.
    let helper: ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Helper", "role": workhorse, "parent": { "thread": talk, "as": "helper" } })).unwrap();
    let helper: ThreadId = made(&mut store, Actor::Thread { thread: talk.clone() }, Command::ThreadCreate(helper)).parse().unwrap();
    assert_eq!(caller_in(&store, &helper).unwrap(), AssistantCaller::Worker { drafts_outward: false });
    // Helpers of the Hive in its own role, one under the next: the Hive's
    // seat as far as the helper walk sees to the chain's end, and past it
    // read-only (fail closed), as the runner seats them (`seat_of`).
    let limit = pill_proto::rows::HELPER_WALK_LIMIT;
    let mut chain = vec![talk.clone()];
    for _ in 0..limit {
        let up = chain.last().unwrap().clone();
        let below: ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Helper", "role": hive_role, "parent": { "thread": up, "as": "helper" } })).unwrap();
        chain.push(made(&mut store, Actor::Thread { thread: up }, Command::ThreadCreate(below)).parse().unwrap());
    }
    assert_eq!(caller_in(&store, &chain[1]).unwrap(), AssistantCaller::Hive);
    assert_eq!(caller_in(&store, &chain[limit - 1]).unwrap(), AssistantCaller::Hive, "the walk sees this chain to its end");
    assert_eq!(caller_in(&store, &chain[limit]).unwrap(), AssistantCaller::Worker { drafts_outward: false }, "a chain too deep to walk is no Hive");
    // A reader starts no Hive-role helper at all (`may::start`: the
    // project's Hive role is the Hive's, and a reader starts none that
    // writes; itm_01M9FBT71B51DMVZ7Q2BDF7PQ3).
    let under_reader: ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Helper", "role": hive_role, "parent": { "thread": audit, "as": "helper" } })).unwrap();
    let refused = store.apply(&Envelope::new("c-under-reader".to_owned(), Actor::Thread { thread: audit.clone() }, Command::ThreadCreate(under_reader)), now).unwrap_err();
    assert!(matches!(&refused, pill_proto::Rejected::RoleMayNot { .. }), "{refused:?}");
    assert_eq!(caller_in(&store, &home).unwrap(), AssistantCaller::Work);
    // A thread the record does not have: a thread of work, as before.
    assert_eq!(caller_in(&store, &ThreadId::parse("thr_01JD0000000000000000000009").unwrap()).unwrap(), AssistantCaller::Work);
}

// ------------------------------------------------------------ the tiered surface

/// What each caller is listed under the tiered surface: its tier's core
/// list, every flat-only tool it may call, and `tool_find` and `tool_run`,
/// from its full list as the hub holds it (every tool, held to the caller;
/// channels that do everything, so every channel tool it may call is in).
fn tiered(caller: &AssistantCaller) -> Vec<ToolSpec> {
    listed_for(held_to(every_tool(), caller), caller, ToolSurface::Tiered)
}

/// Each caller under the tiered surface, by name, with its quotas: at most
/// so many tools and so many bytes as sent (`tool_find` and `tool_run` in
/// both). A contact's conversation is listed its few tools whole.
mod quotas {
    pub const WORKER: (usize, usize) = (24, 24_576);
    pub const WRITER: (usize, usize) = (28, 28_672);
    pub const HIVE: (usize, usize) = (40, 49_152);
    pub const HOME: (usize, usize) = (45, 57_344);
    /// A Hive Review of the wiki, in a cloud sandbox or not (WB-4A).
    pub const WIKI_REVIEW: (usize, usize) = (26, 28_672);
}

/// A caller by name, with its quotas (none: listed whole).
type Named = (&'static str, AssistantCaller, Option<(usize, usize)>);

fn callers() -> Vec<Named> {
    let contact = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    vec![
        ("worker", AssistantCaller::Worker { drafts_outward: false }, Some(quotas::WORKER)),
        ("writer", AssistantCaller::Worker { drafts_outward: true }, Some(quotas::WRITER)),
        ("hive", AssistantCaller::Hive, Some(quotas::HIVE)),
        ("home", AssistantCaller::Work, Some(quotas::HOME)),
        ("owner", AssistantCaller::Owner, Some(quotas::HOME)),
        ("contact", AssistantCaller::Contact((contact).into()), None),
    ]
}

/// The tools named as allowed to keep a `oneOf` in a core list: each one a
/// shape the record takes as it is (an item's holder, a row's filter), kept
/// as small as it can be.
const CORE_ONE_OF: &[&str] = &[
    // How an item is closed: done with its proof, or dropped with why.
    "item_close",
    // The Hive's and Home's: a message's target, and a project's or a
    // discussion's first settings. (`thread_create` keeps none since its tool
    // shows no `origin`, nor `item_file` since who holds an item is said in
    // words: Hill-Climb 5B.)
    "thread_send",
    "project_create",
    "discussion_create",
    // The owner's answer to an agent-to-agent message: handled, replied or
    // escalated, each with what it needs.
    "assistant_a2a_reply",
];

/// Workspace setup, never in any core list: what a thread finds with
/// `tool_find` when it needs it, and the record asks the owner of anyway.
const WORKSPACE_ADMIN: &[&str] = &[
    "harness_", "dictation_", "fleet_", "api_provider_", "account_", "accounts_", "node_", "device_", "token_", "member_", "compartment_", "git_account_", "plugin_", "plugins_", "settings_", "usage_",
    "workspace_", "secret_", "secrets_", "sandbox_provider_", "provider_", "providers_", "pill_router_", "model_", "contact_", "reach_", "hub_",
];

/// CB-4: a project's Hive check-in is listed the Hive's core and its own
/// compact management tools (`CHECK_IN_LISTED`), still within the Hive's
/// tiered quotas: at most 40 tools and 48 KiB as sent. Every promoted tool
/// is in the list, and it is the Hive's core list and those alone.
#[test]
fn a_check_in_is_listed_within_the_hives_quotas() {
    let hive = AssistantCaller::Hive;
    let (most_tools, most_bytes) = quotas::HIVE;
    let plain = tiered(&hive);
    let list = listed_for_with(held_to(every_tool(), &hive), &hive, ToolSurface::Tiered, CHECK_IN_LISTED);
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    eprintln!("TIERED hive: {} tools, {} bytes as sent", plain.len(), as_sent(&plain));
    eprintln!("TIERED check-in: {} tools, {} bytes as sent (+{} B): {}", list.len(), as_sent(&list), as_sent(&list) - as_sent(&plain), names.join(", "));
    for name in CHECK_IN_LISTED {
        assert!(names.contains(name), "{name} is listed to a check-in");
    }
    assert_eq!(list.len(), plain.len() + CHECK_IN_LISTED.len(), "the Hive's core and the check-in's own: {names:?}");
    assert!(list.len() <= most_tools, "a check-in is listed {} tools, at most {most_tools}", list.len());
    assert!(as_sent(&list) <= most_bytes, "a check-in is listed {} bytes as sent, at most {most_bytes}", as_sent(&list));
}

/// itm_01MAMQFMDJY948J62QY3A9T4BR: a thread that may run a command-line
/// integration is listed the two tools that run one and say how
/// (`CLI_INTEGRATIONS_LISTED`) beside its core, each caller still within its
/// quotas (a worker's shown without `WORKER_CLI_OMITTED`), and a Hive's check-in with its management tools too
/// (`CHECK_IN_CLI_OMITTED`). Exactly those are added, none twice.
///
/// A check-in in a cloud sandbox is not held to the Hive's quotas: the
/// owner's files (`SANDBOX_FILES_LISTED`) put it past their bytes before
/// these two were listed. It is held here to paying for these two alone.
#[test]
fn every_caller_is_listed_the_cli_integration_tools_within_its_quotas() {
    let with = |caller: &AssistantCaller, promoted: &[&[&'static str]], omitted: &'static [(&'static str, &'static [&'static str])]| {
        let listing = Listing { promoted: promoted.concat(), omitted, ..Listing::default() };
        let list = listed_for_as(held_to(every_tool(), caller), caller, ToolSurface::Tiered, &listing);
        for name in &listing.promoted {
            assert_eq!(list.iter().filter(|tool| tool.name == *name).count(), usize::from(allowed(name, caller)), "{name} is listed once, where it is held: {caller:?}");
        }
        list
    };
    let mut over = Vec::new();
    let mut within = |kind: &str, list: &[ToolSpec], (most_tools, most_bytes): (usize, usize)| {
        eprintln!("TIERED {kind} with a CLI integration: {} tools, {} bytes as sent (at most {most_tools} and {most_bytes})", list.len(), as_sent(list));
        if list.len() > most_tools || as_sent(list) > most_bytes {
            over.push(format!("{kind}: {} tools, {} bytes, at most {most_tools} and {most_bytes}", list.len(), as_sent(list)));
        }
    };
    for (kind, caller, quota) in callers() {
        let Some(quota) = quota else {
            // A contact's conversation holds neither, so is listed neither.
            assert!(CLI_INTEGRATIONS_LISTED.iter().all(|name| !allowed(name, &caller)), "{kind}");
            assert_eq!(with(&caller, &[CLI_INTEGRATIONS_LISTED], &[]), held_to(every_tool(), &caller), "{kind}");
            continue;
        };
        assert!(CLI_INTEGRATIONS_LISTED.iter().all(|name| allowed(name, &caller) && !listed(name, &caller)), "{kind}: held, and in no core list");
        let list = with(&caller, &[CLI_INTEGRATIONS_LISTED], cli_omitted(&caller, false));
        assert_eq!(list.len(), tiered(&caller).len() + CLI_INTEGRATIONS_LISTED.len(), "{kind}");
        within(kind, &list, quota);
    }
    let hive = AssistantCaller::Hive;
    let check_in = with(&hive, &[CHECK_IN_LISTED, CLI_INTEGRATIONS_LISTED], CHECK_IN_CLI_OMITTED);
    let check_in_without = with(&hive, &[CHECK_IN_LISTED], &[]);
    assert_eq!(check_in.len(), check_in_without.len() + CLI_INTEGRATIONS_LISTED.len());
    within("check-in", &check_in, quotas::HIVE);
    let sandboxed = with(&hive, &[CHECK_IN_LISTED, SANDBOX_FILES_LISTED, CLI_INTEGRATIONS_LISTED], CHECK_IN_CLI_OMITTED);
    let sandboxed_without = with(&hive, &[CHECK_IN_LISTED, SANDBOX_FILES_LISTED], &[]);
    // Each is listed `sandbox_preview` besides, one more tool.
    eprintln!("TIERED check-in in a cloud sandbox: {} tools, {} bytes as sent; with a CLI integration: {} tools, {} bytes", sandboxed_without.len(), as_sent(&sandboxed_without), sandboxed.len(), as_sent(&sandboxed));
    assert_eq!(sandboxed.len(), sandboxed_without.len() + CLI_INTEGRATIONS_LISTED.len());
    // `tool_find`'s index, first in each, counts what is left to find.
    let two = |list: &[ToolSpec]| list.iter().filter(|tool| CLI_INTEGRATIONS_LISTED.contains(&tool.name.as_str())).map(sent).sum::<usize>();
    assert_eq!(two(&sandboxed), two(&check_in), "no more for them than any check-in pays");
    assert!(over.is_empty(), "{}", over.join("\n"));
}

/// On a running hub: a thread's list gains exactly the two tools with the
/// first command-line integration it may run, before it is placed anywhere;
/// keeps its name (so its node is sent nothing, and its cached prompt holds)
/// as another is connected, one is checked and one goes; and is what it was
/// once it may run none. A wiki review's never moves, and an MCP server
/// moves no list.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_list_gains_the_cli_integration_tools_with_the_first_it_may_run() {
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let scratch = Scratch(std::env::temp_dir().join(format!("pill-cli-listed-{}", std::process::id())));
    std::fs::create_dir_all(&scratch.0).unwrap();
    let clock = std::sync::Arc::new(pill_hub::ManualClock::at(1_900_000_000_000));
    let mut config = pill_hub::Config::at(&scratch.0);
    config.tool_surface = pill_hub::ToolSurfaces::all(ToolSurface::Tiered);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = pill_hub::Hub::start(config, clock).await.unwrap();
    let n = std::sync::atomic::AtomicUsize::new(0);
    let send = |name: &str, args: Value| {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: {why}"));
        let actor = if name.starts_with("hub.") { Actor::Hub } else { Actor::Member { member: owner.clone() } };
        let id = format!("cli-{}", n.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let (hub, name) = (&hub, name.to_owned());
        async move {
            match hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        }
    };
    let project = send("project.create", json!({ "name": "Shop" })).await;
    let studio = send("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "1a".repeat(32)) })).await;
    // Its threads run on Studio, and none has yet.
    send("project.set_target", json!({ "project": project, "target": format!("node:{studio}") })).await;
    let of = project.clone();
    let workhorse = hub
        .record
        .read(move |store| Ok(store.all::<pill_proto::Role>()?.into_iter().find(|r| r.project_role == Some(pill_proto::ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project } if project.as_str() == of)).expect("the project's workhorse").id))
        .await
        .unwrap();
    // The member's thread in a project is its Hive's, which starts the worker.
    let hive: ThreadId = send("thread.create", json!({ "project": project, "title": "Discussion" })).await.parse().unwrap();
    let start: Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "project": project, "title": "Worker", "role": workhorse } })).unwrap();
    let worker: ThreadId = match hub.record.apply(Envelope::new("cli-worker", Actor::Thread { thread: hive.clone() }, start)).await.unwrap().output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let callers = hub.record.read({ let (worker, hive) = (worker.clone(), hive.clone()); move |store| Ok([caller_in(store, &worker)?, caller_in(store, &hive)?]) }).await.unwrap();
    assert_eq!(callers, [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive], "the premise");
    send("wiki.write", json!({ "project": project, "slug": "guide", "title": "Guide", "summary": "How it works", "body": "# Guide" })).await;
    send("wiki.review_start", json!({ "project": project })).await;
    let review = hub
        .record
        .read(|store| Ok(store.all::<pill_proto::Thread>()?.into_iter().find(|t| matches!(&t.origin, pill_proto::ThreadOrigin::Hub { why, .. } if why == pill_proto::WIKI_REVIEW_WHY)).expect("the review").id))
        .await
        .unwrap();
    let listed_to = |thread: ThreadId| {
        let hub = &hub;
        async move {
            let (digest, list) = hub.tools.list_for(&thread).await;
            (digest, list.into_iter().map(|tool| tool.name).collect::<Vec<String>>())
        }
    };
    let connect = |integration: &'static str, tier: &'static str| {
        let (send, studio, project) = (&send, studio.clone(), project.clone());
        async move {
            let connection = send("integration.connect", json!({ "integration_id": integration, "default_node": studio })).await;
            send("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": integration, "all_profiles": true, "max_capability_tier": tier })).await;
            connection
        }
    };

    let (before, plain) = listed_to(worker.clone()).await;
    let reviews = listed_to(review.clone()).await;
    assert!(plain.iter().all(|name| !CLI_INTEGRATIONS_LISTED.contains(&name.as_str())), "{plain:?}");
    connect("dia", "read_only").await;
    assert_eq!(listed_to(worker.clone()).await.0, before, "an MCP server moves no list");

    let github = connect("github", "standard").await;
    let (with_one, listed) = listed_to(worker.clone()).await;
    let mut wanted = plain.clone();
    wanted.extend(CLI_INTEGRATIONS_LISTED.iter().map(|name| (*name).to_owned()));
    wanted[2..].sort_unstable();
    assert_eq!(listed, wanted, "its core and the two");
    assert_ne!(with_one, before);
    // A worker is shown them without `WORKER_CLI_OMITTED`, the Hive whole.
    for (thread, whole) in [(&worker, false), (&hive, true)] {
        let (_, shown) = hub.tools.list_for(thread).await;
        for (tool, field, said) in [("integration_exec", "output_file", true), ("integration_exec", "output_kb", whole), ("integration_catalog", "query", true), ("integration_catalog", "usable_only", whole), ("integration_catalog", "setup", whole)] {
            let input = &shown.iter().find(|one| one.name == tool).expect("listed").input;
            assert_eq!(input["properties"].get(field).is_some(), said, "{tool}'s {field}: {input}");
        }
    }

    let docker = connect("docker", "standard").await;
    assert_eq!(listed_to(worker.clone()).await.0, with_one, "another connected: the same list");
    send("integration.disconnect", json!({ "connection": github })).await;
    assert_eq!(listed_to(worker.clone()).await.0, with_one, "one left: the same list");
    assert_eq!(listed_to(review.clone()).await, reviews, "a wiki review is listed its own core alone");
    send("integration.update", json!({ "connection": docker, "enabled": false })).await;
    assert_eq!(listed_to(worker.clone()).await, (before, plain), "none left: as it was");
}

/// WB-4A: a Hive Review of the wiki is listed its own core
/// (`WIKI_REVIEW_CORE`), not the Hive's: at most 26 tools and 28 KiB as
/// sent, a cloud sandbox's file reads among them, and leaner than the Hive's
/// core with the review's tools beside it, as it was listed before. The rest of the Hive's tools are in `tool_find`'s
/// index, and nothing it is held from is listed or found.
#[test]
fn a_wiki_review_is_listed_its_lean_core_within_its_quotas() {
    let hive = AssistantCaller::Hive;
    let (most_tools, most_bytes) = quotas::WIKI_REVIEW;
    let mut held = held_to(every_tool(), &hive);
    held.retain(|tool| !WIKI_REVIEW_HELD.contains(&tool.name.as_str()));
    let beside = listed_for_with(held.clone(), &hive, ToolSurface::Tiered, WIKI_REVIEW_CORE);
    for in_sandbox in [false, true] {
        let list = listed_for_as(held.clone(), &hive, ToolSurface::Tiered, &Listing::wiki_review(in_sandbox));
        let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
        eprintln!("TIERED wiki review (sandbox: {in_sandbox}): {} tools, {} bytes as sent (beside the Hive's core: {} tools, {} bytes): {}", list.len(), as_sent(&list), beside.len(), as_sent(&beside), names.join(", "));
        let mut sizes: Vec<(usize, &str)> = list.iter().map(|tool| (sent(tool), tool.name.as_str())).collect();
        sizes.sort_unstable_by(|a, b| b.cmp(a));
        eprintln!("TIERED wiki review, by size: {sizes:?}");
        assert!(list.len() <= most_tools && list.len() < beside.len(), "a wiki review is listed {} tools, at most {most_tools}", list.len());
        assert!(as_sent(&list) <= most_bytes && as_sent(&list) < as_sent(&beside), "a wiki review is listed {} bytes as sent, at most {most_bytes}", as_sent(&list));
        assert!(list.len() < quotas::HIVE.0 && as_sent(&list) < quotas::HIVE.1);
        assert_eq!(&names[..2], &[TOOL_FIND, TOOL_RUN]);
        for name in WIKI_REVIEW_CORE {
            assert!(names.contains(name), "{name} is listed to a wiki review");
        }
        for name in WIKI_REVIEW_HELD.iter().chain(&["sandbox_preview", "channel_send", "item_claim", "board_post", "thread_send", "job_start", "wiki_check_watch_paths"]) {
            assert!(!names.contains(name), "{name} is listed to a wiki review");
        }
        let find = &list[0];
        assert!(find.description.len() <= find_index_bytes(&hive), "`tool_find` says {} bytes", find.description.len());
        for tool in held.iter().filter(|tool| !names.contains(&tool.name.as_str())) {
            assert!(says_family(&find.description, family_of(&tool.name)), "the family of `{}` is not in the index", tool.name);
        }
    }
}

/// Whether `tool_find`'s index says a family: with its count, or by its name
/// alone on a line of its own where its many families are said short.
fn says_family(said: &str, family: &str) -> bool {
    said.lines().skip(1).any(|line| line == family || line.starts_with(&format!("{family} (")) || line.starts_with(&format!("{family}: ")))
}

/// TP-4: a Hive finds Home's tools at no cost to its opening: its core list
/// is the 25 tools it was, in no more bytes as sent than before it found
/// them (37,856 on `main`). Trim before raising it.
#[test]
fn a_hives_core_is_no_larger_for_what_it_finds() {
    let list = tiered(&AssistantCaller::Hive);
    assert_eq!(list.len(), 25);
    assert!(as_sent(&list) <= 37_856, "a Hive's core is {} bytes as sent", as_sent(&list));
}

#[test]
fn every_caller_is_listed_its_core_within_its_quotas() {
    // Each tool named to keep a `oneOf` keeps one in some core list as
    // served (inlined and cleaned): a name that no longer does leaves.
    let mut kept_one_of = HashSet::new();
    for (kind, caller, quota) in callers() {
        let held = held_to(every_tool(), &caller);
        let list = tiered(&caller);
        let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
        eprintln!("TIERED {kind}: {} tools, {} bytes as sent: {}", list.len(), as_sent(&list), names.join(", "));
        let Some((most_tools, most_bytes)) = quota else {
            // A contact's conversation: its few tools whole, never the two.
            assert_eq!(list, held, "{kind}");
            assert!(!names.contains(&TOOL_FIND) && !names.contains(&TOOL_RUN), "{kind}");
            continue;
        };
        assert!(list.len() <= most_tools, "{kind} is listed {} tools, at most {most_tools}", list.len());
        assert!(as_sent(&list) <= most_bytes, "{kind} is listed {} bytes as sent, at most {most_bytes}", as_sent(&list));
        // `tool_find` and `tool_run` first, the rest by name.
        assert_eq!(&names[..2], &[TOOL_FIND, TOOL_RUN], "{kind}");
        let rest: Vec<&str> = names[2..].to_vec();
        let mut sorted = rest.clone();
        sorted.sort_unstable();
        assert_eq!(rest, sorted, "{kind}: the core list is by name");
        // The same caller is always listed the same, byte for byte.
        assert_eq!(serde_json::to_vec(&list).unwrap(), serde_json::to_vec(&tiered(&caller)).unwrap(), "{kind}");
        // Listed is never more than allowed, and every listed tool but the
        // two is one the caller holds.
        for name in &rest {
            assert!(allowed(name, &caller) && listed(name, &caller), "{kind}: {name}");
            assert!(held.iter().any(|tool| tool.name == *name), "{kind}: {name}");
        }
        // Every flat-only tool it may call is listed.
        for tool in &held {
            if flat_only(&tool.name) {
                assert!(names.contains(&tool.name.as_str()), "{kind}: flat-only `{}` is not listed", tool.name);
            }
        }
        // No workspace setup in any core list.
        for name in &rest {
            assert!(!WORKSPACE_ADMIN.iter().any(|prefix| name.starts_with(prefix)), "{kind} is listed `{name}`, the workspace's setup");
        }
        // Schemas whole: no `$ref` or `$defs`, and a `oneOf` only where named.
        for tool in &list {
            let text = tool.input.to_string();
            assert!(!text.contains("\"$ref\"") && !text.contains("\"$defs\""), "{kind}: `{}` keeps a reference", tool.name);
            if text.contains("\"oneOf\"") {
                assert!(CORE_ONE_OF.contains(&tool.name.as_str()), "{kind}: `{}` keeps a oneOf", tool.name);
                kept_one_of.insert(tool.name.clone());
            }
        }
        // `tool_find`'s index of the rest fits its 1.5 KB, a Hive's its 1,000 B.
        let find = &list[0];
        assert!(find.description.len() <= find_index_bytes(&caller), "{kind}: `tool_find` says {} bytes", find.description.len());
        eprintln!("TIERED {kind}: tool_find's description {} bytes", find.description.len());
        assert!(find.reads && !list[1].reads, "{kind}");
        // Every family of the rest is in its index.
        let unlisted: Vec<&ToolSpec> = held.iter().filter(|tool| !listed(&tool.name, &caller)).collect();
        assert!(!unlisted.is_empty(), "{kind}");
        for tool in &unlisted {
            assert!(says_family(&find.description, family_of(&tool.name)), "{kind}: the family of `{}` is not in the index", tool.name);
        }
    }
    let named: HashSet<String> = CORE_ONE_OF.iter().map(|name| (*name).to_owned()).collect();
    assert_eq!(kept_one_of, named, "CORE_ONE_OF is the core tools that keep a oneOf, no more");
    // The quotas the brief sets, for reference.
    assert_eq!(quotas::WORKER, (24, 24 * 1024));
    assert_eq!(quotas::WRITER, (28, 28 * 1024));
    assert_eq!(quotas::HIVE, (40, 48 * 1024));
    assert_eq!(quotas::HOME, (45, 56 * 1024));
}

/// Each tier's core list holds the one below it (Home's, all but the
/// board's tools: it has no board), and a writer's is a worker's with the
/// channel's outward tools.
#[test]
fn each_tiers_core_holds_the_one_below_it() {
    let names = |caller: &AssistantCaller| tiered(caller).into_iter().map(|tool| tool.name).collect::<HashSet<String>>();
    let (worker, writer, hive, home, owner) =
        (names(&AssistantCaller::Worker { drafts_outward: false }), names(&AssistantCaller::Worker { drafts_outward: true }), names(&AssistantCaller::Hive), names(&AssistantCaller::Work), names(&AssistantCaller::Owner));
    let of_board = |list: &HashSet<String>| list.iter().filter(|name| name.starts_with("board_")).cloned().collect::<HashSet<String>>();
    assert!(worker.is_subset(&writer) && worker.is_subset(&hive), "worker {worker:?}\nhive {hive:?}");
    assert_eq!(hive.difference(&home).cloned().collect::<HashSet<_>>(), of_board(&hive), "hive {hive:?}\nhome {home:?}");
    assert!(of_board(&home).is_empty(), "{home:?}");
    // The owner's own assistant: Home's core, the board's tools a Hive is
    // listed (it reads and posts on any board it sees) and its answer to
    // every agent-to-agent message, which only the owner is allowed.
    assert_eq!(of_board(&owner), of_board(&hive), "{owner:?}");
    assert_eq!(owner.difference(&home).filter(|name| !name.starts_with("board_")).map(String::as_str).collect::<Vec<_>>(), ["assistant_a2a_reply"], "{owner:?}");
    assert!(home.is_subset(&owner));
    let outward: HashSet<String> = writer.difference(&worker).cloned().collect();
    assert!(outward.iter().all(|name| OUTWARD_TOOLS.contains(&name.as_str())), "{outward:?}");
    for wanted in ["channel_send", "channel_react", "channel_edit", "channel_unsend"] {
        assert!(writer.contains(wanted), "a writer is listed {wanted}");
    }
    for wanted in ["item_claim", "item_renew", "item_close", "item_stuck", "item_hold", "board_post", "board_reply", "board_read", "wiki_read", "ask_raise", "job_start", "tool_find", "tool_run", "record_rows"] {
        assert!(worker.contains(wanted), "a worker is listed {wanted}");
    }
    // A worker reads the full body of the item it claimed (and its asks,
    // wakes and jobs) with `record_rows` directly, as every tier above it.
    for (kind, list) in [("writer", &writer), ("hive", &hive), ("home", &home), ("owner", &owner)] {
        assert!(list.contains("record_rows"), "{kind} is not listed record_rows");
    }
    // A board task's moves are one tool, `board_task_move`, core until
    // Hill-Climb 5B gave its place to `item_hold` (no call of it in 84
    // hours): it and each single-transition tool it runs stay a worker's,
    // deferred (found with `tool_find`, run by name), at no core bytes.
    let held: HashSet<String> = held_to(every_tool(), &AssistantCaller::Worker { drafts_outward: false }).into_iter().map(|tool| tool.name).collect();
    for deferred in ["board_task_move", "board_task_renew", "board_task_complete", "board_task_fail", "board_task_block", "board_task_release", "board_task_unblock", "board_task_reopen", "board_task_cancel"] {
        assert!(held.contains(deferred) && !worker.contains(deferred), "`{deferred}` is a worker's, deferred");
    }
    for wanted in ["item_file", "thread_create", "outcome_propose", "board_task_create", "record_rows"] {
        assert!(hive.contains(wanted), "the Hive is listed {wanted}");
    }
    // Every tier is listed `thread_answer_peer`: a peer question is said in
    // a turn's note and wakes a thread (`runner`) for every thread that may
    // answer it, and an answer should never be a `tool_find` away.
    for (kind, list) in [("worker", &worker), ("writer", &writer), ("hive", &hive), ("home", &home), ("owner", &owner)] {
        assert!(list.contains("thread_answer_peer"), "{kind} is not listed thread_answer_peer");
    }
    for wanted in ["project_create", "discussion_create", "channel_send"] {
        assert!(home.contains(wanted), "Home is listed {wanted}");
    }
}

/// A worker under the tiered surface is listed `record_rows`, so it reads
/// the full body of the item it claimed (`id` + `view: "full"`) with no
/// `tool_find` or `tool_run`; one that looks with `tool_find` anyway, in a
/// family of the record's rows or none, is told it first (`core: true`)
/// for a read of items, asks, wakes or jobs, and never for a write or a
/// read of closed items (`items_closed`'s). No quota grows for it.
#[test]
fn a_tiered_worker_is_listed_record_rows_and_tool_find_points_reads_of_rows_at_it() {
    let worker = AssistantCaller::Worker { drafts_outward: false };
    assert_eq!(pill_proto::reads::read_core("record.rows"), Some(Core::Worker));
    assert!(listed("record_rows", &worker) && allowed("record_rows", &worker));
    let core = tiered(&worker);
    assert!(core.iter().any(|tool| tool.name == "record_rows"), "a tiered worker is listed record_rows");
    let rows = core.iter().find(|tool| tool.name == "record_rows").unwrap();
    let first = first_paragraph(&rows.description);
    for said in ["`items`", "full item body", "`id`", "`view: \"full\"`", "`asks`", "`outcomes`", "`notices`", "`wakes`", "`jobs`", "`threads`", "`projects`", "`roles`", "`rules`", "`routines`", "`channels`"] {
        assert!(first.contains(said), "{said:?}: {first}");
    }
    assert!(first.chars().count() <= TOOL_DESCRIPTION_CHARS && !first.contains('\n'), "{first}");
    let unlisted: Vec<ToolSpec> = held_to(every_tool(), &worker).into_iter().filter(|tool| !core.iter().any(|listed| listed.name == tool.name)).collect();
    let names = |found: &Value| -> Vec<(String, bool)> { found["matches"].as_array().unwrap().iter().map(|one| (one["name"].as_str().unwrap().to_owned(), one["core"] == json!(true))).collect() };
    for (query, family) in [
        ("read item body", None),
        ("item body", None),
        ("get item", None),
        ("open items", None),
        ("list open asks", None),
        ("list wakes", None),
        ("list jobs", None),
        ("read item body", Some("item")),
        ("read item body", Some("items")),
        ("list open asks", Some("asks")),
        ("list wakes", Some("wakes")),
        ("list jobs", Some("jobs")),
        // The family says the collection: a read alone reads it.
        ("read body", Some("item")),
        ("full body", Some("item")),
        ("show", Some("jobs")),
        ("check jobs", None),
        ("job status", None),
        ("find item", None),
        ("item description", None),
    ] {
        let found = pill_hub::tools::find(&unlisted, &core, query, family);
        let said = names(&found);
        assert_eq!(said.first(), Some(&("record_rows".to_owned(), true)), "`{query}` ({family:?}): {found}");
        assert!(found["note"].as_str().unwrap().contains("`core: true`"), "{found}");
    }
    // A write, or closed items: never `record_rows`, and closed items
    // are `items_closed`'s first.
    for query in [
        "close item",
        "file item",
        "withdraw ask",
        "schedule wake",
        "closed items",
        "read closed items",
        "list done tasks",
        "open a new thread",
        "open new item",
        "write the item spec",
        "start a full job",
        "file a task with the full spec",
        "read job log",
        "show job logs",
        "read thread transcript",
    ] {
        for family in [None, Some("item"), Some("asks"), Some("wakes"), Some("jobs")] {
            let found = pill_hub::tools::find(&unlisted, &core, query, family);
            assert!(!names(&found).iter().any(|(name, _)| name == "record_rows"), "`{query}` ({family:?}) finds record_rows: {found}");
        }
    }
    for query in ["closed items", "read closed items"] {
        let found = pill_hub::tools::find(&unlisted, &core, query, None);
        assert_eq!(names(&found).first().map(|(name, _)| name.as_str()), Some("items_closed"), "`{query}`: {found}");
    }
    // A family alone lists its own tools, never `record_rows`.
    for family in ["item", "asks", "wakes", "jobs"] {
        let found = pill_hub::tools::find(&unlisted, &core, "", Some(family));
        assert!(!names(&found).iter().any(|(name, _)| name == "record_rows"), "{family}: {found}");
    }
}

/// Under the full surface every caller is listed exactly what it was in
/// Phase 1, and never `tool_find` or `tool_run`.
#[test]
fn the_full_surface_lists_every_allowed_tool_as_before() {
    for (kind, caller, _) in callers() {
        let held = held_to(every_tool(), &caller);
        let list = listed_for(held.clone(), &caller, ToolSurface::Full);
        assert_eq!(list, held, "{kind}");
        assert!(!list.iter().any(|tool| META_TOOLS.contains(&tool.name.as_str())), "{kind}");
    }
}

/// Every name a core tier or `FLAT_ONLY` declares is a command or a read
/// threads are offered: none stale, none twice.
#[test]
fn every_declared_core_tool_is_one_threads_are_offered() {
    let all: HashSet<String> = every_tool().into_iter().map(|tool| tool.name).collect();
    let mut seen = HashSet::new();
    for (name, _) in pill_proto::command::COMMAND_CORE.iter().chain(pill_proto::reads::READ_CORE) {
        assert!(seen.insert(*name), "`{name}` is declared twice");
        assert!(all.contains(&pill_hub::tools::tool_name(name)), "`{name}` is declared core and is no tool");
    }
    // The tools a lazy harness is told first, in order, for each tier:
    // each a tool, once.
    for tier in [Core::Worker, Core::Hive, Core::Home] {
        let mut first = HashSet::new();
        for name in pill_proto::command::first_reached(tier) {
            assert!(first.insert(*name), "`{name}` is first reached twice ({tier:?})");
            assert!(all.contains(&pill_hub::tools::tool_name(name)), "`{name}` is first reached ({tier:?}) and is no tool");
        }
    }
    // The tool that marks a project's thread as its Hive for a lazy
    // opening: Hive core, the Hive's under both surfaces, never a worker's
    // (who is offered `thread_create` for its own helpers).
    let marker = pill_proto::command::HIVE_TIER_MARKER;
    let marker_tool = pill_hub::tools::tool_name(marker);
    assert!(all.contains(&marker_tool), "`{marker}` is no tool");
    assert_eq!(pill_proto::command::command_core(marker), Some(Core::Hive), "`{marker}` is Hive core");
    assert!(allowed(&marker_tool, &AssistantCaller::Hive) && listed(&marker_tool, &AssistantCaller::Hive), "the Hive is listed `{marker_tool}`");
    for worker in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }] {
        assert!(!allowed(&marker_tool, &worker), "a worker is offered `{marker_tool}`");
    }
    for surface in [ToolSurface::Full, ToolSurface::Tiered] {
        let hive = listed_for(held_to(every_tool(), &AssistantCaller::Hive), &AssistantCaller::Hive, surface);
        assert!(hive.iter().any(|tool| tool.name == marker_tool), "{surface:?}: the Hive's list lacks `{marker_tool}`");
        let worker = AssistantCaller::Worker { drafts_outward: true };
        let list = listed_for(held_to(every_tool(), &worker), &worker, surface);
        assert!(!list.iter().any(|tool| tool.name == marker_tool), "{surface:?}: a worker's list holds `{marker_tool}`");
    }
    for name in pill_proto::command::FLAT_ONLY {
        assert!(all.contains(&pill_hub::tools::tool_name(name)), "`{name}` is declared flat only and is no tool");
        assert!(pill_proto::command::command_core(name).is_none(), "`{name}` is flat only and core both");
    }
}

// ------------------------------------------------------------ a lazy opening

/// The bytes of a tool's input schema as the tool server serves it to a
/// lazy harness.
fn lazy_input(tool: &ToolSpec) -> usize {
    if tool.input.is_object() { bytes(&tool.input) } else { bytes(&json!({ "type": "object" })) }
}

/// The bytes of a tool's description inside its quotes in compact JSON, so
/// with its escapes (`desc=` in the `LAZY-SIZE` lines): a plain ASCII one of
/// this length takes the same room in what Pi registers.
fn described(tool: &ToolSpec) -> usize {
    bytes(&tool.description) - 2
}

/// The bytes of a tool's input schema as a lazy opening of a thread of
/// `tier` says it (`node::lazy_tools::said_schema`, said again here): a
/// Hive's slim (`pill_proto::command::lazy_slim`) when over
/// `LAZY_SLIM_OVER` and that is smaller; every other tier's, and any at
/// `LAZY_SLIM_OVER` or less, as served.
fn lazy_said(tool: &ToolSpec, tier: Core) -> usize {
    let served = lazy_input(tool);
    if tier != Core::Hive || served <= pill_proto::command::LAZY_SLIM_OVER {
        return served;
    }
    served.min(bytes(&pill_proto::command::lazy_slim(&tool.input)))
}

/// How early `node::lazy_tools::rank` says a tool's schema to a thread of
/// `tier` (said again here: the node is not a dependency of the hub):
/// `tool_find` and `tool_run` first, then the tier's first reached in
/// order, then the core lists and flat-only tools; Home never a project's
/// core. None: it stays lazy.
fn lazy_rank(name: &str, tier: Core) -> Option<(u8, usize)> {
    use pill_proto::command::{first_reached, COMMAND_CORE, FLAT_ONLY};
    use pill_proto::reads::READ_CORE;
    if let Some(at) = [TOOL_FIND, TOOL_RUN].iter().position(|meta| *meta == name) {
        return Some((0, at));
    }
    let named = |declared: &str| declared.replace('.', "_") == name;
    if let Some(at) = first_reached(tier).iter().position(|declared| named(declared)) {
        return Some((1, at));
    }
    let core = COMMAND_CORE.iter().chain(READ_CORE).find(|(declared, _)| named(declared)).map(|(_, core)| *core);
    let flat = FLAT_ONLY.iter().any(|declared| named(declared));
    let rank = match (tier, core) {
        (Core::Home, Some(Core::Home)) => 3,
        (Core::Home, _) if flat => 2,
        (Core::Home, _) => return None,
        (_, Some(Core::Worker)) => 2,
        _ if flat => 3,
        (_, Some(Core::Hive)) => 4,
        (_, Some(Core::Home)) => 5,
        (_, None) => return None,
    };
    Some((rank, 0))
}

/// `node::lazy_tools::TIERED_FILL_HEAD`, said again here.
const TIERED_FILL_HEAD: [&str; 7] = ["wiki_write", "wiki_verify", "items_closed", "wiki_split", "wiki_archive", "wiki_asset_list", "integration_exec"];

/// `node::lazy_tools::HOME_FILL`, said again here.
const HOME_FILL: [&str; 2] = ["integration_exec", "integration_catalog"];

/// How early `node::lazy_tools::note_rank` says it in an opening (said again
/// here, as [`lazy_rank`] is): on a tiered list a Hive's check-in tools just
/// before `HIVE_CHECK_IN_BEFORE`, in their order; any other as [`lazy_rank`];
/// and on a project's tiered list one that ranks none after all of those,
/// [`TIERED_FILL_HEAD`] in its order and then the rest; on Home's,
/// [`HOME_FILL`] alone.
fn lazy_note_rank(name: &str, tier: Core, tiered: bool) -> Option<(u8, usize, usize)> {
    let last = pill_proto::command::HIVE_CHECK_IN_FIRST_REACHED.len();
    lazy_ranked_alone(name, tier, tiered).or_else(|| {
        if tiered && tier == Core::Home {
            return HOME_FILL.iter().position(|head| *head == name).map(|at| (6, 0, at));
        }
        (tiered && matches!(tier, Core::Hive | Core::Worker)).then(|| match TIERED_FILL_HEAD.iter().position(|head| *head == name) {
            Some(at) => (6, 0, at),
            None => (7, 0, last),
        })
    })
}

/// [`lazy_note_rank`] without the fill: none for a tool no list ranks.
/// What an opening said before it, so what it may never evict.
fn lazy_ranked_alone(name: &str, tier: Core, tiered: bool) -> Option<(u8, usize, usize)> {
    use pill_proto::command::{HIVE_CHECK_IN_BEFORE, HIVE_CHECK_IN_FIRST_REACHED, HIVE_FIRST_REACHED};
    if tier == Core::Hive && tiered {
        if let Some(at) = HIVE_CHECK_IN_FIRST_REACHED.iter().position(|declared| pill_hub::tools::tool_name(declared) == name) {
            return Some((1, HIVE_FIRST_REACHED.iter().position(|declared| *declared == HIVE_CHECK_IN_BEFORE).unwrap(), at));
        }
    }
    lazy_rank(name, tier).map(|(rank, at)| (rank, at, HIVE_CHECK_IN_FIRST_REACHED.len()))
}

/// The tier `node::lazy_tools::tier` reads from a project thread's list:
/// the Hive's when it is offered `HIVE_TIER_MARKER`, else a worker's.
fn lazy_tier(in_project: bool, list: &[ToolSpec]) -> Core {
    let marker = pill_hub::tools::tool_name(pill_proto::command::HIVE_TIER_MARKER);
    if !in_project {
        Core::Home
    } else if list.iter().any(|tool| tool.name == marker) {
        Core::Hive
    } else {
        Core::Worker
    }
}

/// What `node::lazy_tools::note` says of a list: each ranked schema under
/// the per-tool cap as it is said ([`lazy_said`]: a Hive's large one slim), by
/// rank, then size, then place in the list, each taken while it fits the
/// budget and passed over when it does not (the next still tried); never
/// one the tier's opening leaves lazy (`pill_proto::command::note_lazy_for`).
/// The names said, in that order, and the bytes they take.
fn lazy_opening(list: &[ToolSpec], tier: Core) -> (Vec<String>, usize) {
    lazy_opening_by(list, tier, lazy_note_rank)
}

type LazyNoteRank = fn(&str, Core, bool) -> Option<(u8, usize, usize)>;

/// [`lazy_opening`], each tool ranked by `rank`.
fn lazy_opening_by(list: &[ToolSpec], tier: Core, rank: LazyNoteRank) -> (Vec<String>, usize) {
    let stays_lazy: Vec<String> = pill_proto::command::note_lazy_for(tier, list.iter().map(|tool| tool.name.as_str())).iter().map(|name| pill_hub::tools::tool_name(name)).collect();
    let tiered = list.iter().any(|tool| tool.name == TOOL_FIND);
    let mut ranked = Vec::new();
    for (at, tool) in list.iter().enumerate() {
        if stays_lazy.contains(&tool.name) {
            continue;
        }
        let Some(rank) = rank(&tool.name, tier, tiered) else { continue };
        let size = lazy_said(tool, tier);
        if size <= LAZY_PER_TOOL_MAX {
            ranked.push((rank, size, at, tool.name.as_str()));
        }
    }
    ranked.sort();
    let (mut used, mut said) = (0usize, Vec::new());
    for (_, size, _, name) in ranked {
        if used + size > LAZY_BUDGET {
            continue;
        }
        used += size;
        said.push(name.to_owned());
    }
    (said, used)
}

/// What a lazy opening tells a Hive at least on the full surface: golden
/// (Hill-Climb 13A-1), every tool it said through `board_post` before
/// `HIVE_FIRST_REACHED` put the board first. Edited only on purpose; never
/// a tool taken out.
const HIVE_FULL: &[&str] = &["thread_register", "thread_create", "thread_send", "consult_model", "threads_index", "record_rows", "wiki_read", "item_claim", "item_close", "wiki_index", "item_renew", "board_read", "board_post"];

/// With the hub's own schemas, under the full surface and the tiered one
/// alike, every tool a tier reaches for first is small enough to be said
/// (under the per-tool cap), and the opening a lazy harness is told (as
/// `node::lazy_tools::note` packs it) holds each tier's everyday tools: a
/// thread outside every project how to start, tell and find a helper and
/// ask a second opinion, and never a project's items, board or wiki; a
/// project's Hive its helpers beside the board and items it coordinates
/// with, `item_file` (trimmed) and `job_start` too where the tiered list
/// leaves room, and never what its opening leaves lazy; a worker its everyday tools, as before.
#[test]
fn lazy_first_reached_fit_the_opening() {
    type Case = (&'static str, Core, AssistantCaller, ToolSurface, &'static [&'static str]);
    // `files_read_from_node` is the last taken, with 57 B left (2027-01-01):
    // growth past that in any schema said before it drops it, and fails here.
    // Trim on purpose or re-weigh `HOME_FIRST_REACHED`, never bump a constant.
    const HOME_FULL: &[&str] = &["thread_create", "thread_send", "consult_model", "threads_index", "thread_register", "record_rows", "recall_ask", "channel_send", "files_read_from_node"];
    const HOME_TIERED: &[&str] = &["tool_find", "tool_run", "thread_create", "thread_send", "record_rows", "channel_send", "discussion_create"];
    // Golden: what a tiered Hive's opening says (Hill-Climb 17B took the
    // outward edits out, `HIVE_NOTE_LAZY`, and put `job_start` in; 5B put
    // `item_hold` in; 31A took `item_stuck` and `outcome_propose` out);
    // `HIVE_FULL` is the full surface's. Edited only on purpose.
    // Headroom (`LAZY-TRACE`, 2027-01-02): tiered, 17 tools in 14,345 B
    // (2,039 B left), `job_start` (slim, 1,628 B) the last taken, so growth
    // past 2,039 B evicts `job_start` and fails here at once; full, 22 in
    // 16,035 B (349 B left), every one of `HIVE_FULL` among them, but the six
    // after `wiki_index` are outside it, so growth past 349 B evicts
    // one of them unseen (as `job_output`, 871 B, was by `thread_create`'s
    // `worktree`: 855 B were left where it is tried), and
    // `HIVE_PREFIX_SPARE` is the first to fail (past 1,089 B). Either way
    // re-weigh `HIVE_FIRST_REACHED` or trim on purpose, never bump a
    // constant to pass.
    const HIVE_TIERED: &[&str] = &[
        "tool_find", "tool_run", "thread_create", "thread_send", "record_rows", "wiki_read", "item_claim", "item_close", "item_renew", "board_read", "board_post", "board_reply", "thread_ask_peer",
        "thread_answer_peer", "item_hold",
        // Said slim (1.3 KB and 1.6 KB), beside every one of them.
        "item_file", "job_start",
    ];
    const WORKER_FULL: &[&str] = &["thread_register", "wiki_read", "record_rows", "recall_ask", "board_read", "item_claim", "item_close", "board_post", "board_reply"];
    // Listed its core alone: `thread_register` and `recall_ask` are run
    // through `tool_run`, so never said; `record_rows` (core, to read the
    // full body of the item it claimed) is said third, as it is reached.
    const WORKER_TIERED: &[&str] = &["tool_find", "tool_run", "wiki_read", "record_rows", "board_read", "item_claim", "item_close", "board_post", "board_reply", "item_renew"];
    let worker = AssistantCaller::Worker { drafts_outward: false };
    let cases: Vec<Case> = vec![
        ("home", Core::Home, AssistantCaller::Work, ToolSurface::Full, HOME_FULL),
        ("home", Core::Home, AssistantCaller::Work, ToolSurface::Tiered, HOME_TIERED),
        ("owner", Core::Home, AssistantCaller::Owner, ToolSurface::Full, HOME_FULL),
        ("owner", Core::Home, AssistantCaller::Owner, ToolSurface::Tiered, HOME_TIERED),
        ("hive", Core::Hive, AssistantCaller::Hive, ToolSurface::Full, HIVE_FULL),
        ("hive", Core::Hive, AssistantCaller::Hive, ToolSurface::Tiered, HIVE_TIERED),
        ("worker", Core::Worker, worker.clone(), ToolSurface::Full, WORKER_FULL),
        ("worker", Core::Worker, worker, ToolSurface::Tiered, WORKER_TIERED),
    ];
    for (kind, tier, caller, surface, wanted) in cases {
        let list = listed_for(held_to(every_tool(), &caller), &caller, surface);
        // The tier the node reads from the turn and this list.
        assert_eq!(lazy_tier(tier != Core::Home, &list), tier, "{kind} {surface:?}");
        // Every first reached one listed is under the per-tool cap.
        for name in pill_proto::command::first_reached(tier) {
            let name = pill_hub::tools::tool_name(name);
            let Some(tool) = list.iter().find(|tool| tool.name == name) else { continue };
            let size = lazy_input(tool);
            eprintln!("LAZY {kind} {surface:?}: {name} {size} B");
            assert!(size <= LAZY_PER_TOOL_MAX, "{kind} {surface:?}: `{name}` is {size} B, over the {LAZY_PER_TOOL_MAX} B one schema may take");
        }
        for tool in list.iter().filter(|tool| lazy_rank(&tool.name, tier).is_some()) {
            eprintln!("LAZY-SIZE {kind} {surface:?}: {} {} said {} desc={}", tool.name, lazy_input(tool), lazy_said(tool, tier), described(tool));
        }
        let (said, used) = lazy_opening(&list, tier);
        eprintln!("LAZY {kind} {surface:?}: {used} B of {LAZY_BUDGET}: {}", said.join(", "));
        let trace: Vec<String> = said.iter().map(|name| format!("{name} {}", lazy_said(list.iter().find(|tool| &tool.name == name).unwrap(), tier))).collect();
        eprintln!("LAZY-TRACE {kind} {surface:?}: {} tools, {used} B: {}", said.len(), trace.join(", "));
        assert!(used <= LAZY_BUDGET, "{kind} {surface:?}: {used}");
        for name in wanted {
            assert!(said.iter().any(|said| said == name), "{kind} {surface:?}: `{name}` is not said in {used} B: {}", said.join(", "));
        }
        // What the tier's opening leaves lazy: listed, and never said.
        for name in pill_proto::command::note_lazy(tier) {
            let name = pill_hub::tools::tool_name(name);
            assert!(list.iter().any(|tool| tool.name == name), "{kind} {surface:?}: `{name}` is left lazy and is not listed");
            assert!(!said.contains(&name), "{kind} {surface:?}: `{name}` is said: {}", said.join(", "));
        }
        // Outside every project, never a project's items, board or wiki.
        if tier == Core::Home {
            for name in &said {
                assert!(!["item_", "board_", "wiki_"].iter().any(|prefix| name.starts_with(prefix)), "{kind} {surface:?} is told `{name}`");
            }
        }
    }
}

/// Hill-Climb 25A and 31A: a Hive's check-in, listed `CHECK_IN_LISTED` on the
/// tiered surface, is told the schemas of the two it reads first
/// (`HIVE_CHECK_IN_FIRST_REACHED`), each whole, within the budget: they take
/// the room `job_start` is given in any other Hive's opening, and every
/// other tool that one says is still said. So too with a command-line
/// integration or in a cloud sandbox. On the full surface, where every Hive
/// is listed them, they stay lazy.
///
/// What room is left (1,257 B after 15,127 B, 2027-01-02) goes to its
/// unranked tools (`node::lazy_tools::note_rank`): with a command-line
/// integration, `integration_exec` first (799 B as a check-in is served it,
/// without `CHECK_IN_CLI_OMITTED`), whole, then `integration_catalog` (88 B)
/// and `hold_release` (118 B), which leaves 252 B, 16 B too few for
/// `outcome_hand_over`, and too few for a cloud sandbox's preview and file
/// tools; with none, the smallest of its own. Growth past those 252 B drops
/// `hold_release`, past 458 B `integration_exec`, and fails here: trim on
/// purpose, never bump a constant.
#[test]
fn a_check_ins_opening_says_its_ledger_state_and_integration_exec_whole() {
    use pill_proto::command::{HIVE_CHECK_IN_BEFORE, HIVE_CHECK_IN_FIRST_REACHED, HIVE_FIRST_REACHED, HIVE_NOTE_LAZY};
    let pair: Vec<String> = HIVE_CHECK_IN_FIRST_REACHED.iter().map(|name| pill_hub::tools::tool_name(name)).collect();
    assert_eq!(pair, ["project_set_check_in_ledger", "project_check_in_state"]);
    assert!(CHECK_IN_LISTED.contains(&"outcome_hand_over"), "left lazy, and still listed");
    // Drift: each is one a check-in is listed, and ranked nowhere else.
    for (declared, name) in HIVE_CHECK_IN_FIRST_REACHED.iter().zip(&pair) {
        assert!(CHECK_IN_LISTED.contains(&name.as_str()), "`{name}` is not listed to a check-in");
        assert!(!HIVE_FIRST_REACHED.contains(declared) && !HIVE_NOTE_LAZY.contains(declared), "`{declared}` is ranked twice, or left lazy");
        assert_eq!(lazy_rank(name, Core::Hive), None, "`{name}` is ranked for every opening");
    }
    assert!(HIVE_FIRST_REACHED.contains(&HIVE_CHECK_IN_BEFORE));

    let hive = AssistantCaller::Hive;
    let (plain, _) = lazy_opening(&tiered(&hive), Core::Hive);
    assert!(plain.iter().any(|name| name == "job_start") && !plain.iter().any(|name| pair.contains(name)), "{plain:?}");
    let mut wanted: Vec<String> = plain.into_iter().filter(|name| name != "job_start").collect();
    // Where `HIVE_CHECK_IN_BEFORE`, itself left lazy, is ranked: before the
    // first tool said that is ranked after it.
    let place = lazy_rank(&pill_hub::tools::tool_name(HIVE_CHECK_IN_BEFORE), Core::Hive);
    let before = wanted.iter().position(|name| lazy_rank(name, Core::Hive) > place).unwrap();
    wanted.splice(before..before, pair.iter().cloned());

    let (alone, with_cli): (&[&str], &[&str]) = (&["hold_release", "outcome_hand_over", "thread_member_messages"], &["integration_exec", "integration_catalog", "hold_release"]);
    for (kind, promoted, runs_a_cli) in [
        ("check-in", CHECK_IN_LISTED.to_vec(), false),
        ("check-in with a CLI integration", [CHECK_IN_LISTED, CLI_INTEGRATIONS_LISTED].concat(), true),
        ("check-in in a cloud sandbox with a CLI integration", [CHECK_IN_LISTED, CLI_INTEGRATIONS_LISTED, &[SANDBOX_PREVIEW], SANDBOX_FILES_LISTED].concat(), true),
    ] {
        let listing = Listing { promoted, omitted: if runs_a_cli { CHECK_IN_CLI_OMITTED } else { &[] }, ..Listing::default() };
        let list = listed_for_as(held_with_sandboxes(&hive), &hive, ToolSurface::Tiered, &listing);
        assert!(listing.promoted.iter().all(|name| list.iter().any(|tool| tool.name == *name)), "{kind}: one promoted is not listed");
        assert_eq!(lazy_tier(true, &list), Core::Hive);
        for tool in list.iter().filter(|tool| CHECK_IN_LISTED.contains(&tool.name.as_str())) {
            eprintln!("LAZY-SIZE {kind}: {} {} said {} desc={}", tool.name, lazy_input(tool), lazy_said(tool, Core::Hive), described(tool));
        }
        let (said, used) = lazy_opening(&list, Core::Hive);
        eprintln!("LAZY {kind}: {} tools, {used} B of {LAZY_BUDGET}: {}", said.len(), said.join(", "));
        let fill = if runs_a_cli { with_cli } else { alone };
        let wanted: Vec<&str> = wanted.iter().map(String::as_str).chain(fill.iter().copied()).collect();
        // Last, and by a couple of bytes: said or not, as any schema moves.
        let held = if runs_a_cli { said.strip_suffix(&["outcome_hand_over".to_owned()]).unwrap_or(&said) } else { &said[..] };
        assert_eq!(held, wanted, "{kind}: {used} B");
        assert!(used <= LAZY_BUDGET, "{kind}: {used}");
        // Said, and whole: never slimmed.
        for name in pair.iter().map(String::as_str).chain(runs_a_cli.then_some("integration_exec")) {
            assert!(said.iter().any(|said| said == name), "{kind}: `{name}` is not said in {used} B: {}", said.join(", "));
            let tool = list.iter().find(|tool| tool.name == name).unwrap();
            assert_eq!(lazy_said(tool, Core::Hive), lazy_input(tool), "{kind}: `{name}` is said whole");
        }
    }

    let full = listed_for_with(held_to(every_tool(), &hive), &hive, ToolSurface::Full, CHECK_IN_LISTED);
    assert!(pair.iter().all(|name| full.iter().any(|tool| tool.name == *name)), "every Hive holds them there");
    let (said, _) = lazy_opening(&full, Core::Hive);
    assert!(!said.iter().any(|name| pair.contains(name)), "{said:?}");
}

/// Hill-Climb 26A+27: a project's tiered opening fills the room its ranked
/// tools leave with the others it is listed (`node::lazy_tools::note_rank`),
/// in the hub's own schemas: every ranked one is said first and as before, so
/// none is ever evicted. A wiki review is told the wiki's writes it used to
/// read schema files for; a Hive and a worker that may run a command-line
/// integration, the two tools that run one, `integration_exec` first, so in a
/// cloud sandbox too. A Hive or a worker listed its core alone has nothing to
/// fill with, and is told what it was.
#[test]
fn a_tiered_project_opening_fills_its_spare_room_and_evicts_nothing() {
    let hive = AssistantCaller::Hive;
    let worker = AssistantCaller::Worker { drafts_outward: false };
    let writer = AssistantCaller::Worker { drafts_outward: true };
    let with = |caller: &AssistantCaller, promoted: &[&[&'static str]]| {
        let promoted = promoted.concat();
        let omitted = if promoted.contains(&CLI_INTEGRATIONS_LISTED[0]) { cli_omitted(caller, false) } else { &[] };
        let listing = Listing { promoted, omitted, ..Listing::default() };
        let list = listed_for_as(held_with_sandboxes(caller), caller, ToolSurface::Tiered, &listing);
        assert!(listing.promoted.iter().all(|name| list.iter().any(|tool| tool.name == *name)), "one promoted is not listed: {:?}", listing.promoted);
        list
    };
    let review = |in_sandbox: bool| {
        let mut held = held_with_sandboxes(&hive);
        held.retain(|tool| !WIKI_REVIEW_HELD.contains(&tool.name.as_str()));
        listed_for_as(held, &hive, ToolSurface::Tiered, &Listing::wiki_review(in_sandbox))
    };
    // What each says beyond its ranked tools, in order (none: only that it
    // evicts nothing, as which of the owner's file tools fit moves with
    // every schema).
    type Case = (&'static str, Core, Vec<ToolSpec>, Option<&'static [&'static str]>);
    const RUNS_A_CLI: &[&str] = &["integration_exec", "integration_catalog"];
    // What a thread in a cloud sandbox is listed besides, as the hub's
    // `listing_for` promotes it.
    let sandbox = [&[SANDBOX_PREVIEW][..], SANDBOX_FILES_LISTED].concat();
    let cases: Vec<Case> = vec![
        ("hive", Core::Hive, with(&hive, &[]), Some(&[])),
        ("worker", Core::Worker, with(&worker, &[]), Some(&[])),
        ("writer", Core::Worker, with(&writer, &[]), Some(&[])),
        ("hive with a CLI integration", Core::Hive, with(&hive, &[CLI_INTEGRATIONS_LISTED]), Some(RUNS_A_CLI)),
        ("worker with a CLI integration", Core::Worker, with(&worker, &[CLI_INTEGRATIONS_LISTED]), Some(RUNS_A_CLI)),
        // Its channel tools leave no room for `integration_exec`.
        ("writer with a CLI integration", Core::Worker, with(&writer, &[CLI_INTEGRATIONS_LISTED]), Some(&RUNS_A_CLI[1..])),
        ("hive in a cloud sandbox", Core::Hive, with(&hive, &[&sandbox]), None),
        ("hive in a cloud sandbox with a CLI integration", Core::Hive, with(&hive, &[CLI_INTEGRATIONS_LISTED, &sandbox]), None),
        ("worker in a cloud sandbox", Core::Worker, with(&worker, &[&sandbox]), None),
        ("worker in a cloud sandbox with a CLI integration", Core::Worker, with(&worker, &[CLI_INTEGRATIONS_LISTED, &sandbox]), None),
        ("wiki review", Core::Worker, review(false), None),
        ("wiki review in a cloud sandbox", Core::Worker, review(true), None),
    ];
    for (kind, tier, list, wanted) in cases {
        assert_eq!(lazy_tier(true, &list), tier, "{kind}");
        let (before, was) = lazy_opening_by(&list, tier, lazy_ranked_alone);
        let (said, used) = lazy_opening(&list, tier);
        let fill = said.strip_prefix(before.as_slice()).unwrap_or_else(|| panic!("{kind}: a ranked tool is evicted or moved: {before:?} then {said:?}"));
        eprintln!("LAZY-FILL {kind}: {} tools in {was} B, then {} in {used} B of {LAZY_BUDGET}: {}", before.len(), said.len(), fill.join(", "));
        assert!(used <= LAZY_BUDGET, "{kind}: {used}");
        if let Some(wanted) = wanted {
            assert_eq!(fill, wanted, "{kind}: {used} B");
        }
        if kind.ends_with("in a cloud sandbox with a CLI integration") {
            assert!(fill.iter().any(|name| name == "integration_exec"), "{kind}: {fill:?}");
        }
        if kind.starts_with("wiki review") {
            // All it is listed of them (each but `integration_exec`, which it
            // never is), first and in their order; how many of the rest fit
            // is left open, as few bytes are.
            let head: Vec<String> = TIERED_FILL_HEAD.iter().filter(|head| list.iter().any(|tool| tool.name == **head)).map(|head| (*head).to_owned()).collect();
            assert_eq!(head, TIERED_FILL_HEAD[..6], "{kind}");
            assert!(fill.starts_with(&head), "{kind}: {fill:?}");
        }
    }

    // Every full surface's is as it was, with the two tools listed too, and
    // so is a contact's, who holds neither.
    for (kind, caller, _) in callers() {
        let tier = match caller {
            AssistantCaller::Hive => Core::Hive,
            AssistantCaller::Worker { .. } => Core::Worker,
            _ => Core::Home,
        };
        for surface in [ToolSurface::Full, ToolSurface::Tiered] {
            if kind != "contact" && matches!(surface, ToolSurface::Tiered) {
                continue;
            }
            let list = listed_for_with(held_to(every_tool(), &caller), &caller, surface, CLI_INTEGRATIONS_LISTED);
            assert_eq!(lazy_opening(&list, tier), lazy_opening_by(&list, tier, lazy_ranked_alone), "{kind} {surface:?}");
        }
    }
}

/// Hill-Climb 32A: a tiered opening outside every project (Home's, the
/// owner's assistant's) leaves `HOME_NOTE_LAZY` lazy, and with the room says
/// every ranked tool it is listed, the owner's `assistant_a2a_reply` among
/// them, then the two that run a command-line integration, whole
/// ([`HOME_FILL`]) and nothing else unranked. At least [`HOME_SPARE`] is left
/// for the schemas said to grow in: past it re-weigh `HOME_NOTE_LAZY` or
/// trim on purpose, never bump a constant. Pi's bare tools are as they were.
#[test]
fn a_tiered_home_opening_says_its_replies_and_cli_tools_and_leaves_room() {
    use pill_proto::command::{note_lazy, HOME_NOTE_LAZY, LAZY_SLIM_OVER};
    const HOME_SPARE: usize = 512;
    const A2A_REPLY: &str = "assistant_a2a_reply";
    assert_eq!((LAZY_BUDGET, LAZY_PER_TOOL_MAX, PI_EAGER_BUDGET, LAZY_SLIM_OVER), (16_384, 6_144, 12_288, 2_048), "no budget moved");
    assert_eq!(note_lazy(Core::Home), HOME_NOTE_LAZY);
    assert!(!HOME_NOTE_LAZY.contains(&"ask.raise"), "how Home reaches its person is said");
    assert!(!HOME_FILL.iter().any(|name| ["item_", "board_", "wiki_"].iter().any(|prefix| name.starts_with(prefix))), "{HOME_FILL:?}");
    for (kind, caller) in [("home", AssistantCaller::Work), ("owner", AssistantCaller::Owner)] {
        let owner = kind == "owner";
        let plain = tiered(&caller);
        assert!(cli_omitted(&caller, false).is_empty(), "{kind} is listed the two with every field");
        let list = listed_for_with(held_to(every_tool(), &caller), &caller, ToolSurface::Tiered, CLI_INTEGRATIONS_LISTED);
        let (ranked, was) = lazy_opening_by(&list, Core::Home, lazy_ranked_alone);
        let (said, used) = lazy_opening(&list, Core::Home);
        let trace: Vec<String> = said.iter().map(|name| format!("{name} {}", lazy_said(list.iter().find(|tool| &tool.name == name).unwrap(), Core::Home))).collect();
        eprintln!("LAZY-TRACE {kind} Tiered with a CLI integration: {} tools, {used} B ({was} B before the fill): {}", said.len(), trace.join(", "));
        // Listed without them, it says all it ranks.
        assert_eq!(lazy_opening(&plain, Core::Home), (ranked.clone(), was), "{kind}");
        // The ranked ones first and as they were, then these two alone.
        assert_eq!(said.strip_prefix(ranked.as_slice()), Some(&HOME_FILL.map(str::to_owned)[..]), "{kind}: {used} B: {said:?}");
        for name in HOME_FILL {
            let tool = list.iter().find(|tool| tool.name == name).unwrap();
            assert_eq!(lazy_said(tool, Core::Home), lazy_input(tool), "{kind}: `{name}` is said whole");
        }
        // Every ranked tool but those left lazy is said: none is evicted.
        let lazy: Vec<String> = HOME_NOTE_LAZY.iter().map(|name| pill_hub::tools::tool_name(name)).collect();
        for tool in list.iter().filter(|tool| lazy_rank(&tool.name, Core::Home).is_some()) {
            assert_ne!(said.contains(&tool.name), lazy.contains(&tool.name), "{kind}: `{}` in {used} B: {said:?}", tool.name);
        }
        for name in &lazy {
            assert!(list.iter().any(|tool| &tool.name == name), "{kind}: `{name}` is left lazy and is not listed");
        }
        assert_eq!(ranked.iter().any(|name| name == A2A_REPLY), owner, "{kind}: {ranked:?}");
        assert!(used <= LAZY_BUDGET - HOME_SPARE, "{kind}: {used} B leave under {HOME_SPARE} of {LAZY_BUDGET}");

        // Pi reads none of this: the same bare tools, in the same order, with
        // the two listed as without, those an opening leaves lazy among them.
        let (eager, size) = pi_eager(&plain, Core::Home);
        eprintln!("PI {kind} Tiered: {size} B: {}", eager.join(", "));
        assert_eq!(pi_eager(&list, Core::Home), (eager.clone(), size), "{kind}: Pi");
        assert_eq!(eager, ["thread_send", "record_rows", "channel_send", "project_create", "discussion_create", "channel_unsend", "channel_edit", "channel_react"], "{kind}: Pi");
    }
}

/// A contact's conversation is outside every project too, with its few
/// tools listed whole on either surface. Never offered
/// [`HOME_MARKER`](pill_proto::command::HOME_MARKER), which Home and the
/// owner's assistant always are, it is told every ranked tool it is listed,
/// its outward edits among them: none is evicted, and [`CONTACT_SPARE`] is
/// left for their schemas to grow in, a trusted one's the largest: it is
/// offered its helpers' tools too. Past it trim on purpose, never bump a
/// constant.
#[test]
fn a_contacts_opening_says_all_it_ranks_with_its_outward_edits() {
    const CONTACT_SPARE: usize = 2_048;
    let marker = pill_hub::tools::tool_name(pill_proto::command::HOME_MARKER);
    let (_, caller, quota) = callers().into_iter().find(|(kind, ..)| *kind == "contact").unwrap();
    assert!(quota.is_none(), "listed whole");
    let AssistantCaller::Contact(plain) = caller else { panic!("a contact's") };
    let trusted = ContactCaller { tier: pill_proto::Tier::Trusted, cards: true, ..plain };
    assert!(trusted.trusted_subagents() && !plain.trusted_subagents());
    for surface in [ToolSurface::Full, ToolSurface::Tiered] {
        for outside in [AssistantCaller::Work, AssistantCaller::Owner] {
            let list = listed_for(held_to(every_tool(), &outside), &outside, surface);
            assert!(list.iter().any(|tool| tool.name == marker), "{outside:?} {surface:?} reads as a contact");
        }
        for (kind, contact, helpers) in [("contact", plain, &[] as &[&str]), ("trusted contact", trusted, &["thread_create", "thread_send", "consult_model"])] {
            let caller = AssistantCaller::Contact(contact);
            let list = listed_for(held_to(every_tool(), &caller), &caller, surface);
            assert!(!list.iter().any(|tool| tool.name == marker), "{kind} {surface:?}: reads as Home");
            assert_eq!(lazy_tier(false, &list), Core::Home, "{kind} {surface:?}");
            let (said, used) = lazy_opening(&list, Core::Home);
            let trace: Vec<String> = said.iter().map(|name| format!("{name} {}", lazy_said(list.iter().find(|tool| &tool.name == name).unwrap(), Core::Home))).collect();
            eprintln!("LAZY-TRACE {kind} {surface:?}: {} tools, {used} B: {}", said.len(), trace.join(", "));
            for tool in list.iter().filter(|tool| lazy_rank(&tool.name, Core::Home).is_some()) {
                assert!(said.contains(&tool.name), "{kind} {surface:?}: `{}` is not said in {used} B: {said:?}", tool.name);
            }
            for name in ["channel_send", "channel_react", "channel_edit", "channel_unsend"].into_iter().chain(helpers.iter().copied()) {
                assert!(said.iter().any(|said| said == name), "{kind} {surface:?}: `{name}`: {said:?}");
            }
            for name in &said {
                assert!(!["item_", "board_", "wiki_"].iter().any(|prefix| name.starts_with(prefix)), "{kind} {surface:?} is told `{name}`");
            }
            assert!(used <= LAZY_BUDGET - CONTACT_SPARE, "{kind} {surface:?}: {used} B leave under {CONTACT_SPARE} of {LAZY_BUDGET}");
        }
    }
}

/// The tools a Hive coordinates by: its handoffs, merge posts and
/// decisions (`board_post`, `board_reply`), the tasks it files
/// (`item_file`) and the owner's decisions it asks for (`ask_raise`).
const HIVE_ALWAYS_FIRST_REACHED: &[&str] = &["board.post", "board.reply", "item.file", "ask.raise"];

/// What the Hive's first reached tools through the last of [`HIVE_FULL`]
/// leave of [`LAZY_BUDGET`] on the full surface, at least: without it, a few
/// more words in any of them would drop one of those from the opening.
const HIVE_PREFIX_SPARE: usize = 1_024;

/// A ratchet on the Hive's first reached tools: whatever else grows or is
/// demoted, the tools it coordinates by stay in `HIVE_FIRST_REACHED`, each
/// listed to the Hive under both surfaces and under the per-tool cap (so a
/// lazy harness may be told it; `ask_raise` is left lazy, `HIVE_NOTE_LAZY`),
/// and `board_post` is said in both of its openings, ranked, as `board_reply`
/// is, ahead of the large `item_file` and `ask_raise`. On the full one,
/// [`HIVE_PREFIX_SPARE`] is left after the last of [`HIVE_FULL`].
#[test]
fn a_hive_always_reaches_its_board_items_and_asks_first() {
    let first = pill_proto::command::first_reached(Core::Hive);
    for name in HIVE_ALWAYS_FIRST_REACHED {
        assert!(first.contains(name), "`{name}` is not in the Hive's first reached: {first:?}");
    }
    let at = |name: &str| first.iter().position(|declared| *declared == name).unwrap();
    for board in ["board.post", "board.reply"] {
        for large in ["item.file", "ask.raise"] {
            assert!(at(board) < at(large), "`{board}` is ranked after `{large}`");
        }
    }
    let caller = AssistantCaller::Hive;
    for surface in [ToolSurface::Full, ToolSurface::Tiered] {
        let list = listed_for(held_to(every_tool(), &caller), &caller, surface);
        for name in HIVE_ALWAYS_FIRST_REACHED {
            let name = pill_hub::tools::tool_name(name);
            let tool = list.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{surface:?}: the Hive is not listed `{name}`"));
            let size = lazy_input(tool);
            assert!(size <= LAZY_PER_TOOL_MAX, "{surface:?}: `{name}` is {size} B, over the {LAZY_PER_TOOL_MAX} B one schema may take");
        }
        let (said, used) = lazy_opening(&list, Core::Hive);
        assert!(said.iter().any(|said| said == "board_post"), "{surface:?}: `board_post` is not said in {used} B: {}", said.join(", "));
        // The full surface: the schemas said up to the last of `HIVE_FULL`
        // and with it, as they are said, leave room to grow.
        if matches!(surface, ToolSurface::Full) {
            let last = HIVE_FULL.iter().map(|name| first.iter().position(|declared| pill_hub::tools::tool_name(declared) == *name).unwrap_or_else(|| panic!("`{name}` is not first reached"))).max().unwrap();
            let prefix: Vec<String> = first[..=last].iter().map(|name| pill_hub::tools::tool_name(name)).collect();
            let used: usize = prefix
                .iter()
                .map(|name| lazy_said(list.iter().find(|tool| tool.name == *name).unwrap_or_else(|| panic!("the Hive is not listed `{name}`")), Core::Hive))
                .sum();
            let spare = LAZY_BUDGET.saturating_sub(used);
            eprintln!("LAZY hive Full prefix through {}: {used} B of {LAZY_BUDGET} ({spare} B spare)", prefix[last]);
            assert!(
                spare >= HIVE_PREFIX_SPARE,
                "the Hive's first {} tools, through `{}`, take {used} B of {LAZY_BUDGET}: {spare} B spare, under {HIVE_PREFIX_SPARE} B. Shorten a field's words in one of them",
                prefix.len(),
                prefix[last],
            );
        }
    }
}

// ------------------------------------------------------------ Pi's bare tools

/// What Pi never registers by their bare names (`node::lazy_tools`'s
/// `PI_HUB_META` and `PI_EAGER_SKIP`, said again here: the node is not a
/// dependency of the hub).
const PI_HUB_META: [&str; 2] = [TOOL_FIND, TOOL_RUN];
const PI_EAGER_SKIP: [&str; 2] = ["thread_create", "item_file"];

/// A tool's bytes as Pi registers it: name, description and input schema.
fn pi_registered(tool: &ToolSpec) -> usize {
    let input = if tool.input.is_object() { tool.input.clone() } else { json!({ "type": "object" }) };
    bytes(&json!({ "name": tool.name, "description": tool.description, "inputSchema": input }))
}

/// How early `node::lazy_tools::pi_rank` gives Pi a tool: in a project
/// Pi's own first (`PI_FIRST_REACHED`), then as [`lazy_rank`].
fn pi_rank(name: &str, tier: Core) -> Option<(u8, usize)> {
    let own = pill_proto::command::PI_FIRST_REACHED.iter().position(|declared| pill_hub::tools::tool_name(declared) == name);
    own.filter(|_| tier != Core::Home).map(|at| (0, at)).or_else(|| lazy_rank(name, tier))
}

/// What `node::lazy_tools::pi_eager_tools` picks of a list, less the hub's
/// meta-tools and [`PI_EAGER_SKIP`]: by rank, then size, each under the
/// per-tool cap taken while it fits the budget and passed over when it does
/// not, up to the most tools. The names, in that order, and the bytes they
/// take.
fn pi_eager(list: &[ToolSpec], tier: Core) -> (Vec<String>, usize) {
    let mut ranked: Vec<((u8, usize), usize, &str)> = Vec::new();
    for tool in list {
        if PI_HUB_META.contains(&tool.name.as_str()) || PI_EAGER_SKIP.contains(&tool.name.as_str()) {
            continue;
        }
        let Some(rank) = pi_rank(&tool.name, tier) else { continue };
        let size = pi_registered(tool);
        if size <= PI_EAGER_PER_TOOL_MAX {
            ranked.push((rank, size, tool.name.as_str()));
        }
    }
    ranked.sort();
    let (mut used, mut out) = (0usize, Vec::new());
    for (_, size, name) in ranked {
        if out.len() >= PI_EAGER_MAX_TOOLS {
            break;
        }
        if used + size > PI_EAGER_BUDGET {
            continue;
        }
        used += size;
        out.push(name.to_owned());
    }
    (out, used)
}

/// With the hub's own schemas, Pi keeps bare the tools a Hive coordinates by
/// and the ones a thread outside every project talks with on the tiered
/// surface, and the ones a worker works by on the full one (its tiered list
/// is short enough to be registered whole). `thread_create` ranks ahead of
/// them and is never picked ([`PI_EAGER_SKIP`]), so the same holds however
/// short it gets.
///
/// `WORKER` is what a worker is guaranteed. Pi picks it a tenth tool today,
/// `board_list_channels`, which is best effort and left out on purpose: it is
/// not one of `PI_FIRST_REACHED`, and only fills the room the nine leave
/// (at `81feb9f504`, 2027-01-02: they take 11,803 B of 12,288 B, it takes
/// 408 B, 77 B left). Should the nine grow by more than 77 B it no longer
/// fits; should they shrink by 41 B or more, a tool ranked ahead of it
/// (`item_renew`, 526 B, or from 74 B `wiki_read`, 559 B) takes its place.
/// Neither is a fault, and a worker without it still reaches it through Pi's
/// meta-tools.
#[test]
fn pi_eager_tools_keep_the_board_and_channels_bare() {
    const HIVE: &[&str] = &["thread_send", "record_rows", "wiki_read", "item_claim", "item_close", "item_hold", "item_renew", "board_read", "board_post", "board_reply"];
    const HOME: &[&str] = &["thread_send", "record_rows", "channel_send", "project_create", "discussion_create", "channel_unsend", "channel_edit", "channel_react"];
    const WORKER: &[&str] = &["thread_send", "item_claim", "item_close", "board_post", "record_rows", "job_output", "thread_register", "project_check_in_state", "threads_index"];
    for (kind, tier, caller, surface, wanted) in [
        ("hive", Core::Hive, AssistantCaller::Hive, ToolSurface::Tiered, HIVE),
        ("home", Core::Home, AssistantCaller::Work, ToolSurface::Tiered, HOME),
        ("worker", Core::Worker, AssistantCaller::Worker { drafts_outward: false }, ToolSurface::Full, WORKER),
    ] {
        let live = listed_for(held_to(every_tool(), &caller), &caller, surface);
        let mut short = live.clone();
        let create = short.iter_mut().find(|tool| tool.name == "thread_create").unwrap_or_else(|| panic!("{kind} is not listed `thread_create`"));
        create.description = "Start a thread.".into();
        create.input = json!({ "type": "object" });
        for (list, said) in [(&live, "live"), (&short, "short")] {
            let size = list.iter().find(|tool| tool.name == "thread_create").map(pi_registered).unwrap();
            let (eager, used) = pi_eager(list, tier);
            eprintln!("PI {kind} {surface:?}: thread_create {size} B ({said}), never picked");
            eprintln!("PI {kind} {surface:?}: {used} B of {PI_EAGER_BUDGET}: {}", eager.join(", "));
            if said == "short" {
                assert!(size < PI_EAGER_PER_TOOL_MAX / 2, "{kind}: the short `thread_create` is {size} B, not well under the cap");
            }
            assert!(used <= PI_EAGER_BUDGET, "{kind} {said}: {used}");
            assert!(!eager.iter().any(|name| name == "thread_create"), "{kind} {said}: Pi registers `thread_create`: {}", eager.join(", "));
            for name in wanted {
                assert!(eager.iter().any(|eager| eager == name), "{kind} {said}: Pi does not register `{name}` in {used} B: {}", eager.join(", "));
            }
        }
    }
}

/// `thread_rotate` (a session rotated, or its context cleared in place with
/// `include_recent: false`) is every owner tier's, a project worker's and a
/// writer's included, and a contact's on itself alone; in no tier's core
/// list, so it is found with `tool_find` and no core prompt grows.
#[test]
fn thread_rotate_is_every_tiers_and_in_no_core_list() {
    assert!(WORKER_TOOLS.contains(&"thread_rotate"));
    for caller in [
        AssistantCaller::Worker { drafts_outward: false },
        AssistantCaller::Worker { drafts_outward: true },
        AssistantCaller::Hive,
        AssistantCaller::Work,
        AssistantCaller::Owner,
    ] {
        assert!(allowed("thread_rotate", &caller), "{caller:?}");
        assert!(!listed("thread_rotate", &caller), "deferred, in no core list: {caller:?}");
    }
    let rotate = every_tool().into_iter().find(|tool| tool.name == "thread_rotate").expect("`thread_rotate` is a tool");
    let said = rotate.input.to_string();
    assert!(said.contains("include_recent"), "{said}");
    assert!(rotate.description.contains("include_recent: false"), "{}", rotate.description);
}

/// A project's playbooks are its wiki's pages in `playbooks/`, written with
/// `wiki_write`: no thread (a worker, a writer, the Hive, Home, the owner's
/// assistant or a contact) is offered a playbook tool, under the full
/// surface or the tiered one, listed, in `tool_find`'s index or found by it,
/// nor allowed one through `tool_run`. The commands stay the record's and
/// their tools stay in the catalog (a member's, and events replay); the
/// rows stay readable through `record_rows`.
#[test]
fn no_thread_is_offered_a_playbook_tool() {
    let retired = ["playbook_create", "playbook_update", "playbook_copy", "playbook_remove", "playbook_file"];
    assert_eq!(RETIRED_TOOLS.iter().copied().collect::<HashSet<_>>(), retired.iter().copied().collect::<HashSet<_>>());
    let all = every_tool();
    for name in retired {
        assert!(all.iter().any(|tool| tool.name == name), "`{name}` stays a tool of the catalog");
        assert!(pill_proto::command::command_core(&name.replace('_', ".")).is_none(), "`{name}` is in no core list");
    }
    for tier in [Core::Worker, Core::Hive, Core::Home] {
        assert!(!pill_proto::command::first_reached(tier).iter().any(|name| name.starts_with("playbook.")), "{tier:?}");
    }
    for (kind, caller, _) in callers() {
        for name in retired {
            assert!(!allowed(name, &caller) && !listed(name, &caller), "{kind} is offered `{name}`");
        }
        let held = held_to(all.clone(), &caller);
        for surface in [ToolSurface::Full, ToolSurface::Tiered] {
            let list = listed_for(held.clone(), &caller, surface);
            for tool in &list {
                assert!(!tool.name.starts_with("playbook_"), "{kind} ({surface:?}) is listed `{}`", tool.name);
                if tool.name == TOOL_FIND {
                    assert!(!tool.description.contains("\nplaybook ("), "{kind}: `tool_find`'s index names playbooks: {}", tool.description);
                }
            }
        }
        let unlisted: Vec<ToolSpec> = held.iter().filter(|tool| !listed(&tool.name, &caller)).cloned().collect();
        let core: Vec<ToolSpec> = held.iter().filter(|tool| listed(&tool.name, &caller)).cloned().collect();
        for query in ["playbook", "create playbook", "playbook_file", "start an outcome from a playbook", "copy a playbook"] {
            let found = pill_hub::tools::find(&unlisted, &core, query, None).to_string();
            assert!(!found.contains("\"playbook_"), "{kind}: `tool_find` {query:?} finds a playbook tool: {found}");
        }
    }
    // The rows stay readable.
    for (kind, caller, _) in callers().into_iter().filter(|(kind, _, _)| *kind != "contact") {
        assert!(allowed("record_rows", &caller), "{kind}");
    }
}

/// `project_create` shows what an agent hands a new project's setup
/// discussion (`metadata`), never the setup discussion's id a thread may
/// not choose (`setup_thread`), and still fits 2 KB as sent.
#[test]
fn project_create_hands_its_metadata_over_within_2_kb() {
    let all = every_tool();
    let tool = all.iter().find(|tool| tool.name == "project_create").expect("`project_create` is a tool");
    eprintln!("project_create: {} B as sent", sent(tool));
    assert!(sent(tool) <= budget::TOOL, "`project_create` is {} B as sent", sent(tool));
    assert!(tool.input["properties"].get("metadata").is_some(), "{}", tool.input);
    assert!(tool.input["properties"].get("setup_thread").is_none(), "{}", tool.input);
    assert!(tool.description.contains("setup_thread"), "{}", tool.description);
}

/// One option of a tool's `when`: its `kind`, its fields and those required.
#[derive(Debug, Default)]
struct WhenKind<'a> {
    kind: Option<&'a str>,
    fields: HashSet<&'a str>,
    required: HashSet<&'a str>,
}

impl<'a> WhenKind<'a> {
    /// Adds what `schema` says of the option: its own places, those of the
    /// definition it names beside them (`$ref`), and those of each part of
    /// it (`allOf`, how `tool_find` writes the same).
    fn read(&mut self, root: &'a Value, schema: &'a Value) {
        if let Some(name) = schema.get("$ref").and_then(Value::as_str).and_then(|at| at.strip_prefix("#/$defs/")) {
            self.read(root, &root["$defs"][name]);
        }
        for part in schema["allOf"].as_array().into_iter().flatten() {
            self.read(root, part);
        }
        for (name, place) in schema["properties"].as_object().into_iter().flatten() {
            self.fields.insert(name);
            if name == "kind" {
                self.kind = place["const"].as_str();
            }
        }
        self.required.extend(schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str));
    }
}

/// The options of a tool's `when`: those of its `oneOf`, through a
/// definition it names and an optional one's `anyOf` with `null`.
fn when_kinds(input: &Value) -> Vec<WhenKind<'_>> {
    fn options<'a>(root: &'a Value, schema: &'a Value) -> Vec<&'a Value> {
        if let Some(list) = schema["oneOf"].as_array() {
            return list.iter().collect();
        }
        let named = schema.get("$ref").and_then(Value::as_str).and_then(|at| at.strip_prefix("#/$defs/")).map(|name| &root["$defs"][name]);
        named.into_iter().chain(schema["anyOf"].as_array().into_iter().flatten()).flat_map(|inner| options(root, inner)).collect()
    }
    options(input, &input["properties"]["when"])
        .into_iter()
        .map(|option| {
            let mut kind = WhenKind::default();
            kind.read(input, option);
            kind
        })
        .collect()
}

/// A routine can wait on an integration's trigger, and the three tools that
/// write one say so: `when`'s `integration_trigger`, every field of it and
/// what is required, in the schema a thread is sent and in what `tool_find`
/// answers to the tool's exact name (a field's own places may be cut to fit,
/// never a field). The assistant's own `assistant_routine_upsert`, whose
/// routines have no supervised `when`, and `ask_raise`, which raises no
/// routine, never offer it.
#[test]
fn the_routine_tools_say_an_integration_trigger_whole() {
    const KIND: &str = "integration_trigger";
    let all = every_tool();
    let compacted: Vec<ToolSpec> = offered(None).into_iter().map(|(tool, _)| tool).collect();
    let schema_of = |name: &str| &compacted.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is no tool")).input;
    for name in ["routine_create", "routine_update", "routine_propose"] {
        let found = pill_hub::tools::find(&all, &[], name, None);
        let answer = found.to_string().len();
        let hit = &found["matches"][0];
        eprintln!("{name}: tool_find {answer} B, its hit {} B", bytes(hit));
        assert_eq!(found["matches"].as_array().map(Vec::len), Some(1), "{found}");
        assert_eq!(hit["name"], name, "{found}");
        assert!(answer <= pill_hub::tools::FIND_CAP, "`{name}`: {answer} B");
        assert!(bytes(hit) <= pill_hub::tools::FIND_BARE_MOST, "`{name}`: {} B", bytes(hit));
        for (whence, input) in [("its schema", schema_of(name)), ("tool_find", &hit["input_schema"])] {
            let kinds = when_kinds(input);
            let trigger = kinds.iter().find(|one| one.kind == Some(KIND)).unwrap_or_else(|| panic!("`{name}`, {whence}: no `{KIND}` in {kinds:?}"));
            assert_eq!(trigger.fields, HashSet::from(["kind", "integration_id", "profile_id", "trigger_id", "poll_interval_secs", "debounce_ms", "coalesce", "params", "match_filter"]), "`{name}`, {whence}");
            assert_eq!(trigger.required, HashSet::from(["kind", "integration_id", "profile_id", "trigger_id"]), "`{name}`, {whence}");
        }
    }
    for name in ["assistant_routine_upsert", "ask_raise"] {
        let text = schema_of(name).to_string();
        assert!(!text.contains(KIND), "`{name}` offers `{KIND}`: {text}");
    }
    assert!(CHANGES_RAISED_ELSEWHERE.contains(&"routine"), "a routine is proposed with `routine_propose`, never `ask_raise`");
}
