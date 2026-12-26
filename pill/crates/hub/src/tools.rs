//! The hub's commands, offered to a thread as tools.
//!
//! This is how an agent acts on the record: files an item, closes one with
//! its proof, asks a person, starts a thread in a role. A thread's node is
//! sent the list of tools the thread may call, made from the record's own
//! list of commands: each command a thread may send is one tool, with the
//! command's name, what it is for and the shape of its arguments. The node
//! knows none of them; it offers them to the thread's harness and sends
//! each call here.
//!
//! A call is that command, sent by the thread, through the same way in as
//! a command on the local socket ([`crate::way_in`]). So it is checked,
//! refused and recorded exactly as it would be there, and what a thread's
//! role may not do is refused by the record, not by this list. The answer
//! is the command's result, or its refusal as the tool's error.
//!
//! A node sends a call again after every reconnect until it is answered,
//! so a call may be seen twice. It is done once: the command's id is made
//! from the call's, which the record does once, and the first answer to a
//! call is kept here and given again to a repeat.
//!
//! Names. A tool's name may hold no dot where harnesses and model
//! providers are concerned, so `item.file` is offered as `item_file`.
//!
//! Surfaces. What a thread may call is [`allowed`] alone. What it is
//! listed is every tool it may call (the full surface), or under the
//! tiered surface (`Config::tool_surface`, kind of thread by kind) only
//! its tier's core list ([`listed`], declared per tool by the record's
//! `CommandSpec::core` and `ReadSpec::core`), every flat-only tool it may
//! call (a Hive Review of the wiki, its own core instead of both:
//! [`WIKI_REVIEW_CORE`]), and two tools of the hub's own: [`TOOL_FIND`], which finds the
//! rest, and [`TOOL_RUN`], which runs one by name through the very same
//! path as calling it by its name ([`unwrapped`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use pill_proto::wire::{CancelToolCall, HubFrame, ToolCallFrame, ToolResult, ToolResultImage, ToolSpec, ToolsOrder, TOOL_RESULT_IMAGES_FEATURE};
use pill_proto::command::{AskWithdraw, IntegrationChoose};
use pill_proto::{registry, Actor, Ask, AskState, Command, CommandSpec, ConnectionId, GitAccountId, NodeId, Rejected, ThreadId};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::outbox::Outbox;
use crate::scope::ThreadOffers;
use crate::transcripts::Transcripts;
use crate::way_in::WayIn;

/// How many answers are kept for calls that may be sent again.
const KEEP: usize = 8_192;

/// The name a command is offered under.
pub fn tool_name(command: &str) -> String {
    command.replace('.', "_")
}

/// The shape of a command's arguments, as a tool's input: an object, with
/// nothing in it that only names the schema. Not yet compacted
/// ([`compact_schema`]): a field the hub fills is taken out first, so a
/// definition only it used goes too.
fn input_of(spec: &CommandSpec) -> Value {
    let mut input = spec.args.clone();
    match input.as_object_mut() {
        Some(schema) if schema.get("type").and_then(Value::as_str) == Some("object") => {
            schema.remove("$schema");
            schema.remove("title");
            input
        }
        // A command that takes nothing, or whose shape is not an object's.
        _ => json!({ "type": "object", "properties": {} }),
    }
}

// ------------------------------------------------------------ compaction

/// Keywords whose value maps names to schemas. The names are a schema's
/// own words (a property called `title` stays a property).
const SCHEMA_MAPS: &[&str] = &["properties", "patternProperties", "$defs", "definitions", "dependentSchemas"];
/// Keywords whose value is one schema, or a list of them.
const SCHEMA_KEYS: &[&str] = &[
    "additionalProperties",
    "items",
    "prefixItems",
    "additionalItems",
    "unevaluatedItems",
    "unevaluatedProperties",
    "propertyNames",
    "contains",
    "not",
    "if",
    "then",
    "else",
    "anyOf",
    "oneOf",
    "allOf",
];
/// Where a schema's own definitions are, as a `$ref` names them.
const DEFS_REF: &str = "#/$defs/";
/// Number formats schemars writes for Rust's integer and float widths:
/// `type` says integer or number already, and `minimum` keeps what an
/// unsigned one allows.
const NUMBER_FORMATS: &[&str] = &["int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "double", "float"];

// ------------------------------------------------------- what a model reads
//
// The convention: the FIRST PARAGRAPH of a Rust doc comment (or of a
// command's or read's description in the registry) is written for the
// model, and is all a tool's model is sent of it; every paragraph after the
// first blank line is for maintainers, and reaches no model. Keep the first
// paragraph short and whole: what the field or tool is, what it takes, and
// any rule a caller would break without it. Past these caps it is cut at a
// sentence (else a word) boundary.

/// The most a tool's description says to its model, in characters.
pub const TOOL_DESCRIPTION_CHARS: usize = 400;
/// The most any description inside a tool's input says, in characters.
pub const FIELD_DESCRIPTION_CHARS: usize = 160;

/// A description's first paragraph (up to its first blank line), on one
/// line: every run of whitespace one space.
pub fn first_paragraph(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in text.trim().lines() {
        if line.trim().is_empty() {
            if out.is_empty() {
                continue;
            }
            break;
        }
        out.push(line);
    }
    one_line(&out.join(" "))
}

/// Text on one line, every run of whitespace one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text held to `most` characters: whole when it fits, else cut after the
/// last sentence that fits (when that keeps at least half of what fits),
/// else at the last word that fits, with `…` after it.
pub fn capped(text: &str, most: usize) -> String {
    let text = one_line(text);
    if text.chars().count() <= most || most < 2 {
        return text;
    }
    let at = |n: usize| text.char_indices().nth(n).map_or(text.len(), |(at, _)| at);
    let fits = &text[..at(most)];
    // The end of a sentence: `.`, `!` or `?` with a space after it in the
    // text, not an abbreviation's dot.
    let sentence = fits
        .char_indices()
        .filter(|&(i, c)| matches!(c, '.' | '!' | '?') && text[i + 1..].starts_with(' '))
        .map(|(i, _)| i + 1)
        .rfind(|&end| !["e.g.", "i.e.", "etc."].iter().any(|short| text[..end].ends_with(short)));
    if let Some(end) = sentence.filter(|&end| text[..end].chars().count() * 2 >= most) {
        return text[..end].to_owned();
    }
    let room = &text[..at(most - 1)];
    let word = room.rfind(' ').map_or(room, |space| &room[..space]);
    format!("{}…", word.trim_end_matches([' ', ',', ';', ':', '(', '-']))
}

/// What a tool's model is told of it: the first paragraph of `text`,
/// held to [`TOOL_DESCRIPTION_CHARS`], and `then` after it whole (a
/// command that is sometimes a member's alone says when).
fn model_description(text: &str, then: Option<String>) -> String {
    let first = first_paragraph(text);
    match then {
        Some(then) => {
            let room = TOOL_DESCRIPTION_CHARS.saturating_sub(then.chars().count() + 1).max(TOOL_DESCRIPTION_CHARS / 3);
            format!("{} {then}", capped(&first, room))
        }
        None => capped(&first, TOOL_DESCRIPTION_CHARS),
    }
}

/// Every description in a schema (its definitions' too) cut to its first
/// paragraph, before the definitions are put in place: what a place says
/// and what its type says are each their first paragraph.
fn first_paragraphs(schema: &mut Value) {
    let Value::Object(map) = schema else { return };
    if let Some(Value::String(text)) = map.get_mut("description") {
        *text = first_paragraph(text);
    }
    for (key, value) in map.iter_mut() {
        if SCHEMA_MAPS.contains(&key.as_str()) {
            if let Value::Object(inner) = value {
                inner.values_mut().for_each(first_paragraphs);
            }
        } else if SCHEMA_KEYS.contains(&key.as_str()) {
            match value {
                Value::Array(list) => list.iter_mut().for_each(first_paragraphs),
                other => first_paragraphs(other),
            }
        }
    }
}

/// A tool's input made smaller with nothing a caller needs lost.
///
/// schemars writes every named type as a definition under `$defs` and a
/// `$ref` to it, its `title`, `$schema`, `"default": null` and the Rust
/// width of every number. A definition that is trivial (a pattern, a
/// number, a short enum: nothing with a schema inside it) or that one
/// place alone uses is put in that place, the place's description and
/// the definition's both kept; a definition nothing uses any
/// more is dropped, and `$defs` with it once empty. A definition that
/// refers back to itself is never put inside itself. `required`, `enum`,
/// `const`, `oneOf`/`anyOf`, nested properties and every id's `pattern`
/// (which [`names_integrations`] finds integrations by) are kept as they
/// are.
///
/// What a model reads is held to its first paragraphs: each description
/// is its first paragraph, at most [`FIELD_DESCRIPTION_CHARS`]; a choice of
/// words (`oneOf` of string `const`s) is an `enum`, what each option says
/// glossed in the place's description, or kept as options where that would
/// not fit ([`words_as_enums`]);
/// and a default that is empty (`""`, `false`, `[]`, `{}`), what leaving a
/// field out already says, is dropped.
pub fn compact_schema(root: Value) -> Value {
    let mut out = compact_definitions(root);
    words_as_enums(&mut out);
    out
}

/// [`compact_schema`] but for the choices of words, which are made enums
/// last, once every description is final ([`words_as_enums`]).
fn compact_definitions(mut root: Value) -> Value {
    first_paragraphs(&mut root);
    let defs = match root.as_object_mut().and_then(|schema| schema.remove("$defs")) {
        Some(Value::Object(defs)) => defs,
        Some(other) => {
            // Not a map of definitions: left as it was.
            if let Some(schema) = root.as_object_mut() {
                schema.insert("$defs".into(), other);
            }
            return clean_tree(&root);
        }
        None => return clean_tree(&root),
    };
    // How many places use each definition, a kept definition's own uses
    // counted once.
    let mut uses: HashMap<String, usize> = HashMap::new();
    count_uses(&root, &defs, &mut uses, &mut HashSet::new());
    // Trivial as it will be sent: cleaned first (a choice of words is an
    // `enum` then), so compacting again finds nothing more to put in place.
    let inline: HashSet<String> = defs.iter().filter(|(name, def)| uses.get(name.as_str()).is_some_and(|&n| n == 1 || trivial(&sent_as(def)))).map(|(name, _)| name.clone()).collect();
    let mut out = resolve(&root, &defs, &inline, &mut HashSet::new());
    // The definitions still referred to, and those they refer to.
    let mut kept = std::collections::BTreeMap::new();
    let mut pending = Vec::new();
    refs_in(&out, &mut pending);
    while let Some(name) = pending.pop() {
        if kept.contains_key(&name) {
            continue;
        }
        let Some(def) = defs.get(&name) else { continue };
        let def = resolve(def, &defs, &inline, &mut HashSet::from([name.clone()]));
        refs_in(&def, &mut pending);
        kept.insert(name, def);
    }
    if let Some(schema) = out.as_object_mut() {
        if !kept.is_empty() {
            schema.insert("$defs".into(), Value::Object(kept.into_iter().collect()));
        }
    }
    out
}

/// The definition a `$ref` names, when it is one of the schema's own.
fn def_named(schema: &serde_json::Map<String, Value>) -> Option<&str> {
    schema.get("$ref").and_then(Value::as_str).and_then(|reference| reference.strip_prefix(DEFS_REF))
}

/// Calls `each` on every schema directly inside this one.
fn each_inner<'a>(schema: &'a serde_json::Map<String, Value>, mut each: impl FnMut(&'a Value)) {
    for (key, value) in schema {
        if SCHEMA_MAPS.contains(&key.as_str()) && key != "$defs" {
            if let Value::Object(map) = value {
                map.values().for_each(&mut each);
            }
        } else if SCHEMA_KEYS.contains(&key.as_str()) {
            match value {
                Value::Array(list) => list.iter().for_each(&mut each),
                other => each(other),
            }
        }
    }
}

/// Counts the uses of each definition reached from `schema`: a
/// definition's own body is followed the first time it is used, never
/// into itself.
fn count_uses(schema: &Value, defs: &serde_json::Map<String, Value>, uses: &mut HashMap<String, usize>, visiting: &mut HashSet<String>) {
    let Value::Object(map) = schema else { return };
    if let Some(name) = def_named(map) {
        let seen = uses.entry(name.to_owned()).or_default();
        *seen += 1;
        if *seen == 1 && !visiting.contains(name) {
            if let Some(def) = defs.get(name) {
                visiting.insert(name.to_owned());
                count_uses(def, defs, uses, visiting);
                visiting.remove(name);
            }
        }
    }
    each_inner(map, |inner| count_uses(inner, defs, uses, visiting));
}

/// The names of the definitions a schema refers to, anywhere in it.
fn refs_in(schema: &Value, out: &mut Vec<String>) {
    let Value::Object(map) = schema else { return };
    if let Some(name) = def_named(map) {
        out.push(name.to_owned());
    }
    each_inner(map, |inner| refs_in(inner, out));
}

/// A definition with no schema inside it (an id's pattern, a number, a
/// short enum of words), small enough to repeat wherever it is used.
fn trivial(def: &Value) -> bool {
    const MOST: usize = 240;
    let Value::Object(map) = def else { return true };
    let composite = map.contains_key("$ref") || map.keys().any(|key| SCHEMA_MAPS.contains(&key.as_str()) || SCHEMA_KEYS.contains(&key.as_str()));
    !composite && serde_json::to_vec(def).map(|bytes| bytes.len() <= MOST).unwrap_or(false)
}

/// Two descriptions of one place, its own (`site`) and its type's
/// (`def`), as one with nothing of either lost: either alone when the
/// other is empty or holds it already, else the place's first and its
/// type's on the next line.
pub fn merge_description(site: &str, def: &str) -> String {
    let (site, def) = (site.trim(), def.trim());
    if def.is_empty() || site.contains(def) {
        return site.to_owned();
    }
    if site.is_empty() || def.contains(site) {
        return def.to_owned();
    }
    format!("{site}\n{def}")
}

/// Whether a place that refers to a definition says something of its own
/// that the definition says too, other than its description: put in
/// place, one would be lost, so the place keeps its `$ref`.
fn collides(site: &serde_json::Map<String, Value>, def: &Value) -> bool {
    let Value::Object(def) = def else { return false };
    site.keys().any(|key| key != "$ref" && key != "description" && def.contains_key(key))
}

/// A schema with each `$ref` to an `inline` definition put in its place
/// (the place's description and its type's both kept,
/// [`merge_description`]), and every schema in it cleaned ([`clean`]). A
/// place whose own keywords the definition has too keeps its `$ref`
/// ([`collides`]); the definition is then kept, as every one still
/// referred to is.
fn resolve(schema: &Value, defs: &serde_json::Map<String, Value>, inline: &HashSet<String>, visiting: &mut HashSet<String>) -> Value {
    let Value::Object(map) = schema else { return schema.clone() };
    if let Some(name) = def_named(map).filter(|name| inline.contains(*name) && !visiting.contains(*name)) {
        if let Some(def) = defs.get(name).filter(|def| !collides(map, def)) {
            let name = name.to_owned();
            visiting.insert(name.clone());
            let body = resolve(def, defs, inline, visiting);
            visiting.remove(&name);
            let mut merged = match body {
                Value::Object(body) => body,
                // `true`: anything; nothing to put in.
                _ => serde_json::Map::new(),
            };
            for (key, value) in map {
                if key == "$ref" {
                    continue;
                }
                let value = match (key.as_str(), value.as_str(), merged.get(key).and_then(Value::as_str)) {
                    ("description", Some(site), Some(def)) => Value::String(merge_description(site, def)),
                    _ => resolve_keyword(key, value, defs, inline, visiting),
                };
                merged.insert(key.clone(), value);
            }
            return clean(merged);
        }
    }
    let resolved = map.iter().map(|(key, value)| (key.clone(), resolve_keyword(key, value, defs, inline, visiting))).collect();
    clean(resolved)
}

fn resolve_keyword(key: &str, value: &Value, defs: &serde_json::Map<String, Value>, inline: &HashSet<String>, visiting: &mut HashSet<String>) -> Value {
    if SCHEMA_MAPS.contains(&key) {
        if let Value::Object(map) = value {
            return Value::Object(map.iter().map(|(name, inner)| (name.clone(), resolve(inner, defs, inline, visiting))).collect());
        }
    } else if SCHEMA_KEYS.contains(&key) {
        return match value {
            Value::Array(list) => Value::Array(list.iter().map(|inner| resolve(inner, defs, inline, visiting)).collect()),
            other => resolve(other, defs, inline, visiting),
        };
    }
    value.clone()
}

/// A definition as it is sent: cleaned, its choices of words made enums
/// where nothing is lost.
fn sent_as(def: &Value) -> Value {
    let mut def = clean_tree(def);
    words_as_enums(&mut def);
    def
}

/// [`clean`] on every schema of a tree that has no definitions.
fn clean_tree(schema: &Value) -> Value {
    resolve(schema, &serde_json::Map::new(), &HashSet::new(), &mut HashSet::new())
}

/// One schema without what says nothing to a model: `$schema`, `title`,
/// `"default": null`, an empty description, a number's Rust width and
/// `type` beside a `const` of that type; and a value that may be null
/// (`anyOf: [X, {"type": "null"}]`, X a plain schema) as X's type or null.
fn clean(mut schema: serde_json::Map<String, Value>) -> Value {
    schema.remove("$schema");
    schema.remove("title");
    if schema.get("default").is_some_and(Value::is_null) {
        schema.remove("default");
    }
    if schema.get("description").and_then(Value::as_str).is_some_and(|text| text.trim().is_empty()) {
        schema.remove("description");
    }
    if schema.get("format").and_then(Value::as_str).is_some_and(|format| NUMBER_FORMATS.contains(&format)) {
        schema.remove("format");
    }
    if let (Some(constant), Some(kind)) = (schema.get("const"), schema.get("type").and_then(Value::as_str)) {
        let same = match constant {
            Value::String(_) => kind == "string",
            Value::Bool(_) => kind == "boolean",
            Value::Number(n) => kind == "integer" && (n.is_i64() || n.is_u64()),
            _ => false,
        };
        if same {
            schema.remove("type");
        }
    }
    for keyword in ["anyOf", "oneOf"] {
        if let Some(plain) = nullable(&schema, keyword) {
            schema.remove(keyword);
            for (key, value) in plain {
                // The place's own description, and its type's after it.
                let value = match (key.as_str(), value.as_str(), schema.get("description").and_then(Value::as_str)) {
                    ("description", Some(def), Some(site)) => Value::String(merge_description(site, def)),
                    _ => value,
                };
                schema.insert(key, value);
            }
            break;
        }
    }
    let empty = |value: &Value| match value {
        Value::String(text) => text.is_empty(),
        Value::Bool(set) => !set,
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    };
    if schema.get("default").is_some_and(empty) {
        schema.remove("default");
    }
    if let Some(Value::String(text)) = schema.get_mut("description") {
        *text = capped(text, FIELD_DESCRIPTION_CHARS);
    }
    Value::Object(schema)
}

/// For a `oneOf` (or `anyOf`) whose every option is words (a string
/// `const`, or an `enum` of strings, as schemars writes the variants with
/// no doc comment of their own; each with at most a description and
/// `"type": "string"` beside it), in a schema that says no type but a
/// string's and no `enum` or `const` of its own: the words, in order, each
/// with what its option says of it, if anything.
fn words_of(schema: &serde_json::Map<String, Value>, keyword: &str) -> Option<Vec<(Value, Option<String>)>> {
    let Some(Value::Array(options)) = schema.get(keyword) else { return None };
    if options.is_empty() || schema.contains_key("enum") || schema.contains_key("const") || schema.get("type").is_some_and(|kind| kind != "string") {
        return None;
    }
    let mut words = Vec::new();
    for option in options {
        let option = option.as_object()?;
        let plain = option.iter().all(|(key, value)| match key.as_str() {
            "const" | "enum" | "description" => true,
            "type" => value == "string",
            _ => false,
        });
        let said = option.get("description").and_then(Value::as_str).map(one_line).filter(|text| !text.is_empty());
        match (option.get("const"), option.get("enum")) {
            (Some(word @ Value::String(_)), None) if plain => words.push((word.clone(), said)),
            // Words schemars lists together have no word each.
            (None, Some(Value::Array(listed))) if plain && !listed.is_empty() && listed.iter().all(Value::is_string) => words.extend(listed.iter().map(|word| (word.clone(), None))),
            _ => return None,
        }
    }
    Some(words)
}

/// A choice of words ([`words_of`]) as one `enum`, where nothing an option
/// says is lost: one whose options say nothing, or whose options' words fit
/// after the place's own description, as `` `word`: what it says `` each,
/// within [`FIELD_DESCRIPTION_CHARS`]. Else the options stay as they are,
/// each with its own words. Run on a compacted schema, every schema in it
/// (its definitions too), once its descriptions are final.
fn words_as_enums(schema: &mut Value) {
    let Value::Object(map) = schema else { return };
    for (key, value) in map.iter_mut() {
        if SCHEMA_MAPS.contains(&key.as_str()) {
            if let Value::Object(inner) = value {
                inner.values_mut().for_each(words_as_enums);
            }
        } else if SCHEMA_KEYS.contains(&key.as_str()) {
            match value {
                Value::Array(list) => list.iter_mut().for_each(words_as_enums),
                other => words_as_enums(other),
            }
        }
    }
    for keyword in ["oneOf", "anyOf"] {
        let Some(words) = words_of(map, keyword) else { continue };
        // Each option's words whole, after its word.
        let glossed: Vec<String> = words
            .iter()
            .filter_map(|(word, said)| {
                let said = said.as_ref()?;
                let stop = if said.ends_with(['.', '!', '?']) { "" } else { "." };
                Some(format!("`{}`: {said}{stop}", word.as_str().unwrap_or_default()))
            })
            .collect();
        let own = map.get("description").and_then(Value::as_str).map(one_line).unwrap_or_default();
        let said = [own.as_str(), &glossed.join(" ")].iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" ");
        if said.chars().count() > FIELD_DESCRIPTION_CHARS {
            break;
        }
        map.remove(keyword);
        map.insert("type".into(), json!("string"));
        map.insert("enum".into(), Value::Array(words.into_iter().map(|(word, _)| word).collect()));
        if !said.is_empty() {
            map.insert("description".into(), Value::String(said));
        }
        break;
    }
}

/// For `anyOf: [X, {"type": "null"}]` (either order) where X is a plain
/// schema of one type, with no enum or const that null would fall outside
/// of and nothing the outer schema says too: X, its type made X's or
/// null. None otherwise.
fn nullable(schema: &serde_json::Map<String, Value>, keyword: &str) -> Option<serde_json::Map<String, Value>> {
    let Some(Value::Array(options)) = schema.get(keyword) else { return None };
    let [a, b] = options.as_slice() else { return None };
    let is_null = |v: &Value| v.as_object().is_some_and(|m| m.len() == 1 && m.get("type").and_then(Value::as_str) == Some("null"));
    let other = match (is_null(a), is_null(b)) {
        (false, true) => a,
        (true, false) => b,
        _ => return None,
    };
    let Value::Object(other) = other else { return None };
    let kind = other.get("type").and_then(Value::as_str)?;
    let plain = !other.contains_key("$ref") && !other.contains_key("enum") && !other.contains_key("const") && !other.keys().any(|key| SCHEMA_MAPS.contains(&key.as_str()) || SCHEMA_KEYS.contains(&key.as_str()));
    let clash = other.keys().any(|key| key != "description" && schema.contains_key(key));
    if !plain || clash || kind == "null" {
        return None;
    }
    let mut plain = other.clone();
    plain.insert("type".into(), json!([kind, "null"]));
    Some(plain)
}

/// A tool's input with no description of its own at the top: what the
/// tool is for is its description, and the input's (most often "The
/// arguments of `x`.") would say it again in every list.
fn without_own_description(mut input: Value) -> Value {
    if let Some(schema) = input.as_object_mut() {
        schema.remove("description");
    }
    input
}

/// The kinds of `change` an ask's part may be about that no thread raises
/// through `ask_raise`: neither its tool nor `reply_formats`' `ask_parts`
/// offers them (`pill_proto::ask::CHANGES_RAISED_ELSEWHERE`).
pub use pill_proto::ask::CHANGES_RAISED_ELSEWHERE;

/// The fields of `thread_create` its thread's tool does not show: `origin`
/// (left out, it is the caller: a whole union of where a thread came from),
/// `anywhere` (a member's explicit default) and `speed` (a speed faster
/// than `standard` is the member's alone to pick, so a thread is never
/// shown one to ask). Display only: a call that sends them is read as
/// before ([`argument_schemas`]).
pub const THREAD_CREATE_OMITTED: &[&str] = &["origin", "anywhere", "speed"];

/// The fields of `item_file` its thread's tool does not show. Deliberate
/// display trims, each approved with its wave's spec:
///
/// - `source`, what the item came from: a thread's `source` is not held to
///   the caller the way `origin` is (a message on a channel, say), so
///   hiding it takes the option away from a model that reads the tool.
/// - `rank`, where it sits in its outcome's order (Hill-Climb 13A-1): an
///   item is filed last and placed with `item_rank`, the Hive's and Home's
///   tool for ordering work, never a worker's.
///
/// A call that sends either is still read whole ([`argument_schemas`]).
pub const ITEM_FILE_OMITTED: &[&str] = &["source", "rank"];

/// The fields of the hub's skills' tools their thread's tool does not
/// show: who gets a new skill and where (`access`), which `skill_set_access`
/// takes whole, so each tool fits its 2 KB (Slice 4). Display only: left
/// out, a new skill is every project's on every runtime (asked of the
/// member, as the change is); a call that sends it is read as before
/// ([`argument_schemas`]). The MCP servers the hub keeps are no thread's
/// tools (Integrations manages them).
pub const SKILLS_OMITTED: &[(&str, &[&str])] = &[("skill.create", &["access"])];

/// The field of `contact_channel.cards_set` its thread's tool does not
/// show: whether they have the line's card app. No agent is told of card
/// apps until Pill's own is out (`ask_01MAFG7M4GMRZ05E1PCHYHAKVS`). Display
/// only: a call that sends it is read as before ([`argument_schemas`]).
pub const CARDS_SET_OMITTED: &[&str] = &["cards_app_installed"];

/// What `item_file`'s tool says of each of its `waits_on`, in place of the
/// whole union of what a wait may be on (the shape `wait_add` shows in
/// full). Display only: each wait is read as before ([`argument_schemas`]).
pub const ITEM_FILE_OPAQUE_WAITS: &str = "A wait: `{on, stuck_after?, when?, on_skip?}` as `item_wait` takes it, e.g. `{\"on\": {\"kind\": \"item\", \"item\": \"itm_…\"}}`.";

/// What `item_file`'s tool says of `closes_on`, in place of the union of
/// what proves an item done (every variant tag and its keys). Display only:
/// it is read as before ([`argument_schemas`]).
pub const ITEM_FILE_OPAQUE_CLOSES_ON: &str = "What proves an item done. `{kind}`: `manual` (default), `answer {ask?}`, `event {pattern}` or `check {name, version?}`.";

/// What `item_file`'s tool says of each of its `things`, in place of the
/// thing's whole shape. Display only: each is read as before
/// ([`argument_schemas`]).
pub const ITEM_FILE_OPAQUE_THINGS: &str = "`{key, kind?, relation?, source?, title?, url?}`.";

/// What `item_file`'s tool says of `claim`, its own words first, in place
/// of the claim's whole shape. Display only: it is read as before
/// ([`argument_schemas`]).
pub const ITEM_FILE_OPAQUE_CLAIM: &str = "File and claim in one step. `{thread?, lease?}`: Left out by a thread: itself; lease in ms.";

/// The fields of `threads_index` its thread's tool shows: the everyday
/// filters. Display only: every other filter (`ancestor_of`,
/// `finished_after`...) is still read as before ([`argument_schemas`]).
pub const THREADS_INDEX_ADVERTISED: &[&str] = &["query", "status", "project", "all_projects", "outcome", "role", "parent_thread", "relation", "paths", "include_history", "limit", "cursor"];

/// The fields of `threads_index` its thread's tool shows as their words
/// alone (a string `enum`, its field's own description kept), without
/// what each word says.
pub const THREADS_INDEX_FLATTENED: &[&str] = &["status", "relation"];

/// What `threads_index`'s tool says to its model: the filters it shows
/// ([`THREADS_INDEX_ADVERTISED`]) and no other, so a model never guesses a
/// hidden one (a time, `stale_only`), which the read would let pass unread.
pub const THREADS_INDEX_SAYS: &str = "List registered threads (title, description, paths, revisions, lineage, status). Read before overlapping work to know whom to ask (`thread_ask_peer`); to search messages inside threads, use threads_search. Filters: `query`, `status`, `project`, `all_projects`, `outcome`, `role`, `parent_thread`, `relation`, `paths`; `include_history` for revisions; paged by `limit`, `cursor`.";

/// The settings `settings_propose` bundles, by command name: each change
/// is `{name, args}`, `args` as that command's own tool takes them. Held to
/// `pill_proto::command::ProposedChange`'s own list by a test.
pub const SETTINGS_PROPOSE_NAMES: &[&str] = &[
    "role.create",
    "role.update",
    "rule.add",
    "rule.edit",
    "project.rename",
    "project.set_icon",
    "project.set_gates",
    "project.set_places",
    "project.set_repos",
    "project.set_sent",
    "project.set_target",
    "project.set_discussion_target",
    "project.set_rule",
    "project.set_memory",
    "project.set_hive_heartbeat",
    "project.set_stuck_if_silent",
    "routine.propose",
    "outcome.propose",
];

/// What `settings_propose`'s tool says of each change's `args`, in place
/// of every bundled command's whole schema (each is its own tool's).
/// Display only: each change is read as before ([`argument_schemas`]).
pub const SETTINGS_PROPOSE_OPAQUE_ARGS: &str = "As that command's own tool takes them (`role_create`, `rule_add`, `project_set_gates`...); `outcome.propose`: {project, title, statement?}.";

/// What `project_propose`'s tool says of its fields whose shapes are other
/// tools' own, in place of their whole schemas. Display only: each is read
/// as before ([`argument_schemas`]).
pub const PROJECT_PROPOSE_OPAQUE: &[(&str, &str)] = &[
    ("icon", "{kind: glyph, glyph: folder}, or {kind: picture, at} from `picture_upload`."),
    ("hive", "{model: {model, harness?, effort?}, why?, at_once?}"),
    ("workhorse", "As `hive`; left out, 3 at once."),
    ("metadata", "All you learned, for its setup discussion (object or text), as project_create takes it: no secrets, none from a sealed side."),
];

/// What `ask_edit`'s tool says of its `patch`, in place of every field a
/// proposal's edit may change. Display only ([`argument_schemas`]).
pub const ASK_EDIT_OPAQUE_PATCH: &str = "{kind: draft, messages}, or {kind: change, after?, proposal?}: a proposal's fields, the member's alone.";

/// What `settings_propose`, `project_propose` and `ask_edit` say in a line
/// where the shape is another tool's own (`tool` by its tool's name), or
/// the member's alone (`ask_edit`'s `patch`): each change of
/// a bundle as its command's name and args ([`SETTINGS_PROPOSE_NAMES`],
/// [`SETTINGS_PROPOSE_OPAQUE_ARGS`]), a setup's fields as
/// [`PROJECT_PROPOSE_OPAQUE`] says them. Display only: what the record
/// reads is unchanged ([`argument_schemas`]). Any other tool is left as it
/// is.
pub fn said_in_a_line(tool: &str, input: &mut Value) {
    let Some(Value::Object(properties)) = input.get_mut("properties") else { return };
    match tool {
        "settings_propose" => {
            properties.insert(
                "changes".into(),
                json!({
                    "type": "array",
                    "minItems": 1,
                    "maxItems": pill_proto::command::BUNDLED_CHANGES_MOST,
                    "items": {
                        "type": "object",
                        "required": ["change"],
                        "properties": {
                            "change": {
                                "type": "object",
                                "required": ["name", "args"],
                                "properties": {
                                    "name": { "type": "string", "enum": SETTINGS_PROPOSE_NAMES },
                                    "args": { "type": "object", "description": SETTINGS_PROPOSE_OPAQUE_ARGS },
                                },
                            },
                            "why": { "type": "string" },
                        },
                    },
                }),
            );
        }
        // A draft's messages are said whole; a proposal's fields, which
        // only the member edits (in Inbox), in a line.
        "ask_edit" => {
            if properties.contains_key("patch") {
                properties.insert("patch".into(), json!({ "type": "object", "description": ASK_EDIT_OPAQUE_PATCH }));
            }
            // Its own words alone, never the revision type's after them.
            if properties.contains_key("expect_rev") {
                properties.insert("expect_rev".into(), json!({ "type": "integer", "description": "The part's revision as read: refused if its asker rewrote it since." }));
            }
        }
        "project_propose" => {
            for (field, said) in PROJECT_PROPOSE_OPAQUE {
                if properties.contains_key(*field) {
                    // An object, or for `metadata` text too: no one type is said.
                    let shown = if *field == "metadata" { json!({ "description": said }) } else { json!({ "type": "object", "description": said }) };
                    properties.insert((*field).into(), shown);
                }
            }
        }
        _ => {}
    }
}

/// A command's compacted input as its thread's tool shows it:
/// `thread_create`, `item_file` and `contact_channel_cards_set` show none of
/// the fields a thread leaves out ([`THREAD_CREATE_OMITTED`],
/// [`ITEM_FILE_OMITTED`], [`CARDS_SET_OMITTED`]), and `item_file`
/// each wait, each thing, what closes it and its claim in a line
/// ([`ITEM_FILE_OPAQUE_WAITS`], [`ITEM_FILE_OPAQUE_THINGS`],
/// [`ITEM_FILE_OPAQUE_CLOSES_ON`], [`ITEM_FILE_OPAQUE_CLAIM`]); its
/// `holder` is shown whole. Display only: what the record reads is
/// unchanged, a call being read by the command's own schema
/// ([`argument_schemas`]).
fn for_threads(command: &str, mut input: Value) -> Value {
    let speed_hidden = without_speed(&mut input);
    match command {
        "thread.create" => without_properties(&mut input, THREAD_CREATE_OMITTED),
        "item.file" => {
            without_properties(&mut input, ITEM_FILE_OMITTED);
            for (list, said) in [("waits_on", ITEM_FILE_OPAQUE_WAITS), ("things", ITEM_FILE_OPAQUE_THINGS)] {
                if let Some(field) = input.pointer_mut(&format!("/properties/{list}")).and_then(Value::as_object_mut) {
                    field.insert("items".into(), json!({ "type": "object", "description": said }));
                }
            }
            if let Some(Value::Object(properties)) = input.get_mut("properties") {
                for (field, said) in [("closes_on", ITEM_FILE_OPAQUE_CLOSES_ON), ("claim", ITEM_FILE_OPAQUE_CLAIM)] {
                    if properties.contains_key(field) {
                        properties.insert(field.into(), json!({ "type": "object", "description": said }));
                    }
                }
            }
        }
        "contact_channel.cards_set" => without_properties(&mut input, CARDS_SET_OMITTED),
        "settings.propose" | "project.propose" | "ask.edit" => said_in_a_line(&tool_name(command), &mut input),
        _ => match SKILLS_OMITTED.iter().find(|(name, _)| *name == command) {
            Some((_, omitted)) => without_properties(&mut input, omitted),
            None if speed_hidden => {}
            None => return input,
        },
    }
    // What only the fields taken out used is dropped.
    compact_schema(input)
}

/// The field no thread's tool shows of a model pick: `speed` (a model's
/// speed, or service tier, on a thread, a role, its fallbacks, the default
/// model, a routine, a queued message's target or a model answer). Any
/// speed but `standard` is the member's alone to pick (the record refuses
/// it of a thread), so a thread is never shown one to ask; a call that
/// sends `standard` is still read whole ([`argument_schemas`]).
pub const THREAD_TOOLS_SPEED_FIELD: &str = "speed";

/// The field beside which [`THREAD_TOOLS_SPEED_FIELD`] marks a model pick:
/// every pick that names a speed names an effort too.
const MODEL_PICK_SIBLING: &str = "effort";

/// [`THREAD_TOOLS_SPEED_FIELD`] taken out of a tool's input wherever it is
/// a property of a model pick (an object whose properties name an `effort`
/// beside it, at any depth), never a `speed` of anything else; whether any
/// was. A thread's tool is shown this way ([`for_threads`]).
pub fn without_speed(input: &mut Value) -> bool {
    let mut gone = false;
    match input {
        Value::Object(map) => {
            if let Some(Value::Object(properties)) = map.get_mut("properties") {
                if properties.contains_key(MODEL_PICK_SIBLING) {
                    gone |= properties.remove(THREAD_TOOLS_SPEED_FIELD).is_some();
                }
            }
            if gone {
                if let Some(Value::Array(required)) = map.get_mut("required") {
                    required.retain(|name| name.as_str() != Some(THREAD_TOOLS_SPEED_FIELD));
                }
            }
            for value in map.values_mut() {
                gone |= without_speed(value);
            }
        }
        Value::Array(items) => {
            for item in items {
                gone |= without_speed(item);
            }
        }
        _ => {}
    }
    gone
}

/// A read's description as its thread's tool shows it: `threads_index`'s
/// names only the filters it shows ([`THREADS_INDEX_SAYS`]).
fn read_description(read: &str, description: &str) -> String {
    match read {
        "threads.index" => THREADS_INDEX_SAYS.to_owned(),
        _ => model_description(description, None),
    }
}

/// A read's compacted input as its thread's tool shows it: `threads_index`
/// shows its everyday filters alone ([`THREADS_INDEX_ADVERTISED`]), two of
/// them as their words alone ([`THREADS_INDEX_FLATTENED`]). Display only:
/// what the hub reads is unchanged, a call being read by the read's own
/// schema ([`argument_schemas`]).
fn for_read_threads(read: &str, mut input: Value) -> Value {
    if read != "threads.index" {
        return input;
    }
    let defs = input.get("$defs").cloned().unwrap_or(Value::Null);
    if let Some(Value::Object(properties)) = input.get_mut("properties") {
        properties.retain(|name, _| THREADS_INDEX_ADVERTISED.contains(&name.as_str()));
        for name in THREADS_INDEX_FLATTENED {
            if let Some(property) = properties.get_mut(*name) {
                *property = words_alone(property, &defs);
            }
        }
    }
    if let Some(Value::Array(required)) = input.get_mut("required") {
        required.retain(|name| name.as_str().is_some_and(|name| THREADS_INDEX_ADVERTISED.contains(&name)));
    }
    // What only the fields taken out used is dropped.
    compact_schema(input)
}

/// A field that takes one of some words, as a string `enum` of every word
/// it takes (each `const` or `enum` word anywhere in it, through `$ref`s to
/// `defs`), with the field's own description and nothing each word says.
fn words_alone(field: &Value, defs: &Value) -> Value {
    fn gather(schema: &Value, defs: &Value, words: &mut Vec<Value>, seen: &mut HashSet<String>) {
        match schema {
            Value::Object(map) => {
                if let Some(name) = def_named(map) {
                    if seen.insert(name.to_owned()) {
                        if let Some(def) = defs.get(name) {
                            gather(def, defs, words, seen);
                        }
                    }
                }
                for key in ["const", "enum"] {
                    let found: Vec<&Value> = match map.get(key) {
                        Some(Value::Array(listed)) => listed.iter().collect(),
                        Some(one) => vec![one],
                        None => Vec::new(),
                    };
                    for word in found.into_iter().filter(|word| word.is_string()) {
                        if !words.contains(word) {
                            words.push(word.clone());
                        }
                    }
                }
                for key in ["anyOf", "oneOf", "allOf"] {
                    if let Some(inner) = map.get(key) {
                        gather(inner, defs, words, seen);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|inner| gather(inner, defs, words, seen)),
            _ => {}
        }
    }
    let mut words = Vec::new();
    gather(field, defs, &mut words, &mut HashSet::new());
    if words.is_empty() {
        return field.clone();
    }
    let mut out = serde_json::Map::new();
    out.insert("type".into(), json!("string"));
    out.insert("enum".into(), Value::Array(words));
    if let Some(said) = field.get("description").filter(|said| said.as_str().is_some_and(|said| !said.trim().is_empty())) {
        out.insert("description".into(), said.clone());
    }
    Value::Object(out)
}

/// Takes the named fields out of a tool's input, and out of what it
/// requires.
fn without_properties(input: &mut Value, gone: &[&str]) {
    if let Some(Value::Object(properties)) = input.get_mut("properties") {
        properties.retain(|name, _| !gone.contains(&name.as_str()));
    }
    if let Some(Value::Array(required)) = input.get_mut("required") {
        required.retain(|name| !name.as_str().is_some_and(|name| gone.contains(&name)));
    }
}

/// A thread's tool shows none of the fields only the hub fills in
/// (`pill_proto::hub_filled`): they are blanked on its call.
fn without_hub_filled(input: &mut Value, command: &str) {
    let filled = pill_proto::hub_filled(command);
    if filled.is_empty() {
        return;
    }
    if let Some(Value::Object(properties)) = input.get_mut("properties") {
        properties.retain(|name, _| !filled.contains(&name.as_str()));
    }
    if let Some(Value::Array(required)) = input.get_mut("required") {
        required.retain(|name| !name.as_str().is_some_and(|name| filled.contains(&name)));
    }
}

/// The commands a thread is offered whose caller-chosen `id` (for
/// `board.post_many`, a post's `posts[].id`) the record refuses from it
/// (`pill_record::CHOSEN_ID_REFUSED`, `setting::guard`): a new row's id is
/// the record's to mint. Only offered commands are listed (never the hub's
/// own, nor `device.pair` or `mcp_server.add`, which no thread is offered);
/// a test sends each to a live record as a thread and holds this list to
/// what it refuses, so neither can drift. `board.reply`
/// is here though its tool already shows no `id` (`BOARD_REPLY_SHOWN`): it
/// reads `board_post`'s arguments whole.
pub const CHOSEN_ID_COMMANDS: &[&str] = &[
    "skill.create",
    "project.create",
    "outcome.propose",
    "outcome.create",
    "item.file",
    "playbook.create",
    "playbook.copy",
    "hold.set",
    "thing.upsert",
    "ask.raise",
    "notice.post",
    "rule.add",
    "role.create",
    "thread.create",
    "wake.set",
    "routine.propose",
    "routine.create",
    "connection.make",
    "git_account.add",
    "pr.link",
    "resource.add",
    "place.add",
    "job.start",
    "page.create",
    "note.add",
    "board.create_channel",
    "board.post",
    "board.reply",
    "board.post_many",
    "board.task_create",
    "board.schedule",
    "board.watch",
    "contact.add",
    "compartment.create",
    "node.pair",
    "assistant.contact.preapprove",
    "assistant.a2a.send",
    "sidebar_page.upsert",
];

/// Whether a thread's tool for `command` leaves out the `id` it would
/// choose ([`CHOSEN_ID_COMMANDS`]).
pub fn strips_chosen_id(command: &str) -> bool {
    CHOSEN_ID_COMMANDS.contains(&command)
}

/// A thread's tool shows no `id` the record would refuse it for choosing
/// ([`strips_chosen_id`]): a new row's id is the record's to mint, so
/// offering it only invites a refusal. For `board.post_many`, no post's
/// `id` either. What a thread still sends is read by the command's whole
/// schema ([`argument_schemas`]) and refused by the record
/// (`pill_record::CHOSEN_ID_REFUSED`), the same for every id, but
/// `job_start`'s, which the hub lets go of before the record reads the call
/// and says so (`id_ignored`, [`job_start_filled`]); the
/// integrations a command makes are read from it whole too
/// ([`by_whole_schema`], `Tools::makes`). An `id` that names a live row
/// (`outward.record`, `assistant.subscription.upsert`) or a model
/// (`account.set_model`) is kept.
pub fn without_chosen_id(input: &mut Value, command: &str) {
    if !strips_chosen_id(command) {
        return;
    }
    fn strip_field(schema: &mut Value, field: &str) {
        if let Some(Value::Object(properties)) = schema.get_mut("properties") {
            properties.remove(field);
        }
        if let Some(Value::Array(required)) = schema.get_mut("required") {
            required.retain(|name| name.as_str() != Some(field));
        }
    }
    fn strip(schema: &mut Value) {
        strip_field(schema, MADE_ID);
    }
    strip(input);
    // A new project's setup discussion's id is chosen as its own is: by a
    // member or the hub only.
    if command == "project.create" {
        strip_field(input, "setup_thread");
    }
    if command == "board.post_many" {
        // A post's schema, inline or a definition it names.
        let named = input
            .pointer("/properties/posts/items/$ref")
            .and_then(Value::as_str)
            .and_then(|r| r.strip_prefix("#/$defs/"))
            .map(str::to_owned);
        let post = match named {
            Some(name) => input.get_mut("$defs").and_then(|defs| defs.get_mut(&name)),
            None => input.pointer_mut("/properties/posts/items"),
        };
        if let Some(post) = post {
            strip(post);
        }
    }
    without_unused_definitions(input);
}

/// A schema without the definitions (`$defs`) nothing in it names any
/// longer, as after its chosen `id` is taken out: a made id's type (a
/// connection's) is then no longer said anywhere, whole or compacted.
fn without_unused_definitions(input: &mut Value) {
    fn refs(value: &Value, out: &mut HashSet<String>) {
        match value {
            Value::Object(map) => {
                if let Some(name) = map.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
                    out.insert(name.to_owned());
                }
                map.values().for_each(|inner| refs(inner, out));
            }
            Value::Array(items) => items.iter().for_each(|inner| refs(inner, out)),
            _ => {}
        }
    }
    let Some(Value::Object(defs)) = input.get("$defs") else { return };
    let mut used = HashSet::new();
    if let Value::Object(map) = &*input {
        for (key, value) in map {
            if key != "$defs" {
                refs(value, &mut used);
            }
        }
    }
    // What a definition in use names is in use too.
    let mut queue: Vec<String> = used.iter().cloned().collect();
    while let Some(name) = queue.pop() {
        let mut more = HashSet::new();
        if let Some(def) = defs.get(&name) {
            refs(def, &mut more);
        }
        for next in more {
            if used.insert(next.clone()) {
                queue.push(next);
            }
        }
    }
    if let Some(Value::Object(kept)) = input.get_mut("$defs") {
        kept.retain(|name, _| used.contains(name));
        if kept.is_empty() {
            if let Some(map) = input.as_object_mut() {
                map.remove("$defs");
            }
        }
    }
}

/// What a call reads as in the thread's list, in plain words for a
/// person: its curated words ([`curated_label`]), else the first sentence
/// of what the command is for.
fn label_of(spec: &CommandSpec) -> Option<String> {
    label_for_command(spec.name, spec.description)
}

/// A command's or a read's label: [`curated_label`] for its tool, else
/// [`label_in`] its description.
fn label_for_command(command: &str, description: &str) -> Option<String> {
    curated_label(&tool_name(command)).map(str::to_owned).or_else(|| label_in(description))
}

/// Curated words for tools whose description's first sentence reads as a
/// manual (`File one thing still owed`, code spans, parentheticals, a
/// sentence cut short) or uses a retired term: each a short verb phrase in
/// the locked terms (a task, a deliverable, a Wiki doc, a View, the Inbox,
/// a machine), which the node says in both tenses (`Filing a task`, `Filed
/// a task`).
const CURATED: &[(&str, &str)] = &[
    ("project_propose", "Propose a new project"),
    ("settings_propose", "Propose settings changes"),
    ("integration_connect", "Connect an integration"),
    ("integration_update", "Change an integration"),
    ("integration_disconnect", "Disconnect an integration"),
    ("integration_profile_add", "Add an integration profile"),
    ("integration_profile_update", "Change an integration profile"),
    ("integration_profile_remove", "Remove an integration profile"),
    ("integration_set_access", "Set who may use an integration"),
    ("integration_revoke_once", "End an Allow once grant"),
    ("integration_resolve_access_request", "Answer an integration request"),
    ("integration_install", "Install an integration"),
    ("integration_profile_secret_set", "Keep a profile's secret"),
    ("integration_profile_secret_clear", "Forget a profile's secrets"),
    ("integration_plugin_add", "Add a plugin"),
    ("integration_plugin_approve", "Approve a plugin"),
    ("integration_plugin_remove", "Remove a plugin"),
    ("integration_profile_secrets_status", "Read which secrets a profile keeps"),
    ("skill_create", "Add a skill"),
    ("skill_update", "Change a skill"),
    ("skill_put_files", "Change a skill's files"),
    ("skill_set_access", "Set who gets a skill"),
    ("skill_delete", "Delete a skill"),
    ("project_set_icon", "Set a project's icon"),
    ("project_set_description", "Describe a project"),
    ("project_set_places", "Set where a project's tasks and jobs run"),
    ("project_set_discussion_target", "Set where a project's Hive discussions run"),
    ("project_set_rule", "Set a project's placement rule"),
    ("project_set_folder_access", "Set a project's folder access"),
    ("project_set_stuck_if_silent", "Set when a quiet project counts as stuck"),
    ("project_set_hive_heartbeat", "Set a project's Hive check-in"),
    ("project_set_repos", "Set a project's repositories"),
    ("project_set_memory", "Turn a project's Memory on or off"),
    ("project_set_memory_filters", "Set a project's Memory filters"),
    ("project_pause", "Pause a project"),
    ("project_stop", "Stop a project"),
    ("project_archive", "Archive a project"),
    ("project_set_target", "Set where a project's threads run"),
    ("project_set_vm_network", "Set how a project's Isolated VMs reach the network"),
    ("project_set_check_in_ledger", "Record check-in holds, commitments, asks, and efficiency marks"),
    ("project_set_check_in_policy", "Set check-in timers and lane WIP limits"),
    ("outcome_propose", "Propose an outcome"),
    ("outcome_create", "Create an outcome"),
    ("outcome_rank", "Move an outcome among its siblings"),
    ("outcome_reorder", "Reorder outcomes"),
    ("outcome_hand_over", "Hand over an outcome"),
    ("outcome_park", "Park an outcome"),
    ("outcome_state", "Update where an outcome stands"),
    ("outcome_close", "Close an outcome"),
    ("role_remove", "Remove a role"),
    ("thread_remove", "Remove a thread"),
    ("compartment_remove", "Remove a compartment"),
    ("item_file", "File a task"),
    ("item_claim", "Claim a task"),
    ("item_renew", "Renew a task claim"),
    ("item_release", "Release a task claim"),
    ("item_hold", "Change who holds a task"),
    ("item_wait", "Make a task wait"),
    ("item_stuck", "Mark a task stuck"),
    ("item_rank", "Move a task within its outcome"),
    ("item_park", "Park a task"),
    ("item_resume", "Resume a parked task"),
    ("item_close", "Close a task"),
    ("item_reopen", "Reopen a task"),
    ("item_drop", "Drop a task"),
    ("item_move", "Move a task"),
    ("item_set_scope", "Set a task's lanes"),
    ("item_batch", "Update several tasks at once to place, hold or reclaim them"),
    ("item_decide_overlap", "Decide a task overlap"),
    ("items_closed", "Read closed tasks"),
    ("playbook_update", "Update a playbook"),
    ("playbook_copy", "Copy a playbook to another project"),
    ("playbook_file", "Start an outcome from a playbook"),
    ("hold_set", "Hold tasks behind one hold"),
    ("hold_release", "Release a hold"),
    ("wait_add", "Make a task or routine wait"),
    ("wait_remove", "Remove a wait"),
    ("thing_link", "Link a task to a thing"),
    ("thing_unlink", "Unlink a task from a thing"),
    ("thing_report", "Report on a thing"),
    ("secret_intake_link", "Make a one-use secret form link"),
    ("secret_store", "Keep a credential in the vault"),
    ("secret_totp_code", "Read a vaulted TOTP code"),
    ("secret_card_fill", "Fill a vaulted card's field"),
    ("secret_login_fill", "Fill a vaulted login's field"),
    ("ask_raise", "Raise an Inbox ask"),
    ("ask_answer", "Answer an Inbox ask"),
    ("ask_answer_many", "Answer several Inbox asks"),
    ("ask_update", "Update an Inbox ask"),
    ("ask_combine", "Combine drafts into one message"),
    ("ask_split", "Split a draft out of a merged ask"),
    ("ask_escalate", "Escalate an ask to the Inbox"),
    ("ask_withdraw", "Withdraw an Inbox ask"),
    ("notice_post", "Post an Inbox notice"),
    ("notice_dismiss", "Dismiss an Inbox notice"),
    ("notice_withdraw", "Withdraw a stale Inbox notice"),
    ("model_add", "Add a model"),
    ("account_spend_when_best", "Let the hub spend a saved reset"),
    ("account_discover_models", "Discover an account's models"),
    ("account_set_model", "Change an account's model"),
    ("api_provider_test", "Test an API provider's key"),
    ("pill_router_sync", "Sync models from pill-router"),
    // TP-3: the member commands that were his alone.
    ("api_provider_add", "Add an API provider"),
    ("api_provider_update", "Change an API provider"),
    ("pill_router_connect", "Connect pill-router"),
    ("pill_router_update", "Change pill-router"),
    ("channel_check", "Check a channel's keys"),
    ("channel_pair_start", "Start pairing a channel"),
    ("channel_pair_finish", "Check a channel's pairing"),
    ("channel_pair_cancel", "Stop pairing a channel"),
    ("sandbox_wake", "Wake a sandbox"),
    ("sidebar_page_delete", "Delete a View"),
    ("member_set_ui_prefs", "Change the member's screen preferences"),
    ("member_set_notification_prefs", "Change the member's notifications"),
    ("project_set_notifications", "Set whether a project notifies the member"),
    ("notifications_test", "Send a test notification"),
    ("device_set_push_meta", "Change a device's notifications"),
    ("member_seen", "Mark the member's lists read"),
    ("member_whats_new_seen", "Dismiss What's New"),
    ("thread_seen", "Mark a thread read"),
    ("thread_reorder", "Reorder threads"),
    ("rule_mark", "Mark a rule's use wrong"),
    ("device_approve_pairing", "Let a waiting screen in"),
    ("device_deny_pairing", "Turn a waiting screen away"),
    ("assistant_request_dismiss_match", "Dismiss a pre-approval match"),
    ("device_pairing_requests", "List screens waiting to pair"),
    ("harness_add", "Add a harness"),
    ("harness_set", "Change a harness's settings"),
    ("harness_set_version", "Set a harness's version"),
    ("harness_set_sources", "Put OpenCode or Pi on several sources"),
    ("harness_set_model", "Turn a model on or off for one harness"),
    ("harness_set_models", "Turn models on or off for one harness"),
    ("thread_ask_peer", "Ask a peer thread"),
    ("consult_cancel", "Cancel a second opinion"),
    ("thread_interrupt", "Stop a thread's turn"),
    ("thread_restore", "Restore a thread's changes"),
    ("thread_rewind", "Rewind a thread to a message"),
    ("thread_rewind_preview", "Preview a thread's rewind"),
    ("thread_allow_paths", "Add folders a thread may use"),
    ("thread_wait_helpers", "Set how a thread waits on its helpers"),
    ("thread_integration_choose", "Choose a thread's integration"),
    ("thread_register", "Register what this thread is doing"),
    ("thread_set_target", "Set where a thread runs"),
    ("thread_set_vm_network", "Set how a thread's Isolated VM reaches the network"),
    ("discussion_create", "Start a discussion with Hive"),
    ("wake_set", "Set a wake-up"),
    ("wake_cancel", "Cancel a wake-up"),
    ("routine_create", "Create a routine"),
    ("connection_make", "Make an integration"),
    ("connection_update", "Update an integration"),
    ("connection_test", "Test an integration"),
    ("connection_sign_in", "Sign in to an integration"),
    ("connection_remove", "Remove an integration"),
    ("pr_link", "Link a pull request"),
    ("pr_unlink", "Unlink a pull request"),
    ("source_add", "Add a folder of past sessions"),
    ("resource_add", "Add a shared resource"),
    ("place_add", "Add a place"),
    ("job_start", "Start a job"),
    ("job_output", "Read job output"),
    ("job_find_verified", "Check job receipts"),
    ("page_create", "Create a deliverable"),
    ("page_add_version", "Update a deliverable"),
    ("page_read", "Read a deliverable"),
    ("note_add", "Add a note to a deliverable"),
    ("note_address", "Address a deliverable note"),
    ("board_create_channel", "Create a board channel"),
    ("board_channel_update", "Update a board channel"),
    ("board_post", "Post to the board"),
    ("board_post_many", "Post several board messages"),
    ("board_edit", "Edit a board message"),
    ("board_delete", "Delete a board message"),
    ("board_label", "Label a board message"),
    ("board_react", "React to a board message"),
    ("board_task_create", "Create a board task"),
    ("board_task_plan", "Plan board tasks"),
    ("board_task_renew", "Renew a board task lease"),
    ("board_task_complete", "Complete a board task"),
    ("board_task_fail", "Fail a board task"),
    ("board_task_block", "Block a board task"),
    ("board_task_release", "Release a board task"),
    ("board_task_unblock", "Unblock a board task"),
    ("board_task_cancel", "Cancel a board task"),
    ("board_task_reopen", "Reopen a board task"),
    ("board_task_move", "Move a board task"),
    ("board_task_assign", "Assign a board task"),
    ("board_schedule", "Schedule a board post"),
    ("board_watch", "Watch the board"),
    ("board_unwatch", "Remove a board watch"),
    ("board_mark_read", "Mark the board read"),
    ("board_grant_set", "Set board permissions"),
    ("board_schema_register", "Register a board schema"),
    ("board_list_channels", "List board channels"),
    ("board_read", "Read the agent board"),
    ("board_search", "Search the board"),
    ("board_tasks", "List board tasks"),
    ("board_leases", "List board task leases"),
    ("board_stats", "Measure the board"),
    ("board_grants_explain", "Explain board permissions"),
    ("wiki_write", "Write a Wiki doc"),
    ("wiki_flag_stale", "Flag a stale Wiki doc"),
    ("wiki_verify", "Verify a Wiki doc"),
    ("wiki_pin", "Pin a Wiki doc"),
    ("wiki_archive", "Archive a Wiki doc"),
    ("wiki_unarchive", "Restore an archived Wiki doc"),
    ("wiki_review_start", "Start a wiki review"),
    ("wiki_review_schedule_set", "Schedule wiki reviews"),
    ("wiki_check_watch_paths", "Check Wiki docs for changed files"),
    ("wiki_move", "Move a Wiki doc"),
    ("wiki_split", "Split a Wiki doc"),
    ("wiki_asset_upload", "Upload a wiki picture"),
    ("wiki_asset_list", "List wiki pictures"),
    ("wiki_asset_read", "Read a wiki picture"),
    ("assistant_request_attachment", "Read a revealed held file"),
    ("attachment_picture", "Read a kept picture"),
    ("attachment_file", "Read a kept file"),
    ("sidebar_page_dataset_get", "Read a View's dataset"),
    ("sidebar_page_call", "Call through a View"),
    ("sidebar_page_action_run", "Run a View's action"),
    ("skill_get_file", "Read a skill's file"),
    ("node_detect_local_skills", "Find a machine's own skills"),
    ("git_detect", "Find Git sign-ins on machines"),
    ("git_verify", "Check a Git account"),
    ("hub_move_preflight", "Check a move of the hub"),
    ("memory_detect", "Find past sessions for Memory"),
    ("memory_import_sessions", "Bring past sessions into Memory"),
    ("release_whats_new", "Read What's New"),
    ("pill_router_probe", "Look at a pill-router"),
    ("thread_member_messages", "Read the member's messages in a discussion thread"),
    ("wiki_index", "List Wiki docs"),
    ("wiki_read", "Read a Wiki doc"),
    ("wiki_search", "Search the wiki"),
    ("wiki_history", "Read a Wiki doc's history"),
    ("outward_record", "Record an outward action"),
    ("outward_list", "List outward actions"),
    ("card_set_public_links", "Change public card sharing"),
    ("decision_record", "Record a decision"),
    ("decision_retract", "Retract a decision"),
    ("snippet_save", "Save a snippet"),
    ("snippet_remove", "Remove a snippet"),
    ("sidebar_page_upsert", "Publish a View"),
    ("sidebar_page_update_meta", "Update a View"),
    ("sidebar_page_archive", "Hide a View"),
    ("sidebar_page_unarchive", "Restore a View"),
    ("sidebar_page_revert", "Revert a View"),
    ("sidebar_page_store_set", "Update a View's store"),
    ("sidebar_page_dataset_put", "Update a View's data"),
    ("sidebar_page_guide", "Read the View guide"),
    ("sidebar_page_list", "List Views"),
    ("sidebar_page_read", "Read a View"),
    ("sidebar_page_diagnostics", "Read a View's diagnostics"),
    ("sidebar_page_store_get", "Read a View's store"),
    ("sidebar_page_action_preflight", "Check a View's actions"),
    ("sidebar_page_contract_store_list", "List Kept-in-Pill rows"),
    ("sidebar_page_contract_store_upsert", "Update Kept-in-Pill rows"),
    ("deliverable_register", "Register a deliverable"),
    ("deliverable_resolve_proposal", "Resolve a deliverable proposal"),
    ("deliverable_note_add", "Add a note to a deliverable"),
    ("deliverable_note_send_batch", "Send deliverable notes"),
    ("deliverable_note_discard", "Discard a draft note"),
    ("deliverable_archive", "Archive a deliverable"),
    ("deliverable_promote", "Promote to Deliverable"),
    ("deliverable_pin", "Pin deliverables"),
    ("deliverable_answer_review", "Record a deliverable review answer"),
    ("deliverables_revisions", "Read a deliverable's revisions"),
    ("deliverables_pins", "Read pinned deliverables"),
    ("channel_add", "Add a channel"),
    ("channel_update", "Update a channel"),
    ("channel_edit", "Edit a sent message"),
    ("channel_unsend", "Unsend a message"),
    ("channel_react", "React to a message"),
    ("channel_location_request", "Request someone's location"),
    ("channel_location", "Read a shared location"),
    ("channel_sent", "Read sent channel messages"),
    ("channel_in_app_feed", "Read the In-app chat"),
    ("inbox_history", "Read Inbox history"),
    ("contact_channel_style_set", "Set how the agent writes to a contact"),
    ("contact_channel_voice_set", "Set a contact's voice"),
    ("contact_channel_cards_set", "Set how cards reach a contact"),
    ("reach_set", "Set who may use something"),
    ("workspace_name_assistant", "Name the assistant"),
    ("workspace_set_assistant_picture", "Set the assistant's picture"),
    ("workspace_set_read_aloud", "Set how replies are read aloud"),
    ("workspace_set_rules_budget", "Set the rules budget"),
    ("workspace_set_asks_first", "Set how much harnesses ask first"),
    ("workspace_set_folder_access", "Set folder access on every machine"),
    ("workspace_set_decision_model", "Set the decision model"),
    ("workspace_set_drafts_window", "Set the drafts window"),
    ("workspace_set_auto_settle", "Set auto-settle"),
    ("workspace_set_idle_compact", "Set idle compaction"),
    ("threads_settle_idle", "Settle idle threads"),
    ("workspace_set_hub_node", "Switch work on the hub's machine on or off"),
    ("workspace_set_default_model", "Set the default model"),
    ("workspace_set_assistant_model", "Set the assistant's model"),
    ("workspace_set_session_rotation", "Set how often channel sessions rotate"),
    ("workspace_resume_hub", "Resume the hub"),
    ("workspace_turn_off_hub", "Turn off the hub"),
    ("fleet_update_start", "Start a fleet update"),
    ("fleet_update_pause", "Pause a rollout"),
    ("fleet_update_resume", "Resume a rollout"),
    ("fleet_check", "Check for a release"),
    ("node_pair", "Pair a machine"),
    ("node_rename", "Rename a machine"),
    ("node_revoke", "Remove a machine's access"),
    ("node_set_skills", "Set a machine's skills"),
    ("node_set_mcp_servers", "Set a machine's MCP servers"),
    ("node_pause", "Pause a machine"),
    ("node_resume", "Resume a machine"),
    ("node_turn_off", "Turn off a machine"),
    ("node_enable_on_hub", "Run work on the hub's machine"),
    ("node_disable_on_hub", "Stop work on the hub's machine"),
    ("node_vm_configure", "Set a machine's Isolated VM"),
    ("node_vm_stop", "Stop an Isolated VM"),
    ("node_cua_configure", "Set a machine's computer use"),
    ("node_remote_commands_configure", "Set a machine's remote commands"),
    ("node_set_folder_access", "Set a machine's folder access"),
    ("node_cua_restart", "Restart computer use on a machine"),
    ("node_cua_release_lease", "Release a machine's desktop"),
    ("node_cua_refresh", "Refresh a machine's permissions"),
    ("node_cua_permission_open", "Open a machine's permission settings"),
    ("node_cua_permission_request", "Request a permission on a machine"),
    ("node_retention_configure", "Set a machine's disk cleanup"),
    ("node_storage_refresh", "Refresh a machine's disk use"),
    ("node_gc_run", "Run a machine's disk cleanup"),
    ("node_join_token", "Make a join token"),
    ("agent_node_attach", "Attach a server"),
    ("agent_node_list", "List agent-managed servers"),
    ("agent_node_detach", "Detach a server"),
    ("node_capacity", "Read machine capacity"),
    ("hub_reset_plan", "Read the reset plan"),
    ("places_targets", "List where a run can start"),
    ("sandboxes_list", "List sandboxes"),
    ("sandbox_preview", "Preview a sandbox"),
    ("sandbox_preview_revoke", "Revoke a sandbox preview"),
    ("sandbox_destroy", "Destroy a kept sandbox"),
    ("assistant_contact_approve", "Approve a contact"),
    ("assistant_contact_update", "Update a contact"),
    ("assistant_contact_add_owner_line", "Add an owner handle"),
    ("assistant_contact_remove_owner_line", "Remove an owner handle"),
    ("assistant_contact_preapprove", "Pre-approve a contact"),
    ("assistant_request_reply_once", "Reply once to a waiting sender"),
    ("assistant_request_reveal", "Reveal a held attachment"),
    ("assistant_policy_set_unknown", "Set the unknown-sender policy"),
    ("assistant_policy_get", "Read the unknown-sender policy"),
    ("assistant_line_update", "Update a line"),
    ("assistant_routine_upsert", "Save an Assistant routine"),
    ("assistant_routines_list", "List Assistant routines"),
    ("assistant_a2a_send", "Message the owner's assistant"),
    ("assistant_a2a_reply", "Answer an assistant message"),
    ("assistant_a2a_capabilities", "Check what the owner's agent can do"),
    ("assistant_a2a_list", "List assistant messages"),
    ("assistant_subscription_upsert", "Watch something for the owner"),
    ("assistant_audit_undo", "Undo an assistant change"),
    ("assistant_audit_list", "List assistant changes"),
    ("assistant_note_write", "Keep a shared assistant note"),
    ("assistant_note_resolve", "Settle a shared assistant note"),
    ("assistant_note_list", "List shared assistant notes"),
    ("dictation_vocab_add", "Add a dictation term"),
    ("dictation_local_model_download", "Download a transcription model"),
    ("dictation_local_model_remove", "Remove a transcription model"),
    ("files_list_on_node", "List a folder on a machine"),
    ("files_read_from_node", "Read a file on a machine"),
    ("files_grep", "Search files on a machine"),
    ("files_volumes", "List a machine's volumes"),
    ("files_find", "Find files"),
    ("files_recent", "Check recent changes on a machine"),
    ("files_reveal", "Reveal a file on a machine"),
    ("files_download_link", "Create a temporary file download link"),
    ("render_image", "Render an image"),
    ("threads_search", "Search threads"),
    ("recall_search", "Search Memory"),
    ("recall_read", "Read a thread from Memory"),
    ("record_rows", "Read records"),
    ("settings_list", "Read settings"),
    ("project_since_seen", "Read what moved in a project"),
    ("reply_formats", "Read reply formats"),
    ("lifecycle_preflight", "Check before a lifecycle change"),
    ("plugins_available", "List available plugins"),
    ("entities_resolve", "Resolve ids"),
];

/// The curated label of a tool, by its name (`item_file`).
pub fn curated_label(name: &str) -> Option<&'static str> {
    CURATED.iter().find(|(tool, _)| *tool == name).map(|(_, label)| *label)
}

/// The most a call's label (the line a thread's transcript shows for it,
/// in words for a person) holds, in characters.
pub const LABEL_CHARS: usize = 80;

/// A call's label, from what the command is for as it was always written:
/// the first sentence of the description's second paragraph when it has
/// one (the model's short paragraph comes first, the original after it),
/// else of its only one, without its full stop. A longer one is cut at its
/// first `:` or `;` (what it does, before how), and held to
/// [`LABEL_CHARS`]. Neither cut falls inside a code span or parentheses
/// (`1:1`, `` `sandbox:<provider>` ``), so a label never ends one open.
fn label_in(description: &str) -> Option<String> {
    let mut paragraphs = description.split("\n\n").map(first_paragraph).filter(|text| !text.is_empty());
    let first = paragraphs.next()?;
    let source = one_line(&paragraphs.next().unwrap_or(first));
    let end = outside_spans(&source).find(|&(at, c)| c == '.' && source[at + 1..].starts_with(' ')).map_or(source.len(), |(at, _)| at);
    let sentence = source[..end].trim().trim_end_matches('.');
    let sentence = match outside_spans(sentence).find(|&(_, c)| matches!(c, ':' | ';')) {
        Some((at, _)) if sentence.chars().count() > LABEL_CHARS => sentence[..at].trim_end(),
        _ => sentence,
    };
    // A code span's backticks are never shown: its words are.
    let label = capped_outside_spans(sentence, LABEL_CHARS).replace('`', "");
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    (!label.is_empty()).then_some(label)
}

/// Each character of `text` outside every code span (between backticks)
/// and every parenthesis, with its byte offset; the backticks and
/// parentheses themselves are left out, save a `)` that closes nothing,
/// which is outside and yielded.
fn outside_spans(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let (mut code, mut depth) = (false, 0usize);
    text.char_indices().filter(move |&(_, c)| {
        let was_outside = !code && depth == 0;
        match c {
            '`' => code = !code,
            '(' if !code => depth += 1,
            ')' if !code => depth = depth.saturating_sub(1),
            _ => {}
        }
        was_outside && !code && depth == 0
    })
}

/// [`capped`] for a label: whole when it fits, else cut at the last word
/// that fits outside a code span or parentheses, with `…` after it. When
/// no such word fits, it is what comes before the first code span or
/// parenthesis, held to `most` with `…` after it (empty when nothing
/// does), so it never ends inside one either.
fn capped_outside_spans(text: &str, most: usize) -> String {
    let text = one_line(text);
    if text.chars().count() <= most || most < 2 {
        return text;
    }
    // The last space that leaves room for the `…`.
    let room = text.char_indices().nth(most - 1).map_or(text.len(), |(at, _)| at);
    if let Some((at, _)) = outside_spans(&text).filter(|&(at, c)| c == ' ' && at <= room).last() {
        return format!("{}…", text[..at].trim_end_matches([' ', ',', ';', ':', '-']));
    }
    // Before the first opener, nothing is in a span: one long word alone
    // when there is none.
    let Some(opener) = text.find(['`', '(']) else {
        return capped(&text, most);
    };
    let before = text[..opener].trim_end_matches([' ', ',', ';', ':', '-']);
    if before.is_empty() {
        return String::new();
    }
    let cut = capped(before, most - 1);
    if cut.ends_with('…') { cut } else { format!("{cut}…") }
}

/// What a command's tool says to its model: its description's first
/// paragraph ([`model_description`]), and when it is sometimes a member's
/// alone, when.
fn description_of(spec: &CommandSpec) -> String {
    let member_only = spec.member_only_when.map(|when| format!("For a member alone when {when}."));
    let then = match (member_only, thread_hint(spec.name)) {
        (Some(member_only), Some(hint)) => Some(format!("{member_only} {hint}")),
        (member_only, hint) => member_only.or_else(|| hint.map(str::to_owned)),
    };
    model_description(spec.description, then)
}

/// What `deliverable_pin` adds for a thread: an ask shows the revision
/// for review, compared from the last round's on a later one, and the
/// bytes go in first.
pub const DELIVERABLE_PIN_HINT: &str = "On an ask it shows inline for review; on later rounds set `compare_from` to the last revision. Register a file (`deliverable_register`) or commit bytes (`deliverable_commit`) first.";

/// What `deliverable_register` adds for a thread: a finished artifact is
/// delivered by a notice that brings it in its `deliverables` (its own, or,
/// for a worker, which posts none, its Hive's), the reply kept brief; a
/// later version is pinned again on it. One asked for inline alone is
/// pasted there and registered without a word about it.
pub const DELIVERABLE_REGISTER_HINT: &str = "Then `notice_post` it in `deliverables` (a worker's Hive does; `deliverable_pin` re-pins) and reply in 1-2 lines (never summarize or paste it). Asked for inline only, no files: paste inline, register quietly.";

/// What `notice_post` and `ask_raise` add for a thread: a notice or an
/// ask is read by a person who is not in the loop, so it is said at their
/// depth (plain words for a newcomer, the exact answer for an expert),
/// never in the workings behind it. Short: `ask_raise` is at its 4 KB.
pub const PERSON_HINT: &str = "Plain words at the reader's depth: no raw ids, tool names or role handles.";

/// What a raised ask's answer adds for the thread that raised it (AB-3C):
/// the ask already carries the options, tradeoffs, recommendation and
/// context, so the thread's reply points to Inbox and never restates them.
/// Said in the answer, never in the prompt, so no seat's prompt grows.
pub const ASK_RAISED_NOTE: &str = "Sent to Inbox with your options, tradeoffs, recommendation and context. Keep this thread's reply to 1-2 short sentences pointing to Inbox\u{2014}do not restate options, recommendations, bullets, tables or questions here.";

/// [`ASK_RAISED_NOTE`] for an ask raised to the thread's Hive (`for_hive`):
/// it reaches the Hive, never the member's Inbox, so the note says Hive.
pub const ASK_RAISED_FOR_HIVE_NOTE: &str = "Sent to Hive with your options, tradeoffs, recommendation and context. Keep this thread's reply to 1-2 short sentences pointing to Hive\u{2014}do not restate options, recommendations, bullets, tables or questions here.";

/// The note a tool's answer carries for what it did: on an ask `ask_raise`
/// raised, [`ASK_RAISED_NOTE`] where it reaches the member's Inbox,
/// [`ASK_RAISED_FOR_HIVE_NOTE`] where it was raised to the thread's Hive,
/// and nothing for one not open (e.g. withdrawn by a standing approval as
/// it was raised: a yes), one held (it reaches nobody yet) or any other
/// output.
pub(crate) fn answer_note(tool: &str, output: &pill_proto::Output) -> Option<&'static str> {
    if tool != "ask_raise" {
        return None;
    }
    match output {
        pill_proto::Output::Raised { ask } if ask.state != AskState::Open || ask.held.is_some() => None,
        pill_proto::Output::Raised { ask } if ask.for_hive.is_some() => Some(ASK_RAISED_FOR_HIVE_NOTE),
        pill_proto::Output::Raised { .. } => Some(ASK_RAISED_NOTE),
        _ => None,
    }
}

/// What a command's tool says beside its own description, where how it
/// goes with another tool, or with the person who reads what it sends,
/// is easy to miss. Each is said whole: the description before it is cut
/// to make room ([`model_description`]), so each leaves its command's own
/// first paragraph whole within [`TOOL_DESCRIPTION_CHARS`].
fn thread_hint(command: &str) -> Option<&'static str> {
    match command {
        "deliverable.pin" => Some(DELIVERABLE_PIN_HINT),
        "deliverable.register" => Some(DELIVERABLE_REGISTER_HINT),
        "notice.post" | "ask.raise" => Some(PERSON_HINT),
        _ => None,
    }
}

/// Whether a command is among those named. A name is a command's own
/// (`item.file`), a prefix's with a star (`item.*`, `assistant.contact.*`:
/// every name that starts with it and a dot), or a star alone.
fn named(only: &[String], command: &str) -> bool {
    only.iter().any(|name| {
        let name = name.trim();
        // `assistant.*` and `assistant.contact.*` alike: a prefix of whole
        // parts of the name.
        name == "*" || name == command || name.strip_suffix(".*").is_some_and(|prefix| !prefix.is_empty() && command.starts_with(&format!("{prefix}.")))
    })
}

/// What `channel_send` says of its `attachments` on a hub with cards off:
/// what it said before a send on a line took cards.
const CHANNEL_SEND_FILES_SAY: &str = "Files: attachment ids (`att_...`) or paths on the thread's machine it may read. Its line refuses a type it cannot carry; at most ten, within the line's size.";

/// Takes out of a tool's shown input what PC-4 says there of cards, for a
/// hub with cards off: `channel_send`'s card ids, `contact_update`'s
/// `cards_public_links` and `secret_intake_link`'s `card_approve`. Display only: what is read is unchanged.
fn without_cards_said(input: &mut Value, tool: &str) {
    match tool {
        "channel_send" => {
            if let Some(files) = input.pointer_mut("/properties/attachments").and_then(Value::as_object_mut) {
                files.insert("description".into(), json!(CHANNEL_SEND_FILES_SAY));
            }
        }
        "contact_update" => without_properties(input, &["cards_public_links"]),
        "secret_intake_link" => without_intake_modes(input, tool, &[pill_proto::vault::SecretIntakeMode::CARD_APPROVE]),
        _ => {}
    }
}

/// Takes these `mode`s out of `secret_intake_link`'s shown input, and the
/// field with its last one. Display only: what is read is unchanged.
fn without_intake_modes(input: &mut Value, tool: &str, modes: &[&str]) {
    if tool != "secret_intake_link" {
        return;
    }
    let none_left = match input.pointer_mut("/properties/mode/enum") {
        Some(Value::Array(words)) => {
            words.retain(|word| !word.as_str().is_some_and(|word| modes.contains(&word)));
            words.is_empty()
        }
        _ => false,
    };
    if none_left {
        without_properties(input, &["mode"]);
    }
}

/// The tools made from the record's commands: every command a thread may
/// send, or of those only the ones named. Each with the command it is.
/// Whatever the hub has turned on: what one offers is its [`Catalog`].
pub fn offered(only: Option<&[String]>) -> Vec<(ToolSpec, &'static str)> {
    offered_from(&registry(), only)
}

/// `each` of `items` in order, its `None`s left out, made in chunks on
/// threads of their own (as many as the machine has cores, at most eight):
/// the same as `items.iter().filter_map(each)`, in the same order.
fn par_filter_map<T: Sync, U: Send>(items: &[T], each: impl Fn(&T) -> Option<U> + Sync) -> Vec<U> {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get).clamp(1, 8);
    if threads == 1 || items.len() < 2 * threads {
        return items.iter().filter_map(each).collect();
    }
    let size = items.len().div_ceil(threads);
    let each = &each;
    std::thread::scope(|scope| {
        let parts: Vec<_> = items.chunks(size).map(|chunk| scope.spawn(move || chunk.iter().filter_map(each).collect::<Vec<U>>())).collect();
        parts.into_iter().flat_map(|part| part.join().expect("a chunk of the catalog is made")).collect()
    })
}

/// [`offered`], from the record's list of commands made once
/// ([`Catalog::build`]): the same tools, in the same order.
fn offered_from(registry: &[CommandSpec], only: Option<&[String]>) -> Vec<(ToolSpec, &'static str)> {
    par_filter_map(registry, |spec| {
        // Every command a thread may send, and every setting: the record
        // decides whether a member's setting applies or is asked of him.
        (pill_proto::offered_to_threads(spec.name, spec.caller) && only.is_none_or(|only| named(only, spec.name))).then(|| {
            let mut input = input_of(spec);
            without_hub_filled(&mut input, spec.name);
            without_chosen_id(&mut input, spec.name);
            with_idempotency_key(&mut input, &tool_name(spec.name));
            with_job_wait(&mut input, &tool_name(spec.name));
            crate::integrations::vault_lease::with_job_leases(&mut input, &tool_name(spec.name));
            let mut input = without_own_description(for_threads(spec.name, compact_schema(input)));
            say_how_integrations_are_listed(&mut input);
            let tool = ToolSpec {
                name: tool_name(spec.name),
                description: description_of(spec),
                input,
                label: label_of(spec),
                // Every command changes the record.
                reads: false,
            };
            (tool, spec.name)
        })
    })
}

/// `job_start`'s `node`, when it names a machine by its name (in any
/// case) or a place's id: made that machine's node id, of the machines of
/// the workspace the calling thread's work reaches. A node's id is left
/// for the record to weigh (one it may not reach reads there as one not
/// there). A name no reachable machine has, or several have, is refused,
/// naming only machines it reaches: never one across a sealed wall.
pub(crate) async fn job_node_named(record: &crate::record::Record, thread: &ThreadId, arguments: &mut Value) -> Result<(), String> {
    let Some(asked) = arguments.get("node").and_then(Value::as_str).map(str::trim).map(str::to_owned) else {
        return Ok(());
    };
    if asked.is_empty() {
        return Err("`node` names no machine: give a machine's name or id, or leave it out".into());
    }
    if NodeId::parse(&asked).is_ok() {
        return Ok(());
    }
    let of = thread.clone();
    let machines = record
        .read(move |store| {
            let Some(row) = store.find::<pill_proto::Thread>(of.as_str())? else { return Ok(Vec::new()) };
            let reaching = crate::reach::reaching(store, &row)?;
            let places = store.all::<pill_proto::Place>()?;
            let nodes = store.all::<pill_proto::Node>()?;
            Ok(nodes
                .into_iter()
                .filter(|n| n.is_machine() && pill_proto::targets::machine_reaches(&[], &places, &n.id, Some(n), false, &reaching))
                .map(|n| {
                    let at: Vec<String> = places.iter().filter(|p| p.node.as_ref() == Some(&n.id)).map(|p| p.id.to_string()).collect();
                    (n.id, n.name, at)
                })
                .collect::<Vec<_>>())
        })
        .await
        .map_err(|err| format!("the hub could not look up machines just now: {err}"))?;
    let named: Vec<&(NodeId, String, Vec<String>)> = machines.iter().filter(|(_, name, at)| name.trim().eq_ignore_ascii_case(&asked) || at.contains(&asked)).collect();
    let listed = |of: &[&(NodeId, String, Vec<String>)]| of.iter().map(|(id, name, _)| format!("{name} ({id})")).collect::<Vec<_>>().join(", ");
    match named.as_slice() {
        [one] => {
            arguments["node"] = json!(one.0);
            Ok(())
        }
        [] => {
            let all: Vec<&(NodeId, String, Vec<String>)> = machines.iter().collect();
            Err(match all.is_empty() {
                true => format!("No machine is named `{asked}`, and this thread reaches none"),
                false => format!("No machine is named `{asked}`: pass one of {}", listed(&all)),
            })
        }
        many => Err(format!("Several machines are named `{asked}`: pass its id, one of {}", listed(many))),
    }
}

/// The least and most a `job_start` waits for its job's end (`wait_ms`).
pub const JOB_WAIT_LEAST: std::time::Duration = std::time::Duration::from_secs(5);
pub const JOB_WAIT_MOST: std::time::Duration = std::time::Duration::from_secs(600);

/// Adds `job_start`'s optional `wait_ms` to its input: the hub holds the
/// call up to that long for the job's end ([`take_job_wait`]), never the
/// record (no field of `job.start`).
pub fn with_job_wait(input: &mut Value, tool: &str) {
    if tool != "job_start" {
        return;
    }
    let Some(properties) = input.as_object_mut().and_then(|schema| schema.get_mut("properties")).and_then(Value::as_object_mut) else { return };
    properties.insert("wait_ms".into(), json!({ "type": "integer", "description": "Wait up to this long for its end, 5000 to 600000 ms (0, default: answer at once). Never stops it." }));
}

/// Why a `job_start` that asked to wait was not waited on: the job is
/// another thread's, and its end is not told to this one.
pub const JOB_NOT_WAITED: &str = "not waited on: the job is another thread's and its end is not told to this one; read it with job_output";

/// Why a `job_start` that asked to wait was not waited on: whether this
/// thread may wait on the job could not be read just now (#25899 Minor 3).
pub const JOB_NOT_CHECKED: &str = "not waited on: the record could not be read just now; wait for it with op_wait or read it with job_output";

/// The thread job `job` was started for, as the `job.asked` among a
/// command's `events` says it: who may wait on it, no read needed.
fn job_asked_for<'a>(events: &'a [pill_proto::Event], job: &str) -> Option<&'a str> {
    events.iter().find(|event| event.kind == pill_proto::EventKind::JobAsked && event.row.id == job).and_then(|event| event.detail["thread"].as_str())
}

/// The setup discussion a new project opened with, as its
/// `project.created` says (`project_create`'s answer).
fn setup_thread_of<'a>(events: &'a [pill_proto::Event], project: &str) -> Option<&'a str> {
    events.iter().find(|event| event.kind == pill_proto::EventKind::ProjectCreated && event.row.id == project).and_then(|event| event.detail["setup_thread"].as_str())
}

/// What an `item_file` asked to claim in the same step is answered of it,
/// as the record holds the item after (its `item.filed` event says no
/// claim, and a retry given back makes no event at all): `claimed`, and the
/// claim itself when it is `claimant`'s. One that joined or gave way to
/// open work is not claimed, and says so.
fn say_claim(answer: &mut Value, claim: Option<&pill_proto::Claim>, claimant: &str) {
    let held = claim.filter(|claim| claim.thread.as_str() == claimant);
    answer["claimed"] = json!(held.is_some());
    if let Some(claim) = held {
        answer["claim"] = json!({ "thread": claim.thread, "epoch": claim.epoch, "lease_until": claim.lease_until });
    }
}

/// Whether a `job_start` asks to wait for its job's end.
fn job_waits(arguments: &Value) -> bool {
    arguments.get("wait_ms").and_then(Value::as_u64).is_some_and(|ms| ms > 0)
}

/// A `job_start`'s `wait_ms`, taken out of its arguments before the record
/// reads them: none (or 0) answers at once; else held to its least and
/// most.
pub fn take_job_wait(arguments: &mut Value) -> Result<Option<std::time::Duration>, String> {
    let Some(asked) = arguments.as_object_mut().and_then(|args| args.remove("wait_ms")) else { return Ok(None) };
    match asked {
        Value::Null => Ok(None),
        asked => match asked.as_u64() {
            Some(0) => Ok(None),
            Some(ms) => Ok(Some(std::time::Duration::from_millis(ms).clamp(JOB_WAIT_LEAST, JOB_WAIT_MOST))),
            None => Err("`wait_ms` is a whole number of milliseconds".to_owned()),
        },
    }
}

/// A thread's `job_start` read as meant (Hill-Climb Wave 5C): an `id` it
/// chose is let go of, never refused (the record mints a job's id, and
/// the answer says `id_ignored`), and with no `thread` the job is the
/// caller's own (its schema says it is not required:
/// `pill_proto::command::JobStart`). True when an `id` was let go of.
pub(crate) fn job_start_filled(arguments: &mut Value, caller: &ThreadId) -> bool {
    let Value::Object(fields) = arguments else { return false };
    let ignored = fields.remove(MADE_ID).is_some_and(|id| !id.is_null());
    if fields.get("thread").is_none_or(Value::is_null) {
        fields.insert("thread".to_owned(), json!(caller));
    }
    ignored
}

/// The commands whose tools say the optional top-level `idempotency_key`
/// a call may give ([`take_idempotency_key`]): the sends that reach someone
/// outside, where a change made twice is seen. Any command takes the key;
/// only these say it, so no other tool's schema grows for it.
pub const IDEMPOTENCY_SCHEMA_TOOLS: &[&str] = &["channel_send", "channel_react", "channel_edit", "channel_unsend", CHANNEL_LOCATION_REQUEST, "assistant_a2a_send", "assistant_a2a_reply", "assistant_request_reply_once"];

/// The `idempotency_key` field a tool in [`IDEMPOTENCY_SCHEMA_TOOLS`] says,
/// as its input's schema holds it before it is compacted.
pub fn idempotency_key_schema() -> Value {
    json!({
        "type": ["string", "null"],
        "maxLength": IDEMPOTENCY_KEY_MOST,
        "description": "Optional key; same key across retries runs once."
    })
}

/// Adds the optional [`IDEMPOTENCY_KEY`] to the properties of `tool`'s
/// input, where `tool` is one of [`IDEMPOTENCY_SCHEMA_TOOLS`]: a strict
/// client sends only what a schema says, so a key it is told to send on a
/// retry must be there.
pub fn with_idempotency_key(input: &mut Value, tool: &str) {
    if !IDEMPOTENCY_SCHEMA_TOOLS.contains(&tool) {
        return;
    }
    let Some(schema) = input.as_object_mut() else { return };
    let properties = schema.entry("properties").or_insert_with(|| json!({}));
    if let Some(properties) = properties.as_object_mut() {
        properties.insert(IDEMPOTENCY_KEY.to_owned(), idempotency_key_schema());
    }
}

/// The tools the hub does itself, neither a command nor a read: asking
/// another model (`consult_model`), the integrations run through the
/// hub (`integration_catalog`, `integration_exec`, `integration_suggest`,
/// `integration_request_access`), co-editing deliverables
/// (`deliverable_inspect`, `deliverable_patch`, `deliverable_propose`,
/// `deliverable_diff`, `deliverable_commit`, `deliverable_save`:
/// `crate::deliverables`) and the ones a cloud provider keeps
/// (`deliverable_provider_link`, `deliverable_provider_sync`,
/// `deliverable_provider_status`, `deliverable_provider_purge`:
/// `crate::deliverable_providers`), and a harness's sign-in and
/// updates on the member's machines and his sign-ins for Views
/// (`harness_sign_in`, `harness_updates`, `sidebar_page_auth`:
/// `crate::sign_in_tools`). Only the ones named, where
/// `only` names some (as `consult.model`, `integration.*`, `deliverable.patch`).
pub fn hub_tools(only: Option<&[String]>) -> Vec<ToolSpec> {
    let mut tools = Vec::new();
    if only.is_none_or(|only| named(only, "consult.model")) {
        tools.push(crate::consult::spec());
    }
    // An agent's ping to the member (`notifications.rs`), held to his
    // choices: found with `tool_find` under the tiered surface.
    if only.is_none_or(|only| named(only, "notify.user")) {
        tools.push(crate::notifications::spec());
    }
    // Waiting on and stopping what goes on in the background
    // (`crate::ops`): offered with consults, whose handles they take.
    for spec in crate::ops::specs() {
        if only.is_none_or(|only| named(only, &spec.name.replacen('_', ".", 1)) || named(only, "consult.model")) {
            tools.push(spec);
        }
    }
    // The integrations a thread may use, run on the machines that keep
    // them (`crate::integrations`): none core, each found with `tool_find`.
    for spec in crate::integrations::specs() {
        // A render tool's family is `media_render` (`media_render.start`).
        let command = match spec.name.strip_prefix("media_render_") {
            Some(verb) => format!("media_render.{verb}"),
            None => spec.name.replacen('_', ".", 1),
        };
        if only.is_none_or(|only| named(only, &command)) {
            tools.push(spec);
        }
    }
    tools.extend(crate::deliverables::specs().into_iter().filter(|tool| only.is_none_or(|only| named(only, &crate::deliverables::configured_name(&tool.name)))));
    // `pill.link` cards and previews (`crate::cards`): none core, each
    // found with `tool_find`.
    tools.extend(crate::cards::specs().into_iter().filter(|tool| only.is_none_or(|only| named(only, &tool.name.replacen('_', ".", 1)))));
    // Branch handoffs between a project's threads, wherever each runs
    // (`crate::git_handoff`): none core, each found with `tool_find`.
    tools.extend(crate::git_handoff::specs().into_iter().filter(|tool| only.is_none_or(|only| named(only, &tool.name.replacen('_', ".", 1)))));
    // An agent's writes on the owner's machines (`crate::file_write`,
    // `files_*_on_node`): the hub's own, never a command or read of the
    // record's, so no View or Sidebar Page writes a disk.
    tools.extend(crate::file_write::agent_write_specs().into_iter().filter(|tool| only.is_none_or(|only| named(only, &tool.name.replacen('_', ".", 1)))));
    // A harness's own sign-in and its CLI on the member's machines, and his
    // sign-ins for Views (`crate::sign_in_tools`): the owner's assistant's
    // and Home's alone ([`allowed`]), none core, each found with
    // `tool_find`; each the one entry for the setting it sends
    // (`pill_proto::SENT_THROUGH_HUB_TOOLS`).
    tools.extend(crate::sign_in_tools::specs().into_iter().filter(|tool| only.is_none_or(|only| named(only, crate::sign_in_tools::configured_name(&tool.name)))));
    // Pill's built-in workflow guides, read on demand
    // (`crate::workflow_guides`): never core, found with `tool_find`,
    // never a contact's conversation's ([`allowed`]).
    if only.is_none_or(|only| named(only, "workflow.guide")) {
        tools.push(crate::workflow_guides::spec());
    }
    // A kept file or a machine's saved into the thread's own folder
    // (`crate::file_save`): never core, found with `tool_find`, never a
    // contact's conversation's ([`allowed`]) nor a reader's.
    tools.extend(crate::file_save::specs().into_iter().filter(|tool| only.is_none_or(|only| named(only, &crate::file_save::configured_name(&tool.name)))));
    // The reviewed workflows that fit some work, matched on demand
    // (Foundations F4-A): never core, found with `tool_find`, never a
    // contact's conversation's ([`allowed`]).
    if only.is_none_or(|only| named(only, "workflow.match")) {
        tools.push(crate::workflow_guides::match_spec());
    }
    tools
}

/// The reads offered beside the commands (`pill_proto::reads`): each one a
/// tool that changes nothing, or of those only the ones named. Each with
/// the read it is.
pub fn read_tools(only: Option<&[String]>) -> Vec<(ToolSpec, &'static str)> {
    read_tools_from(&pill_proto::reads(), only)
}

/// Reads whose tool is a hub tool of the same name: offered once, as the
/// hub's (`integration_catalog`, whose `setup` reads the whole catalog as
/// the `integration.catalog` read does).
pub const READS_SERVED_BY_HUB_TOOLS: &[&str] = &[pill_proto::reads::INTEGRATION_CATALOG_READ];

/// [`read_tools`], from the list of reads made once ([`Catalog::build`]).
fn read_tools_from(reads: &[pill_proto::reads::ReadSpec], only: Option<&[String]>) -> Vec<(ToolSpec, &'static str)> {
    par_filter_map(reads, |spec| {
        // A member's own reads (a revealed file's bytes) are never a tool,
        // and a cloud sandbox's are offered beside a tier's list alone.
        // A read whose tool is the hub's own of the same name (the whole
        // integrations catalog: `integration_catalog` with `setup`) is
        // offered once, as the hub's ([`READS_SERVED_BY_HUB_TOOLS`]).
        let offered = !pill_proto::reads::MEMBER_ONLY_READS.contains(&spec.name)
            && !pill_proto::reads::SANDBOX_ONLY_READS.contains(&spec.name)
            && !READS_SERVED_BY_HUB_TOOLS.contains(&spec.name)
            && only.is_none_or(|only| named(only, spec.name));
        offered.then(|| read_tool(spec))
    })
}

/// Each tool's argument schema, by the tool's name, as a call of it is read
/// ([`crate::tool_args`]): a command's or a read's own schema (the shape
/// serde reads its arguments as, before it is compacted for a model), and a
/// hub tool's input as offered.
pub fn argument_schemas(offered: &[(ToolSpec, &'static str)], reads: &[(ToolSpec, &'static str)], hub: &[ToolSpec]) -> HashMap<String, Value> {
    argument_schemas_from(&registry(), &pill_proto::reads(), offered, reads, hub)
}

/// [`argument_schemas`], from the lists of commands and reads made once
/// ([`Catalog::build`]).
fn argument_schemas_from(
    registry: &[CommandSpec],
    all_reads: &[pill_proto::reads::ReadSpec],
    offered: &[(ToolSpec, &'static str)],
    reads: &[(ToolSpec, &'static str)],
    hub: &[ToolSpec],
) -> HashMap<String, Value> {
    let mut commands: HashMap<&'static str, &Value> = registry.iter().map(|spec| (spec.name, &spec.args)).collect();
    let mut read_args: HashMap<&'static str, &Value> = all_reads.iter().map(|spec| (spec.name, &spec.args)).collect();
    let mut schemas = HashMap::new();
    for (tool, command) in offered {
        if let Some(args) = commands.remove(command) {
            schemas.insert(tool.name.clone(), args.clone());
        }
    }
    for (tool, read) in reads {
        if let Some(args) = read_args.remove(read) {
            schemas.insert(tool.name.clone(), args.clone());
        }
    }
    for tool in hub {
        schemas.insert(tool.name.clone(), tool.input.clone());
    }
    schemas
}

/// The reads offered as tools to a thread in a cloud sandbox alone
/// ([`pill_proto::reads::SANDBOX_ONLY_READS`]).
pub fn sandbox_read_tools() -> Vec<(ToolSpec, &'static str)> {
    sandbox_read_tools_from(&pill_proto::reads())
}

fn sandbox_read_tools_from(reads: &[pill_proto::reads::ReadSpec]) -> Vec<(ToolSpec, &'static str)> {
    reads.iter().filter(|spec| pill_proto::reads::SANDBOX_ONLY_READS.contains(&spec.name)).map(read_tool).collect()
}

/// A read as a tool.
fn read_tool(spec: &pill_proto::reads::ReadSpec) -> (ToolSpec, &'static str) {
    let mut input = without_own_description(for_read_threads(spec.name, compact_schema(spec.args.clone())));
    say_how_integrations_are_listed(&mut input);
    let tool = ToolSpec {
        name: tool_name(spec.name),
        description: read_description(spec.name, spec.description),
        input,
        label: label_for_command(spec.name, spec.description),
        // A read that writes (`render.image` keeps its picture) is never
        // offered as read-only.
        reads: !pill_proto::reads::READS_THAT_WRITE.contains(&spec.name),
    };
    (tool, spec.name)
}

/// The names of the tools among `tools` whose whole schema (`schemas`, as a
/// call is read: [`argument_schemas`]), compacted so every id's pattern is
/// in place, passes `test`; a tool with none there is judged by its input.
/// Never by what its thread is shown: a field a display trim hides (as
/// `item_file`'s `source`) still names an integration.
fn by_whole_schema<'a>(tools: impl IntoIterator<Item = &'a ToolSpec>, schemas: &HashMap<String, Value>, test: fn(&Value) -> bool) -> HashSet<String> {
    let tools: Vec<&ToolSpec> = tools.into_iter().collect();
    par_filter_map(&tools, |tool| {
        let passes = match schemas.get(&tool.name) {
            Some(raw) => test(&compact_schema(raw.clone())),
            None => test(&tool.input),
        };
        passes.then(|| tool.name.clone())
    })
    .into_iter()
    .collect()
}

/// The board's tools a member's own session is offered: every read, and
/// every board command but those that post or claim. A member steers
/// agents in their threads; the board takes posts from agents only, so
/// `board_post`, `board_reply` and `board_react` are never among them.
pub fn member_board_tools() -> Vec<(ToolSpec, &'static str)> {
    let only = ["board.*".to_owned()];
    let mut out: Vec<(ToolSpec, &'static str)> = registry()
        .into_iter()
        .filter(|spec| spec.name.starts_with("board.") && pill_proto::member_may(spec.name))
        .map(|spec| {
            let tool = ToolSpec { name: tool_name(spec.name), description: description_of(&spec), input: compact_schema(input_of(&spec)), label: label_of(&spec), reads: false };
            (tool, spec.name)
        })
        .collect();
    out.extend(read_tools(Some(&only)));
    out
}

/// Who a thread is to the Assistant, as the record says now: the owner's
/// own assistant (or a conversation with a contact of the owner's tier), a
/// contact's conversation with their access, or a thread of work: a
/// project's Hive, a project's other threads (its workers and readers), or
/// a thread outside every project. Whether its hub has cards on is not the
/// record's to say ([`AssistantCaller::on_hub`]).
pub fn caller_in(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<AssistantCaller, pill_record::StoreError> {
    match store.find::<pill_proto::Thread>(thread.as_str())? {
        Some(row) => caller_for_row(store, &row),
        // A thread the record does not have: the owner's own assistant if
        // the workspace names it so, else a thread of work.
        None => {
            let owners = owners_thread(store, thread)?;
            Ok(if owners { AssistantCaller::Owner } else { AssistantCaller::Work })
        }
    }
}

/// What a thread is told when the record could not say whether it may call.
const MAY_CALL_UNREAD: &str = "the hub could not check whether this thread may run tools";

/// Whether a thread may call the hub's tools now ([`may_call`]), and if so
/// who it is to the Assistant ([`caller_for_row`]): read in one go, so a
/// pause, a park or an ask raised a moment before the call holds it. A
/// thread the record no longer has calls nothing: its token is ended too.
/// Bounded, so read on the short readers ([`crate::record::FAST_READERS`]):
/// the thread by key; who it is ([`caller_for_row`]: its parents by key
/// for whose it is, its role, its Hive seat and its contact by key or
/// index); and only for one not running ([`crate::reach::Holds`]) the
/// workspace and its project by key, its own open asks by index, and for a
/// paused project whether its work is kept through the pause
/// (`kept_through_pause`: its claims by `claim_thread`, each outcome's walk
/// at most 64 up).
///
/// With `with_held` (a call of `tool_find`, or one through `tool_run`,
/// which reads the thread's list) its [`HeldFacts`] besides, and whether it
/// is listed [`CLI_INTEGRATIONS_LISTED`] ([`has_usable_cli`], of the catalog
/// given at the time given), from the same row in the same read (#52771):
/// one look-up of the thread on the short readers, never one for each fact.
fn caller_if_it_may_call(store: &pill_record::SqliteStore, thread: &ThreadId, with_held: Option<(&dyn crate::integrations::ToldOf, pill_proto::Millis)>) -> Result<Result<CallContext, &'static str>, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else {
        return Ok(Err("this thread has ended"));
    };
    Ok(match may_call(row.state, || crate::reach::Holds::held_thread(store, &row))? {
        Ok(()) => {
            let caller = caller_for_row(store, &row)?;
            let held = with_held.map(|(plugins, now)| {
                let facts = held_facts_of(store, Some(&row), &caller, None);
                (facts, has_usable_cli(store, Some(&row), &caller, facts.flags, plugins, now))
            });
            Ok((caller, held))
        }
        Err(why) => Err(why),
    })
}

/// The part of the app that shows folder access (`pill_proto::features`),
/// and the tools that ask to change it: listed, and taken from a thread
/// ([`crate::way_in::WayIn`]), only on a hub that says it.
pub(crate) const FOLDER_ACCESS_FEATURE: &str = "folder_access_policy";
const FOLDER_ACCESS_TOOLS: [&str; 3] = ["workspace_set_folder_access", "node_set_folder_access", "project_set_folder_access"];

/// Who a thread is to the Assistant, and what its list is held to and
/// whether it may run a command-line integration, where those were read too
/// ([`caller_if_it_may_call`]).
type CallContext = (AssistantCaller, Option<(HeldFacts, bool)>);

/// Whether a thread in `state` may call the hub's tools now, as its token
/// is served (`Tokens`' `Seats::open`): an archived thread and a parked one
/// call nothing, whatever runs on its node. The record's own turn always
/// may (a turn its node began by itself is the record's once let in, over
/// room or not: `hub.turn_begun`). Anything else of its (its harness's
/// background work between turns, B119) may only while the thread may
/// start new work:
/// never while it is `held` ([`crate::reach::Holds`]: its project paused or
/// stopped and not kept, the hub paused or off, or an open blocking ask of
/// its own), which is read only then.
fn may_call<E>(state: pill_proto::ThreadState, held: impl FnOnce() -> Result<bool, E>) -> Result<Result<(), &'static str>, E> {
    use pill_proto::ThreadState;
    Ok(match state {
        ThreadState::Archived => Err("this thread is archived: it can call nothing"),
        ThreadState::Parked => Err("this thread is parked: it can call nothing until it is resumed"),
        ThreadState::Running => Ok(()),
        _ if held()? => Err(HELD_FROM_NEW_WORK),
        _ => Ok(()),
    })
}

/// What a held thread's work between turns is told of a call.
const HELD_FROM_NEW_WORK: &str = "this thread is held from new work: its background work can call nothing until it resumes";

/// [`caller_in`], for a thread's row as given (which may be newer than, or
/// not yet in, the record). The owner's own, tagged his or not yet (his
/// assistant thread, one he had, its helpers outside any project, his
/// routines' runs), is the owner's: as `held_filter` and
/// `Sight::reads_assistant` decide it.
pub(crate) fn caller_for_row(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<AssistantCaller, pill_record::StoreError> {
    let owners = store.assistant_is_owners(row)?;
    Ok(match &row.assistant {
        _ if owners => AssistantCaller::Owner,
        // Sealed in (a line's rule routed it into a sealed project): no
        // contact wiki, whatever its mode, as the record refuses one, and no
        // subagents; a helper of theirs starts none and, answering no
        // conversation, writes on no channel.
        Some(tag) => {
            let contact = store.find::<pill_proto::Contact>(tag.contact_id.as_str())?;
            let mut caller = ContactCaller::of_row(contact.as_ref(), row, !store.assistant_thread_open(row)?);
            // A group with a walled person shares no hive mind (Assistant
            // Hive Mind S2, Review 2 P2-R2-2): offered no note or peer tool.
            if let Some(contact) = contact.as_ref().filter(|c| c.is_group()) {
                if store.assistant_group_walled(contact)? {
                    caller.caps.hive_mind = Some(pill_proto::AssistantHiveMindMode::Off);
                }
            }
            AssistantCaller::Contact(caller)
        }
        None if row.project.is_some() => {
            if hive_seat(store, row)? {
                AssistantCaller::Hive
            } else {
                // Its own role, as the record reads it for a draft that
                // goes outside (`may::draft_outward`).
                let role = match &row.role {
                    Some(role) => store.find::<pill_proto::Role>(role.as_str())?,
                    None => None,
                };
                AssistantCaller::Worker { drafts_outward: role.is_some_and(|role| role.drafts_outward) }
            }
        }
        None => AssistantCaller::Work,
    })
}

/// Whether the workspace names this thread the owner's own assistant.
fn owners_thread(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<bool, pill_record::StoreError> {
    Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).is_some_and(|own| own == *thread))
}

/// Whether a project's thread is its Hive: its role is the project's Hive
/// role, and it does not only read (`runner::reads_only_of`: neither it nor
/// a thread it helps, up the helper chain, is in a role that only reads; a
/// chain too deep to walk reads as read-only). The same seat the runner
/// tells it of (`runner::seat_of`).
pub(crate) fn hive_seat(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<bool, pill_record::StoreError> {
    if crate::runner::reads_only_of(store, row)? {
        return Ok(false);
    }
    let (Some(project), Some(role)) = (&row.project, &row.role) else { return Ok(false) };
    Ok(store
        .find::<pill_proto::Role>(role.as_str())?
        .is_some_and(|role| role.project_role == Some(pill_proto::ProjectRole::Hive) && matches!(&role.scope, pill_proto::Scope::Project { project: of } if of == project)))
}

/// Who a thread is to the Assistant, for its tools.
#[derive(Clone, Debug, PartialEq)]
pub enum AssistantCaller {
    /// The owner's own assistant: every tool.
    Owner,
    /// A thread of work outside every project (Home): every tool but the
    /// Assistant's management, which is the owner's.
    Work,
    /// A project's Hive, its coordinator: the worker's tools and the
    /// project's orchestration ([`HIVE_TOOLS`], [`HIVE_PREFIXES`]), and
    /// registering, updating and testing its project's connections; none
    /// of the workspace's setup (nodes, accounts, providers, plugins,
    /// dictation, devices, compartments, Git accounts, signing a
    /// connection in or removing one, contacts), which stays the owner's
    /// and Home's.
    Hive,
    /// A project's thread in a role that is not its Hive (a reader too):
    /// the tools focused work uses ([`WORKER_TOOLS`]); and, when its role
    /// writes text that goes outside (`Role::drafts_outward`), a channel's
    /// ([`OUTWARD_TOOLS`]), which the record still holds to the role and
    /// the project's gate.
    Worker { drafts_outward: bool },
    /// A contact's conversation: only what their access allows.
    Contact(ContactCaller),
}

impl AssistantCaller {
    /// The caller on a hub with cards on or off: what a contact's
    /// conversation may do beyond what the record says of it.
    fn on_hub(self, cards: bool) -> AssistantCaller {
        match self {
            AssistantCaller::Contact(contact) => AssistantCaller::Contact(ContactCaller { cards, ..contact }),
            other => other,
        }
    }
}

/// A contact's conversation, as its tools are held: its capabilities (their
/// `wiki` its contact-wiki mode as it reads now, `off` when it says none),
/// its contact's tier as it reads now, and whether it is a group's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactCaller {
    pub caps: pill_proto::Capabilities,
    pub is_group: bool,
    /// Its contact's tier as it reads now: only a trusted one that runs
    /// tools is offered subagents ([`ContactCaller::trusted_subagents`]).
    pub tier: pill_proto::Tier,
    /// A helper under one of their conversations: it starts no subagents
    /// of its own (one level deep alone).
    pub helper: bool,
    /// Sealed in a compartment (a line's rule routed it into a sealed
    /// project): no contact wiki and no subagents.
    pub sealed: bool,
    /// In a project (a line's rule routed it into one): no subagents, as
    /// the record refuses them.
    pub in_project: bool,
    /// Whether it writes on a channel at all: a helper that answers no
    /// conversation (none it replies on, none its turn answers) answers its
    /// parent instead, which replies to them.
    pub writes_channel: bool,
    /// Whether its hub has cards on (`WayIn::cards_enabled`): it makes none
    /// on any other. The record does not say: off as read from it, until
    /// what holds it to its hub's tools does ([`AssistantCaller::on_hub`]).
    pub cards: bool,
}

/// None at all (a contact gone): blocked, so nothing beyond itself.
impl Default for ContactCaller {
    fn default() -> ContactCaller {
        ContactCaller { caps: pill_proto::Capabilities::default(), is_group: false, tier: pill_proto::Tier::Blocked, helper: false, sealed: false, in_project: false, writes_channel: true, cards: false }
    }
}

impl ContactCaller {
    /// A contact as its conversation's tools read it: a blocked one may
    /// do nothing, and a contact kept before contact wikis has its tier's
    /// preset wiki mode. A conversation `sealed` in a compartment reaches
    /// no contact wiki (`off`), so it is offered no wiki tool.
    pub fn of(contact: &pill_proto::Contact, sealed: bool) -> ContactCaller {
        let caps = if contact.tier() == pill_proto::Tier::Blocked { pill_proto::Capabilities::default() } else { contact.caps() };
        let wiki = if sealed { pill_proto::ContactWikiMode::Off } else { contact.wiki_mode() };
        // Its hive mind as it reads now (off when read only or blocked, or
        // sealed in): never assumed from what its capabilities kept.
        let hive_mind = if sealed { pill_proto::AssistantHiveMindMode::Off } else { contact.hive_mind_mode() };
        ContactCaller { caps: pill_proto::Capabilities { wiki: Some(wiki), hive_mind: Some(hive_mind), ..caps }, is_group: contact.is_group(), tier: contact.tier(), sealed, ..ContactCaller::default() }
    }

    /// A contact's thread `row` as its tools read it: its contact as it is
    /// now ([`ContactCaller::of`]; gone, nothing), whether it is a helper
    /// under one of their conversations, and whether it writes on a
    /// channel (a helper that answers no conversation does not).
    pub fn of_row(contact: Option<&pill_proto::Contact>, row: &pill_proto::Thread, sealed: bool) -> ContactCaller {
        let mut caller = match contact {
            Some(contact) => ContactCaller::of(contact, sealed),
            None => ContactCaller::default(),
        };
        caller.helper = row.parent.as_ref().is_some_and(|parent| parent.parent_as == pill_proto::ParentAs::Helper);
        caller.in_project = row.project.is_some();
        caller.writes_channel = !(caller.helper && row.reply_on.is_none() && row.turn_reply_on.is_none());
        caller
    }

    /// Its contact-wiki mode: `off` when none is said.
    pub fn wiki_mode(&self) -> pill_proto::ContactWikiMode {
        self.caps.wiki.unwrap_or(pill_proto::ContactWikiMode::Off)
    }

    /// Whether it may start subagents of its own and ask another model
    /// bare ([`CONTACT_TRUSTED_SUBAGENT_TOOLS`]): a trusted contact's
    /// conversation that runs tools, as it reads now
    /// (`pill_proto::contact_starts_subagents`), never a helper of one, one
    /// in a project nor one sealed in.
    pub fn trusted_subagents(&self) -> bool {
        !self.helper && !self.sealed && !self.in_project && pill_proto::contact_starts_subagents(self.tier, &self.caps)
    }

    /// Its hive mind: `off` for a read-only or blocked contact, one sealed
    /// in, or none said.
    pub fn hive_mind(&self) -> pill_proto::AssistantHiveMindMode {
        if self.sealed || matches!(self.tier, pill_proto::Tier::ReadOnly | pill_proto::Tier::Blocked) {
            return pill_proto::AssistantHiveMindMode::Off;
        }
        self.caps.hive_mind.unwrap_or(pill_proto::AssistantHiveMindMode::Off)
    }

    /// Whether it keeps shared assistant notes and asks the conversations
    /// of its hive mind as peers ([`CONTACT_HIVE_TOOLS`], Assistant Hive
    /// Mind S2): its hive mind shares and its memory reads, outside every
    /// project. The record holds each call to what it may reach.
    pub fn shares_hive_mind(&self) -> bool {
        !self.in_project && self.caps.memory_read() && self.hive_mind().shares()
    }
}

/// A 1:1 conversation with these capabilities, of no tier known: held as
/// `custom` (fail closed), so it is never offered subagents.
impl From<pill_proto::Capabilities> for ContactCaller {
    fn from(caps: pill_proto::Capabilities) -> ContactCaller {
        ContactCaller { caps, tier: pill_proto::Tier::Custom, ..ContactCaller::default() }
    }
}

impl std::ops::Deref for ContactCaller {
    type Target = pill_proto::Capabilities;
    fn deref(&self) -> &pill_proto::Capabilities {
        &self.caps
    }
}

/// The Assistant tools any thread of work has: asking the owner's agent,
/// and what it can do.
const A2A_TOOLS: &[&str] = &["assistant_a2a_send", "assistant_a2a_capabilities"];
/// Memory's reads, for a contact whose memory reads.
const MEMORY_TOOLS: &[&str] = &["recall_search", "recall_read", "recall_ask", "threads_index"];
/// The hub commands a contact's conversation may call when it runs tools
/// and tasks. Its harness's own tools run in the place it is pinned to; of
/// the hub's commands none is safe for any such contact beyond the reply,
/// Memory and A2A above: every other one reaches the owner's workspace
/// (discussions, items, boards, projects, settings, accounts, nodes, wakes
/// of other threads). A trusted contact's own subagents and bare consults
/// are named apart ([`CONTACT_TRUSTED_SUBAGENT_TOOLS`]). An allowlist: a
/// command added later is never a contact's until it is named here.
const CONTACT_RUN_TOOLS: &[&str] = &[];
/// What a trusted contact's conversation that runs tools may call besides
/// ([`ContactCaller::trusted_subagents`]), as the contact asks for it: its
/// own helpers, started (the record holds `thread.create` to a helper
/// under it, contained as theirs, on a model it may name), told, steered,
/// stopped and waited on, all of the same contact alone; and a bare
/// consult of another model, with its handle waited on or stopped
/// ([`crate::ops`]: a consult's alone). Never the workspace's threads,
/// projects, boards, items, files, jobs or settings.
pub const CONTACT_TRUSTED_SUBAGENT_TOOLS: &[&str] = &["thread_create", "thread_send", "thread_steer", "thread_interrupt", "thread_wait_helpers", "consult_model", "op_wait", "op_cancel"];
/// What a contact's conversation may call on itself alone, whatever its
/// access: rotating its own harness session (`thread.rotate`), which the
/// record lets a thread do to itself only and which reaches nothing of the
/// owner's. Its session rotates by policy too ([`crate::session_rotation`]);
/// this lets it hand a note to its next session when nudged.
const CONTACT_SELF_TOOLS: &[&str] = &["thread_rotate"];
/// What a contact's conversation that shares the assistant hive mind may
/// call besides ([`ContactCaller::shares_hive_mind`], Assistant Hive Mind
/// S2): the shared notes its scope lets it keep and read, and questions to
/// (and answers from) the threads of its hive mind, each held by the
/// record to its circle (`assistant_note::caller_of`,
/// `assistant::hive_peers`).
pub const CONTACT_HIVE_TOOLS: &[&str] = &["assistant_note_write", "assistant_note_list", "assistant_note_resolve", "thread_ask_peer", "thread_answer_peer"];

/// What a project's thread doing focused work is offered: its items, the
/// board, the wiki, Memory, its peers, its own helper threads (started,
/// told, steered, stopped, handed off, renamed, linked and settled) and
/// their wakes, asks, jobs, pages and notes, files on other nodes, and the
/// owner's agent. An allowlist: a tool added later is a worker's only once
/// it is named here. Reordering, parking, dropping or moving items and
/// assigning or planning board tasks are the Hive's.
///
/// The record holds a worker's thread tools: it starts threads only in a
/// role that may do no more than its own (`may::start`), and a folder only
/// within a task's bounds, never from isolation (`run::own_folder_named`);
/// it stops, archives, steers, renames and links, reorders or empties the
/// queue of, and wakes only itself and the threads it started
/// (`run::may_manage_thread`, `run::manages`, `run::worker_reaches`;
/// `thread.queued_cancel` also a message it sent itself), hands off only
/// those (`run::own_or_member`), and moves a thread only into its own
/// project (`run::thread_move`); it wakes an item only of its own project,
/// or one it owes or holds (`item::own_project`), and never one parked or
/// held until a time, in its own project or another: it sets no wake on a
/// parked item and cancels none on one parked or time-held, which only
/// its project's Hive does (`run::project_worker`); it links no thread to
/// an outcome while its project is paused or stopped (`run::thread_link`);
/// it writes only to a thread it sees, never across a sealed compartment,
/// nor to a contact's conversation or the owner's own. None of them is in a worker's core
/// list, so they are found with `tool_find`.
pub const WORKER_TOOLS: &[&str] = &[
    // Its items.
    "item_claim",
    "item_renew",
    "item_close",
    "item_stuck",
    "item_file",
    "item_hold",
    "item_release",
    "item_reopen",
    "item_wait",
    "items_closed",
    // The board.
    "board_list_channels",
    "board_read",
    "board_search",
    "board_stats",
    "board_tasks",
    "board_post",
    "board_reply",
    "board_edit",
    "board_delete",
    "board_label",
    "board_react",
    "board_mark_read",
    "board_watch",
    "board_unwatch",
    "board_watches",
    "board_schedule",
    "board_schedule_cancel",
    "board_schedules",
    "board_task_create",
    "board_task_claim",
    "board_task_move",
    "board_task_renew",
    "board_task_complete",
    "board_task_fail",
    "board_task_release",
    "board_task_block",
    "board_task_unblock",
    "board_task_reopen",
    "board_task_cancel",
    // Who holds a board task's lease and until when (a read), and a board
    // channel pinned or muted for itself alone (held from a thread that
    // only reads, `READS_ONLY_HELD`).
    "board_leases",
    "board_channel_pref",
    // A resource it sees (something only so many threads hold at once):
    // taken, waiting in the queue with no room, and given back, both held
    // from a thread that only reads (`READS_ONLY_HELD`). `by` names a
    // runner the thread both sees and manages, as the record holds it
    // (`setting::by_managed`): itself, a thread it started, or a job of
    // one; a writing Hive any of its project's; a sibling it does not
    // answer for is refused (itm_01MA9RE2XA766HZFEBTYJJM6ME M1). Adding,
    // changing and removing one stay the Hive's (`HIVE_PREFIXES`).
    "resource_take",
    "resource_give_back",
    // Its project's check-in state, read only (a diagnostic thread looking
    // at what the Hive's check-in sees): held to the caller's sight, never
    // past a sealed wall, its board part to its board read gate and the
    // `rules` page to its wiki read (`reads::project.check_in_state`).
    // Deferred, never core, so no worker's prompt grows; the ledger and
    // policy writers stay the Hive's (`HIVE_ONLY_TOOLS`).
    "project_check_in_state",
    // The wiki.
    "wiki_index",
    "wiki_read",
    "wiki_search",
    "wiki_history",
    "wiki_write",
    "wiki_flag_stale",
    "wiki_verify",
    "wiki_check_watch_paths",
    "wiki_asset_upload",
    "wiki_asset_list",
    // A wiki picture seen, one of a wiki it may read alone (a reader's and
    // an Isolated VM's too): never core. Saved into its folder with
    // `wiki_asset_save` below.
    "wiki_asset_read",
    // Outward actions it took (a charge, an email, a booking), with the
    // ids a reply may carry, and those it may see.
    "outward_record",
    "outward_list",
    // Sidebar Pages: the tools it builds for the member, published to its
    // project's sidebar (or Home's), and their store and datasets. None is
    // core: each is found with `tool_find`, so no tier's core list grows.
    "sidebar_page_guide",
    "sidebar_page_list",
    "sidebar_page_read",
    "sidebar_page_upsert",
    "sidebar_page_update_meta",
    "sidebar_page_archive",
    "sidebar_page_unarchive",
    "sidebar_page_revert",
    "sidebar_page_diagnostics",
    "sidebar_page_store_get",
    "sidebar_page_store_set",
    "sidebar_page_dataset_put",
    "sidebar_page_action_preflight",
    // Pill's built-in workflow guides, read on demand
    // (`crate::workflow_guides`): never core, found with `tool_find`.
    crate::workflow_guides::TOOL,
    // The reviewed workflows that fit some work (Foundations F4-A): lazy,
    // never core, never a contact's.
    crate::workflow_guides::MATCH_TOOL,
    // Its project's Kept-in-Pill Data Contract rows, the ones its Views'
    // slots read when kept in Pill (Foundations F2): lazy, never core.
    "sidebar_page_contract_store_list",
    "sidebar_page_contract_store_upsert",
    // Decisions its project's conversation settled (Wave HM-5).
    "decision_record",
    "decision_retract",
    // Its project's prompt snippets (C12), which the composer's `/` list
    // puts in: never core, found with `tool_find`, and offered only where
    // the hub offers them ([`SNIPPET_TOOLS`]).
    "snippet_save",
    "snippet_remove",
    // Memory.
    "recall_ask",
    "recall_search",
    "recall_read",
    // Its peers, and itself.
    "thread_register",
    "thread_ask_peer",
    "thread_answer_peer",
    "thread_pin_place",
    "thread_wait_helpers",
    "threads_index",
    "threads_search",
    // Find (`Cmd+F`) inside one thread and the threads linked to it.
    "thread_find",
    "thread_changes",
    "thread_rewind_preview",
    // Its helper threads: started, told and steered, stopped, handed off,
    // compacted, moved, renamed, linked, placed and settled; what waits in
    // their queues; and its own wakes (`#5942` guards them).
    "thread_create",
    "thread_send",
    "thread_send_attached",
    "thread_steer",
    "thread_interrupt",
    "thread_archive",
    "thread_handoff",
    "thread_compact",
    // Its own session rotated or its context cleared in place
    // (`include_recent: false`), or a helper's: the record holds it to
    // itself and what it started (`run::own_or_member`).
    "thread_rotate",
    "thread_move",
    "thread_rename",
    "thread_link",
    "thread_set_target",
    "thread_set_vm_network",
    "thread_queued_edit",
    "thread_queued_move",
    "thread_queued_cancel",
    "wake_set",
    "wake_cancel",
    // Another model's answer to a question (`consult.rs`), a consult
    // running cancelled (`consult.cancel`), and waiting on or stopping one
    // gone on in the background (`ops.rs`).
    crate::consult::TOOL,
    "consult_cancel",
    // A machine's remote commands, asked of the member alone whatever the
    // turn (`hard_floor_always_asked`, `member_answers_alone`): the way in
    // a remote command's refusal names while they are off. Deferred, not
    // core; never a reader's (`READS_ONLY_HELD`) nor a contact's.
    "node_remote_commands_configure",
    // More folders for itself, asked of the member whatever the turn: what
    // a files tool's refusal names under fine-grained folder access
    // (`folder_access.rs`), where folders are listed anywhere so a thread
    // finds the one to ask for. Deferred, not core.
    "thread_allow_paths",
    // A ping to the member's devices, held to his choices
    // (`notifications.rs`).
    crate::notifications::TOOL,
    crate::ops::WAIT,
    crate::ops::CANCEL,
    // Integrations, run on the machines that keep them
    // (`integrations.rs`), and asked for: none core, found with `tool_find`.
    crate::integrations::CATALOG_TOOL,
    crate::integrations::EXEC_TOOL,
    crate::integrations::SUGGEST_TOOL,
    crate::integrations::REQUEST_ACCESS_TOOL,
    // AppDrop, first class (`integrations::appdrop`): a build published
    // from where the thread runs (held from a thread that only reads,
    // `READS_ONLY_HELD`), its links listed and their crash reports read.
    crate::integrations::appdrop::PUBLISH_TOOL,
    crate::integrations::appdrop::DROPS_TOOL,
    crate::integrations::appdrop::CRASHES_TOOL,
    // Metered media and 3D renders (NI-W7, `integrations::media_render`):
    // estimated, started without waiting, told, read and canceled; none
    // core, found with `tool_find` (the three that change something held
    // from a thread that only reads, `READS_ONLY_HELD`).
    crate::integrations::media_render::ESTIMATE_TOOL,
    crate::integrations::media_render::START_TOOL,
    crate::integrations::media_render::UPDATE_TOOL,
    crate::integrations::media_render::STATUS_TOOL,
    crate::integrations::media_render::CANCEL_TOOL,
    // A pull request kept as a live card (`integrations::git_forge`), and
    // fetched again: both commit a deliverable's revision, so held from a
    // thread that only reads (`READS_ONLY_HELD`).
    crate::integrations::git_forge::SNAPSHOT_TOOL,
    crate::integrations::git_forge::REFRESH_TOOL,
    // NI-W5: an email or invite the member approved in Inbox, sent once by
    // the hub exactly as approved (held from a thread that only reads,
    // `READS_ONLY_HELD`).
    crate::integrations::outward_email_cal::OUTWARD_SEND_TOOL,
    // A thread's live subscriptions to an integration's trigger
    // (`integrations::subscriptions`): made, ended and listed; none core,
    // found with `tool_find` where the hub offers them
    // ([`Catalog::without_integration_subscriptions`]). A thread that only
    // reads may wait on an event as it may on a wake.
    crate::integrations::subscriptions::SUBSCRIBE_TOOL,
    crate::integrations::subscriptions::UNSUBSCRIBE_TOOL,
    crate::integrations::subscriptions::LIST_TOOL,
    // Deliverables, co-edited (`deliverables.rs`): inspected and compared
    // (reads), patched and proposed, and a revision committed from its
    // bytes, from a cloud sandbox too (never offered to a thread that only
    // reads, and refused to one by the hub too).
    crate::deliverables::INSPECT,
    crate::deliverables::PATCH,
    crate::deliverables::PROPOSE,
    crate::deliverables::DIFF,
    crate::deliverables::COMMIT,
    // And their lifecycle (DL-3P): a file registered as a deliverable and
    // pinned, at a revision, on the notice or ask that delivers it (both
    // held from a thread that only reads, `READS_ONLY_HELD`), and the
    // record's reads of them: listed, one whole, its revisions, its pins.
    "deliverable_register",
    "deliverable_pin",
    // A working asset promoted to a Deliverable (NI-W7; held from a thread
    // that only reads, `READS_ONLY_HELD`).
    "deliverable_promote",
    "deliverables_list",
    "deliverables_get",
    "deliverables_revisions",
    "deliverables_pins",
    // And the notes a person leaves on them: read whole, and answered by
    // id (a reply, or resolved) as a deliverable's wake asks.
    "deliverables_notes",
    "deliverable_note_update",
    // And the record's own revision, proposal and note commands beside
    // the hub's (DL-3A): a revision added by its bytes' hash, a proposal
    // accepted or rejected, a note left as a draft (and sent, or one of
    // its own drafts discarded), and a deliverable archived or brought
    // back. The record holds each to who may edit the deliverable; all
    // held from a thread that only reads (`READS_ONLY_HELD`). Answering
    // an ask's review is the Hive's (`HIVE_TOOLS`).
    "deliverable_commit_revision",
    "deliverable_resolve_proposal",
    "deliverable_note_add",
    "deliverable_note_discard",
    "deliverable_archive",
    // And a cloud provider's documents (DL-4, `deliverable_providers`): a
    // Google Doc, Sheet or Slides deck linked, pulled and pushed, its sync
    // state read, its synced copies let go of (the three that change
    // something held from a thread that only reads, `READS_ONLY_HELD`).
    crate::deliverable_providers::LINK,
    crate::deliverable_providers::SYNC,
    crate::deliverable_providers::STATUS,
    crate::deliverable_providers::PURGE,
    // Asks.
    "ask_raise",
    "ask_update",
    "ask_withdraw",
    // Pull requests, jobs, pages, notes.
    "pr_link",
    "pr_unlink",
    "job_start",
    "job_stop",
    "job_output",
    "job_find_verified",
    // Branch handoffs (`git_handoff.rs`): published to the hub, fetched
    // into its own repository anywhere, listed.
    crate::git_handoff::PUBLISH,
    crate::git_handoff::FETCH,
    crate::git_handoff::LIST,
    // And pushed: to a `wip/<slug>` branch alone for a worker, any branch
    // for the Hive (`git_handoff::PushPolicy`, held by the hub); and a
    // `wip/<slug>` deleted (a worker's own, the Hive's any; never another
    // branch).
    crate::git_handoff::PUSH,
    crate::git_handoff::DELETE,
    // Origin itself, through the hub's key: its refs read (a reader too),
    // a branch or tag fetched into its own repository (never checked out
    // for a reader), and tags listed, pushed or deleted (the Hive's alone
    // to push or delete; held from a reader).
    crate::git_handoff::REMOTE_REFS,
    crate::git_handoff::GIT_FETCH,
    crate::git_handoff::GIT_TAG,
    // `pill.link` cards and previews (`crate::cards`): a public link is
    // held to the member's word or blanket approval by the hub.
    crate::cards::CREATE,
    crate::cards::UPDATE,
    crate::cards::REVOKE,
    crate::cards::LIST,
    "page_create",
    "page_add_version",
    "page_read",
    "note_add",
    "note_address",
    // Where it runs, and files on other nodes.
    "files_list_on_node",
    "files_read_from_node",
    "files_grep",
    "files_volumes",
    "files_find",
    "files_recent",
    // And changed there (`crate::file_write`): written, edited, moved,
    // deleted and made, anywhere the machine's user may but never a key, a
    // login or Pill's own state, what is replaced or deleted kept first;
    // held from a thread that only reads (`READS_ONLY_HELD`).
    crate::file_write::WRITE_TOOL,
    crate::file_write::EDIT_TOOL,
    crate::file_write::MOVE_TOOL,
    crate::file_write::DELETE_TOOL,
    crate::file_write::MKDIR_TOOL,
    "places_list",
    "places_targets",
    "sandboxes_list",
    // Servers it made through a Cloud/VPS integration, attached as its
    // project's Agent-Managed nodes (the member is asked first unless the
    // profile allows it), listed and detached.
    "agent_node_attach",
    "agent_node_list",
    "agent_node_detach",
    // A file or picture the hub keeps, read by its id: only one the thread
    // may send, never across a sealed compartment (`board::read`).
    "attachment_file",
    "attachment_picture",
    // A temporary pill.link download link to a file of its own (or a kept
    // one), for a program with no Pill (`curl -O`, Run Cloud, CI): held
    // from a thread that only reads, a sealed compartment's and a
    // contact's (`board::read`); deferred, never core.
    "files_download_link",
    // And saved into its own folder, as a machine's file or a
    // deliverable's is (`crate::file_save`): never into its context.
    crate::file_save::ATTACHMENT_SAVE,
    crate::file_save::FILES_SAVE_FROM_NODE,
    crate::file_save::WIKI_ASSET_SAVE,
    crate::deliverables::SAVE,
    // Reads beside, and a picture drawn for a reply or a page.
    "reply_formats",
    "record_rows",
    // Ids pasted or named in a message, read in one go, as compartment-safe
    // as `record_rows`.
    "entities_resolve",
    // Usage, what threads spent and its prices read, as the Hive reads
    // them (held to the projects and threads the thread sees, `reads.rs`);
    // deferred, never core, a reader's too. Changing them
    // (`usage_set_settings`) stays the owner's (`HIVE_EXCLUDED`;
    // ask_01MAA0Z0XNARZZETKACVMH992Y).
    "usage_dashboard",
    "usage_settings",
    "usage_thread",
    RENDER_IMAGE,
    // The owner's agent.
    "assistant_a2a_send",
    "assistant_a2a_capabilities",
    // The vault (VC-1): a card's or a typed secret's metadata (never a
    // value), a TOTP code, a card's field filled into a page on its grant
    // or an approved spend, and a one-use form link to ask for a secret.
    // Deferred, never core: found with `tool_find`.
    "secrets_list",
    "secret_intake_link",
    "secret_totp_code",
    "secret_card_fill",
    // A credential an agent made, kept there (AVW-1), only on a hub that
    // offers it ([`Catalog::without_agent_vault_writes`]); never a reader's
    // (`READS_ONLY_HELD`).
    crate::vault_store::TOOL,
    // A login's field (VS-1), origin-pinned to its own https sites.
    "secret_login_fill",
    // Another project's Hive, told what bears on it: a discussion opened
    // there (the record lets only a thread that sees that project's work
    // open one, and refuses a contact's conversation and a thread that
    // only reads; held from a reader here too, `READS_ONLY_HELD`).
    "discussion_create",
];

/// The tool that gives a link to a port in the thread's cloud sandbox, or
/// in a sandbox its job kept.
pub const SANDBOX_PREVIEW: &str = "sandbox_preview";

/// The tool that ends the links [`SANDBOX_PREVIEW`] gave to a port early.
pub const SANDBOX_PREVIEW_REVOKE: &str = "sandbox_preview_revoke";

/// The tool that destroys a sandbox a job kept.
pub const SANDBOX_DESTROY: &str = "sandbox_destroy";

/// Whether a thread is offered the sandboxes' own tools ([`SANDBOX_PREVIEW`],
/// [`SANDBOX_PREVIEW_REVOKE`], [`SANDBOX_DESTROY`]): any thread but a contact's conversation, whatever
/// their access. Which sandbox each call reaches the hub checks then: the
/// thread's own cloud sandbox, or one a job of its own (or, for its
/// project's Hive, of its project) kept.
pub fn offers_sandbox_reads(caller: &AssistantCaller) -> bool {
    !matches!(caller, AssistantCaller::Contact(_))
}

/// A project's Hive has every tool under these prefixes beside the
/// worker's: its outcomes, items, threads, discussions, rules, roles,
/// routines, asks, holds, waits, wakes, things, the project's own
/// settings, the queue, usage, the board, the wiki (its playbooks too:
/// pages in `playbooks/`, [`RETIRED_TOOLS`]) and resources (something only
/// so many threads hold at once: added, changed, removed, taken and given
/// back). It sees, takes and gives back any resource whose reach covers
/// its project, never across a sealed wall; it adds, changes and removes
/// only one that reaches its own project alone (added with no `reach`, or
/// naming its project only): a workspace-wide one, or one reaching other
/// projects, a compartment, threads outside projects or a line, is the
/// member's or a thread outside projects' (Home), and the record refuses
/// it as not allowed, telling it to ask the member (`ask.raise`) or do it
/// from Home or Settings (`run::new_resource_reach`,
/// `run::project_thread_changes_own_resource`,
/// itm_01MA9RE2XA766HZFEBTYJJM6ME).
pub const HIVE_PREFIXES: &[&str] = &[
    "outcome_", "item_", "thread_", "rule_", "role_", "routine_", "ask_", "hold_", "wait_", "wake_", "thing_", "project_", "queue_", "usage_", "board_", "wiki_", "resource_",
];

/// Tools no thread is offered any more, whoever it is (the owner's
/// assistant and Home included), listed or found with `tool_find`, and
/// refused through `tool_run`: a project's playbooks are its wiki's pages
/// in `playbooks/`, written with `wiki_write`, never the record's
/// playbook rows. The commands stay the record's (a member's, and every
/// event already recorded replays), and the rows stay readable
/// (`record_rows` with `collection: playbooks`), so older playbooks can be
/// folded into pages.
pub const RETIRED_TOOLS: &[&str] = &["playbook_create", "playbook_update", "playbook_remove", "playbook_copy", "playbook_file"];

/// And these, one by one: what it reads of the workspace to place work;
/// a channel's reply (a channel's message routed to the project's
/// Discussion is answered there); and registering, updating and testing
/// the project's connections (a CLI or an MCP server already on a node).
/// A new one is the project's alone unless the member says otherwise; an
/// update or a test puts the connection in test (its routines wait until
/// the hub has checked it, and a broken result holds until a new reader),
/// so they are allowed only on the connections offered to the thread:
/// the hub refuses any other ([`refused_integration`]), and the record
/// refuses one that serves other work. Signing in and removing stay the member's.
/// And a picture uploaded for its project's icon (`picture_upload`, then
/// `project_set_icon`). And several of its project's settings proposed
/// to the member as one ask (`settings_propose`, a part each).
pub const HIVE_TOOLS: &[&str] = &[
    "settings_propose",
    "picture_upload",
    "notice_post",
    // A stale notice withdrawn (its own, its helpers', its project's):
    // never core, found with `tool_find`; `notice_post` supersedes too.
    "notice_withdraw",
    "channel_send",
    CHANNEL_REACT,
    CHANNEL_EDIT,
    CHANNEL_UNSEND,
    CHANNEL_LOCATION,
    CHANNEL_LOCATION_REQUEST,
    "connection_make",
    "connection_update",
    "connection_test",
    "channel_sent",
    RENDER_IMAGE,
    "channels_catalog",
    "accounts_list",
    "hub_status",
    "node_capacity",
    "fleet_status",
    "fleet_check",
    "lifecycle_preflight",
    "providers_list",
    "settings_defaults",
    "settings_list",
    "plugins_available",
    "harness_versions",
    // What an answer to an ask showing deliverables carried (the revision
    // edited to, the notes attached): the record takes it from the member
    // or the ask's project's Hive alone, never a worker
    // (`reduce::deliverable`), so no worker is offered it.
    "deliverable_answer_review",
];

/// Under the Hive's prefixes, and still the owner's: which compartment a
/// project is in, which folders its threads read and write on machines, and
/// the usage settings. A wiki picture's bytes are the
/// Hive's and a worker's (`wiki_asset_read`: the read keeps each to the
/// wikis it may read). The member's past messages in a thread it sees are the Hive's
/// (`thread_member_messages`: the read keeps a thread's sight, its sealed
/// walls, a contact's conversation out and Memory's floor).
pub const HIVE_EXCLUDED: &[&str] = &[
    "project_set_compartment",
    "project_set_folder_access",
    "usage_set_settings",
    // TP-3: the member's own marks, order and notifications, under the
    // Hive's prefixes; a project's Hive is given them, if at all, with the
    // rest of its lazy tools in Wave 4 (TP-4), never by a prefix's chance.
    "thread_seen",
    "thread_reorder",
    "rule_mark",
    "project_set_notifications",
];

/// What a worker whose role writes outside is offered beside its own:
/// sending on a channel, and reading what was sent.
pub const OUTWARD_TOOLS: &[&str] = &["channel_send", CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION, CHANNEL_LOCATION_REQUEST, "channel_sent"];

/// Ask and notice management tools the hub offers only to the owner's
/// assistant family (`AssistantCaller::Owner`: the assistant thread, its
/// helpers outside projects, an earlier assistant thread, the owner's
/// routines' runs), never to Home threads (`Work`), project Hives (`Hive`),
/// workers or contacts. The record narrows them further: it takes them
/// only from the member or `Workspace::assistant_thread`, refusing any
/// other thread of the family (`NotAllowed`), and refuses that thread what
/// is still the member's: a one-time secret, another member's ask, a
/// sealed compartment.
pub const OWNER_ONLY_TOOLS: &[&str] = &[
    "ask_answer_many",
    "ask_take_back",
    "ask_edit",
    "ask_split",
    "notice_dismiss",
    // A thread's request for an integration, answered for the owner
    // (`architecture/mcp-tool-parity` Wave 1): the record takes it from the
    // member or `Workspace::assistant_thread` alone, held to what it sees.
    "integration_resolve_access_request",
    // The owner's assistant's admin (TP-3, `pill_proto::OWNER_ASSISTANT_COMMANDS`):
    // letting a waiting screen in or turning it away, and saying a waiting
    // stranger is not who a name-only pre-approval names. The record takes
    // each from the member or `Workspace::assistant_thread` alone.
    "device_approve_pairing",
    "device_deny_pairing",
    "assistant_request_dismiss_match",
    // And the read that finds the waiting screens' ids, never their keys.
    "device_pairing_requests",
];

/// What a thread that only reads (`runner::reads_only_of`: its role, or a
/// thread it helps up the chain) is never offered, though its kind of
/// caller is: the deliverable tools that write (registering, committing,
/// pinning, patching, proposing, answering, leaving or discarding a note,
/// archiving), and the worker's own changes beside them (a resource taken
/// or given back, a board channel pinned or muted). The hub refuses a call of them
/// too ([`READS_ONLY_REFUSED`]), by name or through `tool_run`, and its
/// prompt names none of them (`prompt::Exposed::held_to_reads_only`).
pub const READS_ONLY_HELD: &[&str] = &[
    // A credential kept in the owner's vault (AVW-1).
    crate::vault_store::TOOL,
    "deliverable_register",
    crate::deliverables::COMMIT,
    "deliverable_pin",
    crate::deliverables::PATCH,
    crate::deliverables::PROPOSE,
    "deliverable_note_update",
    crate::deliverable_providers::LINK,
    crate::deliverable_providers::SYNC,
    crate::deliverable_providers::PURGE,
    // Nor does it open a discussion in another project: it flags what it
    // found to its own Hive (`prompt::READER_CROSS_PROJECT_RULE`).
    "discussion_create",
    // Nor does it publish an app with AppDrop: it lists links and reads
    // their crash reports alone.
    crate::integrations::appdrop::PUBLISH_TOOL,
    // Nor does it keep a pull request's card or fetch one again: each
    // commits a deliverable's revision.
    crate::integrations::git_forge::SNAPSHOT_TOOL,
    crate::integrations::git_forge::REFRESH_TOOL,
    // Nor does it send an approved email or invite.
    crate::integrations::outward_email_cal::OUTWARD_SEND_TOOL,
    // Nor does it add a deliverable's revision, settle a proposal, leave
    // or discard a note, or archive one.
    "deliverable_commit_revision",
    "deliverable_resolve_proposal",
    "deliverable_note_add",
    "deliverable_note_discard",
    "deliverable_archive",
    // Nor does it take a resource or give one back, nor pin or mute a
    // board channel: it reads who holds a lease (`board_leases`) alone.
    "resource_take",
    "resource_give_back",
    "board_channel_pref",
    // Nor asks for a machine's remote commands: it runs none
    // (`record::reduce::remote::configure_seen`).
    "node_remote_commands_configure",
    // Nor share a card, change one or turn one off: it lists them alone.
    crate::cards::CREATE,
    crate::cards::UPDATE,
    crate::cards::REVOKE,
    // Nor saves a file into a folder (`crate::file_save`), which refuses
    // it too.
    crate::file_save::ATTACHMENT_SAVE,
    crate::file_save::FILES_SAVE_FROM_NODE,
    crate::file_save::WIKI_ASSET_SAVE,
    crate::deliverables::SAVE,
    // Nor mints a public download link to a file (`files.download_link`,
    // which `board::read` refuses it too, `Held::Writes`).
    "files_download_link",
    // Nor changes a file on the owner's machines: it lists, reads, finds
    // and searches them alone.
    crate::file_write::WRITE_TOOL,
    crate::file_write::EDIT_TOOL,
    crate::file_write::MOVE_TOOL,
    crate::file_write::DELETE_TOOL,
    crate::file_write::MKDIR_TOOL,
    // Nor promotes a working asset, nor starts, tells or cancels a metered
    // render (NI-W7): it reads them (`media_render_status`).
    "deliverable_promote",
    crate::integrations::media_render::START_TOOL,
    crate::integrations::media_render::UPDATE_TOOL,
    crate::integrations::media_render::CANCEL_TOOL,
    // Nor saves or removes a prompt snippet: it reads them
    // (`record_rows`), and the record refuses it too.
    "snippet_save",
    "snippet_remove",
    // Nor rewinds a thread: that stops its turn and may put files back. It
    // reads what one would do (`thread_rewind_preview`) alone.
    "thread_rewind",
];

/// What a thread in an Isolated VM (`file_write::runs_in_vm`) is never
/// offered, though its kind of caller is: whatever reads, writes, searches
/// or runs a program on a machine outside its VM. A call of one is refused
/// all the same ([`Tools::dispatch`]), and again where it is done; its
/// prompt names none of them
/// (`prompt::Exposed::held_to_vm`). `files_list_on_node` and
/// `files_read_from_node` stay, for the hub's kept files alone, and say so
/// ([`held_to_vm`]).
pub const VM_HELD: &[&str] = &[
    "files_grep",
    "files_find",
    "files_volumes",
    "files_recent",
    "files_reveal",
    crate::file_write::WRITE_TOOL,
    crate::file_write::EDIT_TOOL,
    crate::file_write::MOVE_TOOL,
    crate::file_write::DELETE_TOOL,
    crate::file_write::MKDIR_TOOL,
    // Saved into a thread's folder on its machine (`crate::file_save`).
    crate::file_save::ATTACHMENT_SAVE,
    crate::file_save::FILES_SAVE_FROM_NODE,
    crate::file_save::WIKI_ASSET_SAVE,
    crate::deliverables::SAVE,
    // More folders on a machine, which one in a VM never asks for
    // (`record::reduce::folder_access::seen`).
    "thread_allow_paths",
    // The machine's own git, run in the thread's folder.
    crate::git_handoff::PUBLISH,
    crate::git_handoff::FETCH,
    crate::git_handoff::GIT_FETCH,
    "thread_changes",
    "thread_rewind_preview",
    // A View's program, run or checked there, and looks at a machine's own
    // disk or at who its CLIs are signed in as.
    "sidebar_page_action_run",
    "sidebar_page_action_preflight",
    "node_detect_local_skills",
    "git_detect",
    "git_verify",
    "memory_detect",
    // A fill, typed into a machine's browser.
    "secret_card_fill",
    "secret_login_fill",
    // A connection, checked on a machine by what it names there.
    "connection_make",
    "connection_update",
    "connection_test",
    // The owner's integration setup, run on the machine that keeps it
    // (`crate::integrations::SETUP_TOOLS`), which of a profile's secrets it
    // keeps, and the setup steps asked of him
    // (`pill_proto::INTEGRATION_SETUP_ASKED`). Using one already connected
    // stays the integration's own to allow (its `vms` setting).
    crate::integrations::PLUGIN_CHECK_TOOL,
    crate::integrations::PROFILE_TEST_TOOL,
    crate::integrations::OWNER_STEP_TOOL,
    crate::integrations::OWNER_STEP_START_TOOL,
    crate::integrations::OWNER_STEP_POLL_TOOL,
    crate::integrations::OWNER_STEP_CANCEL_TOOL,
    crate::integrations::OWNER_STEP_INPUT_TOOL,
    crate::integrations::EXTENSION_PAIR_TOOL,
    "integration_profile_secrets_status",
    "integration_install",
    "integration_profile_secret_set",
    "integration_profile_secret_clear",
    "integration_plugin_add",
    "integration_plugin_approve",
    "integration_plugin_remove",
    // A harness's sign-in and its CLI's updates, read, looked up or changed
    // on the owner's machines. His sign-ins for Views (`sidebar_page_auth`)
    // stay: the hub alone keeps them, and no machine is asked.
    crate::sign_in_tools::HARNESS_SIGN_IN,
    crate::sign_in_tools::HARNESS_UPDATES,
];

/// Why a thread in an Isolated VM is refused a tool of [`VM_HELD`], however
/// it calls it.
fn vm_refused(tool: &str) -> String {
    format!("`{tool}` is refused to a thread in an isolated VM: it acts on a machine outside it. Ask your project's Hive (or the member)")
}

/// The reads of [`VM_HELD`]'s family a thread in an Isolated VM keeps, with
/// what each says to it: the hub's kept files, no machine.
const VM_KEPT_READS: &[(&str, &str)] = &[
    ("files_list_on_node", "List the folder of an upload the hub keeps: `node: \"hub\"` and its full `path`, as its message gives it. This thread runs in an Isolated VM: no machine's folders are listed."),
    ("files_read_from_node", "Read an upload the hub keeps: `node: \"hub\"` and its full `path`, as its message gives it. By bytes from `offset`, at most 256 KiB (`length`), as text or base64; or by lines (`start_line`/`end_line`, or `tail_lines`), numbered. This thread runs in an Isolated VM: no machine's files are read."),
];

/// A list held as a thread's in an Isolated VM is: nothing of [`VM_HELD`],
/// and the two reads it keeps naming the hub's kept files alone
/// ([`VM_KEPT_READS`]: `node` is `hub`, and there is no `place`).
pub fn held_to_vm(mut list: Vec<ToolSpec>) -> Vec<ToolSpec> {
    list.retain(|tool| !VM_HELD.contains(&tool.name.as_str()));
    for tool in &mut list {
        let Some((_, said)) = VM_KEPT_READS.iter().find(|(name, _)| *name == tool.name) else { continue };
        tool.description = (*said).to_owned();
        if let Some(Value::Object(properties)) = tool.input.get_mut("properties") {
            properties.remove("place");
            properties.insert("node".into(), json!({ "type": "string", "enum": ["hub"], "description": "`hub`: the files the hub keeps." }));
        }
        if let Some(shape) = tool.input.as_object_mut() {
            shape.insert("required".into(), json!(["node", "path"]));
        }
    }
    list
}

/// Why a thread that only reads is refused `files_write_on_node`,
/// `files_edit_on_node`, `files_move_on_node`, `files_delete_on_node` or
/// `files_mkdir_on_node`.
pub const FILES_WRITE_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it may list, read, find and search files on the owner's machines, never write, edit, move, delete or make them; flag a change it needs to your own Hive (ask_raise or board_post)"}"#;

/// Why a thread that only reads is refused `thread_rewind`.
pub const REWIND_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it may read what a rewind would do (`thread_rewind_preview`), never rewind a thread; flag one that needs it to your own Hive (ask_raise or board_post)"}"#;

/// Why a thread that only reads is refused `integration_appdrop_publish`.
pub const APPDROP_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it may list AppDrop links (`integration_appdrop_drops`) and read their crash reports (`integration_appdrop_crashes`), never publish"}"#;

/// Why a thread that only reads is refused `integration_pr_snapshot` or
/// `integration_pr_refresh`: each commits a pull request card's revision.
pub const PR_CARD_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it keeps no pull request card and fetches none again (each commits a revision); read a card that is there (`deliverable_inspect`), or flag what it needs to your own Hive (ask_raise or board_post)"}"#;
/// Why a thread that only reads is refused `integration_outward_send`.
pub const OUTWARD_SEND_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it sends no email or invite, approved or not; flag what should go out to your own Hive (ask_raise or board_post)"}"#;

/// Whether an `ask_raise`'s arguments name any deliverable to pin. None, a
/// null and an empty list name none; anything else does, so what cannot be
/// read is never let through as naming none.
fn pins_deliverables(arguments: &Value) -> bool {
    match arguments.get("deliverables") {
        None | Some(Value::Null) => false,
        Some(Value::Array(named)) => !named.is_empty(),
        Some(_) => true,
    }
}

/// Why a thread that only reads is refused a tool in [`READS_ONLY_HELD`],
/// or an ask raised with `deliverables` ([`pins_deliverables`]):
/// said as the deliverable tools say it (`read_only`).
pub const READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it may inspect and compare deliverables and read their notes, never register, commit, pin, edit, propose, settle, archive or answer them, nor leave or discard a note"}"#;

/// The tools of the skills the hub keeps (Slice 4 of
/// `architecture/centralized-skills-and-mcp`): settings, each asked of the
/// member and done as him once he says yes (`pill_proto::hub_finishes`),
/// offered to the owner's assistant and Home's threads ([`allowed`]: never
/// a project's Hive or worker, never a contact's conversation). Never to a
/// thread [`kept_from_skills`] holds back, which the hub refuses one
/// too, however it calls (by name, through `tool_run`, or over the socket:
/// `WayIn::apply`). The MCP servers the hub keeps have no tool here:
/// Integrations manages them, and `mcp_server.*` is the member's alone
/// (`pill_proto::settings::HUMAN_ONLY_COMMANDS`).
pub const SKILLS_TOOLS: &[&str] = &["skill_create", "skill_update", "skill_put_files", "skill_set_access", "skill_delete"];

/// Why a thread [`kept_from_skills`] holds back is refused one of
/// [`SKILLS_TOOLS`]: the same words whatever the reason.
pub const SKILLS_REFUSED: &str = "the workspace's skills are changed only by a thread that writes, outside any sealed compartment and never a contact's conversation: ask the member";

/// Whether a thread is kept from the skills the hub keeps (fails closed): a contact's conversation (or one the record does not
/// know), a thread that only reads (`runner::reads_only_of`: its role, or
/// a thread it helps up the chain), or one with a side of its work in a
/// sealed compartment, whose words would reach every project.
pub fn kept_from_skills(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<bool, pill_record::StoreError> {
    if row.contact_conversation() || crate::runner::reads_only_of(store, row)? {
        return Ok(true);
    }
    Ok(crate::reach::reaching(store, row)?.sides().any(|side| side.sealed))
}

/// Why a thread that only reads is refused a resource taken or given back,
/// or a board channel pinned or muted.
pub const READS_ONLY_CHANGE_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it may read who holds a lease (`board_leases`), never take or give back a resource nor pin or mute a board channel; flag a resource it needs to your own Hive (ask_raise or board_post)"}"#;

/// Why a thread that only reads is refused a card made, changed or turned
/// off (PC-2's card tools; it lists them).
pub const CARDS_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it lists cards (`card_list`), never makes, changes or turns one off; hand that to a role that writes, or flag it to your own Hive (ask_raise or board_post)"}"#;
/// Why a thread that only reads is refused a render tool that changes
/// something (NI-W7).
pub const RENDER_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it may estimate renders and read them (`media_render_estimate`, `media_render_status`), never start, update or cancel one"}"#;

/// Why a thread that only reads is refused `secret_store` (AVW-1).
pub const VAULT_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it keeps no secret in the vault; hand that to a role that writes, or flag it to your own Hive (ask_raise or board_post)"}"#;

/// The tools of the composer's prompt snippets (C12), a thread's only on a
/// hub that offers them (`pill_proto::composer::SYNCED_SNIPPETS_FEATURE`):
/// on any other they are in no list ([`Catalog::without_synced_snippets`]),
/// and refused with [`SNIPPETS_NOT_OFFERED`] however a thread sends them
/// (`WayIn::apply`), as `record_rows` of `snippets` is (`crate::reads`).
pub const SNIPPET_TOOLS: &[&str] = &["snippet_save", "snippet_remove"];

/// Why a thread is refused snippets on a hub that does not offer them.
pub const SNIPPETS_NOT_OFFERED: &str = "this hub does not offer prompt snippets";

/// Why a thread that only reads is refused a snippet saved or removed.
pub const SNIPPETS_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it reads snippets (`record_rows` with `collection: snippets`), never saves or removes one"}"#;

/// Why a thread that only reads is refused `discussion_create`.
pub const READS_ONLY_DISCUSSION_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it opens no discussion; flag what bears on another project to your own Hive (ask_raise or board_post)"}"#;

/// Why a thread that only reads is refused `node_remote_commands_configure`.
pub const REMOTE_COMMANDS_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it runs no remote command and asks for none on a machine; flag what it needs to your own Hive (ask_raise or board_post)"}"#;

/// Why a thread that only reads is refused `attachment_save`,
/// `files_save_from_node` and `wiki_asset_save` (`crate::file_save`): it writes into no folder,
/// and reads the file where it is.
pub const SAVE_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it saves no file into a folder; read the file where it is (`attachment_file`, `files_read_from_node`, `wiki_asset_read`), or flag what it needs to your own Hive (ask_raise or board_post)"}"#;

/// Why a thread that only reads is refused `files_download_link`: a link
/// is a live public capability, never a reader's to mint.
pub const DOWNLOAD_LINK_READS_ONLY_REFUSED: &str = r#"{"code":"read_only","message":"this thread only reads: it makes no download link; read the file where it is (`attachment_file`, `files_read_from_node`), or flag the link it needs to your own Hive (ask_raise or board_post)"}"#;

/// What a thread that only reads is told when it calls a tool in
/// [`READS_ONLY_HELD`]: [`READS_ONLY_REFUSED`] for a deliverable tool
/// (`deliverable_*`) alone, each other change its own words.
pub fn reads_only_refused(tool: &str) -> &'static str {
    if tool == "discussion_create" {
        READS_ONLY_DISCUSSION_REFUSED
    } else if tool == crate::integrations::appdrop::PUBLISH_TOOL {
        APPDROP_READS_ONLY_REFUSED
    } else if crate::integrations::git_forge::TOOLS.contains(&tool) {
        PR_CARD_READS_ONLY_REFUSED
    } else if tool == crate::integrations::outward_email_cal::OUTWARD_SEND_TOOL {
        OUTWARD_SEND_READS_ONLY_REFUSED
    } else if matches!(tool, "resource_take" | "resource_give_back" | "board_channel_pref") {
        READS_ONLY_CHANGE_REFUSED
    } else if tool == "node_remote_commands_configure" {
        REMOTE_COMMANDS_READS_ONLY_REFUSED
    } else if matches!(tool, crate::cards::CREATE | crate::cards::UPDATE | crate::cards::REVOKE) {
        CARDS_READS_ONLY_REFUSED
    } else if crate::file_save::is_tool(tool) {
        SAVE_READS_ONLY_REFUSED
    } else if tool == "files_download_link" {
        DOWNLOAD_LINK_READS_ONLY_REFUSED
    } else if crate::file_write::is_agent_write_tool(tool) {
        FILES_WRITE_READS_ONLY_REFUSED
    } else if crate::integrations::media_render::WRITE_TOOLS.contains(&tool) {
        RENDER_READS_ONLY_REFUSED
    } else if tool == crate::vault_store::TOOL {
        VAULT_READS_ONLY_REFUSED
    } else if tool == "thread_rewind" {
        REWIND_READS_ONLY_REFUSED
    } else if SNIPPET_TOOLS.contains(&tool) {
        SNIPPETS_READS_ONLY_REFUSED
    } else {
        READS_ONLY_REFUSED
    }
}

/// What only a project's own Hive is offered (the member keeps it through
/// the app), so a thread outside every project (the owner's assistant,
/// Home) is never offered a tool it can only be refused. The record
/// refuses each to every other thread, but for `item_set_scope`: the
/// thread holding an item's claim may set that item's lanes and touches
/// too, a path no agent is offered a tool for yet.
pub const HIVE_ONLY_TOOLS: &[&str] = &["project_set_check_in_ledger", "project_set_check_in_policy", "project_set_description", "item_batch", "item_set_scope", "item_decide_overlap"];

/// Whether a caller may use a tool of this name.
pub fn allowed(name: &str, caller: &AssistantCaller) -> bool {
    if RETIRED_TOOLS.contains(&name) {
        return false;
    }
    match caller {
        AssistantCaller::Owner => !HIVE_ONLY_TOOLS.contains(&name),
        AssistantCaller::Work => !OWNER_ONLY_TOOLS.contains(&name) && !HIVE_ONLY_TOOLS.contains(&name) && (!name.starts_with("assistant_") || A2A_TOOLS.contains(&name)),
        // `ask_` is one of the Hive's prefixes: the owner's own ask tools
        // are taken out first.
        AssistantCaller::Hive => {
            !OWNER_ONLY_TOOLS.contains(&name)
                && !HIVE_EXCLUDED.contains(&name)
                && (WORKER_TOOLS.contains(&name) || HIVE_TOOLS.contains(&name) || HIVE_PREFIXES.iter().any(|prefix| name.starts_with(prefix)))
        }
        AssistantCaller::Worker { drafts_outward } => WORKER_TOOLS.contains(&name) || (*drafts_outward && OUTWARD_TOOLS.contains(&name)),
        AssistantCaller::Contact(caps) => contact_may(name, caps),
    }
}

/// What a contact's conversation may call: nothing that is not named.
fn contact_may(name: &str, caller: &ContactCaller) -> bool {
    let caps = &caller.caps;
    // Contact wikis: reads where its mode is not `off`; writes in a 1:1
    // conversation whose mode is not `off`, or a group whose mode writes
    // its people's (never a read-only group). Never `wiki_pin`, Hive Review
    // or watched paths. The record holds each call to whose wiki it may
    // reach.
    if pill_proto::CONTACT_WIKI_READ_TOOLS.contains(&name) {
        return pill_proto::contact_wiki_reads(caller.wiki_mode());
    }
    if pill_proto::CONTACT_WIKI_WRITE_TOOLS.contains(&name) {
        return pill_proto::contact_wiki_writes(caller.wiki_mode(), caller.is_group);
    }
    // A picture for a reply (`render_image`) goes where the reply goes.
    // Their own location, read or asked for on their own line (the
    // record holds it to them alone).
    // A helper that answers no conversation writes on no channel: its
    // parent replies to them (the record refuses it too).
    if [CHANNEL_SEND, CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION, CHANNEL_LOCATION_REQUEST, RENDER_IMAGE].contains(&name) {
        return caps.auto_reply && caller.writes_channel;
    }
    // A card goes where the reply goes too (PC-4): made, changed, turned
    // off and listed by a conversation that writes on its line and whose
    // access runs tools, never a `read_only` one, nor one sealed in, and
    // only on a hub with cards on. `crate::cards` holds it to its own cards and files, and a public link
    // to its contact's own permission (it raises no ask).
    if crate::cards::is_tool(name) {
        return caller.cards && caps.auto_reply && caps.run_tools && caller.writes_channel && !caller.sealed;
    }
    if MEMORY_TOOLS.contains(&name) {
        return caps.memory_read();
    }
    if A2A_TOOLS.contains(&name) {
        return caps.a2a_enabled;
    }
    if CONTACT_SELF_TOOLS.contains(&name) {
        return true;
    }
    if CONTACT_HIVE_TOOLS.contains(&name) {
        // A helper keeps notes as its contact, but asks no peer: only a
        // conversation itself does (the record refuses a helper too).
        let peer = matches!(name, "thread_ask_peer" | "thread_answer_peer");
        return caller.shares_hive_mind() && !(peer && caller.helper);
    }
    if CONTACT_TRUSTED_SUBAGENT_TOOLS.contains(&name) {
        return caller.trusted_subagents();
    }
    caps.run_tools && CONTACT_RUN_TOOLS.contains(&name)
}

/// The tool that draws a picture the hub keeps (`render.image`).
pub const RENDER_IMAGE: &str = "render_image";

/// The tool that sends on a channel.
pub const CHANNEL_SEND: &str = "channel_send";
/// The tool that reacts on a channel: offered only where a channel the
/// thread may send on sends reactions.
pub const CHANNEL_REACT: &str = "channel_react";
/// The tool that edits a message the thread sent: offered only where a
/// channel the thread may send on edits messages.
pub const CHANNEL_EDIT: &str = "channel_edit";
/// The tool that takes back a message the thread sent: offered only where
/// a channel the thread may send on deletes messages.
pub const CHANNEL_UNSEND: &str = "channel_unsend";
/// The tool that reads the latest location someone shares with a line
/// (`channel.location`, 1:1 only): offered only where a channel the thread
/// may send on reads shared locations. Never in a core list.
pub const CHANNEL_LOCATION: &str = "channel_location";
/// The tool that asks someone to share their location with a line
/// (`channel.location_request`, 1:1 only): offered only where a channel
/// the thread may send on requests locations. Never in a core list.
pub const CHANNEL_LOCATION_REQUEST: &str = "channel_location_request";

/// The tool a thread hands what it found to the owner's assistant with
/// (`assistant.a2a.send`, leaving `to` out).
pub const A2A_SEND: &str = "assistant_a2a_send";
/// What a workspace routine's run (or a helper or handoff under one) is
/// never given: anything that writes on a channel, and a ping to the
/// member's devices (`notify_user`): what it finds goes to the owner's
/// assistant, which decides what reaches him. Each is refused when called
/// anyway (directly or through `tool_run`): a channel tool with
/// `pill_record::WORKSPACE_ROUTINE_CHANNEL_REFUSED` (which the record also
/// says of each channel write), `notify_user` with
/// [`crate::notifications::WORKSPACE_ROUTINE_NOTIFY_REFUSED`].
pub const WORKSPACE_ROUTINE_HELD: &[&str] = &[CHANNEL_SEND, CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION_REQUEST, crate::notifications::TOOL];
/// What a workspace routine's run is listed whatever its tier, where it may
/// call it: how it hands what it found to the owner's assistant.
pub const WORKSPACE_ROUTINE_LISTED: &[&str] = &[A2A_SEND];

/// What a Hive Review of a project's wiki is never given: proposing or
/// creating an outcome, filing items (one or a batch) and starting
/// threads. The review is direct maintenance the hub authorized, carried
/// out in its own turn with the wiki tools, never tracked or handed on.
/// Each is refused when called anyway (directly or through `tool_run`)
/// with [`WIKI_REVIEW_DELEGATION_REFUSED`].
pub const WIKI_REVIEW_HELD: &[&str] = &["outcome_propose", "outcome_create", "item_file", "item_batch", "thread_create"];

/// Why a Hive Review of the wiki is refused a tool of [`WIKI_REVIEW_HELD`].
pub const WIKI_REVIEW_DELEGATION_REFUSED: &str =
    "this wiki review is direct maintenance: carry out each wiki change yourself in this turn with the wiki tools; it never proposes outcomes, files items or starts threads";

/// What a thread in a cloud sandbox is listed beyond its tier's core
/// ([`Tools::listing_for`]): the owner's files on other machines, read,
/// browsed, found and searched as at once as its own disk's, wherever it
/// is held them ([`allowed`] still decides).
/// A file there written whole or edited is listed too
/// (`files_write_on_node`, `files_edit_on_node`); moved, deleted and made
/// ones are found with [`TOOL_FIND`].
pub const SANDBOX_FILES_LISTED: &[&str] = &["files_read_from_node", "files_list_on_node", "files_find", "files_grep", crate::file_write::WRITE_TOOL, crate::file_write::EDIT_TOOL];

/// The reads of [`SANDBOX_FILES_LISTED`], all a Hive Review of the wiki in a
/// cloud sandbox is listed of it ([`Listing::wiki_review`]): it checks the
/// owner's files against the wiki and changes none.
pub const SANDBOX_FILES_READ: &[&str] = &["files_read_from_node", "files_list_on_node", "files_find", "files_grep"];

/// What a Hive Review of a project's wiki is listed under the tiered
/// surface, in place of its tier's core ([`Listing::core`]): every tool its
/// checklist has it call (`pill_proto::wiki_review_prompt`), and nothing it
/// never needs, since each review pays for every schema it is listed. The
/// rest of the Hive's tools it finds with [`TOOL_FIND`] and runs with
/// [`TOOL_RUN`], but those of [`WIKI_REVIEW_HELD`]. Listed only where it is
/// held: [`allowed`] still decides.
pub const WIKI_REVIEW_CORE: &[&str] = &[
    "wiki_index",
    "wiki_read",
    "wiki_search",
    "wiki_history",
    "wiki_write",
    "wiki_move",
    "wiki_split",
    "wiki_archive",
    "wiki_verify",
    "wiki_flag_stale",
    "wiki_asset_list",
    "wiki_asset_upload",
    "record_rows",
    "items_closed",
    "board_list_channels",
    "board_read",
    "threads_index",
    "recall_search",
    "recall_read",
    "files_list_on_node",
    "files_read_from_node",
    "ask_raise",
];

/// What speaks to someone outside on a channel, which a Hive Review of the
/// wiki under the tiered surface neither finds nor runs through [`TOOL_RUN`]
/// ([`WIKI_REVIEW_UNREACHED`]). It is listed none of them, and a call of one
/// should never read as [`TOOL_RUN`]'s: what it must tell the owner is its
/// report, or an ask.
pub const WIKI_REVIEW_UNSPOKEN: &[&str] = &[CHANNEL_SEND, CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION_REQUEST];

/// Why [`TOOL_RUN`] refuses a wiki review a tool of [`WIKI_REVIEW_UNSPOKEN`].
pub const WIKI_REVIEW_UNSPOKEN_REFUSED: &str = "a wiki review runs no channel tool through `tool_run`: say it in your report, or ask the owner with `ask_raise`";

/// All a Hive Review of the wiki under the tiered surface neither finds nor
/// runs through [`TOOL_RUN`] ([`Listing::unreached`]): what speaks on a
/// channel ([`WIKI_REVIEW_UNSPOKEN`]), and the writes of the owner's files
/// (`file_write::AGENT_WRITE_TOOLS`), which it checks against the wiki and
/// never changes. A write is refused called by its own name too, on either
/// surface ([`Tools::dispatch`]).
pub const WIKI_REVIEW_UNREACHED: &[&str] = &[
    CHANNEL_SEND,
    CHANNEL_REACT,
    CHANNEL_EDIT,
    CHANNEL_UNSEND,
    CHANNEL_LOCATION_REQUEST,
    crate::file_write::WRITE_TOOL,
    crate::file_write::EDIT_TOOL,
    crate::file_write::MOVE_TOOL,
    crate::file_write::DELETE_TOOL,
    crate::file_write::MKDIR_TOOL,
];

/// Why a wiki review is refused a write of the owner's files, however it
/// calls it.
pub const WIKI_REVIEW_FILES_REFUSED: &str =
    "a wiki review only reads files on the owner's machines: it never writes, edits, moves, deletes or makes them. Keep the wiki true to them with the wiki tools, and say in your report what a file needs changed";

/// Why [`TOOL_RUN`] refuses a wiki review a tool of
/// [`WIKI_REVIEW_UNREACHED`].
fn wiki_review_unreached_refused(tool: &str) -> &'static str {
    if crate::file_write::is_agent_write_tool(tool) {
        WIKI_REVIEW_FILES_REFUSED
    } else {
        WIKI_REVIEW_UNSPOKEN_REFUSED
    }
}

/// The fields a Hive Review of the wiki is not shown on the tools it is
/// listed ([`Listing::hides`]): all optional, and none of its work. It keeps
/// its own project's wiki, so no `project` or `contact` on a wiki tool; it
/// checks claims by a thread or a few words, so none of Memory's, the
/// board's or the registry's finer filters; and it asks plain questions.
/// Display only, as [`THREADS_INDEX_ADVERTISED`] is: a call that sends one is
/// read as before, and `tool_find` still shows each tool whole.
pub const WIKI_REVIEW_OMITTED: &[(&str, &[&str])] = &[
    ("wiki_index", &["project", "contact", "all_contacts"]),
    ("wiki_read", &["project", "contact"]),
    ("wiki_search", &["project", "contact", "all_contacts"]),
    ("wiki_history", &["project", "contact"]),
    ("wiki_write", &["project", "contact"]),
    ("wiki_move", &["project", "contact"]),
    ("wiki_split", &["project", "contact"]),
    ("wiki_archive", &["project", "contact"]),
    ("wiki_verify", &["project", "contact"]),
    ("wiki_flag_stale", &["project", "contact"]),
    ("wiki_asset_list", &["project", "contact"]),
    ("wiki_asset_upload", &["project", "contact"]),
    ("items_closed", &["project"]),
    ("board_list_channels", &["project"]),
    ("board_read", &["project", "by", "mentions", "notices", "re", "wait", "fields"]),
    ("threads_index", &["project", "all_projects", "outcome", "role", "parent_thread", "relation", "include_history"]),
    ("recall_search", &["project", "exclude_projects", "contact", "exclude_contacts", "context", "line"]),
    ("recall_read", &["project", "exclude_projects", "contact", "exclude_contacts", "context", "line", "recall", "fields"]),
    ("files_list_on_node", &["place", "include_hidden", "include_ignored"]),
    ("files_read_from_node", &["place", "offset", "length", "line_numbers"]),
    ("ask_raise", &["attachments", "blocks", "figures", "plan", "not_measured", "gate", "gates", "item", "thread", "to", "together", "blocking"]),
];

/// What a project's Hive check-in is listed beyond its tier's core
/// ([`Tools::listing_for`]): the compact check-in management tools it
/// reaches for most (releasing a hold, acting in a batch, handing an
/// outcome over, its check-in state, ledger and policy, and a named
/// discussion's member messages), so a check-in never spends a call
/// finding one. Kept within the Hive's tiered quota (40 tools, 48 KiB as
/// sent, `tests/tool_budgets.rs`): any other tool its lines name
/// (`pill_record::CHECK_IN_LINE`, `MICRO_CHECK_IN_LINE`, `REACT_LINE`,
/// `ROUTINE_REACT_LINE`, `DISPATCH_LINE`, the policy's over-limit note) is
/// the Hive's and found with [`TOOL_FIND`]. Listed only where it is held:
/// [`allowed`] still decides.
pub const CHECK_IN_LISTED: &[&str] = &[
    "hold_release",
    "item_batch",
    "outcome_hand_over",
    "project_check_in_state",
    "project_set_check_in_ledger",
    "project_set_check_in_policy",
    "thread_member_messages",
];

/// What a thread that may run a command-line integration now
/// (`integrations::has_usable_cli`) is listed beyond its tier's core
/// ([`Tools::listing_for`]): what runs one, and what says how, so it
/// reaches for them at once, as its opening tells it, never for a job on
/// the machine that keeps the program. The same two whatever it may run,
/// so its list changes only with its first and its last. A Hive Review of
/// the wiki, which runs none, is never listed them, and any other thread
/// finds them with [`TOOL_FIND`]. Listed only where held: [`allowed`]
/// still decides.
pub const CLI_INTEGRATIONS_LISTED: &[&str] = &[crate::integrations::CATALOG_TOOL, crate::integrations::EXEC_TOOL];

/// The optional fields a project's Hive check-in is not shown of
/// [`CLI_INTEGRATIONS_LISTED`], so its list, the longest of any thread's
/// with [`CHECK_IN_LISTED`], stays within the Hive's tiered quota: the
/// catalog cut to what it may use (its opening lists those) or whole as
/// Settings has it, and how a call's output is sized or kept in a file and a
/// leased secret given. Taken all the same when passed.
pub const CHECK_IN_CLI_OMITTED: &[(&str, &[&str])] = &[(crate::integrations::CATALOG_TOOL, &["usable_only", "setup"]), (crate::integrations::EXEC_TOOL, &["output_kb", "output_file", "secret_lease"])];

/// The optional fields a worker is not shown of [`CLI_INTEGRATIONS_LISTED`],
/// so its list and a writer's, the longest of a worker's, keep room within
/// their quotas: the catalog cut to what it may use (its opening lists those)
/// or whole as Settings has it (it holds no setup tool), and how much of a
/// call's output it is given (`output_file` keeps more than that asks for).
/// Taken all the same when passed.
pub const WORKER_CLI_OMITTED: &[(&str, &[&str])] = &[(crate::integrations::CATALOG_TOOL, &["usable_only", "setup"]), (crate::integrations::EXEC_TOOL, &["output_kb"])];

/// What a caller is not shown of [`CLI_INTEGRATIONS_LISTED`], where it is
/// listed them: a check-in's [`CHECK_IN_CLI_OMITTED`], a worker's
/// [`WORKER_CLI_OMITTED`], any other's nothing.
pub fn cli_omitted(caller: &AssistantCaller, check_in: bool) -> &'static [(&'static str, &'static [&'static str])] {
    match caller {
        _ if check_in => CHECK_IN_CLI_OMITTED,
        AssistantCaller::Worker { .. } => WORKER_CLI_OMITTED,
        _ => &[],
    }
}

/// Whether a thread is a workspace routine's run, or a helper or handoff
/// under one (`SqliteStore::is_workspace_routine_thread`). A thread the
/// record does not have is not one.
pub fn workspace_routine(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<bool, pill_record::StoreError> {
    match store.find::<pill_proto::Thread>(thread.as_str())? {
        Some(row) => store.is_workspace_routine_thread(&row),
        None => Ok(false),
    }
}

/// Whether a thread is the discussion the hub opens for a Hive Review of a
/// project's wiki (`pill_proto::WIKI_REVIEW_WHY`). Its origin is set when it
/// is made and never changes, so neither does what it is listed. A thread
/// the record does not have is not one.
pub fn wiki_review(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<bool, pill_record::StoreError> {
    Ok(thread_flags(store, thread)?.wiki_review)
}

/// What decides a thread's list beyond its caller, read from its row once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadFlags {
    /// A workspace routine's run, or under one ([`workspace_routine`]).
    pub routine: bool,
    /// A Hive Review of the project's wiki ([`wiki_review`]).
    pub wiki_review: bool,
    /// A project's Hive check-in (`pill_record::CHECK_IN`): a hidden Hive
    /// worker the hub opens for the project's scope, an outcome's or an
    /// item's. Keyed on its origin's `why` alone, which is set when it is
    /// made and never changes, even when `show_lasting_worker` shows it
    /// (clearing its `hidden` and `scope`), so neither does what it is
    /// listed: its tool list never shifts mid-thread, and its cached prefix
    /// holds.
    pub check_in: bool,
}

/// What a thread that only reads is never offered: what writes a
/// deliverable ([`READS_ONLY_HELD`]), a push to origin or a branch's
/// deletion there (the hub refuses it both too, `git_handoff::push_policy`),
/// a tag pushed or deleted (`git_tag`; its tags it reads with
/// `git_remote_refs`), nor to destroy a sandbox a job kept or revoke the
/// links into one others may be using.
fn held_from_reader(name: &str) -> bool {
    READS_ONLY_HELD.contains(&name) || name == crate::git_handoff::PUSH || name == crate::git_handoff::DELETE || name == crate::git_handoff::GIT_TAG || name == SANDBOX_DESTROY || name == SANDBOX_PREVIEW_REVOKE
}

/// Everything a thread's tool list is made from beyond the hub's own
/// tools ([`list_facts`]), read in one go.
#[derive(Clone, Debug, PartialEq)]
struct ListFacts {
    caller: AssistantCaller,
    flags: ThreadFlags,
    actions: ChannelActions,
    reads_only: bool,
    /// It runs in an Isolated VM (`file_write::runs_in_vm`).
    in_vm: bool,
    kept_from_skills: bool,
    /// It may run a command-line integration ([`has_usable_cli`]).
    has_usable_cli: bool,
}

impl ListFacts {
    /// Nothing read: the narrowest list, never the widest (a contact's
    /// caller, no channel action, read-only, in a VM and kept from skills).
    fn unread() -> ListFacts {
        ListFacts { caller: AssistantCaller::Contact(ContactCaller::default()), flags: ThreadFlags::default(), actions: ChannelActions::default(), reads_only: true, in_vm: true, kept_from_skills: true, has_usable_cli: false }
    }
}

/// A thread's [`ListFacts`] from one read: who it is to the Assistant
/// ([`caller_in`]), its flags ([`thread_flags`]), what its channels do
/// ([`channel_actions`]; never read for a workspace routine's run), whether
/// it only reads (`runner::reads_only_of`), whether it runs in an Isolated
/// VM (`file_write::runs_in_vm`), whether it is kept from the skills
/// ([`kept_from_skills`]) and whether it may run one of `plugins`'
/// command-line integrations ([`has_usable_cli`]). Each read by key, up its
/// bounded lineage, or from the small channel, plugin and integration
/// tables: fit for the record's short readers. Each part unread falls back
/// as its own read alone did: the narrowest list, never the widest.
fn list_facts(store: &pill_record::SqliteStore, thread: &ThreadId, plugins: &dyn crate::integrations::ToldOf, now: pill_proto::Millis) -> ListFacts {
    let unread = ListFacts::unread();
    let caller = caller_in(store, thread).unwrap_or(unread.caller);
    let flags = thread_flags(store, thread).unwrap_or_default();
    let actions = if flags.routine { ChannelActions::default() } else { channel_actions(store, thread, &caller).unwrap_or_default() };
    let row = store.find::<pill_proto::Thread>(thread.as_str()).ok().flatten();
    let reads_only = row.as_ref().is_none_or(|row| crate::runner::reads_only_of(store, row).unwrap_or(true));
    let in_vm = row.as_ref().is_none_or(|row| crate::file_write::runs_in_vm(store, row).unwrap_or(true));
    let kept_from_skills = row.as_ref().is_none_or(|row| kept_from_skills(store, row).unwrap_or(true));
    let has_usable_cli = has_usable_cli(store, row.as_ref(), &caller, flags, plugins, now);
    ListFacts { caller, flags, actions, reads_only, in_vm, kept_from_skills, has_usable_cli }
}

/// Whether a thread is listed [`CLI_INTEGRATIONS_LISTED`]: it may run a
/// command-line integration of `plugins` where its turn runs
/// (`integrations::has_usable_cli`, which stops at the first). Never a
/// contact's conversation nor a Hive Review of the wiki, for which nothing
/// is read; nor a thread the record does not have. Unread: no.
fn has_usable_cli(store: &pill_record::SqliteStore, row: Option<&pill_proto::Thread>, caller: &AssistantCaller, flags: ThreadFlags, plugins: &dyn crate::integrations::ToldOf, now: pill_proto::Millis) -> bool {
    if flags.wiki_review || matches!(caller, AssistantCaller::Contact(_)) {
        return false;
    }
    row.is_some_and(|row| crate::integrations::has_usable_cli(store, row, plugins, now).unwrap_or(false))
}

/// What a thread's list is held to beyond its caller ([`Tools::held_for`]),
/// read from its row in one go ([`held_facts_of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeldFacts {
    flags: ThreadFlags,
    actions: ChannelActions,
    reads_only: bool,
    /// It runs in an Isolated VM (`file_write::runs_in_vm`).
    in_vm: bool,
    kept_from_skills: bool,
}

impl HeldFacts {
    /// Nothing read beyond `flags`: no channel action, read-only, in a VM
    /// and kept from skills, the narrowest list, as each part unread was
    /// alone.
    fn unread(flags: ThreadFlags) -> HeldFacts {
        HeldFacts { flags, actions: ChannelActions::default(), reads_only: true, in_vm: true, kept_from_skills: true }
    }
}

/// A thread's [`HeldFacts`] from its row as read (`None`: the record does
/// not have it): its flags ([`thread_flags`]) unless given, what its
/// channels do ([`channel_actions`]; never read for a workspace routine's
/// run), whether it only reads (`runner::reads_only_of`), whether it runs
/// in an Isolated VM (`file_write::runs_in_vm`) and whether it is kept from
/// skills ([`kept_from_skills`]). Each by key, up its bounded
/// lineage, or from the small channel and plugin tables; each part unread
/// falls back as its own read alone did, the narrowest list.
fn held_facts_of(store: &pill_record::SqliteStore, row: Option<&pill_proto::Thread>, caller: &AssistantCaller, flags: Option<ThreadFlags>) -> HeldFacts {
    let flags = flags.unwrap_or_else(|| row.map_or(Ok(ThreadFlags::default()), |row| thread_flags_of(store, row)).unwrap_or_default());
    let actions = match row {
        Some(row) if !flags.routine => channel_actions_of(store, row, caller).unwrap_or_default(),
        _ => ChannelActions::default(),
    };
    let reads_only = row.is_none_or(|row| crate::runner::reads_only_of(store, row).unwrap_or(true));
    let in_vm = row.is_none_or(|row| crate::file_write::runs_in_vm(store, row).unwrap_or(true));
    let kept_from_skills = row.is_none_or(|row| kept_from_skills(store, row).unwrap_or(true));
    HeldFacts { flags, actions, reads_only, in_vm, kept_from_skills }
}

/// [`ThreadFlags`] for a thread, from one read of its row. A thread the
/// record does not have is neither.
pub fn thread_flags(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<ThreadFlags, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else {
        return Ok(ThreadFlags::default());
    };
    thread_flags_of(store, &row)
}

/// [`thread_flags`], for its row as read.
fn thread_flags_of(store: &pill_record::SqliteStore, row: &pill_proto::Thread) -> Result<ThreadFlags, pill_record::StoreError> {
    Ok(ThreadFlags {
        routine: store.is_workspace_routine_thread(row)?,
        wiki_review: matches!(&row.origin, pill_proto::ThreadOrigin::Hub { why, .. } if why == pill_proto::WIKI_REVIEW_WHY),
        check_in: matches!(&row.origin, pill_proto::ThreadOrigin::Hub { why, .. } if why == pill_record::CHECK_IN),
    })
}

/// What a thread is listed beyond its tier's core: for a workspace
/// routine's run, [`WORKSPACE_ROUTINE_LISTED`].
pub fn promoted(routine: bool) -> &'static [&'static str] {
    if routine {
        WORKSPACE_ROUTINE_LISTED
    } else {
        &[]
    }
}

/// What a thread is listed under the tiered surface of the tools it is
/// held ([`Tools::listing_for`]): a core, and what is promoted beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// Its own core list, in place of its tier's; none: its tier's
    /// ([`listed`]).
    pub core: Option<&'static [&'static str]>,
    /// Listed beside its core.
    pub promoted: Vec<&'static str>,
    /// The optional fields its listed tools do not show it, by tool
    /// ([`WIKI_REVIEW_OMITTED`], [`cli_omitted`]).
    pub omitted: &'static [(&'static str, &'static [&'static str])],
    /// Neither listed, found nor run through [`TOOL_RUN`]
    /// ([`WIKI_REVIEW_UNREACHED`]).
    pub unreached: &'static [&'static str],
}

impl Listing {
    /// A Hive Review of the wiki's: [`WIKI_REVIEW_CORE`], and in a cloud
    /// sandbox (`in_sandbox`) the reads of the owner's files
    /// ([`SANDBOX_FILES_READ`]), never a preview: it serves nothing. Their
    /// writes it never reaches at all ([`WIKI_REVIEW_UNREACHED`]).
    pub fn wiki_review(in_sandbox: bool) -> Listing {
        Listing { core: Some(WIKI_REVIEW_CORE), promoted: if in_sandbox { SANDBOX_FILES_READ.to_vec() } else { Vec::new() }, omitted: WIKI_REVIEW_OMITTED, unreached: WIKI_REVIEW_UNREACHED }
    }

    /// Whether a tool the thread is held is listed to it.
    pub fn lists(&self, name: &str, caller: &AssistantCaller) -> bool {
        self.promoted.contains(&name) || self.core.map_or_else(|| listed(name, caller), |core| core.contains(&name))
    }

    /// The fields of a listed tool it is not shown.
    pub fn hides(&self, name: &str) -> &'static [&'static str] {
        self.omitted.iter().find(|(tool, _)| *tool == name).map_or(&[], |(_, fields)| fields)
    }
}

/// A list held as a workspace routine's run is: no channel tool.
pub fn held_to_workspace_routine(mut list: Vec<ToolSpec>) -> Vec<ToolSpec> {
    list.retain(|tool| !WORKSPACE_ROUTINE_HELD.contains(&tool.name.as_str()));
    list
}

/// A list held as a Hive Review of the wiki is: nothing of
/// [`WIKI_REVIEW_HELD`].
pub fn held_to_wiki_review(mut list: Vec<ToolSpec>) -> Vec<ToolSpec> {
    list.retain(|tool| !WIKI_REVIEW_HELD.contains(&tool.name.as_str()));
    list
}

/// What the channels a thread may send on do beyond words, by what their
/// plugins declare: react to a message, thread a reply onto one, show
/// choices under one, and edit or take back one it sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelActions {
    pub react: bool,
    pub reply_to: bool,
    pub buttons: bool,
    pub edit: bool,
    pub delete: bool,
    /// Reads the latest location someone shares (1:1 only).
    pub location_read: bool,
    /// Asks someone to share their location (1:1 only).
    pub location_request: bool,
}

/// [`ChannelActions`] for a thread, as the record says now: none for a
/// caller that may not send on a channel (`channel_send`, a contact's only
/// where they are answered by themselves). Only lines on, that it may
/// send on as `channel.send` judges: its own line (unless it is sealed),
/// or one whose reach covers it. A contact's conversation is held to its
/// own line and the kind of conversation it answers there (a group's
/// reply line does what groups do there); any other thread to what the
/// line does in any conversation, since it may name anyone.
pub fn channel_actions(store: &pill_record::SqliteStore, thread: &ThreadId, caller: &AssistantCaller) -> Result<ChannelActions, pill_record::StoreError> {
    if !allowed("channel_send", caller) {
        return Ok(ChannelActions::default());
    }
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(ChannelActions::default()) };
    channel_actions_of(store, &row, caller)
}

/// [`channel_actions`], for a thread's row as read.
fn channel_actions_of(store: &pill_record::SqliteStore, row: &pill_proto::Thread, caller: &AssistantCaller) -> Result<ChannelActions, pill_record::StoreError> {
    let mut actions = ChannelActions::default();
    if !allowed("channel_send", caller) {
        return Ok(actions);
    }
    // A workspace routine's run writes on no channel: it hands what it
    // found to the owner's assistant.
    if store.is_workspace_routine_thread(row)? {
        return Ok(actions);
    }
    let line = pill_proto::line_of(row);
    let contacts = matches!(caller, AssistantCaller::Contact(_));
    if contacts && line.is_none() {
        return Ok(actions);
    }
    let reaching = crate::reach::reaching(store, row)?;
    let plugins = store.all::<pill_proto::Plugin>()?;
    for channel in store.all::<pill_proto::Channel>()? {
        let own = line.as_deref() == Some(channel.name.as_str());
        if channel.line.paused || (contacts && !own) {
            continue;
        }
        if !(own && !reaching.sealed()) && !reaching.covers(&channel.reach) {
            continue;
        }
        let Some(plugin) = channel.plugin.as_ref().and_then(|id| plugins.iter().find(|plugin| plugin.id == *id)) else { continue };
        let does = |feature: &str| match (contacts, row.reply_on.as_ref().filter(|on| on.channel == channel.name)) {
            (true, Some(on)) => plugin.offers.does(on.to.kind == "group_id", feature),
            _ => plugin.offers.does_anywhere(feature),
        };
        actions.react |= does("reaction");
        actions.reply_to |= does("reply_to");
        actions.buttons |= does("buttons");
        actions.edit |= does("edit");
        actions.delete |= does("delete");
        actions.location_read |= does("location_read");
        actions.location_request |= does("location_request");
    }
    Ok(actions)
}

/// A thread's list held to what its channels do: no `channel_react` where
/// none reacts, no `channel_edit` where none edits, no `channel_unsend`
/// where none deletes, no `reply_to` on `channel_send` where none threads,
/// and no `choices` where none shows buttons.
pub fn held_to_channels(mut list: Vec<ToolSpec>, actions: ChannelActions) -> Vec<ToolSpec> {
    list.retain(|tool| match tool.name.as_str() {
        CHANNEL_REACT => actions.react,
        CHANNEL_EDIT => actions.edit,
        CHANNEL_UNSEND => actions.delete,
        CHANNEL_LOCATION => actions.location_read,
        CHANNEL_LOCATION_REQUEST => actions.location_request,
        _ => true,
    });
    let without = |list: &mut Vec<ToolSpec>, tool: &str, property: &str| {
        if let Some(spec) = list.iter_mut().find(|spec| spec.name == tool) {
            if let Some(Value::Object(properties)) = spec.input.get_mut("properties") {
                properties.remove(property);
            }
            if let Some(Value::Array(required)) = spec.input.get_mut("required") {
                required.retain(|name| name != property);
            }
        }
    };
    if !actions.reply_to {
        without(&mut list, CHANNEL_SEND, "reply_to");
    }
    if !actions.buttons {
        without(&mut list, CHANNEL_SEND, "choices");
        without(&mut list, CHANNEL_EDIT, "choices");
    }
    list
}

/// A list held to what a caller may use. Nothing in it is hidden that the
/// record would allow; the record refuses the rest anyway.
pub fn held_to(list: Vec<ToolSpec>, caller: &AssistantCaller) -> Vec<ToolSpec> {
    list.into_iter().filter(|t| allowed(&t.name, caller)).collect()
}

// ------------------------------------------------------------ the tiered surface

/// The tool that finds a tool a thread may call beyond those it is listed
/// ([`TOOL_FIND`]), and the tool that runs a tool a thread may call by
/// name, as calling it would ([`TOOL_RUN`]): read as the node reads them
/// ([`pill_proto::tool_run`]).
pub use pill_proto::tool_run::{normalized_name, FIND_NAMES, RUN_DEPTH, RUN_NAMES, TOOL_FIND, TOOL_RUN};
use pill_proto::tool_run::{run_shape, Shape};
/// The two tools of the tiered surface, made here rather than from the
/// record's commands and reads.
pub const META_TOOLS: &[&str] = &[TOOL_FIND, TOOL_RUN];
/// The node's own tool (`node::tools::WAIT_ON_BACKGROUND`): never the hub's
/// to run, through `tool_run` or otherwise.
pub const WAIT_ON_BACKGROUND: &str = "wait_on_background";
/// What `tool_find`'s own description (its index of the caller's other
/// tools) may come to, in bytes.
pub const FIND_INDEX_BYTES: usize = 1_536;
/// The most tools one `tool_find` answers with.
pub const FIND_MOST: usize = 8;
/// The most tools one `tool_find` answers with when a `family` is named:
/// a large family (`board`, `deliverable`, `sidebar`, `wiki`) is seen in
/// one look, each hit as full as [`FIND_CAP`] leaves room for.
pub const FIND_FAMILY_MOST: usize = 12;

/// Each tool's core tier and whether it is flat only, by its tool name,
/// read once from the record's commands (`CommandSpec::core`) and reads
/// (`ReadSpec::core`).
fn surface_specs() -> &'static HashMap<String, (Option<pill_proto::Core>, bool)> {
    static SPECS: std::sync::OnceLock<HashMap<String, (Option<pill_proto::Core>, bool)>> = std::sync::OnceLock::new();
    SPECS.get_or_init(|| {
        let mut specs: HashMap<String, (Option<pill_proto::Core>, bool)> = registry().iter().map(|spec| (tool_name(spec.name), (spec.core(), spec.flat_only()))).collect();
        specs.extend(pill_proto::reads().iter().map(|spec| (tool_name(spec.name), (spec.core(), spec.flat_only()))));
        specs
    })
}

/// Whether a tool is flat only (`CommandSpec::flat_only`): advertised to
/// every caller allowed it, and never run through [`TOOL_RUN`]; but for a
/// Hive Review of the wiki, listed its own core ([`WIKI_REVIEW_CORE`]), which
/// runs `job_start` through it and no channel tool
/// ([`WIKI_REVIEW_UNSPOKEN`]).
pub fn flat_only(name: &str) -> bool {
    surface_specs().get(name).is_some_and(|(_, flat)| *flat)
}

/// The tier a caller's core list is, under the tiered surface. None for a
/// contact's conversation, which is always listed its few tools whole.
pub fn tier_of(caller: &AssistantCaller) -> Option<pill_proto::Core> {
    match caller {
        AssistantCaller::Worker { .. } => Some(pill_proto::Core::Worker),
        AssistantCaller::Hive => Some(pill_proto::Core::Hive),
        AssistantCaller::Owner | AssistantCaller::Work => Some(pill_proto::Core::Home),
        AssistantCaller::Contact(_) => None,
    }
}

/// Whether a tool is advertised to a caller under the tiered surface: only
/// ever a tool it is [`allowed`], and of those every flat-only one and each
/// in its tier's core list or a lower tier's. A contact's conversation is
/// advertised all it is allowed. Authorization stays [`allowed`] alone.
pub fn listed(name: &str, caller: &AssistantCaller) -> bool {
    if !allowed(name, caller) {
        return false;
    }
    let Some(tier) = tier_of(caller) else { return true };
    match surface_specs().get(name) {
        Some((_, true)) => true,
        Some((Some(core), false)) => *core <= tier,
        _ => false,
    }
}

/// How a caller is listed its tools under the hub's settings: a contact's
/// conversation always whole.
pub fn surface_for(surfaces: &crate::config::ToolSurfaces, caller: &AssistantCaller) -> crate::config::ToolSurface {
    match caller {
        AssistantCaller::Owner | AssistantCaller::Work => surfaces.home,
        AssistantCaller::Worker { .. } => surfaces.worker,
        AssistantCaller::Hive => surfaces.hive,
        AssistantCaller::Contact(_) => crate::config::ToolSurface::Full,
    }
}

/// A tool's family: its name's first part (`board` of `board_task_claim`).
pub fn family_of(name: &str) -> &str {
    name.split('_').next().unwrap_or(name)
}

/// A family's word as one: its singular (`deliverables` and `deliverable`,
/// `sandboxes` and `sandbox`, `policies` and `policy` are one family's).
fn family_word(word: &str) -> String {
    let word = word.trim().to_lowercase().replace(['-', '.', ' '], "_");
    singular(&word).unwrap_or(word)
}

/// A word's singular, if it reads as a plural: `-ies` as `-y`, `-es` after
/// a sibilant (`boxes`, `matches`), else a last `s` (never `ss`).
fn singular(word: &str) -> Option<String> {
    if word.len() > 4 {
        if let Some(stem) = word.strip_suffix("ies") {
            return Some(format!("{stem}y"));
        }
        if ["sses", "shes", "ches", "xes", "zes"].iter().any(|end| word.ends_with(end)) {
            return word.strip_suffix("es").map(str::to_owned);
        }
    }
    (word.len() > 3 && !word.ends_with("ss")).then(|| word.strip_suffix('s').map(str::to_owned)).flatten()
}

/// Whether `name` is of the family a caller named: its first part, singular
/// or plural (`deliverables` names `deliverable_pin` and
/// `deliverables_list`), or the start of its name by whole parts
/// (`sidebar_page`, `board_task`).
fn of_family(name: &str, family: &str) -> bool {
    let wanted = family_word(family);
    if family_word(family_of(name)) == wanted {
        return true;
    }
    let asked = family.trim().to_lowercase().replace(['-', '.', ' '], "_");
    asked.contains('_') && [asked.clone(), wanted].iter().any(|start| name == start || name.starts_with(&format!("{start}_")))
}

/// A caller's list, already held to it and its channels (`held_to`,
/// `held_to_channels`, the hub's configured tools), split into what it is
/// advertised and the rest, which it finds with [`TOOL_FIND`].
pub fn split(held: Vec<ToolSpec>, caller: &AssistantCaller) -> (Vec<ToolSpec>, Vec<ToolSpec>) {
    split_with(held, caller, &[])
}

/// [`split`], with `promoted` listed too wherever it is held (a workspace
/// routine's run, [`WORKSPACE_ROUTINE_LISTED`]).
pub fn split_with(held: Vec<ToolSpec>, caller: &AssistantCaller, promoted: &[&str]) -> (Vec<ToolSpec>, Vec<ToolSpec>) {
    held.into_iter().partition(|tool| listed(&tool.name, caller) || promoted.contains(&tool.name.as_str()))
}

/// [`split`], as `listing` lists it ([`Listing::lists`]), without what it
/// does not reach at all ([`Listing::unreached`]).
pub fn split_as(held: Vec<ToolSpec>, caller: &AssistantCaller, listing: &Listing) -> (Vec<ToolSpec>, Vec<ToolSpec>) {
    held.into_iter().filter(|tool| !listing.unreached.contains(&tool.name.as_str())).partition(|tool| listing.lists(&tool.name, caller))
}

/// What a caller is listed, from its held list (`held_to` then
/// `held_to_channels`): the list as it is under [`ToolSurface::Full`], a
/// contact's conversation, or where nothing would be left to find; else its
/// advertised tools with [`TOOL_FIND`] and [`TOOL_RUN`] first, then the
/// rest by name. A function of the held list and the caller alone: the
/// same caller with the same channels and hub settings is always listed
/// the same, byte for byte.
///
/// [`ToolSurface::Full`]: crate::config::ToolSurface::Full
pub fn listed_for(held: Vec<ToolSpec>, caller: &AssistantCaller, surface: crate::config::ToolSurface) -> Vec<ToolSpec> {
    listed_for_with(held, caller, surface, &[])
}

/// [`listed_for`], with `promoted` listed too under the tiered surface
/// wherever it is held ([`split_with`]): a workspace routine's run is
/// listed [`WORKSPACE_ROUTINE_LISTED`] whatever its tier.
pub fn listed_for_with(held: Vec<ToolSpec>, caller: &AssistantCaller, surface: crate::config::ToolSurface, promoted: &[&str]) -> Vec<ToolSpec> {
    if surface == crate::config::ToolSurface::Full || tier_of(caller).is_none() {
        return held;
    }
    advertised(split_with(held, caller, promoted))
}

/// [`listed_for`], as `listing` lists it ([`split_as`]).
pub fn listed_for_as(held: Vec<ToolSpec>, caller: &AssistantCaller, surface: crate::config::ToolSurface, listing: &Listing) -> Vec<ToolSpec> {
    if surface == crate::config::ToolSurface::Full || tier_of(caller).is_none() {
        return held;
    }
    let mut list = advertised(split_as(held, caller, listing));
    for tool in &mut list {
        without_properties(&mut tool.input, listing.hides(&tool.name));
    }
    list
}

/// A split list as it is advertised: [`TOOL_FIND`] and [`TOOL_RUN`] first,
/// where anything is left to find, then the listed tools by name, each
/// schema whole.
fn advertised((mut listed, unlisted): (Vec<ToolSpec>, Vec<ToolSpec>)) -> Vec<ToolSpec> {
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    for tool in &mut listed {
        tool.input = without_refs(&tool.input);
    }
    if unlisted.is_empty() {
        return listed;
    }
    let mut out = vec![tool_find_spec(&unlisted), tool_run_spec()];
    out.extend(listed);
    out
}

/// A schema with every `$ref` to one of its own definitions put in its
/// place, and no `$defs` left: what a core list, `tool_find` and a call's
/// wrong arguments serve, so a model reads each tool whole. The place's
/// description and its type's are both kept ([`merge_description`]). A place
/// whose own keywords its definition has too ([`collides`]) is never written
/// over: it becomes `allOf` of the definition and the place, so both still
/// hold. A definition met again inside itself (a type that holds itself) is
/// not followed: that place takes any value, as its description says. The
/// result is cleaned as Phase 1 cleans a schema ([`clean`], words as enums),
/// so a nullable place inlined reads as its type or null.
pub fn without_refs(schema: &Value) -> Value {
    let defs = schema.get("$defs").and_then(Value::as_object).cloned().unwrap_or_default();
    if defs.is_empty() && !schema.to_string().contains("\"$ref\"") {
        return schema.clone();
    }
    let mut out = clean_tree(&inlined(schema, &defs, &mut Vec::new()));
    words_as_enums(&mut out);
    out
}

fn inlined(schema: &Value, defs: &serde_json::Map<String, Value>, visiting: &mut Vec<String>) -> Value {
    match schema {
        Value::Object(map) => {
            let rest = |visiting: &mut Vec<String>| -> serde_json::Map<String, Value> {
                map.iter().filter(|(key, _)| *key != "$ref" && *key != "$defs").map(|(key, value)| (key.clone(), inlined(value, defs, visiting))).collect()
            };
            let Some(name) = def_named(map) else { return Value::Object(rest(visiting)) };
            let Some(def) = defs.get(name).filter(|_| !visiting.iter().any(|seen| seen == name)) else { return Value::Object(rest(visiting)) };
            visiting.push(name.to_owned());
            let body = inlined(def, defs, visiting);
            visiting.pop();
            let site = rest(visiting);
            if collides(map, def) {
                // Both hold, as the `$ref` beside them said.
                return json!({ "allOf": [body, Value::Object(site)] });
            }
            let mut out = match body {
                Value::Object(body) => body,
                _ => serde_json::Map::new(),
            };
            for (key, value) in site {
                let merged = match (key.as_str(), value.as_str(), out.get(&key).and_then(Value::as_str)) {
                    ("description", Some(site), Some(def)) => Value::String(merge_description(site, def)),
                    _ => value,
                };
                out.insert(key, merged);
            }
            Value::Object(out)
        }
        Value::Array(list) => Value::Array(list.iter().map(|inner| inlined(inner, defs, visiting)).collect()),
        other => other.clone(),
    }
}

/// The families of `unlisted`, each with its tools' names, by family.
fn families(unlisted: &[ToolSpec]) -> std::collections::BTreeMap<&str, Vec<&str>> {
    let mut families: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
    for tool in unlisted {
        families.entry(family_of(&tool.name)).or_default().push(&tool.name);
    }
    for names in families.values_mut() {
        names.sort_unstable();
    }
    families
}

/// What `tool_find` says it is for, before its index.
const FIND_SAYS: &str = "Find a tool you may call that is not listed here, by what it does (`query`, a few words), optionally in one `family`: up to 8 (12 in a family), best first, schema if room. Run one with `tool_run`. Yours, by family:";

/// `tool_find`'s description: what it is for, and an index of the caller's
/// unlisted tools, one line a family (`board (12): delete, edit, …`), the
/// same for the same tools and never over [`FIND_INDEX_BYTES`]. Each line
/// shows as many of its family's tools (the family's prefix left off) as
/// its share of the room holds. Where every family's head with its count
/// is more than the room (Home's and the owner's many families), each is
/// said by its name alone, so every family is still said, `u`..`z` too.
pub fn find_index(unlisted: &[ToolSpec]) -> String {
    let families = families(unlisted);
    let mut heads: Vec<String> = families.iter().map(|(family, names)| format!("{family} ({})", names.len())).collect();
    let mut room = FIND_INDEX_BYTES.saturating_sub(FIND_SAYS.len());
    let mut lines: Vec<String> = Vec::new();
    // Every family's head first, as many as fit, so none is left unsaid
    // while another lists its tools.
    let mut fixed: usize = heads.iter().map(|head| head.len() + 1).sum();
    if fixed > room {
        heads = families.keys().map(|family| (*family).to_owned()).collect();
        fixed = heads.iter().map(|head| head.len() + 1).sum();
    }
    let mut share = room.saturating_sub(fixed) / heads.len().max(1);
    if fixed > room {
        share = 0;
    }
    for ((family, names), head) in families.iter().zip(&heads) {
        if head.len() + 1 > room {
            break;
        }
        let most = head.len() + share;
        let mut line = head.clone();
        let mut shown = 0;
        for name in names {
            let verb = name.strip_prefix(family).and_then(|rest| rest.strip_prefix('_')).unwrap_or(*name);
            let sep = if shown == 0 { ": " } else { ", " };
            // Room for this one, and for ` …` should more follow.
            let more = if shown + 1 < names.len() { " …".len() } else { 0 };
            if line.len() + sep.len() + verb.len() + more > most {
                break;
            }
            line.push_str(sep);
            line.push_str(verb);
            shown += 1;
        }
        if shown > 0 && shown < names.len() {
            line.push_str(" …");
        }
        room -= line.len() + 1;
        lines.push(line);
    }
    let mut said = String::from(FIND_SAYS);
    for line in lines {
        said.push('\n');
        said.push_str(&line);
    }
    said
}

/// `tool_find`, for a caller whose unlisted tools are `unlisted`.
pub fn tool_find_spec(unlisted: &[ToolSpec]) -> ToolSpec {
    ToolSpec {
        name: TOOL_FIND.into(),
        description: find_index(unlisted),
        input: json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "What the tool does, in a few words." },
                "family": { "type": "string", "description": "Optional exact family name from the index to restrict matches to that family. Omit to search all families." },
            },
            "required": ["query"],
        }),
        label: Some("Looked for a tool".into()),
        reads: true,
    }
}

/// `tool_run`.
pub fn tool_run_spec() -> ToolSpec {
    ToolSpec {
        name: TOOL_RUN.into(),
        description: "Run an unlisted tool by name and arguments — always call `tool_find` first to verify its exact name and input schema (never guess unlisted names). Runs checked and recorded as the tool itself. Call listed tools directly.".into(),
        input: json!({
            "type": "object",
            "properties": {
                "name": { "type": "string", "description": "The tool's name." },
                "args": { "type": "object", "description": "Its arguments, as its input schema says. Default {}." },
            },
            "required": ["name"],
        }),
        label: Some("Ran a tool".into()),
        reads: false,
    }
}

/// The words of a query or a name, lowercase, each at least two
/// characters: a name's parts, a query's words.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() >= 2).map(str::to_lowercase).collect()
}

/// A word and the forms it may take in a name, under a light English
/// morphology: itself, its singular ([`singular`]: `tasks` finds
/// `board_task_claim`, `entries` an `entry`), and the stem under `-ing`,
/// `-ed` and `-er` (`scheduling` and `scheduled` a `schedule`, `pinned` a
/// `pin`, `writer` a `write`). A stem is kept only at four characters or
/// more, and never one ending in `e` before the suffix (`speed`, `thing`),
/// so no short stem starts unrelated parts.
fn forms(word: &str) -> Vec<String> {
    fn keep(forms: &mut Vec<String>, form: String) {
        if !forms.contains(&form) {
            forms.push(form);
        }
    }
    let mut forms = vec![word.to_owned()];
    if word.len() > 3 {
        if let Some(one) = word.strip_suffix('s') {
            keep(&mut forms, one.to_owned());
        }
        if let Some(one) = singular(word) {
            keep(&mut forms, one);
        }
    }
    for (suffix, least) in [("ing", 6), ("ed", 5), ("er", 6)] {
        let Some(stem) = word.strip_suffix(suffix).filter(|_| word.len() >= least) else { continue };
        if stem.len() < 4 || stem.ends_with('e') {
            continue;
        }
        keep(&mut forms, stem.to_owned());
        keep(&mut forms, format!("{stem}e"));
        // A doubled last letter is one (`pinned`, `planner`).
        let bytes = stem.as_bytes();
        if bytes.len() >= 4 && bytes[bytes.len() - 1] == bytes[bytes.len() - 2] && bytes[bytes.len() - 1].is_ascii_alphabetic() && !matches!(bytes[bytes.len() - 1], b'l' | b's') {
            keep(&mut forms, stem[..stem.len() - 1].to_owned());
        }
    }
    forms
}

/// Pill's own words for what a query may say in other words: each word (or
/// two joined by `_`), and the whole parts of tool names it means. General
/// product vocabulary, never a scenario's phrasing.
const LEXICON: &[(&str, &[&str])] = &[
    ("goal", &["outcome"]),
    ("objective", &["outcome"]),
    ("target", &["outcome"]),
    ("milestone", &["outcome"]),
    ("priority", &["rank"]),
    ("prioritize", &["rank"]),
    ("first", &["rank"]),
    ("top", &["rank"]),
    ("order", &["rank", "reorder"]),
    ("sort", &["rank", "reorder"]),
    ("reorder", &["rank"]),
    ("pause", &["park", "hold", "pause"]),
    ("suspend", &["park", "hold", "pause"]),
    ("defer", &["park", "hold", "pause"]),
    ("freeze", &["hold", "resource"]),
    ("lock", &["hold", "resource"]),
    ("block", &["hold", "resource"]),
    ("unfreeze", &["release", "resume", "give_back"]),
    ("lift", &["release", "resume", "give_back"]),
    ("unlock", &["release", "resume", "give_back"]),
    ("release", &["release", "resume", "give_back"]),
    ("task", &["item", "task"]),
    ("ticket", &["item", "task"]),
    ("todo", &["item", "task"]),
    ("work", &["item", "task"]),
    ("finished", &["closed", "complete", "close"]),
    ("completed", &["closed", "complete", "close"]),
    ("done", &["closed", "complete", "close"]),
    ("finish", &["complete", "close"]),
    ("recipe", &["playbook"]),
    ("workflow", &["playbook"]),
    ("template", &["playbook"]),
    ("runbook", &["playbook"]),
    ("doc", &["wiki"]),
    ("docs", &["wiki"]),
    ("documentation", &["wiki"]),
    ("guide", &["wiki"]),
    ("knowledge", &["wiki"]),
    ("view", &["sidebar_page"]),
    ("dashboard", &["sidebar_page"]),
    ("widget", &["sidebar_page"]),
    ("panel", &["sidebar_page"]),
    ("sidebar", &["sidebar_page"]),
    ("machine", &["node", "agent_node", "place"]),
    ("computer", &["node", "agent_node", "place"]),
    ("host", &["node", "agent_node", "place"]),
    ("server", &["node", "agent_node", "place"]),
    ("box", &["node", "agent_node", "place"]),
    ("recurring", &["routine", "schedule", "wake"]),
    ("cron", &["routine", "schedule", "wake"]),
    ("daily", &["routine", "schedule", "wake"]),
    ("weekly", &["routine", "schedule", "wake"]),
    ("automate", &["routine", "schedule", "wake"]),
    ("schedule", &["routine", "schedule", "wake"]),
    ("alert", &["notice", "notify", "ask"]),
    ("announcement", &["notice", "notify", "ask"]),
    ("deliver", &["notice", "notify", "ask"]),
    ("notify", &["notice", "notify", "ask"]),
    ("inbox", &["notice", "notify", "ask"]),
    ("question", &["ask"]),
    ("approve", &["ask"]),
    ("approval", &["ask"]),
    ("confirm", &["ask"]),
    ("signoff", &["ask"]),
    ("sign_off", &["ask"]),
    ("escalate", &["ask"]),
    ("memory", &["recall", "history", "source"]),
    ("remember", &["recall", "history", "source"]),
    ("past", &["recall", "history", "source"]),
    ("earlier", &["recall", "history", "source"]),
    ("previous", &["recall", "history", "source"]),
    ("artifact", &["deliverable", "^page", "note", "attachment"]),
    ("report", &["deliverable", "^page", "note", "attachment"]),
    ("draft", &["deliverable", "^page", "note", "attachment"]),
    ("revision", &["deliverable", "^page", "note", "attachment"]),
    ("comment", &["deliverable", "^page", "note", "attachment"]),
    ("feedback", &["deliverable", "^page", "note", "attachment"]),
    ("photo", &["picture", "render_image", "attachment", "asset"]),
    ("image", &["picture", "render_image", "attachment", "asset"]),
    ("avatar", &["picture", "render_image", "attachment", "asset"]),
    ("icon", &["picture", "render_image", "attachment", "asset"]),
    ("screenshot", &["picture", "render_image", "attachment", "asset"]),
    ("chart", &["picture", "render_image", "attachment", "asset"]),
    ("diagram", &["picture", "render_image", "attachment", "asset"]),
    ("repo", &["branch", "pr", "git", "thread_changes"]),
    ("repository", &["branch", "pr", "git", "thread_changes"]),
    ("pr", &["branch", "pr", "git", "thread_changes"]),
    ("code", &["branch", "pr", "git", "thread_changes"]),
    ("github", &["branch", "pr", "git"]),
    ("gitlab", &["branch", "pr", "git"]),
    ("shallow", &["git_fetch", "branch_fetch"]),
    ("unshallow", &["git_fetch"]),
    ("service", &["integration", "connection", "plugin", "secret", "account", "provider"]),
    ("app", &["integration", "connection", "plugin", "secret", "account", "provider"]),
    ("oauth", &["integration", "connection", "plugin", "secret", "account", "provider"]),
    ("credential", &["integration", "connection", "plugin", "secret", "account", "provider"]),
    ("key", &["integration", "connection", "plugin", "secret", "account", "provider"]),
    ("token", &["integration", "connection", "plugin", "secret", "account", "provider"]),
    ("second_opinion", &["consult"]),
    ("retire", &["archive", "delete", "remove", "drop"]),
    ("purge", &["archive", "delete", "remove", "drop"]),
    ("delete", &["remove", "delete", "drop", "archive"]),
    ("trash", &["remove", "delete", "archive"]),
    ("undelete", &["unarchive", "restore"]),
    ("restore", &["unarchive", "restore", "revert"]),
    ("custom", &["api_provider", "provider", "style"]),
    ("api", &["api_provider", "provider"]),
    ("tone", &["style", "voice", "channel"]),
    ("style", &["style", "voice"]),
    ("batch", &["batch", "many", "plan"]),
    ("bulk", &["batch", "many", "plan"]),
    ("plan", &["plan", "playbook"]),
    ("delegate", &["assign", "hold", "create"]),
    ("reassign", &["assign", "hold", "hand_over"]),
    ("cancel", &["cancel", "drop", "withdraw"]),
    ("abort", &["cancel", "stop", "interrupt"]),
    ("stats", &["stats", "metrics", "capacity"]),
    ("metrics", &["stats", "usage"]),
    ("lease", &["leases", "renew", "release"]),
    ("permission", &["grant", "grants", "access", "reach"]),
    ("permissions", &["grant", "grants", "access", "reach"]),
    ("compact", &["compact", "rotate"]),
    ("helper", &["helpers", "thread"]),
    ("helpers", &["helpers", "thread"]),
    ("page", &["^page", "note"]),
    ("document", &["^page", "deliverable", "wiki"]),
    ("resolve", &["resolve", "address", "entities"]),
    ("preflight", &["preflight", "lifecycle", "check", "verify"]),
    ("impact", &["lifecycle", "preflight"]),
    ("endpoint", &["api_provider", "provider", "account"]),
    ("messaging", &["channel", "contact"]),
    ("picture", &["picture", "render_image", "attachment", "asset"]),
    ("decisions", &["decision", "provider"]),
    ("capacity", &["capacity", "node_capacity", "vm"]),
    ("version", &["fleet", "release", "versions"]),
    ("quiet", &["notification", "notifications"]),
    ("notification", &["notification", "notifications", "notify"]),
    ("watch", &["watch", "subscription", "review"]),
    ("background", &["wait", "op_wait", "job"]),
    ("shell", &["wait", "op_wait", "job"]),
    ("bundle", &["settings_propose", "batch", "propose"]),
    ("settings", &["settings_propose", "settings"]),
    ("propose", &["propose", "settings_propose"]),
    ("reminder", &["wake", "routine", "schedule"]),
    ("timer", &["wake", "routine", "schedule"]),
    ("render", &["render_image", "picture"]),
    ("draw", &["render_image", "picture"]),
    ("plot", &["render_image", "picture"]),
    ("image", &["render_image", "picture"]),
    ("picture", &["picture", "render_image", "icon"]),
    ("svg", &["render_image"]),
    ("png", &["picture", "render_image"]),
    ("upload", &["picture", "attachment", "wiki_asset"]),
    ("html", &["render_image", "sidebar_page"]),
    ("resolve", &["entities_resolve", "resolve"]),
    ("entity", &["entities_resolve"]),
    ("entities", &["entities_resolve"]),
    ("lookup", &["entities_resolve", "record_rows"]),
    ("decide", &["decision_record", "decision_retract"]),
    ("decision", &["decision_record", "decision_retract"]),
    ("retract", &["decision_retract"]),
    // The composer's `/` list (C12), by what it is reached for as.
    ("slash", &["snippet"]),
    ("prompt", &["snippet"]),
    ("template", &["snippet"]),
    ("reverse", &["decision_retract"]),
    ("versions", &["fleet_status", "harness_versions", "page_add_version"]),
    ("fleet", &["fleet_status"]),
    ("managed", &["agent_node_list", "agent_node"]),
    ("self_managed", &["agent_node"]),
    ("vps", &["agent_node"]),
    ("suggest", &["propose"]),
    ("save", &["commit", "save", "write"]),
    ("publish", &["publish", "upsert"]),
    ("undo", &["restore", "revert", "undo"]),
    ("rollback", &["restore", "revert"]),
    ("checkpoint", &["restore"]),
    ("unpark", &["resume"]),
    ("continue", &["handoff", "resume"]),
    ("migrate", &["handoff", "move"]),
    ("fresh", &["rotate"]),
    ("holder", &["leases"]),
    ("holds", &["leases"]),
    ("unpair", &["revoke"]),
    ("disconnect", &["revoke", "unlink", "remove"]),
    ("operation", &["op"]),
    ("activity", &["stats"]),
    ("throughput", &["stats"]),
];

/// The name parts a query's word at `at` means in other words
/// ([`LEXICON`]): by any of its forms, or with the next word as one
/// (`second opinion`).
fn meant(words: &[String], at: usize) -> Vec<&'static str> {
    let mut asked: Vec<String> = forms(&words[at]);
    if let Some(next) = words.get(at + 1) {
        asked.push(format!("{}_{next}", words[at]));
    }
    LEXICON.iter().filter(|(word, _)| asked.iter().any(|form| form == word)).flat_map(|(_, parts)| parts.iter().copied()).collect()
}

/// Whether a name holds `wanted` (one part, or several joined by `_`) as
/// whole parts in a row, a part read in any of its forms (`deliverables`
/// holds `deliverable`): never inside a part (`view` is in no `review`).
/// A `^` before it holds it to the name's start (`^page`: `page_create`,
/// never `sidebar_page_list`).
fn holds_parts(parts: &[String], wanted: &str) -> bool {
    let (head, wanted) = match wanted.strip_prefix('^') {
        Some(wanted) => (true, wanted),
        None => (false, wanted),
    };
    let wanted: Vec<&str> = wanted.split('_').collect();
    let holds = |run: &[String]| run.iter().zip(&wanted).all(|(part, want)| part == want || forms(part).iter().any(|form| form == want));
    if head {
        return parts.len() >= wanted.len() && holds(&parts[..wanted.len()]);
    }
    parts.windows(wanted.len()).any(holds)
}

/// A query as [`score`] reads it, made once for every tool it is scored
/// against: its whole as a name, and each word's forms with the name parts
/// it alone means in other words ([`meant`]). A part meant is never one
/// another word says outright (`deliverable revisions` is no second
/// `deliverable`), and is counted for the first word that means it alone
/// (`goal objective` is one `outcome`).
struct Query {
    whole: String,
    words: Vec<(Vec<String>, Vec<&'static str>)>,
    /// It asks to read open rows of the record ([`reads_rows`]).
    reads_rows: bool,
    /// It asks to read which threads there are ([`reads_threads`]).
    reads_threads: bool,
}

/// The tool that reads the record's rows, whatever their collection.
const RECORD_ROWS: &str = "record_rows";

/// The tool `tool_find` leads with for a read of threads.
const THREADS_INDEX: &str = "threads_index";

/// The record's collections as a query names them (any of each word's
/// forms: `items`, `tasks`, `goals`), all read by [`RECORD_ROWS`]. Not
/// `thread`: [`RECORD_ROWS`] has a `threads` collection too, but
/// `tool_find` leads with [`THREADS_INDEX`] ([`reads_threads`]).
const ROW_NOUNS: &[&str] = &["item", "task", "ask", "outcome", "goal", "notice", "wake", "job", "project", "role", "rule", "routine", "channel", "connection", "place", "model", "playbook"];

/// The words a query reads rows with, an item's body among them, and a
/// check of how rows stand (`check jobs`, `job status`, `find item`,
/// `item description`).
const ROW_READS: &[&str] = &["read", "get", "list", "open", "show", "body", "spec", "full", "fetch", "inspect", "detail", "details", "check", "status", "find", "description"];

/// The reads that are verbs of other tools as well (`open an item` may
/// mean filing one, `list` anything): a read of rows only with a
/// collection's plural (`open items`, `list wakes`) or a family of rows.
const ROW_READS_PLURAL: &[&str] = &["open", "list"];

/// The words of closed rows, which `items_closed` reads, never
/// [`RECORD_ROWS`].
const ROW_CLOSED: &[&str] = &["closed", "close", "finished", "completed", "done"];

/// The words of a write, or of a job's log or a thread's transcript, which
/// other tools do (`thread_create`, `item_file`, `job_start`, `job_output`,
/// `recall_read`), never [`RECORD_ROWS`]: `open a new thread`, `write the
/// item spec`, `change item status`, `read job log`. Only as said here or
/// with an `s` (`logs`): `updated` or `raised` says which rows to read
/// (`list updated items`).
const ROW_NOT_READS: &[&str] = &["new", "create", "add", "file", "raise", "start", "write", "edit", "update", "change", "set", "post", "send", "log", "output", "transcript"];

/// What [`RECORD_ROWS`] scores over its words when a query reads rows:
/// above any tool that only shares a collection's noun with it (an
/// `item_*`, `ask_*`, `wake_*` or `job_*` tool, `items_closed`: 10 to 14),
/// and at least the two words [`listed_matches`] holds a listed tool to.
/// Never for a write, a job's log or a transcript ([`ROW_NOT_READS`]:
/// `job_output` and `recall_read` read those), nor closed rows. What
/// [`THREADS_INDEX`] scores over its words when a query reads threads, too.
const ROWS_READ_SCORE: usize = 20;

/// Whether `asked` (a query's words) reads open rows of the record: it
/// names a collection ([`ROW_NOUNS`], or `in_rows`: `tool_find`'s family is
/// one, [`family_of_rows`]) and a read ([`ROW_READS`]; `open` or `list`
/// alone only of a plural or a family, [`ROW_READS_PLURAL`]), and never
/// closed rows ([`ROW_CLOSED`]: `items_closed`'s) nor a write, a job's log
/// or a transcript ([`ROW_NOT_READS`]: `close item`, `file item`, `open a
/// new thread`, `read job log`). A write (`withdraw ask`, `schedule wake`)
/// names no read.
fn reads_rows(asked: &[String], in_rows: bool) -> bool {
    if !reads_open(asked) {
        return false;
    }
    let reads_alone = asked.iter().any(|word| forms(word).iter().any(|form| ROW_READS.contains(&form.as_str()) && !ROW_READS_PLURAL.contains(&form.as_str())));
    (in_rows || says(asked, ROW_NOUNS)) && (reads_alone || (says(asked, ROW_READS_PLURAL) && (in_rows || says_rows(asked))))
}

/// Whether `asked` reads which threads there are: it says `threads` and a
/// read ([`ROW_READS`]) other than `find` (`thread_find`'s), under the
/// words [`reads_rows`] is held to ([`reads_open`]). Never where another
/// collection is said in the plural (`list asks of my threads`): those
/// rows are read, by [`RECORD_ROWS`].
fn reads_threads(asked: &[String]) -> bool {
    let reads = asked.iter().any(|word| forms(word).iter().any(|form| form != "find" && ROW_READS.contains(&form.as_str())));
    reads && asked.iter().any(|word| word == "threads") && reads_open(asked) && !says_rows(asked)
}

/// Whether any of `asked`, in any of its forms, is `among` these words.
fn says(asked: &[String], among: &[&str]) -> bool {
    asked.iter().any(|word| forms(word).iter().any(|form| among.contains(&form.as_str())))
}

/// Whether `asked` says a collection's plural ([`ROW_NOUNS`]): otherwise
/// than as its noun (`items`).
fn says_rows(asked: &[String]) -> bool {
    asked.iter().any(|word| !ROW_NOUNS.contains(&word.as_str()) && forms(word).iter().any(|form| ROW_NOUNS.contains(&form.as_str())))
}

/// Whether `asked` says no word of closed rows ([`ROW_CLOSED`], in any of
/// its forms) and none of a write, a log or a transcript
/// ([`ROW_NOT_READS`], as said there or with an `s`).
fn reads_open(asked: &[String]) -> bool {
    let not_read = |word: &String| ROW_NOT_READS.contains(&word.as_str()) || singular(word).is_some_and(|one| ROW_NOT_READS.contains(&one.as_str()));
    !says(asked, ROW_CLOSED) && !asked.iter().any(not_read)
}

/// Whether a family a caller named is a collection of the record
/// ([`ROW_NOUNS`], singular or plural: `item`, `asks`, `wakes`, `jobs`).
fn family_of_rows(family: &str) -> bool {
    let family = family.trim().to_lowercase();
    forms(&family).iter().any(|form| ROW_NOUNS.contains(&form.as_str()))
}

impl Query {
    fn new(query: &str) -> Query {
        Query::in_family(query, None)
    }

    /// [`Query::new`], asked in `tool_find`'s `family`: a family of rows
    /// ([`family_of_rows`]) says the collection a read alone reads (`read
    /// body` in `item`).
    fn in_family(query: &str, family: Option<&str>) -> Query {
        let asked = words(query);
        let said: Vec<String> = asked.iter().flat_map(|word| forms(word)).collect();
        let mut taken: Vec<&'static str> = Vec::new();
        let words = asked
            .iter()
            .enumerate()
            .map(|(at, word)| {
                let mut means: Vec<&'static str> = Vec::new();
                for other in meant(&asked, at) {
                    let says_it = other.trim_start_matches('^').split('_').all(|one| said.iter().any(|form| form == one));
                    if !says_it && !taken.contains(&other) {
                        taken.push(other);
                        means.push(other);
                    }
                }
                (forms(word), means)
            })
            .collect();
        let in_rows = family.is_some_and(family_of_rows);
        Query { whole: query.trim().to_lowercase().replace([' ', '-', '.'], "_"), words, reads_rows: reads_rows(&asked, in_rows), reads_threads: reads_threads(&asked) }
    }
}

/// How well `tool` answers `query`: its whole name said scores most, then
/// each word that is a part of its name (either in any of its forms:
/// `deliverable` is a part of `deliverables_list`), then each that means a
/// part of it in other words ([`LEXICON`]: `goal` an `outcome`, `view` a
/// `sidebar_page`), then each that starts one (`sched` of `board_schedule`,
/// `deliver` of `deliverables_list` where no part is meant), then each its
/// description says. 0: not at all. Never a word inside a part: `view` is
/// no part of `wiki_review_start` nor of `sandbox_preview`, so a query for
/// a View is never led by them (Sidebar Pages S6). A query reading open
/// rows of the record (`read item body`, `list open asks`, `list wakes`)
/// scores [`RECORD_ROWS`] [`ROWS_READ_SCORE`] more: no tool names a read
/// of an item, ask, wake or job, so the one reading them leads; never a
/// write, a job's log or a transcript ([`ROW_NOT_READS`]). One reading
/// threads (`show threads`) scores [`THREADS_INDEX`] so. Outside the
/// tests every caller reads its query once ([`Query::in_family`]) and
/// scores with [`score_in`].
#[cfg(test)]
fn score(tool: &ToolSpec, query: &str) -> usize {
    score_in(tool, &Query::new(query))
}

/// [`score`], of a query read once ([`Query`]).
fn score_in(tool: &ToolSpec, query: &Query) -> usize {
    let name = tool.name.to_lowercase();
    let mut score = if !query.whole.is_empty() && name == query.whole { 100 } else { 0 };
    let parts = words(&name);
    let description = tool.description.to_lowercase();
    let part_forms: Vec<Vec<String>> = parts.iter().map(|part| forms(part)).collect();
    for (forms, means) in &query.words {
        if forms.iter().any(|form| part_forms.iter().any(|whole| whole.contains(form))) {
            score += 10;
        } else if means.iter().any(|other| holds_parts(&parts, other)) {
            score += 8;
        } else if forms.iter().any(|form| parts.iter().any(|part| part.starts_with(form.as_str()))) {
            score += 6;
        }
        if forms.iter().any(|form| description.contains(form.as_str())) {
            score += 2;
        }
    }
    if (query.reads_rows && tool.name == RECORD_ROWS) || (query.reads_threads && tool.name == THREADS_INDEX) {
        score += ROWS_READ_SCORE;
    }
    score
}

/// What one `tool_find` answer may come to as sent (its JSON text), in
/// bytes: the node writes an answer over 4 KB to disk instead of handing it
/// to the model, so every answer stays under that, however many tools match
/// and however large their schemas.
pub const FIND_CAP: usize = 3_800;
/// What any tool's [`Level::Bare`] form may come to, in bytes: under
/// [`FIND_CAP`] with room for the answer round it, so a tool looked up by
/// its exact name is never given less than its bare schema.
pub const FIND_BARE_MOST: usize = 3_700;

/// How much of a tool one `tool_find` hit shows, fullest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// L0: its description and whole input schema ([`without_refs`]).
    Full,
    /// L1: its description and its schema without the descriptions of its
    /// places ([`bare_schema`]): types, enums and what is required kept.
    Bare,
    /// L2: a call line (`name(arg:type, opt?:type)`) and its first sentence,
    /// at most [`SENTENCE_MOST`] characters.
    Call,
    /// L3: its name and a blurb, at most [`BLURB_MOST`] characters.
    Blurb,
}

impl Level {
    /// The next leaner level, none past [`Level::Blurb`].
    fn leaner(self) -> Option<Level> {
        match self {
            Level::Full => Some(Level::Bare),
            Level::Bare => Some(Level::Call),
            Level::Call => Some(Level::Blurb),
            Level::Blurb => None,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The longest first sentence a [`Level::Call`] hit says, in characters.
pub const SENTENCE_MOST: usize = 160;
/// The longest blurb a [`Level::Blurb`] hit says, in characters.
pub const BLURB_MOST: usize = 80;

/// A description's first sentence: up to its first `. `, or all of it.
fn first_sentence(text: &str) -> &str {
    let text = text.trim();
    match text.find(". ") {
        Some(at) => &text[..=at],
        None => text,
    }
}

/// `text` held to `most` characters, cut at a character with `…` when it
/// was longer, on one line; nothing at all for none.
fn clipped(text: &str, most: usize) -> String {
    let text = text.replace('\n', " ");
    if text.chars().count() <= most {
        return text;
    }
    if most == 0 {
        return String::new();
    }
    let mut out: String = text.chars().take(most.saturating_sub(1)).collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out
}

/// A tool's blurb ([`Level::Blurb`]): its first sentence, at most
/// [`BLURB_MOST`] characters.
pub fn blurb(tool: &ToolSpec) -> String {
    clipped(first_sentence(&tool.description), BLURB_MOST)
}

/// A schema with no description, title, example or comment left in any of
/// its places, everything that says what a value may be kept: its types,
/// enums, consts, patterns, formats, defaults and what is required. A place
/// named `description` is a place, and stays.
pub fn bare_schema(schema: &Value) -> Value {
    bared(schema, 0)
}

/// What [`bare_schema`] leaves out; at `lean` 1 the checks on a value
/// beyond its type too (patterns, formats, defaults, bounds); at 2 also a
/// `true`/`false` `additionalProperties` and `null` among a place's types
/// (what is optional still says so, by `required`): what a tool too large
/// bare is still shown as, its types, enums and what is required kept.
fn bared(schema: &Value, lean: u8) -> Value {
    let bare_schema = |schema: &Value| bared(schema, lean);
    let Value::Object(map) = schema else { return schema.clone() };
    let mut out = serde_json::Map::new();
    for (key, value) in map {
        let kept = match key.as_str() {
            "description" | "title" | "examples" | "$comment" => continue,
            "pattern" | "format" | "default" | "minimum" | "maximum" | "exclusiveMinimum" | "exclusiveMaximum" | "minLength" | "maxLength" | "minItems" | "maxItems" | "multipleOf" | "uniqueItems" if lean >= 1 => continue,
            "additionalProperties" if lean >= 2 && value.is_boolean() => continue,
            "type" if lean >= 2 => match value {
                Value::Array(kinds) => {
                    let kept: Vec<Value> = kinds.iter().filter(|kind| kind.as_str() != Some("null")).cloned().collect();
                    match kept.len() {
                        0 => value.clone(),
                        1 => kept[0].clone(),
                        _ => Value::Array(kept),
                    }
                }
                other => other.clone(),
            },
            // A map of places, by name: each place's schema bared, never
            // its name.
            "properties" | "patternProperties" | "$defs" | "definitions" | "dependentSchemas" => match value {
                Value::Object(places) => Value::Object(places.iter().map(|(name, place)| (name.clone(), bared(place, lean))).collect()),
                other => other.clone(),
            },
            "items" | "additionalProperties" | "not" | "if" | "then" | "else" | "contains" | "propertyNames" | "unevaluatedProperties" | "unevaluatedItems" => bare_schema(value),
            "anyOf" | "oneOf" | "allOf" | "prefixItems" => match value {
                Value::Array(list) => Value::Array(list.iter().map(|one| bared(one, lean)).collect()),
                other => other.clone(),
            },
            _ => value.clone(),
        };
        out.insert(key.clone(), kept);
    }
    Value::Object(out)
}

/// How a place's type reads in a call line: a short enum's words, else its
/// type (`string`, `string[]`, `integer|string`), `null` left out (an
/// optional place says so with `?`), `any` when it says none.
fn type_word(schema: &Value, depth: usize) -> String {
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        let words: Vec<String> = values.iter().filter(|v| !v.is_null()).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned)).collect();
        let joined = words.join("|");
        if !joined.is_empty() && joined.len() <= 48 {
            return joined;
        }
    }
    if let Some(value) = schema.get("const") {
        return value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    }
    let one = |kind: &str| -> String {
        if kind == "array" && depth < 2 {
            match schema.get("items") {
                Some(items) => format!("{}[]", type_word(items, depth + 1)),
                None => "array".into(),
            }
        } else {
            kind.to_owned()
        }
    };
    let mut kinds: Vec<String> = match schema.get("type") {
        Some(Value::String(kind)) => vec![one(kind)],
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).filter(|kind| *kind != "null").map(one).collect(),
        _ => ["anyOf", "oneOf", "allOf"]
            .iter()
            .filter_map(|key| schema.get(*key).and_then(Value::as_array))
            .flatten()
            .filter(|variant| variant.get("type").and_then(Value::as_str) != Some("null"))
            .map(|variant| if depth < 2 { type_word(variant, depth + 1) } else { "any".into() })
            .collect(),
    };
    kinds.dedup();
    if kinds.is_empty() {
        return "any".into();
    }
    kinds.join("|")
}

/// A tool's call line ([`Level::Call`]): `name(arg:type, opt?:type)`, what
/// is required first, each part in its schema's order of names.
pub fn call_line(tool: &ToolSpec) -> String {
    let schema = without_refs(&tool.input);
    let required: HashSet<&str> = schema.get("required").and_then(Value::as_array).map(|names| names.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut parts: Vec<(bool, String)> = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|places| places.iter().map(|(name, place)| {
            let needed = required.contains(name.as_str());
            (!needed, format!("{name}{}:{}", if needed { "" } else { "?" }, type_word(place, 0)))
        }).collect())
        .unwrap_or_default();
    parts.sort_by_key(|(optional, _)| *optional);
    format!("{}({})", tool.name, parts.into_iter().map(|(_, part)| part).collect::<Vec<_>>().join(", "))
}

/// A tool's [`Level::Bare`] description and schema: its whole description
/// and its schema inlined ([`without_refs`]) then bared ([`bare_schema`]),
/// unless that hit is over [`FIND_BARE_MOST`] bytes; then, the first of
/// these that is not: its definitions kept once (`$defs`, a type used in
/// many places said once), its first sentence for its description, the
/// checks on values beyond their types left out too ([`bared`] lean 1),
/// then its blurb and the leanest schema ([`bared`] lean 2), then that
/// schema cut ever shallower ([`cut_below`]). None fitting: the least of
/// them.
fn bare_form(tool: &ToolSpec) -> (String, Value) {
    let (_, description, schema) = bare_fallback(tool);
    (description, schema)
}

/// [`bare_form`], with which of its forms it is: `bare` (its first),
/// `defs`, `sentence`, `sentence+defs`, `lean 1`, `lean 1+defs`, `lean 2`,
/// `lean 2+defs`, `depth N` or `depth N+defs` (cut below `N`).
fn bare_fallback(tool: &ToolSpec) -> (String, String, Value) {
    let inlined = without_refs(&tool.input);
    let whole = tool.description.clone();
    let size = |description: &str, schema: &Value| json!({ "name": tool.name, "description": description, "input_schema": schema, "more": format!("{TOOL_FIND} {}", tool.name) }).to_string().len();
    let first = (String::from("bare"), whole.clone(), bared(&inlined, 0));
    let first_size = size(&first.1, &first.2);
    if first_size <= FIND_BARE_MOST {
        return first;
    }
    let sentence = clipped(first_sentence(&tool.description), SENTENCE_MOST);
    let short = blurb(tool);
    let (inlined_leanest, own_leanest) = (bared(&inlined, 2), bared(&tool.input, 2));
    let candidates = [
        ("defs".to_owned(), whole, bared(&tool.input, 0)),
        ("sentence".to_owned(), sentence.clone(), bared(&inlined, 0)),
        ("sentence+defs".to_owned(), sentence.clone(), bared(&tool.input, 0)),
        ("lean 1".to_owned(), sentence.clone(), bared(&inlined, 1)),
        ("lean 1+defs".to_owned(), sentence, bared(&tool.input, 1)),
        ("lean 2".to_owned(), short.clone(), inlined_leanest.clone()),
        ("lean 2+defs".to_owned(), short.clone(), own_leanest.clone()),
    ];
    // Last: places deeper than `depth` said by their type alone, deepest
    // kept first; the tool's own arguments, their types, enums and what is
    // required always kept.
    let cut = (1..=4).rev().flat_map(|depth| {
        [
            (format!("depth {depth}"), short.clone(), cut_below(&inlined_leanest, depth)),
            (format!("depth {depth}+defs"), short.clone(), cut_below(&own_leanest, depth)),
        ]
    });
    let mut least_size = first_size;
    let mut least = first;
    for candidate in candidates.into_iter().chain(cut) {
        let fits = size(&candidate.1, &candidate.2);
        if fits <= FIND_BARE_MOST {
            return candidate;
        }
        if fits < least_size {
            least_size = fits;
            least = candidate;
        }
    }
    least
}

/// A schema with each place more than `depth` places down said by its
/// type alone (and its enum, which is its type's words): `{"type":
/// "object"}` for an object whose own places are cut. `$defs` are cut the
/// same, one level below the schema.
fn cut_below(schema: &Value, depth: usize) -> Value {
    let Value::Object(map) = schema else { return schema.clone() };
    if depth == 0 {
        let mut out = serde_json::Map::new();
        for key in ["type", "enum", "const", "$ref"] {
            if let Some(value) = map.get(key) {
                out.insert(key.into(), value.clone());
            }
        }
        if !out.contains_key("type") && !out.contains_key("$ref") {
            let kind = if map.contains_key("properties") { Some("object") } else if map.contains_key("items") { Some("array") } else { None };
            if let Some(kind) = kind {
                out.insert("type".into(), json!(kind));
            }
        }
        return Value::Object(out);
    }
    let mut out = serde_json::Map::new();
    for (key, value) in map {
        let kept = match key.as_str() {
            "properties" | "patternProperties" | "$defs" | "definitions" | "dependentSchemas" => match value {
                Value::Object(places) => Value::Object(places.iter().map(|(name, place)| (name.clone(), cut_below(place, depth - 1))).collect()),
                other => other.clone(),
            },
            "items" | "additionalProperties" | "not" | "if" | "then" | "else" | "contains" | "propertyNames" | "unevaluatedProperties" | "unevaluatedItems" => cut_below(value, depth - 1),
            // A variant is the same place, not one further down.
            "anyOf" | "oneOf" | "allOf" | "prefixItems" => match value {
                Value::Array(list) => Value::Array(list.iter().map(|one| cut_below(one, depth)).collect()),
                other => other.clone(),
            },
            _ => value.clone(),
        };
        out.insert(key.clone(), kept);
    }
    Value::Object(out)
}

/// The most a call's line told after its wrong arguments
/// ([`expected_line`]) comes to, in bytes.
pub const EXPECTED_MOST: usize = 400;

/// A tool's call line as a call whose arguments were wrong is told it:
/// `Expected: name(arg:type, opt?:type)`, at most [`EXPECTED_MOST`] bytes,
/// cut on a character's edge with `…` where it is longer.
pub fn expected_line(tool: &ToolSpec) -> String {
    const SAYS: &str = "Expected: ";
    let line = call_line(tool).replace('\n', " ");
    let most = EXPECTED_MOST - SAYS.len();
    if line.len() <= most {
        return format!("{SAYS}{line}");
    }
    let mut end = most - '…'.len_utf8();
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    format!("{SAYS}{}…", line[..end].trim_end())
}

/// How a call's error bears on its arguments, as the hub reads it where
/// the call was done (`Tools::dispatch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgsWrong {
    /// Not about its arguments.
    None,
    /// Their shape: a field missing, unknown or of the wrong type, so they
    /// could not be read as the tool takes them.
    Shape,
    /// Read whole, and refused for what they asked (an id a thread may not
    /// choose, a policy, an ask's part).
    Refused,
}

impl ArgsWrong {
    /// A tool's own error said in words: its shape where it says its
    /// arguments could not be read (`the arguments of …`), else refused.
    pub fn of_text(why: &str) -> ArgsWrong {
        if why.lines().next().is_some_and(|first| first.contains("the arguments")) { ArgsWrong::Shape } else { ArgsWrong::Refused }
    }

    /// A tool that says only whether its arguments were wrong says so of
    /// their shape (a deliverable's `invalid_arguments`, a guide's type).
    pub fn shape_if(wrong: bool) -> ArgsWrong {
        if wrong { ArgsWrong::Shape } else { ArgsWrong::None }
    }
}

/// What a call whose arguments were wrong is told: its error, then, where
/// their shape was wrong ([`ArgsWrong::Shape`]), the tool's call line
/// ([`expected_line`]) on a line of its own; and, for a tool it is not
/// listed (`unseen`: called through `tool_run`, or found and called without
/// its schema in view), the tool's whole input schema last, on a line of
/// its own. A refusal said as JSON (a deliverable tool's `{"code": …}`) is
/// left whole, so it still reads as JSON: the schema line alone follows it.
pub fn argument_hint(why: &str, tool: &ToolSpec, wrong: ArgsWrong, unseen: bool) -> String {
    let mut said = why.to_owned();
    if wrong == ArgsWrong::None {
        return said;
    }
    if wrong == ArgsWrong::Shape && serde_json::from_str::<Value>(why).is_err() {
        said.push('\n');
        said.push_str(&expected_line(tool));
    }
    if unseen {
        said.push_str(&format!("\nThe input schema of `{}`: {}", tool.name, without_refs(&tool.input)));
    }
    said
}

/// What `record_rows` is asked for as a `collection` that a tool of its own
/// reads instead (Hill-Climb Wave 22B).
const COLLECTIONS_OF_A_TOOL: &[(&str, &str)] = &[("providers", "providers_list"), ("accounts", "accounts_list")];

/// What a `record_rows` call whose arguments could not be read is told when
/// its `collection` is one of [`COLLECTIONS_OF_A_TOOL`]: the tool that reads
/// it, in place of every collection there is. Only a tool in `among`, the
/// caller's own; none for any other call.
fn collection_of_a_tool(tool: &str, arguments: &Value, wrong: ArgsWrong, among: &[ToolSpec]) -> Option<String> {
    if tool != "record_rows" || wrong != ArgsWrong::Shape {
        return None;
    }
    let asked = arguments.get("collection")?.as_str()?;
    let (_, reads) = COLLECTIONS_OF_A_TOOL.iter().find(|(collection, _)| *collection == asked)?;
    among.iter().any(|spec| spec.name == *reads).then(|| format!("the arguments of `record_rows`: `{asked}` is no `record_rows` collection: read it with `{reads}`"))
}

/// One hit of a `tool_find` answer at `level`: a tool of the caller's core
/// list (`core`) is always its blurb and `core: true`; any other below
/// [`Level::Full`] says how to see more of it (`more`) unless `whole` (an
/// exact lookup, which shows the most it can already).
pub fn render_hit(tool: &ToolSpec, level: Level, core: bool, whole: bool) -> Value {
    let level = if core { Level::Blurb } else { level };
    let mut hit = serde_json::Map::new();
    hit.insert("name".into(), json!(tool.name));
    match level {
        Level::Full => {
            hit.insert("description".into(), json!(tool.description));
            hit.insert("input_schema".into(), without_refs(&tool.input));
        }
        Level::Bare => {
            let (description, schema) = bare_form(tool);
            hit.insert("description".into(), json!(description));
            hit.insert("input_schema".into(), schema);
        }
        Level::Call => {
            hit.insert("call".into(), json!(call_line(tool)));
            hit.insert("description".into(), json!(clipped(first_sentence(&tool.description), SENTENCE_MOST)));
        }
        Level::Blurb => {
            hit.insert("description".into(), json!(blurb(tool)));
        }
    }
    if core {
        hit.insert("core".into(), json!(true));
    } else if level != Level::Full && !whole {
        hit.insert("more".into(), json!(format!("{TOOL_FIND} {}", tool.name)));
    }
    Value::Object(hit)
}

/// Words that only ask for a named tool's schema (`"connection_make full schema"`,
/// `"job_start input fields"`), never a different tool.
const SCHEMA_MODIFIERS: &[&str] = &[
    "schema", "full", "input", "input_schema", "args", "arguments", "arg", "fields", "field",
    "params", "parameters", "param", "spec", "usage", "help", "details", "detail", "for", "of",
    "the", "tool", "signature", "syntax",
];

/// A query as an exact tool name, if it is one of `among`'s: one word (a
/// query of words, `board read`, is ranked as words are), its `-`s and
/// `.`s read as `_` and its prefixes taken off as [`normalized_name`]
/// takes them off a name (`wiki-history`, `mcp__pill__wiki_history`,
/// `pill.wiki.history`), and words that only ask for its schema
/// ([`SCHEMA_MODIFIERS`]) let go.
fn named_exactly<'a>(among: &[&'a ToolSpec], query: &str) -> Option<&'a ToolSpec> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split_whitespace();
    let first = parts.next()?;
    let rest_are_schema = parts.all(|word| {
        let clean = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '_').to_lowercase();
        !clean.is_empty() && SCHEMA_MODIFIERS.contains(&clean.as_str())
    });
    if !rest_are_schema {
        return None;
    }
    let wanted = first.to_lowercase().replace('-', "_");
    let known = |name: &str| among.iter().any(|tool| tool.name == name);
    let name = normalized_name(&wanted, &known);
    among.iter().find(|tool| tool.name == name).copied()
}

/// `tool_find`'s answer: of `unlisted` (the caller's tools it is not
/// listed, never one it may not call), those `query` matches best, in
/// `family` when one is named (singular or plural, [`of_family`]), at most
/// [`FIND_MOST`] ([`FIND_FAMILY_MOST`] in a family), best first; and how
/// many more matched. A tool of `listed` (those the caller is listed
/// already) that the query matches at least as well as the best unlisted
/// one is a hit too, at most [`LISTED_MOST`], always its blurb and
/// `core: true`: it is in the caller's list whole already. A query that is
/// a tool's exact name is answered that tool alone.
///
/// Never over [`FIND_CAP`] bytes as sent: every hit starts as its blurb
/// ([`Level::Blurb`]), then each, best first, is shown the fullest it can
/// be in the room left ([`Level::Full`], [`Level::Bare`], [`Level::Call`]);
/// one shown less than whole says how to see the rest (`more`). Should the
/// answer still be over (blurbs alone too long), the last hit made fuller
/// is made leaner, then the last hits are left out (counted in `more`).
pub fn find(unlisted: &[ToolSpec], listed: &[ToolSpec], query: &str, family: Option<&str>) -> Value {
    let family = family.map(str::trim).filter(|family| !family.is_empty());
    let mut more = 0usize;
    // (tool, in the caller's core list)
    let mut hits: Vec<(&ToolSpec, bool)> = Vec::new();
    let unlisted_all: Vec<&ToolSpec> = unlisted.iter().collect();
    let listed_all: Vec<&ToolSpec> = listed.iter().filter(|tool| !META_TOOLS.contains(&tool.name.as_str())).collect();
    let exact = match named_exactly(&unlisted_all, query) {
        Some(tool) => Some((tool, false)),
        None => named_exactly(&listed_all, query).map(|tool| (tool, true)),
    };
    let among: Vec<&ToolSpec> = unlisted.iter().filter(|tool| family.is_none_or(|family| of_family(&tool.name, family))).collect();
    let most = if family.is_some() { FIND_FAMILY_MOST } else { FIND_MOST };
    let mut cross_hint: Option<String> = None;
    if let Some(hit) = exact {
        hits.push(hit);
    } else {
        let asked = if query.trim().is_empty() { None } else { Some(Query::in_family(query, family)) };
        let mut scored: Vec<(usize, &ToolSpec)> = match &asked {
            None => {
                // A family alone: its tools, by name.
                among.iter().filter(|_| family.is_some()).map(|tool| (1, *tool)).collect()
            }
            Some(asked) => among.iter().map(|tool| (score_in(tool, asked), *tool)).filter(|(score, _)| *score > 0).collect(),
        };
        scored.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.name.cmp(&y.name)));
        let best = scored.first().map_or(0, |(score, _)| *score);
        if let (Some(fam), Some(_)) = (family, &asked) {
            // Outside the family, the words alone: `in_family`'s reading of
            // a family of rows is for the tools in it.
            let asked = Query::new(query);
            let mut outside: Vec<(usize, &str)> = unlisted
                .iter()
                .filter(|tool| !of_family(&tool.name, fam))
                .map(|tool| (score_in(tool, &asked), tool.name.as_str()))
                .filter(|(s, _)| *s > 0 && (best == 0 || *s >= best + 4 || (best < 10 && *s >= 10)))
                .collect();
            outside.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
            outside.truncate(3);
            if !outside.is_empty() {
                let names: Vec<&str> = outside.into_iter().map(|(_, n)| n).collect();
                cross_hint = Some(format!(" Better matches outside `{fam}`: {}. Call `tool_find` without `family` to inspect them.", names.join(", ")));
            }
        }
        more = scored.len().saturating_sub(most);
        let mut ranked: Vec<(usize, &ToolSpec, bool)> = scored.into_iter().take(most).map(|(score, tool)| (score, tool, false)).collect();
        for (score, name) in listed_matches(listed, query, family, best) {
            if let Some(tool) = listed.iter().find(|tool| tool.name == name) {
                ranked.push((score, tool, true));
            }
        }
        // Best first; an unlisted tool before a listed one as good.
        ranked.sort_by(|(a, x, p), (b, y, q)| b.cmp(a).then(p.cmp(q)).then_with(|| x.name.cmp(&y.name)));
        hits.extend(ranked.into_iter().map(|(_, tool, core)| (tool, core)));
    }
    let whole = exact.is_some();
    let note = |hits: &[(&ToolSpec, bool)]| -> String {
        let core = hits.iter().any(|(_, core)| *core);
        let run = hits.iter().any(|(_, core)| !*core);
        let mut s = match (run, core) {
            (true, true) => "Run a hit with tool_run (its name, and args as its schema says). `core: true`: in your list already, call it directly.".to_owned(),
            (true, false) => "Run a hit with tool_run (its name, and args as its schema says).".to_owned(),
            (false, true) => "`core: true`: in your list already, call it directly.".to_owned(),
            (false, false) => {
                let families: Vec<String> = families(unlisted).iter().map(|(family, names)| format!("{family} ({})", names.len())).collect();
                match family {
                    Some(family) if among.is_empty() => format!("No family `{family}` among your unlisted tools. Families: {}", families.join(", ")),
                    _ => format!("No tool matches (check your listed tools): try other words, or a family. Families: {}", families.join(", ")),
                }
            }
        };
        if let Some(hint) = &cross_hint {
            s.push_str(hint);
        }
        s
    };
    /// Each hit's forms, [Full, Bare, Call, Blurb], each made when it is
    /// first wanted and kept: a hit never made fuller never has its schema
    /// bared nor its call line written.
    type Forms = [Option<Value>; 4];
    fn make(forms: &mut [Forms], hits: &[(&ToolSpec, bool)], i: usize, level: Level, whole: bool) {
        let form = &mut forms[i][level.index()];
        if form.is_none() {
            *form = Some(render_hit(hits[i].0, level, hits[i].1, whole));
        }
    }
    let mut forms: Vec<Forms> = vec![Forms::default(); hits.len()];
    for i in 0..hits.len() {
        make(&mut forms, &hits, i, Level::Blurb, whole);
    }
    // Every level in `levels` is made before it is set there.
    let answer = |forms: &[Forms], levels: &[Level], more: usize, note: &str| -> Value {
        let matches: Vec<Value> = levels.iter().enumerate().map(|(i, level)| forms[i][level.index()].clone().unwrap_or(Value::Null)).collect();
        json!({ "matches": matches, "more": more, "note": note })
    };
    let size = |forms: &[Forms], levels: &[Level], more: usize, note: &str| answer(forms, levels, more, note).to_string().len();
    let mut levels: Vec<Level> = vec![Level::Blurb; hits.len()];
    let mut said = note(&hits);
    // Fuller, best first, each as full as the room left holds.
    let mut upgraded: Vec<usize> = Vec::new();
    for i in 0..hits.len() {
        if hits[i].1 {
            continue;
        }
        for level in [Level::Full, Level::Bare, Level::Call] {
            make(&mut forms, &hits, i, level, whole);
            levels[i] = level;
            if size(&forms, &levels, more, &said) <= FIND_CAP {
                break;
            }
            levels[i] = Level::Blurb;
        }
        if levels[i] != Level::Blurb {
            upgraded.push(i);
        }
    }
    // Still over (never, while a fuller form is kept only where the whole
    // answer fits, but held to all the same): the last made fuller made
    // leaner, then the last left out, then the note cut, until it fits or
    // nothing is left to cut.
    while size(&forms, &levels, more, &said) > FIND_CAP {
        if let Some(&i) = upgraded.last() {
            match levels[i].leaner() {
                Some(Level::Blurb) | None => {
                    levels[i] = Level::Blurb;
                    upgraded.pop();
                }
                Some(leaner) => {
                    make(&mut forms, &hits, i, leaner, whole);
                    levels[i] = leaner;
                }
            }
        } else if !hits.is_empty() {
            hits.pop();
            levels.pop();
            more += 1;
            said = note(&hits);
        } else {
            // Nothing left to leave out: the note itself is cut to fit, and
            // the loop ends once it is gone or cuts no shorter.
            let over = size(&forms, &levels, more, &said) - FIND_CAP;
            let next = clipped(&said, said.chars().count().saturating_sub(over + 1));
            if said.is_empty() || next.len() >= said.len() {
                break;
            }
            said = next;
        }
    }
    answer(&forms, &levels, more, &said)
}

/// The most listed tools one `tool_find` names.
pub const LISTED_MOST: usize = 3;

/// The listed tools `query` names (its whole name) or matches by a part of
/// its name at least as well as the best unlisted match (`best`): those a
/// model looking with `tool_find` already has. A family's word alone never
/// names one (`board` is no tool), and `tool_find` and `tool_run` never.
/// A family of the record's rows (`item`, `asks`, `wakes`, `jobs`) holds
/// [`RECORD_ROWS`] too, for a query reading them ([`reads_rows`]) alone,
/// the family saying the collection (`read body` in `item`): never a
/// family alone, nor a write (`close item`, `write the item spec`).
fn listed_matches<'a>(listed: &'a [ToolSpec], query: &str, family: Option<&str>, best: usize) -> Vec<(usize, &'a str)> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let asked = Query::in_family(query, family);
    let in_family = |tool: &ToolSpec| family.is_none_or(|family| of_family(&tool.name, family) || (tool.name == RECORD_ROWS && asked.reads_rows && family_of_rows(family)));
    let mut scored: Vec<(usize, &str)> = listed
        .iter()
        .filter(|tool| !META_TOOLS.contains(&tool.name.as_str()) && in_family(tool))
        .map(|tool| (tool.name == asked.whole, score_in(tool, &asked), tool.name.as_str()))
        // Its whole name, or two of its words (a part of its name and one
        // more), and no unlisted tool matching better.
        .filter(|(named, score, _)| *named || (*score >= 16 && *score >= best))
        .map(|(named, score, name)| (if named { usize::MAX } else { score }, name))
        .collect();
    scored.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
    scored.into_iter().take(LISTED_MOST).collect()
}

/// The edit distance between two names, by characters.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (last + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            last = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// The names in `among` nearest `name`, at most three: those sharing a part
/// of its name, or within a few edits of it, nearest first. `among` is only
/// ever what the caller may call, so no name it may not is ever said.
pub fn nearest<'a>(name: &str, among: &'a [ToolSpec]) -> Vec<&'a str> {
    let parts = words(name);
    let mut near: Vec<(usize, usize, &str)> = among
        .iter()
        .map(|tool| {
            let shared = words(&tool.name).iter().filter(|part| parts.iter().any(|mine| forms(mine).contains(part))).count();
            (shared, distance(name, &tool.name), tool.name.as_str())
        })
        .filter(|(shared, far, _)| *shared > 0 || *far <= 3usize.max(name.len() / 3))
        .collect();
    near.sort_by(|(s1, d1, n1), (s2, d2, n2)| s2.cmp(s1).then(d1.cmp(d2)).then(n1.cmp(n2)));
    near.into_iter().take(3).map(|(_, _, name)| name).collect()
}

/// Why a `tool_run` call is refused ([`Via::BadToolRun`]'s `why`), as its
/// thread is told it: read again against the tools the thread may call
/// alone (`listed`, `unlisted` and [`META_TOOLS`]), so the call's shape
/// never names another as one of the hub's. [`unwrapped`] itself reads
/// every name the hub knows, as the node does. One that reads as a call so
/// was refused for its node alone ([`held_back`]): `why`, as it was said.
///
/// A function of its own, so what it builds takes no room in `run_call`'s
/// frame in a debug build.
fn refusal_for(arguments: &Value, listed: &[ToolSpec], unlisted: &[ToolSpec], why: &str) -> String {
    let may = |name: &str| META_TOOLS.contains(&name) || listed.iter().chain(unlisted).any(|tool| tool.name == name);
    match pill_proto::tool_run::unwrap(TOOL_RUN, arguments, &may).shape {
        Shape::Refused(said) => said,
        _ => why.to_owned(),
    }
}

/// That a thread may not call `name`, with the nearest it may, at most
/// three, each with its blurb ([`Level::Blurb`]): those [`nearest`] its
/// name, else those its name's words find as `tool_find` would. None for
/// `tool_find`, `tool_run` or `wait_on_background`, which no other tool
/// stands in for (a "nearest" there would be a stranger tool, such as one
/// that runs something). A name reaching to look rows up first says the
/// tool that reads them ([`lookup_hint`]).
fn not_one_of(name: &str, among: &[ToolSpec], caller: &AssistantCaller) -> String {
    let hint = lookup_hint(name, among, caller);
    let refused = match &hint {
        Some(said) => format!("`{name}` is not one of this thread's tools: {said}"),
        None => format!("`{name}` is not one of this thread's tools"),
    };
    // A job's state read by another name: `job_output` alone, never a
    // nearest by letters (`hub_status`, or `job_start` that runs one). A
    // notice the Hive posts: none, as a board post is no notice.
    let near: Vec<&ToolSpec> = if META_TOOLS.contains(&name) || name == WAIT_ON_BACKGROUND || job_status_alias(name, among) || hive_notice_hint(name, among, caller).is_some() {
        Vec::new()
    } else {
        let named = nearest(name, among);
        if named.is_empty() {
            // The query read once, for every tool it is scored against.
            let query = Query::new(&name.replace('_', " "));
            let mut scored: Vec<(usize, &ToolSpec)> = among.iter().map(|tool| (score_in(tool, &query), tool)).filter(|(score, _)| *score > 0).collect();
            scored.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.name.cmp(&y.name)));
            scored.into_iter().take(3).map(|(_, tool)| tool).collect()
        } else {
            named.iter().filter_map(|near| among.iter().find(|tool| tool.name == *near)).collect()
        }
    };
    // Every tool the hint names is said once, in the hint.
    let near: Vec<&ToolSpec> = near.into_iter().filter(|tool| hint.as_ref().is_none_or(|said| !said.contains(&format!("`{}`", tool.name)))).collect();
    if near.is_empty() {
        refused
    } else {
        // On one line, no backtick in a blurb: each name stays the one in
        // backticks.
        let said: Vec<String> = near.iter().map(|tool| format!("`{}` ({})", tool.name, blurb(tool).replace('`', ""))).collect();
        format!("{refused}; nearest of yours: {}", said.join("; "))
    }
}

/// The `record_rows` collection a name's noun reads (`item` or `items`:
/// `items`), with the prefix of one row's id where its rows have one.
const LOOKUP_NOUNS: &[(&str, &str, Option<&str>)] = &[
    ("item", "items", Some(pill_proto::ItemId::PREFIX)),
    ("thread", "threads", Some(ThreadId::PREFIX)),
    ("ask", "asks", Some(pill_proto::AskId::PREFIX)),
    ("outcome", "outcomes", Some(pill_proto::OutcomeId::PREFIX)),
    ("role", "roles", Some(pill_proto::RoleId::PREFIX)),
    ("routine", "routines", Some(pill_proto::RoutineId::PREFIX)),
    ("place", "places", Some(pill_proto::PlaceId::PREFIX)),
    ("model", "models", None),
    ("project", "projects", Some(pill_proto::ProjectId::PREFIX)),
    ("playbook", "playbooks", Some(pill_proto::PlaybookId::PREFIX)),
    ("rule", "rules", Some(pill_proto::RuleId::PREFIX)),
    ("connection", "connections", Some(ConnectionId::PREFIX)),
    // Hill-Climb Wave 18B: a job's or a machine's rows (`job_list`,
    // `node_list`). A job's state by name ([`JOB_STATUS_NAMES`]) is read
    // before these, and a node's `read`/`open` (a file on it) never here.
    ("job", "jobs", Some(pill_proto::JobId::PREFIX)),
    ("node", "nodes", Some(NodeId::PREFIX)),
];

/// The verbs a noun of [`LOOKUP_NOUNS`] never reads its rows by: `node_read`
/// and `node_open` reach for a file on a machine, not the machine's row.
const LOOKUP_VERBS_NOT_ROWS: &[(&str, &[&str])] = &[("node", &["read", "open"])];

/// The names a model reaches for to read a project's check-in ledger.
const CHECK_IN_LEDGER_NAMES: &[&str] = &["project_get_check_in_ledger", "get_check_in_ledger", "project_check_in_ledger"];

/// The names a model reaches for to read how a job it started is doing,
/// matched whole (never by the `job_` noun, whose nearest names by letters
/// are tools that change things: `job_start`, `job_stop`), and the one tool
/// that reads it ([`lookup_hint`]).
const JOB_STATUS_NAMES: &[&str] = &["job_status", "job_get", "job_read", "job_check", "job_poll", "job_logs", "get_job_status", "check_job_status", "job_state", "jobs_status"];

/// Whether `name`, as [`lookup_hint`] reads it, reaches to read a job's
/// state and `among` holds the tool that reads it (`job_output`).
fn job_status_alias(name: &str, among: &[ToolSpec]) -> bool {
    let has = |tool: &str| among.iter().any(|spec| spec.name == tool);
    let name = name.trim().to_lowercase().replace(['.', '-'], "_");
    !has(&name) && JOB_STATUS_NAMES.contains(&name.as_str()) && has("job_output")
}

/// For a project's worker reaching for one of its Hive's Inbox notice
/// tools, however written (`notice.post`): whose they are and what to do
/// instead. None for a caller that holds it, and for any other: a contact
/// is told nothing of a Hive, and a Hive, Home or the owner's assistant is
/// never told it is not one that posts them.
fn hive_notice_hint(name: &str, among: &[ToolSpec], caller: &AssistantCaller) -> Option<&'static str> {
    if !matches!(caller, AssistantCaller::Worker { .. }) {
        return None;
    }
    let name = name.trim().to_lowercase().replace(['.', '-'], "_");
    if among.iter().any(|spec| spec.name == name) {
        return None;
    }
    match name.as_str() {
        "notice_post" => Some("only the project's Hive posts Inbox notices: hand finished work or deliverables back to your Hive"),
        "notice_withdraw" => Some("only the project's Hive withdraws Inbox notices: ask your Hive to withdraw a stale notice"),
        _ => None,
    }
}

/// For a name a model reaches for to look rows up (`item_get`,
/// `items_list`, `record_read`, `project_get_check_in_ledger`, `job_status`), the tool
/// that reads them and how, said before the nearest names (which, read by
/// letters, are often tools that change things: `item_close`). Only ever a
/// tool in `among`: no caller is told of one it may not call. None for a
/// name that, written plainly, is one of `among` (`Threads_Search`,
/// `places-list`): the nearest names lead with it. A retired playbook tool
/// ([`RETIRED_TOOLS`]) says where playbooks are now, by who asks: a
/// project's thread (its Hive or a role's) is told the tool that writes one
/// in its wiki, else the one that reads them; a thread outside every
/// project (Home, the owner's assistant), whose `wiki_write` reaches no
/// project's wiki, to hand it to that project's Hive, with the tools it
/// holds to; a contact's conversation nothing. A worker reaching for its
/// Hive's notices is told whose they are ([`hive_notice_hint`]).
fn lookup_hint(name: &str, among: &[ToolSpec], caller: &AssistantCaller) -> Option<String> {
    let has = |tool: &str| among.iter().any(|spec| spec.name == tool);
    let name = name.trim().to_lowercase().replace(['.', '-'], "_");
    if has(&name) {
        return None;
    }
    if RETIRED_TOOLS.contains(&name.as_str()) {
        // A project's standing rules are its wiki's `rules` page (the same
        // `wiki_write`), or a rule where the seat may add one: said beside
        // the playbooks, so a caller reaching for a playbook to keep a rule
        // does not search on.
        let rules = if has("rule_add") { "; a project's rules go on its wiki's `rules` page the same way, or through `rule_add`" } else { "; a project's rules go on its wiki's `rules` page the same way" };
        return match caller {
            AssistantCaller::Hive | AssistantCaller::Worker { .. } if has("wiki_write") => Some(format!("playbooks are wiki pages in `playbooks/` now (write one with `wiki_write`){rules}")),
            AssistantCaller::Hive | AssistantCaller::Worker { .. } if has("wiki_read") => Some("playbooks are wiki pages in `playbooks/` now (read them with `wiki_read`)".to_owned()),
            AssistantCaller::Hive | AssistantCaller::Worker { .. } => None,
            AssistantCaller::Work | AssistantCaller::Owner => {
                let with: Vec<String> = ["discussion_create", "thread_send"].into_iter().filter(|tool| has(tool)).map(|tool| format!("`{tool}`")).collect();
                let with = if with.is_empty() { String::new() } else { format!(" (with {})", with.join(" or ")) };
                Some(format!("playbooks are a project's wiki pages in `playbooks/` now: hand it to that project's Hive{with}"))
            }
            AssistantCaller::Contact(_) => None,
        };
    }
    if let Some(said) = hive_notice_hint(&name, among, caller) {
        return Some(said.to_owned());
    }
    if job_status_alias(&name, among) {
        return Some("read a job's state and output with `job_output` (by its job id)".to_owned());
    }
    // A job's state by name, with no `job_output` held: as before Wave 18B,
    // never a job's rows.
    if JOB_STATUS_NAMES.contains(&name.as_str()) {
        return None;
    }
    // The wiki's pages listed, by the name a model reaches for.
    if name == "wiki_list" && has("wiki_index") {
        return Some("list the wiki's pages with `wiki_index`".to_owned());
    }
    if CHECK_IN_LEDGER_NAMES.contains(&name.as_str()) && has("project_check_in_state") {
        let write = if has("project_set_check_in_ledger") { " (`project_set_check_in_ledger` writes it)" } else { "" };
        return Some(format!("read the check-in ledger with `project_check_in_state`{write}"));
    }
    if !has("record_rows") {
        return None;
    }
    let (noun, verb) = name.rsplit_once('_')?;
    if noun == "record" && ["get", "read", "list", "show"].contains(&verb) {
        return Some("use `record_rows` with its `collection` (`items`, `threads`, `asks`, ...)".to_owned());
    }
    if !["get", "read", "list", "open", "show", "search", "find"].contains(&verb) {
        return None;
    }
    let (singular, collection, prefix) = LOOKUP_NOUNS.iter().find(|(one, many, _)| noun == *one || noun == *many)?;
    if LOOKUP_VERBS_NOT_ROWS.iter().any(|(one, verbs)| one == singular && verbs.contains(&verb)) {
        return None;
    }
    let one_row = match prefix {
        // One of a kind, read as one: by its id.
        Some(prefix) if noun == *singular && ["get", "read", "show"].contains(&verb) => format!(" (and `id: \"{prefix}...\"` for one row)"),
        _ => String::new(),
    };
    Some(format!("use `record_rows` with `collection: \"{collection}\"`{one_row}"))
}

/// How a call reached the hub.
#[derive(Clone, Debug, PartialEq)]
enum Via {
    /// By its own name.
    Direct,
    /// Through [`TOOL_RUN`], its frame already the tool it names.
    ToolRun,
    /// Through [`TOOL_RUN`] with no tool or arguments it can read: why.
    BadToolRun(String),
}

/// Whether the node waits on a call of `tool` with `args` longer than its
/// default (`node::tools::wait_for`): `recall_ask`, `channel_send`,
/// `integration_exec` (its `timeout_s`), a blocking `consult_model` or
/// `thread_ask_peer`, and a `board_read` or `board_task_claim` (one naming
/// no task) that asks to `wait`.
fn waits_long(tool: &str, args: &Value) -> bool {
    let wait = args.get("wait").and_then(Value::as_u64).is_some_and(|wait| wait > 0);
    let blocking = args.get("blocking").and_then(Value::as_bool);
    match tool {
        crate::integrations::git_forge::SNAPSHOT_TOOL | crate::integrations::git_forge::REFRESH_TOOL => true,
        "recall_ask" | CHANNEL_SEND | "integration_exec" | crate::integrations::appdrop::PUBLISH_TOOL | crate::integrations::outward_email_cal::OUTWARD_SEND_TOOL => true,
        crate::file_save::ATTACHMENT_SAVE | crate::file_save::FILES_SAVE_FROM_NODE | crate::file_save::WIKI_ASSET_SAVE | crate::deliverables::SAVE => true,
        "consult_model" => blocking != Some(false),
        crate::ops::WAIT => true,
        "job_start" => job_waits(args),
        "thread_ask_peer" => blocking == Some(true) || (wait && blocking != Some(false)),
        "board_read" => wait,
        "board_task_claim" => args.get("seq").is_none_or(Value::is_null) && wait,
        _ => false,
    }
}

/// Why a `tool_run` call of `tool` with `args`, reaching it as `shape`
/// says, is not run for a node from before Hill-Climb Wave 5A-Node: one
/// that does not say [`pill_proto::wire::TOOL_RUN_SHAPES_FEATURE`] reads a
/// `tool_run` call only in its canonical shape
/// ([`pill_proto::tool_run::legacy_reads`]), and any other as some other
/// call. Such a node may still connect (a hub and its nodes update apart),
/// so for it alone: a call in another shape that the node would wait on
/// longer than its default ([`waits_long`]) would be cut short there, and
/// is told the canonical shape instead; and `tool_run` of `tool_run`, which
/// that node takes for a read and so would never warn may still be done
/// when it answers late, runs only reads (`reads`). A node that says the
/// feature reads every shape as the hub does, and is held to none of this.
fn held_back(shape: &Shape, tool: &str, args: &Value, reads: &dyn Fn(&str) -> bool) -> Option<String> {
    let Shape::ToolRun { depth, canonical } = *shape else { return None };
    if !canonical && waits_long(tool, args) {
        return Some(format!(
            "`{tool}` may wait long, and `tool_run` runs a call that waits only in its own shape on this thread's machine (update Pill on that machine to run any shape), one `tool_run` with the tool's exact name and `args` (not `arguments`): {}",
            run_shape(Some(tool))
        ));
    }
    if depth > 1 && !reads(tool) {
        return Some(format!("`tool_run` of `tool_run` runs only reads on this thread's machine (update Pill on that machine to run any): run `{tool}` with one `tool_run`, {}", run_shape(Some(tool))));
    }
    None
}

/// Whether a call's node reads every `tool_run` shape the hub runs
/// ([`pill_proto::wire::TOOL_RUN_SHAPES_FEATURE`]): what [`unwrapped`]
/// holds back for one that does not ([`held_back`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NodeReads {
    /// Every shape, as [`pill_proto::tool_run::unwrap`] reads it.
    EveryShape,
    /// Only the canonical shape ([`pill_proto::tool_run::legacy_reads`]):
    /// a node or a cloud sandbox's link from before Hill-Climb Wave 5A-Node
    /// (as [`crate::nodes::Nodes::says_now`] reads each: a node's features
    /// from its row of who is connected, a link's from its present
    /// connection's hello), or one not connected now.
    Canonical,
}

/// A call as it is run ([`pill_proto::tool_run::unwrap`], which the node
/// reads it by too): a [`TOOL_RUN`] call (or one by a name meaning it,
/// [`RUN_NAMES`]) is the call of the tool it names with its `args`,
/// unwrapped at most [`RUN_DEPTH`] deep, under the same call id, so
/// everything after (what may stop it, what is kept and logged, the
/// record's command) is the real tool's. One naming [`TOOL_FIND`] (or
/// [`FIND_NAMES`]), by its own name or through `tool_run`, is a `tool_find`
/// call. `known` says which names are tools, for [`normalized_name`];
/// for a node that reads only the canonical shape (`node`), `reads` says
/// which are reads that change nothing, for [`held_back`], which says why a
/// call it unwraps is not run.
fn unwrapped(mut frame: ToolCallFrame, known: &dyn Fn(&str) -> bool, reads: &dyn Fn(&str) -> bool, node: NodeReads) -> (ToolCallFrame, Via) {
    /// What `unwrap` read, owned: what it lends is the frame's own.
    enum Read {
        AsCame,
        Renamed(String),
        Refused(String),
        Runs(String, Value, Shape),
    }
    let read = {
        let run = pill_proto::tool_run::unwrap(&frame.tool, &frame.arguments, known);
        match run.shape {
            Shape::Direct if run.tool == frame.tool.as_str() => Read::AsCame,
            Shape::Direct => Read::Renamed(run.tool.into_owned()),
            Shape::Refused(why) => Read::Refused(why),
            shape @ Shape::ToolRun { .. } => Read::Runs(run.tool.into_owned(), run.arguments.into_owned(), shape),
        }
    };
    let (tool, arguments, shape) = match read {
        Read::AsCame => return (frame, Via::Direct),
        Read::Renamed(tool) => {
            frame.tool = tool;
            return (frame, Via::Direct);
        }
        Read::Refused(why) => {
            frame.tool = TOOL_RUN.into();
            return (frame, Via::BadToolRun(why));
        }
        Read::Runs(tool, arguments, shape) => (tool, arguments, shape),
    };
    if tool == TOOL_FIND {
        frame.tool = tool;
        frame.arguments = arguments;
        return (frame, Via::Direct);
    }
    if node == NodeReads::Canonical {
        if let Some(why) = held_back(&shape, &tool, &arguments, reads) {
            frame.tool = TOOL_RUN.into();
            return (frame, Via::BadToolRun(why));
        }
    }
    frame.tool = tool;
    frame.arguments = arguments;
    (frame, Via::ToolRun)
}

/// How many calls the hub does at once, and how long one waits for its
/// turn before it is told the hub is busy ([`busy_error`]). Short calls
/// (most reads and commands) and long polls (a `board_read` or
/// `board_task_claim` that waits, `recall_ask`, a blocking
/// `thread_ask_peer` or `consult_model`) are let in separately, so parked
/// long polls never hold a short call out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolLimits {
    pub max_short_in_flight: usize,
    pub max_long_poll_in_flight: usize,
    /// How long a call waits for its turn before it is told the hub is busy.
    pub acquire_timeout: std::time::Duration,
    /// A call is told the hub is busy while this many reads wait for a
    /// reader of the record.
    pub max_read_queue: usize,
    /// A command is told the hub is busy while this many commands wait for
    /// the record's writer.
    pub max_write_queue: usize,
}

impl Default for ToolLimits {
    fn default() -> Self {
        ToolLimits {
            max_short_in_flight: 64,
            max_long_poll_in_flight: 128,
            acquire_timeout: std::time::Duration::from_millis(250),
            max_read_queue: 128,
            max_write_queue: 256,
        }
    }
}

impl ToolLimits {
    /// The defaults, each overridden by its variable where one is set to a
    /// whole number above zero: `PILL_HUB_MAX_SHORT_CALLS`,
    /// `PILL_HUB_MAX_LONG_POLLS`, `PILL_HUB_CALL_ACQUIRE_MS`,
    /// `PILL_HUB_MAX_READ_QUEUE`, `PILL_HUB_MAX_WRITE_QUEUE`.
    pub fn from_env() -> ToolLimits {
        let number = |name: &str| std::env::var(name).ok().and_then(|value| value.trim().parse::<u64>().ok()).filter(|value| *value > 0);
        let mut limits = ToolLimits::default();
        if let Some(n) = number("PILL_HUB_MAX_SHORT_CALLS") {
            limits.max_short_in_flight = n as usize;
        }
        if let Some(n) = number("PILL_HUB_MAX_LONG_POLLS") {
            limits.max_long_poll_in_flight = n as usize;
        }
        if let Some(n) = number("PILL_HUB_CALL_ACQUIRE_MS") {
            limits.acquire_timeout = std::time::Duration::from_millis(n);
        }
        if let Some(n) = number("PILL_HUB_MAX_READ_QUEUE") {
            limits.max_read_queue = n as usize;
        }
        if let Some(n) = number("PILL_HUB_MAX_WRITE_QUEUE") {
            limits.max_write_queue = n as usize;
        }
        limits
    }
}

/// The turns calls wait for, made from [`ToolLimits`].
struct Admission {
    limits: ToolLimits,
    short: Arc<tokio::sync::Semaphore>,
    long: Arc<tokio::sync::Semaphore>,
}

impl Admission {
    fn of(limits: ToolLimits) -> Admission {
        Admission {
            limits,
            short: Arc::new(tokio::sync::Semaphore::new(limits.max_short_in_flight.max(1))),
            long: Arc::new(tokio::sync::Semaphore::new(limits.max_long_poll_in_flight.max(1))),
        }
    }
}

/// A call slower than this is logged with where its time went.
pub const SLOW_CALL_MS: u64 = 5_000;

/// How long the hub gives a read that may be stopped before it answers
/// that it is late, with where the read stalled: under the node's own wait
/// for a call (30 s unless set), so the hub says why before the node gives
/// up blind.
pub const DEFAULT_HUB_READ_DEADLINE: std::time::Duration = std::time::Duration::from_secs(27);

/// The hub's deadline for a read, the node's wait for a call being
/// `tool_wait_ms` (30 s unless set): three seconds under it, and never
/// under one second.
pub fn read_deadline_for(tool_wait_ms: Option<u64>) -> std::time::Duration {
    match tool_wait_ms {
        None => DEFAULT_HUB_READ_DEADLINE,
        Some(ms) => std::time::Duration::from_millis(ms.saturating_sub(3_000).max(1_000)),
    }
}

/// How many lines of the call log tests read back.
const CALL_LOG_KEPT: usize = 64;

/// Whether a call waits by design (a long poll): a `board_read` or a
/// `board_task_claim` (of no one task) with a `wait`, `recall_ask`, a
/// blocking `thread_ask_peer`, a blocking `consult_model` (the default).
/// As the node judges how long to wait for it (`node::tools::wait_for`).
/// A `thread_ask_peer` with a `wait` and no `blocking` is admitted as one
/// too: the hub reads it as blocking, and holds it no longer than a read
/// (`wait_for_peer`), so a node that waits only on `blocking: true` does
/// not give it up first.
pub fn long_poll(tool: &str, arguments: &Value) -> bool {
    let waits = || match arguments.get("wait") {
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n > 0.0),
        Some(Value::String(s)) => s.trim().parse::<f64>().is_ok_and(|n| n > 0.0),
        _ => false,
    };
    match tool {
        "recall_ask" => true,
        // A `wait` with no `blocking` asks a blocking question
        // ([`crate::tool_args::normalized`]).
        "thread_ask_peer" => {
            arguments.get("blocking").and_then(Value::as_bool) == Some(true) || arguments.as_object().is_some_and(crate::tool_args::waits_unsaid)
        }
        crate::consult::TOOL => arguments.get("blocking").and_then(Value::as_bool) != Some(false),
        // Waits up to its `wait_ms` for what goes on in the background.
        crate::ops::WAIT => true,
        // A job asked to be waited for (`wait_ms`): up to that long.
        "job_start" => job_waits(arguments),
        // A run on another machine may take minutes, and so may a setup
        // step there (a sign-in run to its end, a profile's check).
        crate::integrations::EXEC_TOOL | crate::integrations::OWNER_STEP_TOOL | crate::integrations::PROFILE_TEST_TOOL | crate::integrations::OWNER_STEP_POLL_TOOL => true,
        // An AppDrop build installed for, read and uploaded where it is (up
        // to 500 MB) takes minutes.
        crate::integrations::appdrop::PUBLISH_TOOL => true,
        // A pull request read whole from its forge (several calls, and a
        // profile's token asked of its machine first) may take a minute.
        crate::integrations::git_forge::SNAPSHOT_TOOL | crate::integrations::git_forge::REFRESH_TOOL => true,
        // An approved email or invite sent on the machine that keeps its
        // integration, as `integration_exec` runs there.
        crate::integrations::outward_email_cal::OUTWARD_SEND_TOOL => true,
        // A file of up to 64 MiB carried into the thread's folder a chunk
        // at a time (`crate::file_save`) may take minutes.
        crate::file_save::ATTACHMENT_SAVE | crate::file_save::FILES_SAVE_FROM_NODE | crate::file_save::WIKI_ASSET_SAVE | crate::deliverables::SAVE => true,
        // A branch bundled, carried and fetched (a bridge built first, a
        // first fetch of origin into the hub's cache) may take minutes.
        crate::git_handoff::PUBLISH | crate::git_handoff::FETCH | crate::git_handoff::PUSH | crate::git_handoff::DELETE | crate::git_handoff::REMOTE_REFS | crate::git_handoff::GIT_FETCH | crate::git_handoff::GIT_TAG => true,
        "board_read" => waits(),
        "board_task_claim" => waits() && arguments.get("seq").is_none_or(Value::is_null),
        _ => false,
    }
}

/// How long a call told the hub is busy should wait before it tries
/// again: 250 ms at `cap`, rising evenly to 2 s at twice `cap` and beyond.
pub fn retry_after_ms(pressure: usize, cap: usize) -> u64 {
    let cap = cap.max(1) as u64;
    let over = (pressure as u64).saturating_sub(cap);
    (250 + over.saturating_mul(1_750) / cap).clamp(250, 2_000)
}

/// What a call is told when the hub is too busy to take it now: nothing
/// was done, and the same call may be sent again after `retry_after_ms`.
pub fn busy_error(tool: &str, pressure: usize, cap: usize, in_flight: usize, queue_depth: usize) -> String {
    json!({
        "error": "hub_busy",
        "retry_after_ms": retry_after_ms(pressure, cap),
        "phase": "queue_wait",
        "tool": tool,
        "in_flight": in_flight,
        "queue_depth": queue_depth,
    })
    .to_string()
}

/// What was full when a call was told the hub is busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusyReason {
    ShortPool = 0,
    LongPollPool = 1,
    ReadQueue = 2,
    WriteQueue = 3,
}

impl BusyReason {
    const ALL: [BusyReason; 4] = [BusyReason::ShortPool, BusyReason::LongPollPool, BusyReason::ReadQueue, BusyReason::WriteQueue];

    pub fn as_str(self) -> &'static str {
        match self {
            BusyReason::ShortPool => "short_pool",
            BusyReason::LongPollPool => "long_poll_pool",
            BusyReason::ReadQueue => "read_queue",
            BusyReason::WriteQueue => "write_queue",
        }
    }
}

/// A call turned away because the hub is busy, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Busy {
    reason: BusyReason,
    pressure: usize,
    cap: usize,
    in_flight: usize,
    queue_depth: usize,
    /// The record's point look-ups waiting for their own readers
    /// ([`crate::record::Record::read_fast`]): said beside the rest, never
    /// a reason to turn a call away.
    fast_read_queue: usize,
}

/// How often at most a summary of calls turned away busy is logged.
pub const BUSY_LOG_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// The calls turned away busy since the last summary was logged.
#[derive(Default)]
struct BusyLog {
    logged_at: Option<std::time::Instant>,
    /// Turned away since, and not yet said, by [`BusyReason`].
    since: [u64; 4],
    /// The fullest it was since: pressure, and its cap.
    peak: Option<(usize, usize)>,
}

impl BusyLog {
    /// One more call turned away at `now`: the line to log, when a window
    /// has passed since the last one (the first ever logs at once), saying
    /// this one and how many were turned away in between, by reason.
    fn note(&mut self, tool: &str, busy: &Busy, now: std::time::Instant) -> Option<String> {
        let due = self.logged_at.is_none_or(|at| now.saturating_duration_since(at) >= BUSY_LOG_EVERY);
        if !due {
            self.since[busy.reason as usize] += 1;
            if self.peak.is_none_or(|(pressure, cap)| busy.pressure * cap.max(1) > pressure * busy.cap.max(1)) {
                self.peak = Some((busy.pressure, busy.cap));
            }
            return None;
        }
        let since = BusyReason::ALL.iter().map(|reason| format!("{}={}", reason.as_str(), self.since[*reason as usize])).collect::<Vec<_>>().join(" ");
        let (peak_pressure, peak_cap) = self.peak.unwrap_or((busy.pressure, busy.cap));
        self.logged_at = Some(now);
        self.since = [0; 4];
        self.peak = None;
        Some(format!(
            "pill-hub: hub_busy reason={} tool={tool} pressure={} cap={} in_flight={} queue_depth={} fast_read_queue_depth={} suppressed_since_last: {since} peak_pressure={peak_pressure} peak_cap={peak_cap}",
            busy.reason.as_str(),
            busy.pressure,
            busy.cap,
            busy.in_flight,
            busy.queue_depth,
            busy.fast_read_queue
        ))
    }
}

/// The line logged for a call that took longer than `threshold_ms`: a
/// short call by its whole time; a long poll, which waits by design and
/// reads again on every wake, by its wait for a turn and its longest single
/// read or write alone, never their sum over its wakes. None when it was
/// not slow. `stalled`: the phase a call cut short stood in.
#[allow(clippy::too_many_arguments)]
pub fn slow_call_line(tool: &str, thread: &ThreadId, call: &str, long_poll: bool, times: &crate::record::CallTimes, response_bytes: usize, in_flight_now: usize, threshold_ms: u64, stalled: Option<crate::record::CallPhase>) -> Option<String> {
    use crate::record::CallPhase;
    let judged = if long_poll { times.admit_ms + times.worst_op_ms } else { times.total_ms };
    if judged <= threshold_ms {
        return None;
    }
    let long_phase = if times.admit_ms > 0 && times.admit_ms >= times.worst_op_ms { CallPhase::QueueWait } else { times.worst_op_phase };
    let phase = stalled.unwrap_or(if long_poll { long_phase } else { times.dominant });
    Some(format!(
        "pill-hub: slow tool call tool={tool} thread={thread} call={call} phase={phase} total_ms={} queue_wait_ms={} handler_ms={} store_ms={} worst_op_ms={} reads={} writes={} in_flight={} in_flight_now={in_flight_now} response_bytes={response_bytes} long_poll={long_poll}",
        times.total_ms, times.queue_wait_ms, times.handler_ms, times.store_ms, times.worst_op_ms, times.reads, times.writes, times.in_flight
    ))
}

/// What a read the hub gave up on at its deadline answers: where it
/// stalled and where its time went.
fn read_late(tool: &str, deadline: std::time::Duration, times: &crate::record::CallTimes, in_flight_now: usize) -> String {
    format!(
        "hub tool timeout after {}ms (phase={}, queue_wait_ms={}, store_ms={}, handler_ms={}, in_flight={}, tool={tool})",
        deadline.as_millis(),
        times.phase,
        times.queue_wait_ms,
        times.store_ms,
        times.handler_ms,
        in_flight_now.max(times.in_flight),
    )
}

/// Counts one in while it lives.
struct Counted(Arc<std::sync::atomic::AtomicUsize>);

impl Counted {
    fn enter(count: &Arc<std::sync::atomic::AtomicUsize>) -> (Counted, usize) {
        let now = count.fetch_add(1, std::sync::atomic::Ordering::AcqRel) + 1;
        (Counted(count.clone()), now)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// A call's answer as it is run, and whether it is one that says nothing
/// of the call (the hub was busy, or late on a read): never kept as the
/// call's answer, so the same call sent again is done.
struct Ran {
    content: String,
    error: Option<String>,
    transient: bool,
}

/// The field at the top of a command call's arguments that names the
/// change it makes, so the same change asked for again is made once.
pub const IDEMPOTENCY_KEY: &str = "idempotency_key";

/// The most characters an idempotency key may have.
pub const IDEMPOTENCY_KEY_MOST: usize = 128;

/// The idempotency key a command's arguments carry at their top, taken out
/// of them: no command has such a field (only the tools of
/// [`IDEMPOTENCY_SCHEMA_TOOLS`] say it, beside the command's own), and a
/// command whose fields are held to its own reads it as it always did.
/// None when there is none (or it is null); an error when it is not text
/// of 1 to 128 printable characters once trimmed.
pub fn take_idempotency_key(arguments: &mut Value) -> Result<Option<String>, String> {
    let Some(map) = arguments.as_object_mut() else { return Ok(None) };
    let wrong = || format!("`{IDEMPOTENCY_KEY}` must be a non-empty string up to {IDEMPOTENCY_KEY_MOST} characters, with no control characters");
    match map.remove(IDEMPOTENCY_KEY) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(key)) => {
            let key = key.trim();
            if key.is_empty() || key.chars().count() > IDEMPOTENCY_KEY_MOST || key.chars().any(char::is_control) {
                return Err(wrong());
            }
            Ok(Some(key.to_owned()))
        }
        Some(_) => Err(wrong()),
    }
}

/// The record's id for a command a thread's call sends: its idempotency
/// key's when it gives one (the same change asked for again under any call
/// is done once), else the call's (the same call sent again is done once).
pub fn command_id(thread: &ThreadId, call: &str, command: &str, key: Option<&str>) -> String {
    match key {
        Some(key) => format!("idem:{thread}:{command}:{key}"),
        None => format!("tool:{thread}:{call}"),
    }
}

/// A command's answer as a thread reads it: its output and revision, and
/// `replayed` only when the record gave back what it did before.
///
/// An ask it raised is told without `behind`: the record counts the items
/// waiting behind the ask's item on every side of every wall (the member's
/// count), which a thread may not learn by raising an ask and reading it
/// back. A thread reads an ask's count only through `record.rows`, over
/// the waiters it sees. Nor with what a proposed project hands its setup
/// discussion (`metadata`, up to 32 KiB): the thread sent it in this very
/// call, and the ask's own words say it is included.
pub(crate) fn command_answer(applied: &pill_proto::Applied) -> Value {
    let mut answer = json!({ "output": applied.output, "revision": applied.revision });
    if matches!(applied.output, pill_proto::Output::Raised { .. }) {
        if let Some(ask) = answer["output"]["ask"].as_object_mut() {
            ask.remove("behind");
            ask.remove("own_rev");
            for part in ask.get_mut("parts").and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(setup) = part.pointer_mut("/spec/of/setup").and_then(Value::as_object_mut) {
                    setup.remove("metadata");
                }
            }
        }
    }
    if applied.replayed {
        answer["replayed"] = json!(true);
    }
    answer
}

/// What a thread is told when the record gave back what it made a moment
/// ago instead of making it again (a blind retry of a call that timed out:
/// `reduce::ask`, `job`, `run` and `board` match it): its create tool
/// answered with no event of making anything. None for any other answer.
pub(crate) fn retry_note(tool: &str, applied: &pill_proto::Applied) -> Option<String> {
    use pill_proto::{EventKind, Output, RowKind};
    let made = |kinds: &[EventKind]| applied.events.iter().any(|event| kinds.contains(&event.kind));
    match (tool, &applied.output) {
        ("ask_raise", Output::Raised { ask }) if !made(&[EventKind::AskRaised, EventKind::AskDraftsMerged]) => {
            Some(format!("Matched your identical open ask {} raised moments ago, instead of raising a new one.", ask.id))
        }
        ("job_start", Output::Created { row }) if row.kind == RowKind::Job && !made(&[EventKind::JobAsked]) => {
            Some(format!("Matched your identical job {} started moments ago and still active, instead of starting a new one.", row.id))
        }
        ("wake_set", Output::Created { row }) if row.kind == RowKind::Wake && !made(&[EventKind::WakeSet]) => {
            Some(format!("Matched the identical pending wake {}, instead of setting a new one.", row.id))
        }
        ("board_post" | "board_reply" | "board_post_many", Output::Board { .. }) if !made(&[EventKind::BoardPosted]) => {
            Some("Matched your identical message posted moments ago, instead of posting it again.".to_owned())
        }
        _ => None,
    }
}

/// The note a command's answer carries, and whether it is a retry: a call
/// the record matched to what this thread made a moment ago
/// ([`retry_note`], never one replayed by its key already) says so, and
/// that wins; else what it did says its own ([`answer_note`], a raised
/// ask's point-to-Inbox note). Neither stomps the other.
pub(crate) fn command_note(tool: &str, applied: &pill_proto::Applied) -> Option<(String, bool)> {
    if let Some(note) = retry_note(tool, applied).filter(|_| !applied.replayed) {
        return Some((note, true));
    }
    answer_note(tool, &applied.output).map(|note| (note.to_owned(), false))
}

/// Why a thread's sandbox job was asked first, and of whom, as the record
/// kept it with the ask (`setting.asked`'s `why`): said in the answer, so
/// the thread can start it again another way instead of waiting. None for a
/// job that started, an ask that is held or not open (it reaches nobody),
/// or one with no reason kept (a job in no sandbox).
fn job_asked_note(tool: &str, applied: &pill_proto::Applied) -> Option<String> {
    let pill_proto::Output::Raised { ask } = &applied.output else { return None };
    if tool != "job_start" || ask.state != AskState::Open || ask.held.is_some() {
        return None;
    }
    let why = applied
        .events
        .iter()
        .filter(|event| event.kind == pill_proto::EventKind::SettingAsked && event.detail["ask"] == ask.id.as_str())
        .find_map(|event| event.detail["why"].as_str())?;
    let dest = if ask.for_hive.is_some() { "Hive" } else { "Inbox" };
    Some(format!("Sent to {dest} for approval: {}.", why.trim_end_matches('.')))
}

/// The provider a thread's `sandbox_provider.update` gives the heavy jobs
/// to with no word of how big one may be: what [`larger_jobs_note`] is
/// said of. None for any other call.
fn heavy_jobs_given(command: &str, arguments: &Value) -> Option<pill_proto::SandboxProviderId> {
    if command != "sandbox_provider.update" {
        return None;
    }
    match crate::tool_args::command(command, arguments.clone()) {
        Ok(Command::SandboxProviderUpdate(a)) if a.use_for_heavy_jobs == Some(true) && !a.sets_linux_sizing() => Some(a.provider),
        _ => None,
    }
}

/// The most sizes [`larger_jobs_note`] names.
const LARGER_SIZES_SAID: usize = 8;

/// What a thread that gives a provider the heavy jobs is told of how big
/// one may be there: its max job size as it is, and that the thread may
/// propose a larger one (the owner's to approve). None where the member set
/// a Linux ceiling already, or the provider offers nothing past its own.
fn larger_jobs_note(provider: &pill_proto::SandboxProvider) -> Option<String> {
    let sizing = &provider.sizing;
    if sizing.max_size.is_some() || sizing.max_vcpu.is_some() || sizing.max_ram_gb.is_some() {
        return None;
    }
    let res = provider.effective_resources();
    let (vcpu, ram) = (provider.effective_max_vcpu(), provider.effective_max_ram_gb());
    let mut larger: Vec<_> = res.sizes.iter().filter(|s| vcpu.is_some_and(|now| s.vcpu > now) || ram.is_some_and(|now| s.ram_gb > now)).collect();
    larger.sort_by_key(|s| (s.vcpu, s.ram_gb));
    let mut ways = Vec::new();
    if let Some(largest) = larger.last() {
        // The largest ones, where it names more than are said.
        let names: Vec<String> = larger[larger.len().saturating_sub(LARGER_SIZES_SAID)..].iter().map(|s| format!("`{}`", s.name)).collect();
        ways.push(format!("`max_size` ({}; the largest is {}c/{}G)", names.join(", "), largest.vcpu, largest.ram_gb));
    }
    // A number with no ceiling now is refused until one is set.
    for (most, now, field, unit) in [(res.max_vcpu, vcpu, "max_vcpu", ""), (res.max_ram_gb, ram, "max_ram_gb", " GiB")] {
        if let Some(most) = most.filter(|most| now.is_none_or(|now| *most > now)) {
            ways.push(format!("`{field}` (up to {most}{unit})"));
        }
    }
    if ways.is_empty() {
        return None;
    }
    let name = provider.name.split_whitespace().collect::<Vec<_>>().join(" ").replace('`', "'");
    Some(format!(
        "One heavy job on `{name}` may be at most {} now. If jobs need more, propose {} with `sandbox_provider_update`: the owner approves it in Inbox.",
        provider.max_job_words(),
        ways.join(" or ")
    ))
}

/// Adds `note` to an answer, after the one it has, if any.
fn add_note(answer: &mut Value, note: &str) {
    answer["note"] = match answer["note"].as_str() {
        Some(said) => json!(format!("{said} {note}")),
        None => json!(note),
    };
}

/// `job_start(wait_ms)`'s answer, extended by how its wait ended (`said`,
/// `Ops::wait_job`'s). A retry given back ([`retry_note`], `deduped`) keeps
/// saying so: a still-running `note` follows the retry's, never replaces
/// it.
fn extend_waited(answer: &mut Value, mut said: serde_json::Map<String, Value>, deduped: bool) {
    if deduped {
        if let (Some(retry), Some(Value::String(waited))) = (answer["note"].as_str(), said.get("note")) {
            let both = format!("{retry} {waited}");
            said.insert("note".to_owned(), json!(both));
        }
    }
    if let Some(answer) = answer.as_object_mut() {
        answer.extend(said);
    }
}

/// A call being done: its task, whether a cancel may stop it
/// ([`Tools::stoppable`]), whether it has started doing anything a cancel
/// could cut in half ([`CallStart`]), where its time is going, which of
/// the calls under its key it is, and the turn it was made in and since
/// when ([`Tools::calling`]).
struct InFlight {
    tool: String,
    task: tokio::task::AbortHandle,
    stoppable: bool,
    start: Arc<CallStart>,
    timing: Arc<crate::record::CallTiming>,
    serial: u64,
    /// The turn running when it was made (its `started_seq`), if one was.
    turn: Option<u64>,
    since: std::time::Instant,
}

/// A thread's call on the hub's socket being done ([`Tools::run_for_socket`]):
/// a command or a read from its shell or the CLI, a `board_read` long poll
/// most of all. Kept apart from the node's calls ([`Kept::in_flight`]): it is
/// never an answer to a node's call sent again, and no node cancels it. It
/// only spares its turn from quiet handling ([`Tools::calling`]).
struct SocketFlight {
    thread: ThreadId,
    /// The turn running when it was made (its `started_seq`), if one was.
    turn: Option<u64>,
    since: std::time::Instant,
}

/// Holds a thread's socket call in [`Kept::socket`] while it runs. It is
/// let go when the call finishes or its future is dropped.
struct SocketCall<'a> {
    tools: &'a Tools,
    serial: u64,
}

impl Drop for SocketCall<'_> {
    fn drop(&mut self) {
        self.tools.kept().socket.remove(&self.serial);
    }
}

/// The longest a call of a thread's in flight spares its turn from quiet
/// handling ([`Tools::calling`]): the longest the hub holds one call
/// waiting on purpose (a blocking peer question, [`pill_proto::PEER_CALL_MOST`],
/// and the margin it waits past the record's end of the wait,
/// `PEER_WAIT_MARGIN`), and a minute's headroom for the call's own work
/// around that wait. A call held longer is wedged, not waiting, and the
/// silence past it is the turn's own. Well under the half hour of quiet
/// B79's hung-action stop needs (`HELD_NUDGE_MIN_QUIET_MS`), held to it at
/// compile time in `runner::lifecycle`.
pub const CALLING_MOST: std::time::Duration =
    std::time::Duration::from_millis(pill_proto::PEER_CALL_MOST as u64).saturating_add(PEER_WAIT_MARGIN).saturating_add(CALLING_HEADROOM);

/// What [`CALLING_MOST`] gives a call past the longest wait the hub holds.
const CALLING_HEADROOM: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether `kept` holds a call of `thread`'s made in its turn `turn` (from
/// its node or on the hub's socket), the oldest of them held under `most`.
/// A call made in another turn, or with none running, counts for nothing:
/// it neither spares this turn nor, held long, takes its sparing away.
fn calling_in(kept: &Kept, thread: &ThreadId, turn: u64, most: std::time::Duration) -> bool {
    let node = kept.in_flight.iter().filter(|((caller, _), call)| caller == thread && call.turn == Some(turn)).map(|(_, call)| call.since);
    let socket = kept.socket.values().filter(|call| &call.thread == thread && call.turn == Some(turn)).map(|call| call.since);
    node.chain(socket).min().is_some_and(|oldest| oldest.elapsed() < most)
}

/// Whether a call has started its work (a command sent to the record, a
/// read that writes run, a consult asked), or was cancelled before it did.
/// Until then it waits for its turn, its caller and its arguments checked,
/// and nothing of it is done: a cancel from its node stops it there, a
/// command too ([`Tools::cancel`]). The two race in one step: exactly one
/// of [`CallStart::begin`] and [`CallStart::cancel_unstarted`] wins.
#[derive(Debug, Default)]
pub struct CallStart(std::sync::atomic::AtomicU8);

impl CallStart {
    const QUEUED: u8 = 0;
    const STARTED: u8 = 1;
    const CANCELLED: u8 = 2;

    /// The call is about to do its work: true, and from now on it is let
    /// finish; false if it was cancelled first, and it must do nothing.
    pub fn begin(&self) -> bool {
        use std::sync::atomic::Ordering;
        match self.0.compare_exchange(Self::QUEUED, Self::STARTED, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(now) => now == Self::STARTED,
        }
    }

    /// Its node gave it up: true if it had not started (it never will, and
    /// may be stopped where it stands), false if it had.
    pub fn cancel_unstarted(&self) -> bool {
        use std::sync::atomic::Ordering;
        match self.0.compare_exchange(Self::QUEUED, Self::CANCELLED, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => true,
            Err(now) => now == Self::CANCELLED,
        }
    }

    /// Whether it started its work.
    pub fn started(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire) == Self::STARTED
    }
}

/// Waits for `start` to begin the call's work ([`CallStart::begin`]): at
/// once if it may; never, if its node cancelled it first, for then its
/// task was stopped ([`Tools::cancel`]) and ends at this wait, having done
/// nothing.
async fn begun(start: &CallStart) {
    if !start.begin() {
        std::future::pending::<()>().await;
    }
}

/// Whether `tool` is one of the hub's own (none of the record's reads) that
/// may be stopped where it stands ([`Tools::stoppable`]).
fn stoppable_hub_tool(tool: &str) -> bool {
    // An `op_wait` given up lets go of what it waited on, never stops it.
    tool == TOOL_FIND
        || tool == crate::ops::WAIT
        // The handoffs listed from the hub's own store, and origin's refs:
        // given up, the git asking origin is ended.
        || matches!(tool, crate::git_handoff::LIST | crate::git_handoff::REMOTE_REFS)
        || crate::deliverables::reads(tool)
}

/// Whether a cancel from its node stops a call in flight where it stands:
/// a read that changes nothing always ([`Tools::stoppable`]), anything else
/// only while it has not started its work ([`CallStart`]). A command that
/// started is let finish, so none is left half done and unrecorded.
fn stops_on_cancel(stoppable: bool, start: &CallStart) -> bool {
    stoppable || start.cancel_unstarted()
}

#[derive(Default)]
struct Kept {
    /// The first answer to each call: what it returned, or its error.
    answers: HashMap<(ThreadId, String), KeptAnswer>,
    order: VecDeque<(ThreadId, String)>,
    /// Calls being done now, each with its task and whether a cancel from
    /// the node may stop it ([`Tools::stoppable`]). A repeat of one is
    /// answered by the first.
    in_flight: HashMap<(ThreadId, String), InFlight>,
    /// Threads' calls on the hub's socket being done now, by serial
    /// ([`SocketFlight`]).
    socket: HashMap<u64, SocketFlight>,
}

/// Every tool the hub offers and what it knows of each: what [`Tools`]
/// answers from. Pure: made from the record's commands and reads and the
/// hub's `only` list alone, so the hub makes it only once a thread or a call
/// first asks for it ([`Tools::lazy`]).
pub struct Catalog {
    list: Vec<ToolSpec>,
    /// A tool's name, and the command it is.
    commands: HashMap<String, &'static str>,
    /// A tool's name, and the read it is.
    reads: HashMap<String, &'static str>,
    /// A tool's name, and the schema a call's arguments are read against
    /// ([`argument_schemas`]), as far as that reading looks at it.
    schemas: HashMap<String, crate::tool_args::CoerceSchema>,
    /// The tools a thread in a cloud sandbox is offered beside its tier's
    /// list ([`sandbox_read_tools`]).
    sandbox_list: Vec<ToolSpec>,
    digest: String,
    /// The reads whose arguments name an integration: a call is held to
    /// those the thread is offered, as a command's is.
    integration_reads: HashSet<String>,
    /// The commands whose `id` ([`MADE_ID`]) is an integration's they make
    /// (`connection_make`, `git_account_add`): a new id there is no
    /// integration that is not offered.
    makes: HashSet<String>,
}

/// A [`Catalog`] made when first asked for, then kept for the hub's life: a
/// hub no thread runs on never holds one.
struct LazyCatalog {
    made: std::sync::OnceLock<Catalog>,
    make: Box<dyn Fn() -> Catalog + Send + Sync>,
}

impl LazyCatalog {
    fn new(make: impl Fn() -> Catalog + Send + Sync + 'static) -> LazyCatalog {
        LazyCatalog { made: std::sync::OnceLock::new(), make: Box::new(make) }
    }

    /// One made already.
    fn of(catalog: Catalog) -> LazyCatalog {
        LazyCatalog { made: catalog.into(), make: Box::new(|| unreachable!("it is made already")) }
    }

    /// The catalog, made now if it was not (some 240 ms, once): a worker of
    /// the hub's runtime that makes it, or waits on the one making it, hands
    /// its other tasks on first.
    fn get(&self) -> &Catalog {
        if let Some(made) = self.made.get() {
            return made;
        }
        let made = || self.made.get_or_init(|| (self.make)());
        match tokio::runtime::Handle::try_current().map(|runtime| runtime.runtime_flavor()) {
            Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(made),
            _ => made(),
        }
    }
}

impl Catalog {
    /// Makes the catalog. The record's commands and its reads are each
    /// described once (every schema made from its type, which [`offered`],
    /// [`read_tools`] and [`argument_schemas`] apart pay again each), on
    /// threads of their own, then compacted in chunks across the machine's
    /// cores ([`par_filter_map`]): the same tools, in the same order, as
    /// those make.
    ///
    /// Everything there is to offer: a hub takes out what it does not
    /// ([`Catalog::without_cards`], [`Catalog::without_vault_password`]).
    pub fn build(only: Option<&[String]>) -> Catalog {
        let (registry, all_reads, hub_tools) = std::thread::scope(|scope| {
            let registry = scope.spawn(registry);
            let reads = scope.spawn(pill_proto::reads);
            let hub = hub_tools(only);
            (registry.join().expect("the commands are described"), reads.join().expect("the reads are described"), hub)
        });
        let (offered, read_tools, sandbox_tools) = std::thread::scope(|scope| {
            let offered = scope.spawn(|| offered_from(&registry, only));
            let sandbox = scope.spawn(|| sandbox_read_tools_from(&all_reads));
            let read_tools = read_tools_from(&all_reads, only);
            (offered.join().expect("the commands are offered"), read_tools, sandbox.join().expect("the sandbox reads are offered"))
        });
        let mut schemas = argument_schemas_from(&registry, &all_reads, &offered, &read_tools, &hub_tools);
        schemas.extend(argument_schemas_from(&registry, &all_reads, &[], &sandbox_tools, &[]));
        let mut list: Vec<ToolSpec> = offered.iter().map(|(tool, _)| tool.clone()).collect();
        list.extend(read_tools.iter().map(|(tool, _)| tool.clone()));
        list.extend(hub_tools);
        let commands = offered.iter().map(|(tool, command)| (tool.name.clone(), *command)).collect();
        let reads = read_tools.iter().chain(sandbox_tools.iter()).map(|(tool, read)| (tool.name.clone(), *read)).collect();
        let sandbox_list = sandbox_tools.into_iter().filter(|(_, read)| only.is_none_or(|only| named(only, read))).map(|(tool, _)| tool).collect();
        let digest = digest_of(&list);
        let integration_reads = by_whole_schema(read_tools.iter().map(|(tool, _)| tool), &schemas, names_integrations);
        let makes = by_whole_schema(offered.iter().map(|(tool, _)| tool), &schemas, makes_integration);
        let schemas = schemas.into_iter().map(|(tool, schema)| (tool, crate::tool_args::CoerceSchema::of(&schema))).collect();
        Catalog { list, commands, reads, schemas, sandbox_list, digest, integration_reads, makes }
    }

    /// The tools as a hub that offers no Vault password, and has none on,
    /// lists them (VP-1): `ask_raise`'s `vault_unlock` part and the Vault
    /// password's `mode`s of `secret_intake_link` said nothing of. What a call's
    /// arguments are read against is as it was, so one naming either is
    /// told why it is refused.
    pub fn without_vault_password(mut self) -> Catalog {
        fn unsaid(schema: &mut Value) {
            match schema {
                Value::Object(fields) => {
                    if let Some(Value::Array(words)) = fields.get_mut("enum") {
                        words.retain(|word| word != pill_proto::ask::PartKind::VaultUnlock.as_str());
                    }
                    fields.values_mut().for_each(unsaid);
                }
                Value::Array(items) => items.iter_mut().for_each(unsaid),
                _ => {}
            }
        }
        for tool in &mut self.list {
            without_intake_modes(&mut tool.input, &tool.name, &["vault_unlock", "vault_password_setup"]);
            unsaid(&mut tool.input);
        }
        self.digest = digest_of(&self.list);
        self
    }

    /// The tools as a hub that does not offer live subscriptions
    /// (`integrations::subscriptions::FEATURE`) lists them: none of theirs
    /// seen or found with `tool_find`. A call of one is refused, saying so.
    pub fn without_integration_subscriptions(mut self) -> Catalog {
        self.list.retain(|tool| !crate::integrations::subscriptions::TOOLS.contains(&tool.name.as_str()));
        self.digest = digest_of(&self.list);
        self
    }

    /// The tools of a hub that does not offer agents' vault writes (AVW-1):
    /// `secret_store` is neither listed, found with `tool_find`, nor run.
    pub fn without_agent_vault_writes(mut self) -> Catalog {
        self.list.retain(|tool| tool.name != crate::vault_store::TOOL);
        self.commands.remove(crate::vault_store::TOOL);
        self.schemas.remove(crate::vault_store::TOOL);
        self.digest = digest_of(&self.list);
        self
    }

    /// The tools as a hub that does not offer the composer's prompt
    /// snippets lists them (C12): without [`SNIPPET_TOOLS`], and
    /// `record_rows` naming no `snippets`. What a call's arguments are read
    /// against is as it was, so one naming them is told why it is refused.
    pub fn without_synced_snippets(mut self) -> Catalog {
        fn unsaid(schema: &mut Value) {
            match schema {
                Value::Object(fields) => {
                    if let Some(Value::Array(words)) = fields.get_mut("enum") {
                        words.retain(|word| word != "snippets");
                    }
                    fields.values_mut().for_each(unsaid);
                }
                Value::Array(items) => items.iter_mut().for_each(unsaid),
                _ => {}
            }
        }
        for list in [&mut self.list, &mut self.sandbox_list] {
            list.retain(|tool| !SNIPPET_TOOLS.contains(&tool.name.as_str()));
            for tool in list.iter_mut().filter(|tool| tool.name == RECORD_ROWS) {
                unsaid(&mut tool.input);
            }
        }
        self.digest = digest_of(&self.list);
        self
    }

    /// The catalog without these of the hub's own tools
    /// ([`hub_tools`], [`crate::Config::withheld_tools`]): in no list, found
    /// by no search, and refused when called anyway ([`Tools::dispatch`]).
    pub fn withholding(mut self, names: &[&str]) -> Catalog {
        if names.is_empty() {
            return self;
        }
        self.list.retain(|tool| !names.contains(&tool.name.as_str()));
        self.schemas.retain(|name, _| !names.contains(&name.as_str()));
        self.digest = digest_of(&self.list);
        self
    }

    /// The tools as a hub that offers no secret leases
    /// (`vault_lease::FEATURE`) lists them: `job_start`'s `secret_leases` and
    /// `integration_exec`'s `secret_lease` said nothing of. What a call's
    /// arguments are read against is as it was, so one naming either is told
    /// why it is refused.
    pub fn without_vault_leases(mut self) -> Catalog {
        for (tool, field) in [("job_start", "secret_leases"), (crate::integrations::EXEC_TOOL, "secret_lease")] {
            for spec in self.list.iter_mut().filter(|spec| spec.name == tool) {
                if let Some(properties) = spec.input.get_mut("properties").and_then(Value::as_object_mut) {
                    properties.remove(field);
                }
            }
        }
        self.digest = digest_of(&self.list);
        self
    }

    /// The tools as a hub that does not offer the appearance settings
    /// (`ui_prefs::APPEARANCE_FEATURE`) lists them: `member_set_ui_prefs`
    /// says nothing of `appearance`, so no agent changes what no screen
    /// draws. What a call's arguments are read against is as it was.
    pub fn without_appearance(mut self) -> Catalog {
        for spec in self.list.iter_mut().filter(|spec| spec.name == "member_set_ui_prefs") {
            without_properties(&mut spec.input, &["appearance"]);
            // The definitions it alone used go with it.
            spec.input = compact_schema(std::mem::take(&mut spec.input));
        }
        self.digest = digest_of(&self.list);
        self
    }

    /// The catalog of a hub that does not offer pill.link cards
    /// ([`WayIn::cards_enabled`]): no card tool ([`crate::cards::is_agent_tool`])
    /// is in it, so none is listed, found or known by name, and no other
    /// tool says anything of cards ([`without_cards_said`]).
    pub fn without_cards(mut self) -> Catalog {
        self.list.retain(|tool| !crate::cards::is_agent_tool(&tool.name));
        self.commands.retain(|tool, _| !crate::cards::is_agent_tool(tool));
        self.schemas.retain(|tool, _| !crate::cards::is_agent_tool(tool));
        for tool in &mut self.list {
            without_cards_said(&mut tool.input, &tool.name);
        }
        self.digest = digest_of(&self.list);
        self
    }

    /// Every tool, as a thread on the full surface is listed them.
    pub fn list(&self) -> &[ToolSpec] {
        &self.list
    }

    /// The list's digest.
    pub fn digest(&self) -> &str {
        &self.digest
    }
}

pub struct Tools {
    way: Arc<WayIn>,
    transcripts: Transcripts,
    /// Imported past sessions, which Memory's reads search and open.
    past: Arc<crate::past::Past>,
    /// What writes Memory's answers (`recall.ask`).
    decider: Arc<crate::decisions::Decider>,
    outbox: Outbox,
    /// Every tool offered and what is known of each ([`Tools::catalog`]).
    catalog: LazyCatalog,
    kept: Mutex<Kept>,
    /// The name each thread's last list went to its node under.
    generations: Generations,
    /// The turns waiting on a blocking peer question, which the runner
    /// settles from the record's events.
    peer_waits: Arc<crate::peer_waits::PeerWaits>,
    /// How each kind of thread is listed its tools (`Config::tool_surface`).
    surfaces: crate::config::ToolSurfaces,
    /// The questions put to other models running (`consult_model`), which
    /// the runner ends with their turn or thread.
    consults: Arc<crate::consult::Consults>,
    /// What `op_wait` and `op_cancel` reach (`crate::ops`): the consults,
    /// jobs and peer questions.
    ops: crate::ops::HubOps,
    /// What the questions between threads show in their transcripts,
    /// moved on by the runner and by these calls.
    peer_entries: Arc<crate::peer_entries::PeerEntries>,
    /// The turns calls wait for ([`ToolLimits`]).
    admission: std::sync::RwLock<Admission>,
    /// Calls being done now, a node's and the socket's.
    active: Arc<std::sync::atomic::AtomicUsize>,
    /// Calls waiting for a short call's turn, and for a long poll's.
    waiting_short: Arc<std::sync::atomic::AtomicUsize>,
    waiting_long: Arc<std::sync::atomic::AtomicUsize>,
    /// Which of the calls under one key a call in flight is.
    serials: std::sync::atomic::AtomicU64,
    /// A call slower than this is logged ([`SLOW_CALL_MS`]).
    slow_call_ms: std::sync::atomic::AtomicU64,
    /// How long a read that may be stopped is given ([`read_deadline_for`]).
    read_deadline_ms: std::sync::atomic::AtomicU64,
    /// The longest one blocking `thread_ask_peer` call is held
    /// ([`pill_proto::PEER_CALL_MOST`] unless set lower).
    peer_call_most_ms: std::sync::atomic::AtomicU64,
    /// The longest a call in flight spares its turn from quiet handling
    /// ([`CALLING_MOST`] unless set lower).
    calling_most_ms: std::sync::atomic::AtomicU64,
    /// The last lines logged of slow and given-up calls, for tests.
    call_log: Mutex<VecDeque<String>>,
    /// The calls turned away busy, summed between summary lines.
    busy_log: Mutex<BusyLog>,
    /// The calls of each project check-in turn under way, for its
    /// scorecard: counted here, begun and ended by the runner.
    check_in_turns: Arc<crate::check_in_turns::CheckInTurns>,
    /// Deliverables co-edited by agents, and the wakes a person's edits
    /// send (`crate::deliverables`).
    deliverables: Arc<crate::deliverables::Deliverables>,
}

impl Tools {
    /// The way in these tools run through: the record, the transcripts,
    /// the files and where the hub keeps them.
    pub(crate) fn way(&self) -> &Arc<WayIn> {
        &self.way
    }

    /// The catalog this hub's agents see: the built-ins and the owner's
    /// approved plugins, and whether it offers the staged ones.
    pub(crate) fn agents_catalog(&self) -> crate::integrations::AgentsCatalog {
        crate::integrations::AgentsCatalog { known: self.way.custom_plugins.for_agents(), dev_clis: self.way.offers_feature(crate::integrations::DEV_CLIS_SIGN_IN) }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        way: Arc<WayIn>,
        transcripts: Transcripts,
        outbox: Outbox,
        past: Arc<crate::past::Past>,
        decider: Arc<crate::decisions::Decider>,
        only: Option<&[String]>,
        surfaces: crate::config::ToolSurfaces,
    ) -> Arc<Tools> {
        Self::with_catalog(way, transcripts, outbox, past, decider, Catalog::build(only), surfaces)
    }

    /// [`Tools::new`] with its [`Catalog`] made already.
    #[allow(clippy::too_many_arguments)]
    pub fn with_catalog(
        way: Arc<WayIn>,
        transcripts: Transcripts,
        outbox: Outbox,
        past: Arc<crate::past::Past>,
        decider: Arc<crate::decisions::Decider>,
        catalog: Catalog,
        surfaces: crate::config::ToolSurfaces,
    ) -> Arc<Tools> {
        let catalog = if way.cards_enabled() { catalog } else { catalog.without_cards() };
        Self::with(way, transcripts, outbox, past, decider, LazyCatalog::of(catalog), surfaces)
    }

    /// [`Tools::new`] with its [`Catalog`] made by `make` when first asked
    /// for: what the hub's start gives ([`crate::Hub::start`]), as making it
    /// is the costliest part of a start and keeping it a fair part of an
    /// idle hub's memory.
    #[allow(clippy::too_many_arguments)]
    pub fn lazy(
        way: Arc<WayIn>,
        transcripts: Transcripts,
        outbox: Outbox,
        past: Arc<crate::past::Past>,
        decider: Arc<crate::decisions::Decider>,
        make: impl Fn() -> Catalog + Send + Sync + 'static,
        surfaces: crate::config::ToolSurfaces,
    ) -> Arc<Tools> {
        let cards = way.cards_enabled();
        let catalog = LazyCatalog::new(move || if cards { make() } else { make().without_cards() });
        Self::with(way, transcripts, outbox, past, decider, catalog, surfaces)
    }

    #[allow(clippy::too_many_arguments)]
    fn with(
        way: Arc<WayIn>,
        transcripts: Transcripts,
        outbox: Outbox,
        past: Arc<crate::past::Past>,
        decider: Arc<crate::decisions::Decider>,
        catalog: LazyCatalog,
        surfaces: crate::config::ToolSurfaces,
    ) -> Arc<Tools> {
        let consults: Arc<crate::consult::Consults> = Arc::default();
        let peer_waits: Arc<crate::peer_waits::PeerWaits> = Arc::default();
        let ops = crate::ops::HubOps::wired(consults.clone(), way.clone(), peer_waits.clone(), transcripts.clone());
        let deliverables = crate::deliverables::Deliverables::new(Arc::new(crate::deliverables::HubByteSource::new(Arc::downgrade(&way))), Arc::new(crate::deliverables::NoLeases));
        Arc::new(Tools {
            way,
            transcripts,
            past,
            decider,
            outbox,
            catalog,
            kept: Mutex::new(Kept::default()),
            generations: Generations::new(),
            peer_waits,
            ops,
            consults,
            peer_entries: Arc::default(),
            surfaces,
            admission: std::sync::RwLock::new(Admission::of(ToolLimits::from_env())),
            active: Arc::default(),
            waiting_short: Arc::default(),
            waiting_long: Arc::default(),
            serials: std::sync::atomic::AtomicU64::new(0),
            slow_call_ms: std::sync::atomic::AtomicU64::new(SLOW_CALL_MS),
            read_deadline_ms: std::sync::atomic::AtomicU64::new(DEFAULT_HUB_READ_DEADLINE.as_millis() as u64),
            peer_call_most_ms: std::sync::atomic::AtomicU64::new(pill_proto::PEER_CALL_MOST as u64),
            calling_most_ms: std::sync::atomic::AtomicU64::new(CALLING_MOST.as_millis() as u64),
            call_log: Mutex::new(VecDeque::new()),
            busy_log: Mutex::new(BusyLog::default()),
            check_in_turns: Arc::default(),
            deliverables,
        })
    }

    /// Every tool offered and what is known of each, made now if nothing
    /// asked before.
    fn catalog(&self) -> &Catalog {
        self.catalog.get()
    }

    /// Whether anything asked for the catalog yet ([`Tools::lazy`]).
    #[doc(hidden)]
    pub fn catalog_is_made(&self) -> bool {
        self.catalog.made.get().is_some()
    }

    /// Deliverables co-edited by agents: where their bytes are read and
    /// whose edit leases are looked up, swappable
    /// (`Deliverables::set_byte_source`, `set_lease_lookup`).
    pub fn deliverables(&self) -> &Arc<crate::deliverables::Deliverables> {
        &self.deliverables
    }

    /// One call of any tool this hub offers, by a thread, as its node's
    /// call is done (checked against what the thread may call, admitted,
    /// recorded): its answer, or its error. `call` names it, so the same
    /// call sent again is done once. For tests: it does not check that a
    /// node holds the thread, as a node's own call is.
    #[doc(hidden)]
    pub async fn call_as_thread(&self, thread: &ThreadId, call: &str, tool: &str, arguments: Value) -> (String, Option<String>) {
        let frame = ToolCallFrame { call: call.to_owned(), thread: thread.clone(), tool: tool.to_owned(), arguments, at: self.way.clock.now() };
        // A `tool_run` call is the tool it names, as a node's is (one of
        // today's, which reads every shape).
        let (frame, via) = unwrapped(frame, &|name: &str| self.known_tool(name), &|name: &str| name != TOOL_FIND && self.stoppable(name), NodeReads::EveryShape);
        let Ran { content, error, .. } = Box::pin(self.timed_run(&frame, &via, Arc::new(crate::record::CallTiming::new()), &CallStart::default())).await;
        (content, error)
    }

    /// The sandbox job queue in one line, as a project's check-in hears it
    /// ([`crate::placement::QueueDigest::line`]): None while the hub runs
    /// no sandbox jobs.
    pub async fn sandbox_queue_line(&self) -> Option<String> {
        let jobs = self.way.files.get().and_then(|files| files.jobs()).cloned()?;
        Some(jobs.sandbox_queue_digest().await?.line())
    }

    /// What a project's periodic check-in hears of its token use
    /// ([`crate::usage::Requests::project_token_signal`]), read off the
    /// async workers: the hub's usage store, gateway or none.
    pub async fn project_token_signal(&self, project: &pill_proto::ProjectId, now: pill_proto::Millis) -> Option<String> {
        let (usage, project) = (self.way.usage.clone(), project.clone());
        tokio::task::spawn_blocking(move || usage.project_token_signal(&project, now)).await.ok().flatten()
    }

    /// The calls of each project check-in turn under way
    /// ([`crate::check_in_turns`]).
    pub fn check_in_turns(&self) -> &Arc<crate::check_in_turns::CheckInTurns> {
        &self.check_in_turns
    }

    /// Whether a thread may use Memory: it is offered `recall_ask` or
    /// `recall_search` (a contact's conversation only when its contact
    /// reads memory). The record says the rest (memory off for its
    /// project).
    pub async fn offers_recall(&self, thread: &ThreadId) -> bool {
        self.offers_recall_to(&self.caller_of(thread).await)
    }

    /// [`Tools::offers_recall`] for a caller read already, as the runner
    /// reads it with the rest of a turn's start.
    pub fn offers_recall_to(&self, caller: &AssistantCaller) -> bool {
        ["recall_ask", "recall_search"].iter().any(|tool| self.catalog().reads.contains_key(*tool) && allowed(tool, caller))
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A name for the list as it is: a thread's node is sent the list again
    /// only when this is not the one it has.
    pub fn digest(&self) -> &str {
        &self.catalog().digest
    }

    /// How many tools a thread is offered, and their size as they are sent.
    pub fn size(&self) -> (usize, usize) {
        (self.catalog().list.len(), serde_json::to_vec(&self.catalog().list).map(|bytes| bytes.len()).unwrap_or(0))
    }

    /// The frame that gives a thread its tools. It takes the place of any
    /// list sent before. Never sent as it is (its names are read): it names
    /// no new generation.
    pub fn order(&self, thread: &ThreadId) -> HubFrame {
        let name = self.peek_of(thread, &self.catalog().digest).unwrap_or_else(|| self.catalog().digest.clone());
        HubFrame::Tools(ToolsOrder { id: tools_order_id(thread, &name), thread: thread.clone(), tools: self.catalog().list.clone() })
    }

    /// What a thread is offered of the integrations, as the record has it
    /// now. None when the thread is not in the record or it could not be
    /// read.
    pub async fn offers(&self, thread: &ThreadId) -> Option<ThreadOffers> {
        let id = thread.clone();
        match self.way.record.read(move |store| crate::scope::read(store, &id)).await {
            Ok(offers) => offers,
            Err(err) => {
                eprintln!("pill-hub: what thread {thread} is offered could not be read: {err}");
                None
            }
        }
    }

    /// The frame that gives a thread its tools, as they are for it: those
    /// its caller and its channels allow, the same for every thread of
    /// that caller and channels, whatever integrations it is offered (an
    /// id names no integration's offer in any schema, so a new connection
    /// or a choice made changes no thread's list, and no list a model
    /// caches), but for the two it is listed while it may run any
    /// command-line one ([`CLI_INTEGRATIONS_LISTED`]). With the list's name, which the thread's node is sent
    /// again only when it changes. Making a list never raises an ask.
    ///
    /// The name is the list's digest and the generation it was first sent
    /// under ([`Generations`]), and the order's id ends with it: the node
    /// answers the same order again from what it noted, so a list changed
    /// back to one sent before (A, then B, then A) goes under a new name,
    /// never under the first A's id, which the node would answer as done
    /// while it kept B. The same list asked for again keeps its name, and
    /// its order its id.
    pub async fn order_for(&self, thread: &ThreadId) -> (String, HubFrame) {
        let (digest, list) = self.raw_list_for(thread).await;
        let name = self.name_of(thread, &digest);
        let order = HubFrame::Tools(ToolsOrder { id: tools_order_id(thread, &name), thread: thread.clone(), tools: list });
        (name, order)
    }

    /// The name `thread`'s list with `digest` goes under. A thread not yet
    /// named since the hub started keeps the name its node was last said to
    /// hold, when that is a generation of this list: a restart sends nothing
    /// again. A bare digest from an older hub is not kept.
    fn name_of(&self, thread: &ThreadId, digest: &str) -> String {
        self.generations.name(thread, digest, || self.held_by_node(thread))
    }

    /// The name `thread`'s list with `digest` already goes under, if it has
    /// one ([`Tools::name_of`] without naming anything).
    fn peek_of(&self, thread: &ThreadId, digest: &str) -> Option<String> {
        self.generations.peek(thread, digest, || self.held_by_node(thread))
    }

    /// The thread's node did not take the list sent under `name`: the name
    /// is never used again, so the list goes again under a new one, not as
    /// the order the node noted as failed and would answer from that note.
    /// A name the thread no longer goes under (a newer list was named since)
    /// is left as it is.
    pub fn not_taken(&self, thread: &ThreadId, name: &str) {
        self.generations.spend(thread, name);
    }

    /// The name of the list the thread's node was last said to hold.
    fn held_by_node(&self, thread: &ThreadId) -> Option<String> {
        self.transcripts.view(thread).map(|view| view.tools)
    }

    /// A thread's list as it is now, with its name: the one its order goes
    /// under ([`Tools::order_for`]), or the bare digest while it has none.
    /// Nobody is asked anything, and no name is made.
    pub async fn list_for(&self, thread: &ThreadId) -> (String, Vec<ToolSpec>) {
        let (digest, list) = self.raw_list_for(thread).await;
        let name = self.peek_of(thread, &digest).unwrap_or(digest);
        (name, list)
    }

    /// A thread's list as it is now, with its digest: a function of its
    /// caller, what its channels do and whether it may run any command-line
    /// integration ([`CLI_INTEGRATIONS_LISTED`]), never of which: the same
    /// from the first it may run to the last, whatever is connected, checked
    /// or removed between. The same as its turn is placed too
    /// (`integrations::effective_runtime_for_opening`), save for a thread
    /// with no target and no place that names its machine: where it runs is
    /// not known until its first turn is placed, and that turn's opening is
    /// made before then and this list after, so the two may be listed a turn
    /// before the opening names what they run.
    async fn raw_list_for(&self, thread: &ThreadId) -> (String, Vec<ToolSpec>) {
        // Read once for the whole list, on the record's short readers
        // ([`list_facts`]: every read by key, its line and the small channel,
        // plugin and integration tables): every turn's start asks for it, and
        // never waits behind the long reads of the shared queue.
        let (id, plugins, now) = (thread.clone(), self.agents_catalog(), self.way.clock.now());
        let facts = self.way.record.read_fast(move |store| Ok(list_facts(store, &id, &plugins, now))).await.unwrap_or_else(|_| ListFacts::unread());
        let facts = ListFacts { caller: facts.caller.on_hub(self.way.cards_enabled()), ..facts };
        let mut held = self.held_to_caller(&facts.caller, facts.flags, facts.actions);
        if facts.reads_only {
            held.retain(|tool| !held_from_reader(&tool.name));
        }
        if facts.in_vm {
            held = held_to_vm(held);
        }
        if facts.kept_from_skills {
            held.retain(|tool| !SKILLS_TOOLS.contains(&tool.name.as_str()));
        }
        let list = listed_for_as(held, &facts.caller, self.surface_of(&facts.caller), &self.listing_for(thread, &facts.caller, facts.flags, facts.has_usable_cli));
        (digest_of(&list), list)
    }

    /// What a thread is listed under the tiered surface ([`split_as`]): a
    /// Hive Review of the wiki its own lean core ([`Listing::wiki_review`]),
    /// any other thread its tier's; beside it a workspace routine's run's
    /// ([`promoted`]); a project's Hive check-in's, [`CHECK_IN_LISTED`]; for
    /// a thread that may run a command-line integration (`has_usable_cli`),
    /// [`CLI_INTEGRATIONS_LISTED`]; and
    /// for a thread in a cloud sandbox, its preview link, how it shows what
    /// it serves. Any other thread finds it (and any finds `sandbox_destroy`
    /// and `sandbox_preview_revoke`) with
    /// [`TOOL_FIND`], for a sandbox its job kept. Only what it is held is
    /// ever listed.
    fn listing_for(&self, thread: &ThreadId, caller: &AssistantCaller, flags: ThreadFlags, has_usable_cli: bool) -> Listing {
        let in_sandbox = self.transcripts.view(thread).is_some_and(|view| view.link.is_some());
        let mut listing = if flags.wiki_review { Listing::wiki_review(in_sandbox) } else { Listing::default() };
        listing.promoted.extend(promoted(flags.routine));
        if flags.check_in {
            listing.promoted.extend(CHECK_IN_LISTED);
        }
        if has_usable_cli && !flags.wiki_review {
            listing.promoted.extend(CLI_INTEGRATIONS_LISTED);
            listing.omitted = cli_omitted(caller, flags.check_in);
        }
        if in_sandbox && !flags.wiki_review {
            listing.promoted.push(SANDBOX_PREVIEW);
            // Its files are on other machines: read, browsed and searched
            // there as at once as on its own disk, never found first.
            listing.promoted.extend(SANDBOX_FILES_LISTED);
        }
        listing
    }

    /// Whether a thread is listed [`CLI_INTEGRATIONS_LISTED`]
    /// ([`has_usable_cli`]), by its caller and flags as read already, from
    /// one read. Unread: no.
    async fn runs_a_cli(&self, thread: &ThreadId, caller: &AssistantCaller, flags: ThreadFlags) -> bool {
        let (id, caller, plugins, now) = (thread.clone(), caller.clone(), self.agents_catalog(), self.way.clock.now());
        let read = self.way.record.read_fast(move |store| {
            let row = store.find::<pill_proto::Thread>(id.as_str())?;
            Ok(has_usable_cli(store, row.as_ref(), &caller, flags, &plugins, now))
        });
        read.await.unwrap_or(false)
    }

    /// Whether a thread is a workspace routine's run (or under one) and
    /// whether it is a Hive Review of the wiki ([`thread_flags`]), from one
    /// read of its row. Unread: neither (the record still refuses what it
    /// may not send, and it finds what it is not listed).
    async fn thread_flags(&self, thread: &ThreadId) -> ThreadFlags {
        let id = thread.clone();
        self.way.record.read_fast(move |store| thread_flags(store, &id)).await.unwrap_or_default()
    }

    /// Every tool a thread may call: the hub's, held to its caller and to
    /// what its channels do, for a workspace routine's run (`flags.routine`,
    /// [`Tools::thread_flags`]) to no channel tool, its channels not
    /// read at all, and for a Hive Review of the wiki (`flags.wiki_review`)
    /// to nothing of [`WIKI_REVIEW_HELD`]. What it is listed is this, or
    /// under the tiered surface its advertised part ([`listed_for`]).
    async fn held_for(&self, thread: &ThreadId, caller: &AssistantCaller, flags: ThreadFlags) -> Vec<ToolSpec> {
        // What its row says of its list, in one read on the short readers
        // ([`held_facts_of`], #52771). Unread: the narrowest list.
        let (id, who) = (thread.clone(), caller.clone());
        let facts = self
            .way
            .record
            .read_fast(move |store| {
                let row = store.find::<pill_proto::Thread>(id.as_str())?;
                Ok(held_facts_of(store, row.as_ref(), &who, Some(flags)))
            })
            .await
            .unwrap_or_else(|_| HeldFacts::unread(flags));
        self.held_with(caller, facts)
    }

    /// [`Tools::held_for`], from its facts as read.
    fn held_with(&self, caller: &AssistantCaller, facts: HeldFacts) -> Vec<ToolSpec> {
        let mut list = self.held_to_caller(caller, facts.flags, facts.actions);
        // A thread that only reads is never offered what writes a
        // deliverable ([`held_from_reader`]). Unread: held from it too.
        if facts.reads_only {
            list.retain(|tool| !held_from_reader(&tool.name));
        }
        // Nor is one in an Isolated VM what reaches a machine outside it.
        if facts.in_vm {
            list = held_to_vm(list);
        }
        // The skills the hub keeps: never offered to a thread held back
        // from them ([`kept_from_skills`]).
        if facts.kept_from_skills {
            list.retain(|tool| !SKILLS_TOOLS.contains(&tool.name.as_str()));
        }
        list
    }

    /// The hub's tools held to `caller` and to what its channels do
    /// (`actions`; none for a workspace routine's run, `flags.routine`,
    /// which is held to no channel tool), for a Hive Review of the wiki
    /// (`flags.wiki_review`) to nothing of [`WIKI_REVIEW_HELD`], with a
    /// sandbox's own tools for any caller but a contact's:
    /// [`Tools::held_for`] before what only a thread's lineage says
    /// (whether it only reads, or is kept from skills).
    fn held_to_caller(&self, caller: &AssistantCaller, flags: ThreadFlags, actions: ChannelActions) -> Vec<ToolSpec> {
        let held = held_to(self.catalog().list.clone(), caller);
        let mut list = if flags.routine { held_to_workspace_routine(held_to_channels(held, ChannelActions::default())) } else { held_to_channels(held, actions) };
        if flags.wiki_review {
            list = held_to_wiki_review(list);
        }
        // Folder access, only where the app draws it: else a yes would
        // leave a setting with no screen to change it back on.
        if !self.way.offers_feature(FOLDER_ACCESS_FEATURE) {
            list.retain(|tool| !FOLDER_ACCESS_TOOLS.contains(&tool.name.as_str()));
        }
        // A sandbox's own tools are offered to every thread whatever its
        // tier, never to a contact's.
        if offers_sandbox_reads(caller) {
            list.extend(self.catalog().sandbox_list.iter().cloned());
        }
        list
    }

    /// Whether a thread is kept from the skills the hub keeps, as the
    /// record has it now ([`kept_from_skills`]). Unread,
    /// or no longer there: it is.
    async fn kept_from_skills(&self, thread: &ThreadId) -> bool {
        let id = thread.clone();
        self.way
            .record
            .read_fast(move |store| match store.find::<pill_proto::Thread>(id.as_str())? {
                Some(row) => kept_from_skills(store, &row),
                None => Ok(true),
            })
            .await
            .unwrap_or(true)
    }

    /// Whether a thread only reads, as the record has it now
    /// (`runner::reads_only_of`). Unread, or no longer there: it does.
    async fn reads_only(&self, thread: &ThreadId) -> bool {
        let id = thread.clone();
        self.way
            .record
            .read_fast(move |store| match store.find::<pill_proto::Thread>(id.as_str())? {
                Some(row) => crate::runner::reads_only_of(store, &row),
                None => Ok(true),
            })
            .await
            .unwrap_or(true)
    }

    /// How a caller is listed its tools on this hub.
    pub fn surface_of(&self, caller: &AssistantCaller) -> crate::config::ToolSurface {
        surface_for(&self.surfaces, caller)
    }

    /// How each kind of thread is listed its tools on this hub.
    pub fn surfaces(&self) -> crate::config::ToolSurfaces {
        self.surfaces
    }

    /// Whether the hub offers a Vault password, or has one on (VP-1): what
    /// its threads are told of it hangs on this alone.
    pub(crate) fn vault_password(&self) -> bool {
        crate::vault_unlock::offered(&self.way.places.config, &self.way.keys)
    }

    /// Whether the vault holds anything a thread could be told of
    /// ([`crate::way_in::vault_in_use`]).
    pub(crate) fn vault_in_use(&self) -> bool {
        crate::way_in::vault_in_use(&self.way.keys)
    }

    /// What a thread's channels do beyond words. Unread: nothing more.
    async fn channel_actions_of(&self, thread: &ThreadId, caller: &AssistantCaller) -> ChannelActions {
        let (id, caller) = (thread.clone(), caller.clone());
        self.way.record.read_fast(move |store| channel_actions(store, &id, &caller)).await.unwrap_or_default()
    }

    /// Who a thread is to the Assistant: what its tools are held to.
    async fn caller_of(&self, thread: &ThreadId) -> AssistantCaller {
        let id = thread.clone();
        // Unread: the narrowest list, never the widest.
        self.way.record.read_fast(move |store| caller_in(store, &id)).await.unwrap_or_else(|_| AssistantCaller::Contact(ContactCaller::default())).on_hub(self.way.cards_enabled())
    }

    /// What the hub does with the asks about integrations once it is up:
    /// an older hub's, kept in its folder, moved into the record
    /// ([`Tools::move_old_asks`]); then every ask the hub itself raised on
    /// a thread about which integration it uses, still open, withdrawn
    /// ([`Tools::withdraw_integration_asks`]).
    pub async fn settle_integration_asks(&self, old: std::path::PathBuf) {
        self.move_old_asks(old).await;
        self.withdraw_integration_asks().await;
    }

    /// Withdraws every ask still open that a hub raised on its own about
    /// which of several integrations of one kind a thread uses
    /// ([`crate::scope::hub_integration_ask`]). Nobody is asked that by
    /// the hub any more: a thread is offered all of them until the member
    /// chooses. Run at every start, and safe to: each ask is withdrawn
    /// under an id of its own, and one answered or withdrawn meanwhile is
    /// left as it is. No other ask is touched.
    pub async fn withdraw_integration_asks(&self) -> usize {
        let open = match self.way.record.read(|store| store.open_asks()).await {
            Ok(open) => open,
            Err(why) => {
                eprintln!("pill-hub: the open asks about integrations were not read: {why}");
                return 0;
            }
        };
        let mut withdrawn = 0;
        for ask in open.into_iter().filter(crate::scope::hub_integration_ask) {
            let withdraw = Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.id.clone(), note: "automatic per-thread integration asks retired".into() });
            match self.way.record.hub(format!("retire-integration-ask:{}", ask.id), withdraw).await {
                Ok(_) => withdrawn += 1,
                // Answered or withdrawn since it was read: nothing to do.
                Err(Rejected::Conflict { .. }) => {}
                Err(why) => eprintln!("pill-hub: ask {} about thread {:?}'s integration was not withdrawn: {why}", ask.id, ask.thread),
            }
        }
        if withdrawn > 0 {
            eprintln!("pill-hub: withdrew {withdrawn} open ask(s) about which integration a thread uses");
        }
        withdrawn
    }

    /// The asks an older hub kept in its folder (`integration-asks.json`),
    /// moved into the record once: a member's answer becomes the thread's
    /// choice, chosen as he chose; an ask never answered is withdrawn, and
    /// nobody is asked again. The file is removed once every one is moved;
    /// otherwise it is read again next start.
    pub async fn move_old_asks(&self, path: std::path::PathBuf) {
        let old = match crate::scope::old_asks(&path) {
            Ok(Some(old)) => old,
            Ok(None) => return,
            Err(why) => {
                eprintln!("pill-hub: {} could not be read ({why}): it is left as it is", path.display());
                return;
            }
        };
        let mut moved = true;
        for (thread, ask) in old {
            let (id, of) = (thread.clone(), ask.clone());
            let read = self.way.record.read(move |store| Ok((crate::scope::read(store, &id)?, store.find::<Ask>(of.as_str())?))).await;
            let (offers, old_ask) = match read {
                Ok(read) => read,
                Err(why) => {
                    eprintln!("pill-hub: thread {thread}'s old ask was not read: {why}");
                    moved = false;
                    continue;
                }
            };
            let (Some(offers), Some(old_ask)) = (offers, old_ask) else { continue };
            let answer = old_ask.parts.iter().find(|part| part.id == crate::scope::WHICH).and_then(|part| part.answer.as_ref());
            let Some(chosen) = crate::scope::chosen_in(&old_ask) else {
                if old_ask.state == AskState::Open {
                    let withdraw = Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "automatic per-thread integration asks retired".into() });
                    match self.way.record.hub(format!("integration-ask-moved:{ask}"), withdraw).await {
                        // Answered or withdrawn since it was read: nothing to do.
                        Ok(_) | Err(Rejected::Conflict { .. }) => {}
                        Err(why) => {
                            eprintln!("pill-hub: thread {thread}'s old ask was not withdrawn: {why}");
                            moved = false;
                        }
                    }
                }
                continue;
            };
            // Chosen already in the record, or no longer a choice: nothing.
            let Some(level) = offers.level.iter().find(|level| level.ids.contains(&chosen)) else { continue };
            let Some(integration) = level.among.iter().find(|integration| integration.id() == chosen).cloned() else { continue };
            // He chose it: the choice is his, as he made it. The record
            // takes it among the ones level for the thread now, with no ask.
            let Some(member) = answer.and_then(|answer| answer.by.clone()) else { continue };
            let choose = IntegrationChoose { thread: thread.clone(), kind: level.kind.clone(), integration };
            let args = serde_json::to_value(&choose).unwrap_or_default();
            if let Err(why) = self.way.send(Actor::Member { member }, Some(format!("integration-choice-moved:{ask}")), "thread.integration_choose", args, Vec::new()).await {
                eprintln!("pill-hub: thread {thread}'s old choice was not moved: {why}");
                moved = false;
            }
        }
        if moved {
            if let Err(why) = std::fs::remove_file(&path) {
                eprintln!("pill-hub: {} was not removed: {why}", path.display());
            }
        }
    }

    /// A node sent a call. It is done on a task of its own: a command may
    /// wait on a node, and no other frame of this node waits behind it. The
    /// task is kept by the call until it ends, so a cancel from the node
    /// ([`Tools::cancel`]) stops it.
    pub fn call(self: &Arc<Self>, node: NodeId, frame: ToolCallFrame) {
        // Only the node that holds a thread calls for it. Its view is read
        // once, for this and for the turn it runs now.
        let view = self.transcripts.view(&frame.thread);
        if view.as_ref().and_then(|view| view.runner()).as_ref() != Some(&node) {
            self.result(&node, &frame, String::new(), Some("that thread does not live on this node".into()));
            return;
        }
        let turn = view.filter(|view| view.turn_open).map(|view| view.started_seq);
        // Whether its node reads every `tool_run` shape ([`unwrapped`]):
        // read before `kept` is taken, so the nodes' locks are never taken
        // under it.
        let node_reads = match self.way.places.nodes.get() {
            Some(nodes) if nodes.says_now(&node, pill_proto::wire::TOOL_RUN_SHAPES_FEATURE) => NodeReads::EveryShape,
            _ => NodeReads::Canonical,
        };
        // Whether its node shows a picture beside the text
        // ([`TOOL_RESULT_IMAGES_FEATURE`]): read here, as above.
        let takes_images = self.way.places.nodes.get().is_some_and(|nodes| nodes.says_now(&node, TOOL_RESULT_IMAGES_FEATURE));
        // Nor is the catalog made under it, should this call be the first to ask.
        self.catalog();
        let key = (frame.thread.clone(), frame.call.clone());
        let mut kept = self.kept();
        if let Some((content, error, images)) = kept.answers.get(&key).cloned() {
            drop(kept);
            self.result_with(&node, &frame, content, error, images);
            return;
        }
        // Being done: its answer goes to the node when it is.
        if kept.in_flight.contains_key(&key) {
            return;
        }
        // A `tool_run` call is the call of the tool it names from here on:
        // stopped, kept, logged and recorded as that tool's. Held to the
        // canonical shape where the node reads no other ([`held_back`]).
        let (frame, via) = unwrapped(frame, &|name: &str| self.known_tool(name), &|name: &str| name != TOOL_FIND && self.stoppable(name), node_reads);
        let stoppable = self.stoppable(&frame.tool);
        let tool_of_call = frame.tool.clone();
        let tools = self.clone();
        let timing = Arc::new(crate::record::CallTiming::new());
        let start = Arc::new(CallStart::default());
        let serial = self.serials.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Spawned with the lock held: a cancel read next finds it kept.
        let task = tokio::spawn({
            let (timing, start) = (timing.clone(), start.clone());
            async move { tools.answer(node, frame, via, takes_images, timing, start, serial).await }
        });
        kept.in_flight.insert(key, InFlight { tool: tool_of_call, task: task.abort_handle(), stoppable, start, timing, serial, turn, since: std::time::Instant::now() });
    }

    /// The limits calls are let in by from now on. Calls let in already
    /// keep their turns.
    pub fn set_limits(&self, limits: ToolLimits) {
        *self.admission.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Admission::of(limits);
    }

    /// The limits calls are let in by.
    pub fn limits(&self) -> ToolLimits {
        self.admission.read().unwrap_or_else(std::sync::PoisonError::into_inner).limits
    }

    /// A call slower than `ms` is logged from now on.
    pub fn set_slow_call_ms(&self, ms: u64) {
        self.slow_call_ms.store(ms, std::sync::atomic::Ordering::Relaxed);
    }

    /// How long a read that may be stopped is given from now on.
    pub fn set_read_deadline(&self, deadline: std::time::Duration) {
        self.read_deadline_ms.store(u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX).max(1), std::sync::atomic::Ordering::Relaxed);
    }

    /// Holds one blocking `thread_ask_peer` call at most `ms` (at least
    /// 1 ms, never more than [`pill_proto::PEER_CALL_MOST`]).
    pub fn set_peer_call_most(&self, ms: u64) {
        self.peer_call_most_ms.store(ms.clamp(1, pill_proto::PEER_CALL_MOST as u64), std::sync::atomic::Ordering::Relaxed);
    }

    /// Spares a turn from quiet handling for a call in flight at most `ms`
    /// (at least 1 ms, never more than [`CALLING_MOST`]).
    pub fn set_calling_most(&self, ms: u64) {
        self.calling_most_ms.store(ms.clamp(1, CALLING_MOST.as_millis() as u64), std::sync::atomic::Ordering::Relaxed);
    }

    /// The longest a call in flight spares its turn from quiet handling, in
    /// ms ([`Tools::set_calling_most`]).
    pub fn calling_most_ms(&self) -> u64 {
        self.calling_most_ms.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn peer_call_most(&self) -> pill_proto::Millis {
        self.peer_call_most_ms.load(std::sync::atomic::Ordering::Relaxed) as pill_proto::Millis
    }

    fn read_deadline(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.read_deadline_ms.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// How many calls are being done now, a node's and the socket's.
    pub fn active_calls(&self) -> usize {
        self.active.load(std::sync::atomic::Ordering::Acquire)
    }

    /// The last lines logged of slow calls and of calls given up on.
    #[doc(hidden)]
    pub fn call_log_for_tests(&self) -> Vec<String> {
        self.call_log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().cloned().collect()
    }

    /// Logs `line` (to the hub's log, its standard error) and keeps it.
    fn log_call(&self, line: String) {
        eprintln!("{line}");
        let mut log = self.call_log.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        log.push_back(line);
        while log.len() > CALL_LOG_KEPT {
            log.pop_front();
        }
    }

    /// Notes a call turned away busy: a summary line is logged at most once
    /// every [`BUSY_LOG_EVERY`], with the calls turned away in between.
    fn busy_logged(&self, tool: &str, busy: &Busy) {
        let line = self.busy_log.lock().unwrap_or_else(std::sync::PoisonError::into_inner).note(tool, busy, std::time::Instant::now());
        if let Some(line) = line {
            self.log_call(line);
        }
    }

    /// Where a call being done stands now: tests alone.
    #[doc(hidden)]
    pub fn in_flight_times_for_tests(&self, thread: &ThreadId, call: &str) -> Option<crate::record::CallTimes> {
        self.kept().in_flight.get(&(thread.clone(), call.to_owned())).map(|call| call.timing.times())
    }

    /// Waits for a call's turn: a short call's or a long poll's, the
    /// record's queues not full. Busy ([`busy_error`]) when they are, or
    /// when no turn comes within the limits' `acquire_timeout`.
    async fn admit(&self, tool: &str, long: bool) -> Result<tokio::sync::OwnedSemaphorePermit, Busy> {
        let (limits, turns) = {
            let admission = self.admission.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            (admission.limits, if long { admission.long.clone() } else { admission.short.clone() })
        };
        let in_flight = self.active_calls();
        let fast_read_queue = self.way.record.fast_read_queue_depth();
        // Every call reads the record first (who its thread is): a full
        // queue of reads turns every call away; a full queue of commands,
        // every command. `tool_find` reads on the short readers alone
        // (its thread and its list, in one read: [`caller_if_it_may_call`]), never
        // the shared ones: only a full queue of those turns it away
        // (#52771), never long reads filling the shared queue.
        let reads = if tool == TOOL_FIND { fast_read_queue } else { self.way.record.read_queue_depth() };
        if reads >= limits.max_read_queue {
            return Err(Busy { reason: BusyReason::ReadQueue, pressure: reads, cap: limits.max_read_queue, in_flight, queue_depth: reads, fast_read_queue });
        }
        if self.catalog().commands.contains_key(tool) && !self.catalog().reads.contains_key(tool) {
            let writes = self.way.record.write_queue_depth();
            if writes >= limits.max_write_queue {
                return Err(Busy { reason: BusyReason::WriteQueue, pressure: writes, cap: limits.max_write_queue, in_flight, queue_depth: writes, fast_read_queue });
            }
        }
        if let Ok(turn) = turns.clone().try_acquire_owned() {
            return Ok(turn);
        }
        let (waiting, cap, reason) = if long {
            (&self.waiting_long, limits.max_long_poll_in_flight, BusyReason::LongPollPool)
        } else {
            (&self.waiting_short, limits.max_short_in_flight, BusyReason::ShortPool)
        };
        let (_waiting, _) = Counted::enter(waiting);
        match tokio::time::timeout(limits.acquire_timeout, turns.acquire_owned()).await {
            Ok(Ok(turn)) => Ok(turn),
            _ => {
                let queued = waiting.load(std::sync::atomic::Ordering::Acquire);
                Err(Busy { reason, pressure: cap + queued, cap, in_flight: self.active_calls(), queue_depth: queued, fast_read_queue: self.way.record.fast_read_queue_depth() })
            }
        }
    }

    /// Does a call once it is let in, timed (`timing`): a read that may be
    /// stopped is given the hub's deadline, and answers where it stalled if
    /// it passes; a command is never cut short. A slow call is logged.
    async fn timed_run(&self, frame: &ToolCallFrame, via: &Via, timing: Arc<crate::record::CallTiming>, start: &CallStart) -> Ran {
        let (_active, _) = Counted::enter(&self.active);
        let long = long_poll(&frame.tool, &frame.arguments);
        let deadline = (self.stoppable(&frame.tool) && !long).then(|| self.read_deadline());
        let run = async {
            let turn = match self.admit(&frame.tool, long).await {
                Ok(turn) => turn,
                Err(busy) => {
                    self.busy_logged(&frame.tool, &busy);
                    let said = busy_error(&frame.tool, busy.pressure, busy.cap, busy.in_flight, busy.queue_depth);
                    return Ran { content: String::new(), error: Some(said), transient: true };
                }
            };
            // From when the call came in: a wait to be started at all is a
            // wait for its turn too.
            timing.admitted(timing.started().elapsed(), self.active_calls());
            let (content, error) = self.run(frame, via, start).await;
            drop(turn);
            Ran { content, error, transient: false }
        };
        let ran = crate::record::CALL_TIMING
            .scope(timing.clone(), async {
                match deadline {
                    // From when the call came in: time it waited to be
                    // started at all counts against the deadline too. The
                    // run is only borrowed while it is timed, so where it
                    // stands is read before it is dropped.
                    Some(deadline) => {
                        let mut run = Box::pin(run);
                        match tokio::time::timeout_at(tokio::time::Instant::from_std(timing.started()) + deadline, &mut run).await {
                            Ok(ran) => (ran, None),
                            Err(_) => {
                                let times = timing.times();
                                drop(run);
                                let late = read_late(&frame.tool, deadline, &times, self.active_calls());
                                (Ran { content: String::new(), error: Some(late), transient: true }, Some(times.phase))
                            }
                        }
                    }
                    None => (run.await, None),
                }
            })
            .await;
        let (ran, stalled) = ran;
        let bytes = ran.content.len() + ran.error.as_ref().map_or(0, String::len);
        let threshold = self.slow_call_ms.load(std::sync::atomic::Ordering::Relaxed);
        if let Some(line) = slow_call_line(&frame.tool, &frame.thread, &frame.call, long, &timing.times(), bytes, self.active_calls(), threshold, stalled) {
            self.log_call(line);
        }
        ran
    }

    /// Memory's budget for a `recall_ask` of `thread`'s, from when the call
    /// came in: where its harness gives up on a tool before Memory would be
    /// done ([`crate::recall_budget::RecallBudget::for_harness`]). None
    /// where it waits as long, or its harness cannot be read.
    async fn recall_budget(&self, thread: &ThreadId) -> Option<crate::recall_budget::RecallBudget> {
        let of = vec![thread.clone()];
        let harness = self.way.record.read(move |store| store.thread_harnesses(&of)).await.ok()?.remove(thread);
        let started = crate::record::CALL_TIMING.try_with(|timing| tokio::time::Instant::from_std(timing.started())).unwrap_or_else(|_| tokio::time::Instant::now());
        crate::recall_budget::RecallBudget::for_harness(harness.as_deref(), started)
    }

    /// Whether a call of `tool` may be stopped where it stands when its
    /// node gives up on it: only a read that changes nothing (Memory's
    /// answer, a long `board_read`), never one that writes (`render_image`,
    /// `fleet_check`)
    /// and never a command. A command's work goes on after the record took
    /// it (a channel message delivered, and how that went recorded), so
    /// stopping it midway could leave it half done and unrecorded.
    /// `tool` is the tool a call runs: a `tool_run` call's is the tool it
    /// names ([`unwrapped`]), so cancelling one that runs a read stops it as
    /// a direct call of the read would be, and one that runs a command lets
    /// it finish. The hub's own reads that change nothing ([`stoppable_hub_tool`])
    /// may be stopped too.
    fn stoppable(&self, tool: &str) -> bool {
        stoppable_hub_tool(tool) || self.catalog().reads.get(tool).is_some_and(|read| !pill_proto::reads::READS_THAT_WRITE.contains(read))
    }

    /// The node no longer waits for a call of `thread`'s. A read
    /// ([`Tools::stoppable`]) is stopped where it stands and nothing is
    /// answered; dropped with it is what it waited on: a Memory answer's
    /// job is stopped on the node running it (`asker`'s `CancelAsk`). So is
    /// any call that has not started its work ([`CallStart`]): a command
    /// still waiting for its turn or being checked is never sent. A command
    /// that started is let finish as it would have, its answer kept (and
    /// sent, for nobody to read). A cancel from a node that does not hold the
    /// thread, or for a call answered already or never had, changes nothing.
    pub fn cancel(&self, node: &NodeId, cancel: &CancelToolCall) {
        if !self.holds(node, &cancel.thread) {
            return;
        }
        let key = (cancel.thread.clone(), cancel.call.clone());
        let mut kept = self.kept();
        // Where the call stood when its node gave up on it.
        let stood = |timing: &crate::record::CallTiming| {
            let times = timing.times();
            format!(
                "phase={} total_ms={} queue_wait_ms={} store_ms={} handler_ms={} in_flight={} in_flight_now={}",
                times.phase,
                times.total_ms,
                times.queue_wait_ms,
                times.store_ms,
                times.handler_ms,
                times.in_flight,
                self.active_calls()
            )
        };
        match kept.in_flight.get(&key).map(|call| stops_on_cancel(call.stoppable, &call.start)) {
            Some(true) => {
                if let Some(call) = kept.in_flight.remove(&key) {
                    drop(kept);
                    let stood = stood(&call.timing);
                    let how = if call.stoppable { "it is stopped" } else { "not started yet, it is stopped and never done" };
                    self.log_call(format!("pill-hub: thread {}'s call {} is no longer waited for by its node: {how} (tool={} {stood})", cancel.thread, cancel.call, call.tool));
                    call.task.abort();
                }
            }
            Some(false) => {
                let stood = kept.in_flight.get(&key).map(|call| format!("tool={} {}", call.tool, stood(&call.timing))).unwrap_or_default();
                // A blocking `thread_ask_peer` past its send stops waiting
                // (one not yet watching starts given up), so what comes
                // back later goes into the asking turn instead. Told while
                // the call is held in flight, so nothing of it is kept
                // after the call is done ([`Tools::answer`]).
                self.peer_waits.give_up(&cancel.thread, &cancel.call);
                // A blocking consult stops, and is said as cancelled.
                self.consults.give_up(&cancel.thread, &cancel.call);
                // A `job_start` waiting on its job, or an `op_cancel`, stops
                // waiting and commits nothing more: a job's end it would
                // have answered is told to the thread as it would have been.
                self.ops.give_up(&cancel.thread, &cancel.call);
                drop(kept);
                self.log_call(format!("pill-hub: thread {}'s call {} is no longer waited for by its node: a command, it is let finish ({stood})", cancel.thread, cancel.call));
            }
            None => {}
        }
    }

    /// Whether `thread` lives on `node`.
    fn holds(&self, node: &NodeId, thread: &ThreadId) -> bool {
        self.transcripts.view(thread).and_then(|view| view.runner()).as_ref() == Some(node)
    }

    /// The turn `thread` runs now (its `started_seq`), if one is open.
    fn open_turn(&self, thread: &ThreadId) -> Option<u64> {
        self.transcripts.view(thread).filter(|view| view.turn_open).map(|view| view.started_seq)
    }

    /// Whether a call of `thread`'s made in its turn `turn` is being done
    /// now, from its node (a command, a read, a blocking peer question
    /// waiting for its answer) or on the hub's socket from its shell
    /// ([`Tools::run_for_socket`]), and the oldest of them has been held
    /// under [`Tools::calling_most_ms`]. A call made in another turn counts
    /// for nothing.
    pub fn calling(&self, thread: &ThreadId, turn: u64) -> bool {
        let most = std::time::Duration::from_millis(self.calling_most_ms());
        calling_in(&self.kept(), thread, turn, most)
    }

    /// How many calls are being done now: tests alone.
    #[doc(hidden)]
    pub fn in_flight_for_tests(&self) -> usize {
        self.kept().in_flight.len()
    }

    /// Whether `thread`'s call `call`, in flight now, has begun its work
    /// ([`CallStart::started`]); None when it is not in flight: tests
    /// alone, so a cancel is sent before or after its start for certain.
    #[doc(hidden)]
    pub fn started_for_tests(&self, thread: &ThreadId, call: &str) -> Option<bool> {
        self.kept().in_flight.get(&(thread.clone(), call.to_owned())).map(|call| call.start.started())
    }

    fn result(&self, node: &NodeId, frame: &ToolCallFrame, content: String, error: Option<String>) {
        self.result_with(node, frame, content, error, Vec::new());
    }

    /// [`Tools::result`] with the pictures carried beside its text.
    fn result_with(&self, node: &NodeId, frame: &ToolCallFrame, content: String, error: Option<String>, images: Vec<ToolResultImage>) {
        let (text, _, _, _) = bounded_result(frame, content, error, images);
        self.outbox.send_text(node, text);
    }

    /// Does a call [`Tools::call`] kept as in flight, keeps its answer and
    /// sends it to the node.
    ///
    /// An answer that says nothing of the call (the hub was busy, or a read
    /// was late) is sent but not kept: the same call sent again is done.
    /// However the task ends (stopped, or a panic), the call is no longer
    /// held in flight.
    #[allow(clippy::too_many_arguments)]
    async fn answer(&self, node: NodeId, frame: ToolCallFrame, via: Via, takes_images: bool, timing: Arc<crate::record::CallTiming>, start: Arc<CallStart>, serial: u64) {
        /// Lets go of the call in flight if the task ends before it does.
        struct Settle<'a> {
            tools: &'a Tools,
            key: (ThreadId, String),
            serial: u64,
            armed: bool,
        }
        impl Drop for Settle<'_> {
            fn drop(&mut self) {
                if !self.armed {
                    return;
                }
                let mut kept = self.tools.kept();
                if kept.in_flight.get(&self.key).is_some_and(|call| call.serial == self.serial) {
                    kept.in_flight.remove(&self.key);
                    self.tools.peer_waits.call_done(&self.key.0, &self.key.1);
                    self.tools.consults.call_done(&self.key.0, &self.key.1);
                    self.tools.ops.call_done(&self.key.0, &self.key.1);
                }
            }
        }
        let key = (frame.thread.clone(), frame.call.clone());
        let mut settle = Settle { tools: self, key: key.clone(), serial, armed: true };
        let Ran { mut content, error, transient } = self.timed_run(&frame, &via, timing, &start).await;
        // A picture's bytes carried beside the text, for a node that shows
        // them ([`split_images`]): never in the text as base64 there.
        let images = if takes_images && error.is_none() { split_images(&frame.tool, &mut content) } else { Vec::new() };
        // Held under the link's frame cap before it is kept: an answer too
        // large to send is kept as the error said instead, so a node that
        // calls again on reconnect is never sent it again.
        // One that says nothing of the call goes under an id of its own: a
        // node that takes each id once (one from before
        // itm_01MAG1TKSCJ538VP4VX1DKNATX) would pass over the real answer to
        // the same call sent again. The thread stays the id's second part,
        // where a sandbox's link reads whose it is (`nodes::link_scope`).
        let id = if transient { format!("{}:transient:{}", result_id(&frame), self.way.fresh_ulid()) } else { result_id(&frame) };
        let (text, content, error, images) = bounded_result_with_id(&frame, id, content, error, images);
        {
            let mut kept = self.kept();
            if kept.in_flight.get(&key).is_some_and(|call| call.serial == serial) {
                kept.in_flight.remove(&key);
            }
            self.peer_waits.call_done(&frame.thread, &frame.call);
            self.consults.call_done(&frame.thread, &frame.call);
            self.ops.call_done(&frame.thread, &frame.call);
            if !transient {
                kept.answers.insert(key.clone(), (content, error, images));
                kept.order.push_back(key);
                while kept.order.len() > KEEP {
                    if let Some(oldest) = kept.order.pop_front() {
                        kept.answers.remove(&oldest);
                    }
                }
            }
            settle.armed = false;
        }
        self.outbox.send_text(&node, text);
    }

    /// Why a call of `tool` may not name the integrations its arguments
    /// name ([`refused_integration`], the first refused), if it may not.
    async fn not_offered(&self, thread: &ThreadId, tool: &str, arguments: &Value) -> Option<String> {
        let mut named = Vec::new();
        integrations_named(arguments, &mut named);
        if named.is_empty() {
            return None;
        }
        // The id a command makes, as the record keeps it: one spelled
        // another way is still that id.
        let made = if self.catalog().makes.contains(tool) { arguments.get(MADE_ID).and_then(Value::as_str).and_then(canonical_integration) } else { None };
        let Some(offers) = self.offers(thread).await else {
            return Some("the hub could not read which integrations this thread is offered".into());
        };
        named.iter().find_map(|id| refused_integration(&offers, id, made.as_deref() == Some(id.as_str())))
    }

    /// Does one call ([`Tools::run_call`]) and counts what it answered
    /// against the inline cap (`projection::ToolPayloadStats`): every call
    /// here is a thread's. A call through `tool_run` is already the tool it
    /// names ([`unwrapped`]): it is counted under that tool (and a
    /// `record_rows` call under its collection too), as a direct call is.
    async fn run(&self, frame: &ToolCallFrame, via: &Via, start: &CallStart) -> (String, Option<String>) {
        // A check-in turn's call counts for its scorecard: a read, or the
        // tiered surface's own search, changes nothing.
        self.check_in_turns.called(&frame.thread, self.catalog().reads.contains_key(&frame.tool) || frame.tool == TOOL_FIND || crate::deliverables::reads(&frame.tool));
        let (content, error) = self.run_call(frame, via, start).await;
        let bytes = content.len() + error.as_ref().map_or(0, String::len);
        self.way.tool_payloads.record(self.counted_as(&frame.tool), &frame.arguments, bytes);
        (content, error)
    }

    /// The name a call's answer is counted under: a tool this hub has (a
    /// read, a command, one of its own, a sandbox's read or the tiered
    /// surface's two), else one bucket for every other name, so a name an
    /// agent made up never becomes a bucket of its own.
    fn counted_as<'a>(&self, tool: &'a str) -> &'a str {
        if self.known_tool(tool) { tool } else { crate::projection::UNKNOWN_TOOL }
    }

    /// Whether `tool` is one of the hub's tools at all, for any caller: a
    /// read, a command, one it has a schema or a spec for, or one of the
    /// tiered surface's two.
    fn known_tool(&self, tool: &str) -> bool {
        self.catalog().reads.contains_key(tool) || self.catalog().commands.contains_key(tool) || self.catalog().schemas.contains_key(tool) || META_TOOLS.contains(&tool) || self.catalog().list.iter().any(|spec| spec.name == tool)
    }

    /// Does one call: the command it names, sent by the thread. A call
    /// through `tool_run` ([`Via::ToolRun`]) is the tool it names already,
    /// and is checked and done exactly as a direct call of it, once it is
    /// one `tool_run` may run.
    async fn run_call(&self, frame: &ToolCallFrame, via: &Via, start: &CallStart) -> (String, Option<String>) {
        // Who the thread is, and whether it may call anything now, read
        // together from the record as it is at the call: on the short
        // readers, by key ([`caller_if_it_may_call`]), so no call waits
        // here behind the long reads that hold the shared ones.
        // A call of `tool_find`, or one through `tool_run`, reads the
        // thread's list too: from the same row in the same read (#52771).
        let id = frame.thread.clone();
        let reads_list = *via != Via::Direct || META_TOOLS.contains(&frame.tool.as_str());
        let (plugins, now) = (reads_list.then(|| self.agents_catalog()), self.way.clock.now());
        let (caller, facts) = match self.way.record.read_fast(move |store| caller_if_it_may_call(store, &id, plugins.as_ref().map(|plugins| (plugins as &dyn crate::integrations::ToldOf, now)))).await {
            Ok(Ok(context)) => context,
            Ok(Err(why)) => {
                eprintln!("pill-hub: thread {}'s call of {} is refused: {why}", frame.thread, frame.tool);
                return (String::new(), Some(why.into()));
            }
            Err(err) => {
                eprintln!("pill-hub: whether thread {} may run tools could not be read: {err}", frame.thread);
                return (String::new(), Some(MAY_CALL_UNREAD.into()));
            }
        };
        // As its list is made ([`Tools::list_for`]): what it is listed, it
        // may call.
        let caller = caller.on_hub(self.way.cards_enabled());
        let tiered = self.surface_of(&caller) == crate::config::ToolSurface::Tiered && tier_of(&caller).is_some();
        // The two tools of the tiered surface, where the thread is listed
        // them: never another tool's name through `tool_run`'s.
        // What its row says of its list (a workspace routine's run, a Hive
        // Review of the wiki): read once, where it is needed at all.
        let mut flags: Option<ThreadFlags> = None;
        // The thread's own list, where it was read already: a wrong call's
        // hint is said from it ([`argument_hint`]).
        let mut held_now: Option<Vec<ToolSpec>> = None;
        if reads_list {
            let (facts, runs_cli) = facts.unwrap_or_else(|| (HeldFacts::unread(ThreadFlags::default()), false));
            let is = facts.flags;
            flags = Some(is);
            let held = self.held_with(&caller, facts);
            let listing = self.listing_for(&frame.thread, &caller, is, runs_cli);
            let (listed_now, unlisted) = split_as(held.clone(), &caller, &listing);
            if !tiered || unlisted.is_empty() {
                let name = if *via == Via::Direct { frame.tool.as_str() } else { TOOL_RUN };
                return (String::new(), Some(not_one_of(name, &held, &caller)));
            }
            match via {
                Via::BadToolRun(why) => return (String::new(), Some(refusal_for(&frame.arguments, &listed_now, &unlisted, why))),
                // Never so: `unwrapped` makes `tool_find` through `tool_run` a
                // `tool_find` call, and unwraps `tool_run` of `tool_run`.
                Via::ToolRun if META_TOOLS.contains(&frame.tool.as_str()) => {
                    return (String::new(), Some(format!("`{}` is never run through `tool_run`: call it by its own name", frame.tool)));
                }
                Via::ToolRun if frame.tool == WAIT_ON_BACKGROUND => {
                    return (String::new(), Some(format!("`{WAIT_ON_BACKGROUND}` is this machine's own tool, never run through `tool_run`: call it by its own name where it is listed")));
                }
                // A Hive Review of the wiki never wraps a channel's outward
                // tools, or a write of the owner's files, in `tool_run`.
                Via::ToolRun if listing.unreached.contains(&frame.tool.as_str()) => {
                    return (String::new(), Some(wiki_review_unreached_refused(&frame.tool).to_owned()));
                }
                // Every thread is listed the flat-only tools it may call but
                // a Hive Review of the wiki, listed its own core alone:
                // `job_start` it could call no other way, and it runs checked
                // and done as called by its name.
                Via::ToolRun if flat_only(&frame.tool) && listed_now.iter().any(|tool| tool.name == frame.tool) => {
                    return (String::new(), Some(format!("`{0}` is never run through `tool_run`: it is listed to you, so call `{0}` directly, by its own name, with these arguments", frame.tool)));
                }
                Via::ToolRun => {}
                Via::Direct => {
                    // `tool_find {name}`, as a hit's `more` says it, sent as
                    // `name`: the same query.
                    let query = ["query", "name"].iter().find_map(|key| frame.arguments.get(*key).and_then(Value::as_str)).unwrap_or_default();
                    let family = frame.arguments.get("family").and_then(Value::as_str);
                    return (find(&unlisted, &listed_now, query, family).to_string(), None);
                }
            }
            held_now = Some(held);
        }
        // Built on the heap ([`Tools::dispatch_on_heap`]): never in this
        // frame, on the debug build's deepest path (wiki
        // `engineering/hub-debug-stack-headroom`).
        let (content, error, wrong) = self.dispatch_on_heap(frame, &caller, start).await;
        let Some(why) = error else { return (content, None) };
        if wrong == ArgsWrong::None {
            return (content, Some(why));
        }
        // A call whose arguments were wrong is told the tool as this thread
        // holds it (its channels' fields too, `held_to_channels`), never
        // the hub's whole: its call line where their shape was wrong, and,
        // for a tool it is not listed (called without its schema in view),
        // its schema too ([`argument_hint`]), so the next call can be right.
        let is = match flags {
            Some(is) => is,
            None => self.thread_flags(&frame.thread).await,
        };
        // Read only where the answer turns on it: a wrong call, by its own
        // name, of a tool only such a thread is listed.
        let runs_cli = tiered && *via == Via::Direct && CLI_INTEGRATIONS_LISTED.contains(&frame.tool.as_str()) && Box::pin(self.runs_a_cli(&frame.thread, &caller, is)).await;
        let unseen = *via == Via::ToolRun || (tiered && !self.listing_for(&frame.thread, &caller, is, runs_cli).lists(&frame.tool, &caller));
        let held = match held_now {
            Some(held) => held,
            None => self.held_for_on_heap(&frame.thread, &caller, is).await,
        };
        let why = collection_of_a_tool(&frame.tool, &frame.arguments, wrong, &held).unwrap_or(why);
        match held.iter().find(|tool| tool.name == frame.tool) {
            Some(tool) => (content, Some(argument_hint(&why, tool, wrong, unseen))),
            None => (content, Some(why)),
        }
    }

    /// Why `tool` is not a tool the thread may call, with the nearest it
    /// may: read from what it is allowed, never more.
    async fn refused(&self, thread: &ThreadId, caller: &AssistantCaller, tool: &str) -> String {
        not_one_of(tool, &self.held_for(thread, caller, self.thread_flags(thread).await).await, caller)
    }

    /// [`Tools::dispatch`], its future built here and kept on the heap: a
    /// plain function, so `run_call`'s poll frame never holds it. In a debug
    /// build every future an async fn builds takes a slot of its frame, and
    /// a yes the hub finishes runs `run_call` within a few KB of a tokio
    /// worker's 2 MiB stack (wiki `engineering/hub-debug-stack-headroom`).
    fn dispatch_on_heap<'a>(&'a self, frame: &'a ToolCallFrame, caller: &'a AssistantCaller, start: &'a CallStart) -> crate::deliverables::OnHeap<'a, (String, Option<String>, ArgsWrong)> {
        Box::pin(self.dispatch(frame, caller, start))
    }

    /// [`Tools::held_for`] on the heap, for the same reason, where a wrong
    /// call's hint reads the thread's list after [`Tools::dispatch`].
    fn held_for_on_heap<'a>(&'a self, thread: &'a ThreadId, caller: &'a AssistantCaller, flags: ThreadFlags) -> crate::deliverables::OnHeap<'a, Vec<ToolSpec>> {
        Box::pin(self.held_for(thread, caller, flags))
    }

    /// A `job_start`'s leases held for the job it starts: the command they
    /// are held for, or none where the call names none. One the record took
    /// already (its idempotency key given again) holds nothing: named as it
    /// was, it is given back its first answer, its leases that job's, spent
    /// or not. On the heap, as [`Tools::dispatch_on_heap`] says: every call
    /// of a tool runs through the frame that awaits this.
    fn staged_on_heap<'a>(&'a self, frame: &'a ToolCallFrame, key: Option<&'a str>, leases: &'a [crate::integrations::vault_lease::LeaseAsk], arguments: &'a mut Value) -> crate::deliverables::OnHeap<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            if leases.is_empty() {
                return Ok(None);
            }
            let by = command_id(&frame.thread, &frame.call, "job.start", key);
            let asked = by.clone();
            if self.way.record.read(move |store| store.recorded(&asked)).await.unwrap_or(false) {
                crate::integrations::vault_lease::name_job_leases_again(&self.way, leases, arguments).await;
                return Ok(None);
            }
            crate::integrations::vault_lease::stage_job_leases(&self.way, &frame.thread, &by, leases, arguments).await?;
            Ok(Some(by))
        })
    }

    /// Does one call of a tool by its name, as a direct call or `tool_run`
    /// does it: its answer, or its error and how that error bears on its
    /// arguments ([`ArgsWrong`]: not at all, their shape, or refused for
    /// what they asked).
    /// Nothing of it is done before `start` lets it begin ([`begun`]): a
    /// call its node gave up on before then is never done.
    async fn dispatch(&self, frame: &ToolCallFrame, caller: &AssistantCaller, start: &CallStart) -> (String, Option<String>, ArgsWrong) {
        // A tool held from a thread's list is refused when called anyway.
        // A sandbox's own tools are any thread's but a contact's, whatever
        // its tier; every other tool the caller's.
        let offered = match frame.tool.as_str() {
            SANDBOX_PREVIEW | SANDBOX_PREVIEW_REVOKE | SANDBOX_DESTROY => offers_sandbox_reads(caller),
            // Refused before anything is said of who may use one: a hub with
            // cards off has no such tool.
            tool if !self.way.cards_enabled() && crate::cards::is_agent_tool(tool) => false,
            tool => allowed(tool, caller),
        };
        if !offered {
            return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
        }
        // A workspace routine's run writes on no channel, however it calls:
        // it is told where what it found goes instead.
        if WORKSPACE_ROUTINE_HELD.contains(&frame.tool.as_str()) && self.thread_flags(&frame.thread).await.routine {
            let why = if frame.tool == crate::notifications::TOOL { crate::notifications::WORKSPACE_ROUTINE_NOTIFY_REFUSED } else { pill_record::WORKSPACE_ROUTINE_CHANNEL_REFUSED };
            return (String::new(), Some(why.to_owned()), ArgsWrong::None);
        }
        // A Hive Review of the wiki carries out its changes itself, however
        // it calls: it never hands them on as outcomes, items or threads,
        // nor changes a file on the owner's machines.
        let writes_files = crate::file_write::is_agent_write_tool(&frame.tool);
        if (writes_files || WIKI_REVIEW_HELD.contains(&frame.tool.as_str())) && self.thread_flags(&frame.thread).await.wiki_review {
            let why = if writes_files { WIKI_REVIEW_FILES_REFUSED } else { WIKI_REVIEW_DELEGATION_REFUSED };
            return (String::new(), Some(why.to_owned()), ArgsWrong::None);
        }
        // A thread that only reads writes no deliverable, however it calls
        // (by name, or through `tool_run`): held from its list, and refused
        // here, since its kind of caller is allowed them.
        if READS_ONLY_HELD.contains(&frame.tool.as_str()) && self.reads_only(&frame.thread).await {
            return (String::new(), Some(reads_only_refused(&frame.tool).to_owned()), ArgsWrong::None);
        }
        // Nor does one in an Isolated VM reach a machine outside it. Whether
        // it is in one unread: refused.
        if VM_HELD.contains(&frame.tool.as_str()) {
            match crate::file_write::actor_in_vm(&self.way.record, &Actor::Thread { thread: frame.thread.clone() }).await {
                Ok(false) => {}
                Ok(true) => return (String::new(), Some(vm_refused(&frame.tool)), ArgsWrong::None),
                Err(why) => return (String::new(), Some(why), ArgsWrong::None),
            }
        }
        // Nor destroys a sandbox a job kept.
        if frame.tool == SANDBOX_DESTROY && self.reads_only(&frame.thread).await {
            return (String::new(), Some("this thread only reads: it never destroys a sandbox".to_owned()), ArgsWrong::None);
        }
        // Nor ends the links into one, which others may be using.
        if frame.tool == SANDBOX_PREVIEW_REVOKE && self.reads_only(&frame.thread).await {
            return (String::new(), Some("this thread only reads: it never revokes a sandbox's links (ask your project's Hive, `ask_raise`)".to_owned()), ArgsWrong::None);
        }
        // Nor does one held back from the skills the hub keeps change them
        // (the way in refuses its command too).
        if SKILLS_TOOLS.contains(&frame.tool.as_str()) && self.kept_from_skills(&frame.thread).await {
            return (String::new(), Some(SKILLS_REFUSED.to_owned()), ArgsWrong::None);
        }
        // Nor is a snippet anyone's where the hub offers none (the way in
        // refuses its command too).
        if SNIPPET_TOOLS.contains(&frame.tool.as_str()) && !self.way.offers_feature(pill_proto::composer::SYNCED_SNIPPETS_FEATURE) {
            return (String::new(), Some(SNIPPETS_NOT_OFFERED.to_owned()), ArgsWrong::None);
        }
        // An object or list a harness sent as a JSON string, where the
        // tool's schema takes one and no string, is read as that value
        // before anything acts on the arguments (B104).
        let arguments = match self.catalog().schemas.get(&frame.tool) {
            Some(schema) => schema.coerced(frame.arguments.clone()),
            None => frame.arguments.clone(),
        };
        // A thread that only reads raises an ask, but pins nothing on it:
        // `deliverable_pin` is held from it (`READS_ONLY_HELD`), and an ask
        // raised with `deliverables` would pin them all the same.
        if frame.tool == "ask_raise" && pins_deliverables(&arguments) && self.reads_only(&frame.thread).await {
            return (String::new(), Some(READS_ONLY_REFUSED.to_owned()), ArgsWrong::None);
        }
        // Another model asked: done by the hub itself, never the record.
        if frame.tool == crate::consult::TOOL {
            begun(start).await;
            let (content, error) = self.consults.call(&frame.thread, &frame.call, caller, &arguments).await;
            return (content, error, ArgsWrong::None);
        }
        // A ping to the member's devices: done by the hub's notifications,
        // never the record. A hub that sends none says no device takes it.
        if frame.tool == crate::notifications::TOOL {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            return match self.way.lines.notifications() {
                Some(notifications) => {
                    let (content, error) = notifications.notify_user(&frame.thread, &arguments).await;
                    let wrong = error.as_deref().map_or(ArgsWrong::None, ArgsWrong::of_text);
                    (content, error, wrong)
                }
                None => (json!({ "status": "no_capable_device", "channels_sent": [] }).to_string(), None, ArgsWrong::None),
            };
        }
        // An operation waited on or stopped (`crate::ops`): done by the hub.
        if crate::ops::TOOLS.contains(&frame.tool.as_str()) {
            begun(start).await;
            let (content, error) = self.ops.call(&frame.thread, &frame.call, &frame.tool, caller, &arguments).await;
            return (content, error, ArgsWrong::None);
        }
        // An integration run on the machine that keeps it, or asked for:
        // done by the hub, held to the thread's access first.
        if crate::integrations::TOOLS.contains(&frame.tool.as_str()) {
            // A pull request card's: only where this hub offers it.
            if crate::integrations::git_forge::TOOLS.contains(&frame.tool.as_str()) && !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            let (content, error) = crate::integrations::call(&self.way, &frame.thread, &frame.tool, &arguments).await;
            return (content, error, ArgsWrong::None);
        }
        // A branch handoff: done by the hub with the thread's machine, held
        // to its project (and `branch_push` to its Hive) there. Only where
        // this hub offers it.
        if crate::git_handoff::is_tool(&frame.tool) {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            let (content, error) = Box::pin(crate::git_handoff::call(&self.way, &frame.thread, &frame.tool, &arguments)).await;
            return (content, error, ArgsWrong::None);
        }
        // A file saved into the thread's own folder: done by the hub with
        // the machine (or cloud sandbox) the folder is on. Only where this
        // hub offers it.
        if crate::file_save::is_tool(&frame.tool) {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            let (content, error, wrong) = Box::pin(crate::file_save::call(&self.way, &frame.thread, &frame.tool, &arguments)).await;
            return (content, error, ArgsWrong::shape_if(wrong));
        }
        // A file changed on one of the owner's machines: done by the hub with
        // that machine, held to who may write and where (`crate::file_write`).
        // Only where this hub offers it.
        if crate::file_write::is_agent_write_tool(&frame.tool) {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            let (content, error) = Box::pin(crate::file_write::call(&self.way, &frame.thread, &frame.tool, &arguments)).await;
            let wrong = ArgsWrong::shape_if(error.as_deref().is_some_and(|why| why.starts_with("the arguments")));
            return (content, error, wrong);
        }
        // A built-in workflow guide: read by the hub, held to the thread's
        // scope (Home's or a project's). Only where this hub offers it.
        if crate::workflow_guides::is_tool(&frame.tool) {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            // An argument of the wrong type is said to be one, so a caller
            // without the schema in view is shown it.
            let (content, error, wrong) = crate::workflow_guides::call(&self.way, &frame.thread, &frame.tool, &arguments).await;
            return (content, error, ArgsWrong::shape_if(wrong));
        }
        // A harness's sign-in or updates on the member's machines, or his
        // sign-ins for Views: read by the hub, a change sent to the record
        // as the thread, which asks the member first
        // (`crate::sign_in_tools`). Only where this hub offers it.
        if crate::sign_in_tools::is_tool(&frame.tool) {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            let (content, error) = Box::pin(crate::sign_in_tools::call(&self.way, &frame.thread, &frame.call, &frame.tool, &arguments)).await;
            return (content, error, ArgsWrong::None);
        }
        // A card made, changed, turned off or listed: done by the hub, which
        // keeps cards itself (`crate::cards`). Only where this hub offers it.
        if crate::cards::is_tool(&frame.tool) {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            let (content, error) = Box::pin(crate::cards::call(&self.way, &frame.thread, &frame.tool, &arguments)).await;
            let wrong = error.as_deref().map_or(ArgsWrong::None, ArgsWrong::of_text);
            return (content, error, wrong);
        }
        // A deliverable co-edited: done by the hub, its commits sent to the
        // record as the thread (`crate::deliverables`). Only where this hub
        // offers it.
        if crate::deliverables::is_tool(&frame.tool) {
            if !self.catalog().list.iter().any(|tool| tool.name == frame.tool) {
                return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
            }
            begun(start).await;
            // Boxed: a patch's pipeline (read, audit, patch, verify, diff,
            // send) is a deep future, kept off the worker thread's stack.
            let (content, error, wrong) = Box::pin(self.deliverables.call(&self.way, &frame.thread, &frame.call, &frame.tool, arguments)).await;
            return (content, error, ArgsWrong::shape_if(wrong));
        }
        if [CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION, CHANNEL_LOCATION_REQUEST].contains(&frame.tool.as_str()) {
            let actions = self.channel_actions_of(&frame.thread, caller).await;
            let (offered, does) = match frame.tool.as_str() {
                CHANNEL_REACT => (actions.react, "reacts"),
                CHANNEL_EDIT => (actions.edit, "edits messages"),
                CHANNEL_LOCATION => (actions.location_read, "reads shared locations"),
                CHANNEL_LOCATION_REQUEST => (actions.location_request, "requests locations"),
                _ => (actions.delete, "takes back messages"),
            };
            if !offered {
                return (String::new(), Some(format!("`{}` is not one of this thread's tools: no channel it sends on {does}", frame.tool)), ArgsWrong::None);
            }
        }
        let mut arguments = match arguments {
            Value::Null => json!({}),
            other => other,
        };
        // A field sent by another name a model reaches for (`board_post`'s
        // `text`, `thread_send`'s `body`) is read as the field, and no
        // schema says the other name.
        if let Err(why) = crate::tool_aliases::read_aliases(&frame.tool, &mut arguments) {
            return (String::new(), Some(why), ArgsWrong::Shape);
        }
        // A peer question's `wait` with no `blocking`, and a board `thread`
        // sent as a string, read as meant (Hill-Climb Wave 6E). A question
        // made blocking here is held no longer than a read: a node that
        // does not know to wait on it gives it up at its own wait.
        let coerced_blocking = frame.tool == "thread_ask_peer" && arguments.as_object().is_some_and(crate::tool_args::waits_unsaid);
        if let Err(why) = crate::tool_args::normalized(&frame.tool, &mut arguments) {
            return (String::new(), Some(why), ArgsWrong::Shape);
        }
        let id_ignored = frame.tool == "job_start" && job_start_filled(&mut arguments, &frame.thread);
        // A tool that is no command and no read is refused before anything
        // is read for it.
        let read = self.catalog().reads.get(&frame.tool).copied();
        if read.is_none() && !self.catalog().commands.contains_key(&frame.tool) {
            return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
        }
        // A command's idempotency key, taken out of its arguments before
        // anything reads them: it is no field of any command's.
        let key = if read.is_none() {
            match take_idempotency_key(&mut arguments) {
                Ok(key) => key,
                Err(why) => return (String::new(), Some(why), ArgsWrong::Shape),
            }
        } else {
            None
        };
        // How long a `job_start` waits for its job's end: the hub's, never
        // the record's (no field of `job.start`).
        let job_wait = if frame.tool == "job_start" {
            match take_job_wait(&mut arguments) {
                Ok(wait) => wait,
                Err(why) => return (String::new(), Some(why), ArgsWrong::Shape),
            }
        } else {
            None
        };
        // A `job_start` naming its machine by name: that machine's id, of
        // those its thread reaches, else refused before the record is
        // asked (none, or several, by that name).
        if frame.tool == "job_start" {
            if let Err(why) = job_node_named(&self.way.record, &frame.thread, &mut arguments).await {
                return (String::new(), Some(why), ArgsWrong::Shape);
            }
        }
        // A `job_start`'s approved Inbox secret leases (NI-W4): the hub's,
        // never the record's (no field of `job.start`). A lease's own name
        // among its `secrets` is refused, leases given or not.
        let job_leases = if frame.tool == "job_start" {
            match crate::integrations::vault_lease::no_lease_among_secrets(&arguments).and_then(|()| crate::integrations::vault_lease::take_job_leases(&mut arguments)) {
                Ok(leases) => leases,
                Err(why) => return (String::new(), Some(why), ArgsWrong::Shape),
            }
        } else {
            Vec::new()
        };
        let offers_leases = self.way.offers_feature(crate::integrations::vault_lease::FEATURE);
        if !job_leases.is_empty() && !offers_leases {
            return (String::new(), Some(crate::integrations::vault_lease::NOT_OFFERED.into()), ArgsWrong::Refused);
        }
        // An integration the thread is not offered is never borrowed, by a
        // command or by a read that names one.
        if read.is_none() || self.catalog().integration_reads.contains(&frame.tool) {
            if let Some(why) = self.not_offered(&frame.thread, &frame.tool, &arguments).await {
                return (String::new(), Some(why), ArgsWrong::None);
            }
        }
        // A published provider card (a pull request's, an AppDrop build)
        // is what its provider says: never a revision a thread adds, a
        // proposal it accepts, or a pull request's place it registers by
        // the record's own tools, as the hub's refuse it
        // (`deliverables::published_only`). The hub's own keeps send to
        // the record directly, never as a thread's call.
        if read.is_none() {
            if let Some(why) = crate::deliverables::raw_revision_refused(&self.way.record, &frame.tool, &arguments).await {
                return (String::new(), Some(why), ArgsWrong::None);
            }
        }
        // Its leases, once it may be called at all: each checked, then held
        // for this job alone, named in its `secrets` as `lease:<id>` before
        // the record reads it, and taken only as the job starts.
        let staged_by = match self.staged_on_heap(frame, key.as_deref(), &job_leases, &mut arguments).await {
            Ok(by) => by,
            Err(why) => return (String::new(), Some(why), ArgsWrong::None),
        };
        // From here the call does its work: a read (one that writes too),
        // or a command sent to the record. Given up on by its node before
        // now, it does nothing.
        begun(start).await;
        // A read changes nothing and tells nobody: answered from the record.
        if let Some(read) = read {
            let actor = Actor::Thread { thread: frame.thread.clone() };
            let with = crate::registry::ReadWith {
                now: self.way.clock.now(),
                transcripts: Some(&self.transcripts),
                past: Some(&self.past),
                places: Some(&self.way.places),
                way: Some(&self.way),
                stores: None,
                decider: Some(&self.decider),
                outbox: Some(&self.outbox),
                shown: pill_proto::Shown::Unsaid,
            };
            let reading = crate::board::read(&self.way.record, &with, &actor, read, arguments);
            // Memory's answer for a thread whose harness gives up on a tool
            // before Memory would be done: within a budget under that.
            let budget = match read {
                "recall.ask" => self.recall_budget(&frame.thread).await,
                _ => None,
            };
            let answered = match budget {
                Some(budget) => crate::recall_budget::RECALL_BUDGET.scope(budget, reading).await,
                None => reading.await,
            };
            return match answered {
                Ok(answer) => (answer.to_string(), None, ArgsWrong::None),
                Err(why) => {
                    let wrong = if ArgsWrong::of_text(&why) == ArgsWrong::Shape { ArgsWrong::Shape } else { ArgsWrong::None };
                    (String::new(), Some(why), wrong)
                }
            };
        }
        let Some(command) = self.catalog().commands.get(&frame.tool).copied() else {
            return (String::new(), Some(self.refused(&frame.thread, caller, &frame.tool).await), ArgsWrong::None);
        };
        let actor = Actor::Thread { thread: frame.thread.clone() };
        // The call's id names the command, so the record does it once; an
        // idempotency key, the change, so it is done once whatever call
        // asks for it again.
        let id = command_id(&frame.thread, &frame.call, command, key.as_deref());
        // A blocking peer question is watched for before it is sent: an
        // answer however quick is never missed.
        let watch = (frame.tool == "thread_ask_peer" && arguments["blocking"] == json!(true)).then(|| self.peer_waits.watch(&frame.thread, &frame.call));
        // HM-7: a checked write's arguments, kept for its advisories.
        let checked = crate::collision::CHECKED.contains(&frame.tool.as_str()).then(|| arguments.clone());
        let heavy_jobs_to = heavy_jobs_given(command, &arguments);
        // Boxed: a command's send (an answer the hub finishes, many asks at
        // once) is a deep future, kept off the worker thread's stack.
        let sent = Box::pin(self.way.send(actor, Some(id), command, arguments, Vec::new())).await;
        // Known for this thread's own before its call answers with its
        // handle, blocking or not: an `op_wait` finds it even between the
        // record closing it and the runner settling it.
        if let Ok(pill_proto::Applied { output: pill_proto::Output::PeerAsked { question }, .. }) = &sent {
            self.peer_waits.note_asked(&frame.thread, question);
        }
        match sent {
            Ok(applied) => match (watch, &applied.output) {
                (Some(watch), pill_proto::Output::PeerAsked { question }) => {
                    let question = question.clone();
                    // Asked again by the turn that waits on it: no question
                    // was asked, and its entry waits again.
                    if !applied.events.iter().any(|event| event.kind == pill_proto::EventKind::ThreadPeerAsked) {
                        self.peer_entries.waits_again(&frame.thread, &question, frame.arguments["wait"].as_u64().filter(|ms| *ms > 0));
                    }
                    let (most, cap_margin) = if coerced_blocking {
                        (self.peer_call_most().min(i64::try_from(self.read_deadline().as_millis()).unwrap_or(i64::MAX).max(1)), true)
                    } else {
                        (self.peer_call_most(), false)
                    };
                    let over = self.wait_for_peer(&frame.thread, watch, &question, frame.at, most, cap_margin).await;
                    self.peer_entries.wait_over(&question, &over);
                    (peer_wait_answer(command_answer(&applied), &question, over).to_string(), None, ArgsWrong::None)
                }
                (_, output) => {
                    // The asked thread's own entry says it answered, whether
                    // or not the asker is there to hear it.
                    if frame.tool == "thread_answer_peer" && matches!(output, pill_proto::Output::Done | pill_proto::Output::Skipped { .. }) {
                        // The question the record answered: a thread's id
                        // sent for it resolves there, and its event says
                        // which (the argument as sent, when none does).
                        let answered = applied
                            .events
                            .iter()
                            .find(|event| event.kind == pill_proto::EventKind::ThreadPeerAnswered)
                            .and_then(|event| event.detail["question"].as_str());
                        if let (Some(question), Some(text)) = (answered.or(frame.arguments["question"].as_str()), frame.arguments["text"].as_str()) {
                            self.peer_entries.answered_by(&frame.thread, question, text);
                        }
                    }
                    let mut answer = command_answer(&applied);
                    // The record gave back what this thread made a moment
                    // ago (its retry after a call that timed out): said so,
                    // so it is never read as a new one. Otherwise a raised
                    // ask's answer carries its point-to-Inbox note (AB-3).
                    let mut deduped = false;
                    if let Some((note, retried)) = command_note(&frame.tool, &applied) {
                        if retried {
                            answer["replayed"] = json!(true);
                            deduped = true;
                        }
                        answer["note"] = json!(note);
                    }
                    // A sandbox job asked first: why, and of whom.
                    if let Some(note) = job_asked_note(&frame.tool, &applied) {
                        add_note(&mut answer, &note);
                    }
                    if let pill_proto::Output::Deliverable {
                        deliverable:
                            pill_proto::DeliverableOut::Registered { deliverable, .. }
                            | pill_proto::DeliverableOut::Revision { deliverable, .. },
                    } = output
                    {
                        self.deliverables.warm_node_snapshot(&self.way, &frame.thread, deliverable).await;
                    }
                    // An operation `op_wait` and `op_cancel` reach, named by
                    // its handle: a peer question (its record's id is kept
                    // as `question`), a job its record took.
                    // Its own (by far the most): said by the job's own
                    // `job.asked`, no read. Another thread's: whether its
                    // end is told to this one is read, a read that failed
                    // said as such, never as another thread's.
                    let waitable = match output {
                        pill_proto::Output::Created { row } if frame.tool == "job_start" => match job_asked_for(&applied.events, &row.id) {
                            Some(of) if of == frame.thread.as_str() => Ok(true),
                            _ => self.ops.may_wait(&frame.thread, &row.id).await,
                        },
                        _ => Ok(false),
                    };
                    match output {
                        pill_proto::Output::PeerAsked { question } if frame.tool == "thread_ask_peer" => {
                            answer["op"] = json!(crate::ops::peer_handle(question));
                        }
                        // Named, and waited on, only where this thread may
                        // wait on it: its own, or one whose end it is told.
                        pill_proto::Output::Created { row } if frame.tool == "job_start" && waitable == Ok(true) => {
                            answer["op"] = json!(row.id);
                            // Asked to wait for its end: how it ended, or how
                            // it stands once the wait ran out. Never stopped.
                            if let Some(wait) = job_wait {
                                match Box::pin(self.ops.wait_job(&frame.thread, &frame.call, &row.id, wait)).await {
                                    Ok(Value::Object(said)) => extend_waited(&mut answer, said, deduped),
                                    Ok(_) => {}
                                    Err(why) => answer["wait_error"] = json!(why),
                                }
                            }
                        }
                        pill_proto::Output::Created { .. } if frame.tool == "job_start" && job_wait.is_some() => {
                            answer["wait_error"] = json!(if waitable.is_err() { JOB_NOT_CHECKED } else { JOB_NOT_WAITED });
                        }
                        // A new project's setup discussion, said by its own
                        // `project.created`: where the member is handed.
                        pill_proto::Output::Created { row } if frame.tool == "project_create" => {
                            if let Some(setup) = setup_thread_of(&applied.events, &row.id) {
                                answer["setup_thread"] = json!(setup);
                            }
                        }
                        // Filed with `claim`: whether it is claimed for the
                        // thread asked, so nobody claims it again to be sure.
                        pill_proto::Output::Filed { item, .. } if frame.tool == "item_file" && !frame.arguments["claim"].is_null() => {
                            let claimant = frame.arguments["claim"]["thread"].as_str().unwrap_or(frame.thread.as_str());
                            let id = item.clone();
                            if let Ok(Some(row)) = Box::pin(self.way.record.read(move |store| store.find::<pill_proto::Item>(id.as_str()))).await {
                                say_claim(&mut answer, row.claim.as_ref(), claimant);
                            }
                        }
                        _ => {}
                    }
                    // The turn stopped waiting on a blocking question it
                    // asked (asked the same again, not blocking).
                    if frame.tool == "thread_ask_peer" && applied.events.iter().any(|event| event.kind == pill_proto::EventKind::ThreadPeerWaited) {
                        answer["status"] = json!("stopped");
                        answer["why"] = json!("stopped waiting; a later answer still arrives");
                    }
                    // An ask given back is not raised again: nothing new
                    // collides with it.
                    if let Some(asked) = checked.filter(|_| !(deduped && frame.tool == "ask_raise")) {
                        crate::collision::attach(&self.way.record, &self.way.remembered, &frame.thread, &frame.tool, asked, &mut answer).await;
                    }
                    // Heavy jobs given to a provider, done or asked, with
                    // no word of how big one may be: told what it is held
                    // to, never raised for it.
                    if let (Some(provider), pill_proto::Output::Done | pill_proto::Output::Raised { .. }) = (&heavy_jobs_to, output) {
                        if let Some(note) = self.larger_jobs_note_for(&frame.thread, provider).await {
                            add_note(&mut answer, &note);
                        }
                    }
                    if id_ignored {
                        answer["id_ignored"] = json!(true);
                    }
                    (answer.to_string(), None, ArgsWrong::None)
                }
            },
            Err(rejected) => {
                // No job was made: its leases are held for none.
                if let (Some(by), Some(jobs)) = (&staged_by, self.way.files().and_then(|files| files.jobs())) {
                    jobs.unstage_by(by);
                }
                // Wrong in shape only where the record could not read the
                // arguments as the command at all (`WayIn`'s "`name`: …",
                // and the arguments as sent read the same); a refusal of
                // what they asked (an id a thread may not choose, a policy)
                // read them whole.
                let wrong = match &rejected {
                    Rejected::Invalid { reason } if reason.starts_with(&format!("`{command}`: ")) && crate::tool_args::command(command, frame.arguments.clone()).is_err() => ArgsWrong::Shape,
                    Rejected::Invalid { .. } | Rejected::AskRefused { .. } => ArgsWrong::Refused,
                    _ => ArgsWrong::None,
                };
                let mut why = refusal(&rejected);
                if !offers_leases {
                    why = crate::integrations::vault_lease::without_unlock_said(&why);
                }
                (String::new(), Some(why), wrong)
            }
        }
    }

    /// Every tool this hub lists, whoever asks.
    #[cfg(all(test, unix))]
    pub(crate) fn listed(&self) -> &[ToolSpec] {
        &self.catalog().list
    }

    /// The questions put to other models running: the hub wires them once
    /// it has an asker, and the runner ends a turn's or a thread's.
    pub fn consults(&self) -> &Arc<crate::consult::Consults> {
        &self.consults
    }

    /// What the questions between threads show in their transcripts: the
    /// hub wires it once, and the runner moves it on from the record.
    pub fn peer_entries(&self) -> &Arc<crate::peer_entries::PeerEntries> {
        &self.peer_entries
    }

    /// The runner's side of the peer waits: what it settles reaches the
    /// calls waiting here.
    pub fn peer_waits(&self) -> &Arc<crate::peer_waits::PeerWaits> {
        &self.peer_waits
    }

    /// What `op_wait` and `op_cancel` reach: the runner gives up the calls
    /// of a turn that ended.
    pub fn ops(&self) -> &crate::ops::HubOps {
        &self.ops
    }

    /// The hub's jobs, once made: the runner wakes those waiting on a job's
    /// end with it.
    pub fn jobs(&self) -> Option<&Arc<crate::jobs::Jobs>> {
        self.way.places.jobs.get()
    }

    /// A thread's command or read sent on the hub's socket with its token,
    /// held to exactly what the same call from its harness is: it is that
    /// tool call ([`Tools::run`]), so the thread's tier, its channels and
    /// the integrations it is offered (a sealed compartment's read as an id
    /// not there) hold on both ways in. A name that is no tool of this hub,
    /// or a command's name sent as a read (or a read's as a command), is
    /// not one of the thread's tools. `call` names the call, as a node's
    /// does: the same call sent again is done once.
    pub(crate) async fn run_for_socket(&self, thread: &ThreadId, read: bool, name: &str, arguments: Value, call: String) -> (String, Option<String>) {
        let tool = tool_name(name);
        // A credential on a command line is in the thread's transcript, and
        // told to every program beside it (AVW-1).
        if tool == crate::vault_store::TOOL && self.catalog().commands.contains_key(&tool) {
            return (String::new(), Some(crate::vault_store::NEVER_FROM_A_SHELL.to_owned()));
        }
        let named = if read { self.catalog().reads.get(&tool) } else { self.catalog().commands.get(&tool) };
        if named.copied() != Some(name) {
            return (String::new(), Some(format!("`{tool}` is not one of this thread's tools")));
        }
        let frame = ToolCallFrame { call, thread: thread.clone(), tool, arguments, at: self.way.clock.now() };
        // Held while it runs, so its turn's silence meanwhile is the hub's
        // ([`Tools::calling`]).
        let turn = self.open_turn(thread);
        let serial = self.serials.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.kept().socket.insert(serial, SocketFlight { thread: thread.clone(), turn, since: std::time::Instant::now() });
        let _held = SocketCall { tools: self, serial };
        let Ran { content, error, .. } = Box::pin(self.timed_run(&frame, &Via::Direct, Arc::new(crate::record::CallTiming::new()), &CallStart::default())).await;
        (content, error)
    }

    /// A thread's row as the record has it now; `None` when there is none
    /// or the record could not be read. By key, on the short readers.
    async fn thread_row(&self, thread: &ThreadId) -> Option<pill_proto::Thread> {
        let id = thread.clone();
        self.way.record.read_fast(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.ok().flatten()
    }

    /// [`larger_jobs_note`] of `provider` as `thread` may read it: nothing
    /// of one its work does not reach, as of one not there.
    async fn larger_jobs_note_for(&self, thread: &ThreadId, provider: &pill_proto::SandboxProviderId) -> Option<String> {
        let (thread, provider) = (thread.clone(), provider.clone());
        let read = self.way.record.read_fast(move |store| {
            let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(None) };
            let Some(workspace) = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)? else { return Ok(None) };
            let reaching = crate::reach::reaching(store, &row)?;
            Ok(workspace.sandbox_providers.into_iter().find(|p| p.id == provider && pill_proto::targets::provider_covers(Some(&reaching), p)))
        });
        read.await.ok().flatten().as_ref().and_then(larger_jobs_note)
    }

    /// Holds a blocking `thread_ask_peer` call until its question is
    /// answered, given back, or out of time, the asking turn ends, or its
    /// node gives the call up. The record is the truth of the wait: while
    /// the asker's `waiting_on` names the question, the call waits for its
    /// turn until the wait's `until` and a margin (the record's tick ends
    /// it at `until` with `ThreadPeerWaited`; the margin is for a late tick
    /// or a hub going down). Once it no longer names it (the outcome came
    /// already, or the turn is over), what was settled is read at once. A
    /// call that stops waiting leaves any later outcome to the runner,
    /// which steers it into the asking turn.
    ///
    /// No call is held longer than [`pill_proto::PEER_CALL_MOST`], under
    /// every harness's own ceiling for a tool call: a longer wait (or one
    /// with no end) goes on in the record, and the call says so
    /// ([`WaitOver::StillWaits`], with the wait's end and the asked
    /// thread's state), so the turn asks the same again to go on waiting.
    ///
    /// The call's own time counts from when its node made it (`call_at`,
    /// [`ToolCallFrame::at`]): a call sent again after a reconnect is held
    /// only what is left of its most ([`peer_call_slice`]).
    ///
    /// `most` is what one call may be held; with `cap_margin` (a question
    /// made blocking by its `wait` alone) the call never outlasts `most`,
    /// the record's margin included.
    async fn wait_for_peer(&self, thread: &ThreadId, mut watch: crate::peer_waits::PeerWatch, question: &str, call_at: pill_proto::Millis, most: pill_proto::Millis, cap_margin: bool) -> crate::peer_waits::WaitOver {
        use crate::peer_waits::WaitOver;
        watch.asked(question);
        let asker = self.thread_row(thread).await;
        let now = self.way.clock.now();
        let running = asker.as_ref().filter(|row| row.state == pill_proto::ThreadState::Running).and_then(|row| row.turn.as_ref()).map(ToString::to_string);
        let waiting = asker.as_ref().and_then(|row| row.waiting_on.as_ref()).filter(|wait| wait.question == question);
        match (waiting, running) {
            (Some(wait), Some(turn)) => {
                let left = wait.until.saturating_sub(now).max(0);
                let slice = peer_call_slice(now, call_at, most);
                let ends_within = if cap_margin { (left as u64).saturating_add(PEER_WAIT_MARGIN.as_millis() as u64) <= slice as u64 } else { left <= slice };
                if ends_within {
                    let within = std::time::Duration::from_millis(left as u64) + PEER_WAIT_MARGIN;
                    return watch.until(question, Some(&turn), within).await;
                }
                // A slice of nothing reads what was settled already, then
                // says the turn still waits.
                let held = std::time::Duration::from_millis(slice as u64);
                match watch.until(question, Some(&turn), held).await {
                    // Held its most: the record says whether the turn still
                    // waits. When it does not, its outcome is the runner's
                    // to steer into the turn (this call no longer waits).
                    WaitOver::TimedOut => match self.thread_row(thread).await {
                        Some(row) if row.state == pill_proto::ThreadState::Running && row.turn.as_ref().is_some_and(|now| now.to_string() == turn) => {
                            match row.waiting_on.filter(|wait| wait.question == question) {
                                Some(wait) => {
                                    let peer = self.thread_row(&wait.thread).await.map(|peer| peer.state.as_str().to_owned());
                                    let left_ms = wait.ends().map(|until| until.saturating_sub(self.way.clock.now()).max(0));
                                    WaitOver::StillWaits { until: wait.ends(), left_ms, peer }
                                }
                                None => WaitOver::TimedOut,
                            }
                        }
                        Some(_) => WaitOver::TurnEnded,
                        None => WaitOver::TimedOut,
                    },
                    over => over,
                }
            }
            // Its turn runs, and no longer waits on it: its outcome is on
            // its way from the record to the runner, read in a moment.
            (None, Some(turn)) => watch.until(question, Some(&turn), PEER_SETTLE_GRACE).await,
            // No turn runs (or the record could not be read): what was
            // settled already, else the turn is over.
            (_, None) => match watch.until(question, None, std::time::Duration::ZERO).await {
                WaitOver::TimedOut | WaitOver::TurnEnded if asker.is_some() => WaitOver::TurnEnded,
                over => over,
            },
        }
    }
}

/// How much longer than the record's `until` a blocking peer question's
/// call waits for the record's tick to end it, before it ends the wait
/// itself.
const PEER_WAIT_MARGIN: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a blocking peer question's call waits for an outcome the record
/// has already written to reach it through the runner.
const PEER_SETTLE_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// How long a blocking peer question's call may still be held at `now`,
/// of the `most` one call is: what is left of it since its node made it
/// (`call_at`). A call with no time of its own (`call_at` not after 0) has
/// all of it.
fn peer_call_slice(now: pill_proto::Millis, call_at: pill_proto::Millis, most: pill_proto::Millis) -> pill_proto::Millis {
    let elapsed = if call_at > 0 { now.saturating_sub(call_at).clamp(0, most) } else { 0 };
    most - elapsed
}

/// A blocking `thread_ask_peer` call's answer: what the record said of the
/// question (`output`, `revision`), and how the wait ended: `answered`
/// with the peer's `answer` and who gave it (`by`), `unanswered` with
/// `why`, `waited` with `why` (no answer yet, or the asking turn ended), or
/// `waiting` once the call held its most while the turn still waits, with
/// the wait's `until` and `left_ms` (`null`: no end of its own) and the
/// asked thread's `peer_state`; a later answer to a question still open
/// still reaches the asker.
fn peer_wait_answer(mut answer: Value, question: &str, over: crate::peer_waits::WaitOver) -> Value {
    use crate::peer_waits::{PeerOutcome, WaitOver};
    answer["question"] = json!(question);
    answer["op"] = json!(crate::ops::peer_handle(question));
    let (status, more) = match over {
        WaitOver::Settled(PeerOutcome::Answered { by, text }) => ("answered", json!({ "by": by, "answer": text })),
        WaitOver::Settled(PeerOutcome::Unanswered { by, text }) => ("unanswered", json!({ "by": by, "why": text })),
        WaitOver::Settled(PeerOutcome::Waited { why }) => ("waited", json!({ "why": why })),
        WaitOver::TurnEnded => ("waited", json!({ "why": "the asking turn ended" })),
        WaitOver::GivenUp => ("waited", json!({ "why": "the call was given up; a later answer comes into the turn" })),
        WaitOver::TimedOut => ("waited", json!({ "why": "no answer yet" })),
        WaitOver::StillWaits { until, left_ms, peer } => (
            "waiting",
            json!({
                "until": until,
                "left_ms": left_ms,
                "peer_state": peer,
                "why": "your turn still waits for it: this call held as long as one call may, and its answer comes into your turn meanwhile. To go on waiting, ask the same again (same thread, same words) with `blocking: true`: it is not asked twice; pass `left_ms` as `wait` to keep the original deadline, or leave `wait` out to wait with no end. To stop waiting, ask the same with `blocking: false`; a later answer still arrives",
            }),
        ),
    };
    answer["status"] = json!(status);
    if let (Some(answer), Value::Object(more)) = (answer.as_object_mut(), more) {
        answer.extend(more);
    }
    answer
}

/// A tools order's id: what the runner reads the node's answer by
/// (`tools`, the thread, then the list's name, which it keeps as what the
/// node holds).
fn tools_order_id(thread: &ThreadId, name: &str) -> String {
    format!("tools:{thread}:{name}")
}

/// The name each thread's list goes to its node under: its digest and a
/// generation, `{digest}.{run}.{n}`. A thread asked for the same list as the
/// one it was last named keeps that name; any other list is given a new
/// generation, even one it was named before. `run` is drawn fresh each time
/// the hub starts, so no name made after a restart is one made before it.
/// The first time a thread is named after a restart, the name its node was
/// last said to hold is kept when it is a generation of the same list
/// ([`digest_in`]), so nothing is sent again. A bare digest, as a hub from
/// before generations named it, is never kept: such a hub could record one
/// list while its node held another, so the thread's list goes once more
/// under a new generation, which puts the node right; from then on it is
/// kept across restarts like any other. A name its node did not take is
/// spent ([`Generations::spend`]): the list goes again under a new one.
struct Generations {
    run: String,
    named: Mutex<Named>,
}

#[derive(Default)]
struct Named {
    /// The next generation.
    next: u64,
    /// Each thread's last named digest, and the name it went under.
    last: HashMap<ThreadId, (String, String)>,
}

impl Generations {
    fn new() -> Generations {
        let mut bytes = [0u8; 8];
        if getrandom::fill(&mut bytes).is_err() {
            // No randomness: the moment it started still differs run to run.
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|at| at.as_nanos()).unwrap_or_default();
            bytes = (now as u64).to_be_bytes();
        }
        let run = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        Generations { run, named: Mutex::new(Named { next: 1, last: HashMap::new() }) }
    }

    fn named(&self) -> std::sync::MutexGuard<'_, Named> {
        self.named.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The name `thread`'s list with `digest` already goes under: the one
    /// this run gave it, or (not named yet this run) `held` when that is a
    /// generation of this list, never a bare digest. None: it has no name
    /// yet. Names nothing.
    fn peek(&self, thread: &ThreadId, digest: &str, held: impl FnOnce() -> Option<String>) -> Option<String> {
        // A spent name's digest is empty: no list's is ([`Generations::spend`]).
        debug_assert!(!digest.is_empty(), "a list's digest is never empty");
        match self.named().last.get(thread) {
            Some((sent, name)) => (sent == digest).then(|| name.clone()),
            None => held().filter(|held| digest_in(held) == Some(digest)),
        }
    }

    /// The name `thread`'s list with `digest` goes under. `held` is the
    /// name its node was last said to hold, asked only when this run has
    /// not named the thread yet, and kept only when it is a generation of
    /// this list: a bare digest gets a new generation.
    fn name(&self, thread: &ThreadId, digest: &str, held: impl FnOnce() -> Option<String>) -> String {
        debug_assert!(!digest.is_empty(), "a list's digest is never empty");
        let mut named = self.named();
        match named.last.get(thread) {
            Some((sent, name)) if sent == digest => return name.clone(),
            Some(_) => {}
            None => {
                if let Some(held) = held().filter(|held| digest_in(held) == Some(digest)) {
                    named.last.insert(thread.clone(), (digest.to_owned(), held.clone()));
                    return held;
                }
            }
        }
        let name = format!("{digest}.{}.{}", self.run, named.next);
        named.next += 1;
        named.last.insert(thread.clone(), (digest.to_owned(), name.clone()));
        name
    }

    /// `name`, the thread's last, was not taken by its node: it is spent.
    /// Its digest is cleared, and no list has an empty digest, so nothing
    /// is looked up under it again and the thread's next list, the same one
    /// too, gets a new generation. The thread stays named this run, so the
    /// name its node was last said to hold is not taken up in its place
    /// either. Any other name is left as it is: a newer one was made since.
    fn spend(&self, thread: &ThreadId, name: &str) {
        if let Some((digest, last)) = self.named().last.get_mut(thread) {
            if last == name {
                digest.clear();
            }
        }
    }
}

/// The digest a list's name is for, when the name has a generation
/// (`{digest}.{run}.{n}`, as [`Generations::name`] makes it): all of it
/// before the generation. None for a bare digest, as a hub from before
/// generations named it, or for a name with any part empty.
fn digest_in(name: &str) -> Option<&str> {
    let (digest, generation) = name.split_once('.')?;
    let (run, n) = generation.split_once('.')?;
    let whole = !digest.is_empty() && !run.is_empty() && !n.is_empty() && n.bytes().all(|byte| byte.is_ascii_digit());
    whole.then_some(digest)
}

fn digest_of(list: &[ToolSpec]) -> String {
    let held = serde_json::to_vec(list).unwrap_or_default();
    Sha256::digest(&held).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// The id prefix an id's schema stands for, when it is an integration's.
fn integration_prefix(pattern: &str) -> Option<&'static str> {
    let rest = pattern.strip_prefix('^')?;
    [ConnectionId::PREFIX, GitAccountId::PREFIX].into_iter().find(|prefix| rest.starts_with(prefix))
}

/// Whether a tool's input names a connection or a Git account anywhere.
pub fn names_integrations(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.get("pattern").and_then(Value::as_str).is_some_and(|pattern| integration_prefix(pattern).is_some()) || map.values().any(names_integrations)
        }
        Value::Array(items) => items.iter().any(names_integrations),
        _ => false,
    }
}

/// The id a command makes, at the top of its input (`connection_make`'s,
/// `git_account_add`'s): a new row's, never one already there, so a new
/// one there is no integration the thread is not offered.
const MADE_ID: &str = "id";

/// Whether a command's input makes an integration: its [`MADE_ID`] is a
/// connection's or a Git account's. The tools it picks (`Tools::makes`)
/// have their made id let through to the record ([`refused_integration`]'s
/// `made`), so of every tool offered they must be the record's
/// `pill_record::MADE_ID_COMMANDS`. The record refuses a thread's chosen
/// id for every command that makes a new row (`CHOSEN_ID_REFUSED`), these
/// two among them; the list stays pinned so what the hub lets through
/// (`not_offered`, `makes_integration`) never drifts from what the record
/// names as making an integration. A test pins the two together.
pub fn makes_integration(input: &Value) -> bool {
    input.get("properties").and_then(|properties| properties.get(MADE_ID)).is_some_and(names_integrations)
}

/// What an integration's id says of itself in every tool: the same line
/// for every thread, so no list changes as integrations come and go
/// (which a model's cache of its tools would pay for), and how to see the
/// ones a thread may name.
pub const CONNECTION_ID_SAYS: &str = "Connection id (con_…). List with record_rows(collection: \"connections\").";
/// [`CONNECTION_ID_SAYS`], of a Git account's id.
pub const GIT_ACCOUNT_ID_SAYS: &str = "Git account id (gac_…). List with record_rows(collection: \"git_accounts\").";

/// Every integration's id in a tool's input says what it is and how to
/// list them ([`CONNECTION_ID_SAYS`], [`GIT_ACCOUNT_ID_SAYS`]), after
/// what the field says of itself while both fit
/// [`FIELD_DESCRIPTION_CHARS`]. The new id a command makes
/// ([`MADE_ID`]) is left as it is: it is no integration there yet.
fn say_how_integrations_are_listed(input: &mut Value) {
    let makes = makes_integration(input);
    let Value::Object(map) = input else { return };
    for (key, inner) in map.iter_mut() {
        match (key.as_str(), inner) {
            ("properties", Value::Object(properties)) => {
                for (name, property) in properties.iter_mut() {
                    if !(makes && name == MADE_ID) {
                        say_how_listed(property);
                    }
                }
            }
            (_, inner) => say_how_listed(inner),
        }
    }
}

/// [`say_how_integrations_are_listed`], anywhere inside a tool's input.
fn say_how_listed(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(prefix) = map.get("pattern").and_then(Value::as_str).and_then(integration_prefix) {
                let says = if prefix == ConnectionId::PREFIX { CONNECTION_ID_SAYS } else { GIT_ACCOUNT_ID_SAYS };
                let own = map.get("description").and_then(Value::as_str).map(one_line).unwrap_or_default();
                let said = if own.contains(says) {
                    own
                } else if own.is_empty() {
                    says.to_owned()
                } else {
                    let room = FIELD_DESCRIPTION_CHARS.saturating_sub(says.chars().count() + 1);
                    format!("{} {says}", capped(&own, room))
                };
                map.insert("description".into(), Value::String(said));
                return;
            }
            map.values_mut().for_each(say_how_listed);
        }
        Value::Array(items) => items.iter_mut().for_each(say_how_listed),
        _ => {}
    }
}

/// Why a thread offered `offers` may not name `id`, an integration's id,
/// if it may not; `made` when it is the id a command makes ([`MADE_ID`]).
///
/// One it is offered: nothing. One it is not across a sealed wall, either
/// way (a sealed compartment's it is outside, or, for a thread that is
/// sealed or has a sealed side, any one that does not cover it, open ones
/// too: `crate::scope::work_out`), and one that is not there at all are
/// answered alike, word for word but the id: as the record answers an id
/// it does not have (`Rejected::NotFound`), so neither is ever told apart
/// from no integration at all. Any other one it is not offered (an open
/// thread's, of an open one) says why. The id a
/// command makes is let through, whatever it is: the record refuses a
/// thread's with the same words for every id
/// (`pill_record::MADE_ID_REFUSED`), where an answer here would tell a
/// sealed one from a free one. Every refusal ends with what the thread
/// is offered of that kind ([`offered_of_kind`]), the same whatever was
/// named, so the next call can name one of those.
pub fn refused_integration(offers: &ThreadOffers, id: &str, made: bool) -> Option<String> {
    if made || offers.offers(id) {
        return None;
    }
    let why = match offers.not.get(id) {
        Some(why) => why.clone(),
        None => not_there(id),
    };
    Some(format!("{why}\n{}", offered_of_kind(offers, id)))
}

/// What the record says of an integration's id it does not have
/// (`crate::scope::not_found` says the same of one across a sealed wall,
/// either way).
fn not_there(id: &str) -> String {
    let kind = if id.starts_with(ConnectionId::PREFIX) { pill_proto::RowKind::Connection } else { pill_proto::RowKind::GitAccount };
    refusal(&Rejected::NotFound { row: pill_proto::RowRef::new(kind, id.to_owned()) })
}

/// The integrations of `id`'s kind (connections, or Git accounts) a thread
/// is offered, each by its name and id; or that it is offered none.
pub fn offered_of_kind(offers: &ThreadOffers, id: &str) -> String {
    let (prefix, kind) = if id.starts_with(ConnectionId::PREFIX) { (ConnectionId::PREFIX, "connections") } else { (GitAccountId::PREFIX, "Git accounts") };
    let here: Vec<String> = offers.offered.iter().filter(|named| named.id.starts_with(prefix)).map(|named| format!("`{}` ({})", named.name, named.id)).collect();
    if here.is_empty() {
        format!("No {kind} are offered to this thread.")
    } else {
        format!("The {kind} offered to this thread: {}.", here.join("; "))
    }
}

/// The integration ids a call's arguments name, wherever they are.
/// Each is given as the record keeps it ([`canonical_integration`]), so a
/// spelling it also reads (`con_…` in lower case) is checked as the id it
/// is.
fn integrations_named(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => {
            if let Some(id) = canonical_integration(text) {
                out.push(id);
            }
        }
        Value::Object(map) => map.values().for_each(|inner| integrations_named(inner, out)),
        Value::Array(items) => items.iter().for_each(|inner| integrations_named(inner, out)),
        _ => {}
    }
}

/// A connection's or a Git account's id as the record keeps it, when
/// `text` is one in any spelling the record reads; None for anything else.
fn canonical_integration(text: &str) -> Option<String> {
    ConnectionId::parse(text).map(|id| id.to_string()).or_else(|_| GitAccountId::parse(text).map(|id| id.to_string())).ok()
}

/// A refusal as a harness reads it: the reason in words, and under it the
/// refusal whole, which for some says what is missing and shows an example.
pub(crate) fn refusal(rejected: &Rejected) -> String {
    match serde_json::to_string(rejected) {
        Ok(whole) => format!("{rejected}\n{whole}"),
        Err(_) => rejected.to_string(),
    }
}

/// The most bytes one `ToolResult` frame may take as sent (compact JSON):
/// half of the 16 MiB a node's WebSocket takes in one frame (tungstenite's
/// default `max_frame_size`). A larger frame makes the node drop its link,
/// call again on reconnect and be sent the same frame, round and round.
pub const MAX_TOOL_RESULT_FRAME_BYTES: usize = 8 << 20;

/// The most characters of a tool's name a replacement error says.
const GUARD_TOOL_CHARS: usize = 64;

/// The id the answer to `frame` goes under: the call's own, the same
/// however often it is sent.
fn result_id(frame: &ToolCallFrame) -> String {
    format!("tool-result:{}:{}", frame.thread, frame.call)
}

/// [`bounded_result_with_id`], under the call's own id ([`result_id`]).
fn bounded_result(frame: &ToolCallFrame, content: String, error: Option<String>, images: Vec<ToolResultImage>) -> (String, String, Option<String>, Vec<ToolResultImage>) {
    bounded_result_with_id(frame, result_id(frame), content, error, images)
}

/// The `ToolResult` frame answering `frame` under `id`, serialized once, and the
/// content and error it carries. One over [`MAX_TOOL_RESULT_FRAME_BYTES`]
/// is never sent: a small error in its place says how large it was and how
/// to read less. That replacement is measured too: should even it be over
/// the cap (a call id the node made absurdly long), it goes with an empty
/// id and call, which the node can match to nothing but never drops its
/// link for.
fn bounded_result_with_id(frame: &ToolCallFrame, id: String, content: String, error: Option<String>, images: Vec<ToolResultImage>) -> (String, String, Option<String>, Vec<ToolResultImage>) {
    let mut pictured = !images.is_empty();
    let mut png = images.iter().any(|image| image.media_type == "image/png");
    let whole = HubFrame::ToolResult(ToolResult { id: id.clone(), call: frame.call.clone(), thread: frame.thread.clone(), content, error, images });
    let size = match serde_json::to_string(&whole) {
        Ok(text) if text.len() <= MAX_TOOL_RESULT_FRAME_BYTES => {
            let HubFrame::ToolResult(result) = whole else { unreachable!("built as a tool result") };
            return (text, result.content, result.error, result.images);
        }
        Ok(text) => text.len(),
        Err(_) => 0,
    };
    // A wiki's picture whose bytes stay in the text (an AVIF or an SVG, or
    // any to a node from before image blocks) is a picture too large all the
    // same, whose way on is the picture's, never a narrower query.
    if let HubFrame::ToolResult(ToolResult { content, error: None, .. }) = &whole {
        if !pictured && frame.tool == "wiki_asset_read" {
            pictured = true;
            png = content.contains(r#""media_type":"image/png""#);
        }
    }
    drop(whole);
    let (tool, _) = crate::projection::truncate_utf8_chars(&frame.tool, GUARD_TOOL_CHARS);
    let (call, _) = crate::projection::truncate_utf8_chars(&frame.call, GUARD_TOOL_CHARS);
    eprintln!(
        "pill-hub: tool result for {tool} ({size} bytes) exceeded WS frame cap ({MAX_TOOL_RESULT_FRAME_BYTES} bytes); returning error instead of poisoning node link (thread {} call {call})",
        frame.thread
    );
    // A picture too large to carry: dropped with the rest, saying the way
    // its tool has to a smaller one or to the file itself, if any
    // ([`picture_over_cap`]).
    let error = Some(if pictured {
        picture_over_cap(&frame.tool, &tool, size, png)
    } else {
        format!("tool `{tool}` returned {size} bytes, exceeding the {} MiB transport limit; narrow your query using limit/cursor/view/id or read a smaller slice", MAX_TOOL_RESULT_FRAME_BYTES >> 20)
    });
    let small = ToolResult { id, call: frame.call.clone(), thread: frame.thread.clone(), content: String::new(), error, images: Vec::new() };
    let text = serde_json::to_string(&HubFrame::ToolResult(small.clone())).unwrap_or_default();
    if text.len() <= MAX_TOOL_RESULT_FRAME_BYTES {
        return (text, small.content, small.error, Vec::new());
    }
    let bare = ToolResult { id: String::new(), call: String::new(), ..small };
    let text = serde_json::to_string(&HubFrame::ToolResult(bare.clone())).unwrap_or_default();
    (text, bare.content, bare.error, Vec::new())
}

/// What a result whose picture is over [`MAX_TOOL_RESULT_FRAME_BYTES`]
/// says instead, by the tool that gave it (`said` its name as told): for
/// `attachment_picture`, `wiki_asset_read` and `deliverable_inspect`, the
/// way to a smaller one (`max_px`, a PNG's alone) and to the file itself
/// (`attachment_save`, `wiki_asset_save`, `deliverable_save`); for any
/// other, the limit alone, never a way it does not have.
fn picture_over_cap(called: &str, said: &str, size: usize, png: bool) -> String {
    let over = format!("tool `{said}` returned a picture of {size} bytes, exceeding the {} MiB transport limit", MAX_TOOL_RESULT_FRAME_BYTES >> 20);
    let save = match called {
        "attachment_picture" => crate::file_save::ATTACHMENT_SAVE,
        "wiki_asset_read" => crate::file_save::WIKI_ASSET_SAVE,
        crate::deliverables::INSPECT => crate::deliverables::SAVE,
        _ => return over,
    };
    let smaller = if png { "ask a smaller one with `max_px`, or " } else { "" };
    format!("{over}; {smaller}save it to your folder with `{save}`")
}

/// A call's answer as kept, to answer the same call again: its content,
/// its error, and the pictures carried beside it.
type KeptAnswer = (String, Option<String>, Vec<ToolResultImage>);

/// The tools whose answer holds a picture's bytes in `bytes_b64`, moved
/// out of the text into [`ToolResult::images`] for a node that says
/// [`TOOL_RESULT_IMAGES_FEATURE`] ([`split_images`]), whether called by
/// name or through `tool_run` (by then its frame is the tool it names).
/// `deliverable_inspect` answers with `bytes_b64` for a raster deliverable
/// alone; its other answers are left whole.
pub const IMAGE_RESULT_TOOLS: &[&str] = &["attachment_picture", "wiki_asset_read", "assistant_request_attachment", crate::deliverables::INSPECT];

/// The pictures an MCP client is given as an image block: rasters alone,
/// never SVG (which a client may run) or anything else.
pub const IMAGE_RESULT_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

/// A picture's bytes taken out of `content`, a tool of
/// [`IMAGE_RESULT_TOOLS`]'s answer, when it is a JSON object whose
/// `media_type` is one of [`IMAGE_RESULT_TYPES`] and whose `bytes_b64` is
/// text: `bytes_b64` left out of `content`, the rest of it as it was. Any
/// other answer (another tool's, an SVG, one not JSON) is left whole, and
/// nothing taken.
fn split_images(tool: &str, content: &mut String) -> Vec<ToolResultImage> {
    if !IMAGE_RESULT_TOOLS.contains(&tool) {
        return Vec::new();
    }
    let Ok(Value::Object(mut answer)) = serde_json::from_str::<Value>(content) else { return Vec::new() };
    let Some(media_type) = answer.get("media_type").and_then(Value::as_str).filter(|media| IMAGE_RESULT_TYPES.contains(media)).map(str::to_owned) else { return Vec::new() };
    if !answer.get("bytes_b64").is_some_and(|bytes| bytes.as_str().is_some_and(|bytes| !bytes.is_empty())) {
        return Vec::new();
    }
    let Some(Value::String(data)) = answer.remove("bytes_b64") else { return Vec::new() };
    *content = Value::Object(answer).to_string();
    vec![ToolResultImage { media_type, data }]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hub whose tool list is still being made (its first thread starts)
    /// keeps no other hub of the process from what it offers: what they
    /// share ([`crate::runner::prompt::offered_by`]) is never held meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hub_making_its_tools_holds_up_no_other_hub() {
        use std::sync::mpsc;
        let dir = std::env::temp_dir().join(format!("pill-hub-offered-by-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let of = hub.tools.clone();
        let (begun, making) = mpsc::channel::<()>();
        let (finish, finished) = mpsc::channel::<()>();
        let finished = Mutex::new(finished);
        let slow = Tools::lazy(of.way.clone(), of.transcripts.clone(), of.outbox.clone(), of.past.clone(), of.decider.clone(), move || {
            let _ = begun.send(());
            let _ = finished.lock().unwrap().recv();
            Catalog::build(None)
        }, of.surfaces);
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let first = std::thread::spawn({ let (slow, thread) = (slow.clone(), thread.clone()); move || crate::runner::prompt::offered_by(&slow, &thread) });
        making.recv_timeout(std::time::Duration::from_secs(60)).expect("the first look makes the list");
        let (say, said) = mpsc::channel();
        let second = std::thread::spawn(move || { let _ = say.send(Arc::strong_count(&crate::runner::prompt::offered_by(&of, &thread))); });
        let answered = said.recv_timeout(std::time::Duration::from_secs(60));
        assert!(!slow.catalog_is_made(), "the first is still at it");
        finish.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        assert!(answered.is_ok(), "the second hub waited for the first one's list");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// VP-1: a hub with no Vault password lists its tools without a word of
    /// it; one with it, `ask_raise`'s part and the link's `mode`. Nothing
    /// else of any tool differs, and what a call is read against never does.
    #[test]
    fn the_vault_password_is_in_no_tool_until_it_is_offered() {
        let (on, off) = (Catalog::build(None), Catalog::build(None).without_vault_password());
        assert_eq!(on.schemas, off.schemas);
        assert_ne!(on.digest, off.digest);
        let mut differ = Vec::new();
        for (with, without) in on.list.iter().zip(&off.list) {
            assert_eq!((&with.name, &with.description), (&without.name, &without.description));
            let said = serde_json::to_string(without).unwrap();
            for word in ["vault_unlock", "vault_password", "Vault password"] {
                assert!(!said.contains(word), "{} says `{word}`", without.name);
            }
            // The link's other mode, a card's share, is none of the Vault's.
            if with.name == "secret_intake_link" {
                assert_eq!(without.input["properties"]["mode"]["enum"], json!(["card_approve"]));
            }
            if with.input != without.input {
                differ.push(with.name.as_str());
            }
        }
        differ.sort_unstable();
        assert_eq!(differ, ["ask_raise", "secret_intake_link"]);
        assert!(off.list.iter().any(|tool| tool.name == "secret_intake_link" && tool.input["properties"]["name"].is_object()));
    }

    /// PC-2 N3d: a hub with cards off says nothing of approving a card's
    /// share on a link; its Vault password's modes stand, and with neither
    /// the link has no `mode` to say. What a call is read against is the same.
    #[test]
    fn a_card_shares_link_is_in_no_tool_with_cards_off() {
        let mode = |catalog: &Catalog| catalog.list.iter().find(|tool| tool.name == "secret_intake_link").unwrap().input["properties"].get("mode").map(|mode| mode["enum"].clone());
        let (on, off) = (Catalog::build(None), Catalog::build(None).without_cards());
        assert_eq!(mode(&on), Some(json!(["vault_unlock", "vault_password_setup", "card_approve"])));
        assert_eq!(mode(&off), Some(json!(["vault_unlock", "vault_password_setup"])));
        assert!(!serde_json::to_string(&off.list).unwrap().contains("card_approve"));
        assert_eq!(on.schemas["secret_intake_link"], off.schemas["secret_intake_link"]);
        assert_eq!(mode(&Catalog::build(None).without_vault_password().without_cards()), None);
        assert_eq!(mode(&Catalog::build(None).without_cards().without_vault_password()), None);
    }

    /// NI-W4: a hub that offers no secret leases lists its tools without the
    /// two arguments that take one. Nothing else of any tool differs, and
    /// what a call is read against never does.
    #[test]
    fn the_arguments_that_take_a_lease_are_in_no_tool_until_leases_are_offered() {
        let (on, off) = (Catalog::build(None), Catalog::build(None).without_vault_leases());
        assert_eq!(on.schemas, off.schemas);
        assert_ne!(on.digest, off.digest);
        assert_eq!(on.list.len(), off.list.len());
        let mut differ = Vec::new();
        for (with, without) in on.list.iter().zip(&off.list) {
            assert_eq!((&with.name, &with.description), (&without.name, &without.description));
            if with.input != without.input {
                let mut less = with.input.clone();
                let taken = ["secret_lease", "secret_leases"].map(|field| less["properties"].as_object_mut().unwrap().remove(field).is_some());
                assert_eq!(less, without.input, "{}", with.name);
                differ.push((with.name.as_str(), taken));
            }
        }
        differ.sort_unstable();
        assert_eq!(differ, [(crate::integrations::EXEC_TOOL, [true, false]), ("job_start", [false, true])]);
    }

    /// C12: a hub that does not offer snippets lists neither tool of theirs
    /// and names no `snippets` in `record_rows`; one that does, both. No
    /// other tool differs, and what a call is read against never does. Both
    /// are deferred: a project's thread's and Home's, never a contact's, and
    /// held from a thread that only reads.
    #[test]
    fn the_snippet_tools_are_in_no_list_until_they_are_offered() {
        let (on, off) = (Catalog::build(None), Catalog::build(None).without_synced_snippets());
        assert_eq!(on.schemas, off.schemas);
        assert_ne!(on.digest, off.digest);
        let mut kept = off.list.iter();
        let mut differ = Vec::new();
        for with in &on.list {
            if SNIPPET_TOOLS.contains(&with.name.as_str()) {
                continue;
            }
            let without = kept.next().expect("every other tool is listed still, in its place");
            assert_eq!((&with.name, &with.description), (&without.name, &without.description));
            if with.input != without.input {
                differ.push(with.name.as_str());
            }
        }
        assert!(kept.next().is_none());
        assert_eq!(differ, [RECORD_ROWS]);
        for list in [&off.list, &off.sandbox_list] {
            for tool in list.iter() {
                assert!(!SNIPPET_TOOLS.contains(&tool.name.as_str()), "{}", tool.name);
                assert!(!tool.input.to_string().contains("\"snippets\""), "{} names them", tool.name);
            }
        }
        let rows = on.list.iter().find(|tool| tool.name == RECORD_ROWS).unwrap();
        assert!(rows.input.to_string().contains("\"snippets\""));
        for name in SNIPPET_TOOLS {
            assert!(on.list.iter().any(|tool| tool.name == *name), "{name}");
            for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
                assert!(allowed(name, &caller), "{name} for {caller:?}");
            }
            let trusted = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
            assert!(!allowed(name, &AssistantCaller::Contact(trusted.into())), "{name} for a contact");
            assert!(READS_ONLY_HELD.contains(name) && reads_only_refused(name) == SNIPPETS_READS_ONLY_REFUSED, "{name}");
        }
    }

    /// The snippet tools are found by what a composer's `/` list is called.
    #[test]
    fn the_snippet_tools_are_found_by_their_other_names() {
        let catalog = Catalog::build(None);
        for query in ["snippet", "snippets", "save a slash prompt", "prompt template", "slash"] {
            let found = find(catalog.list(), &[], query, None);
            let names: Vec<&str> = found["matches"].as_array().unwrap().iter().filter_map(|one| one["name"].as_str()).collect();
            assert!(names.contains(&"snippet_save"), "`{query}` finds {names:?}");
        }
    }

    /// A hub that does not offer the appearance settings lists
    /// `member_set_ui_prefs` with nothing of them, its definitions
    /// included. No other tool differs, and what a call is read against
    /// never does.
    #[test]
    fn appearance_is_in_no_tool_until_it_is_offered() {
        let (on, off) = (Catalog::build(None), Catalog::build(None).without_appearance());
        assert_eq!(on.schemas, off.schemas);
        assert_ne!(on.digest, off.digest);
        assert_eq!(on.list.len(), off.list.len());
        let mut differ = Vec::new();
        for (with, without) in on.list.iter().zip(&off.list) {
            assert_eq!((&with.name, &with.description), (&without.name, &without.description));
            if with.input != without.input {
                let mut less = with.input.clone();
                assert!(less["properties"].as_object_mut().unwrap().remove("appearance").is_some());
                assert_eq!(less["properties"], without.input["properties"], "{}", with.name);
                differ.push(with.name.as_str());
            }
        }
        assert_eq!(differ, ["member_set_ui_prefs"]);
        let said = serde_json::to_string(off.list.iter().find(|tool| tool.name == "member_set_ui_prefs").unwrap()).unwrap();
        for word in ["appearance", "theme", "Palette", "$defs"] {
            assert!(!said.contains(word), "it says `{word}`: {said}");
        }
    }

    /// MCP tool parity Wave 1: every integration management tool, setup
    /// tool and read is offered once, never in any tier's core list (found
    /// with `tool_find`), never to a project's Hive or worker yet; answering
    /// a thread's request is the owner's assistant family's alone.
    #[test]
    fn integrations_wave_1_tools_are_lazy_and_held_to_their_callers() {
        let catalog = Catalog::build(None);
        let names: Vec<&str> = catalog.list().iter().map(|tool| tool.name.as_str()).collect();
        let mut once = names.clone();
        once.sort_unstable();
        once.dedup();
        assert_eq!(once.len(), names.len(), "each tool is offered once");
        assert_eq!(names.iter().filter(|name| **name == crate::integrations::CATALOG_TOOL).count(), 1, "the catalog read is the hub's own tool");
        let managed = [
            "integration_connect",
            "integration_update",
            "integration_disconnect",
            "integration_profile_add",
            "integration_profile_update",
            "integration_profile_remove",
            "integration_set_access",
            "integration_revoke_once",
            "integration_install",
            "integration_profile_secret_set",
            "integration_profile_secret_clear",
            "integration_plugin_add",
            "integration_plugin_approve",
            "integration_plugin_remove",
            "integration_resolve_access_request",
            "integration_profile_secrets_status",
        ];
        let workers = [AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }];
        for name in managed.iter().copied().chain(crate::integrations::SETUP_TOOLS) {
            assert!(names.contains(&name), "{name} is offered");
            for caller in [AssistantCaller::Owner, AssistantCaller::Work, AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: false }] {
                assert!(!listed(name, &caller), "{name} is in no core list");
            }
            for caller in &workers {
                assert!(!allowed(name, caller), "{name} is not a project's Hive's or worker's yet");
            }
        }
        assert!(allowed("integration_resolve_access_request", &AssistantCaller::Owner));
        assert!(!allowed("integration_resolve_access_request", &AssistantCaller::Work));
        for name in ["integration_install", "integration_plugin_add", crate::integrations::PROFILE_TEST_TOOL] {
            assert!(allowed(name, &AssistantCaller::Owner) && allowed(name, &AssistantCaller::Work), "{name}");
        }
        // Never a secret's value (nor a screen's host proof) in any of their
        // schemas' fields.
        fn keys(schema: &Value, out: &mut Vec<String>) {
            match schema {
                Value::Object(map) => {
                    if let Some(Value::Object(properties)) = map.get("properties") {
                        out.extend(properties.keys().cloned());
                    }
                    map.values().for_each(|value| keys(value, out));
                }
                Value::Array(values) => values.iter().for_each(|value| keys(value, out)),
                _ => {}
            }
        }
        for tool in catalog.list().iter().filter(|tool| tool.name.starts_with("integration_")) {
            let mut said = Vec::new();
            keys(&tool.input, &mut said);
            for field in &said {
                assert!(!pill_proto::SECRET_FIELDS.contains(&field.as_str()) && field != "secrets" && field != "host_proof", "{} takes `{field}`", tool.name);
            }
        }
    }

    /// Review 1 minor: `par_filter_map` is `iter().filter_map` exactly, in
    /// order, for every length around where it starts splitting (twice the
    /// threads) and past it, with nothing kept, everything kept, and some.
    #[test]
    fn par_filter_map_is_filter_map_in_order() {
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get).clamp(1, 8);
        let mut lengths: Vec<usize> = (0..=3 * threads + 2).collect();
        lengths.extend([2 * threads - 1, 2 * threads, 2 * threads + 1, 97, 1000, 1001]);
        let keeps: [fn(&u32) -> Option<u64>; 3] = [|_| None, |n| Some(u64::from(*n) * 3), |n| (n % 3 != 1).then(|| u64::from(*n) + 7)];
        for len in lengths {
            let items: Vec<u32> = (0..len as u32).map(|n| n.wrapping_mul(2_654_435_761) % 10_007).collect();
            for keep in keeps {
                let want: Vec<u64> = items.iter().filter_map(keep).collect();
                assert_eq!(par_filter_map(&items, keep), want, "len {len}");
            }
        }
    }

    /// The feature gate (rul_01MAFX9ZXVFWGQM53Z7D8MF2EC): a hub with cards
    /// off has no card tool, listed, found or run; with them on it has each,
    /// and nothing agents read of the one that sets how cards reach a contact
    /// names a card app (ask_01MAFG7M4GMRZ05E1PCHYHAKVS). Nothing else differs.
    #[test]
    fn the_card_tools_are_in_the_catalog_only_with_cards_on() {
        let (off, on) = (Catalog::build(None).without_cards(), Catalog::build(None));
        assert_eq!(tool_name("contact_channel.cards_set"), crate::cards::SET_FOR_CONTACT);
        assert_eq!(tool_name("card.set_public_links"), crate::cards::SET_PUBLIC_LINKS);
        let tools: Vec<&str> = crate::cards::TOOLS.into_iter().chain([crate::cards::SET_PUBLIC_LINKS, crate::cards::SET_FOR_CONTACT]).collect();
        for tool in &tools {
            assert!(!off.list.iter().any(|spec| spec.name == *tool), "{tool} is listed with cards off");
            assert!(!off.commands.contains_key(*tool) && !off.schemas.contains_key(*tool), "{tool} runs with cards off");
            assert!(on.list.iter().any(|spec| spec.name == *tool) && on.schemas.contains_key(*tool), "{tool}");
        }
        let spec = on.list.iter().find(|spec| spec.name == crate::cards::SET_FOR_CONTACT).unwrap();
        let said = serde_json::to_string(spec).unwrap().to_lowercase();
        for never in ["imessage", "card app", "app card", "app_installed", "spectrum", "appdrop"] {
            assert!(!said.contains(never), "it names {never:?}: {said}");
        }
        assert!(said.contains("cards_mode") && said.contains("plain_link"), "{said}");
        let rest = on.list.iter().filter(|spec| !tools.contains(&spec.name.as_str()));
        let differ: Vec<&str> = off.list.iter().zip(rest).filter(|(off, on)| off != on).map(|(off, _)| off.name.as_str()).collect();
        assert_eq!(off.list.len() + tools.len(), on.list.len());
        assert_eq!(differ, ["channel_send", "contact_update", "secret_intake_link"], "nothing else differs");
        // Off: none names cards. On: each does.
        let said = |catalog: &Catalog, tool: &str| serde_json::to_string(catalog.list.iter().find(|spec| spec.name == tool).unwrap()).unwrap();
        for (tool, words) in [("channel_send", "crd_"), ("contact_update", "cards_public_links"), ("secret_intake_link", "card_approve")] {
            assert!(!said(&off, tool).contains(words), "{}", said(&off, tool));
            assert!(said(&on, tool).contains(words), "{}", said(&on, tool));
        }
        let files = |catalog: &Catalog| catalog.list.iter().find(|spec| spec.name == "channel_send").unwrap().input["properties"]["attachments"].clone();
        assert_eq!(files(&off)["description"], json!(CHANNEL_SEND_FILES_SAY));
        // Read as before, whatever is said.
        assert!(off.schemas["contact_update"].schema()["properties"].get("cards_public_links").is_some());
    }

    /// HC-1E: the catalog made once, its parts on threads of their own, is
    /// exactly what the hub made before, list by list: every tool in the
    /// same order with the same schema (so the same digest a node checks),
    /// every argument schema, and the same commands, reads and sets. With
    /// an `only` list too.
    #[test]
    fn the_catalog_made_once_is_what_each_list_makes_apart() {
        for only in [None, Some(vec!["item.file".to_owned(), "board.read".to_owned(), "consult.model".to_owned(), "sandbox.preview".to_owned()])] {
            let only = only.as_deref();
            let catalog = Catalog::build(only);
            let offered = offered(only);
            let reads = read_tools(only);
            let hub = hub_tools(only);
            let sandbox = sandbox_read_tools();
            let mut list: Vec<ToolSpec> = offered.iter().map(|(tool, _)| tool.clone()).collect();
            list.extend(reads.iter().map(|(tool, _)| tool.clone()));
            list.extend(hub.clone());
            assert_eq!(catalog.list, list, "{only:?}");
            assert_eq!(catalog.digest, digest_of(&list));
            let mut schemas = argument_schemas(&offered, &reads, &hub);
            schemas.extend(argument_schemas(&[], &sandbox, &[]));
            let read_against: HashMap<String, crate::tool_args::CoerceSchema> = schemas.iter().map(|(tool, schema)| (tool.clone(), crate::tool_args::CoerceSchema::of(schema))).collect();
            assert_eq!(catalog.schemas, read_against);
            let commands: HashMap<String, &'static str> = offered.iter().map(|(tool, command)| (tool.name.clone(), *command)).collect();
            assert_eq!(catalog.commands, commands);
            let read_names: HashMap<String, &'static str> = reads.iter().chain(sandbox.iter()).map(|(tool, read)| (tool.name.clone(), *read)).collect();
            assert_eq!(catalog.reads, read_names);
            let sandbox_list: Vec<ToolSpec> = sandbox.iter().filter(|(_, read)| only.is_none_or(|only| named(only, read))).map(|(tool, _)| tool.clone()).collect();
            assert_eq!(catalog.sandbox_list, sandbox_list);
            assert_eq!(catalog.integration_reads, by_whole_schema(reads.iter().map(|(tool, _)| tool), &schemas, names_integrations));
            assert_eq!(catalog.makes, by_whole_schema(offered.iter().map(|(tool, _)| tool), &schemas, makes_integration));
            if only.is_none() {
                assert!(catalog.list.len() > 100 && !catalog.makes.is_empty() && !catalog.integration_reads.is_empty(), "{} tools", catalog.list.len());
            }
        }
    }

    /// A tool withheld is in no list and has no schema, the digest is the
    /// shorter list's, and every other tool is as it was.
    #[test]
    fn a_catalog_withholds_only_the_tools_it_is_told_to() {
        let whole = Catalog::build(None);
        let forge = crate::integrations::git_forge::TOOLS;
        let (list, digest) = (whole.list.clone(), whole.digest.clone());
        let same = whole.withholding(&[]);
        assert_eq!((&same.list, &same.digest), (&list, &digest), "nothing withheld");
        for name in forge {
            assert!(same.schemas.contains_key(name) && list.iter().any(|tool| tool.name == name), "{name}");
        }
        let held = same.withholding(&forge);
        let left: Vec<ToolSpec> = list.into_iter().filter(|tool| !forge.contains(&tool.name.as_str())).collect();
        assert_eq!(held.list, left);
        assert_eq!(held.digest, digest_of(&left));
        assert_ne!(held.digest, digest, "a node is sent the shorter list");
        assert!(forge.iter().all(|name| !held.schemas.contains_key(*name)));
    }

    fn result_call(tool: &str) -> ToolCallFrame {
        ToolCallFrame { call: "c7".into(), thread: ThreadId::parse("thr_01JD0000000000000000000012").unwrap(), tool: tool.into(), arguments: json!({}), at: 0 }
    }

    /// A tool's answer within the frame cap is sent as it is, serialized
    /// once, and kept as it is.
    #[test]
    fn a_tool_result_under_the_frame_cap_is_sent_whole() {
        let call = result_call("items_closed");
        let content = "x".repeat(64 * 1024);
        let (text, kept, error, _) = bounded_result(&call, content.clone(), None, Vec::new());
        assert_eq!(kept, content);
        assert_eq!(error, None);
        let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
        assert_eq!(sent.content, content);
        assert_eq!(sent.call, "c7");
        assert_eq!(sent.id, "tool-result:thr_01JD0000000000000000000012:c7");
        assert_eq!(sent.error, None);
        let (_, _, failed, _) = bounded_result(&call, String::new(), Some("no such item".into()), Vec::new());
        assert_eq!(failed.as_deref(), Some("no such item"), "a small error is sent as it is");
    }

    /// An answer over [`MAX_TOOL_RESULT_FRAME_BYTES`] (content or error) is
    /// never sent: a small error frame (under 1 KiB) says its size and how
    /// to read less, and what is kept for a reconnect's replay is that
    /// error, so the node is never sent the oversized frame again.
    #[test]
    fn a_tool_result_over_the_frame_cap_becomes_a_small_error() {
        let call = result_call("items_closed");
        for (content, error) in [("x".repeat(MAX_TOOL_RESULT_FRAME_BYTES + 1), None), ("y".repeat(16_563_904), None), (String::new(), Some("e".repeat(MAX_TOOL_RESULT_FRAME_BYTES + 10)))] {
            let (text, kept, said, _) = bounded_result(&call, content, error, Vec::new());
            assert!(text.len() < 1024, "{} B", text.len());
            assert!(kept.is_empty(), "nothing of the oversized answer is kept");
            let said = said.expect("an error");
            assert!(said.starts_with("tool `items_closed` returned "), "{said}");
            assert!(said.contains("exceeding the 8 MiB transport limit; narrow your query using limit/cursor/view/id or read a smaller slice"), "{said}");
            let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
            assert_eq!(sent.content, "");
            assert_eq!(sent.error.as_deref(), Some(said.as_str()));
            assert_eq!(sent.call, "c7");
            assert_eq!(sent.thread, call.thread);
            // What `Tools::answer` keeps is sent again as it is on a
            // reconnect's `calls_again` ([`Tools::call`]): still small.
            let (again, _, again_said, _) = bounded_result(&call, kept, Some(said.clone()), Vec::new());
            assert_eq!(again, text);
            assert_eq!(again_said, Some(said));
        }
        // At the cap exactly: still sent whole.
        let overhead = bounded_result(&call, String::new(), None, Vec::new()).0.len();
        let (text, kept, error, _) = bounded_result(&call, "z".repeat(MAX_TOOL_RESULT_FRAME_BYTES - overhead), None, Vec::new());
        assert_eq!(text.len(), MAX_TOOL_RESULT_FRAME_BYTES);
        assert_eq!(kept.len(), MAX_TOOL_RESULT_FRAME_BYTES - overhead);
        assert_eq!(error, None);
        const { assert!(MAX_TOOL_RESULT_FRAME_BYTES < 16 << 20, "under tungstenite's default max_frame_size") };
    }

    /// Native MCP pictures: a safe raster's `bytes_b64` is moved out of
    /// the answer of `attachment_picture`, `wiki_asset_read`,
    /// `assistant_request_attachment` and `deliverable_inspect` alone, the
    /// rest of the JSON kept; an SVG, another tool's answer, text that is
    /// not JSON, bytes that are not text or an inspected deliverable with no
    /// picture in its answer are left whole.
    #[test]
    fn only_safe_rasters_of_picture_tools_are_split_out() {
        for tool in IMAGE_RESULT_TOOLS {
            for media in IMAGE_RESULT_TYPES {
                let mut content = json!({ "attachment": "att_1", "media_type": media, "bytes_b64": "QUJD", "size": 3 }).to_string();
                let images = split_images(tool, &mut content);
                assert_eq!(images, vec![ToolResultImage { media_type: (*media).to_owned(), data: "QUJD".into() }], "{tool} {media}");
                let left: Value = serde_json::from_str(&content).unwrap();
                assert!(left.get("bytes_b64").is_none(), "{tool}: {left}");
                assert_eq!((left["attachment"].as_str(), left["size"].as_u64()), (Some("att_1"), Some(3)));
            }
        }
        let svg = json!({ "media_type": "image/svg+xml", "bytes_b64": "PHN2Zz4=" }).to_string();
        for (tool, content) in [("wiki_asset_read", svg.clone()), ("attachment_file", json!({ "media_type": "image/png", "bytes_b64": "QUJD" }).to_string()), ("attachment_picture", "not json".into()), ("attachment_picture", json!({ "media_type": "image/png", "bytes_b64": 7 }).to_string()), ("attachment_picture", json!({ "media_type": "image/png", "bytes_b64": "" }).to_string())] {
            let mut kept = content.clone();
            assert!(split_images(tool, &mut kept).is_empty(), "{tool} {content}");
            assert_eq!(kept, content, "left whole");
        }
        // `deliverable_inspect` of anything but a picture it shows: a
        // workbook, a text, bytes only labelled a picture, one too large.
        for answer in [
            json!({ "kind": "xlsx", "media_type": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "summary": { "sheets": [] } }),
            json!({ "kind": "text", "media_type": "image/svg+xml", "summary": { "line_count": 1 } }),
            json!({ "kind": "binary", "media_type": "image/png", "byte_size": 9 }),
            json!({ "kind": "image", "media_type": "image/png", "image_omitted": true, "warning": "too large" }),
        ] {
            let content = answer.to_string();
            let mut kept = content.clone();
            assert!(split_images(crate::deliverables::INSPECT, &mut kept).is_empty(), "{content}");
            assert_eq!(kept, content, "left whole");
        }
    }

    /// The 8 MiB cap holds a result whole, its pictures included: one over
    /// it goes as a small error, its pictures dropped, naming for
    /// `attachment_picture` `max_px` (a PNG's alone) and `attachment_save`,
    /// for `wiki_asset_read` and `deliverable_inspect` `max_px` (the same)
    /// and their own saves, and for `assistant_request_attachment` the limit
    /// alone; one under it keeps them.
    #[test]
    fn the_frame_cap_counts_a_results_pictures() {
        let call = result_call("attachment_picture");
        let small = vec![ToolResultImage { media_type: "image/png".into(), data: "QUJD".into() }];
        let (text, kept, error, images) = bounded_result(&call, "{}".into(), None, small.clone());
        assert_eq!((kept.as_str(), error, images), ("{}", None, small));
        let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
        assert_eq!(sent.images.len(), 1);
        let huge = vec![ToolResultImage { media_type: "image/png".into(), data: "A".repeat(MAX_TOOL_RESULT_FRAME_BYTES) }];
        let (text, kept, said, images) = bounded_result(&call, "{}".into(), None, huge);
        assert!(text.len() < 2048 && kept.is_empty() && images.is_empty(), "{} B", text.len());
        let said = said.unwrap();
        assert!(said.contains("max_px") && said.contains("attachment_save"), "{said}");
        let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
        assert!(sent.images.is_empty());
        // Not a PNG: no `max_px` for it, its file saved still.
        let jpeg = vec![ToolResultImage { media_type: "image/jpeg".into(), data: "A".repeat(MAX_TOOL_RESULT_FRAME_BYTES) }];
        let said = bounded_result(&call, "{}".into(), None, jpeg.clone()).2.unwrap();
        assert!(!said.contains("max_px") && said.contains("attachment_save") && said.contains("transport limit"), "{said}");
        // A wiki's picture and an inspected deliverable: `max_px` for a PNG
        // alone, and each its own save.
        let png = vec![ToolResultImage { media_type: "image/png".into(), data: "A".repeat(MAX_TOOL_RESULT_FRAME_BYTES) }];
        for (tool, save) in [("wiki_asset_read", "wiki_asset_save"), (crate::deliverables::INSPECT, "deliverable_save")] {
            for (image, scales) in [(png.clone(), true), (jpeg.clone(), false)] {
                let (text, kept, said, images) = bounded_result(&result_call(tool), "{}".into(), None, image);
                assert!(text.len() < 2048 && kept.is_empty() && images.is_empty(), "{tool}: {} B", text.len());
                let said = said.unwrap();
                assert_eq!(said.contains("max_px"), scales, "{said}");
                assert!(said.contains(&format!("`{save}`")) && !said.contains("attachment_save") && said.contains("transport limit"), "{said}");
            }
        }
        // A wiki's picture whose bytes stay in its text (an AVIF or an SVG
        // to any node, a PNG to one from before image blocks): the same
        // ways, never a narrower query. An error of its own is no picture.
        let read = result_call("wiki_asset_read");
        for (media, scales) in [("image/avif", false), ("image/svg+xml", false), ("image/png", true)] {
            let mut content = json!({ "id": "was_1", "media_type": media, "bytes_b64": "A".repeat(MAX_TOOL_RESULT_FRAME_BYTES) }).to_string();
            if !scales {
                assert!(split_images("wiki_asset_read", &mut content).is_empty(), "{media} is no image block");
            }
            let (text, kept, said, _) = bounded_result(&read, content, None, Vec::new());
            assert!(text.len() < 2048 && kept.is_empty(), "{media}: {} B", text.len());
            let said = said.unwrap();
            assert_eq!(said.contains("max_px"), scales, "{media}: {said}");
            assert!(said.contains("`wiki_asset_save`") && said.contains("transport limit") && !said.contains("narrow your query"), "{media}: {said}");
        }
        let said = bounded_result(&read, String::new(), Some("e".repeat(MAX_TOOL_RESULT_FRAME_BYTES)), Vec::new()).2.unwrap();
        assert!(said.contains("narrow your query") && !said.contains("wiki_asset_save"), "{said}");
        // Another picture tool: the limit alone, never a way it lacks.
        let tool = "assistant_request_attachment";
        let (text, kept, said, images) = bounded_result(&result_call(tool), "{}".into(), None, png);
        assert!(text.len() < 2048 && kept.is_empty() && images.is_empty(), "{tool}: {} B", text.len());
        let said = said.unwrap();
        assert!(said.contains("transport limit") && said.contains(tool), "{said}");
        assert!(!said.contains("max_px") && !said.contains("_save"), "{tool}: {said}");
    }

    /// The replacement error is bounded however the call came: a tool name
    /// of any length is said in at most 64 characters (cut on a character's
    /// boundary), and a call id so long the replacement itself would pass
    /// the cap goes with an empty id and call, never an oversized frame.
    #[test]
    fn the_replacement_error_is_bounded_whatever_the_call() {
        let mut call = result_call(&"é".repeat(10_000));
        let (text, kept, said, _) = bounded_result(&call, "x".repeat(MAX_TOOL_RESULT_FRAME_BYTES + 1), None, Vec::new());
        assert!(text.len() < 2048, "{} B", text.len());
        assert!(kept.is_empty());
        let said = said.unwrap();
        assert!(said.starts_with(&format!("tool `{}...` returned ", "é".repeat(64))), "{said}");
        let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
        assert_eq!(sent.call, "c7", "a sane call keeps its id");

        call.call = "c".repeat(MAX_TOOL_RESULT_FRAME_BYTES);
        let (text, kept, said, _) = bounded_result(&call, "x".repeat(16), None, Vec::new());
        assert!(text.len() <= MAX_TOOL_RESULT_FRAME_BYTES, "{} B", text.len());
        assert!(text.len() < 2048, "{} B", text.len());
        assert!(kept.is_empty());
        assert!(said.is_some_and(|said| said.contains("transport limit")));
        let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
        assert_eq!((sent.id.as_str(), sent.call.as_str()), ("", ""));
        assert_eq!(sent.thread, call.thread);
    }

    /// An answer under an id of its own (one that says nothing of the call)
    /// is held to the same cap: sent under that id, its replacement error
    /// too, and with an empty id and call where even that would pass it.
    #[test]
    fn an_answer_under_its_own_id_is_held_to_the_frame_cap() {
        let mut call = result_call("reply_formats");
        let id = format!("{}:transient:01JD0000000000000000000099", result_id(&call));
        assert_eq!(id.split(':').nth(1).and_then(|part| ThreadId::parse(part).ok()), Some(call.thread.clone()), "the thread where `link_scope` reads it");
        for (error, whole) in [("busy".to_owned(), true), ("e".repeat(MAX_TOOL_RESULT_FRAME_BYTES), false)] {
            let (text, _, said, _) = bounded_result_with_id(&call, id.clone(), String::new(), Some(error), Vec::new());
            assert!(text.len() < 1024, "{} B", text.len());
            assert_eq!(said.as_deref() == Some("busy"), whole, "{said:?}");
            let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
            assert_eq!((sent.id.as_str(), sent.call.as_str()), (id.as_str(), "c7"));
        }
        // At the cap exactly, the longer id counted: still sent whole.
        let overhead = bounded_result_with_id(&call, id.clone(), String::new(), None, Vec::new()).0.len();
        assert!(overhead > bounded_result(&call, String::new(), None, Vec::new()).0.len());
        let room = MAX_TOOL_RESULT_FRAME_BYTES - overhead;
        assert_eq!(bounded_result_with_id(&call, id.clone(), "z".repeat(room), None, Vec::new()).0.len(), MAX_TOOL_RESULT_FRAME_BYTES);
        assert!(bounded_result_with_id(&call, id, "z".repeat(room + 1), None, Vec::new()).2.is_some_and(|said| said.contains("transport limit")));

        call.call = "c".repeat(MAX_TOOL_RESULT_FRAME_BYTES);
        let id = format!("{}:transient:01JD0000000000000000000099", result_id(&call));
        let (text, _, _, _) = bounded_result_with_id(&call, id, String::new(), Some("busy".into()), Vec::new());
        assert!(text.len() < 2048, "{} B", text.len());
        let HubFrame::ToolResult(sent) = serde_json::from_str::<HubFrame>(&text).unwrap() else { panic!("a tool result") };
        assert_eq!((sent.id.as_str(), sent.call.as_str()), ("", ""));
    }

    /// An ask a thread raised is answered without the record's whole count
    /// of what waits behind its item; the rest of the answer is as it was,
    /// and an answer that raised no ask is untouched.
    #[test]
    fn a_raised_asks_answer_tells_no_count_behind_it() {
        let ask: pill_proto::Ask = serde_json::from_value(json!({
            "id": "ask_01JD0000000000000000000001",
            "item": "itm_01JD0000000000000000000001",
            "title": "Which paper?",
            "state": "open",
            "parts": [],
            "raised": { "by": { "kind": "hub" }, "at": 1_900_000_000_000_u64 },
            "behind": 2,
            "rev": 7,
            "created_rev": 7
        }))
        .expect("an ask");
        assert_eq!(ask.behind, 2, "the premise: the record's count");
        let raised = pill_proto::Applied { revision: pill_proto::Revision(7), events: Vec::new(), output: pill_proto::Output::Raised { ask: Box::new(ask.clone()) }, replayed: true };
        let answer = command_answer(&raised);
        assert!(answer["output"]["ask"].get("behind").is_none(), "{answer}");
        let mut whole = serde_json::to_value(&ask).unwrap();
        whole.as_object_mut().unwrap().remove("behind");
        assert_eq!(answer["output"]["ask"], whole, "the rest of the ask is told as it is");
        assert_eq!(answer["output"]["kind"], "raised", "{answer}");
        assert_eq!(answer["revision"], json!(pill_proto::Revision(7)));
        assert_eq!(answer["replayed"], true);

        let filed = pill_proto::Applied { revision: pill_proto::Revision(8), events: Vec::new(), output: pill_proto::Output::Done, replayed: false };
        assert_eq!(command_answer(&filed), json!({ "output": pill_proto::Output::Done, "revision": pill_proto::Revision(8) }));
    }

    /// A project's proposal is answered without the metadata it carried:
    /// the thread sent it a moment ago. The ask itself keeps it.
    #[test]
    fn a_proposed_projects_answer_never_echoes_its_metadata() {
        let ask: pill_proto::Ask = serde_json::from_value(json!({
            "id": "ask_01JD0000000000000000000001",
            "title": "Create project Books",
            "state": "open",
            "parts": [{ "id": "p1", "required": true, "spec": { "kind": "change", "before": "", "after": "Project: Books", "of": { "kind": "project_setup", "setup": { "name": "Books", "metadata": { "goals": ["Close March"] } } } } }],
            "raised": { "by": { "kind": "hub" }, "at": 1_900_000_000_000_u64 },
            "rev": 7,
            "created_rev": 7
        }))
        .expect("an ask");
        assert!(serde_json::to_string(&ask).unwrap().contains("Close March"), "the premise: the ask keeps it");
        let answer = command_answer(&pill_proto::Applied { revision: pill_proto::Revision(7), events: Vec::new(), output: pill_proto::Output::Raised { ask: Box::new(ask) }, replayed: false });
        assert_eq!(answer["output"]["ask"]["parts"][0]["spec"]["of"]["setup"], json!({ "name": "Books" }), "{answer}");
    }

    /// AB-3C: a raised ask's answer tells its thread to point to Inbox and
    /// never restate the ask; no other tool or output carries the note.
    #[test]
    fn a_raised_ask_tells_its_thread_to_point_to_inbox_and_nothing_else_does() {
        let ask: pill_proto::Ask = serde_json::from_value(json!({
            "id": "ask_01JD0000000000000000000001",
            "item": "itm_01JD0000000000000000000001",
            "title": "Which paper?",
            "state": "open",
            "parts": [],
            "raised": { "by": { "kind": "hub" }, "at": 1_900_000_000_000_u64 },
            "rev": 7,
            "created_rev": 7
        }))
        .expect("an ask");
        let raised = |ask: &pill_proto::Ask| pill_proto::Output::Raised { ask: Box::new(ask.clone()) };
        // To the member's Inbox.
        assert!(ask.for_hive.is_none() && ask.held.is_none(), "the premise");
        assert_eq!(answer_note("ask_raise", &raised(&ask)), Some(ASK_RAISED_NOTE));
        // To the thread's Hive: never said to be in the Inbox.
        let mut for_hive = ask.clone();
        for_hive.for_hive = Some(serde_json::from_value(json!("thr_01JD0000000000000000000001")).expect("a thread id"));
        assert_eq!(answer_note("ask_raise", &raised(&for_hive)), Some(ASK_RAISED_FOR_HIVE_NOTE));
        assert!(!ASK_RAISED_FOR_HIVE_NOTE.contains("Inbox"), "{ASK_RAISED_FOR_HIVE_NOTE}");
        // Held, to the member or to Hive: it reaches nobody yet.
        for mut held in [ask.clone(), for_hive.clone()] {
            held.held = Some(1);
            assert_eq!(answer_note("ask_raise", &raised(&held)), None);
        }
        // Not open, to the member or to Hive: a standing approval withdrew it
        // as it was raised (a yes), or it is answered. Nobody is to be waited
        // for, so neither the note nor the answer that carries it says so.
        for state in [AskState::Withdrawn, AskState::Answered] {
            for mut settled in [ask.clone(), for_hive.clone()] {
                settled.state = state;
                assert_eq!(answer_note("ask_raise", &raised(&settled)), None, "{state:?}");
                let made = pill_proto::Event {
                    seq: 1,
                    rev: pill_proto::Revision(7),
                    at: 1_900_000_000_000,
                    actor: Actor::Hub,
                    cause: pill_proto::Cause::Tick,
                    kind: pill_proto::EventKind::AskRaised,
                    row: pill_proto::RowRef::new(pill_proto::RowKind::Ask, settled.id.as_str()),
                    detail: Value::Null,
                };
                let applied = pill_proto::Applied { revision: pill_proto::Revision(7), events: vec![made], output: raised(&settled), replayed: false };
                assert_eq!(command_note("ask_raise", &applied), None, "{state:?}");
            }
        }
        assert_eq!(answer_note("ask_update", &raised(&ask)), None);
        assert_eq!(answer_note("ask_raise", &pill_proto::Output::Done), None);
        assert_eq!(answer_note("item_file", &pill_proto::Output::Done), None);
        // Filed with `claim`: claimed for the thread asked, or said not to be
        // (it joined open work, or another holds that).
        let (mine, theirs) = ("thr_01JD0000000000000000000011", "thr_01JD0000000000000000000012");
        let claim: pill_proto::Claim = serde_json::from_value(json!({ "thread": mine, "lease_until": 1_800_000, "epoch": 7 })).unwrap();
        for (claim, claimant, said) in [
            (Some(&claim), mine, json!({ "claimed": true, "claim": { "thread": mine, "epoch": 7, "lease_until": 1_800_000 } })),
            (Some(&claim), theirs, json!({ "claimed": false })),
            (None, mine, json!({ "claimed": false })),
        ] {
            let mut answer = json!({});
            say_claim(&mut answer, claim, claimant);
            assert_eq!(answer, said);
        }
        for words in ["Sent to Inbox", "1-2 short sentences pointing to Inbox", "do not restate options"] {
            assert!(ASK_RAISED_NOTE.contains(words), "{words}");
        }
        for words in ["Sent to Hive", "1-2 short sentences pointing to Hive", "do not restate options"] {
            assert!(ASK_RAISED_FOR_HIVE_NOTE.contains(words), "{words}");
        }
    }

    /// Contact wikis: a contact's conversation reads where its mode is not
    /// `off`; writes in a 1:1 one whose mode is not `off` and in a group
    /// whose mode writes its people's, never a read-only group; and is
    /// never offered `wiki_pin`, Hive Review or watched paths.
    #[test]
    fn a_contacts_wiki_tools_follow_its_mode_and_whether_it_is_a_group() {
        use pill_proto::ContactWikiMode as M;
        let never = ["wiki_pin", "wiki_review_start", "wiki_review_schedule_set", "wiki_check_watch_paths"];
        for (mode, is_group, reads, writes) in [
            (M::Off, false, false, false),
            (M::Own, false, true, true),
            (M::AllReadOwnWrite, false, true, true),
            (M::AllReadWrite, false, true, true),
            (M::Off, true, false, false),
            (M::Own, true, true, false),
            (M::AllReadOwnWrite, true, true, true),
            (M::AllReadWrite, true, true, true),
        ] {
            let caller = AssistantCaller::Contact(ContactCaller { caps: pill_proto::Capabilities { wiki: Some(mode), ..Default::default() }, is_group, tier: pill_proto::Tier::Custom, ..ContactCaller::default() });
            for tool in pill_proto::CONTACT_WIKI_READ_TOOLS {
                assert_eq!(allowed(tool, &caller), reads, "{tool} {mode:?} group={is_group}");
            }
            for tool in pill_proto::CONTACT_WIKI_WRITE_TOOLS {
                assert_eq!(allowed(tool, &caller), writes, "{tool} {mode:?} group={is_group}");
            }
            for tool in never {
                assert!(!allowed(tool, &caller), "{tool} {mode:?} group={is_group}");
            }
        }
        // No mode said (a caller read as nothing): no wiki tool at all.
        let none = AssistantCaller::Contact(ContactCaller::default());
        assert!(!pill_proto::CONTACT_WIKI_READ_TOOLS.iter().chain(pill_proto::CONTACT_WIKI_WRITE_TOOLS).any(|tool| allowed(tool, &none)));
    }

    /// N4: a contact's conversation sealed in a compartment (a line's rule
    /// routed it into a sealed project) reads as `off`, whatever its mode:
    /// it is offered no wiki tool, as the record refuses it every one. Open,
    /// the same contact keeps its mode and its tools.
    #[test]
    fn a_sealed_in_conversation_is_offered_no_wiki_tool() {
        let contact: pill_proto::Contact = serde_json::from_value(json!({ "id": "ctc_01M9MV59ZFFCCHJWXQKRVXBGDK", "name": "Rina", "rev": 1, "created_rev": 1 })).unwrap();
        assert_eq!(contact.wiki_mode(), pill_proto::ContactWikiMode::Own, "the premise: a mode that reads and writes its own");
        let open = ContactCaller::of(&contact, false);
        let sealed = ContactCaller::of(&contact, true);
        assert_eq!((open.wiki_mode(), sealed.wiki_mode()), (pill_proto::ContactWikiMode::Own, pill_proto::ContactWikiMode::Off));
        let tools = || pill_proto::CONTACT_WIKI_READ_TOOLS.iter().chain(pill_proto::CONTACT_WIKI_WRITE_TOOLS);
        assert!(tools().all(|tool| allowed(tool, &AssistantCaller::Contact(open))));
        assert!(!tools().any(|tool| allowed(tool, &AssistantCaller::Contact(sealed))));
        assert_eq!(ContactCaller { caps: pill_proto::Capabilities { wiki: None, ..sealed.caps }, sealed: false, ..sealed }, ContactCaller { caps: pill_proto::Capabilities { wiki: None, ..open.caps }, ..open }, "nothing else it may do changes");
    }

    /// A trusted contact's conversation that runs tools, as its contact
    /// reads now, is offered its own subagents and a bare consult
    /// ([`CONTACT_TRUSTED_SUBAGENT_TOOLS`]), and nothing more of the
    /// workspace; any other tier, the same capabilities under `custom`, a
    /// contact gone (`Default`) and one known only by its capabilities
    /// (`From<Capabilities>`) are offered none of them.
    #[test]
    fn only_a_trusted_contact_that_runs_tools_is_offered_subagents() {
        let mut contact: pill_proto::Contact = serde_json::from_value(json!({ "id": "ctc_01M9MV59ZFFCCHJWXQKRVXBGDK", "name": "Rina", "rev": 1, "created_rev": 1 })).unwrap();
        contact.access = Some(pill_proto::ContactAccess { tier: pill_proto::Tier::Trusted, caps: pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap(), ..Default::default() });
        let trusted = ContactCaller::of(&contact, false);
        assert_eq!(trusted.tier, pill_proto::Tier::Trusted);
        assert!(trusted.trusted_subagents());
        let caller = AssistantCaller::Contact(trusted);
        for tool in CONTACT_TRUSTED_SUBAGENT_TOOLS {
            assert!(allowed(tool, &caller), "{tool}");
        }
        assert!(CONTACT_RUN_TOOLS.is_empty(), "no other run tool is a contact's");
        for never in ["thread_handoff", "thread_fork", "thread_move", "thread_link", "thread_set_target", "thread_set_vm_network", "discussion_create", "item_file", "item_claim", "board_post", "board_read", "project_create", "places_list", "settings_set", "record_rows", "threads_search", "thread_find", "files_list_on_node", "files_read_from_node", "files_find", "files_grep", "files_write_on_node", "files_edit_on_node", "files_move_on_node", "files_delete_on_node", "files_mkdir_on_node", "job_start", "sandbox_destroy", "sandbox_preview", "ask_raise", "routine_create", "wake_set", "account_add", "assistant_contact_approve"] {
            assert!(!allowed(never, &caller), "{never} is never a contact's");
        }
        let mut others = vec![ContactCaller::default(), ContactCaller::from(trusted.caps), ContactCaller { caps: pill_proto::Capabilities { run_tools: false, ..trusted.caps }, ..trusted }];
        for tier in [pill_proto::Tier::ReadOnly, pill_proto::Tier::Custom, pill_proto::Tier::Blocked, pill_proto::Tier::Owner] {
            others.push(ContactCaller { tier, ..trusted });
        }
        assert_eq!(ContactCaller::default().tier, pill_proto::Tier::Blocked);
        assert_eq!(ContactCaller::from(trusted.caps).tier, pill_proto::Tier::Custom);
        for other in others {
            assert!(!other.trusted_subagents(), "{other:?}");
            for tool in CONTACT_TRUSTED_SUBAGENT_TOOLS {
                assert!(!allowed(tool, &AssistantCaller::Contact(other)), "{tool}: {other:?}");
            }
        }
        // A helper under their conversation, and one sealed in: no
        // subagents; a helper answering no conversation writes on no
        // channel, one whose turn answers one does.
        let mut row: pill_proto::Thread = serde_json::from_value(json!({
            "id": "thr_01M9MV59ZFFCCHJWXQKRVXBGDA", "title": "Flights", "state": "warm", "origin": { "kind": "hub", "why": "a test" }, "rev": 1, "created_rev": 1,
        }))
        .unwrap();
        let conversation = ContactCaller::of_row(Some(&contact), &row, false);
        assert!(conversation.trusted_subagents() && conversation.writes_channel && !conversation.helper);
        assert!(!ContactCaller::of_row(Some(&contact), &row, true).trusted_subagents(), "sealed in");
        assert!(!ContactCaller::of(&contact, true).trusted_subagents(), "sealed in");
        let mut in_project = row.clone();
        in_project.project = Some("prj_01M9MV59ZFFCCHJWXQKRVXBGDC".parse().unwrap());
        let routed = ContactCaller::of_row(Some(&contact), &in_project, false);
        assert!(routed.in_project && !routed.trusted_subagents(), "in a project");
        row.parent = Some(pill_proto::ThreadParent { thread: "thr_01M9MV59ZFFCCHJWXQKRVXBGDB".parse().unwrap(), parent_as: pill_proto::ParentAs::Helper });
        let helper = ContactCaller::of_row(Some(&contact), &row, false);
        assert!(helper.helper && !helper.writes_channel && !helper.trusted_subagents());
        for tool in CONTACT_TRUSTED_SUBAGENT_TOOLS.iter().chain(&[CHANNEL_SEND, CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION, CHANNEL_LOCATION_REQUEST, RENDER_IMAGE]) {
            assert!(!allowed(tool, &AssistantCaller::Contact(helper)), "a helper is offered {tool}");
        }
        assert!(allowed("recall_search", &AssistantCaller::Contact(helper)), "what else its contact may do stays");
        row.turn_reply_on = Some(pill_proto::ReplyOn { channel: "imessage".into(), to: pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550111".into() }, last_id: None });
        assert!(ContactCaller::of_row(Some(&contact), &row, false).writes_channel, "a helper whose turn answers a conversation writes there");
        assert!(ContactCaller::of_row(None, &row, false) == ContactCaller { helper: true, ..ContactCaller::default() }, "a contact gone: nothing");
        // Blocked as it reads now: nothing beyond itself, whatever its access said.
        contact.access = Some(pill_proto::ContactAccess { tier: pill_proto::Tier::Blocked, caps: pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap(), ..Default::default() });
        assert!(!ContactCaller::of(&contact, false).trusted_subagents());
    }

    /// The calls that wait by design are let in as long polls, as the node
    /// waits for them: anything else, a `wait` of 0 and a claim of one task
    /// included, is a short call.
    #[test]
    fn long_polls_are_the_calls_that_wait_by_design() {
        assert!(long_poll("board_read", &json!({ "channel": "a/", "wait": 30 })));
        assert!(long_poll("board_read", &json!({ "channel": "a/", "wait": "30" })));
        assert!(!long_poll("board_read", &json!({ "channel": "a/", "wait": 0 })));
        assert!(!long_poll("board_read", &json!({ "channel": "a/" })));
        assert!(long_poll("board_task_claim", &json!({ "ready": "a/", "wait": 60 })));
        assert!(!long_poll("board_task_claim", &json!({ "seq": 4, "wait": 60 })));
        assert!(long_poll("recall_ask", &json!({ "question": "why" })));
        assert!(long_poll("thread_ask_peer", &json!({ "blocking": true })));
        assert!(!long_poll("thread_ask_peer", &json!({ "blocking": false })));
        // A `wait` with no `blocking` asks a blocking question (Wave 6E).
        assert!(long_poll("thread_ask_peer", &json!({ "wait": 30 })));
        assert!(long_poll("thread_ask_peer", &json!({ "wait": 30, "blocking": null })));
        assert!(!long_poll("thread_ask_peer", &json!({ "wait": 30, "blocking": false })));
        assert!(!long_poll("thread_ask_peer", &json!({ "wait": 0 })));
        assert!(long_poll(crate::consult::TOOL, &json!({})), "a consult blocks unless told not to");
        assert!(!long_poll(crate::consult::TOOL, &json!({ "blocking": false })));
        assert!(long_poll(crate::ops::WAIT, &json!({ "id": "cst_1" })), "an op_wait waits by design");
        assert!(!long_poll(crate::ops::CANCEL, &json!({ "id": "cst_1" })));
        assert!(waits_long(crate::ops::WAIT, &json!({})) && !waits_long(crate::ops::CANCEL, &json!({})));
        assert!(long_poll("job_start", &json!({ "command": "make", "wait_ms": 60_000 })), "a job asked to be waited for");
        assert!(!long_poll("job_start", &json!({ "command": "make" })) && !long_poll("job_start", &json!({ "command": "make", "wait_ms": 0 })));
        assert!(waits_long("job_start", &json!({ "wait_ms": 5_000 })) && !waits_long("job_start", &json!({})));
        assert!(!long_poll("item_file", &json!({ "wait": 30 })));
        assert!(long_poll(crate::integrations::EXEC_TOOL, &json!({ "integration": "github", "args": [] })), "a run on another machine may take minutes");
        let publish = crate::integrations::appdrop::PUBLISH_TOOL;
        assert!(long_poll(publish, &json!({ "path": "/w/App.ipa" })) && waits_long(publish, &json!({})), "an AppDrop build uploaded may take minutes");
        assert!(!long_poll(crate::integrations::appdrop::DROPS_TOOL, &json!({})));
        assert!(READS_ONLY_HELD.contains(&publish) && reads_only_refused(publish) == APPDROP_READS_ONLY_REFUSED);
        for tool in crate::integrations::appdrop::TOOLS {
            assert!(WORKER_TOOLS.contains(&tool) && crate::integrations::TOOLS.contains(&tool), "{tool}");
        }
        assert!(!READS_ONLY_HELD.contains(&crate::integrations::appdrop::DROPS_TOOL) && !READS_ONLY_HELD.contains(&crate::integrations::appdrop::CRASHES_TOOL));
        // A pull request's card (NI-W2): offered to workers, deferred, held
        // from a thread that only reads (each commits a revision).
        for tool in crate::integrations::git_forge::TOOLS {
            assert!(WORKER_TOOLS.contains(&tool) && crate::integrations::TOOLS.contains(&tool) && pill_proto::tool_run::HUB_OWN_TOOLS.contains(&tool), "{tool}");
            assert!(READS_ONLY_HELD.contains(&tool) && reads_only_refused(tool) == PR_CARD_READS_ONLY_REFUSED, "{tool}");
            assert!(long_poll(tool, &json!({})) && waits_long(tool, &json!({})), "{tool}");
        }
    }

    /// The git tools that only read stop where they stand once their node
    /// gives up on them, though their work has started; those that change a
    /// repository or origin are let finish. Origin's refs are let in as a
    /// long poll, so the short deadline of a read never cuts off a stalled
    /// connection's try again; the hub's own list of handoffs keeps it.
    #[test]
    fn git_reads_are_stopped_when_given_up_and_git_changes_are_let_finish() {
        use crate::git_handoff as git;
        let started = CallStart::default();
        assert!(started.begin(), "its work has started");
        for tool in git::TOOLS {
            let reads = [git::LIST, git::REMOTE_REFS].contains(&tool);
            assert_eq!(stoppable_hub_tool(tool), reads, "{tool}");
            assert_eq!(stops_on_cancel(stoppable_hub_tool(tool), &started), reads, "{tool} started");
            assert_eq!(long_poll(tool, &json!({})), tool != git::LIST, "{tool}");
        }
        for tool in [TOOL_FIND, crate::ops::WAIT, crate::deliverables::INSPECT, crate::deliverables::DIFF] {
            assert!(stoppable_hub_tool(tool), "{tool}");
        }
        for tool in ["consult_model", "render_image", "job_start", "no_such_tool"] {
            assert!(!stoppable_hub_tool(tool), "{tool}");
        }
    }

    /// A blocking peer question's call is held what is left of one call's
    /// most since its node made it: a call sent again after a reconnect, or
    /// one that waited for room, is not held its whole most again. One
    /// made already that long ago reads what was settled and goes on; one
    /// with no time of its own (or a node clock ahead) has all of it.
    #[test]
    fn a_peer_calls_slice_counts_from_when_its_node_made_it() {
        let most = 20 * 60_000;
        let now = 1_800_000_000_000;
        assert_eq!(peer_call_slice(now, now, most), most, "made just now");
        assert_eq!(peer_call_slice(now, now - 5 * 60_000, most), 15 * 60_000, "five minutes left of twenty");
        assert_eq!(peer_call_slice(now, now - most, most), 0, "its most spent");
        assert_eq!(peer_call_slice(now, now - 3 * most, most), 0, "long past it: nothing, never less");
        assert_eq!(peer_call_slice(now, 0, most), most, "no time of its own");
        assert_eq!(peer_call_slice(now, -5, most), most, "nor a time before 0");
        assert_eq!(peer_call_slice(now, now + 60_000, most), most, "a node clock ahead");
    }

    /// A call that held its most while the turn still waits says how much
    /// of the wait is left (`left_ms`, `null` with no end) and how to go on
    /// waiting or stop.
    #[test]
    fn a_peer_call_still_waiting_says_whats_left_and_how_to_go_on_or_stop() {
        let base = || json!({ "output": { "peer_asked": { "question": "q1" } }, "revision": 7 });
        let over = crate::peer_waits::WaitOver::StillWaits { until: Some(1_000_000), left_ms: Some(400_000), peer: Some("running".into()) };
        let answer = peer_wait_answer(base(), "q1", over);
        assert_eq!((&answer["status"], &answer["question"], &answer["until"], &answer["left_ms"], &answer["peer_state"]), (&json!("waiting"), &json!("q1"), &json!(1_000_000), &json!(400_000), &json!("running")));
        assert_eq!(answer["revision"], json!(7), "what the record said is kept");
        let why = answer["why"].as_str().unwrap();
        for said in ["`blocking: true`", "`blocking: false`", "`left_ms`", "`wait`"] {
            assert!(why.contains(said), "{why}");
        }
        let answer = peer_wait_answer(base(), "q1", crate::peer_waits::WaitOver::StillWaits { until: None, left_ms: None, peer: None });
        assert_eq!((&answer["until"], &answer["left_ms"], &answer["peer_state"]), (&Value::Null, &Value::Null, &Value::Null));
        assert!(answer.as_object().unwrap().contains_key("left_ms"), "said, as null");
    }

    /// A busy hub says so in JSON, with a retry time from 250 ms at its
    /// cap rising to 2 s at twice its cap, and never outside that.
    #[test]
    fn a_busy_hub_says_when_to_try_again() {
        assert_eq!(retry_after_ms(0, 64), 250);
        assert_eq!(retry_after_ms(64, 64), 250);
        assert_eq!(retry_after_ms(96, 64), 1_125);
        assert_eq!(retry_after_ms(128, 64), 2_000);
        assert_eq!(retry_after_ms(10_000, 64), 2_000);
        assert_eq!(retry_after_ms(5, 0), 2_000, "a cap of nothing is a cap of one");
        let busy: Value = serde_json::from_str(&busy_error("board_post", 70, 64, 66, 6)).unwrap();
        assert_eq!(busy["error"], "hub_busy");
        assert_eq!(busy["phase"], "queue_wait");
        assert_eq!(busy["tool"], "board_post");
        assert_eq!(busy["in_flight"], 66);
        assert_eq!(busy["queue_depth"], 6);
        let after = busy["retry_after_ms"].as_u64().unwrap();
        assert!((250..=2_000).contains(&after), "{after}");
    }

    /// An idempotency key is taken out of a command's arguments before the
    /// command reads them, and must be text of 1 to 128 printable
    /// characters once trimmed; none (or null) leaves the call's own id.
    /// Phase 3a: `job_start`'s `wait_ms` is the hub's alone: said in its
    /// schema, taken out before the record reads the command, held to its
    /// bounds; 0 or none answers at once.
    #[test]
    fn a_job_wait_is_said_taken_out_and_held_to_its_bounds() {
        let mut input = json!({ "type": "object", "properties": { "command": { "type": "string" } } });
        with_job_wait(&mut input, "job_stop");
        assert!(input["properties"].get("wait_ms").is_none(), "job_start's alone");
        with_job_wait(&mut input, "job_start");
        assert_eq!(input["properties"]["wait_ms"]["type"], "integer");
        let job_start = Catalog::build(None).list.into_iter().find(|tool| tool.name == "job_start").expect("job_start is offered");
        assert_eq!(job_start.input["properties"]["wait_ms"]["type"], "integer", "{}", job_start.input);
        let took = |args: Value| {
            let mut args = args;
            let wait = take_job_wait(&mut args);
            assert!(args.get("wait_ms").is_none(), "taken out: {args}");
            wait
        };
        assert_eq!(took(json!({ "command": "make" })), Ok(None));
        assert_eq!(took(json!({ "command": "make", "wait_ms": null })), Ok(None));
        assert_eq!(took(json!({ "command": "make", "wait_ms": 0 })), Ok(None));
        assert_eq!(took(json!({ "command": "make", "wait_ms": 1 })), Ok(Some(JOB_WAIT_LEAST)));
        assert_eq!(took(json!({ "command": "make", "wait_ms": 90_000 })), Ok(Some(std::time::Duration::from_secs(90))));
        assert_eq!(took(json!({ "command": "make", "wait_ms": 9_000_000 })), Ok(Some(JOB_WAIT_MOST)));
        assert!(took(json!({ "command": "make", "wait_ms": "soon" })).unwrap_err().contains("`wait_ms`"));
        assert!(took(json!({ "command": "make", "wait_ms": -5 })).unwrap_err().contains("`wait_ms`"));
    }

    #[test]
    fn an_idempotency_key_is_taken_out_and_checked() {
        let mut args = json!({ "text": "hi", "idempotency_key": "  retry-1  " });
        assert_eq!(take_idempotency_key(&mut args), Ok(Some("retry-1".into())));
        assert_eq!(args, json!({ "text": "hi" }), "no field of the command's");
        let mut args = json!({ "text": "hi", "idempotency_key": null });
        assert_eq!(take_idempotency_key(&mut args), Ok(None));
        assert_eq!(args, json!({ "text": "hi" }));
        assert_eq!(take_idempotency_key(&mut json!({ "text": "hi" })), Ok(None));
        let long = "k".repeat(IDEMPOTENCY_KEY_MOST);
        assert_eq!(take_idempotency_key(&mut json!({ "idempotency_key": long })), Ok(Some(long.clone())));
        for wrong in [json!(""), json!("   "), json!("k".repeat(IDEMPOTENCY_KEY_MOST + 1)), json!(42), json!(["k"]), json!({ "k": 1 }), json!("a\nb")] {
            let why = take_idempotency_key(&mut json!({ "idempotency_key": wrong })).unwrap_err();
            assert!(why.contains("`idempotency_key` must be a non-empty string up to 128 characters"), "{wrong}: {why}");
        }
        let thread = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        assert_eq!(command_id(&thread, "c1", "item.file", None), "tool:thr_01JD0000000000000000000011:c1");
        assert_eq!(command_id(&thread, "c1", "item.file", Some("k")), "idem:thr_01JD0000000000000000000011:item.file:k");
        assert_eq!(command_id(&thread, "c2", "item.file", Some("k")), command_id(&thread, "c1", "item.file", Some("k")), "the key, not the call");
    }

    /// No command has a field named as the idempotency key: taking it out
    /// of the arguments takes nothing a command reads. Only the outward
    /// sends' tools ([`IDEMPOTENCY_SCHEMA_TOOLS`]) say it, as an optional
    /// top-level field a strict client may send; no other tool's schema
    /// grows for it.
    #[test]
    fn no_command_has_an_idempotency_key_field() {
        for spec in registry() {
            let raw = serde_json::to_string(&spec.args).unwrap();
            assert!(!raw.contains(IDEMPOTENCY_KEY), "{}: the command's own schema says {IDEMPOTENCY_KEY}: {raw}", spec.name);
        }
        let all = offered(None);
        let mut said = Vec::new();
        for (tool, _) in &all {
            let input = serde_json::to_string(&tool.input).unwrap();
            if IDEMPOTENCY_SCHEMA_TOOLS.contains(&tool.name.as_str()) {
                let field = &tool.input["properties"][IDEMPOTENCY_KEY];
                assert_eq!(field["type"], json!(["string", "null"]), "{}: {input}", tool.name);
                assert_eq!(field["maxLength"], json!(IDEMPOTENCY_KEY_MOST), "{}", tool.name);
                assert!(field["description"].as_str().is_some_and(|text| text.contains("same key across retries runs once")), "{}", tool.name);
                let required = tool.input["required"].as_array().cloned().unwrap_or_default();
                assert!(!required.contains(&json!(IDEMPOTENCY_KEY)), "{}: optional", tool.name);
                said.push(tool.name.clone());
            } else {
                assert!(!input.contains(IDEMPOTENCY_KEY), "{}: {input}", tool.name);
            }
        }
        said.sort();
        let mut wanted: Vec<String> = IDEMPOTENCY_SCHEMA_TOOLS.iter().map(|tool| (*tool).to_owned()).collect();
        wanted.sort();
        assert_eq!(said, wanted, "every one of IDEMPOTENCY_SCHEMA_TOOLS is an offered command");
        for (tool, _) in read_tools(None) {
            assert!(!serde_json::to_string(&tool.input).unwrap().contains(IDEMPOTENCY_KEY), "{}: a read", tool.name);
        }

        // Taken out end to end: a `channel_send` as a strict client sends
        // it, the key gone before the command reads its own fields.
        let mut args = json!({ "to": "member", "messages": ["hi", "there"], "idempotency_key": "send-1" });
        assert_eq!(take_idempotency_key(&mut args), Ok(Some("send-1".into())));
        let send: pill_proto::command::ChannelSend = serde_json::from_value(args).unwrap();
        assert_eq!(send.messages, ["hi", "there"]);
    }

    /// A call not yet started (waiting for its turn, being checked) is
    /// stopped by its node's cancel, a command too, and then never begins;
    /// one that began is let finish unless it is a read that may be
    /// stopped. Exactly one of a cancel and a start wins.
    #[test]
    fn a_cancel_stops_a_call_not_yet_started_and_lets_a_started_command_finish() {
        // Queued, then cancelled: stopped, and it never begins.
        let queued = CallStart::default();
        assert!(!queued.started());
        assert!(stops_on_cancel(false, &queued), "an unstarted command is stopped");
        assert!(!queued.begin(), "never begins once cancelled");
        assert!(!queued.started());
        assert!(stops_on_cancel(false, &queued), "a cancel said again still stops it");

        // Started, then cancelled: a command is let finish.
        let started = CallStart::default();
        assert!(started.begin());
        assert!(started.started());
        assert!(started.begin(), "begun again: still started");
        assert!(!stops_on_cancel(false, &started), "a started command is let finish");
        assert!(started.started(), "the cancel changed nothing");
        // A read that changes nothing is stopped wherever it stands.
        assert!(stops_on_cancel(true, &started));

        // Raced from many threads: exactly one side wins each time.
        for _ in 0..200 {
            let start = Arc::new(CallStart::default());
            let (a, b) = (start.clone(), start.clone());
            let begin = std::thread::spawn(move || a.begin());
            let cancel = std::thread::spawn(move || b.cancel_unstarted());
            let (began, cancelled) = (begin.join().unwrap(), cancel.join().unwrap());
            assert!(began != cancelled, "began={began} cancelled={cancelled}");
            assert_eq!(start.started(), began);
        }
    }

    /// A call its node cancelled before it began waits at [`begun`] and
    /// does nothing past it; one not cancelled goes straight through.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_cancelled_call_never_gets_past_its_start() {
        let free = CallStart::default();
        tokio::time::timeout(std::time::Duration::from_secs(1), begun(&free)).await.expect("goes through");
        assert!(free.started());
        let cancelled = CallStart::default();
        assert!(cancelled.cancel_unstarted());
        assert!(tokio::time::timeout(std::time::Duration::from_secs(3600), begun(&cancelled)).await.is_err(), "never gets past");
        assert!(!cancelled.started());
    }

    /// A command given back again says so (`replayed`); one done now
    /// answers exactly as before.
    #[test]
    fn a_replayed_command_says_so_and_a_new_one_is_unchanged() {
        let mut applied = pill_proto::Applied { revision: pill_proto::Revision(7), events: Vec::new(), output: pill_proto::Output::Done, replayed: false };
        assert_eq!(command_answer(&applied), json!({ "output": applied.output, "revision": applied.revision }));
        applied.replayed = true;
        assert_eq!(command_answer(&applied)["replayed"], json!(true));
    }

    /// A create tool's answer that made nothing (the record gave back what
    /// the thread made moments ago) is told as a retry; one that made its
    /// row, any other tool's, and one replayed by its key already are not.
    #[test]
    fn a_reducer_deduped_answer_is_told_as_a_retry() {
        use pill_proto::{Applied, Event, EventKind, Output, Revision, RowKind, RowRef};
        let event = |kind: EventKind, row: RowRef| Event {
            seq: 1,
            rev: Revision(7),
            at: 1_900_000_000_000,
            actor: pill_proto::Actor::Hub,
            cause: pill_proto::Cause::Tick,
            kind,
            row,
            detail: Value::Null,
        };
        let applied = |output: Output, events: Vec<Event>| Applied { revision: Revision(7), events, output, replayed: false };
        let ask: pill_proto::Ask = serde_json::from_value(json!({
            "id": "ask_01JD0000000000000000000001",
            "title": "Which paper?",
            "state": "open",
            "parts": [],
            "raised": { "by": { "kind": "hub" }, "at": 1_900_000_000_000_u64 },
            "rev": 7,
            "created_rev": 7
        }))
        .expect("an ask");
        let ask_row = RowRef::new(RowKind::Ask, ask.id.as_str());
        let raised = || Output::Raised { ask: Box::new(ask.clone()) };
        let job = RowRef::new(RowKind::Job, "job_01JD0000000000000000000001");
        let wake = RowRef::new(RowKind::Wake, "wak_01JD0000000000000000000001");
        let post = RowRef::new(RowKind::BoardPost, "bpo_01JD0000000000000000000001");
        let board = || Output::Board { board: pill_proto::BoardOut { seq: Some(4), ..Default::default() } };

        // Made nothing: a retry, naming what it matched.
        let note = retry_note("ask_raise", &applied(raised(), Vec::new())).expect("a deduped ask");
        assert!(note.contains(ask.id.as_str()), "{note}");
        let note = retry_note("job_start", &applied(Output::Created { row: job.clone() }, Vec::new())).expect("a deduped job");
        assert!(note.contains(&job.id), "{note}");
        let note = retry_note("wake_set", &applied(Output::Created { row: wake.clone() }, Vec::new())).expect("a deduped wake");
        assert!(note.contains(&wake.id), "{note}");
        for tool in ["board_post", "board_reply", "board_post_many"] {
            assert!(retry_note(tool, &applied(board(), Vec::new())).is_some(), "{tool}");
        }

        // Made its row: no note.
        assert_eq!(retry_note("ask_raise", &applied(raised(), vec![event(EventKind::AskRaised, ask_row.clone())])), None);
        assert_eq!(retry_note("ask_raise", &applied(raised(), vec![event(EventKind::AskDraftsMerged, ask_row)])), None);
        assert_eq!(retry_note("job_start", &applied(Output::Created { row: job.clone() }, vec![event(EventKind::JobAsked, job.clone())])), None);
        assert_eq!(retry_note("wake_set", &applied(Output::Created { row: wake.clone() }, vec![event(EventKind::WakeSet, wake)])), None);
        assert_eq!(retry_note("board_post", &applied(board(), vec![event(EventKind::BoardPosted, post)])), None);
        // A job asked first is an ask raised, never a retry; another tool's
        // answer is never one.
        assert_eq!(retry_note("job_start", &applied(raised(), Vec::new())), None);
        assert_eq!(retry_note("item_close", &applied(Output::Done, Vec::new())), None);

        // Told in the answer only where it made nothing and was not
        // replayed by its key already.
        let deduped = applied(Output::Created { row: job.clone() }, Vec::new());
        assert!(!deduped.replayed && command_answer(&deduped).get("replayed").is_none(), "the record's answer is unchanged");

        // AB-3: a retried ask keeps the retry note; a raised one its
        // point-to-Inbox note; one replayed by its key neither's retry.
        let (note, retried) = command_note("ask_raise", &applied(raised(), Vec::new())).expect("a deduped ask");
        assert!(retried && note.contains(ask.id.as_str()), "{note}");
        let made = applied(raised(), vec![event(EventKind::AskRaised, RowRef::new(RowKind::Ask, ask.id.as_str()))]);
        assert_eq!(command_note("ask_raise", &made), Some((ASK_RAISED_NOTE.to_owned(), false)));
        let mut replayed = applied(raised(), Vec::new());
        replayed.replayed = true;
        assert_eq!(command_note("ask_raise", &replayed), Some((ASK_RAISED_NOTE.to_owned(), false)));
        assert_eq!(command_note("item_close", &applied(Output::Done, Vec::new())), None);
    }

    /// A sandbox job asked first says why and of whom, by the record's own
    /// word for that ask; nothing for an ask that reaches nobody, one with
    /// no reason kept, another ask's reason, or another tool.
    #[test]
    fn a_sandbox_job_asked_first_says_why_and_of_whom() {
        use pill_proto::{Applied, EventKind, Output, Revision};
        let ask = |more: Value| -> pill_proto::Ask {
            let mut row = json!({ "id": "ask_01JD0000000000000000000001", "title": "Run a job", "state": "open", "parts": [], "raised": { "by": { "kind": "hub" }, "at": 1_900_000_000_000_u64 }, "rev": 7, "created_rev": 7 });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value(row).expect("an ask")
        };
        let asked = |detail: Value| -> pill_proto::Event {
            serde_json::from_value(json!({ "seq": 1, "rev": 7, "at": 1, "actor": { "kind": "hub" }, "cause": { "kind": "tick" }, "kind": EventKind::SettingAsked.as_str(), "row": { "kind": "thread", "id": "thr_01JD0000000000000000000001" }, "detail": detail })).expect("an event")
        };
        let why = |ask: &str| asked(json!({ "command": "job.start", "ask": ask, "why": "it is outside." }));
        let applied = |ask: pill_proto::Ask, events: Vec<pill_proto::Event>| Applied { revision: Revision(7), events, output: Output::Raised { ask: Box::new(ask) }, replayed: false };
        let own = "ask_01JD0000000000000000000001";

        let raised = applied(ask(json!({})), vec![why("ask_01JD0000000000000000000002"), why(own)]);
        assert_eq!(job_asked_note("job_start", &raised).as_deref(), Some("Sent to Inbox for approval: it is outside."));
        assert_eq!(job_asked_note("ask_raise", &raised), None, "another tool");
        let hives = applied(ask(json!({ "for_hive": "thr_01JD0000000000000000000009" })), vec![why(own)]);
        assert_eq!(job_asked_note("job_start", &hives).as_deref(), Some("Sent to Hive for approval: it is outside."));
        assert_eq!(job_asked_note("job_start", &applied(ask(json!({ "held": 5 })), vec![why(own)])), None, "held: it reaches nobody");
        assert_eq!(job_asked_note("job_start", &applied(ask(json!({ "state": "withdrawn" })), vec![why(own)])), None, "answered by a standing approval");
        for events in [Vec::new(), vec![why("ask_01JD0000000000000000000002")], vec![asked(json!({ "ask": own }))]] {
            assert_eq!(job_asked_note("job_start", &applied(ask(json!({})), events)), None, "no reason kept of it");
        }
        let started = Applied { revision: Revision(7), events: vec![why(own)], output: Output::Created { row: pill_proto::RowRef::new(pill_proto::RowKind::Job, "job_01JD0000000000000000000001") }, replayed: false };
        assert_eq!(job_asked_note("job_start", &started), None);
    }

    /// Heavy jobs given to a provider with no word of how big one may be:
    /// the thread is told what one is held to now, and what it may propose.
    /// Nothing where the member set a ceiling, or there is nothing larger.
    #[test]
    fn a_provider_given_heavy_jobs_says_what_larger_ones_it_offers() {
        let provider = |plugin: &str, more: Value| -> pill_proto::SandboxProvider {
            let mut row = json!({ "id": "sbx_01JD0000000000000000000000", "name": "The `big`\n box", "kind": "integrated", "plugin": plugin, "added_at": 1 });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value(row).unwrap()
        };
        // Named sizes alone (boat.dev): no number it would refuse is offered.
        let note = larger_jobs_note(&provider("boat.dev", json!({}))).expect("boat.dev has larger sizes");
        assert_eq!(note, "One heavy job on `The 'big' box` may be at most default · 4c/8G now. If jobs need more, propose `max_size` (`large`, `xlarge`; the largest is 16c/32G) with `sandbox_provider_update`: the owner approves it in Inbox.");
        // Numbers too (modal.com).
        let note = larger_jobs_note(&provider("modal.com", json!({}))).expect("modal.com has larger sizes");
        assert!(note.contains("`max_size` (`large`, `xlarge`, `max`; the largest is 16c/32G) or `max_vcpu` (up to 16) or `max_ram_gb` (up to 32 GiB)"), "{note}");
        // Numbers alone, with no default said: they are set first.
        let note = larger_jobs_note(&provider("/opt/lab", json!({ "kind": "custom", "resources": { "max_vcpu": 32 } }))).expect("a ceiling to set");
        assert!(note.contains("at most default now") && note.contains("propose `max_vcpu` (up to 32) with") && !note.contains("max_size") && !note.contains("max_ram_gb"), "{note}");
        // Any Linux ceiling the member set stands: GPUs and macOS are none.
        for set in [json!({ "max_size": "small" }), json!({ "max_vcpu": 2 }), json!({ "max_ram_gb": 4 })] {
            assert_eq!(larger_jobs_note(&provider("modal.com", json!({ "sizing": set }))), None, "{set}");
        }
        assert!(larger_jobs_note(&provider("modal.com", json!({ "sizing": { "allow_gpu": true } }))).is_some());
        // Nothing larger, nothing said of sizes, or Macs alone: no note.
        for resources in [json!({ "sizes": [{ "name": "default", "vcpu": 2, "ram_gb": 4 }], "max_vcpu": 2 }), json!({}), json!({ "macos": { "vcpu": 12, "ram_gb": 16 } })] {
            assert_eq!(larger_jobs_note(&provider("/opt/lab", json!({ "kind": "custom", "resources": resources }))), None, "{resources}");
        }
        // A plugin with many sizes: the largest few are named.
        let many: Vec<Value> = (1..=40).map(|n| json!({ "name": format!("s{n}"), "vcpu": n, "ram_gb": n })).collect();
        let note = larger_jobs_note(&provider("/opt/lab", json!({ "kind": "custom", "resources": { "sizes": many } }))).unwrap();
        assert!(note.contains("`s33`") && note.contains("`s40`; the largest is 40c/40G") && !note.contains("`s32`"), "{note}");

        let id = "sbx_01JD0000000000000000000000";
        let given = |args: Value| heavy_jobs_given("sandbox_provider.update", &args).is_some();
        assert!(given(json!({ "provider": id, "use_for_heavy_jobs": true, "max_jobs": 4 })));
        for other in [
            json!({ "provider": id, "use_for_heavy_jobs": false }),
            json!({ "provider": id, "name": "Builds" }),
            json!({ "provider": id, "use_for_heavy_jobs": true, "max_size": "" }),
            json!({ "provider": id, "use_for_heavy_jobs": true, "max_vcpu": 0 }),
            json!({ "use_for_heavy_jobs": true }),
        ] {
            assert!(!given(other.clone()), "{other}");
        }
        assert_eq!(heavy_jobs_given("sandbox_provider.add", &json!({ "provider": id, "use_for_heavy_jobs": true })), None);

        // After a note already there, never in its place.
        let mut answer = json!({ "output": {} });
        add_note(&mut answer, "One.");
        add_note(&mut answer, "Two.");
        assert_eq!(answer["note"], "One. Two.");
    }

    /// `job_start(wait_ms)` of a job given back as a retry keeps its retry
    /// `note` when its wait runs out (`still_running`'s own `note` follows
    /// it); a job started now, or one whose wait says no note, is told
    /// what the wait said, unchanged.
    #[test]
    fn a_retried_job_waited_on_keeps_its_retry_note() {
        let retry = "Matched your identical job job_1 started moments ago and still active, instead of starting a new one.";
        let still = |note: &str| json!({ "status": "still_running", "op": "job_1", "note": note }).as_object().unwrap().clone();
        let mut answer = json!({ "output": {}, "replayed": true, "note": retry, "op": "job_1" });
        extend_waited(&mut answer, still("Still running in background."), true);
        assert_eq!(answer["note"], json!(format!("{retry} Still running in background.")), "{answer}");
        assert_eq!((&answer["replayed"], &answer["status"]), (&json!(true), &json!("still_running")), "{answer}");
        // Ended within the wait: no note of its own, the retry's stays.
        let mut answer = json!({ "replayed": true, "note": retry });
        extend_waited(&mut answer, json!({ "status": "done", "exit_code": 0 }).as_object().unwrap().clone(), true);
        assert_eq!((&answer["note"], &answer["status"]), (&json!(retry), &json!("done")), "{answer}");
        // Started now: the wait's note alone.
        let mut answer = json!({ "output": {}, "op": "job_1" });
        extend_waited(&mut answer, still("Still running in background."), false);
        assert_eq!(answer["note"], json!("Still running in background."), "{answer}");
    }

    /// A slow call is logged with where its time went: a short call by its
    /// whole time, a long poll only by its time in the queues and the
    /// record, so one that waits by design is never logged as slow.
    #[test]
    fn a_slow_call_is_logged_with_where_its_time_went() {
        use crate::record::{CallPhase, CallTimes};
        let thread = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let times = CallTimes {
            total_ms: 6_200,
            queue_wait_ms: 4_000,
            store_ms: 1_500,
            handler_ms: 700,
            phase: CallPhase::Handler,
            dominant: CallPhase::StoreReadWait,
            admit_ms: 0,
            worst_op_ms: 3_900,
            worst_op_phase: CallPhase::StoreReadWait,
            reads: 3,
            writes: 1,
            in_flight: 9,
        };
        let line = slow_call_line("board_post", &thread, "c1", false, &times, 321, 12, SLOW_CALL_MS, None).expect("slow");
        for part in ["tool=board_post", "thread=thr_01JD0000000000000000000011", "call=c1", "phase=store_read_wait", "total_ms=6200", "queue_wait_ms=4000", "handler_ms=700", "store_ms=1500", "worst_op_ms=3900", "reads=3", "writes=1", "in_flight=9", "in_flight_now=12", "response_bytes=321", "long_poll=false"] {
            assert!(line.contains(part), "{part}: {line}");
        }
        let fast = CallTimes { total_ms: 4_999, ..times };
        assert_eq!(slow_call_line("board_post", &thread, "c1", false, &fast, 0, 0, SLOW_CALL_MS, None), None);
        // A long poll that woke 1,500 times over five minutes, each read
        // quick: its summed waits and reads pass the threshold, its longest
        // single one never does. Not slow.
        let parked = CallTimes { total_ms: 300_000, queue_wait_ms: 4_000, store_ms: 6_000, handler_ms: 290_000, dominant: CallPhase::Handler, admit_ms: 2, worst_op_ms: 40, worst_op_phase: CallPhase::StoreRead, reads: 1_500, ..times };
        assert_eq!(slow_call_line("board_read", &thread, "c2", true, &parked, 10, 1, SLOW_CALL_MS, None), None);
        // One of its reads waited six seconds for a reader: slow, and where.
        let stuck = CallTimes { worst_op_ms: 6_000, worst_op_phase: CallPhase::StoreReadWait, ..parked };
        let line = slow_call_line("board_read", &thread, "c3", true, &stuck, 10, 1, SLOW_CALL_MS, None).expect("one slow read");
        assert!(line.contains("phase=store_read_wait") && line.contains("long_poll=true") && line.contains("queue_wait_ms=4000") && line.contains("store_ms=6000"), "{line}");
        // Or it waited for its turn longer than any read took.
        let turned = CallTimes { admit_ms: 5_200, ..parked };
        let line = slow_call_line("board_read", &thread, "c4", true, &turned, 10, 1, SLOW_CALL_MS, None).expect("a long wait for a turn");
        assert!(line.contains("phase=queue_wait"), "{line}");
        let late = slow_call_line("board_read", &thread, "c5", false, &times, 0, 0, SLOW_CALL_MS, Some(CallPhase::StoreRead)).unwrap();
        assert!(late.contains("phase=store_read"), "a call cut short says where it stood: {late}");
    }

    /// Calls turned away busy are logged as a summary at most once every
    /// ten seconds: the first at once, the rest counted by what was full
    /// and said with the next summary, with the fullest it was.
    #[test]
    fn calls_turned_away_busy_are_logged_at_most_once_a_window() {
        let mut log = BusyLog::default();
        let at = std::time::Instant::now();
        let busy = |reason, pressure, cap| Busy { reason, pressure, cap, in_flight: 70, queue_depth: 6, fast_read_queue: 2 };
        let first = log.note("board_post", &busy(BusyReason::ShortPool, 70, 64), at).expect("the first is said at once");
        for part in ["pill-hub: hub_busy", "reason=short_pool", "tool=board_post", "pressure=70", "cap=64", "in_flight=70", "queue_depth=6", "fast_read_queue_depth=2", "short_pool=0", "read_queue=0"] {
            assert!(first.contains(part), "{part}: {first}");
        }
        let soon = at + std::time::Duration::from_secs(3);
        assert_eq!(log.note("board_read", &busy(BusyReason::ReadQueue, 200, 128), soon), None);
        assert_eq!(log.note("board_read", &busy(BusyReason::ReadQueue, 130, 128), soon), None);
        assert_eq!(log.note("item_file", &busy(BusyReason::WriteQueue, 256, 256), soon), None);
        let next = log.note("recall_ask", &busy(BusyReason::LongPollPool, 129, 128), at + BUSY_LOG_EVERY).expect("a window on");
        for part in ["reason=long_poll_pool", "tool=recall_ask", "short_pool=0", "long_poll_pool=0", "read_queue=2", "write_queue=1", "peak_pressure=200", "peak_cap=128"] {
            assert!(next.contains(part), "{part}: {next}");
        }
        assert_eq!(log.note("recall_ask", &busy(BusyReason::LongPollPool, 129, 128), at + BUSY_LOG_EVERY + std::time::Duration::from_secs(1)), None);
    }

    /// A call's timing splits its time into the wait for its turn and in
    /// the record's queues, the record's own work, and the rest; its
    /// dominant phase is where most went.
    #[test]
    fn a_calls_timing_splits_its_time() {
        use crate::record::{CallPhase, CallTiming};
        let began = std::time::Instant::now();
        let timing = CallTiming::started_at(began);
        assert_eq!(timing.phase(), CallPhase::QueueWait);
        timing.admitted(std::time::Duration::from_millis(300), 3);
        assert_eq!(timing.phase(), CallPhase::Handler);
        let times = timing.times_at(began + std::time::Duration::from_millis(1_000));
        assert_eq!((times.total_ms, times.queue_wait_ms, times.store_ms, times.handler_ms, times.in_flight), (1_000, 300, 0, 700, 3));
        assert_eq!(times.dominant, CallPhase::Handler);
        assert_eq!(times.admit_ms, 300);
        assert_eq!(read_deadline_for(None), DEFAULT_HUB_READ_DEADLINE);
        assert_eq!(read_deadline_for(Some(30_000)), std::time::Duration::from_secs(27));
        assert_eq!(read_deadline_for(Some(150_000)), std::time::Duration::from_secs(147));
        assert_eq!(read_deadline_for(Some(4)), std::time::Duration::from_secs(1));
    }

    /// B119: whether a thread may call, by its state and whether it is
    /// held; and that being held is read only where it decides.
    #[test]
    fn a_thread_calls_in_its_turn_or_unheld_between_turns_and_never_parked_or_archived() {
        use pill_proto::ThreadState::{Archived, Asleep, Parked, Queued, Running, Warm};
        let parked = Err("this thread is parked: it can call nothing until it is resumed");
        let archived = Err("this thread is archived: it can call nothing");
        for held in [false, true] {
            for (state, expected) in [(Archived, archived), (Parked, parked), (Running, Ok(()))] {
                let read = std::cell::Cell::new(false);
                let got = may_call::<()>(state, || {
                    read.set(true);
                    Ok(held)
                });
                assert_eq!(got, Ok(expected), "{state:?} held={held}");
                assert!(!read.get(), "{state:?}: whether it is held is never read");
            }
            for state in [Warm, Asleep, Queued] {
                let read = std::cell::Cell::new(false);
                let got = may_call::<()>(state, || {
                    read.set(true);
                    Ok(held)
                });
                let expected = if held { Err(HELD_FROM_NEW_WORK) } else { Ok(()) };
                assert_eq!(got, Ok(expected), "{state:?} held={held}");
                assert!(read.get(), "{state:?}: held is read between turns");
            }
        }
        // Unread: refused, never let through.
        assert_eq!(may_call(Warm, || Err("unread")), Err("unread"));
    }

    /// A worker whose role writes nothing outside.
    const WORKER: AssistantCaller = AssistantCaller::Worker { drafts_outward: false };
    use pill_proto::Caller;

    /// A thread claims and renews only for itself: `item_claim` and
    /// `item_renew` (and `item_file`'s `claim`) let it leave `thread` out,
    /// and say how to put another thread on an item.
    #[test]
    fn a_thread_claims_for_itself_without_naming_a_thread() {
        let all = offered(None);
        let tool = |name: &str| all.iter().find(|(tool, _)| tool.name == name).map(|(tool, _)| tool.clone()).unwrap_or_else(|| panic!("{name} is offered"));
        for name in ["item_claim", "item_renew"] {
            let tool = tool(name);
            let required: Vec<&str> = tool.input["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            assert!(!required.contains(&"thread"), "{name}: {}", tool.input);
            // B118: `lease` may be left out (30 minutes from now).
            assert!(required.contains(&"item") && !required.contains(&"lease"), "{name}: {}", tool.input);
            assert_eq!(tool.input["properties"]["lease"]["default"], json!(pill_proto::command::DEFAULT_ITEM_LEASE_MS), "{name}: {}", tool.input);
            let thread = &tool.input["properties"]["thread"];
            assert!(thread.is_object(), "{name}: {}", tool.input);
            let said = thread["description"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(said.contains("Left out by a thread: itself"), "{name}: {said}");
            assert!(tool.description.contains("`thread` out"), "{name}: {}", tool.description);
        }
        assert!(tool("item_claim").description.contains("`claim_item`"), "{}", tool("item_claim").description);
        assert!(!tool("item_claim").description.contains("for a thread,"), "{}", tool("item_claim").description);
        let file = tool("item_file");
        let claim = serde_json::to_string(&file.input).unwrap().replace("\\n", " ").split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(claim.contains("Left out by a thread: itself"), "{claim}");
    }

    /// The rules a thread meets on `thread_create`'s `folder` and
    /// `item_file`'s `paths` are in their schemas, not only in refusals.
    #[test]
    fn folder_and_item_paths_say_who_may_name_what() {
        let all = offered(None);
        let field = |tool: &str, field: &str| {
            let tool = all.iter().find(|(t, _)| t.name == tool).map(|(t, _)| t.clone()).unwrap_or_else(|| panic!("{tool} is offered"));
            tool.input["properties"][field]["description"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let folder = field("thread_create", "folder");
        assert!(folder.contains("within `paths`' bounds."), "{folder}");
        // What a model reads is the first paragraph alone: where a thread
        // left without one works is said there.
        assert!(folder.contains("Left out: its starter's on its starter's machine, else the sandbox's workspace or its own.") && !folder.contains("Only a member"), "{folder}");
        let paths = field("item_file", "paths");
        assert!(paths.contains("none in `~/.pill`, so no thread's own folder"), "{paths}");
    }

    /// HC-O1: `thread_create` offers an atomic opening message, and
    /// `thread_wait_helpers` joins delegated threads with `any`,
    /// `wake_on_blocked` and `timeout_ms`, each said in its schema; the
    /// hub's own `hub.delegation` is never a thread's tool.
    #[test]
    fn delegation_fields_are_offered_and_said() {
        let all = offered(None);
        let tool = |name: &str| all.iter().find(|(t, _)| t.name == name).map(|(t, _)| t.clone()).unwrap_or_else(|| panic!("{name} is offered"));
        let create = tool("thread_create");
        let first = create.input["properties"]["first_message"]["description"].as_str().unwrap_or_default();
        assert!(first.contains("run at once"), "{first}");
        let wait = tool("thread_wait_helpers");
        for field in ["mode", "helpers", "wake_on_blocked", "timeout_ms"] {
            assert!(wait.input["properties"].get(field).is_some(), "{field}: {}", wait.input);
        }
        let mode = serde_json::to_string(&wait.input).unwrap();
        assert!(mode.contains("\"any\""), "{mode}");
        assert!(wait.description.contains("already done is reported at once"), "{}", wait.description);
        assert!(all.iter().all(|(t, _)| t.name != "hub_delegation"));
    }

    #[test]
    fn every_command_a_thread_may_send_is_a_tool_with_a_name_a_harness_can_use() {
        let all = offered(None);
        assert!(all.len() > 20, "{}", all.len());
        let mut names = HashSet::new();
        for (tool, command) in &all {
            assert!(names.insert(tool.name.clone()), "two commands are offered as `{}`", tool.name);
            assert!(tool.name.len() <= 64 && tool.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'), "{}", tool.name);
            assert_eq!(tool.name, command.replace('.', "_"));
            assert!(!tool.description.trim().is_empty(), "{command}");
            assert!(tool.label.as_deref().is_some_and(|label| !label.ends_with('.') && label.chars().count() <= LABEL_CHARS), "{command}: {:?}", tool.label);
            assert!(!tool.reads, "{command}: a command changes the record");
            assert_eq!(tool.input["type"], "object", "{command}: {}", tool.input);
            assert!(tool.input.get("$schema").is_none() && tool.input.get("title").is_none(), "{command}");
        }
        let commands: Vec<&str> = all.iter().map(|(_, command)| *command).collect();
        // What an agent acts on the record with.
        for wanted in ["item.file", "item.close", "ask.raise", "thread.create", "notice.post"] {
            assert!(commands.contains(&wanted), "{wanted} is not offered");
        }
        // Every setting, the member's too (the record decides whether it
        // applies or is asked of him); nothing else that is a member's alone,
        // and nothing the hub records of its own doing.
        for spec in registry() {
            // A setting sent through a hub tool of its own is no tool itself
            // (`pill_proto::SENT_THROUGH_HUB_TOOLS`). The owner's assistant's
            // admin (TP-3) is offered too, to his assistant family alone
            // (`OWNER_ONLY_TOOLS`).
            let setting = spec.caller == Caller::Member && ((pill_proto::thread_may_send(spec.name) && !pill_proto::sent_through_hub_tool(spec.name)) || pill_proto::owner_assistant_command(spec.name));
            let mine = spec.caller == Caller::Anyone && !pill_proto::human_only(spec.name);
            assert_eq!(commands.contains(&spec.name), mine || setting, "{}", spec.name);
        }
        for (command, _) in pill_proto::SENT_THROUGH_HUB_TOOLS {
            assert!(pill_proto::thread_may_send(command) && !commands.contains(command), "{command} is sent through its hub tool alone");
        }
        assert!(!commands.contains(&"account.finish_sign_in"), "finishing a sign-in is no thread's");
        assert!(commands.contains(&"playbook.create") && commands.contains(&"workspace.set_default_model"));
        // Where runs start and a node's Isolated VM, as the member sets them.
        let tools: Vec<&str> = all.iter().map(|(tool, _)| tool.name.as_str()).collect();
        for tool in ["workspace_set_target", "project_set_target", "project_set_discussion_target", "thread_set_target", "node_vm_configure", "node_vm_stop", "project_set_vm_network", "thread_set_vm_network"] {
            assert!(tools.contains(&tool), "{tool} is not offered");
        }
        // A node's computer use, as the member sets it; what a node says of
        // it is the hub's alone.
        for tool in ["node_cua_configure", "node_cua_restart", "node_cua_release_lease", "node_cua_refresh", "node_cua_permission_open", "node_cua_permission_request", "thread_cua_stop"] {
            assert!(tools.contains(&tool), "{tool} is not offered");
        }
        assert!(!tools.contains(&"hub_node_cua_reported"));
        // A machine's disk cleanup, as the member sets it; what a node says
        // of its folder is the hub's alone.
        for tool in ["node_retention_configure", "node_storage_refresh", "node_gc_run"] {
            assert!(tools.contains(&tool), "{tool} is not offered");
        }
        assert!(!tools.contains(&"hub_node_storage_reported"));
        // A machine's remote commands, asked of the member whatever the turn:
        // every tier's (the way a remote command's refusal names), never a
        // reader's nor a contact's.
        assert!(tools.contains(&"node_remote_commands_configure"), "node_remote_commands_configure is not offered");
        assert!(WORKER_TOOLS.contains(&"node_remote_commands_configure") && READS_ONLY_HELD.contains(&"node_remote_commands_configure"));
        assert!(!CONTACT_RUN_TOOLS.contains(&"node_remote_commands_configure") && !CONTACT_SELF_TOOLS.contains(&"node_remote_commands_configure"));
        let whole = serde_json::to_vec(&all.iter().map(|(tool, _)| tool).collect::<Vec<_>>()).unwrap().len();
        let largest = all.iter().map(|(tool, _)| (serde_json::to_vec(tool).unwrap().len(), tool.name.as_str())).max().unwrap();
        eprintln!("{} tools, {whole} bytes as sent; the largest is `{}` at {} bytes", all.len(), largest.1, largest.0);
    }

    /// A harness's sign-in and updates on the member's machines and his
    /// sign-ins for Views (`crate::sign_in_tools`): the hub's own tools,
    /// the owner's assistant's and Home's alone, in no tier's core list
    /// (found with `tool_find`), never a project's thread's or a contact's,
    /// each the one entry for its setting (no command tool beside it), and
    /// `sidebar_page_auth` never takes a View's sign-in to connect.
    #[test]
    fn the_sign_in_tools_are_homes_and_the_owners_lazy_and_one_per_capability() {
        let hub = hub_tools(None);
        let commands: Vec<String> = offered(None).into_iter().map(|(tool, _)| tool.name).collect();
        let reads: Vec<String> = read_tools(None).into_iter().map(|(tool, _)| tool.name).collect();
        let contact = AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into());
        for name in crate::sign_in_tools::TOOLS {
            let tool = hub.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is offered"));
            assert!(!tool.reads, "{name}");
            assert_eq!(hub.iter().filter(|tool| tool.name == name).count(), 1, "{name} once");
            assert!(!commands.contains(&name.to_owned()) && !reads.contains(&name.to_owned()), "{name} is offered twice");
            for caller in [AssistantCaller::Owner, AssistantCaller::Work] {
                assert!(allowed(name, &caller), "{name}: {caller:?}");
                assert!(!listed(name, &caller), "{name} is core for {caller:?}");
            }
            for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, contact.clone()] {
                assert!(!allowed(name, &caller) && !listed(name, &caller), "{name} is offered to {caller:?}");
            }
            assert!(!WORKER_TOOLS.contains(&name) && !HIVE_TOOLS.contains(&name), "{name}");
            assert!(surface_specs().get(name).is_none_or(|(core, _)| core.is_none()), "{name} has a core tier");
        }
        // The settings each sends are no tools of their own.
        for (command, tool) in pill_proto::SENT_THROUGH_HUB_TOOLS {
            assert!(crate::sign_in_tools::TOOLS.contains(tool), "{tool}");
            assert!(!offered(None).iter().any(|(_, offered)| offered == command), "{command} is a tool of its own");
        }
        let auth = hub.iter().find(|tool| tool.name == crate::sign_in_tools::SIDEBAR_PAGE_AUTH).unwrap();
        assert!(auth.input["properties"].get("bundle").is_none(), "{}", auth.input);
        assert!(!auth.input["properties"]["action"]["enum"].as_array().unwrap().iter().any(|word| word == "connect"), "{}", auth.input);
        // Held to what a hub's configuration names.
        let only = ["harness.*".to_owned()];
        let named: Vec<String> = hub_tools(Some(&only)).into_iter().map(|tool| tool.name).collect();
        assert!(named.contains(&"harness_sign_in".to_owned()) && named.contains(&"harness_updates".to_owned()) && !named.contains(&"sidebar_page_auth".to_owned()), "{named:?}");
        let only = ["sidebar_page.auth".to_owned()];
        assert_eq!(hub_tools(Some(&only)).into_iter().map(|tool| tool.name).collect::<Vec<_>>(), ["sidebar_page_auth"]);
    }

    #[test]
    fn every_assistant_command_and_read_is_a_tool_and_named_by_any_prefix() {
        let commands: Vec<String> = offered(None).into_iter().map(|(t, _)| t.name).collect();
        let reads: Vec<String> = read_tools(None).into_iter().map(|(t, _)| t.name).collect();
        // Every assistant command is a tool (TP-3): saying a sender is not
        // the one a name-only pre-approval names is the owner's assistant's
        // alone (`OWNER_ONLY_TOOLS`); seeing a revealed file stays the
        // member's (a read, below).
        let members_own_commands: [&str; 0] = [];
        assert!(OWNER_ONLY_TOOLS.contains(&"assistant_request_dismiss_match"));
        for spec in pill_proto::registry().iter().filter(|s| s.name.starts_with("assistant.")) {
            let offered_here = commands.contains(&tool_name(spec.name));
            assert_eq!(offered_here, !members_own_commands.contains(&spec.name), "{} is offered: {offered_here}", spec.name);
        }
        for spec in pill_proto::reads().iter().filter(|s| s.name.starts_with("assistant.") || s.name == "recall.ask") {
            let member_only = pill_proto::reads::MEMBER_ONLY_READS.contains(&spec.name);
            assert_eq!(reads.contains(&tool_name(spec.name)), !member_only, "{} is a read tool: {}", spec.name, !member_only);
        }
        // A revealed held file's bytes: a lazy read since TP-2, the owner's
        // assistant's alone (`allowed`; the handler holds it there too).
        assert!(reads.iter().any(|n| n == "assistant_request_attachment"));
        assert!(allowed("assistant_request_attachment", &AssistantCaller::Owner) && !allowed("assistant_request_attachment", &AssistantCaller::Work) && !allowed("assistant_request_attachment", &AssistantCaller::Hive));
        assert!(commands.iter().any(|n| n == "assistant_request_reveal"), "reveal is offered, asked of the member");
        assert!(reads.iter().any(|n| n == "recall_ask"));
        // Named by any prefix of whole parts.
        let group = offered(Some(&["assistant.contact.*".to_owned()]));
        assert!(!group.is_empty() && group.iter().all(|(_, c)| c.starts_with("assistant.contact.")), "{:?}", group.iter().map(|(_, c)| c).collect::<Vec<_>>());
        assert!(group.iter().any(|(_, c)| *c == "assistant.contact.approve"));
        let all = offered(Some(&["assistant.*".to_owned()]));
        assert!(all.len() > group.len() && all.iter().all(|(_, c)| c.starts_with("assistant.")));
        assert!(offered(Some(&["assistant.con.*".to_owned()])).is_empty(), "a prefix is of whole parts");
        assert!(offered(Some(&[".*".to_owned()])).is_empty());
        assert_eq!(read_tools(Some(&["assistant.contact.*".to_owned()])).len(), 2);
    }

    #[test]
    fn each_caller_has_only_the_assistant_tools_its_access_allows() {
        // The hub's own tools too.
        let all: Vec<ToolSpec> = offered(None).into_iter().map(|(t, _)| t).chain(read_tools(None).into_iter().map(|(t, _)| t)).chain(hub_tools(None)).collect();
        let names = |caller: &AssistantCaller| -> Vec<String> { held_to(all.clone(), caller).into_iter().map(|t| t.name).collect() };
        let owner = names(&AssistantCaller::Owner);
        // Every tool but a project Hive's own, which only the record's
        // project Hive (or the member) is not refused, and the retired
        // playbook tools, which no thread is offered.
        assert_eq!(owner.len(), all.len() - HIVE_ONLY_TOOLS.len() - RETIRED_TOOLS.len(), "the owner's assistant has every tool but a project Hive's own and the retired ones");
        for name in HIVE_ONLY_TOOLS {
            assert!(all.iter().any(|t| t.name == *name), "`{name}` is no tool");
            assert!(!owner.contains(&name.to_string()) && !names(&AssistantCaller::Work).contains(&name.to_string()), "{name} is offered outside a project");
            assert!(names(&AssistantCaller::Hive).contains(&name.to_string()), "the Hive is not offered {name}");
        }
        for wanted in ["assistant_contact_approve", "assistant_a2a_reply", "assistant_requests_list", "assistant_audit_undo", "recall_ask"] {
            assert!(owner.iter().any(|n| n == wanted), "{wanted}");
        }
        let work = names(&AssistantCaller::Work);
        assert!(work.iter().any(|n| n == "assistant_a2a_send") && work.iter().any(|n| n == "assistant_a2a_capabilities"));
        assert!(work.iter().all(|n| !n.starts_with("assistant_") || n == "assistant_a2a_send" || n == "assistant_a2a_capabilities"));
        assert!(work.iter().any(|n| n == "item_file"));

        let read_only = names(&AssistantCaller::Contact((pill_proto::Capabilities::preset(pill_proto::Tier::ReadOnly).unwrap()).into()));
        assert!(read_only.iter().all(|n| !n.starts_with("assistant_")), "{read_only:?}");
        assert!(read_only.iter().all(|n| !n.starts_with("recall_") && n != "threads_index"), "{read_only:?}");
        assert!(read_only.iter().all(|n| !n.starts_with("item_") && !n.starts_with("board_")), "{read_only:?}");
        assert!(!allowed("assistant_contact_set_tier", &AssistantCaller::Contact((pill_proto::Capabilities::preset(pill_proto::Tier::ReadOnly).unwrap()).into())));

        let trusted = names(&AssistantCaller::Contact((pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap()).into()));
        assert!(trusted.iter().any(|n| n == "recall_search"), "a trusted contact reads its own memory");
        // Searching thread text reaches every thread a caller sees: never a contact's.
        assert!(!trusted.iter().any(|n| n == "threads_search") && !read_only.iter().any(|n| n == "threads_search"));
        assert!(!MEMORY_TOOLS.contains(&"threads_search") && !CONTACT_RUN_TOOLS.contains(&"threads_search"));
        assert!(allowed("threads_search", &WORKER) && allowed("threads_search", &AssistantCaller::Hive) && allowed("threads_search", &AssistantCaller::Work));
        // Find inside a thread reads it and the threads linked to it, as
        // `threads_search` does: a worker's, the Hive's, never a contact's.
        assert!(!trusted.iter().any(|n| n == "thread_find") && !read_only.iter().any(|n| n == "thread_find"));
        assert!(!MEMORY_TOOLS.contains(&"thread_find") && !CONTACT_RUN_TOOLS.contains(&"thread_find"));
        assert!(allowed("thread_find", &WORKER) && allowed("thread_find", &AssistantCaller::Hive) && allowed("thread_find", &AssistantCaller::Work));
        // Its assistant tools: agent-to-agent, and the shared notes of the
        // hive mind it shares (Assistant Hive Mind S2), never the owner's
        // management of the assistant.
        assert!(trusted.iter().all(|n| !n.starts_with("assistant_") || n.starts_with("assistant_a2a_") || n.starts_with("assistant_note_")));
        assert!(trusted.iter().any(|n| n == "assistant_note_write") && !read_only.iter().any(|n| n.starts_with("assistant_note_") || n == "thread_ask_peer"));
        assert!(trusted.iter().all(|n| !n.starts_with("board_") && !n.starts_with("hub_") && !n.starts_with("places_")));
        assert!(!allowed("assistant_contact_approve", &AssistantCaller::Contact((pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap()).into())));
    }

    #[test]
    fn a_contacts_tools_are_an_allowlist_never_the_workspaces() {
        let all: Vec<ToolSpec> = offered(None).into_iter().map(|(t, _)| t).chain(read_tools(None).into_iter().map(|(t, _)| t)).collect();
        let every = pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false };
        for caps in [pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap(), every] {
            let caller = AssistantCaller::Contact((caps).into());
            let mut names: Vec<String> = held_to(all.clone(), &caller).into_iter().map(|t| t.name).collect();
            names.sort();
            let mut wanted: Vec<String> = ["channel_send", CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION, CHANNEL_LOCATION_REQUEST, RENDER_IMAGE].iter().chain(MEMORY_TOOLS).chain(A2A_TOOLS).chain(CONTACT_RUN_TOOLS).chain(CONTACT_SELF_TOOLS)
                // Contact wikis, where its mode says any (a 1:1 conversation: reads and writes).
                .chain(if caps.wiki.is_some_and(|m| m != pill_proto::ContactWikiMode::Off) { pill_proto::CONTACT_WIKI_READ_TOOLS.iter().chain(pill_proto::CONTACT_WIKI_WRITE_TOOLS).collect::<Vec<_>>() } else { Vec::new() })
                // Its hive mind's notes and peers, where it shares one (S2).
                .chain(if caps.hive_mind.is_some_and(pill_proto::AssistantHiveMindMode::shares) { CONTACT_HIVE_TOOLS.iter().collect::<Vec<_>>() } else { Vec::new() })
                .filter(|n| all.iter().any(|t| t.name == **n)).map(|n| n.to_string()).collect();
            wanted.sort();
            assert_eq!(names, wanted, "a contact has exactly the tools named for it");
            for never in ["thread_create", "thread_send", "thread_steer", "thread_handoff", "discussion_create", "item_file", "board_post", "board_reply", "project_create", "routine_create", "wake_set", "account_add", "node_pair", "workspace_rename", "settings_set", "assistant_contact_approve", "assistant_audit_undo", "places_list", "hub_reset_plan"] {
                assert!(!allowed(never, &caller), "{never} is never a contact's");
            }
        }
        // A command nobody has named yet is not a contact's.
        assert!(!allowed("frobnicate_everything", &AssistantCaller::Contact((every).into())));
        // Each switch takes away its own.
        let off = AssistantCaller::Contact((pill_proto::Capabilities::default()).into());
        for name in ["channel_send", CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND, CHANNEL_LOCATION, CHANNEL_LOCATION_REQUEST, RENDER_IMAGE, "recall_search", "assistant_a2a_send"] {
            assert!(!allowed(name, &off), "{name}");
        }
    }

    /// PC-4 (owner directive): the card tools are every agent's. Every
    /// kind of the owner's thread (his Assistant, Home and its member
    /// discussions, a project's Hive and its discussions, a worker and a
    /// writer) is offered all four; a reader lists its cards alone; a
    /// contact's conversation all four where it writes on its line, and
    /// none sealed in, as a helper that answers no conversation, with no
    /// reply of its own, or on a hub with cards off.
    #[test]
    fn the_card_tools_are_every_agents_within_their_walls() {
        for caller in [AssistantCaller::Owner, AssistantCaller::Work, AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }] {
            for name in crate::cards::TOOLS {
                assert!(allowed(name, &caller), "{caller:?} is offered {name}");
            }
        }
        for name in [crate::cards::CREATE, crate::cards::UPDATE, crate::cards::REVOKE] {
            assert!(READS_ONLY_HELD.contains(&name), "a reader makes no card: {name}");
        }
        assert!(!READS_ONLY_HELD.contains(&crate::cards::LIST), "a reader lists them");
        let trusted = ContactCaller { cards: true, ..ContactCaller::from(pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap()) };
        assert!(trusted.caps.auto_reply);
        for name in crate::cards::TOOLS {
            assert!(allowed(name, &AssistantCaller::Contact(trusted)), "a contact's conversation is offered {name}");
            assert!(allowed(name, &AssistantCaller::Contact(ContactCaller { in_project: true, ..trusted })), "routed into a project, still {name}");
            for tier in [pill_proto::Tier::Trusted, pill_proto::Tier::Custom] {
                assert!(!allowed(name, &AssistantCaller::Contact(ContactCaller { cards: false, tier, ..trusted })), "cards off, {tier:?}: no {name}");
            }
            assert!(!allowed(name, &AssistantCaller::Contact(ContactCaller { sealed: true, ..trusted })), "sealed in: no {name}");
            assert!(!allowed(name, &AssistantCaller::Contact(ContactCaller { helper: true, writes_channel: false, ..trusted })), "a helper answering nobody: no {name}");
            let silent = pill_proto::Capabilities { auto_reply: false, ..trusted.caps };
            assert!(!allowed(name, &AssistantCaller::Contact(ContactCaller { caps: silent, ..trusted })), "no reply of its own: no {name}");
            // The owner's policy (ask_01MADB6FZWZ4F3784K8SXHEJ3N): `read_only`
            // ("No tools"), or fine-tuned without tools, makes no card.
            let read_only = ContactCaller { cards: true, tier: pill_proto::Tier::ReadOnly, ..ContactCaller::from(pill_proto::Capabilities::preset(pill_proto::Tier::ReadOnly).unwrap()) };
            assert!(read_only.caps.auto_reply && !read_only.caps.run_tools, "the premise: it replies, runs no tools");
            assert!(!allowed(name, &AssistantCaller::Contact(read_only)), "read_only: no {name}");
            let no_tools = pill_proto::Capabilities { run_tools: false, ..trusted.caps };
            assert!(!allowed(name, &AssistantCaller::Contact(ContactCaller { caps: no_tools, ..trusted })), "no tools: no {name}");
            assert!(!allowed(name, &AssistantCaller::Contact(ContactCaller::default())), "a contact gone: no {name}");
        }
    }

    /// `ask_raise` as sent says a part flat (`kind` naming every kind, what
    /// each needs said, `recommended`'s rule), within its 4 KB, alike on
    /// the full surface and the tiered one; each kind's whole schema, with
    /// what it is refused without as required, is `reply_formats`'
    /// `ask_parts`.
    #[test]
    fn ask_raise_as_sent_says_what_every_part_needs_and_what_recommended_takes() {
        let (tool, _) = offered(None)
            .into_iter()
            .find(|(tool, _)| tool.name == "ask_raise")
            .expect("ask_raise is offered");
        let sent = tool.input.to_string();
        for wanted in ["Needs: choice(options)", "approve(action,does,where,undo)", "text|file|model(question)", "sign_off(what,proofs)", "connect(connection|account)", "computer_use(what)", "reply_formats, ask_parts", "else `yes`/`no`", "text: words", "option `id` (set one)"] {
            assert!(sent.contains(wanted), "ask_raise as sent lacks {wanted:?}: {sent}");
        }
        for never in ["\"oneOf\"", "\"$ref\"", "\"$defs\"", "\"additionalProperties\""] {
            assert!(!sent.contains(never), "ask_raise as sent says {never}: {sent}");
        }
        let kinds: Vec<&str> = pill_proto::ask::PartKind::ALL.iter().map(|kind| kind.as_str()).collect();
        assert_eq!(tool.input["properties"]["parts"]["items"]["properties"]["kind"]["enum"], json!(kinds));
        // The same on the tiered surface, and compacting again changes nothing.
        assert_eq!(without_refs(&tool.input), tool.input);
        assert_eq!(compact_schema(tool.input.clone()), tool.input);
        let bytes = serde_json::to_vec(&json!({ "name": tool.name, "description": tool.description, "input": tool.input })).unwrap().len();
        eprintln!("ask_raise as sent (full and tiered alike): {bytes} B");
        assert!(bytes <= 4_096, "ask_raise is {bytes} B as sent");
        // Each kind whole in `reply_formats`: a branch that lists what the
        // kind is refused without as required, with no default.
        let format = pill_proto::attach::reply_formats();
        let part = &format["ask_parts"]["part"];
        fn within<'a>(schema: &'a serde_json::Value, wanted: &dyn Fn(&serde_json::Value) -> bool, found: &mut Vec<&'a serde_json::Value>) {
            if wanted(schema) {
                found.push(schema);
            }
            match schema {
                serde_json::Value::Object(map) => map.values().for_each(|v| within(v, wanted, found)),
                serde_json::Value::Array(list) => list.iter().for_each(|v| within(v, wanted, found)),
                _ => {}
            }
        }
        for kind in pill_proto::ask::PartKind::ALL {
            let mut found = Vec::new();
            for key in ["oneOf", "anyOf", "allOf"] {
                if let Some(branches) = part.get(key) {
                    within(branches, &|s| s["properties"]["kind"]["const"] == kind.as_str() || s["properties"]["kind"]["enum"] == json!([kind.as_str()]), &mut found);
                }
            }
            assert!(!found.is_empty(), "no {} branch in {part}", kind.as_str());
            for branch in found {
                let required = branch["required"].as_array().expect("a `required` list");
                assert!(required.iter().any(|r| r == "kind"), "`kind` is not required: {branch}");
                for field in kind.required_fields() {
                    assert!(required.iter().any(|r| r == field), "{}: `{field}` is not required: {branch}", kind.as_str());
                    assert!(branch["properties"][field].get("default").is_none(), "{}: `{field}` has a default: {branch}", kind.as_str());
                }
            }
        }
        // Doc comments keep their line breaks: read them as one line.
        let mut said = Vec::new();
        within(part, &|s| s.get("description").is_some_and(serde_json::Value::is_string), &mut said);
        let whole = said.iter().map(|s| s["description"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
        for wanted in ["Required, not empty: the action", "Required, not empty: how to undo it.", "your words for `text`"] {
            assert!(whole.contains(wanted), "ask_parts lacks {wanted:?}");
        }
    }

    #[test]
    fn a_sandboxes_tools_are_offered_to_every_thread_and_never_to_a_contact() {
        let every = pill_proto::Capabilities { run_tools: true, auto_reply: true, ..Default::default() };
        for caller in [AssistantCaller::Owner, AssistantCaller::Work, AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: false }] {
            assert!(offers_sandbox_reads(&caller), "{caller:?}");
        }
        for caps in [pill_proto::Capabilities::default(), every] {
            assert!(!offers_sandbox_reads(&AssistantCaller::Contact((caps).into())), "never a contact's");
        }
        // Never in a tier's list: offered beside it alone.
        for tool in [SANDBOX_PREVIEW, SANDBOX_PREVIEW_REVOKE, SANDBOX_DESTROY] {
            assert!(!read_tools(None).iter().any(|(t, _)| t.name == tool), "{tool}");
            assert!(sandbox_read_tools().iter().any(|(t, _)| t.name == tool), "{tool}");
            assert!(!allowed(tool, &AssistantCaller::Contact((every).into())), "{tool}");
        }
        // Destroying and revoking are never offered as read-only, and are
        // held from a thread that only reads; previewing is neither.
        for (tool, reads) in [(SANDBOX_DESTROY, false), (SANDBOX_PREVIEW_REVOKE, false), (SANDBOX_PREVIEW, true)] {
            let spec = sandbox_read_tools().into_iter().find(|(t, _)| t.name == tool).unwrap().0;
            assert_eq!((spec.reads, held_from_reader(tool)), (reads, !reads), "{tool}");
        }
    }

    #[test]
    fn the_tools_can_be_held_to_the_commands_that_are_named() {
        let only = ["item.*".to_owned(), "ask.raise".to_owned()];
        let some = offered(Some(&only));
        assert!(some.iter().all(|(_, command)| command.starts_with("item.") || *command == "ask.raise"));
        assert!(some.iter().any(|(tool, _)| tool.name == "item_file") && some.iter().any(|(tool, _)| tool.name == "ask_raise"));
        assert!(some.len() < offered(None).len());
        assert!(offered(Some(&[])).is_empty(), "with none named, none is offered");
        assert_eq!(offered(Some(&["*".to_owned()])).len(), offered(None).len());
        // A command that is a member's alone and not a setting is not offered
        // by naming it.
        assert!(offered(Some(&["role.delete".to_owned(), "attachment.upload".to_owned()])).iter().all(|(_, command)| *command != "attachment.upload"));
    }

    /// `files_reveal` acts on a machine's desktop, so it is the owner's and
    /// Home's alone: never a project's worker, writer or Hive, nor a
    /// contact's, whatever their access.
    #[test]
    fn files_reveal_is_the_owners_and_homes_alone() {
        let every = pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false };
        assert!(allowed("files_reveal", &AssistantCaller::Owner));
        assert!(allowed("files_reveal", &AssistantCaller::Work));
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Contact((every).into()), AssistantCaller::Contact((pill_proto::Capabilities::default()).into())] {
            assert!(!allowed("files_reveal", &caller), "{caller:?}");
        }
        // Its sibling reads stay a worker's: only the reveal is held back.
        assert!(allowed("files_volumes", &AssistantCaller::Worker { drafts_outward: false }));
    }

    /// Every tool held from a thread in an Isolated VM is one the hub has,
    /// and the two file reads it keeps say the hub's kept files alone.
    #[test]
    fn a_vm_threads_list_keeps_the_hubs_uploads_and_no_machine() {
        let every = all_registered();
        for held in VM_HELD {
            assert!(every.iter().any(|tool| tool.name == *held) || crate::git_handoff::is_tool(held) || crate::file_save::is_tool(held) || crate::file_write::is_agent_write_tool(held), "`{held}` is no tool");
        }
        let kept = held_to_vm(every.clone());
        assert!(kept.iter().all(|tool| !VM_HELD.contains(&tool.name.as_str())));
        for name in ["files_list_on_node", "files_read_from_node"] {
            let tool = kept.iter().find(|tool| tool.name == name).expect(name);
            assert!(tool.input["properties"].get("place").is_none() && tool.input["properties"].get("path").is_some(), "{}", tool.input);
            assert_eq!(tool.input["properties"]["node"]["enum"], json!(["hub"]));
            assert_eq!(tool.input["required"], json!(["node", "path"]));
        }
        // Anything else is as it was.
        for tool in kept.iter().filter(|tool| !tool.name.starts_with("files_")) {
            assert_eq!(Some(tool), every.iter().find(|was| was.name == tool.name));
        }
    }

    /// Every step of the owner's integration setup is held from a thread in
    /// an Isolated VM: each setup tool, the read of a profile's secrets and
    /// each step asked of the member, so one added to any of those lists is
    /// held too. Using a connected one, reading the catalog and asking for
    /// access are not setup, and stay.
    #[test]
    fn every_integration_setup_tool_is_held_from_a_vm_thread() {
        let named = |dotted: &str| dotted.replacen('.', "_", 1);
        let setup: Vec<String> = crate::integrations::SETUP_TOOLS
            .iter()
            .map(|tool| (*tool).to_owned())
            .chain([named(crate::integrations::SECRETS_STATUS_READ)])
            .chain(pill_proto::INTEGRATION_SETUP_ASKED.iter().map(|command| named(command)))
            .collect();
        assert_eq!(setup.len(), 15);
        let kept = held_to_vm(all_registered());
        for tool in &setup {
            assert!(VM_HELD.contains(&tool.as_str()), "{tool} is not held");
            assert!(!kept.iter().any(|spec| spec.name == *tool), "{tool} is offered");
        }
        for tool in [crate::integrations::CATALOG_TOOL, crate::integrations::EXEC_TOOL, crate::integrations::SUGGEST_TOOL, crate::integrations::REQUEST_ACCESS_TOOL] {
            assert!(!VM_HELD.contains(&tool) && kept.iter().any(|spec| spec.name == tool), "{tool} stays");
        }
    }

    /// A harness's sign-in and updates, done on the owner's machines, are
    /// held from a thread in an Isolated VM; his sign-ins for Views, which
    /// the hub alone keeps, stay. One added to `sign_in_tools::TOOLS` is
    /// put on one side or the other here.
    #[test]
    fn a_harnesss_sign_in_and_updates_are_held_from_a_vm_thread() {
        let kept = held_to_vm(all_registered());
        let (stay, held): (Vec<&str>, Vec<&str>) = crate::sign_in_tools::TOOLS.into_iter().partition(|name| kept.iter().any(|tool| tool.name == *name));
        assert_eq!(held, ["harness_sign_in", "harness_updates"]);
        assert_eq!(stay, ["sidebar_page_auth"]);
        assert!(held.iter().all(|name| VM_HELD.contains(name)));
    }

    /// `files_grep` is held as `files_read_from_node` is: every tier's,
    /// never a contact's; and the four reads of the owner's files are
    /// listed outright to a thread in a cloud sandbox, found with
    /// `tool_find` by any other, under the tiered surface (RF-1).
    #[test]
    fn a_sandbox_thread_is_listed_the_owners_files_and_any_other_finds_them() {
        let every = pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false };
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Owner, AssistantCaller::Work] {
            assert_eq!(allowed("files_grep", &caller), allowed("files_read_from_node", &caller), "{caller:?}");
            assert!(allowed("files_grep", &caller), "{caller:?}");
        }
        assert!(!allowed("files_grep", &AssistantCaller::Contact(every.into())));
        // The reads, and the hub's own writes of the owner's files beside them.
        let held = |caller: &AssistantCaller| held_to(read_tools(None).into_iter().map(|(tool, _)| tool).chain(crate::file_write::agent_write_specs()).collect(), caller);
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work] {
            let (listed, _) = split(held(&caller), &caller);
            let (in_sandbox, _) = split_with(held(&caller), &caller, SANDBOX_FILES_LISTED);
            for name in SANDBOX_FILES_LISTED {
                assert!(!listed.iter().any(|tool| tool.name == *name), "{name} is found, not listed, off a sandbox: {caller:?}");
                assert!(in_sandbox.iter().any(|tool| tool.name == *name), "{name} is listed in a sandbox: {caller:?}");
            }
        }
    }

    /// Seamless writes (itm_01MAACFWKFTPW8V4DV1FPQD6JT): the five writes of
    /// the owner's files are the hub's own tools, every tier's from the
    /// worker up (never a contact's), none core; held from a thread that
    /// only reads, which is told why in their own words; a thread in a
    /// cloud sandbox is listed the write and the edit outright, and finds
    /// the move, the delete and the folder with `tool_find`. Each is under
    /// 2 KB as sent, says it changes things, and has a label.
    #[test]
    fn the_owners_files_are_written_by_every_tier_but_a_reader_and_a_contact() {
        let every = pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false };
        let specs = crate::file_write::agent_write_specs();
        assert_eq!(specs.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), crate::file_write::AGENT_WRITE_TOOLS);
        let hub_names: Vec<String> = hub_tools(None).into_iter().map(|tool| tool.name).collect();
        for tool in &specs {
            let name = tool.name.as_str();
            assert!(hub_names.iter().any(|offered| offered == name), "{name} is the hub's own");
            assert!(!pill_proto::reads().iter().any(|read| tool_name(read.name) == name) && !offered(None).iter().any(|(offered, _)| offered.name == name), "{name} is no command or read of the record's");
            let sent = serde_json::to_vec(&json!({ "name": tool.name, "description": tool.description, "input": tool.input })).unwrap().len();
            assert!(sent < 2_048, "{name} is {sent} B as sent");
            assert!(!tool.reads && tool.label.is_some(), "{name}");
            for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
                assert!(allowed(name, &caller), "{name}: {caller:?}");
            }
            for caller in [AssistantCaller::Contact(every.into()), AssistantCaller::Contact(pill_proto::Capabilities::default().into())] {
                assert!(!allowed(name, &caller), "{name}: {caller:?}");
            }
            assert!(WORKER_TOOLS.contains(&name) && READS_ONLY_HELD.contains(&name) && held_from_reader(name), "{name}");
            assert_eq!(reads_only_refused(name), FILES_WRITE_READS_ONLY_REFUSED);
        }
        assert!(FILES_WRITE_READS_ONLY_REFUSED.contains("\"read_only\""));
        let in_sandbox: Vec<&str> = SANDBOX_FILES_LISTED.iter().copied().filter(|name| crate::file_write::is_agent_write_tool(name)).collect();
        assert_eq!(in_sandbox, [crate::file_write::WRITE_TOOL, crate::file_write::EDIT_TOOL]);
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work] {
            let (listed, _) = split(specs.clone(), &caller);
            assert!(listed.is_empty(), "none core: {:?}", listed.iter().map(|tool| &tool.name).collect::<Vec<_>>());
        }
    }

    /// WB-4A: a Hive Review of the wiki is listed its own core under the
    /// tiered surface: every tool its checklist has it call, so it finds none
    /// of them first, and no other of the Hive's core; the rest it finds,
    /// flat-only ones too, but those it is held from. Any other Hive thread
    /// is listed as before.
    #[test]
    fn a_wiki_review_is_listed_its_checklists_tools_alone_and_any_other_hive_thread_as_before() {
        let hive = AssistantCaller::Hive;
        let registered: HashSet<String> = all_registered().into_iter().map(|tool| tool.name).collect();
        for name in WIKI_REVIEW_CORE {
            assert!(registered.contains(*name), "{name} is a tool the hub serves");
            assert!(allowed(name, &hive), "{name} is the Hive's");
            assert!(!WIKI_REVIEW_HELD.contains(name), "{name} is held from a review");
        }
        // Every tool the checklist names is listed, but the one it is told
        // never to call; and every tool listed but the files' own read, which
        // a review with no checkout reads a machine's by, is named by it or
        // by its brief.
        for scheduled in [false, true] {
            let prompt = pill_proto::wiki_review_prompt("Project", scheduled, None);
            let named: HashSet<&str> = crate::runner::prompt::tools_named(&prompt).collect();
            assert!(prompt.contains("never call `wiki_check_watch_paths`"), "{prompt}");
            for name in &named {
                assert_eq!(WIKI_REVIEW_CORE.contains(name), *name != "wiki_check_watch_paths", "the review's checklist names {name}");
            }
            for name in WIKI_REVIEW_CORE {
                assert!(named.contains(name) || *name == "files_read_from_node", "{name} is listed, though the checklist never names it");
            }
        }
        // In a sandbox it is listed the reads of the owner's files, every one
        // any other thread there is, and none of the writes.
        assert_eq!(SANDBOX_FILES_LISTED.iter().copied().filter(|name| !crate::file_write::is_agent_write_tool(name)).collect::<Vec<_>>(), SANDBOX_FILES_READ);
        let names = |list: &[ToolSpec]| -> Vec<String> { list.iter().map(|tool| tool.name.clone()).collect() };
        let tiered = crate::config::ToolSurface::Tiered;
        // The record's commands and reads, and the hub's own tools, where the
        // writes of the owner's files are.
        let held = held_to_wiki_review(held_to(every().into_iter().chain(hub_tools(None)).collect(), &hive));
        for in_sandbox in [false, true] {
            let listing = Listing::wiki_review(in_sandbox);
            let mut wanted: Vec<&str> = WIKI_REVIEW_CORE.to_vec();
            wanted.extend(SANDBOX_FILES_READ.iter().filter(|name| in_sandbox && !WIKI_REVIEW_CORE.contains(name)));
            wanted.sort_unstable();
            let review = names(&listed_for_as(held.clone(), &hive, tiered, &listing));
            assert_eq!(review[..2], [TOOL_FIND, TOOL_RUN]);
            assert_eq!(review[2..], wanted, "in a sandbox: {in_sandbox}");
            assert!(!review.iter().any(|name| crate::file_write::is_agent_write_tool(name)), "in a sandbox: {in_sandbox}: {review:?}");
            // Whole on the full surface; on the tiered nothing held is lost
            // but what speaks on a channel or writes the owner's files.
            assert_eq!(names(&listed_for_as(held.clone(), &hive, crate::config::ToolSurface::Full, &listing)), names(&held));
            let (listed_now, unlisted) = split_as(held.clone(), &hive, &listing);
            let unreached = held.iter().filter(|tool| WIKI_REVIEW_UNREACHED.contains(&tool.name.as_str())).count();
            assert_eq!((unreached, listed_now.len() + unlisted.len()), (WIKI_REVIEW_UNREACHED.len(), held.len() - unreached));
            for name in ["job_start", "item_claim", "board_post", "thread_send", "thread_answer_peer", "wiki_check_watch_paths"] {
                assert!(unlisted.iter().any(|tool| tool.name == name), "{name} is found");
                let found = find(&unlisted, &listed_now, name, None);
                assert_eq!(found["matches"][0]["name"], json!(name), "{found}");
            }
            for name in WIKI_REVIEW_HELD.iter().chain(WIKI_REVIEW_UNREACHED) {
                assert!(!listed_now.iter().chain(&unlisted).any(|tool| tool.name == *name), "{name} is neither listed nor found");
            }
        }
        // What it never reaches is the channels' words and every write of the
        // owner's files, each refused in its own words; their reads it keeps.
        assert_eq!(WIKI_REVIEW_UNREACHED, [WIKI_REVIEW_UNSPOKEN, &crate::file_write::AGENT_WRITE_TOOLS].concat());
        for name in WIKI_REVIEW_UNREACHED {
            let why = if WIKI_REVIEW_UNSPOKEN.contains(name) { WIKI_REVIEW_UNSPOKEN_REFUSED } else { WIKI_REVIEW_FILES_REFUSED };
            assert_eq!(wiki_review_unreached_refused(name), why, "{name}");
        }
        assert!(!SANDBOX_FILES_READ.iter().any(|name| WIKI_REVIEW_UNREACHED.contains(name)));
        // Every flat-only tool is one or the other: listed, run through
        // `tool_run` as `job_start` is, or never spoken with.
        for tool in held.iter().filter(|tool| flat_only(&tool.name)) {
            let name = tool.name.as_str();
            assert!(WIKI_REVIEW_CORE.contains(&name) || WIKI_REVIEW_UNSPOKEN.contains(&name) || name == "job_start", "{name}: decide how a wiki review reaches it");
        }
        // A field it is not shown is one its tool has and never needs, and
        // the tool it may find or be told of after a wrong call is whole.
        for (name, fields) in WIKI_REVIEW_OMITTED {
            assert!(WIKI_REVIEW_CORE.contains(name), "{name} is listed");
            let whole = held.iter().find(|tool| tool.name == *name).unwrap();
            let shown = listed_for_as(held.clone(), &hive, tiered, &Listing::wiki_review(false)).into_iter().find(|tool| tool.name == *name).unwrap();
            for field in *fields {
                assert!(whole.input["properties"].get(field).is_some(), "{name} takes no `{field}`");
                assert!(!whole.input["required"].as_array().is_some_and(|required| required.contains(&json!(field))), "{name} needs `{field}`");
                assert!(shown.input["properties"].get(field).is_none(), "{name} shows `{field}`");
            }
            assert_eq!(shown.input["properties"].as_object().unwrap().len() + fields.len(), whole.input["properties"].as_object().unwrap().len(), "{name}: no other is hidden");
        }
        // Any other thread: byte for byte what its tier's core gives.
        for caller in callers() {
            let held = held_to(every(), &caller);
            assert_eq!(listed_for_as(held.clone(), &caller, tiered, &Listing::default()), listed_for(held, &caller, tiered), "{caller:?}");
        }
    }

    /// WB-3B: a review's core only lists what a thread is held: a worker
    /// never gains a wiki tool it is not allowed, and a held list without
    /// the wiki's writes (a thread that only reads) gains none of them,
    /// neither listed nor found.
    #[test]
    fn a_wiki_reviews_core_never_grants_a_tool_its_caller_is_not_held() {
        let tiered = crate::config::ToolSurface::Tiered;
        let listing = Listing::wiki_review(true);
        for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive] {
            let held = held_to(every(), &caller);
            let list = listed_for_as(held.clone(), &caller, tiered, &listing);
            for tool in &list {
                assert!(tool.name == TOOL_FIND || tool.name == TOOL_RUN || held.iter().any(|h| h.name == tool.name), "{} is held: {caller:?}", tool.name);
            }
            for name in WIKI_REVIEW_CORE {
                let is_listed = list.iter().any(|tool| tool.name == *name);
                assert_eq!(is_listed, allowed(name, &caller), "{name} is listed only where it is allowed: {caller:?}");
            }
        }
        for name in ["wiki_move", "wiki_archive"] {
            assert!(!allowed(name, &WORKER), "{name} is not a worker's");
        }
        let writes = ["wiki_write", "wiki_move", "wiki_archive", "wiki_verify", "wiki_flag_stale", "wiki_check_watch_paths"];
        let hive = AssistantCaller::Hive;
        let mut reads_only = held_to(every(), &hive);
        reads_only.retain(|tool| !writes.contains(&tool.name.as_str()));
        let (listed_now, unlisted) = split_as(reads_only.clone(), &hive, &listing);
        let list = listed_for_as(reads_only, &hive, tiered, &listing);
        for name in writes {
            assert!(!listed_now.iter().chain(&unlisted).chain(&list).any(|tool| tool.name == name), "{name} is not held, so never listed nor found");
        }
    }

    /// WB-3B: a thread is a wiki review only when the hub opened it for a
    /// Hive Review of the wiki: never a project's own thread, another hub
    /// discussion, or a thread the record does not have. Read with the
    /// routine flag from one read of its row.
    #[test]
    fn a_wiki_review_is_the_hubs_review_discussion_alone() {
        use pill_proto::{Envelope, Output};
        use pill_record::{RecordStore, SqliteStore};
        let mut store = SqliteStore::in_memory().unwrap();
        let now: pill_proto::Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let command = |name: &str, args: &Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: {why}: {args}")) };
        let made = |store: &mut SqliteStore, n: &str, actor: &Actor, command: Command| match store.apply(&Envelope::new(n.to_owned(), actor.clone(), command), now).unwrap().output {
            Output::Created { row } => row.id.parse::<ThreadId>().unwrap_or_else(|_| panic!("{}", row.id)),
            other => panic!("{other:?}"),
        };
        let project = match store.apply(&Envelope::new("m1".to_owned(), me.clone(), command("project.create", &json!({ "name": "Shop" }))), now).unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let hub_thread = |store: &mut SqliteStore, n: &str, why: &str| {
            let origin = serde_json::to_value(pill_proto::ThreadOrigin::Hub { why: why.into(), hidden: false, scope: None }).unwrap();
            made(store, n, &Actor::Hub, command("thread.create", &json!({ "title": why, "project": project, "origin": origin })))
        };
        let review = hub_thread(&mut store, "h1", pill_proto::WIKI_REVIEW_WHY);
        let other = hub_thread(&mut store, "h2", "A check-in");
        let plain = made(&mut store, "m2", &me, command("thread.create", &json!({ "title": "Worker", "project": project })));
        let missing: ThreadId = "thr_01M97EWDP5QCEZDEZM20FGYDE9".parse().unwrap();
        assert!(wiki_review(&store, &review).unwrap());
        assert_eq!(thread_flags(&store, &review).unwrap(), ThreadFlags { routine: false, wiki_review: true, check_in: false });
        for not in [&other, &plain, &missing] {
            assert!(!wiki_review(&store, not).unwrap(), "{not}");
            assert_eq!(thread_flags(&store, not).unwrap(), ThreadFlags::default(), "{not}");
        }
    }

    /// Hive cache churn (wave A): a worker may read its project's
    /// check-in state for a read-only diagnosis, found with `tool_find`
    /// (deferred, in no core list, so no prompt grows), while the ledger
    /// and policy writers stay the Hive's alone, and never a reader's.
    #[test]
    fn a_worker_reads_the_check_in_state_but_never_writes_its_ledger_or_policy() {
        let writer = AssistantCaller::Worker { drafts_outward: true };
        for caller in [&WORKER, &writer] {
            assert!(allowed("project_check_in_state", caller), "{caller:?}");
            assert!(!listed("project_check_in_state", caller), "deferred for {caller:?}");
            for write in ["project_set_check_in_ledger", "project_set_check_in_policy"] {
                assert!(!allowed(write, caller) && !WORKER_TOOLS.contains(&write), "{write} for {caller:?}");
            }
        }
        for write in ["project_set_check_in_ledger", "project_set_check_in_policy"] {
            assert!(HIVE_ONLY_TOOLS.contains(&write) && allowed(write, &AssistantCaller::Hive));
            assert!(!allowed(write, &AssistantCaller::Work) && !allowed(write, &AssistantCaller::Owner), "{write}");
        }
        let held = held_to(every(), &WORKER);
        assert!(held.iter().any(|tool| tool.name == "project_check_in_state"), "held, so found");
        assert!(!held.iter().any(|tool| tool.name.starts_with("project_set_check_in")));
        // A worker's check-in-free list is unchanged by it: never promoted.
        let tiered = crate::config::ToolSurface::Tiered;
        let list = listed_for_with(held, &WORKER, tiered, &[]);
        assert!(!list.iter().any(|tool| tool.name == "project_check_in_state"), "never listed to a worker");
    }

    /// CB-4: a project's Hive check-in is listed its compact management
    /// tools beyond the Hive's core under the tiered surface, so it finds
    /// none of them first; any other Hive thread is listed as before, each
    /// is a real tool the Hive is held, and every tool a check-in's lines
    /// name is the Hive's: listed to it, or found in `tool_find`'s pool.
    #[test]
    fn a_check_in_is_listed_its_management_tools_and_any_other_hive_thread_as_before() {
        let hive = AssistantCaller::Hive;
        let registered: HashSet<String> = all_registered().into_iter().map(|tool| tool.name).collect();
        assert_eq!(CHECK_IN_LISTED.len(), 7);
        for name in CHECK_IN_LISTED {
            assert!(registered.contains(*name), "{name} is a tool the hub serves");
            assert!(allowed(name, &hive), "{name} is the Hive's");
            assert!(!listed(name, &hive) && !flat_only(name), "{name}: a check-in is listed only what its core leaves to tool_find");
        }
        let mut sorted = CHECK_IN_LISTED.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, CHECK_IN_LISTED, "named once each, by name");
        // Every tool a check-in's lines name is the Hive's, and reachable:
        // listed on a check-in (core, promoted or flat), else in the pool
        // `tool_find` finds from; never missing nor disallowed.
        let (listed_now, unlisted) = split_with(held_to(every(), &hive), &hive, CHECK_IN_LISTED);
        let lines = [
            pill_record::CHECK_IN_LINE,
            pill_record::MICRO_CHECK_IN_LINE,
            pill_record::REACT_LINE,
            pill_record::ROUTINE_REACT_LINE,
            pill_record::DISPATCH_LINE,
            pill_record::OVER_LIMIT_NOTE,
        ];
        let mut seen = 0;
        for line in lines {
            for name in crate::runner::prompt::tools_named(line) {
                seen += 1;
                assert!(allowed(name, &hive), "a check-in's line names {name}, which the Hive is not allowed: {line}");
                let reachable = listed(name, &hive) || flat_only(name) || listed_now.iter().any(|tool| tool.name == name) || unlisted.iter().any(|tool| tool.name == name);
                assert!(reachable, "a check-in's line names {name}, neither listed nor found: {line}");
            }
        }
        assert!(seen >= 6, "the lines name tools: {seen}");
        let named: Vec<&str> = crate::runner::prompt::tools_named(pill_record::CHECK_IN_LINE).collect();
        for name in ["ask_withdraw", "ask_update", "thread_member_messages", "outcome_hand_over", "rule_add"] {
            assert!(named.contains(&name), "{named:?}");
        }
        assert!(crate::runner::prompt::tools_named(pill_record::REACT_LINE).any(|name| name == "ask_answer"));
        assert!(crate::runner::prompt::tools_named(pill_record::OVER_LIMIT_NOTE).any(|name| name == "item_batch"));
        // Named but not promoted: found with tool_find on a check-in.
        for name in ["rule_add", "ask_answer", "wait_add"] {
            assert!(!CHECK_IN_LISTED.contains(&name) && unlisted.iter().any(|tool| tool.name == name), "{name} is found on a check-in");
        }
        let names = |list: &[ToolSpec]| -> Vec<String> { list.iter().map(|tool| tool.name.clone()).collect() };
        let tiered = crate::config::ToolSurface::Tiered;
        let check_in = names(&listed_for_with(held_to(every(), &hive), &hive, tiered, CHECK_IN_LISTED));
        for name in CHECK_IN_LISTED {
            assert!(check_in.iter().any(|got| got.as_str() == *name), "{name} is listed to a check-in");
        }
        assert!(check_in.iter().any(|name| name == TOOL_FIND), "a check-in still finds the rest");
        // Any other Hive thread: the same list as with nothing promoted, and
        // none of the check-in's tools listed.
        let plain = names(&listed_for_with(held_to(every(), &hive), &hive, tiered, &[]));
        assert_eq!(plain, names(&listed_for(held_to(every(), &hive), &hive, tiered)));
        for name in CHECK_IN_LISTED {
            assert!(!plain.iter().any(|got| got.as_str() == *name), "{name} is found, not listed, by any other Hive thread");
        }
        // A split with the promotion lists the promoted and leaves none of
        // them to tool_find's pool; without it, each is in the pool.
        let (listed_now, unlisted) = split_with(held_to(every(), &hive), &hive, CHECK_IN_LISTED);
        let (_, pool) = split_with(held_to(every(), &hive), &hive, &[]);
        for name in CHECK_IN_LISTED {
            assert!(listed_now.iter().any(|tool| tool.name == *name) && !unlisted.iter().any(|tool| tool.name == *name), "{name}");
            assert!(pool.iter().any(|tool| tool.name == *name), "{name} is found off a check-in");
        }
        // The core is unchanged: a check-in adds exactly its own tools.
        assert_eq!(check_in.len(), plain.len() + CHECK_IN_LISTED.len(), "{check_in:?}");
    }

    /// CB-4: the check-in's promotion only lists what a thread is held: a
    /// worker, Home, the owner or a contact never gains a tool it is not
    /// allowed, and a held list without the check-in's writes (a thread
    /// that only reads) gains none of them, neither listed nor found.
    #[test]
    fn a_check_ins_promotion_never_grants_a_tool_its_caller_is_not_held() {
        let tiered = crate::config::ToolSurface::Tiered;
        for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner, AssistantCaller::Contact(ContactCaller::default())] {
            let held = held_to(every(), &caller);
            let list = listed_for_with(held.clone(), &caller, tiered, CHECK_IN_LISTED);
            for tool in &list {
                assert!(tool.name == TOOL_FIND || tool.name == TOOL_RUN || held.iter().any(|h| h.name == tool.name), "{} is held: {caller:?}", tool.name);
            }
            for name in CHECK_IN_LISTED {
                let is_listed = list.iter().any(|tool| tool.name == *name);
                assert_eq!(is_listed, allowed(name, &caller), "{name} is listed only where it is allowed: {caller:?}");
            }
        }
        let worker_list = listed_for_with(held_to(every(), &WORKER), &WORKER, tiered, CHECK_IN_LISTED);
        for name in CHECK_IN_LISTED.iter().copied().filter(|name| !allowed(name, &WORKER)) {
            assert!(!worker_list.iter().any(|tool| tool.name == name), "a worker never gains {name}");
        }
        let reads = ["project_check_in_state", "thread_member_messages"];
        let writes: Vec<&str> = CHECK_IN_LISTED.iter().copied().filter(|name| !reads.contains(name)).collect();
        let hive = AssistantCaller::Hive;
        let mut reads_only = held_to(every(), &hive);
        reads_only.retain(|tool| !writes.contains(&tool.name.as_str()));
        let (listed_now, unlisted) = split_with(reads_only.clone(), &hive, CHECK_IN_LISTED);
        for name in &writes {
            assert!(!listed_now.iter().any(|tool| tool.name == *name) && !unlisted.iter().any(|tool| tool.name == *name), "{name} is not held, so never listed nor found");
        }
        let list = listed_for_with(reads_only, &hive, tiered, CHECK_IN_LISTED);
        for name in &writes {
            assert!(!list.iter().any(|tool| tool.name == *name), "{name}");
        }
        for name in reads {
            assert!(list.iter().any(|tool| tool.name == name), "{name} is still listed");
        }
    }

    /// itm_01MAMQFMDJY948J62QY3A9T4BR: the two tools a thread that may run
    /// a command-line integration is listed are the hub's own, named once
    /// each by name, every caller's but a contact's, in no core list; found
    /// by a thread that may run none, and never both listed and found.
    #[test]
    fn the_cli_integration_tools_are_listed_where_held_and_found_otherwise() {
        assert_eq!(CLI_INTEGRATIONS_LISTED, ["integration_catalog", "integration_exec"]);
        let tiered = crate::config::ToolSurface::Tiered;
        for caller in callers() {
            let contact = matches!(caller, AssistantCaller::Contact(_));
            let held = held_to(all_registered(), &caller);
            let (listed_now, found) = split_with(held.clone(), &caller, CLI_INTEGRATIONS_LISTED);
            let (_, pool) = split(held.clone(), &caller);
            let list = listed_for_as(held.clone(), &caller, tiered, &Listing { promoted: CLI_INTEGRATIONS_LISTED.to_vec(), ..Listing::default() });
            for name in CLI_INTEGRATIONS_LISTED {
                let has = |list: &[ToolSpec]| list.iter().any(|tool| tool.name == *name);
                assert_eq!(allowed(name, &caller), !contact, "{name}: {caller:?}");
                assert!(!flat_only(name) && !META_TOOLS.contains(name), "{name}");
                assert_eq!((has(&listed_now), has(&found), has(&pool), has(&list)), (!contact, false, !contact, !contact), "{name}: {caller:?}");
            }
        }
        // What a check-in and a worker are not shown of them is optional, and
        // theirs; a worker is still shown how to keep a call's output.
        assert_eq!(cli_omitted(&AssistantCaller::Hive, true), CHECK_IN_CLI_OMITTED);
        assert_eq!([false, true].map(|drafts_outward| cli_omitted(&AssistantCaller::Worker { drafts_outward }, false)), [WORKER_CLI_OMITTED; 2]);
        assert!([AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner].iter().all(|caller| cli_omitted(caller, false).is_empty()));
        assert!(!WORKER_CLI_OMITTED.iter().any(|(_, fields)| fields.contains(&"output_file")));
        for (name, fields) in CHECK_IN_CLI_OMITTED.iter().chain(WORKER_CLI_OMITTED) {
            assert!(CLI_INTEGRATIONS_LISTED.contains(name));
            let whole = all_registered().into_iter().find(|tool| tool.name == *name).unwrap();
            for field in *fields {
                assert!(whole.input["properties"].get(field).is_some(), "{name} takes no `{field}`");
                assert!(!whole.input["required"].as_array().is_some_and(|required| required.contains(&json!(field))), "{name} needs `{field}`");
            }
        }
        // Held from one that is not given them, whatever it may run.
        let mut without = held_to(all_registered(), &WORKER);
        without.retain(|tool| tool.name != crate::integrations::EXEC_TOOL);
        let list = listed_for_with(without, &WORKER, tiered, CLI_INTEGRATIONS_LISTED);
        assert!(!list.iter().any(|tool| tool.name == crate::integrations::EXEC_TOOL), "never granted by being promoted");
    }

    /// Whether a thread is listed them, from its facts: with a first
    /// command-line integration it may run where its next turn runs (here
    /// the machine its project's target names, before any turn is placed);
    /// never a Hive Review of the wiki, a contact's caller, a thread of a
    /// place given none, or one the record does not have.
    #[test]
    fn only_a_thread_that_may_run_a_cli_integration_is_said_to() {
        use pill_proto::{Envelope, Output};
        use pill_record::{RecordStore, SqliteStore};
        let mut store = SqliteStore::in_memory().unwrap();
        let now: pill_proto::Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, actor: &Actor, name: &str, args: Value| -> String {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: {why}"));
            match store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        };
        let project = send(&mut store, &me, "project.create", json!({ "name": "Shop" }));
        let studio = send(&mut store, &me, "node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "1a".repeat(32)) }));
        send(&mut store, &me, "workspace.set_target", json!({ "target": format!("node:{studio}") }));
        let id = |id: String| -> ThreadId { id.parse().unwrap() };
        let worker = id(send(&mut store, &me, "thread.create", json!({ "title": "Worker", "project": project })));
        let home = id(send(&mut store, &me, "thread.create", json!({ "title": "Home" })));
        let origin = serde_json::to_value(pill_proto::ThreadOrigin::Hub { why: pill_proto::WIKI_REVIEW_WHY.into(), hidden: false, scope: None }).unwrap();
        let review = id(send(&mut store, &Actor::Hub, "thread.create", json!({ "title": "Review", "project": project, "origin": origin })));
        let missing: ThreadId = "thr_01M97EWDP5QCEZDEZM20FGYDE9".parse().unwrap();
        let catalog = crate::integrations::catalog();
        let runs = |store: &SqliteStore| [&worker, &home, &review, &missing].map(|thread| list_facts(store, thread, catalog, now).has_usable_cli);

        assert_eq!(runs(&store), [false; 4], "none connected");
        send(&mut store, &me, "integration.connect", json!({ "integration_id": "docker", "default_node": studio }));
        assert_eq!(runs(&store), [false; 4], "connected, given to nobody");
        send(&mut store, &me, "integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": "docker", "all_profiles": true, "max_capability_tier": "read_only" }));
        assert_eq!(runs(&store), [true, false, false, false], "its project's threads, but for the review");
        // The premise: the review's work may run it; it is its flag that
        // keeps it from being listed.
        let row = |thread: &ThreadId| store.find::<pill_proto::Thread>(thread.as_str()).unwrap().unwrap();
        assert!(crate::integrations::has_usable_cli(&store, &row(&review), catalog, now).unwrap());
        assert!(!has_usable_cli(&store, Some(&row(&worker)), &AssistantCaller::Contact(ContactCaller::default()), ThreadFlags::default(), catalog, now), "a contact's caller");
        assert!(!has_usable_cli(&store, None, &WORKER, ThreadFlags::default(), catalog, now));
        // A hub whose catalog no longer has it runs none of it.
        assert!(!list_facts(&store, &worker, &crate::integrations::Catalog::default(), now).has_usable_cli);
        // What a call reads with its list says the same (`tool_find`).
        let called = caller_if_it_may_call(&store, &worker, Some((catalog, now))).unwrap().unwrap().1.expect("read with its list");
        assert!(called.1);
        assert!(caller_if_it_may_call(&store, &worker, None).unwrap().unwrap().1.is_none(), "a direct call reads neither");
    }

    /// CB-4: a thread is a check-in only when the hub opened it for a Hive
    /// check-in: never a wiki review, another hub discussion, a project's
    /// own thread, or a thread the record does not have.
    #[test]
    fn a_check_in_is_the_hubs_check_in_thread_alone() {
        use pill_proto::{Envelope, Output};
        use pill_record::{RecordStore, SqliteStore};
        let mut store = SqliteStore::in_memory().unwrap();
        let now: pill_proto::Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let command = |name: &str, args: &Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: {why}: {args}")) };
        let made = |store: &mut SqliteStore, n: &str, actor: &Actor, command: Command| match store.apply(&Envelope::new(n.to_owned(), actor.clone(), command), now).unwrap().output {
            Output::Created { row } => row.id.parse::<ThreadId>().unwrap_or_else(|_| panic!("{}", row.id)),
            other => panic!("{other:?}"),
        };
        let project = match store.apply(&Envelope::new("m1".to_owned(), me.clone(), command("project.create", &json!({ "name": "Shop" }))), now).unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let hub_thread = |store: &mut SqliteStore, n: &str, why: &str| {
            let origin = serde_json::to_value(pill_proto::ThreadOrigin::Hub { why: why.into(), hidden: false, scope: None }).unwrap();
            made(store, n, &Actor::Hub, command("thread.create", &json!({ "title": why, "project": project, "origin": origin })))
        };
        let check_in = hub_thread(&mut store, "h1", pill_record::CHECK_IN);
        let review = hub_thread(&mut store, "h2", pill_proto::WIKI_REVIEW_WHY);
        let other = hub_thread(&mut store, "h3", "A discussion");
        let plain = made(&mut store, "m2", &me, command("thread.create", &json!({ "title": "Worker", "project": project })));
        let missing: ThreadId = "thr_01M97EWDP5QCEZDEZM20FGYDE9".parse().unwrap();
        assert_eq!(thread_flags(&store, &check_in).unwrap(), ThreadFlags { routine: false, wiki_review: false, check_in: true });
        assert_eq!(thread_flags(&store, &review).unwrap(), ThreadFlags { routine: false, wiki_review: true, check_in: false });
        for not in [&other, &plain, &missing] {
            assert_eq!(thread_flags(&store, not).unwrap(), ThreadFlags::default(), "{not}");
        }
    }

    #[test]
    fn the_boards_reads_are_tools_that_change_nothing_beside_its_commands() {
        let reads = read_tools(None);
        let names: Vec<&str> = reads.iter().map(|(tool, _)| tool.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "board_list_channels",
                "board_read",
                "board_search",
                "board_tasks",
                "board_leases",
                "board_schedules",
                "board_watches",
                "board_stats",
                "board_grants_explain",
                "files_list_on_node",
                "files_read_from_node",
                "files_grep",
                "files_volumes",
                "files_find",
                "files_recent",
                "files_reveal",
                "render_image",
                "attachment_picture",
                "attachment_file",
                "git_detect",
                "git_verify",
                "memory_detect",
                "memory_import_sessions",
                "wiki_index",
                "wiki_read",
                "wiki_search",
                "wiki_history",
                "outward_list",
                "sidebar_page_guide",
                "sidebar_page_list",
                "sidebar_page_read",
                "sidebar_page_diagnostics",
                "sidebar_page_store_get",
                "sidebar_page_dataset_get",
                "sidebar_page_call",
                "sidebar_page_action_preflight",
                "sidebar_page_action_run",
                "sidebar_page_contract_store_list",
                "sidebar_page_contract_store_upsert",
                "deliverables_list",
                "deliverables_get",
                "deliverables_revisions",
                "deliverables_notes",
                "deliverables_pins",
                "wiki_asset_list",
                "wiki_asset_read",
                "skill_get_file",
                "node_detect_local_skills",
                "accounts_list",
                "hub_reset_plan",
                "places_list",
                "places_targets",
                "agent_node_list",
                "sandboxes_list",
                "files_download_link",
                "hub_move_preflight",
                "fleet_status",
                "fleet_check",
                "threads_index",
                "threads_search",
                "recall_search",
                "recall_read",
                "assistant_lines_list",
                "assistant_policy_get",
                "assistant_contacts_list",
                "assistant_contact_get",
                "assistant_contact_thread",
                "assistant_requests_list",
                "assistant_request_attachment",
                "assistant_routines_list",
                "assistant_a2a_capabilities",
                "assistant_a2a_list",
                "assistant_subscriptions_list",
                "assistant_audit_list",
                "assistant_note_list",
                "recall_ask",
                "providers_list",
                "dictation_status",
                "dictation_vocab",
                "project_check_in_state",
                "channel_location",
                "integration_profile_secrets_status",
                "release_whats_new",
                "pill_router_probe",
                "thread_member_messages",
                "usage_dashboard",
                "usage_thread",
                "usage_settings",
                "record_rows",
                "settings_list",
                "secrets_list",
                "hub_status",
                "device_pairing_requests",
                "thread_changes",
                "items_closed",
                "page_read",
                "channel_sent",
                "project_since_seen",
                "job_output",
                "reply_formats",
                "lifecycle_preflight",
                "plugin_validate",
                "channels_catalog",
                "harness_versions",
                "node_capacity",
                "settings_defaults",
                "plugins_available",
                "entities_resolve",
                "thread_find",
                "job_find_verified",
                "channel_in_app_feed",
                "inbox_history",
                "thread_rewind_preview"
            ]
        );
        for (tool, read) in &reads {
            // Every read changes nothing but `render.image`, which keeps
            // the picture it draws in the hub's uploads, `fleet.check`,
            // which keeps the release it finds, `memory.import_sessions`
            // (TP-2), which takes past sessions into Memory, and a View's
            // call and action run, which send and run, and a project's
            // Kept-in-Pill row written (F2): none is read-only.
            assert_eq!(tool.reads, !matches!(*read, "render.image" | "fleet.check" | "files.download_link" | "memory.import_sessions" | "sidebar_page.call" | "sidebar_page.action_run" | "sidebar_page.contract_store_upsert"), "{read}");
            assert_eq!(tool.input["type"], "object", "{read}");
            assert!(tool.input.get("$schema").is_none() && tool.input.get("title").is_none(), "{read}");
            assert!(tool.label.as_deref().is_some_and(|label| !label.is_empty() && label.chars().count() <= LABEL_CHARS), "{read}: {:?}", tool.label);
        }
        let commands: Vec<String> = offered(None).into_iter().map(|(tool, _)| tool.name).collect();
        for wanted in ["board_create_channel", "board_post", "board_reply", "board_task_claim", "board_task_complete", "board_watch", "board_schedule"] {
            assert!(commands.iter().any(|name| name == wanted), "{wanted} is not offered");
        }
        assert!(names.iter().all(|name| !commands.iter().any(|command| command == name)), "a read has a command's name");
        // Held to the board's tools, every one of them; held elsewhere, none.
        let only = ["board.*".to_owned()];
        assert_eq!(read_tools(Some(&only)).len(), 9);
        // Every board command, `board.grant_set` too: a member's setting,
        // which the record always asks him about; and `board.task_move`
        // (MCP Surface Phase 3).
        assert_eq!(offered(Some(&only)).len(), 30);
        assert!(commands.iter().any(|name| name == "board_grant_set"));
        assert!(read_tools(Some(&["item.*".to_owned()])).is_empty());
    }

    /// Every thread of work may record outward actions and list those it
    /// sees; a contact's conversation never may, whatever its access. Both
    /// are found with `tool_find` and run with `tool_run`, never core, so
    /// no tier's core list grows.
    #[test]
    fn outward_actions_are_every_thread_of_works_and_never_a_contacts() {
        let commands: Vec<String> = offered(None).into_iter().map(|(tool, _)| tool.name).collect();
        assert!(commands.iter().any(|name| name == "outward_record"));
        assert!(read_tools(None).iter().any(|(tool, _)| tool.name == "outward_list" && tool.reads));
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
            for tool in ["outward_record", "outward_list"] {
                assert!(allowed(tool, &caller), "{tool} {caller:?}");
            }
        }
        let mut every = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
        every.run_tools = true;
        every.auto_reply = true;
        every.a2a_enabled = true;
        for caps in [every, pill_proto::Capabilities::preset(pill_proto::Tier::ReadOnly).unwrap()] {
            for tool in ["outward_record", "outward_list"] {
                assert!(!allowed(tool, &AssistantCaller::Contact((caps).into())), "{tool}");
            }
        }
        assert!(!MEMORY_TOOLS.contains(&"outward_list") && !CONTACT_RUN_TOOLS.contains(&"outward_record"));
        assert_eq!(pill_proto::command::command_core("outward.record"), None);
        assert_eq!(pill_proto::reads::read_core("outward.list"), None);
    }

    /// Sidebar Pages are every thread of work's to build, never a
    /// contact's; none is core, so no tier's Turn-1 list grows; and the
    /// app's own (its bridge, a dataset's bytes, a page's ready and its
    /// errors, deleting one) are no thread's tool.
    #[test]
    fn sidebar_pages_are_tiered_tools_of_every_thread_of_work_and_never_a_contacts() {
        const TOOLS: &[&str] = &[
            "sidebar_page_guide",
            "sidebar_page_list",
            "sidebar_page_read",
            "sidebar_page_upsert",
            "sidebar_page_update_meta",
            "sidebar_page_archive",
            "sidebar_page_unarchive",
            "sidebar_page_revert",
            "sidebar_page_diagnostics",
            "sidebar_page_store_get",
            "sidebar_page_store_set",
            "sidebar_page_dataset_put",
            "sidebar_page_action_preflight",
            "sidebar_page_contract_store_list",
            "sidebar_page_contract_store_upsert",
        ];
        let commands: Vec<String> = offered(None).into_iter().map(|(tool, _)| tool.name).collect();
        let reads: Vec<String> = read_tools(None).into_iter().map(|(tool, _)| tool.name).collect();
        for tool in TOOLS {
            assert!(commands.contains(&tool.to_string()) || reads.contains(&tool.to_string()), "{tool} is no tool");
            for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
                assert!(allowed(tool, &caller), "{tool} {caller:?}");
            }
            let mut every = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
            every.run_tools = true;
            every.auto_reply = true;
            every.a2a_enabled = true;
            assert!(!allowed(tool, &AssistantCaller::Contact((every).into())), "{tool}");
            let name = tool.replacen("sidebar_page_", "sidebar_page.", 1);
            assert_eq!(pill_proto::command::command_core(&name), None, "{name} is core");
            assert_eq!(pill_proto::reads::read_core(&name), None, "{name} is core");
        }
        // A View's bridge call, dataset and action run are lazy reads since
        // TP-2, each held to the Views the thread sees.
        for lazy in ["sidebar_page_call", "sidebar_page_dataset_get", "sidebar_page_action_run"] {
            assert!(reads.contains(&lazy.to_string()), "{lazy} is no read tool");
            assert_eq!(pill_proto::reads::read_core(&lazy.replacen("sidebar_page_", "sidebar_page.", 1)), None, "{lazy} is core");
        }
        // Deleting a View for good is a tool now, always asked of the
        // member and his alone to answer (TP-3).
        assert!(commands.contains(&"sidebar_page_delete".to_string()));
        for app_only in ["sidebar_page_ready_ack", "sidebar_page_report_error", "hub_sidebar_page_called", "sidebar_page_action_approve", "hub_sidebar_page_refresh"] {
            assert!(!commands.contains(&app_only.to_string()) && !reads.contains(&app_only.to_string()), "{app_only} is a thread's tool");
        }
    }

    #[test]
    fn every_wiki_command_and_read_is_a_tool_of_every_thread() {
        let commands: Vec<String> = offered(None).into_iter().map(|(tool, _)| tool.name).collect();
        for wanted in ["wiki_write", "wiki_flag_stale", "wiki_verify", "wiki_pin", "wiki_archive", "wiki_unarchive", "wiki_review_start", "wiki_review_schedule_set", "wiki_check_watch_paths", "wiki_move", "wiki_asset_upload", "wiki_split"] {
            assert!(commands.iter().any(|name| name == wanted), "{wanted} is not offered");
        }
        let reads: Vec<(ToolSpec, &str)> = read_tools(None);
        for wanted in ["wiki_index", "wiki_read", "wiki_search", "wiki_history", "wiki_asset_list"] {
            assert!(reads.iter().any(|(tool, _)| tool.name == wanted && tool.reads), "{wanted} is not a read");
        }
        // A kept picture's bytes: a lazy read since TP-2, held to the wikis
        // the thread may read.
        assert!(reads.iter().any(|(tool, _)| tool.name == "wiki_asset_read" && tool.reads));
        // Held to the wiki: its twelve commands and six reads, none taking a secret.
        let only = ["wiki.*".to_owned()];
        assert_eq!(offered(Some(&only)).len(), 12);
        assert_eq!(read_tools(Some(&only)).len(), 6);
        // A worker uploads, lists and sees its project's pictures, as its
        // Hive does.
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive] {
            for tool in ["wiki_asset_upload", "wiki_asset_list", "wiki_asset_read"] {
                assert!(allowed(tool, &caller), "{tool} {caller:?}");
            }
        }
        for (tool, _) in offered(Some(&only)).into_iter().chain(read_tools(Some(&only))) {
            let text = tool.input.to_string();
            for secret in pill_proto::SECRET_FIELDS {
                assert!(!text.contains(&format!("\"{secret}\"")), "{} takes {secret}", tool.name);
            }
        }
    }

    #[test]
    fn a_star_names_every_command_under_its_prefix_however_deep() {
        let only = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert!(named(&only(&["item.*"]), "item.file"));
        assert!(!named(&only(&["item.*"]), "items.closed"));
        assert!(named(&only(&["assistant.contact.*"]), "assistant.contact.add"));
        assert!(named(&only(&["assistant.contact.*"]), "assistant.contact.add.more"));
        assert!(!named(&only(&["assistant.contact.*"]), "assistant.contacts"));
        assert!(!named(&only(&["assistant.contact.*"]), "assistant.channel.add"));
        assert!(!named(&only(&[".*"]), "item.file"));
        assert!(named(&only(&["*"]), "anything.at_all"));
        assert!(named(&only(&[" usage.set_settings "]), "usage.set_settings"));
    }

    /// Every read this sweep added is a tool, answered by the hub's read
    /// dispatcher (never `is not one of the reads`), and takes no secret.
    #[test]
    fn every_new_read_is_wired_and_respects_compartments() {
        let tools = read_tools(None);
        for read in pill_proto::reads::PARITY_READS {
            let (tool, name) = tools.iter().find(|(_, name)| name == read).unwrap_or_else(|| panic!("{read} is not a tool"));
            assert_eq!(*name, *read);
            assert_eq!(tool.name, tool_name(read));
            assert!(tool.reads);
            let mut fields = Vec::new();
            secret_fields(&tool.input, &mut fields);
            assert!(fields.is_empty(), "{read} takes {fields:?}");
        }
        // Held to one group, the reads of that group.
        assert_eq!(read_tools(Some(&["usage.*".to_owned()])).len(), 3);
        // Ids named in a message are read by a project's threads too: a
        // worker and its Hive, as `record_rows` is (each still sees only
        // what its compartment lets it, `tests/inline_chips.rs`).
        for caller in [AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Hive, AssistantCaller::Work] {
            assert!(allowed("entities_resolve", &caller), "{caller:?}");
        }
    }

    fn secret_fields(schema: &Value, out: &mut Vec<String>) {
        match schema {
            Value::Object(map) => {
                if let Some(Value::Object(properties)) = map.get("properties") {
                    out.extend(properties.keys().filter(|k| pill_proto::SECRET_FIELDS.contains(&k.as_str())).cloned());
                }
                map.values().for_each(|v| secret_fields(v, out));
            }
            Value::Array(list) => list.iter().for_each(|v| secret_fields(v, out)),
            _ => {}
        }
    }

    /// Slice 4: the skills the hub keeps are tools, each within the 2 KB
    /// budget, offered to the owner's assistant and Home's threads alone
    /// (never a project's Hive or worker, never a contact's conversation);
    /// none takes a secret's value. Its MCP servers are no thread's tools
    /// (`unify_clean`): Integrations manages them.
    #[test]
    fn the_skills_tools_are_the_owners_and_homes_alone_and_no_mcp_server_is_a_tool() {
        let offered = offered(None);
        for name in SKILLS_TOOLS {
            let (tool, _) = offered.iter().find(|(tool, _)| tool.name == *name).unwrap_or_else(|| panic!("{name} is not offered"));
            let mut fields = Vec::new();
            secret_fields(&tool.input, &mut fields);
            assert!(fields.is_empty() && !tool.input.to_string().contains("\"value\""), "{name} takes a secret's value: {}", tool.input);
            assert!(allowed(name, &AssistantCaller::Owner) && allowed(name, &AssistantCaller::Work), "{name}");
            for caller in [AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Contact(ContactCaller::default())] {
                assert!(!allowed(name, &caller), "{name} is offered to {caller:?}");
            }
        }
        assert_eq!(SKILLS_TOOLS.len(), 5);
        assert!(SKILLS_TOOLS.iter().all(|name| name.starts_with("skill_")));
        for (tool, command) in &offered {
            assert!(!tool.name.starts_with("mcp_server_") && !command.starts_with("mcp_server."), "{} is offered: MCP servers are Integrations'", tool.name);
        }
        for name in ["mcp_server_add", "mcp_server_update", "mcp_server_set_access", "mcp_server_remove", "mcp_server_test"] {
            assert!(!SKILLS_TOOLS.contains(&name) && curated_label(name).is_none(), "{name}");
        }
    }

    /// Every tool a thread is offered, commands and reads, takes no field
    /// that would carry a secret's value.
    #[test]
    fn every_offered_tool_has_zero_secret_fields() {
        for (tool, name) in offered(None).into_iter().chain(read_tools(None)) {
            let mut fields = Vec::new();
            secret_fields(&tool.input, &mut fields);
            assert!(fields.is_empty(), "{name} takes {fields:?}");
        }
        for (name, _) in pill_proto::HUMAN_ONLY_COMMANDS {
            assert!(!offered(None).iter().any(|(_, command)| command == name), "{name} is offered");
        }
    }

    /// What only the hub fills in is no field of a thread's tool.
    #[test]
    fn a_threads_tool_shows_no_field_the_hub_fills() {
        let offered = offered(None);
        let mut checked = 0;
        for (tool, name) in &offered {
            for field in pill_proto::hub_filled(name) {
                assert!(tool.input["properties"].get(*field).is_none(), "{name} shows `{field}`");
                assert!(!tool.input["required"].as_array().is_some_and(|r| r.iter().any(|f| f == field)), "{name} requires `{field}`");
                checked += 1;
            }
        }
        assert!(checked >= 6, "{checked}");
        let (upload, _) = offered.iter().find(|(_, name)| *name == "picture.upload").expect("picture.upload is a tool");
        assert!(upload.input["properties"].get("data").is_some(), "{}", upload.input);
    }

    #[test]
    fn a_member_is_offered_no_board_tool_that_posts_or_claims() {
        let tools = member_board_tools();
        let names: Vec<&str> = tools.iter().map(|(tool, _)| tool.name.as_str()).collect();
        for never in ["board_post", "board_reply", "board_post_many", "board_react", "board_edit", "board_schedule", "board_task_claim", "board_task_renew", "board_task_complete", "board_task_move"] {
            assert!(!names.contains(&never), "{never} is offered to a member");
        }
        for wanted in ["board_create_channel", "board_task_create", "board_task_plan", "board_task_unblock", "board_task_cancel", "board_grant_set", "board_mark_read", "board_channel_pref", "board_read", "board_tasks"] {
            assert!(names.contains(&wanted), "{wanted} is not offered to a member");
        }
    }

    /// Compaction: trivial and once-used definitions go in their place,
    /// unused ones and an empty `$defs` go, boilerplate goes, and nothing a
    /// model or a validator reads is lost; a definition that refers to
    /// itself is kept, never put inside itself.
    #[test]
    fn a_schema_is_compacted_with_nothing_it_says_lost() {
        let schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "Args",
            "type": "object",
            "description": "The arguments.",
            "required": ["thread", "kind"],
            "properties": {
                "thread": { "$ref": "#/$defs/ThreadId" },
                "other": { "anyOf": [{ "$ref": "#/$defs/ThreadId" }, { "type": "null" }], "default": null, "description": "Another." },
                "title": { "type": "string", "description": "" },
                "lease": { "type": "integer", "format": "int64", "minimum": 0 },
                "at": { "type": "string", "format": "date-time" },
                "kind": { "oneOf": [{ "type": "string", "const": "a", "description": "A." }, { "type": "string", "const": "b" }] },
                "tree": { "$ref": "#/$defs/Tree" },
                "once": { "$ref": "#/$defs/Big", "description": "Said here." },
                "mode": { "$ref": "#/$defs/Mode" },
                "maybe": { "anyOf": [{ "$ref": "#/$defs/Mode" }, { "type": "null" }] }
            },
            "$defs": {
                "ThreadId": { "type": "string", "pattern": "^thr_[0-9A-HJKMNP-TV-Z]{26}$" },
                "Tree": { "type": "object", "properties": { "children": { "type": "array", "items": { "$ref": "#/$defs/Tree" } } } },
                "Big": { "type": "object", "description": "Its own words.", "title": "Big", "properties": { "a": { "type": "string" } }, "required": ["a"] },
                "Mode": { "type": "string", "enum": ["on", "off"] },
                "Unused": { "type": "string" }
            }
        });
        let out = compact_schema(schema);
        assert!(out.get("$schema").is_none() && out.get("title").is_none(), "{out}");
        assert_eq!(out["description"], "The arguments.");
        assert_eq!(out["required"], json!(["thread", "kind"]));
        let p = &out["properties"];
        assert_eq!(p["thread"], json!({ "type": "string", "pattern": "^thr_[0-9A-HJKMNP-TV-Z]{26}$" }));
        // An optional id: its type or null, its pattern kept.
        assert_eq!(p["other"], json!({ "type": ["string", "null"], "pattern": "^thr_[0-9A-HJKMNP-TV-Z]{26}$", "description": "Another." }));
        // A property called `title` is a property, not a keyword.
        assert_eq!(p["title"], json!({ "type": "string" }));
        assert_eq!(p["lease"], json!({ "type": "integer", "minimum": 0 }));
        assert_eq!(p["at"]["format"], "date-time", "a format that says something stays");
        // A choice of words: an enum, what an option says glossed after.
        assert_eq!(p["kind"], json!({ "type": "string", "enum": ["a", "b"], "description": "`a`: A." }));
        // Recursive: kept, and never put inside itself.
        assert_eq!(p["tree"], json!({ "$ref": "#/$defs/Tree" }));
        let defs = out["$defs"].as_object().unwrap();
        assert_eq!(defs.keys().collect::<Vec<_>>(), ["Tree"], "{out}");
        assert_eq!(defs["Tree"]["properties"]["children"]["items"], json!({ "$ref": "#/$defs/Tree" }));
        // Used once: put in its place, whatever its size. A short enum used
        // twice: put in both. An enum that null falls outside of stays an `anyOf`.
        assert_eq!(p["mode"], json!({ "type": "string", "enum": ["on", "off"] }));
        assert_eq!(p["maybe"]["anyOf"], json!([{ "type": "string", "enum": ["on", "off"] }, { "type": "null" }]));
        // The place's own description first, its type's after: both kept.
        assert_eq!(p["once"], json!({ "type": "object", "description": "Said here. Its own words.", "properties": { "a": { "type": "string" } }, "required": ["a"] }));
        assert!(!out.to_string().contains("Unused"));
        // Nothing left to define: no `$defs`.
        let flat = compact_schema(json!({ "type": "object", "properties": { "t": { "$ref": "#/$defs/T" } }, "$defs": { "T": { "type": "string" } } }));
        assert_eq!(flat, json!({ "type": "object", "properties": { "t": { "type": "string" } } }));
        // Compacting twice changes nothing more.
        assert_eq!(compact_schema(out.clone()), out);
    }

    /// What a model reads of a schema: each description's first paragraph
    /// on one line, held to its cap at a sentence or a word; a choice of
    /// words as an enum; no empty default. Compacting again changes nothing.
    #[test]
    fn a_model_reads_first_paragraphs_held_to_their_caps() {
        assert_eq!(first_paragraph("  What it is,\n  on two lines.\n\n  For maintainers:\n  how it works.  "), "What it is, on two lines.");
        assert_eq!(first_paragraph("\n\nAfter blank lines.\n \nNot this."), "After blank lines.");
        assert_eq!(capped("Short.", 160), "Short.");
        let long = format!("{} Second sentence goes past the cap.", "a".repeat(100) + ".");
        assert_eq!(capped(&long, 120), format!("{}.", "a".repeat(100)), "cut after a whole sentence");
        let words = "one two three four five six seven eight nine ten eleven twelve";
        let cut = capped(words, 20);
        assert!(cut.chars().count() <= 20 && cut.ends_with('…') && words.starts_with(cut.trim_end_matches('…')), "{cut}");
        assert!(capped("See e.g. this one, which runs on and on past the cap", 30).contains("e.g."), "no cut at an abbreviation");
        let unicode = "Ünïcödé — ".repeat(40);
        assert!(capped(&unicode, 160).chars().count() <= 160);
        // A tool's description: its first paragraph, held to 400, a
        // member's case after it whole.
        let said = model_description(&format!("{}\n\nMaintainers only.", "Does a thing. ".repeat(60)), Some("For a member alone when it is big.".into()));
        assert!(said.chars().count() <= TOOL_DESCRIPTION_CHARS && said.ends_with(" For a member alone when it is big.") && !said.contains("Maintainers"), "{said}");

        let out = compact_schema(json!({
            "type": "object",
            "description": "The arguments.\n\nHow the hub reads them.",
            "properties": {
                "mode": { "$ref": "#/$defs/Mode", "description": "The mode.\n\nOld modes are read too." },
                "flag": { "type": "boolean", "default": false },
                "text": { "type": "string", "default": "" },
                "list": { "type": "array", "items": { "type": "string" }, "default": [] },
                "kept": { "type": "integer", "default": 5 },
                "on": { "type": "boolean", "default": true },
                "long": { "type": "string", "description": "word ".repeat(80) }
            },
            "$defs": { "Mode": { "oneOf": [{ "type": "string", "const": "fast", "description": "Fast.\n\nVery." }, { "type": "string", "const": "slow" }], "description": "How it runs." } }
        }));
        assert_eq!(out["description"], "The arguments.");
        let p = &out["properties"];
        assert_eq!(p["mode"], json!({ "type": "string", "enum": ["fast", "slow"], "description": "The mode. How it runs. `fast`: Fast." }));
        for empty in ["flag", "text", "list"] {
            assert!(p[empty].get("default").is_none(), "{empty}: {}", p[empty]);
        }
        assert_eq!((&p["kept"]["default"], &p["on"]["default"]), (&json!(5), &json!(true)), "a default that says something stays");
        assert!(p["long"]["description"].as_str().unwrap().chars().count() <= FIELD_DESCRIPTION_CHARS);
        assert_eq!(compact_schema(out.clone()), out);
        // Words some of which say something, as schemars writes them: one enum.
        let mixed = compact_schema(json!({ "oneOf": [{ "type": "string", "enum": ["a", "b"] }, { "type": "string", "const": "c", "description": "C." }] }));
        assert_eq!(mixed, json!({ "type": "string", "enum": ["a", "b", "c"], "description": "`c`: C." }));
        // Words whose options say more than fits beside the place's own stay
        // options, each with its words: nothing an option says is lost.
        let long = "Says a rule about this word that a caller must know before choosing it, and more besides";
        let kept = compact_schema(json!({ "description": "Which.", "oneOf": [{ "type": "string", "const": "x", "description": long }, { "type": "string", "const": "y", "description": long }] }));
        assert_eq!(kept, json!({ "description": "Which.", "oneOf": [{ "const": "x", "description": long }, { "const": "y", "description": long }] }));
        assert_eq!(compact_schema(kept.clone()), kept);
        // Options that are not all words stay options.
        let mixed = compact_schema(json!({ "oneOf": [{ "const": "a" }, { "type": "object", "properties": { "kind": { "const": "b" } } }] }));
        assert!(mixed.get("oneOf").is_some() && mixed.get("enum").is_none(), "{mixed}");
    }

    /// A call's label is what the command was always said to be for: short,
    /// from the original paragraph, never the model's longer summary.
    #[test]
    fn a_calls_label_is_short_and_from_the_original_words() {
        let all: Vec<ToolSpec> = offered(None).into_iter().map(|(t, _)| t).chain(read_tools(None).into_iter().map(|(t, _)| t)).collect();
        let label = |name: &str| all.iter().find(|tool| tool.name == name).and_then(|tool| tool.label.clone()).unwrap_or_else(|| panic!("{name}"));
        // Curated where the original words read as a manual or use a
        // retired term; else the original words.
        for (name, said) in [("board_read", "Read the agent board"), ("thread_send", "Send a message to a thread"), ("thread_create", "Create a thread, in a project or outside any"), ("item_file", "File a task"), ("thread_register", "Register what this thread is doing"), ("recall_ask", "Ask Memory a question"), ("sandbox_provider_update", "Change a sandbox provider in place")] {
            assert_eq!(label(name), said, "{name}");
        }
        let longest = all.iter().filter_map(|tool| tool.label.as_ref().map(|label| (label.chars().count(), tool.name.as_str()))).max().unwrap();
        assert!(longest.0 <= LABEL_CHARS, "{longest:?}");
        // Without a second paragraph, the first sentence, as always.
        assert_eq!(label_in("Rename a project."), Some("Rename a project".into()));
        assert_eq!(label_in("Short for the model.\n\nWhat it was always said to be. More."), Some("What it was always said to be".into()));
        let long = format!("Do a thing: {}", "with many words ".repeat(10));
        assert_eq!(label_in(&long), Some("Do a thing".into()));
        // A `:` or `;` inside a code span or parentheses is not a cut, nor
        // is a full stop; a label too long without one is cut at a word
        // outside them.
        let spans = format!("Do a (1:1) thing with `a:b; c. d` {}: how it is done in full", "and more words ".repeat(3));
        // The code span's words are kept, never its backticks.
        assert_eq!(label_in(&spans), Some(format!("Do a (1:1) thing with a:b; c. d {}", "and more words ".repeat(3).trim_end())));
        let open = format!("Do a thing ({}) after", "in many words ".repeat(8));
        assert_eq!(label_in(&open), Some("Do a thing…".into()));
        // A full stop inside parentheses ends no sentence.
        assert_eq!(label_in("Do a thing (see the doc. Or not) now. More."), Some("Do a thing (see the doc. Or not) now".into()));
        // With no word outside a span that fits, what comes before the
        // first span, held to the cap; nothing when a span opens it.
        let word = "x".repeat(100);
        assert_eq!(capped_outside_spans(&word, LABEL_CHARS), format!("{}…", "x".repeat(LABEL_CHARS - 1)));
        assert_eq!(capped_outside_spans(&format!("Do({}) more", "x y ".repeat(25)), LABEL_CHARS), "Do…");
        let after = capped_outside_spans(&format!("{word}(a b) more"), LABEL_CHARS);
        assert_eq!(after, format!("{}…", "x".repeat(LABEL_CHARS - 2)));
        assert!(after.chars().count() <= LABEL_CHARS);
        assert_eq!(capped_outside_spans(&format!("`{}` and more", "a b ".repeat(25)), LABEL_CHARS), "");
        assert_eq!(label_in(&format!("`{}` and more", "a b ".repeat(25))), None);
        // What the original words of a curated tool would be cut to.
        let original = |name: &str| {
            let commands = registry().into_iter().map(|spec| (spec.name, spec.description));
            let reads = pill_proto::reads().into_iter().map(|spec| (spec.name, spec.description));
            commands.chain(reads).find(|(command, _)| tool_name(command) == name).and_then(|(_, description)| label_in(description)).unwrap_or_else(|| panic!("{name}"))
        };
        for (name, said) in [
            ("assistant_contact_approve", "Approve a waiting request (a new 1:1 sender or a group) as a contact on its line"),
            ("thread_set_target", "Set where a thread runs from its next turn"),
            ("project_set_target", "Set where a project's threads run…"),
            ("project_set_discussion_target", "Set where a project's new discussions with Hive run…"),
            ("board_task_block", "Hold a board task you hold for a member…"),
            ("sandboxes_list", "One page of a sandbox provider's active sandboxes (list: live) or warm bases…"),
            ("board_grants_explain", "Say what a caller (a handle, a thread id, or outside:<name>) may do on one…"),
        ] {
            assert_eq!(original(name), said, "{name}");
            assert!(curated_label(name).is_some_and(|curated| label(name) == curated), "{name} reads as its curated words");
        }
        // Every label closes each code span and parenthesis it opens.
        let balanced = |text: &str| {
            let (mut code, mut depth) = (false, 0i32);
            for c in text.chars() {
                match c {
                    '`' => code = !code,
                    '(' if !code => depth += 1,
                    ')' if !code => depth -= 1,
                    _ => {}
                }
                if depth < 0 {
                    return false;
                }
            }
            !code && depth == 0
        };
        // Every tool any caller is offered: a cloud sandbox's reads and a
        // member's board tools too.
        let every = all.iter().cloned().chain(sandbox_read_tools().into_iter().chain(member_board_tools()).map(|(t, _)| t));
        for tool in every {
            if let Some(said) = &tool.label {
                assert!(balanced(said.as_str()), "{}: {said}", tool.name);
                assert!(said.chars().count() <= LABEL_CHARS, "{}: {said}", tool.name);
            }
        }
    }

    /// Every tool a thread or a member is offered reads as clean words for
    /// a person: one short line, never code (a backtick, a snake_case name),
    /// never cut short or a parenthetical, never a mid-dot, and in the
    /// locked terms: a task (never an item), a deliverable or a Wiki doc
    /// (never a page), a View (never a Sidebar Page), a machine (never a
    /// node), the Inbox (never Needs you). Every curated tool is offered.
    #[test]
    fn every_offered_tool_reads_in_clean_words() {
        let all: Vec<ToolSpec> = offered(None).into_iter().chain(read_tools(None)).chain(sandbox_read_tools()).chain(member_board_tools()).map(|(tool, _)| tool).collect();
        assert!(all.len() > 300, "the whole catalog: {}", all.len());
        for tool in &all {
            let name = tool.name.as_str();
            let label = tool.label.as_deref().unwrap_or_else(|| panic!("{name} has no label"));
            assert!(!label.is_empty() && label.chars().count() <= LABEL_CHARS, "{name}: {label:?}");
            assert!(label.starts_with(|c: char| c.is_ascii_uppercase()), "{name}: {label:?} starts with a capital");
            assert!(!label.contains(['`', '\u{2026}', '\u{b7}', '(', ')', '\n']) && !label.ends_with('.'), "{name}: {label:?}");
            assert!(!label.contains("Needs you") && !label.contains("Sidebar Page"), "{name}: {label:?}");
            for word in label.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '\'')) {
                let lower = word.to_lowercase();
                assert!(!word.contains('_'), "{name}: {label:?} says {word:?}");
                let retired = ["item", "items", "item's", "node", "nodes", "node's", "page", "pages", "page's"];
                assert!(!retired.contains(&lower.as_str()), "{name}: {label:?} says {word:?}");
            }
        }
        for (name, _) in CURATED {
            assert!(all.iter().any(|tool| tool.name == *name), "{name} is curated but never offered");
        }
        assert_eq!(curated_label("item_file"), Some("File a task"));
        assert_eq!(curated_label("board_post"), Some("Post to the board"));
        assert_eq!(curated_label("no_such_tool"), None);
    }

    /// `ask_raise` offers no `change` of a kind another command raises, nor
    /// does `reply_formats`' `ask_parts`; the whole schema of a part and
    /// the record still read every kind, as the commands that raise them
    /// and the asks it keeps need.
    #[test]
    fn ask_raise_offers_no_change_another_command_raises() {
        let (tool, _) = offered(Some(&["ask.raise".to_owned()])).into_iter().next().expect("ask_raise is offered");
        let text = tool.input.to_string();
        let parts = pill_proto::attach::reply_formats()["ask_parts"].to_string();
        for kind in CHANGES_RAISED_ELSEWHERE {
            assert!(!text.contains(&format!("\"{kind}\"")), "ask_raise offers a `{kind}` change: {text}");
            assert!(!parts.contains(&format!("\"const\":\"{kind}\"")), "ask_parts offers a `{kind}` change");
        }
        assert!(text.contains("\"change\"") && text.contains("For `change`: {kind: \\\"rule\\\""), "{text}");
        assert!(parts.contains("\"const\":\"rule\"") && parts.contains("\"const\":\"change\""), "{parts}");
        // The record still reads them (the whole schema of a part keeps
        // them too: `pill_proto::ask`'s tests).
        let raised: pill_proto::command::AskRaise = serde_json::from_value(json!({ "title": "t", "parts": [{ "kind": "change", "of": { "kind": "outcome", "title": "Ship" } }] })).unwrap();
        assert!(matches!(raised.parts[0].spec, pill_proto::PartSpec::Change { of: Some(pill_proto::ChangeOf::Outcome { .. }), .. }));
    }

    #[test]
    fn two_descriptions_of_one_place_are_both_kept() {
        assert_eq!(merge_description("", "Its type."), "Its type.");
        assert_eq!(merge_description("Its own.", "  "), "Its own.");
        assert_eq!(merge_description("A long one, said here.", "long one"), "A long one, said here.");
        assert_eq!(merge_description("long one", "A long one, its type's."), "A long one, its type's.");
        assert_eq!(merge_description(" Its own. ", "\nIts type.\n"), "Its own.\nIts type.");
    }

    /// A place that says one of its definition's keywords too keeps its
    /// `$ref`, and the definition is kept, so neither is lost.
    #[test]
    fn a_place_whose_keywords_its_definition_has_keeps_its_ref() {
        let out = compact_schema(json!({
            "type": "object",
            "properties": { "x": { "$ref": "#/$defs/X", "maxLength": 5, "description": "Short." }, "y": { "$ref": "#/$defs/Y", "description": "Its own." } },
            "$defs": { "X": { "type": "string", "maxLength": 10 }, "Y": { "type": "string", "minLength": 1 } }
        }));
        assert_eq!(out["properties"]["x"], json!({ "$ref": "#/$defs/X", "maxLength": 5, "description": "Short." }));
        assert_eq!(out["$defs"], json!({ "X": { "type": "string", "maxLength": 10 } }));
        // A description alone never collides: it is merged.
        assert_eq!(out["properties"]["y"], json!({ "type": "string", "minLength": 1, "description": "Its own." }));
    }

    /// Definitions that refer to each other (A to B to A), one used only
    /// inside another, `oneOf: [X, null]`, and `$ref`s under `items`,
    /// `additionalProperties` and `prefixItems`.
    #[test]
    fn definitions_are_followed_through_every_keyword_and_every_cycle() {
        let out = compact_schema(json!({
            "type": "object",
            "properties": {
                "a": { "$ref": "#/$defs/A" },
                "p": { "$ref": "#/$defs/Outer" },
                "q": { "$ref": "#/$defs/Outer" },
                "r": { "oneOf": [{ "$ref": "#/$defs/Id" }, { "type": "null" }], "description": "Site." },
                "list": { "type": "array", "items": { "$ref": "#/$defs/Id" } },
                "map": { "type": "object", "additionalProperties": { "$ref": "#/$defs/Id" } },
                "pair": { "type": "array", "prefixItems": [{ "$ref": "#/$defs/Id" }, { "$ref": "#/$defs/Once" }] }
            },
            "$defs": {
                "A": { "type": "object", "properties": { "b": { "$ref": "#/$defs/B" } } },
                "B": { "type": "object", "properties": { "a": { "$ref": "#/$defs/A" } } },
                "Outer": { "type": "object", "properties": { "inner": { "$ref": "#/$defs/Inner" } } },
                "Inner": { "type": "object", "properties": { "z": { "type": "integer", "format": "uint32", "minimum": 0 } } },
                "Id": { "type": "string", "pattern": "^id_", "description": "An id." },
                "Once": { "type": "object", "properties": { "n": { "type": "string" } } }
            }
        }));
        let p = &out["properties"];
        // A is used from the root and from B: kept. B is used once, from A:
        // put in A, its `$ref` back to A left as it is.
        assert_eq!(p["a"], json!({ "$ref": "#/$defs/A" }));
        assert_eq!(out["$defs"]["A"], json!({ "type": "object", "properties": { "b": { "type": "object", "properties": { "a": { "$ref": "#/$defs/A" } } } } }));
        // Inner is used only inside Outer (kept, used twice): put in Outer.
        assert_eq!(p["p"], json!({ "$ref": "#/$defs/Outer" }));
        assert_eq!(out["$defs"]["Outer"], json!({ "type": "object", "properties": { "inner": { "type": "object", "properties": { "z": { "type": "integer", "minimum": 0 } } } } }));
        assert_eq!(out["$defs"].as_object().unwrap().keys().collect::<Vec<_>>(), ["A", "Outer"]);
        // `oneOf: [X, null]` folds as `anyOf` does, both descriptions kept.
        assert_eq!(p["r"], json!({ "type": ["string", "null"], "pattern": "^id_", "description": "Site. An id." }));
        let id = json!({ "type": "string", "pattern": "^id_", "description": "An id." });
        assert_eq!(p["list"]["items"], id);
        assert_eq!(p["map"]["additionalProperties"], id);
        assert_eq!(p["pair"]["prefixItems"], json!([id, { "type": "object", "properties": { "n": { "type": "string" } } }]));
        assert_eq!(compact_schema(out.clone()), out);
    }

    /// Every integration id is still found after compaction, an optional
    /// one staying optional; no schema lists the integrations of any
    /// workspace; no offered tool shows the id of an integration it makes
    /// (#7648 m7, [`without_chosen_id`]), while the whole schemas a call is
    /// read by ([`by_whole_schema`], `Tools::makes`) still find exactly
    /// `connection_make` and `git_account_add` making one.
    #[test]
    fn integrations_are_found_in_compacted_schemas_and_never_listed() {
        let raw: Vec<(String, Value)> = registry()
            .into_iter()
            .filter(|spec| pill_proto::offered_to_threads(spec.name, spec.caller))
            .map(|spec| {
                let mut input = input_of(&spec);
                without_hub_filled(&mut input, spec.name);
                (tool_name(spec.name), input)
            })
            .chain(pill_proto::reads().into_iter().filter(|spec| !pill_proto::reads::MEMBER_ONLY_READS.contains(&spec.name)).map(|spec| (tool_name(spec.name), spec.args.clone())))
            .collect();
        let mut marked = 0;
        for (name, input) in &raw {
            let compact = compact_schema(input.clone());
            assert_eq!(names_integrations(input), names_integrations(&compact), "{name}");
            marked += usize::from(names_integrations(&compact));
        }
        assert!(marked >= 5, "{marked} tools name an integration");
        let all: Vec<ToolSpec> = offered(None).into_iter().map(|(t, _)| t).chain(read_tools(None).into_iter().map(|(t, _)| t)).collect();
        // No tool a thread is offered shows the id it would make (#7648
        // m7): that id is refused, so it is never offered.
        let shown: Vec<&str> = all.iter().filter(|tool| makes_integration(&tool.input)).map(|tool| tool.name.as_str()).collect();
        assert!(shown.is_empty(), "a tool shows the id it makes: {shown:?}");
        // What a call is read by is the whole schema still: `Tools::makes`.
        let offered_all = offered(None);
        let schemas = argument_schemas(&offered_all, &[], &[]);
        let makes = by_whole_schema(offered_all.iter().map(|(tool, _)| tool), &schemas, makes_integration);
        assert_eq!(makes, HashSet::from(["connection_make".to_owned(), "git_account_add".to_owned()]));
        // Security (#3491 N3, review M5): the made ids the hub lets through
        // (`Tools::makes`, these tools of the ones offered, read from their
        // whole schemas) are of exactly the commands the record refuses a
        // thread's chosen id for, so neither can drift from the other.
        let makes_commands: HashSet<&str> = offered_all.iter().filter(|(tool, _)| makes.contains(&tool.name)).map(|(_, command)| *command).collect();
        assert_eq!(makes_commands, HashSet::from(pill_record::MADE_ID_COMMANDS));
        assert_eq!(makes_commands, HashSet::from(["connection.make", "git_account.add"]));
        for tool in &all {
            let text = tool.input.to_string();
            assert!(!text.contains("offered to this thread"), "{} lists what a thread is offered: {text}", tool.name);
        }
        // An integration's id says how to list them, in one line.
        let tool = |name: &str| all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name}")).clone();
        let said = |name: &str, field: &str| tool(name).input["properties"][field]["description"].as_str().unwrap_or_default().to_owned();
        assert!(said("connection_test", "connection").contains("record_rows(collection: \"connections\")"), "{}", said("connection_test", "connection"));
        assert!(said("pr_link", "git_account").contains("record_rows(collection: \"git_accounts\")"), "{}", said("pr_link", "git_account"));
    }

    /// `project_create`'s answer names the setup discussion its own
    /// `project.created` says, and none when nothing was made (a sealed
    /// thread's call, asked of the member instead).
    #[test]
    fn project_create_names_only_the_setup_thread_its_project_made() {
        let event = |kind: pill_proto::EventKind, id: &str, detail: Value| -> pill_proto::Event {
            serde_json::from_value(json!({ "seq": 1, "rev": 1, "at": 1, "kind": kind, "row": { "kind": "project", "id": id }, "detail": detail, "actor": { "kind": "hub" }, "cause": { "kind": "tick" } })).expect("an event")
        };
        let made = [event(pill_proto::EventKind::ProjectCreated, "prj_a", json!({ "name": "Shop", "setup_thread": "thr_a" }))];
        assert_eq!(setup_thread_of(&made, "prj_a"), Some("thr_a"));
        assert_eq!(setup_thread_of(&made, "prj_b"), None, "another project's");
        let asked: [pill_proto::Event; 0] = [];
        assert_eq!(setup_thread_of(&asked, "prj_a"), None, "asked, nothing made");
    }

    /// Security (#7648 m7): no tool a thread is offered shows an `id` the
    /// record refuses it for choosing ([`CHOSEN_ID_COMMANDS`]),
    /// `board_post_many`'s posts' among them, nor a definition only that id
    /// used; an `id` naming a live row or a model stays. What a call is
    /// read by (`argument_schemas`) is the command's whole schema still, so
    /// a chosen `id` sent anyway reaches the record and is refused there,
    /// the same for every id.
    #[test]
    fn a_threads_tools_never_show_a_chosen_id() {
        let offered_all = offered(None);
        let input = |command: &str| offered_all.iter().find(|(_, c)| *c == command).map(|(tool, _)| tool.input.clone()).unwrap_or_else(|| panic!("{command} is offered"));
        for command in CHOSEN_ID_COMMANDS {
            let input = input(command);
            assert!(input["properties"].get(MADE_ID).is_none(), "{command} shows a chosen id: {input}");
            assert!(!input["required"].as_array().is_some_and(|r| r.iter().any(|n| n == MADE_ID)), "{command} requires an id: {input}");
            let mut pruned = input.clone();
            without_unused_definitions(&mut pruned);
            assert_eq!(pruned, input, "{command} keeps a definition nothing names");
        }
        // A new project's setup discussion's id is chosen as its own is;
        // what it is handed (`metadata`) is shown.
        let project = input("project.create");
        assert!(project["properties"].get("setup_thread").is_none(), "project.create shows a chosen setup_thread: {project}");
        assert!(project["properties"].get("metadata").is_some(), "project.create shows its metadata: {project}");
        let many = input("board.post_many");
        let items = &many["properties"]["posts"]["items"];
        // Inline, or a definition it names.
        let post = match items.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
            Some(name) => many["$defs"][name].clone(),
            None => items.clone(),
        };
        assert!(post["properties"].get("body").is_some(), "a post's own fields are shown: {many}");
        assert!(post["properties"].get(MADE_ID).is_none(), "a post's chosen id is never shown: {many}");
        let page = input("sidebar_page.upsert");
        assert!(page["properties"].get("page").is_some(), "the live page it names is shown: {page}");
        for kept in ["outward.record", "assistant.subscription.upsert", "account.set_model"] {
            assert!(!strips_chosen_id(kept), "{kept}");
            let input = input(kept);
            assert!(input["properties"].get(MADE_ID).is_some(), "{kept}'s id names a live row or a model: kept, {input}");
        }
        // A required `id` names the live row a command changes: kept.
        for spec in registry().into_iter().filter(|spec| pill_proto::offered_to_threads(spec.name, spec.caller)) {
            if spec.args.get("required").and_then(Value::as_array).is_some_and(|r| r.iter().any(|n| n == MADE_ID)) {
                assert!(!strips_chosen_id(spec.name), "{}", spec.name);
                assert!(input(spec.name)["properties"].get(MADE_ID).is_some(), "{} names its live row by `id`", spec.name);
            }
        }
        // The whole schema a call is read by still reads the id: its own,
        // or for `board_post_many` a post's (inline or a definition).
        let schemas = argument_schemas(&offered_all, &[], &[]);
        let reads_id = |tool: &str| -> bool {
            let schema = &schemas[tool];
            let defs = schema.get("$defs").cloned().unwrap_or_default();
            let whole = resolved(&defs, schema);
            if tool == "board_post_many" {
                let items = resolved(&defs, &whole["properties"]["posts"])["items"].clone();
                resolved(&defs, &items)["properties"].get(MADE_ID).is_some()
            } else {
                whole["properties"].get(MADE_ID).is_some()
            }
        };
        for tool in ["item_file", "connection_make", "git_account_add", "resource_add", "sidebar_page_upsert", "board_post_many"] {
            assert!(reads_id(tool), "{tool} still reads a sent id, to refuse it: {}", schemas[tool]);
        }
    }

    /// A schema with its `$ref` followed into `defs`, and an optional
    /// value's `null` left out: what a value of it is.
    fn resolved<'a>(defs: &'a Value, schema: &'a Value) -> &'a Value {
        if let Some(name) = schema.get("$ref").and_then(Value::as_str).and_then(|r| r.rsplit('/').next()) {
            return resolved(defs, &defs[name]);
        }
        for key in ["anyOf", "oneOf"] {
            if let Some(options) = schema.get(key).and_then(Value::as_array) {
                if let Some(some) = options.iter().find(|o| o.get("type").and_then(Value::as_str) != Some("null")) {
                    return resolved(defs, some);
                }
            }
        }
        schema
    }

    /// A value of `schema` with only what it requires, each the plainest:
    /// enough to read the command, never to run it. A typed id is one of
    /// its kind.
    fn least(defs: &Value, schema: &Value) -> Value {
        let schema = resolved(defs, schema);
        if let Some(value) = schema.get("const") {
            return value.clone();
        }
        if let Some(first) = schema.get("enum").and_then(Value::as_array).and_then(|e| e.first()) {
            return first.clone();
        }
        if let Some(all) = schema.get("allOf").and_then(Value::as_array) {
            let mut out = serde_json::Map::new();
            for part in all {
                if let Value::Object(fields) = least(defs, part) {
                    out.extend(fields);
                }
            }
            return Value::Object(out);
        }
        let pattern = schema.get("pattern").and_then(Value::as_str).unwrap_or_default();
        if let Some(prefix) = pill_proto::ids::ID_PREFIXES.iter().map(|(prefix, _)| *prefix).find(|prefix| pattern == format!("^{prefix}[0-9A-HJKMNP-TV-Z]{{26}}$")) {
            return json!(format!("{prefix}01M9A5T4XQ0S44Q5BAK8ENDVZC"));
        }
        let kind = match schema.get("type") {
            Some(Value::String(kind)) => kind.as_str(),
            Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).find(|k| *k != "null").unwrap_or("null"),
            _ if schema.get("properties").is_some() => "object",
            _ => "null",
        };
        match kind {
            "object" => {
                let mut out = serde_json::Map::new();
                let properties = schema.get("properties").cloned().unwrap_or_default();
                for name in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                    out.insert(name.to_owned(), least(defs, &properties[name]));
                }
                Value::Object(out)
            }
            "array" => {
                let at_least = schema.get("minItems").and_then(Value::as_u64).unwrap_or(0);
                Value::Array((0..at_least).map(|_| least(defs, schema.get("items").unwrap_or(&Value::Null))).collect())
            }
            "string" => {
                let at_least = schema.get("minLength").and_then(Value::as_u64).unwrap_or(1).max(1);
                json!("x".repeat(at_least as usize))
            }
            "integer" | "number" => schema.get("minimum").cloned().unwrap_or(json!(0)),
            "boolean" => json!(false),
            _ => Value::Null,
        }
    }

    /// The drift guard (#7648 m7): [`CHOSEN_ID_COMMANDS`] is exactly the
    /// offered commands a live record refuses a thread's chosen `id` for
    /// (`pill_record::CHOSEN_ID_REFUSED`). Every offered command with an
    /// optional `id` (or a post's, for `board.post_many`), and
    /// `board.reply`, is sent with one by an open project's thread; each
    /// refused is listed, and each listed is refused. Read from the
    /// commands' own schemas, so a new one is held to it when it is added.
    #[test]
    fn the_chosen_ids_a_thread_never_sees_are_the_ones_the_record_refuses() {
        use pill_proto::{Envelope, Output};
        use pill_record::{RecordStore, SqliteStore};
        let mut store = SqliteStore::in_memory().unwrap();
        let now: pill_proto::Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let command = |name: &str, args: &Value| -> Command {
            serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: its least arguments do not read ({why}): {args}"))
        };
        let made = |store: &mut SqliteStore, n: &str, command: Command| match store.apply(&Envelope::new(n.to_owned(), me.clone(), command), now).unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = made(&mut store, "m1", command("project.create", &json!({ "name": "Shop" })));
        let thread = made(&mut store, "m2", command("thread.create", &json!({ "title": "Worker", "project": project })));
        let agent = Actor::Thread { thread: thread.parse().unwrap() };

        let mut n = 0;
        let mut refused_for = |store: &mut SqliteStore, name: &str, args: &Value| -> bool {
            n += 1;
            let res = store.apply(&Envelope::new(format!("t{n}"), agent.clone(), command(name, args)), now);
            matches!(res, Err(Rejected::Invalid { ref reason }) if reason == pill_record::CHOSEN_ID_REFUSED)
        };
        let mut probed = HashSet::new();
        let mut refused = HashSet::new();
        let offered_all = offered(None);
        for spec in registry().into_iter().filter(|spec| pill_proto::offered_to_threads(spec.name, spec.caller)) {
            let defs = spec.args.get("$defs").cloned().unwrap_or_default();
            let whole = resolved(&defs, &spec.args);
            let properties = whole.get("properties").cloned().unwrap_or_default();
            let top = properties.get(MADE_ID).cloned();
            let post = properties.get("posts").map(|posts| resolved(&defs, posts)).and_then(|posts| posts.get("items")).map(|items| resolved(&defs, items).clone());
            let post_id = post.as_ref().and_then(|post| post.get("properties")?.get(MADE_ID).cloned());
            let Some(id_schema) = top.clone().or(post_id) else { continue };
            let required = whole.get("required").and_then(Value::as_array).is_some_and(|r| r.iter().any(|n| n == MADE_ID));
            if top.is_some() && required {
                // A live row's id, never a new one's: shown and kept.
                assert!(!strips_chosen_id(spec.name), "{} names a live row by a required id", spec.name);
                let tool = offered_all.iter().find(|(_, c)| *c == spec.name).map(|(t, _)| &t.input).unwrap();
                assert!(tool["properties"].get(MADE_ID).is_some(), "{} keeps its required id: {tool}", spec.name);
                continue;
            }
            let id = match least(&defs, &id_schema) {
                Value::Null => json!("x"),
                id => id,
            };
            let mut args = least(&defs, &spec.args);
            // `job_start`'s `thread`, not required of a thread, is filled
            // in as the hub fills it (`job_start_filled`).
            if spec.name == "job.start" {
                args["thread"] = json!(thread);
            }
            if top.is_some() {
                args[MADE_ID] = id;
            } else {
                // The second post of two names the id.
                let one = least(&defs, post.as_ref().unwrap());
                let mut named = one.clone();
                named[MADE_ID] = id;
                args["posts"] = json!([one, named]);
            }
            probed.insert(spec.name);
            if refused_for(&mut store, spec.name, &args) {
                refused.insert(spec.name);
            }
            assert_eq!(strips_chosen_id(spec.name), refused.contains(spec.name), "{}: the record refuses its chosen id ({}) iff its tool hides it; args {args}", spec.name, refused.contains(spec.name));
        }
        // `board.reply`'s schema shows no `id`, but it reads `board_post`'s
        // arguments whole: a chosen one is refused.
        assert!(!probed.contains("board.reply"), "board.reply's schema shows its `id` again: it is probed above");
        probed.insert("board.reply");
        if refused_for(&mut store, "board.reply", &json!({ "id": "bpo_01M9A5T4XQ0S44Q5BAK8ENDVZC", "thread": 1, "body": "x" })) {
            refused.insert("board.reply");
        }
        assert!(strips_chosen_id("board.reply") && refused.contains("board.reply"), "board.reply with a chosen id");
        // Each listed once, an offered command, and refused.
        let listed: HashSet<&str> = CHOSEN_ID_COMMANDS.iter().copied().collect();
        assert_eq!(listed.len(), CHOSEN_ID_COMMANDS.len(), "a command listed twice");
        let offered_names: HashSet<&str> = offered_all.iter().map(|(_, c)| *c).collect();
        for name in CHOSEN_ID_COMMANDS {
            assert!(offered_names.contains(name), "{name} is no offered command");
            assert!(probed.contains(name), "{name} takes no chosen id");
        }
        let mut missing: Vec<&&str> = refused.difference(&listed).collect();
        missing.sort();
        let mut extra: Vec<&&str> = listed.difference(&refused).collect();
        extra.sort();
        assert!(missing.is_empty() && extra.is_empty(), "refused but not hidden: {missing:?}; hidden but not refused: {extra:?}");
        for kept in ["outward.record", "assistant.subscription.upsert", "account.set_model"] {
            assert!(probed.contains(kept) && !refused.contains(kept), "{kept} is probed, its id kept");
        }
    }

    fn integration(n: u8, name: &str, sealed: bool) -> crate::scope::Named {
        let id = format!("{}01JD00000000000000000000{n:02}", ConnectionId::PREFIX);
        crate::scope::Named {
            integration: pill_proto::Integration::Connection { connection: ConnectionId::parse(&id).unwrap() },
            id,
            name: name.into(),
            kind: "email".into(),
            reach: pill_proto::Reach::default(),
            made_by: None,
            sealed,
        }
    }

    /// A call that names an integration the thread is not offered is
    /// refused with what it is offered of that kind; a sealed one it is
    /// outside and one that is not there read the same, byte for byte but
    /// the id; a new id a command makes goes through.
    #[test]
    fn a_refused_integration_says_what_is_offered_and_a_sealed_one_reads_as_none() {
        let mail = integration(1, "Work email", false);
        let home = integration(2, "Home email", false);
        let ledger = integration(3, "Private ledger", true);
        let gone = format!("{}01JD0000000000000000000099", ConnectionId::PREFIX);
        let mut offers = ThreadOffers { offered: vec![mail.clone()], ..ThreadOffers::default() };
        offers.not.insert(home.id.clone(), "`Home email` is not offered to this thread: its reach does not cover this thread's project".into());
        offers.not.insert(ledger.id.clone(), crate::scope::not_found(&ledger));
        let listed = format!("The connections offered to this thread: `Work email` ({}).", mail.id);

        assert_eq!(refused_integration(&offers, &mail.id, false), None);
        let not = refused_integration(&offers, &home.id, false).expect("refused");
        assert!(not.starts_with("`Home email` is not offered") && not.ends_with(&listed), "{not}");
        let sealed = refused_integration(&offers, &ledger.id, false).expect("refused");
        let missing = refused_integration(&offers, &gone, false).expect("refused");
        assert!(sealed.ends_with(&listed) && missing.ends_with(&listed), "{sealed}\n{missing}");
        assert!(!sealed.contains("Private ledger") && !sealed.contains("sealed") && !sealed.contains("not offered"), "{sealed}");
        // Byte for byte the same, once each names its id as `ID`.
        assert_eq!(sealed.replace(&ledger.id, "ID"), missing.replace(&gone, "ID"));
        assert_eq!(sealed.len() - ledger.id.len() * sealed.matches(&ledger.id).count(), missing.len() - gone.len() * missing.matches(&gone).count());
        // What the record itself says of an id it does not have.
        assert!(missing.starts_with(&refusal(&Rejected::NotFound { row: pill_proto::RowRef::new(pill_proto::RowKind::Connection, gone.clone()) })), "{missing}");

        // Spelled in lower case (the record reads it so), each is the id it
        // is: an offered one passes, a sealed one and a missing one still
        // read the same, as the canonical ids.
        let lower = |id: &str| id.to_lowercase();
        let check = |id: &str| canonical_integration(id).and_then(|id| refused_integration(&offers, &id, false));
        assert_eq!(check(&lower(&mail.id)), None, "an offered id in lower case");
        assert_eq!(check(&lower(&ledger.id)), Some(sealed.clone()), "a sealed id in lower case");
        assert_eq!(check(&lower(&gone)), Some(missing.clone()), "a missing id in lower case");
        let mut named = Vec::new();
        integrations_named(&json!({ "connection": lower(&mail.id), "deep": [{ "id": lower(&ledger.id) }], "text": "not an id" }), &mut named);
        assert_eq!(named, [mail.id.clone(), ledger.id.clone()]);
        // The id a command makes is the record's to refuse, alike for
        // every id (`pill_record::MADE_ID_REFUSED`): an answer here would
        // tell a sealed one, or one not offered, from a free one.
        for id in [&gone, &ledger.id, &home.id, &mail.id] {
            assert_eq!(refused_integration(&offers, id, true), None, "{id}");
        }

        // Offered none of the kind: it says so.
        let none = ThreadOffers::default();
        let missing = refused_integration(&none, &gone, false).expect("refused");
        assert!(missing.ends_with("\nNo connections are offered to this thread."), "{missing}");
        let account = format!("{}01JD0000000000000000000001", GitAccountId::PREFIX);
        let missing = refused_integration(&offers, &account, false).expect("refused");
        assert!(missing.ends_with("\nNo Git accounts are offered to this thread."), "{missing}");
        assert!(missing.contains("git_account"), "{missing}");
    }

    /// The sealed wall both ways, as `scope::work_out` builds a sealed
    /// thread's offers: an open connection or Git account that does not
    /// cover it reads as an id that is not there, byte for byte but the id
    /// and in any spelling the record reads, ending with only its own of
    /// the kind. An open thread is still told why an open one is not
    /// offered.
    #[test]
    fn a_refused_integration_of_an_open_one_reads_as_none_to_a_sealed_thread() {
        use pill_proto::{CompartmentId, Integration, ProjectId, ProjectReach, ReachCtx, Reaching, ThreadReach};
        let ulid = |n: u8| format!("01JD00000000000000000000{n:02}");
        let launch: ProjectId = ProjectId::parse(&format!("prj_{}", ulid(1))).unwrap();
        let vault: ProjectId = ProjectId::parse(&format!("prj_{}", ulid(2))).unwrap();
        let comp: CompartmentId = CompartmentId::parse(&format!("cmp_{}", ulid(1))).unwrap();
        let thread: ThreadId = ThreadId::parse(&format!("thr_{}", ulid(1))).unwrap();
        let only = |project: &ProjectId| pill_proto::Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() };
        let connection = |n: u8, name: &str, reach: pill_proto::Reach, sealed: bool| {
            let id = format!("{}{}", ConnectionId::PREFIX, ulid(n));
            crate::scope::Named { integration: Integration::Connection { connection: ConnectionId::parse(&id).unwrap() }, id, name: name.into(), kind: "email".into(), reach, made_by: None, sealed }
        };
        let account = |n: u8, login: &str, reach: pill_proto::Reach, sealed: bool| {
            let id = format!("{}{}", GitAccountId::PREFIX, ulid(n));
            crate::scope::Named { integration: Integration::GitAccount { git_account: GitAccountId::parse(&id).unwrap() }, id, name: format!("{login} on github.com"), kind: "git: github.com".into(), reach, made_by: None, sealed }
        };
        let books = connection(1, "Vault email", only(&vault), true);
        let shared = connection(2, "Shared email", pill_proto::Reach::everywhere(), false);
        let tracker = connection(3, "Launch tracker", only(&launch), false);
        let bot = account(4, "books-bot", only(&vault), true);
        let open_bot = account(5, "open-bot", pill_proto::Reach::everywhere(), false);
        let launch_bot = account(6, "launch-bot", only(&launch), false);
        let all = vec![books.clone(), shared.clone(), tracker.clone(), bot.clone(), open_bot.clone(), launch_bot.clone()];
        let sealed = Reaching::work(ReachCtx { project: Some(vault.clone()), compartment: Some(comp), sealed: true, root: Some(thread.clone()), line: None });
        let offers = crate::scope::work_out(&all, &thread, &sealed, &[]);
        assert_eq!(offers.ids(), [books.id.as_str(), bot.id.as_str()]);

        let ghost_connection = format!("{}01JD0000000000000000000099", ConnectionId::PREFIX);
        let ghost_account = format!("{}01JD0000000000000000000099", GitAccountId::PREFIX);
        let connections = format!("\nThe connections offered to this thread: `Vault email` ({}).", books.id);
        let accounts = format!("\nThe Git accounts offered to this thread: `books-bot on github.com` ({}).", bot.id);
        for (named, ghost, listed) in [(&shared, &ghost_connection, &connections), (&tracker, &ghost_connection, &connections), (&open_bot, &ghost_account, &accounts), (&launch_bot, &ghost_account, &accounts)] {
            let refused = refused_integration(&offers, &named.id, false).expect("refused");
            let missing = refused_integration(&offers, ghost, false).expect("refused");
            assert_eq!(refused.replace(&named.id, "ID"), missing.replace(ghost.as_str(), "ID"), "{}", named.name);
            assert!(refused.ends_with(listed.as_str()), "{refused}");
            assert!(!refused.contains(&named.name) && !refused.contains("not offered") && !refused.contains("sealed"), "{refused}");
            // In lower case too, each is the id it is.
            let lower = |id: &str| canonical_integration(&id.to_lowercase()).and_then(|id| refused_integration(&offers, &id, false));
            assert_eq!(lower(named.id.as_str()), Some(refused.clone()), "{}", named.name);
            assert_eq!(lower(ghost.as_str()), Some(missing.clone()));
        }
        // Its own pass.
        assert_eq!(refused_integration(&offers, &books.id, false), None);
        assert_eq!(refused_integration(&offers, &bot.id, false), None);

        // Open, the thread is still told why an open one is not offered.
        let open = crate::scope::work_out(&all, &thread, &Reaching::work(ReachCtx { project: Some(vault.clone()), root: Some(thread.clone()), ..ReachCtx::default() }), &[]);
        let not = refused_integration(&open, &tracker.id, false).expect("refused");
        assert!(not.starts_with("`Launch tracker` is not offered to this thread"), "{not}");
    }

    /// A deliverable's lifecycle (DL-3P): registered, pinned on the notice
    /// or ask that delivers it, and read (listed, whole, its revisions, its
    /// pins) by every tier of the owner's threads, deferred (in no core
    /// list); never a contact's. A thread that only reads is held from the
    /// two that write, as from every deliverable tool that writes, and
    /// keeps every read.
    #[test]
    fn a_deliverables_lifecycle_is_every_tiers_and_held_from_a_reader() {
        let lifecycle = ["deliverable_register", "deliverable_pin", "deliverables_list", "deliverables_get", "deliverables_revisions", "deliverables_pins"];
        let contact = AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into());
        for name in lifecycle {
            assert!(WORKER_TOOLS.contains(&name), "`{name}` is a worker's");
            for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
                assert!(allowed(name, &caller), "`{name}`: {caller:?}");
                assert!(!listed(name, &caller), "`{name}` is deferred, in no core list: {caller:?}");
            }
            assert!(!allowed(name, &contact), "`{name}`: a contact");
        }
        for writes in ["deliverable_register", crate::deliverables::COMMIT, "deliverable_pin", crate::deliverables::PATCH, crate::deliverables::PROPOSE, "deliverable_note_update", crate::deliverable_providers::LINK, crate::deliverable_providers::SYNC, crate::deliverable_providers::PURGE] {
            assert!(READS_ONLY_HELD.contains(&writes), "`{writes}` is held from a thread that only reads");
        }
        for reads in [crate::deliverables::INSPECT, crate::deliverables::DIFF, "deliverables_list", "deliverables_get", "deliverables_revisions", "deliverables_notes", "deliverables_pins", crate::deliverable_providers::STATUS] {
            assert!(!READS_ONLY_HELD.contains(&reads) && allowed(reads, &WORKER), "`{reads}` stays a reader's");
        }
        assert!(READS_ONLY_REFUSED.contains("\"read_only\"") && READS_ONLY_REFUSED.contains("never register, commit, pin, edit, propose, settle, archive or answer them, nor leave or discard a note"), "{READS_ONLY_REFUSED}");
    }

    /// Wave PB-4D: what the record lets a project's worker do is offered
    /// to it (its resources taken and given back, a board task's leases,
    /// its own channel pin or mute, a kept file or picture read, and the
    /// record's revision, proposal, note and archive commands), held from
    /// a thread that only reads where it changes something; a review's
    /// answer and a resource's setup are the Hive's alone. Nothing else
    /// moves: the owner's, Home's and the Hive's exclusions stay whole.
    #[test]
    fn a_reader_lists_cards_and_is_told_in_cards_words_why_it_changes_none() {
        assert!(!READS_ONLY_HELD.contains(&crate::cards::LIST), "`card_list` stays a reader's");
        for name in [crate::cards::CREATE, crate::cards::UPDATE, crate::cards::REVOKE] {
            assert!(READS_ONLY_HELD.contains(&name), "`{name}` is held from a thread that only reads");
            assert_eq!(reads_only_refused(name), CARDS_READS_ONLY_REFUSED, "{name}");
        }
        assert!(serde_json::from_str::<Value>(CARDS_READS_ONLY_REFUSED).is_ok());
        assert!(CARDS_READS_ONLY_REFUSED.contains("\"read_only\"") && CARDS_READS_ONLY_REFUSED.contains("`card_list`"));
    }

    #[test]
    fn a_worker_is_offered_what_the_record_lets_it_do_and_a_reader_none_of_its_writes() {
        let reads = ["board_leases", "attachment_file", "attachment_picture"];
        let writes = ["resource_take", "resource_give_back", "board_channel_pref", "deliverable_commit_revision", "deliverable_resolve_proposal", "deliverable_note_add", "deliverable_note_discard", "deliverable_archive"];
        let named: HashSet<String> = offered(None).into_iter().chain(read_tools(None)).map(|(tool, _)| tool.name).collect();
        let writer = AssistantCaller::Worker { drafts_outward: true };
        for name in reads.iter().chain(&writes) {
            assert!(named.contains(*name), "`{name}` is a tool threads are made");
            assert!(WORKER_TOOLS.contains(name) && !HIVE_ONLY_TOOLS.contains(name) && !OWNER_ONLY_TOOLS.contains(name) && !HIVE_EXCLUDED.contains(name), "{name}");
            for caller in [WORKER, writer.clone(), AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
                assert!(allowed(name, &caller), "`{name}`: {caller:?}");
                assert!(!listed(name, &caller), "`{name}` is deferred, in no core list: {caller:?}");
            }
        }
        for name in writes {
            assert!(READS_ONLY_HELD.contains(&name), "`{name}` is held from a thread that only reads");
            let said = reads_only_refused(name);
            assert!(said.contains("\"read_only\"") && serde_json::from_str::<Value>(said).is_ok(), "{name}: {said}");
            assert_eq!(said == READS_ONLY_CHANGE_REFUSED, !name.starts_with("deliverable_"), "{name}: {said}");
        }
        for name in reads {
            assert!(!READS_ONLY_HELD.contains(&name), "`{name}` stays a reader's");
        }
        assert!(READS_ONLY_CHANGE_REFUSED.contains("(ask_raise or board_post)") && READS_ONLY_CHANGE_REFUSED.contains("`board_leases`"));
        // Each refusal names what it refuses: a deliverable settled, archived
        // or noted; a resource (flagged to the Hive), never a channel's own
        // pin or mute, which is the reader's view alone.
        assert!(READS_ONLY_REFUSED.contains("settle, archive") && READS_ONLY_REFUSED.contains("nor leave or discard a note"), "{READS_ONLY_REFUSED}");
        assert!(READS_ONLY_CHANGE_REFUSED.contains("flag a resource it needs"), "{READS_ONLY_CHANGE_REFUSED}");
        // Every tool held from a reader, not this wave's alone: a deliverable
        // tool is told the deliverables' words, every other change its own
        // (never the deliverables' words for something no deliverable is).
        for name in READS_ONLY_HELD {
            let said = reads_only_refused(name);
            assert!(said.contains("\"read_only\"") && serde_json::from_str::<Value>(said).is_ok(), "{name}: {said}");
            assert_eq!(said == READS_ONLY_REFUSED, name.starts_with("deliverable_"), "{name}: {said}");
        }
        // A rewind is no worker's tool, and no reader's of any kind.
        assert!(READS_ONLY_HELD.contains(&"thread_rewind") && !READS_ONLY_HELD.contains(&"thread_rewind_preview"));
        assert_eq!(reads_only_refused("thread_rewind"), REWIND_READS_ONLY_REFUSED);
        let said = reads_only_refused("node_remote_commands_configure");
        assert_eq!(said, REMOTE_COMMANDS_READS_ONLY_REFUSED);
        assert!(said.contains("(ask_raise or board_post)") && said.contains("remote command"), "{said}");
        // Each name once in each list.
        for (list, of) in [(WORKER_TOOLS, "WORKER_TOOLS"), (READS_ONLY_HELD, "READS_ONLY_HELD"), (HIVE_TOOLS, "HIVE_TOOLS")] {
            let once: HashSet<&&str> = list.iter().collect();
            assert_eq!(once.len(), list.len(), "{of} names a tool twice");
        }
        // A review's answer: the member's or the Hive's (`reduce::deliverable`).
        assert!(HIVE_TOOLS.contains(&"deliverable_answer_review") && !WORKER_TOOLS.contains(&"deliverable_answer_review"));
        assert!(allowed("deliverable_answer_review", &AssistantCaller::Hive) && !allowed("deliverable_answer_review", &WORKER) && !allowed("deliverable_answer_review", &writer));
        // A resource's setup: the Hive's, under its prefix.
        assert!(HIVE_PREFIXES.contains(&"resource_"));
        for name in ["resource_add", "resource_update", "resource_remove"] {
            assert!(named.contains(name) && allowed(name, &AssistantCaller::Hive) && !allowed(name, &WORKER), "{name}");
        }
        // Untouched: the member's own, the owner's assistant's, and Home's.
        for name in ["plugins_available", "channels_catalog"] {
            assert!(HIVE_TOOLS.contains(&name) && !allowed(name, &WORKER), "{name} is the Hive's, never a worker's");
        }
        for name in ["sidebar_page_delete", "sidebar_page_call", "sidebar_page_dataset_get", "skill_create", "source_add", "deliverable_note_send_batch", "ask_escalate", "picture_upload", "notice_post"] {
            assert!(!allowed(name, &WORKER) && !allowed(name, &writer), "{name} is no worker's");
        }
        for name in OWNER_ONLY_TOOLS {
            assert!(!allowed(name, &AssistantCaller::Hive) && !allowed(name, &WORKER), "{name}");
        }
        for name in HIVE_EXCLUDED {
            assert!(!allowed(name, &AssistantCaller::Hive) && !allowed(name, &WORKER), "{name}");
        }
    }

    /// A wiki's picture is seen (`wiki_asset_read`) by every tier but a
    /// contact's, a thread that only reads and one in an Isolated VM with
    /// them, and saved into a folder (`wiki_asset_save`) by the same tiers
    /// less those two; both deferred, in no core list, and found with
    /// `tool_find`.
    #[test]
    fn a_wiki_picture_is_seen_by_every_thread_of_work_and_saved_by_one_that_writes() {
        const READ: &str = "wiki_asset_read";
        const SAVE: &str = crate::file_save::WIKI_ASSET_SAVE;
        let every = pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: Some(pill_proto::ContactWikiMode::AllReadWrite), hive_mind: None, private_from_contacts: false };
        let contacts = [AssistantCaller::Contact(every.into()), AssistantCaller::Contact(pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap().into())];
        for name in [READ, SAVE] {
            assert!(WORKER_TOOLS.contains(&name) && !HIVE_EXCLUDED.contains(&name) && !HIVE_ONLY_TOOLS.contains(&name) && !OWNER_ONLY_TOOLS.contains(&name), "{name}");
            for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
                assert!(allowed(name, &caller) && !listed(name, &caller), "`{name}` is deferred for {caller:?}");
            }
            for contact in &contacts {
                assert!(!allowed(name, contact) && !listed(name, contact), "`{name}`: a contact");
            }
        }
        assert_eq!(pill_proto::reads::read_core("wiki.asset_read"), None);
        assert!(!READS_ONLY_HELD.contains(&READ) && !VM_HELD.contains(&READ), "a reader and a VM's thread see it");
        assert!(READS_ONLY_HELD.contains(&SAVE) && VM_HELD.contains(&SAVE), "and neither saves it");
        assert_eq!(reads_only_refused(SAVE), SAVE_READS_ONLY_REFUSED);
        assert!(SAVE_READS_ONLY_REFUSED.contains("`wiki_asset_read`"));
        assert!(IMAGE_RESULT_TOOLS.contains(&READ) && !IMAGE_RESULT_TOOLS.contains(&SAVE));
        assert!(waits_long(SAVE, &json!({})) && long_poll(SAVE, &json!({})) && !waits_long(READ, &json!({})));
        let (listed_now, unlisted) = split(held_to(all_registered(), &WORKER), &WORKER);
        for (query, name) in [("see a wiki picture", READ), ("save a wiki picture to folder", SAVE)] {
            let answer = find(&unlisted, &listed_now, query, None);
            let names: Vec<&str> = answer["matches"].as_array().unwrap().iter().filter_map(|one| one["name"].as_str()).collect();
            assert!(names.contains(&name), "`{query}` finds {names:?}");
        }
    }

    /// The hints a thread is told beside a command's own words: each said
    /// whole, its command's first paragraph uncut before it, within
    /// [`TOOL_DESCRIPTION_CHARS`], in Pill's own words.
    #[test]
    fn each_thread_hint_is_said_whole_after_its_commands_words_uncut() {
        let all = offered(None);
        for (command, hint) in [("deliverable.pin", DELIVERABLE_PIN_HINT), ("deliverable.register", DELIVERABLE_REGISTER_HINT), ("notice.post", PERSON_HINT), ("ask.raise", PERSON_HINT)] {
            assert_eq!(thread_hint(command), Some(hint), "{command}");
            let (tool, _) = all.iter().find(|(_, of)| *of == command).unwrap_or_else(|| panic!("{command} is offered"));
            let spec = registry().into_iter().find(|spec| spec.name == command).expect("a command");
            let own = first_paragraph(spec.description);
            assert_eq!(tool.description, format!("{own} {hint}"), "{command}: its own words whole, then the hint");
            assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS && !tool.description.contains('\n') && !tool.description.contains('…'), "{command}: {}", tool.description);
        }
        let register = &all.iter().find(|(_, of)| *of == "deliverable.register").unwrap().0.description;
        assert!(register.contains("`deliverable_pin`") && register.contains("inline"), "{register}");
        for command in ["notice.post", "ask.raise"] {
            let said = &all.iter().find(|(_, of)| *of == command).unwrap().0.description;
            assert!(said.ends_with(PERSON_HINT) && said.contains("reader's depth"), "{command}: {said}");
        }
        let notice = &all.iter().find(|(_, of)| *of == "notice.post").unwrap().0.description;
        assert!(notice.contains("`supersedes`") && notice.contains("documents") && !notice.contains("docs"), "{notice}");
    }

    /// Usage, what threads spent and its prices (`usage_dashboard`,
    /// `usage_thread`, `usage_settings`) are a worker's and a writer's
    /// reads, deferred (in no core list), found with `tool_find`, kept by
    /// a thread that only reads; never a contact's. Changing them
    /// (`usage_set_settings`) stays the owner's: no worker's, writer's or
    /// Hive's (ask_01MAA0Z0XNARZZETKACVMH992Y).
    #[test]
    fn usage_reads_are_a_workers_and_deferred_and_its_settings_stay_the_owners() {
        let reads = ["usage_dashboard", "usage_settings", "usage_thread"];
        let writer = AssistantCaller::Worker { drafts_outward: true };
        let contact = AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into());
        for name in reads {
            assert!(WORKER_TOOLS.contains(&name), "`{name}` is a worker's");
            assert!(!READS_ONLY_HELD.contains(&name), "`{name}` stays a reader's");
            for caller in [WORKER, writer.clone(), AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
                assert!(allowed(name, &caller), "`{name}`: {caller:?}");
                assert!(!listed(name, &caller), "`{name}` is deferred, in no core list: {caller:?}");
            }
            assert!(!allowed(name, &contact) && !listed(name, &contact), "`{name}`: a contact");
        }
        let set = "usage_set_settings";
        assert!(!WORKER_TOOLS.contains(&set) && HIVE_EXCLUDED.contains(&set));
        for caller in [WORKER, writer.clone(), AssistantCaller::Hive, contact.clone()] {
            assert!(!allowed(set, &caller) && !listed(set, &caller), "`{set}`: {caller:?}");
        }
        assert!(allowed(set, &AssistantCaller::Owner));
        for caller in [WORKER, writer] {
            let (listed_now, unlisted) = split(held_to(all_registered(), &caller), &caller);
            assert!(!unlisted.iter().any(|tool| tool.name == set), "{caller:?}");
            let found = |query: &str, family: Option<&str>| -> Vec<String> {
                let answer = find(&unlisted, &listed_now, query, family);
                answer["matches"].as_array().unwrap().iter().filter(|one| one.get("core").is_none()).map(|one| one["name"].as_str().unwrap().to_owned()).collect()
            };
            let by_words = found("usage settings price book", None);
            assert!(by_words.iter().any(|name| name == "usage_settings"), "{caller:?}: {by_words:?}");
            let by_words = found("what threads spent tokens dollars", None);
            assert!(by_words.iter().any(|name| name == "usage_thread"), "{caller:?}: {by_words:?}");
            let mut family = found("", Some("usage"));
            family.sort_unstable();
            assert_eq!(family, reads, "{caller:?}");
        }
    }

    /// `deliverable_pin` as offered says how it goes with an ask and with
    /// `deliverable_commit`, whole: its own first paragraph, then the hint,
    /// never cut to make room. `ask_raise`'s own hint ([`PERSON_HINT`])
    /// names no `deliverable_pin`.
    #[test]
    fn deliverable_pin_as_offered_ends_with_its_hint_uncut() {
        let (pin, _) = offered(None).into_iter().find(|(tool, _)| tool.name == "deliverable_pin").expect("deliverable_pin is offered");
        assert!(pin.description.ends_with(DELIVERABLE_PIN_HINT) && !pin.description.contains('…'), "{}", pin.description);
        assert!(pin.description.chars().count() <= TOOL_DESCRIPTION_CHARS, "{}", pin.description);
        let (ask, _) = offered(None).into_iter().find(|(tool, _)| tool.name == "ask_raise").expect("ask_raise is offered");
        assert!(!ask.description.contains("deliverable_pin"), "{}", ask.description);
    }

    /// A project's playbooks are wiki pages in `playbooks/`: no caller is
    /// allowed a playbook tool, so none is listed, found or run through
    /// `tool_run`, and no Hive prefix brings one back.
    #[test]
    fn no_caller_is_allowed_a_playbook_tool() {
        assert!(!HIVE_PREFIXES.iter().any(|prefix| prefix.starts_with("playbook")));
        let contact = AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into());
        let names: Vec<String> = offered(None).into_iter().map(|(tool, _)| tool.name).filter(|name| name.starts_with("playbook_")).collect();
        let mut sorted_retired: Vec<&str> = RETIRED_TOOLS.to_vec();
        sorted_retired.sort_unstable();
        let mut sorted_names: Vec<&str> = names.iter().map(String::as_str).collect();
        sorted_names.sort_unstable();
        assert_eq!(sorted_names, sorted_retired, "every playbook tool is retired, and only they");
        for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner, contact] {
            for name in RETIRED_TOOLS {
                assert!(!allowed(name, &caller) && !listed(name, &caller), "{name}: {caller:?}");
            }
            assert!(allowed("wiki_write", &caller) || matches!(caller, AssistantCaller::Contact(_)), "{caller:?} writes its playbooks as wiki pages");
        }
    }

    /// A thread reaching for a retired playbook tool is told where playbooks
    /// are now, by who asks and with only a tool it holds: a project's Hive
    /// or worker the tool that writes them in its wiki (the one that reads
    /// them where it may not write); Home and the owner's assistant, whose
    /// wiki writes reach no project's wiki, to hand it to that project's
    /// Hive; a contact's conversation nothing of playbooks.
    #[test]
    fn a_retired_playbook_tool_points_at_the_wiki_by_who_asks() {
        let every = || offered(None).into_iter().map(|(t, _)| t).chain(read_tools(None).into_iter().map(|(t, _)| t)).chain(hub_tools(None)).collect::<Vec<ToolSpec>>();
        // Every backticked tool name after the one asked (`playbooks/` is a folder, never a tool).
        let named = |said: &str| said.split('`').skip(1).step_by(2).skip(1).filter(|piece| !piece.contains('/')).map(str::to_owned).collect::<Vec<_>>();
        for caller in [AssistantCaller::Hive, WORKER, AssistantCaller::Worker { drafts_outward: true }] {
            let held = held_to(every(), &caller);
            for asked in RETIRED_TOOLS.iter().chain(&["Playbook.Create", "playbook-file"]) {
                let said = not_one_of(asked, &held, &caller);
                assert!(said.starts_with(&format!("`{asked}` is not one of this thread's tools: playbooks are wiki pages in `playbooks/` now (write one with `wiki_write`)")), "{caller:?}: {said}");
                assert_eq!(said.matches("`wiki_write`").count(), 1, "said once: {said}");
            }
        }
        // The Hive is told where a project's rules go too, with only tools it holds.
        let held = held_to(every(), &AssistantCaller::Hive);
        assert!(held.iter().any(|tool| tool.name == "rule_add"));
        let said = not_one_of("playbook_update", &held, &AssistantCaller::Hive);
        assert!(said.contains("`playbooks/`") && said.contains("`rules` page") && said.contains("`rule_add`"), "{said}");
        for piece in named(&said).into_iter().filter(|piece| piece != "rules") {
            assert!(held.iter().any(|tool| tool.name == piece), "the Hive is told of `{piece}`: {said}");
        }
        let bare: Vec<ToolSpec> = held.into_iter().filter(|tool| tool.name != "rule_add").collect();
        let said = not_one_of("playbook_update", &bare, &AssistantCaller::Hive);
        assert!(said.contains("`rules` page") && !said.contains("`rule_add`"), "{said}");
        // A project's seat that may not write the wiki reads it.
        let reader: Vec<ToolSpec> = held_to(every(), &WORKER).into_iter().filter(|tool| tool.name != "wiki_write").collect();
        let said = not_one_of("playbook_create", &reader, &WORKER);
        assert!(said.starts_with("`playbook_create` is not one of this thread's tools: playbooks are wiki pages in `playbooks/` now (read them with `wiki_read`)"), "{said}");
        assert!(!said.contains("`wiki_write`"), "{said}");
        // Home and the owner's assistant: hand it to the project's Hive, naming only what they hold.
        for caller in [AssistantCaller::Work, AssistantCaller::Owner] {
            let held = held_to(every(), &caller);
            assert!(held.iter().any(|tool| tool.name == "discussion_create") && held.iter().any(|tool| tool.name == "thread_send"), "{caller:?}");
            for asked in RETIRED_TOOLS {
                let said = not_one_of(asked, &held, &caller);
                assert!(said.starts_with(&format!("`{asked}` is not one of this thread's tools: playbooks are a project's wiki pages in `playbooks/` now: hand it to that project's Hive (with `discussion_create` or `thread_send`)")), "{caller:?}: {said}");
                assert!(!said.contains("`wiki_write`"), "{caller:?}: {said}");
                for piece in named(&said) {
                    assert!(held.iter().any(|tool| tool.name == piece), "{caller:?} is told of `{piece}`: {said}");
                }
            }
            let bare: Vec<ToolSpec> = held.iter().filter(|tool| !["discussion_create", "thread_send"].contains(&tool.name.as_str())).cloned().collect();
            let said = not_one_of("playbook_file", &bare, &caller);
            assert!(said.starts_with("`playbook_file` is not one of this thread's tools: playbooks are a project's wiki pages in `playbooks/` now: hand it to that project's Hive"), "{said}");
            assert!(!said.contains("discussion_create") && !said.contains("thread_send"), "{said}");
        }
        // A contact's conversation: no project's playbooks, and only tools it holds.
        let contact = AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into());
        let held = held_to(every(), &contact);
        for asked in RETIRED_TOOLS {
            let said = not_one_of(asked, &held, &contact);
            assert!(!said.contains("playbooks are") && !said.contains("hand it to"), "{said}");
            for piece in named(&said) {
                assert!(held.iter().any(|tool| tool.name == piece), "a contact is told of `{piece}`: {said}");
            }
        }
    }

    /// The tiers of a project's threads: a worker's allowlist, every name
    /// in it a tool; the Hive's a superset with orchestration and none of
    /// the workspace's setup.
    #[test]
    fn a_projects_threads_have_the_tools_of_their_tier() {
        let all: Vec<ToolSpec> = offered(None).into_iter().map(|(t, _)| t).chain(read_tools(None).into_iter().map(|(t, _)| t)).chain(hub_tools(None)).collect();
        let names: HashSet<&str> = all.iter().map(|t| t.name.as_str()).collect();
        for name in WORKER_TOOLS.iter().chain(HIVE_TOOLS) {
            assert!(names.contains(name), "`{name}` is named for a tier and is no tool");
        }
        for name in &names {
            if allowed(name, &WORKER) {
                assert!(allowed(name, &AssistantCaller::Hive), "{name}: the Hive has every worker's tool");
                assert!(allowed(name, &AssistantCaller::Work), "{name}: Home has every worker's tool");
            }
            if allowed(name, &AssistantCaller::Hive) && !HIVE_ONLY_TOOLS.contains(name) {
                assert!(allowed(name, &AssistantCaller::Owner), "{name}");
                assert!(!name.starts_with("assistant_") || A2A_TOOLS.contains(name), "{name}: the Assistant's management is the owner's");
            }
        }
        for never in ["item_rank", "item_move", "board_task_assign", "project_create", "role_create", "playbook_create", "outcome_propose", "node_pair", "account_add", "project_set_description", "thread_remove", "thread_unarchive", "thread_edit", "thread_cua_stop", "project_set_folder_access", "node_set_folder_access", "workspace_set_folder_access"] {
            assert!(!allowed(never, &WORKER), "{never} is not a worker's");
        }
        // More folders for itself, always asked of the member: every tier's.
        assert!(allowed("thread_allow_paths", &WORKER) && allowed("thread_allow_paths", &AssistantCaller::Hive));
        // Which folders threads reach on machines is no project thread's to
        // change: Home's and the owner's assistant's to ask for alone.
        assert!(!allowed("project_set_folder_access", &AssistantCaller::Hive) && allowed("project_set_folder_access", &AssistantCaller::Owner));
        // A worker starts, tells, steers, stops, hands off, renames, links
        // and settles its own helpers, reorders and empties their queues,
        // and sets and cancels their wakes; the record holds each to itself
        // and the threads it started (`#5942`), and an item's wake to its
        // own project's items.
        for wanted in ["thread_create", "thread_send", "thread_send_attached", "thread_steer", "thread_interrupt", "thread_archive", "thread_handoff", "thread_compact", "thread_move", "thread_rename", "thread_link", "thread_set_target", "thread_set_vm_network", "thread_queued_edit", "thread_queued_move", "thread_queued_cancel", "wake_set", "wake_cancel"] {
            assert!(allowed(wanted, &WORKER) && allowed(wanted, &AssistantCaller::Worker { drafts_outward: true }), "{wanted} is a worker's");
            assert!(allowed(wanted, &AssistantCaller::Hive), "{wanted} stays the Hive's too");
        }
        for never in ["node_pair", "workspace_rename", "account_add", "api_provider_set_model", "dictation_set_cleanup", "device_revoke", "provider_add", "plugin_install", "compartment_create", "git_account_add", "connection_sign_in", "connection_remove", "contact_add", "harness_set", "model_add", "assistant_contact_approve"] {
            assert!(!allowed(never, &AssistantCaller::Hive), "{never} is not the Hive's");
            assert!(allowed(never, &AssistantCaller::Work) || never.starts_with("assistant_"), "{never} stays Home's");
        }
        assert!(allowed("assistant_a2a_send", &WORKER) && !allowed("assistant_a2a_reply", &WORKER));
        // Every tier draws pictures (`render_image`): a worker, a writer and the Hive.
        assert!(allowed(RENDER_IMAGE, &WORKER) && allowed(RENDER_IMAGE, &AssistantCaller::Hive) && allowed(RENDER_IMAGE, &AssistantCaller::Worker { drafts_outward: true }));
        // A worker lists and takes back its own watches and schedules.
        for wanted in ["board_watch", "board_unwatch", "board_watches", "board_schedule", "board_schedule_cancel", "board_schedules"] {
            assert!(allowed(wanted, &WORKER), "{wanted} is a worker's");
        }
        assert!(!allowed("source_rescan", &WORKER), "a member's Memory setting");
        // A worker whose role writes outside sends on a channel; no more.
        let writer = AssistantCaller::Worker { drafts_outward: true };
        for name in OUTWARD_TOOLS {
            assert!(allowed(name, &writer) && !allowed(name, &WORKER), "{name}");
        }
        for name in &names {
            assert_eq!(allowed(name, &writer), allowed(name, &WORKER) || OUTWARD_TOOLS.contains(name), "{name}");
        }
        assert!(allowed("thread_create", &writer) && !allowed("channel_add", &writer) && allowed("discussion_create", &writer));
        // HM-10: a worker tells another project's Hive what bears on it by
        // opening a discussion there, deferred (in no worker's core list)
        // and held from a thread that only reads; describing a project is
        // its own Hive's alone, never Home's nor the owner's assistant's.
        assert!(allowed("discussion_create", &WORKER) && !listed("discussion_create", &WORKER) && !listed("discussion_create", &AssistantCaller::Hive));
        assert!(READS_ONLY_HELD.contains(&"discussion_create") && reads_only_refused("discussion_create").contains("\"read_only\"") && reads_only_refused("deliverable_pin") == READS_ONLY_REFUSED);
        assert!(allowed("project_set_description", &AssistantCaller::Hive) && !listed("project_set_description", &AssistantCaller::Hive));
        for caller in [WORKER, writer.clone(), AssistantCaller::Work, AssistantCaller::Owner] {
            assert!(!allowed("project_set_description", &caller), "{caller:?}");
        }
        // The owner's own say on asks and notices: his assistant's alone,
        // though `ask_` is a Hive prefix and Home has every other tool.
        for name in OWNER_ONLY_TOOLS {
            assert!(names.contains(name), "`{name}` is no tool");
            assert!(allowed(name, &AssistantCaller::Owner), "{name} is the owner's");
            for caller in [AssistantCaller::Work, AssistantCaller::Hive, WORKER, writer.clone(), AssistantCaller::Contact((pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap()).into())] {
                assert!(!allowed(name, &caller) && !listed(name, &caller), "{name} is offered to {caller:?}");
            }
        }
        // Under the Hive's prefixes, still the owner's.
        for name in HIVE_EXCLUDED {
            assert!(names.contains(name), "`{name}` is no tool");
            assert!(!allowed(name, &AssistantCaller::Hive), "{name} is not the Hive's");
        }
        // The member's messages in a thread it sees are the Hive's to read
        // (the read itself keeps sight, sealed walls and Memory's floor).
        assert!(allowed("thread_member_messages", &AssistantCaller::Hive) && !HIVE_EXCLUDED.contains(&"thread_member_messages"));
        assert!(allowed("project_set_target", &AssistantCaller::Hive) && allowed("usage_dashboard", &AssistantCaller::Hive));
        // The Hive uploads a picture for its project's icon; a worker does not.
        assert!(allowed("picture_upload", &AssistantCaller::Hive) && allowed("project_set_icon", &AssistantCaller::Hive));
        assert!(!allowed("picture_upload", &WORKER) && !allowed("picture_upload", &AssistantCaller::Worker { drafts_outward: true }));
        // The Hive registers, updates and tests its project's connections;
        // a worker reads them and uses them, and registers none.
        for name in ["connection_make", "connection_update", "connection_test"] {
            assert!(allowed(name, &AssistantCaller::Hive) && !allowed(name, &WORKER), "{name}");
        }
    }

    #[test]
    fn a_refusal_reads_as_its_reason_and_then_the_whole_of_it() {
        let text = refusal(&Rejected::invalid("an item has a title"));
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("an item has a title"));
        let whole: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert!(whole.is_object(), "{whole}");
    }

    /// A list changed back to one sent before (A, then B, then A) goes
    /// under a new name, so its order's id is not the first A's, which the
    /// node noted as done; the same list asked for again keeps its name and
    /// its order its id; each thread is named on its own; and a hub started
    /// again never gives a name it gave before.
    #[test]
    fn a_list_changed_back_goes_under_a_new_name_and_the_same_list_keeps_its_own() {
        let thread: ThreadId = "thr_00000000000000000000000001".parse().unwrap();
        let other: ThreadId = "thr_00000000000000000000000002".parse().unwrap();
        let generations = Generations::new();
        let none = || None;
        let first_a = generations.name(&thread, "aaaa", none);
        assert!(first_a.starts_with("aaaa."), "{first_a}");
        assert_eq!(generations.name(&thread, "aaaa", none), first_a, "the same list keeps its name");
        let b = generations.name(&thread, "bbbb", none);
        assert_ne!(b, first_a);
        let second_a = generations.name(&thread, "aaaa", none);
        assert_ne!(second_a, first_a, "A after B is not the first A's order");
        assert_ne!(second_a, b);
        assert_ne!(tools_order_id(&thread, &second_a), tools_order_id(&thread, &first_a));
        assert_eq!(generations.name(&thread, "aaaa", none), second_a, "asked again: the same order, the same id");
        // Another thread on the same list has a name of its own, and does
        // not move this thread's.
        let others = generations.name(&other, "aaaa", none);
        assert_eq!(generations.name(&thread, "aaaa", none), second_a);
        assert_eq!(generations.name(&other, "aaaa", none), others);
        // After a restart, a node said to hold this list keeps its name:
        // nothing is sent again. A bare digest from an older hub is not
        // kept: the list goes once more, under a new generation.
        let again = Generations::new();
        assert_eq!(again.name(&thread, "aaaa", || Some(second_a.clone())), second_a);
        let unbare = again.name(&other, "aaaa", || Some("aaaa".into()));
        assert_ne!(unbare, "aaaa", "a bare digest is never kept");
        assert!(unbare.starts_with("aaaa."), "{unbare}");
        assert!(![&first_a, &b, &second_a, &others].contains(&&unbare), "{unbare}");
        // Then changed and changed back: a name not given before the
        // restart, nor after it.
        let b_after = again.name(&thread, "bbbb", none);
        let a_after = again.name(&thread, "aaaa", none);
        assert!(![&first_a, &b, &second_a, &others, &b_after, &unbare].contains(&&a_after), "{a_after}");
        // A node said to hold another list, or nothing: a new name.
        let fresh = Generations::new();
        let named = fresh.name(&thread, "aaaa", || Some(b.clone()));
        assert!(![&first_a, &b, &second_a].contains(&&named), "{named}");
        assert!(named.starts_with("aaaa."), "{named}");
        let unheld = fresh.name(&other, "aaaa", none);
        assert!(![&others, &named].contains(&&unheld), "{unheld}");
        // The runner reads the node's answer by what follows the thread in
        // the id, and keeps that as what the node holds.
        let id = tools_order_id(&thread, &second_a);
        let mut parts = id.splitn(3, ':');
        assert_eq!((parts.next(), parts.next(), parts.next()), (Some("tools"), Some(thread.as_str()), Some(second_a.as_str())));
    }

    /// Looking a thread's name up names nothing: no name before its first
    /// order, the order's own after it, none once its list changed (until
    /// that list is ordered), and after a restart the name its node holds
    /// when that is for this list.
    #[test]
    fn a_name_looked_up_is_the_orders_and_names_nothing() {
        let thread: ThreadId = "thr_00000000000000000000000001".parse().unwrap();
        let none = || None;
        let generations = Generations::new();
        assert_eq!(generations.peek(&thread, "aaaa", none), None, "no order yet: the bare digest is the name");
        assert_eq!(generations.peek(&thread, "aaaa", none), None, "and looking named nothing");
        let a = generations.name(&thread, "aaaa", none);
        assert_eq!(generations.peek(&thread, "aaaa", none).as_deref(), Some(a.as_str()), "the order's own name");
        assert_eq!(generations.peek(&thread, "bbbb", none), None, "a changed list has no name until it is ordered");
        let b = generations.name(&thread, "bbbb", none);
        assert_eq!(generations.peek(&thread, "bbbb", none).as_deref(), Some(b.as_str()));
        assert_eq!(generations.peek(&thread, "aaaa", none), None, "A again is not the first A's name");
        // After a restart: what the node holds, for this list alone, and
        // the order that follows goes under it.
        let again = Generations::new();
        assert_eq!(again.peek(&thread, "bbbb", || Some(b.clone())).as_deref(), Some(b.as_str()));
        assert_eq!(again.peek(&thread, "aaaa", || Some(b.clone())), None);
        assert_eq!(again.name(&thread, "bbbb", || Some(b.clone())), b);
        assert_eq!(digest_in(&b), Some("bbbb"));
        assert_eq!(digest_in("bbbb"), None, "a bare digest, as an older hub named it");
    }

    /// After a restart, a name the node holds is kept only when it is a
    /// generation of the thread's list (`{digest}.{run}.{n}`). A bare
    /// digest, as a hub from before generations named it, is never kept:
    /// looking it up gives no name, and naming gives a new generation, so
    /// the list goes once more. Nor is a name with an empty part, or one
    /// for another list.
    #[test]
    fn only_a_generation_of_the_list_is_kept_after_a_restart() {
        let thread: ThreadId = "thr_00000000000000000000000001".parse().unwrap();
        let none = || None;
        let before = Generations::new();
        let held = before.name(&thread, "aaaa", none);
        assert_eq!(digest_in(&held), Some("aaaa"), "{held}");
        // A generation of this list: kept, looked up and named alike.
        let again = Generations::new();
        assert_eq!(again.peek(&thread, "aaaa", || Some(held.clone())).as_deref(), Some(held.as_str()));
        assert_eq!(again.name(&thread, "aaaa", || Some(held.clone())), held, "nothing sent again");
        assert_eq!(again.peek(&thread, "aaaa", none).as_deref(), Some(held.as_str()), "and named this run");
        // A bare digest: no name looked up, and a new generation named,
        // never the bare digest.
        for not_kept in ["aaaa", "aaaa.", "aaaa..", "aaaa.run.", "aaaa..1", ".run.1", "aaaa.run.x", "aaaa.run.1.2"] {
            let fresh = Generations::new();
            assert_eq!(digest_in(not_kept), None, "{not_kept}");
            assert_eq!(fresh.peek(&thread, "aaaa", || Some(not_kept.into())), None, "{not_kept}");
            let named = fresh.name(&thread, "aaaa", || Some(not_kept.into()));
            assert_ne!(named, not_kept);
            assert_ne!(named, held);
            assert_eq!(digest_in(&named), Some("aaaa"), "{named}");
            assert_eq!(fresh.peek(&thread, "aaaa", || Some(not_kept.into())).as_deref(), Some(named.as_str()));
        }
        // A generation of another list, the bare digest a prefix of it or
        // not: a new name.
        for other in ["bbbb.run.1", "aaaab.run.1", "aaa.run.1"] {
            let fresh = Generations::new();
            assert_eq!(fresh.peek(&thread, "aaaa", || Some(other.into())), None, "{other}");
            let named = fresh.name(&thread, "aaaa", || Some(other.into()));
            assert!(named.starts_with("aaaa.") && named != other, "{named}");
        }
        // A held generation adopted, then spent: never taken up again, and
        // a bare digest named afresh, then spent, is not either.
        let spent = Generations::new();
        assert_eq!(spent.name(&thread, "aaaa", || Some(held.clone())), held);
        spent.spend(&thread, &held);
        assert_eq!(spent.peek(&thread, "aaaa", || Some(held.clone())), None);
        let renamed = spent.name(&thread, "aaaa", || Some(held.clone()));
        assert_ne!(renamed, held);
        let bare = Generations::new();
        let first = bare.name(&thread, "aaaa", || Some("aaaa".into()));
        bare.spend(&thread, &first);
        let second = bare.name(&thread, "aaaa", || Some("aaaa".into()));
        assert!(![first.as_str(), "aaaa"].contains(&second.as_str()), "{second}");
    }

    /// A name the node did not take is never given again: the same list
    /// goes under a new generation (never the failed order's id, which the
    /// node answers from its note), looking it up gives no name, and the
    /// name the node was last said to hold is not taken up in its place. A
    /// failure answered for an older name leaves the newer one as it is.
    #[test]
    fn a_name_not_taken_is_never_given_again() {
        let thread: ThreadId = "thr_00000000000000000000000001".parse().unwrap();
        let other: ThreadId = "thr_00000000000000000000000002".parse().unwrap();
        let none = || None;
        let generations = Generations::new();
        let failed = generations.name(&thread, "aaaa", none);
        let others = generations.name(&other, "aaaa", none);
        generations.spend(&thread, &failed);
        assert_eq!(generations.peek(&thread, "aaaa", none), None, "a spent name is not looked up");
        let retry = generations.name(&thread, "aaaa", none);
        assert_ne!(retry, failed, "the same list again: a new generation");
        assert!(retry.starts_with("aaaa."), "{retry}");
        assert_ne!(tools_order_id(&thread, &retry), tools_order_id(&thread, &failed));
        assert_eq!(generations.name(&thread, "aaaa", none), retry, "the retry is kept like any name");
        assert_eq!(generations.peek(&thread, "aaaa", none).as_deref(), Some(retry.as_str()));
        assert_eq!(generations.name(&other, "aaaa", none), others, "another thread's name is its own");
        // A late answer for the failed name, or for one never given, moves
        // nothing.
        generations.spend(&thread, &failed);
        generations.spend(&thread, "aaaa.0000000000000000.99");
        assert_eq!(generations.name(&thread, "aaaa", none), retry);
        // A newer list named before the failure is answered keeps its name.
        let b = generations.name(&thread, "bbbb", none);
        generations.spend(&thread, &retry);
        assert_eq!(generations.name(&thread, "bbbb", none), b, "a failure for an older name");
        // After a restart: a held name the thread took up, then spent, is
        // not taken up again in place of a new one.
        let again = Generations::new();
        assert_eq!(again.name(&thread, "bbbb", || Some(b.clone())), b);
        again.spend(&thread, &b);
        let renamed = again.name(&thread, "bbbb", || Some(b.clone()));
        assert_ne!(renamed, b, "never the spent name, held or not");
        assert_eq!(again.peek(&thread, "bbbb", || Some(b.clone())).as_deref(), Some(renamed.as_str()));
        // A thread never named: nothing to spend. A late failure for a name
        // an earlier run gave never keeps the name its node holds from
        // being taken up.
        let fresh = Generations::new();
        fresh.spend(&thread, &failed);
        assert_eq!(fresh.peek(&thread, "aaaa", none), None);
        assert_eq!(fresh.peek(&thread, "aaaa", || Some(retry.clone())).as_deref(), Some(retry.as_str()), "held, after a late failure");
        assert_eq!(fresh.name(&thread, "aaaa", || Some(retry.clone())), retry);
    }

    // -------------------------------------------------------- the tiered surface

    fn every() -> Vec<ToolSpec> {
        offered(None).into_iter().map(|(tool, _)| tool).chain(read_tools(None).into_iter().map(|(tool, _)| tool)).collect()
    }

    /// Every tool the hub serves, from all four of the sources [`Tools::new`]
    /// lists: its commands, its reads, its own (`consult_model`) and the
    /// sandbox's reads (`sandbox_preview`).
    fn all_registered() -> Vec<ToolSpec> {
        let mut all = every();
        all.extend(hub_tools(None));
        all.extend(sandbox_read_tools().into_iter().map(|(tool, _)| tool));
        all
    }

    fn callers() -> Vec<AssistantCaller> {
        vec![
            WORKER,
            AssistantCaller::Worker { drafts_outward: true },
            AssistantCaller::Hive,
            AssistantCaller::Work,
            AssistantCaller::Owner,
            AssistantCaller::Contact((pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap()).into()),
        ]
    }

    fn frame(tool: &str, arguments: Value) -> ToolCallFrame {
        ToolCallFrame { call: "c1".into(), thread: ThreadId::parse("thr_01JD0000000000000000000009").unwrap(), tool: tool.into(), arguments, at: 0 }
    }

    /// Whether a name is a tool of the hub's, as [`Tools::known_tool`] says
    /// it for the hub's whole list.
    fn known(name: &str) -> bool {
        META_TOOLS.contains(&name) || all_registered().iter().any(|tool| tool.name == name)
    }

    /// Whether a name is a read that changes nothing, as the hub's
    /// `stoppable` says it for the hub's whole list.
    fn reads(name: &str) -> bool {
        read_tools(None).iter().chain(sandbox_read_tools().iter()).any(|(tool, read)| tool.name == name && !pill_proto::reads::READS_THAT_WRITE.contains(read))
    }

    /// A call unwrapped for a node of today's, which reads every shape.
    fn unwrap_call(tool: &str, arguments: Value) -> (ToolCallFrame, Via) {
        unwrapped(frame(tool, arguments), &known, &reads, NodeReads::EveryShape)
    }

    /// A call unwrapped for a node from before Hill-Climb Wave 5A-Node,
    /// which reads only the canonical shape.
    fn unwrap_for_old_node(tool: &str, arguments: Value) -> (ToolCallFrame, Via) {
        unwrapped(frame(tool, arguments), &known, &reads, NodeReads::Canonical)
    }

    /// A `tool_run` call is the call of the tool it names, with its `args`,
    /// under the same call: what may stop it, what is kept and what is
    /// recorded are that tool's. One with no name, or `args` that are no
    /// object, is said to be wrong; any other call is as it came.
    #[test]
    fn a_tool_run_call_is_the_call_of_the_tool_it_names() {
        let (inner, via) = unwrap_call(TOOL_RUN, json!({ "name": " board_read ", "args": { "wait": 30 } }));
        assert_eq!((inner.tool.as_str(), &inner.arguments, &via, inner.call.as_str()), ("board_read", &json!({ "wait": 30 }), &Via::ToolRun, "c1"));
        // No args: `{}`.
        assert_eq!(unwrap_call(TOOL_RUN, json!({ "name": "wiki_index" })).0.arguments, json!({}));
        assert_eq!(unwrap_call(TOOL_RUN, json!({ "name": "wiki_index", "args": null })).0.arguments, json!({}));
        // Args as JSON text are refused, never parsed: the node waits for
        // and sends again what the hub runs, and reads only an object.
        let (_, via) = unwrap_call(TOOL_RUN, json!({ "name": "board_task_claim", "args": "{\"ready\":\"x/\",\"wait\":120}" }));
        assert_eq!(via, Via::BadToolRun("`tool_run`'s `args` for `board_task_claim` must be a JSON object, not a JSON string: send the arguments themselves".into()));
        for wrong in [json!({}), json!({ "name": "" }), json!({ "name": 3 }), json!({ "name": "wiki_read", "args": [1] }), json!({ "name": "wiki_read", "args": "not json" }), json!({ "name": "wiki_read", "args": "" })] {
            let (same, via) = unwrap_call(TOOL_RUN, wrong.clone());
            assert!(matches!(via, Via::BadToolRun(_)), "{wrong}");
            assert_eq!(same.tool, TOOL_RUN);
        }
        // The tool named under a key that is no `name` is shown in the
        // call's shape, and never run.
        for (wrong, keys, tool) in [
            (json!({ "tool": "wiki_write", "input_file": "page.json" }), "`input_file`, `tool`", "wiki_write"),
            (json!({ "Name": "record_rows", "Arguments": { "collection": "items" } }), "`Arguments`, `Name`", "record_rows"),
            (json!({ "tool": "no_such_tool", "input": {} }), "`input`, `tool`", "<tool>"),
        ] {
            let (same, via) = unwrap_call(TOOL_RUN, wrong.clone());
            assert_eq!((same.tool.as_str(), &same.arguments), (TOOL_RUN, &wrong));
            assert_eq!(via, Via::BadToolRun(format!("`tool_run` needs `name`, the tool's name (`tool_find` finds it), and its `args`; got keys {keys}: {}", run_shape(Some(tool)))));
        }
        // Run by its own name: as it came.
        let (same, via) = unwrap_call("board_read", json!({ "wait": 5 }));
        assert_eq!((same.tool.as_str(), via), ("board_read", Via::Direct));
    }

    /// Hill-Climb Wave 5A: what a model sends `tool_run` other than as
    /// taught is read as it meant, never guessed past that.
    #[test]
    fn tool_run_reads_the_shapes_models_send() {
        // Its harness's prefixes on the name, and `.` for `_`.
        for name in ["mcp__pill__wiki_index", "mcp_pill_wiki_index", "pill.wiki_index", "pill:wiki_index", "pill_wiki_index", "wiki.index", "pill.wiki.index"] {
            let (inner, via) = unwrap_call(TOOL_RUN, json!({ "name": name }));
            assert_eq!((inner.tool.as_str(), via), ("wiki_index", Via::ToolRun), "{name}");
        }
        // A tool whose own name starts `pill_` keeps it (`pill_router_connect`
        // is the member's, never a thread's tool: known here as a hub
        // offering every command would know it).
        let with_router = |name: &str| name == "pill_router_connect" || known(name);
        assert_eq!(unwrapped(frame(TOOL_RUN, json!({ "name": "pill_router_connect" })), &with_router, &reads, NodeReads::EveryShape).0.tool, "pill_router_connect");
        assert_eq!(unwrapped(frame(TOOL_RUN, json!({ "name": "mcp__pill__pill_router_connect" })), &with_router, &reads, NodeReads::EveryShape).0.tool, "pill_router_connect");
        assert_eq!(unwrapped(frame(TOOL_RUN, json!({ "name": "pill.router.connect" })), &with_router, &reads, NodeReads::EveryShape).0.tool, "pill_router_connect");
        assert_eq!(unwrapped(frame(TOOL_RUN, json!({ "name": "pill:pill_router_connect" })), &with_router, &reads, NodeReads::EveryShape).0.tool, "pill_router_connect");
        assert_eq!(unwrapped(frame(TOOL_RUN, json!({ "name": "mcp_pill_pill_router_connect" })), &with_router, &reads, NodeReads::EveryShape).0.tool, "pill_router_connect");
        // `arguments` for `args`; `args` first when both are given.
        let (inner, _) = unwrap_call(TOOL_RUN, json!({ "name": "board_read", "arguments": { "channel": "x" } }));
        assert_eq!(inner.arguments, json!({ "channel": "x" }));
        let (inner, _) = unwrap_call(TOOL_RUN, json!({ "name": "board_read", "args": { "channel": "x" }, "arguments": { "channel": "y" } }));
        assert_eq!(inner.arguments, json!({ "channel": "x" }));
        // `tool_run` of `tool_run` (or `pill_call_tool`), at most three deep.
        let (inner, via) = unwrap_call(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_read", "args": { "channel": "x" } } }));
        assert_eq!((inner.tool.as_str(), &inner.arguments, via), ("board_read", &json!({ "channel": "x" }), Via::ToolRun));
        let (inner, via) = unwrap_call("pill_call_tool", json!({ "name": "pill_call_tool", "arguments": { "name": "mcp__pill__tool_run", "args": { "name": "wiki_index" } } }));
        assert_eq!((inner.tool.as_str(), via), ("wiki_index", Via::ToolRun));
        // Antigravity CLI's eager `mcp_pill_` and `pill:` on `tool_run` and
        // on the tool it runs.
        let (inner, via) = unwrap_call("mcp_pill_tool_run", json!({ "name": "pill:board_post", "args": { "channel": "x", "body": "b" } }));
        assert_eq!((inner.tool.as_str(), &inner.arguments, via), ("board_post", &json!({ "channel": "x", "body": "b" }), Via::ToolRun));
        let (inner, via) = unwrap_call("pill:tool_run", json!({ "name": "mcp_pill_board_read", "args": { "wait": 30 } }));
        assert_eq!((inner.tool.as_str(), &inner.arguments, via), ("board_read", &json!({ "wait": 30 }), Via::ToolRun));
        let four = json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "wiki_index" } } } });
        let (same, via) = unwrap_call(TOOL_RUN, four);
        assert!(matches!(&via, Via::BadToolRun(why) if why.contains("at most 3 deep")), "{via:?}");
        assert_eq!(same.tool, TOOL_RUN);
        // `tool_run` of `tool_run` with nothing to run: told the shape.
        let (_, via) = unwrap_call(TOOL_RUN, json!({ "name": TOOL_RUN, "args": {} }));
        assert!(matches!(&via, Via::BadToolRun(why) if why.contains("needs `name`") && why.contains("\"args\"")), "{via:?}");
        // `tool_find` through `tool_run`, or by a harness's name: a `tool_find` call.
        for (tool, arguments) in [
            (TOOL_RUN, json!({ "name": TOOL_FIND, "args": { "query": "wiki" } })),
            (TOOL_RUN, json!({ "name": "pill_search_tools", "args": { "query": "wiki" } })),
            ("pill_search_tools", json!({ "query": "wiki" })),
            ("mcp__pill__tool_find", json!({ "query": "wiki" })),
        ] {
            let (inner, via) = unwrap_call(tool, arguments.clone());
            assert_eq!((inner.tool.as_str(), &inner.arguments, via), (TOOL_FIND, &json!({ "query": "wiki" }), Via::Direct), "{tool} {arguments}");
        }
        // A direct call of any other name is never renamed.
        for name in ["pill_wiki_index", "mcp_pill_wiki_index", "pill:wiki_index"] {
            let (same, via) = unwrap_call(name, json!({}));
            assert_eq!((same.tool.as_str(), via), (name, Via::Direct), "{name}");
        }
    }

    /// For a node from before Hill-Climb Wave 5A-Node (one that does not
    /// say `tool_run_shapes`): a call the node waits on longer than its
    /// default runs through `tool_run` only in the canonical shape, and
    /// `tool_run` of `tool_run` runs only reads; anything else is told the
    /// canonical shape and never run. A node of today's runs every one.
    #[test]
    fn tool_run_holds_back_the_shapes_an_old_node_reads_wrong() {
        let refused = |tool: &str, arguments: Value, wanted: &str| {
            let (same, via) = unwrap_for_old_node(tool, arguments.clone());
            let shape = run_shape(Some(wanted));
            assert!(matches!(&via, Via::BadToolRun(why) if why.contains(&shape) && why.contains("update Pill on that machine")), "{tool} {arguments}: {via:?}");
            assert_eq!((same.tool.as_str(), &same.arguments), (TOOL_RUN, &arguments), "{arguments}: as it came");
            // A node that reads every shape: run.
            let (inner, via) = unwrap_call(tool, arguments.clone());
            assert_eq!((inner.tool.as_str(), via), (wanted, Via::ToolRun), "today's node: {tool} {arguments}");
        };
        let runs = |tool: &str, arguments: Value, wanted: &str| {
            let (inner, via) = unwrap_for_old_node(tool, arguments.clone());
            assert_eq!((inner.tool.as_str(), via), (wanted, Via::ToolRun), "{tool} {arguments}");
            assert_eq!(unwrap_call(tool, arguments.clone()).0, inner, "the same for today's node");
        };
        // Canonical: run, however long it waits.
        runs(TOOL_RUN, json!({ "name": "board_read", "args": { "wait": 30 } }), "board_read");
        runs(TOOL_RUN, json!({ "name": "channel_send", "args": { "text": "hi" } }), "channel_send");
        runs(TOOL_RUN, json!({ "name": "recall_ask", "args": { "question": "q" } }), "recall_ask");
        runs(TOOL_RUN, json!({ "name": "consult_model", "args": { "prompt": "p" } }), "consult_model");
        runs(TOOL_RUN, json!({ "name": "thread_ask_peer", "args": { "wait": 5000 } }), "thread_ask_peer");
        runs(TOOL_RUN, json!({ "name": "board_task_claim", "args": { "ready": "x/", "wait": 60 } }), "board_task_claim");
        runs(TOOL_RUN, json!({ "name": "integration_exec", "args": { "connection": "c", "command": ["x"], "timeout_s": 300 } }), "integration_exec");
        // Any other shape of a call that waits long: refused.
        refused(TOOL_RUN, json!({ "name": "board_read", "arguments": { "channel": "x", "wait": 30 } }), "board_read");
        refused(TOOL_RUN, json!({ "name": "channel_send", "arguments": { "text": "hi" } }), "channel_send");
        refused(TOOL_RUN, json!({ "name": "mcp__pill__channel_send", "args": { "text": "hi" } }), "channel_send");
        refused(TOOL_RUN, json!({ "name": "channel_send\", \"args\": {\"text\": \"hi\"}" }), "channel_send");
        refused(TOOL_RUN, json!({ "name": "recall_ask", "arguments": { "question": "q" } }), "recall_ask");
        refused(TOOL_RUN, json!({ "name": "pill.consult_model", "args": { "prompt": "p" } }), "consult_model");
        refused(TOOL_RUN, json!({ "name": "thread_ask_peer", "arguments": { "wait": 5000 } }), "thread_ask_peer");
        refused(TOOL_RUN, json!({ "name": "thread_ask_peer", "arguments": { "blocking": true } }), "thread_ask_peer");
        refused(TOOL_RUN, json!({ "name": "board_task_claim", "arguments": { "ready": "x/", "wait": 60 } }), "board_task_claim");
        // `integration_exec` waits as long as its `timeout_s`, up to ten minutes.
        refused(TOOL_RUN, json!({ "name": "mcp__pill__integration_exec", "args": { "connection": "c", "command": ["x"], "timeout_s": 300 } }), "integration_exec");
        refused(TOOL_RUN, json!({ "name": "integration_exec", "arguments": { "connection": "c", "command": ["x"] } }), "integration_exec");
        refused(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "integration_exec", "args": { "connection": "c", "command": ["x"] } } }), "integration_exec");
        refused("pill_call_tool", json!({ "name": "board_read", "args": { "wait": 30 } }), "board_read");
        refused(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_read", "args": { "wait": 30 } } }), "board_read");
        // The same tools in calls that do not wait long: run in any shape.
        runs(TOOL_RUN, json!({ "name": "consult_model", "arguments": { "prompt": "p", "blocking": false } }), "consult_model");
        runs(TOOL_RUN, json!({ "name": "mcp__pill__board_task_claim", "arguments": { "seq": 12, "wait": 60 } }), "board_task_claim");
        runs(TOOL_RUN, json!({ "name": "thread_ask_peer", "arguments": { "wait": 5000, "blocking": false } }), "thread_ask_peer");
        runs(TOOL_RUN, json!({ "name": "board_read", "arguments": { "channel": "x", "wait": 0 } }), "board_read");
        // `tool_run` of `tool_run`: reads alone.
        runs(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "wiki_index" } }), "wiki_index");
        runs(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_read", "args": { "channel": "x" } } }), "board_read");
        refused(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_post", "args": { "channel": "x", "body": "b" } } }), "board_post");
        refused("pill_call_tool", json!({ "name": "pill_call_tool", "arguments": { "name": "board_post", "args": { "channel": "x", "body": "b" } } }), "board_post");
        refused(TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "channel_send", "args": { "text": "hi" } } }), "channel_send");
        // A command through one `tool_run`, in any shape the hub reads: run.
        runs(TOOL_RUN, json!({ "name": "mcp__pill__board_post", "arguments": { "channel": "x", "body": "b" } }), "board_post");
    }

    /// A call written into `tool_run`'s `name`: the tool before the first
    /// `"`, its arguments the first JSON value after `"args":` (what follows
    /// let be) when none were given; anything else told the call's shape.
    #[test]
    fn tool_run_reads_a_call_written_into_its_name() {
        let (inner, via) = unwrap_call(TOOL_RUN, json!({ "name": "board_post\", \"args\": {\"channel\": \"waves/active\", \"body\": \"ready\"}}}junk" }));
        assert_eq!((inner.tool.as_str(), &inner.arguments, via), ("board_post", &json!({ "channel": "waves/active", "body": "ready" }), Via::ToolRun));
        let (inner, _) = unwrap_call(TOOL_RUN, json!({ "name": "mcp__pill__wiki_read\",\"arguments\":{\"slug\":\"rules\"}" }));
        assert_eq!((inner.tool.as_str(), &inner.arguments), ("wiki_read", &json!({ "slug": "rules" })));
        // Given `args` win over what the name says.
        let (inner, _) = unwrap_call(TOOL_RUN, json!({ "name": "wiki_read\", \"args\": {\"slug\": \"a\"}", "args": { "slug": "b" } }));
        assert_eq!(inner.arguments, json!({ "slug": "b" }));
        // No tool before the quote, no `args` after it, or none that read:
        // the shape of the call.
        for name in ["no_such_tool\", \"args\": {}", "wiki_read\"", "wiki_read\", \"args\": [1]", "wiki_read\", \"args\": {broken", "\"wiki_read\""] {
            let (same, via) = unwrap_call(TOOL_RUN, json!({ "name": name }));
            assert!(matches!(&via, Via::BadToolRun(why) if why.contains("the tool's name alone") && why.contains("\"args\": {...}")), "{name}: {via:?}");
            assert_eq!(same.tool, TOOL_RUN);
        }
        let (_, via) = unwrap_call(TOOL_RUN, json!({ "name": "wiki_read\"" }));
        assert!(matches!(&via, Via::BadToolRun(why) if why.contains("{\"name\": \"wiki_read\"")), "names the tool it read: {via:?}");
        // Run #5: written with `'`, its arguments in JSON or with `'` too.
        let (inner, via) = unwrap_call(TOOL_RUN, json!({ "name": "record_rows','arguments':{'collection':'items','id':'itm_01M9NW317WM9M8AXWTN3302BMH'}}" }));
        assert_eq!((inner.tool.as_str(), &inner.arguments, via), ("record_rows", &json!({ "collection": "items", "id": "itm_01M9NW317WM9M8AXWTN3302BMH" }), Via::ToolRun));
        let (inner, _) = unwrap_call(TOOL_RUN, json!({ "name": "record_rows', 'args': {\"collection\": \"items\"}" }));
        assert_eq!((inner.tool.as_str(), &inner.arguments), ("record_rows", &json!({ "collection": "items" })));
        let (_, via) = unwrap_call(TOOL_RUN, json!({ "name": "record_rows','arguments':'items'" }));
        assert!(matches!(&via, Via::BadToolRun(why) if why.contains("{\"name\": \"record_rows\"")), "{via:?}");
    }

    /// Every tool the hub serves is one the node reads `tool_run` calls
    /// against ([`pill_proto::tool_run::served`]), so the node, listed only
    /// some of them, reads a call's name as the hub does.
    #[test]
    fn the_node_knows_every_tool_the_hub_serves() {
        let missing: Vec<String> = all_registered().into_iter().map(|tool| tool.name).filter(|name| !pill_proto::tool_run::served(name)).collect();
        assert!(missing.is_empty(), "add to pill_proto::tool_run::HUB_OWN_TOOLS: {missing:?}");
        for meta in META_TOOLS {
            assert!(pill_proto::tool_run::served(meta));
        }
    }

    /// Hill-Climb Wave 5A-Node: the hub runs a `tool_run` call, in any
    /// shape, as the tool the node reads it running (`node::tools::runs`,
    /// [`pill_proto::tool_run::unwrap`] against
    /// [`pill_proto::tool_run::served`]): the same tool and arguments, or
    /// refused by both.
    #[test]
    fn the_hub_runs_what_the_node_reads_a_call_running() {
        let calls = [
            (TOOL_RUN, json!({ "name": "board_read", "args": { "wait": 30 } })),
            (TOOL_RUN, json!({ "name": "board_read", "arguments": { "channel": "x", "wait": 30 } })),
            (TOOL_RUN, json!({ "name": "mcp__pill__channel_send", "args": { "text": "hi" } })),
            (TOOL_RUN, json!({ "name": "pill.consult_model", "arguments": { "prompt": "p" } })),
            (TOOL_RUN, json!({ "name": "mcp__pill__integration_exec", "arguments": { "connection": "c", "command": ["x"] } })),
            (TOOL_RUN, json!({ "name": "recall.ask", "arguments": { "question": "q" } })),
            ("pill_call_tool", json!({ "name": "board_task_claim", "args": { "ready": "x/", "wait": 60 } })),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_post", "args": { "channel": "x", "body": "b" } } })),
            ("call_tool", json!({ "name": "pill_call_tool", "arguments": { "name": "mcp__pill__tool_run", "args": { "name": "item_file", "args": { "idempotency_key": "k" } } } })),
            (TOOL_RUN, json!({ "name": "thread_ask_peer\", \"args\": {\"wait\": 5000}" })),
            (TOOL_RUN, json!({ "name": "record_rows','arguments':{'collection':'items'}}" })),
            (TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "wiki_index" } } } })),
            (TOOL_RUN, json!({ "name": "wiki_read", "args": "{}" })),
            (TOOL_RUN, json!({ "name": "pill_search_tools", "args": { "query": "q" } })),
            // Antigravity CLI's eager `mcp_pill_`, and `pill:`, on the tool
            // run and on `tool_run` itself.
            (TOOL_RUN, json!({ "name": "mcp_pill_board_read", "args": { "wait": 30 } })),
            (TOOL_RUN, json!({ "name": "pill:board_read", "arguments": { "channel": "x", "wait": 30 } })),
            ("mcp_pill_tool_run", json!({ "name": "pill:board_post", "args": { "channel": "x", "body": "b" } })),
            ("pill:tool_run", json!({ "name": "mcp_pill_board_task_claim", "args": { "ready": "x/", "wait": 60 } })),
            ("mcp_pill_call_tool", json!({ "name": "pill:tool_run", "args": { "name": "mcp_pill_wiki_index" } })),
            (TOOL_RUN, json!({ "name": "mcp_pill_cua_click" })),
            (TOOL_RUN, json!({})),
            (TOOL_RUN, json!({ "tool": "wiki_write", "input_file": "page.json" })),
            (TOOL_RUN, json!({ "Name": "record_rows", "Arguments": { "collection": "items" } })),
            ("board_read", json!({ "wait": 5 })),
            ("pill_search_tools", json!({ "query": "q" })),
            ("mcp_pill_board_read", json!({ "wait": 5 })),
            ("pill:search_tools", json!({ "query": "q" })),
        ];
        for (tool, arguments) in calls {
            let node = pill_proto::tool_run::unwrap(tool, &arguments, &pill_proto::tool_run::served);
            let (hub, via) = unwrap_call(tool, arguments.clone());
            assert_eq!((hub.tool.as_str(), &hub.arguments), (node.tool.as_ref(), node.arguments.as_ref()), "{tool} {arguments}");
            match (&via, &node.shape) {
                (Via::BadToolRun(hub), Shape::Refused(node)) => assert_eq!(hub, node),
                (Via::ToolRun, Shape::ToolRun { .. }) | (Via::Direct, Shape::Direct) => {}
                (Via::Direct, Shape::ToolRun { .. }) => assert_eq!(hub.tool, TOOL_FIND, "only tool_find through tool_run is direct"),
                _ => panic!("{tool} {arguments}: hub {via:?}, node {:?}", node.shape),
            }
        }
    }

    /// Advertised is never more than allowed, for any caller and any tool;
    /// every flat-only tool a caller may call is advertised to it; a
    /// contact's conversation is advertised all it may call.
    #[test]
    fn listed_is_never_more_than_allowed_and_flat_only_is_always_listed() {
        let all = every();
        for caller in callers() {
            for tool in &all {
                let name = tool.name.as_str();
                if listed(name, &caller) {
                    assert!(allowed(name, &caller), "{caller:?}: {name}");
                }
                if flat_only(name) && allowed(name, &caller) {
                    assert!(listed(name, &caller), "{caller:?}: {name}");
                }
                if matches!(caller, AssistantCaller::Contact(_)) {
                    assert_eq!(listed(name, &caller), allowed(name, &caller), "{name}");
                }
            }
            for meta in META_TOOLS {
                assert!(!listed(meta, &caller), "{caller:?}: {meta} is made by the surface, not declared");
            }
        }
        for name in ["ask_raise", "job_start", CHANNEL_SEND, CHANNEL_REACT, CHANNEL_EDIT, CHANNEL_UNSEND] {
            assert!(flat_only(name), "{name}");
        }
        // The owner's agent is asked through `tool_run` like any tool: it
        // speaks to nobody outside.
        assert!(!flat_only("assistant_a2a_send") && !flat_only("board_read") && !flat_only("tool_run") && !flat_only("no_such_tool"));
        // Nothing allowed is advertised that the record never declared: a
        // tool added later is advertised nowhere until named.
        assert!(!listed("wiki_history", &AssistantCaller::Owner) && allowed("wiki_history", &AssistantCaller::Owner));
    }

    /// `tool_find` answers from the tools given it (the caller's unlisted
    /// ones) alone, at most [`FIND_MOST`], best first, the best with its
    /// schema as it is listed; a family holds it to that family's.
    #[test]
    fn tool_find_answers_at_most_its_most_of_the_unlisted_and_holds_to_a_family() {
        let worker = held_to(every(), &WORKER);
        let (_, unlisted) = split(worker, &WORKER);
        let unlisted_names: HashSet<&str> = unlisted.iter().map(|tool| tool.name.as_str()).collect();
        let found = find(&unlisted, &[], "wiki history", None);
        let matches = found["matches"].as_array().unwrap();
        assert!(!matches.is_empty() && matches.len() <= FIND_MOST, "{found}");
        assert_eq!(matches[0]["name"], "wiki_history", "{found}");
        let history = unlisted.iter().find(|tool| tool.name == "wiki_history").unwrap();
        assert_eq!((&matches[0]["description"], &matches[0]["input_schema"]), (&json!(history.description), &history.input), "the best match whole: {found}");
        for one in matches {
            let name = one["name"].as_str().unwrap();
            assert!(unlisted_names.contains(name) && allowed(name, &WORKER), "{name}");
            let tool = unlisted.iter().find(|tool| tool.name == name).unwrap();
            assert!(!tool.description.contains('\n'));
            if one.get("input_schema").is_none() {
                assert_eq!(one["more"], json!(format!("tool_find {name}")), "{one}");
            }
        }
        // Many match: at most its most, and how many more.
        let board = find(&unlisted, &[], "board", None);
        assert_eq!(board["matches"].as_array().unwrap().len(), FIND_MOST, "{board}");
        assert!(board["more"].as_u64().unwrap() > 0, "{board}");
        // A family: only its tools, and a family alone lists them.
        let tasks = find(&unlisted, &[], "", Some("board"));
        assert!(tasks["matches"].as_array().unwrap().iter().all(|one| one["name"].as_str().unwrap().starts_with("board_")), "{tasks}");
        assert!(find(&unlisted, &[], "history", Some("board"))["matches"].as_array().unwrap().iter().all(|one| one["name"].as_str().unwrap().starts_with("board_")));
        // Never a tool the caller may not call, however it is asked for.
        for query in ["thread create", "contact approve", "node pair", "account add", "channel send"] {
            for one in find(&unlisted, &[], query, None)["matches"].as_array().unwrap() {
                let name = one["name"].as_str().unwrap();
                assert!(allowed(name, &WORKER), "{query}: {name}");
            }
        }
        // Nothing matches: no tool, and the families to look in.
        let none = find(&unlisted, &[], "zzqx", None);
        assert!(none["matches"].as_array().unwrap().is_empty() && none["note"].as_str().unwrap().contains("wiki ("), "{none}");
        let unknown = find(&unlisted, &[], "", Some("nosuch"));
        assert!(unknown["note"].as_str().unwrap().contains("No family `nosuch`"), "{unknown}");
    }

    /// MCP Surface Phase 4, as Hill-Climb Wave 5A shapes it: a listed tool
    /// a query is after (whole name, or matching better than every unlisted
    /// one) is a hit with `core: true` and its blurb alone, to be called
    /// directly; never `tool_find` or `tool_run` themselves, never for a
    /// family's word alone, and never one the caller is not listed.
    #[test]
    fn tool_find_names_the_listed_tools_a_query_is_after() {
        for (caller, query, wanted) in [
            (AssistantCaller::Work, "item_file", "item_file"),
            (AssistantCaller::Work, "file a new item", "item_file"),
            (AssistantCaller::Work, "close item with proof", "item_close"),
            (AssistantCaller::Work, "claim an item", "item_claim"),
            (WORKER, "post on the board", "board_post"),
            (AssistantCaller::Hive, "create a board task", "board_task_create"),
        ] {
            let held = held_to(every(), &caller);
            let (listed_now, unlisted) = split(held, &caller);
            let found = find(&unlisted, &listed_now, query, None);
            let core: Vec<&Value> = found["matches"].as_array().unwrap().iter().filter(|one| one["core"] == json!(true)).collect();
            assert!(core.iter().any(|one| one["name"] == wanted) && core.len() <= LISTED_MOST, "{query}: {found}");
            for one in &core {
                let name = one["name"].as_str().unwrap();
                assert!(listed(name, &caller) && !META_TOOLS.contains(&name), "{query}: {name}");
                assert!(one.get("input_schema").is_none() && one.get("call").is_none() && one.get("more").is_none(), "a core hit is its blurb: {one}");
                assert!(one["description"].as_str().unwrap().chars().count() <= BLURB_MOST, "{one}");
            }
            assert!(found["note"].as_str().unwrap().contains("`core: true`: in your list already, call it directly"), "{query}: {found}");
            for one in found["matches"].as_array().unwrap().iter().filter(|one| one.get("core").is_none()) {
                assert!(!listed(one["name"].as_str().unwrap(), &caller), "{query}: a listed tool not said core: {found}");
            }
        }
        // A family's word alone, an unlisted tool's own name, or nothing
        // the listed tools match: no tool is said core.
        let held = held_to(every(), &WORKER);
        let (listed_now, unlisted) = split(held, &WORKER);
        for query in ["board", "wiki history", "register my focus", "zzqx", "tool_run", "tool find"] {
            let found = find(&unlisted, &listed_now, query, None);
            assert!(!found.to_string().contains("\"core\""), "{query}: {found}");
        }
        let found = find(&unlisted, &listed_now, "wiki history", None);
        assert_eq!(found["matches"][0]["name"], "wiki_history", "{found}");
        // No unlisted match, but a listed one by its name: that one alone.
        let found = find(&[], &listed_now, "item_claim", None);
        let claim = listed_now.iter().find(|tool| tool.name == "item_claim").unwrap();
        assert_eq!(found["matches"], json!([{ "name": "item_claim", "description": blurb(claim), "core": true }]), "{found}");
        assert_eq!(found["note"], "`core: true`: in your list already, call it directly.", "{found}");
    }

    /// PB-4 Wave 3: plain words lead with the tool they mean, not one beside
    /// it in its family, and a tool easily taken for another names the other
    /// in its own words, so a reader of one is sent on to the right one.
    #[test]
    fn plain_words_lead_with_the_tool_meant_and_siblings_name_each_other() {
        let every = all_registered();
        for (query, wanted) in [
            ("set the order of goals", "outcome_reorder"),
            ("suggest a goal", "outcome_propose"),
            ("unpark item", "item_resume"),
            ("fresh session for a thread", "thread_rotate"),
            ("continue thread on another machine", "thread_handoff"),
            ("finish a board task", "board_task_complete"),
            ("who holds board tasks", "board_leases"),
            ("board activity numbers", "board_stats"),
            ("publish a view", "sidebar_page_upsert"),
            ("cancel a background operation", "op_cancel"),
            ("list self-managed servers", "agent_node_list"),
            ("list vps machines", "agent_node_list"),
        ] {
            let asked = Query::new(query);
            let mut scored: Vec<(usize, &str)> = every.iter().map(|tool| (score_in(tool, &asked), tool.name.as_str())).collect();
            scored.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
            assert_eq!(scored[0].1, wanted, "{query}: {:?}", &scored[..4]);
        }
        for (tool, other) in [
            ("board_read", "board_search"),
            ("board_read", "board_stats"),
            ("board_leases", "board_tasks"),
            ("outcome_rank", "outcome_reorder"),
            ("outcome_reorder", "outcome_rank"),
            ("outcome_create", "outcome_propose"),
            ("item_wait", "wait_add"),
            ("item_resume", "wait_remove"),
            ("item_batch", "item_file"),
            ("thread_remove", "thread_archive"),
            ("thread_archive", "thread_unarchive"),
            ("thread_restore", "thread_unarchive"),
            ("thread_compact", "thread_rotate"),
            ("thread_handoff", "thread_create"),
            ("thread_find", "threads_search"),
            ("threads_search", "thread_find"),
            ("consult_cancel", "op_cancel"),
            ("recall_search", "recall_ask"),
            ("deliverable_commit_revision", "deliverable_commit"),
            ("deliverable_answer_review", "ask_answer"),
            ("project_since_seen", "board_read"),
            ("wiki_review_schedule_set", "wiki_review_start"),
            ("assistant_routine_upsert", "routine_propose"),
        ] {
            let found = every.iter().find(|one| one.name == tool).unwrap_or_else(|| panic!("`{tool}` is no tool"));
            assert!(every.iter().any(|one| one.name == other), "`{other}` is no tool");
            assert!(found.description.contains(&format!("`{other}`")), "`{tool}` names `{other}`: {}", found.description);
        }
        // A setting only the owner turns applies at once on his direct word
        // and is asked of him otherwise (`setting::by_thread`): said as it
        // is, whole, never that it always asks. Approvals made to ask less
        // are asked whatever his word (`setting::asks_less`). Idle
        // compaction's (#51574) is held the same and does not say it: its
        // own words leave no room for it under the 400 characters shown.
        // Folder access is always asked of him, whatever his word
        // (`pill_proto::hard_floor_always_asked`), so it never says it.
        let unsaid = ["workspace_set_assistant_picture", "workspace_set_idle_compact", "workspace_set_folder_access"];
        let settings: Vec<_> = every.iter().filter(|tool| tool.name.starts_with("workspace_set_") && !unsaid.contains(&tool.name.as_str())).collect();
        assert_eq!(settings.len(), 15);
        for tool in settings {
            let ends = match tool.name.as_str() {
                "workspace_set_asks_first" => "Call directly; asks the owner unless he said so, and always to ask less than now.",
                _ => "Call directly; asks the owner unless he said so.",
            };
            assert!(tool.description.ends_with(ends), "`{}`: {}", tool.name, tool.description);
        }
        // Cutting a machine off interrupts work and applies at once too: the
        // owner is asked first.
        for name in ["node_turn_off", "node_revoke"] {
            let found = every.iter().find(|one| one.name == name).unwrap();
            assert!(found.description.ends_with("Ask the owner first (`ask_raise`) unless just confirmed."), "`{name}`: {}", found.description);
        }
        // Several steps in one call, never steered away from.
        let moves = every.iter().find(|one| one.name == "board_task_move").unwrap();
        assert!(moves.description.contains("Does all of these in one call; the single-step `board_task_*` tools do the same."), "{}", moves.description);
        // Asked for only where it can be granted: one connected already.
        let access = every.iter().find(|one| one.name == "integration_request_access").unwrap();
        assert!(access.description.contains("Never one not connected yet: suggest connecting it."), "{}", access.description);
        let drop = every.iter().find(|one| one.name == "item_drop").unwrap();
        assert!(drop.description.contains("Ask the owner first (`ask_raise`)"), "{}", drop.description);
    }

    /// Hill-Climb Wave 5A gate: any tool the hub serves (from all four of
    /// its sources) has a bare form ([`Level::Bare`]) of at most
    /// [`FIND_BARE_MOST`] bytes, so a lookup by its exact name always gets
    /// an input schema: its top-level arguments' types, enums and what is
    /// required at the least, since a tool whose schema is cut to fit
    /// ([`cut_below`]) says deeper places by their type alone
    /// (`{"type": "object"}`). That lookup is that tool alone, as full as
    /// fits, by any prefix a model puts on its name. Run with
    /// `--nocapture`, it says which tools needed a leaner form than the
    /// first, and which, with their sizes: what to slim at the source.
    #[test]
    fn every_tool_looked_up_by_name_gets_at_least_its_bare_schema() {
        let all = all_registered();
        for served in ["consult_model", "sandbox_preview"] {
            assert!(all.iter().any(|tool| tool.name == served), "{served} is served, so gated");
        }
        let mut fell: Vec<(usize, String)> = all
            .iter()
            .filter_map(|tool| {
                let (how, _, _) = bare_fallback(tool);
                let bare = render_hit(tool, Level::Bare, false, true).to_string().len();
                (how != "bare").then(|| (bare, format!("`{}` {how} {bare} B", tool.name)))
            })
            .collect();
        fell.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
        eprintln!("bare forms past the first ({}): {}", fell.len(), fell.iter().map(|(_, said)| said.as_str()).collect::<Vec<_>>().join(", "));
        let cut: Vec<&str> = fell.iter().filter(|(_, said)| said.contains(" lean ") || said.contains(" depth ")).map(|(_, said)| said.as_str()).collect();
        eprintln!("lean or depth-cut, to slim at the source ({}): {}", cut.len(), cut.join(", "));
        let mut biggest = (0, String::new());
        let over: Vec<String> = all.iter().filter_map(|tool| {
            let bare = render_hit(tool, Level::Bare, false, true).to_string().len();
            (bare > FIND_BARE_MOST).then(|| format!("`{}` {bare} B", tool.name))
        }).collect();
        assert!(over.is_empty(), "bare over {FIND_BARE_MOST} B: {}", over.join(", "));
        for tool in &all {
            let bare = render_hit(tool, Level::Bare, false, true).to_string().len();
            if bare > biggest.0 {
                biggest = (bare, tool.name.clone());
            }
            let found = find(&all, &[], &tool.name, None);
            let text = found.to_string();
            assert!(text.len() <= FIND_CAP, "`{}`: {} B", tool.name, text.len());
            let matches = found["matches"].as_array().unwrap();
            assert_eq!(matches.len(), 1, "`{}`: an exact name is that tool alone: {found}", tool.name);
            let one = &matches[0];
            assert_eq!(one["name"], json!(tool.name));
            assert!(one["input_schema"].is_object() && one.get("more").is_none(), "`{}`: {one}", tool.name);
            let full = render_hit(tool, Level::Full, false, true);
            if json!({ "matches": [full.clone()], "more": 0, "note": found["note"] }).to_string().len() <= FIND_CAP {
                assert_eq!(one, &full, "`{}`: whole where it fits", tool.name);
            }
        }
        eprintln!("largest bare form: {} B ({})", biggest.0, biggest.1);
        let wiki = find(&all, &[], "mcp__pill__wiki_history", None);
        assert_eq!(wiki["matches"].as_array().unwrap().len(), 1, "{wiki}");
        assert_eq!(wiki["matches"][0]["name"], "wiki_history");
        assert_eq!(find(&all, &[], "pill.wiki.history", None)["matches"][0]["name"], "wiki_history");
    }

    /// A query is an exact name only as one word (`-`, `.` and a prefix read
    /// as a name's): words are ranked as words, so they find alternatives.
    #[test]
    fn tool_find_takes_only_one_word_as_an_exact_name() {
        let all = all_registered();
        for query in ["board_read", "board-read", "mcp__pill__board_read", "pill.board.read", " board_read "] {
            let found = find(&all, &[], query, None);
            assert_eq!(found["matches"].as_array().unwrap().len(), 1, "{query}: {found}");
            assert_eq!(found["matches"][0]["name"], "board_read", "{query}: {found}");
        }
        for query in ["board read", "item file", "wiki history"] {
            let found = find(&all, &[], query, None);
            let matches = found["matches"].as_array().unwrap();
            assert!(matches.len() > 1, "{query}: words find alternatives: {found}");
            let wanted = query.replace(' ', "_");
            assert!(matches.iter().any(|one| one["name"] == json!(wanted)), "{query}: {found}");
        }
        let held = held_to(every(), &WORKER);
        let (listed_now, unlisted) = split(held, &WORKER);
        let found = find(&unlisted, &listed_now, "wiki history", None);
        assert_eq!(found["matches"][0]["name"], "wiki_history", "{found}");
        assert!(!found.to_string().contains("\"core\""), "{found}");
    }

    /// `clipped` to nothing is nothing, never a lone `…`: a note cut to fit
    /// can always be cut away.
    #[test]
    fn clipped_to_nothing_is_nothing() {
        assert_eq!(clipped("abc", 0), "");
        assert_eq!(clipped("abc", 1), "…");
        assert_eq!(clipped("abc", 3), "abc");
        assert_eq!(clipped("", 0), "");
    }

    /// Hill-Climb Wave 5A gate: no `tool_find` answer is over [`FIND_CAP`]
    /// bytes as sent, for any caller and any query, however large the
    /// tools; each hit is as full as the room left holds, the best fullest.
    #[test]
    fn no_tool_find_answer_is_over_the_cap() {
        let queries = ["board", "thread", "wiki", "item", "create", "read", "send a message", "the", "a", "list", "routine schedule", "integration connection", "project outcome", "ask", "sandbox job", "channel", "", "zzqx"];
        for caller in callers() {
            let held = held_to(every(), &caller);
            let (listed_now, unlisted) = split(held.clone(), &caller);
            for query in queries {
                for family in [None, Some("board"), Some("thread"), Some("wiki")] {
                    for (unlisted, listed_now) in [(&unlisted, &listed_now), (&held, &Vec::new())] {
                        let found = find(unlisted, listed_now, query, family);
                        let size = found.to_string().len();
                        assert!(size <= FIND_CAP, "{caller:?} {query:?} {family:?}: {size} B");
                    }
                }
            }
        }
        // Many large tools: still under, the tail made leaner or left out.
        let big: Vec<ToolSpec> = (0..12).map(|i| {
            let properties: serde_json::Map<String, Value> = (0..40).map(|p| (format!("field_{p}"), json!({ "type": "string", "description": "d".repeat(60) }))).collect();
            ToolSpec { name: format!("big_tool_{i}"), description: format!("Big tool {i} does a big thing. And more besides."), input: json!({ "type": "object", "properties": properties }), ..ToolSpec::default() }
        }).collect();
        let found = find(&big, &[], "big tool", None);
        assert!(found.to_string().len() <= FIND_CAP, "{} B", found.to_string().len());
        let matches = found["matches"].as_array().unwrap();
        assert_eq!(matches.len(), FIND_MOST);
        assert_eq!(found["more"], json!(12 - FIND_MOST));
        assert!(matches.iter().all(|one| one["more"].as_str().is_some_and(|more| more.starts_with("tool_find big_tool_"))), "{found}");
        // The best gets the most: its bare schema (its whole one is too big).
        assert!(matches[0]["input_schema"].is_object() && !matches[0]["input_schema"].to_string().contains("\"description\""), "{found}");
        assert!(matches[1..].iter().all(|one| one.get("description").is_some()), "{found}");
    }

    /// The four levels of a hit, by what each keeps.
    #[test]
    fn a_hit_at_each_level_says_what_it_should() {
        let tool = ToolSpec {
            name: "wiki_write".into(),
            description: format!("Write a wiki page. {}", "More words. ".repeat(20)),
            input: json!({
                "type": "object",
                "properties": {
                    "slug": { "type": "string", "description": "Its slug." },
                    "description": { "type": "string", "description": "A place named description." },
                    "view": { "type": "string", "enum": ["brief", "full"], "description": "How much." },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "rev": { "type": ["integer", "null"] },
                },
                "required": ["slug"],
            }),
            ..ToolSpec::default()
        };
        let full = render_hit(&tool, Level::Full, false, false);
        assert_eq!(full["input_schema"], tool.input);
        assert!(full.get("more").is_none());
        let bare = render_hit(&tool, Level::Bare, false, false);
        assert_eq!(bare["input_schema"], json!({
            "type": "object",
            "properties": {
                "slug": { "type": "string" },
                "description": { "type": "string" },
                "view": { "type": "string", "enum": ["brief", "full"] },
                "tags": { "type": "array", "items": { "type": "string" } },
                "rev": { "type": ["integer", "null"] },
            },
            "required": ["slug"],
        }));
        assert_eq!(bare["more"], "tool_find wiki_write");
        let call = render_hit(&tool, Level::Call, false, false);
        assert_eq!(call["call"], "wiki_write(slug:string, description?:string, rev?:integer, tags?:string[], view?:brief|full)");
        assert_eq!(call["description"], "Write a wiki page.");
        let short = render_hit(&tool, Level::Blurb, false, false);
        assert_eq!(short, json!({ "name": "wiki_write", "description": "Write a wiki page.", "more": "tool_find wiki_write" }));
        let core = render_hit(&tool, Level::Full, true, false);
        assert_eq!(core, json!({ "name": "wiki_write", "description": "Write a wiki page.", "core": true }));
        // A long first sentence is cut, on a character, with `…`.
        let long = ToolSpec { name: "x_y".into(), description: "é".repeat(300), ..ToolSpec::default() };
        let said = render_hit(&long, Level::Blurb, false, false)["description"].as_str().unwrap().to_owned();
        assert_eq!(said.chars().count(), BLURB_MOST);
        assert!(said.ends_with('…'));
        assert_eq!(render_hit(&long, Level::Call, false, false)["description"].as_str().unwrap().chars().count(), SENTENCE_MOST);
    }

    /// Which tools read or make an integration is told by each one's whole
    /// schema, never the input its thread is shown: one whose shown input
    /// leaves out the id still counts.
    #[test]
    fn integration_tools_are_found_by_their_whole_schema() {
        let id = json!({ "type": "object", "properties": { "id": { "pattern": format!("^{}[0-9A-HJKMNP-TV-Z]{{26}}$", ConnectionId::PREFIX), "type": "string" } } });
        let trimmed = ToolSpec { name: "trimmed_read".into(), input: json!({ "type": "object", "properties": {} }), ..ToolSpec::default() };
        let plain = ToolSpec { name: "plain_read".into(), input: json!({ "type": "object", "properties": { "q": { "type": "string" } } }), ..ToolSpec::default() };
        let unlisted = ToolSpec { name: "no_schema".into(), input: id.clone(), ..ToolSpec::default() };
        assert!(!names_integrations(&trimmed.input) && names_integrations(&id), "the shown input names none, the whole one does");
        let schemas: HashMap<String, Value> = [("trimmed_read".to_owned(), id.clone()), ("plain_read".to_owned(), plain.input.clone())].into_iter().collect();
        let tools = [trimmed, plain, unlisted];
        let reads = by_whole_schema(tools.iter(), &schemas, names_integrations);
        assert_eq!(reads, HashSet::from(["trimmed_read".to_owned(), "no_schema".to_owned()]));
        let makes = by_whole_schema(tools.iter(), &schemas, makes_integration);
        assert_eq!(makes, HashSet::from(["trimmed_read".to_owned(), "no_schema".to_owned()]));
        // As the hub builds it: every read and command a thread may call,
        // by its whole schema, finds at least the tools its shown input
        // does, and the commands that make one are exactly those the record
        // refuses a thread's chosen id for.
        let offered = offered(None);
        let read_list = read_tools(None);
        let all = argument_schemas(&offered, &read_list, &[]);
        let by_whole = by_whole_schema(read_list.iter().map(|(tool, _)| tool), &all, names_integrations);
        let by_shown: HashSet<String> = read_list.iter().filter(|(tool, _)| names_integrations(&tool.input)).map(|(tool, _)| tool.name.clone()).collect();
        assert!(by_shown.is_subset(&by_whole), "{by_shown:?} / {by_whole:?}");
        let made = by_whole_schema(offered.iter().map(|(tool, _)| tool), &all, makes_integration);
        assert_eq!(made, HashSet::from(["connection_make".to_owned(), "git_account_add".to_owned()]));
    }

    /// No thread's tool shows a `speed` at any depth, and every call that
    /// sends one is still read by a schema that takes it.
    #[test]
    fn no_thread_tool_shows_a_speed_and_every_call_reads_it() {
        let offered = offered(None);
        let read_list = read_tools(None);
        let whole = argument_schemas(&offered, &read_list, &[]);
        for (tool, _) in &offered {
            assert!(!tool.input.to_string().contains("\"speed\""), "{} shows a speed", tool.name);
        }
        for name in ["thread_create", "thread_handoff", "role_update"] {
            assert!(whole[name].to_string().contains("\"speed\""), "{name} reads a speed");
        }
        // Only a model pick's: a `speed` of anything else is shown.
        let mut other = json!({ "type": "object", "properties": { "speed": { "type": "number" }, "voice": { "type": "string" } } });
        assert!(!without_speed(&mut other) && other["properties"].get("speed").is_some());
        let mut pick = json!({ "type": "object", "properties": { "pick": { "type": "object", "properties": { "model": {}, "effort": {}, "speed": {} } } } });
        assert!(without_speed(&mut pick) && pick.pointer("/properties/pick/properties/speed").is_none());
    }

    /// `thread_create`, `item_file` and `threads_index` are shown to a
    /// thread trimmed, and read whole: every field a trim hides is still in
    /// the schema a call is read by, and the shown input names none of it.
    #[test]
    fn display_trims_hide_fields_from_the_tool_and_never_from_the_call() {
        let offered = offered(None);
        let read_list = read_tools(None);
        let whole = argument_schemas(&offered, &read_list, &[]);
        let shown = |name: &str| offered.iter().chain(read_list.iter()).find(|(tool, _)| tool.name == name).map(|(tool, _)| tool.clone()).unwrap_or_else(|| panic!("{name}"));
        let properties = |schema: &Value| -> HashSet<String> { schema.get("properties").and_then(Value::as_object).map(|map| map.keys().cloned().collect()).unwrap_or_default() };
        for (name, hidden) in [("thread_create", THREAD_CREATE_OMITTED), ("item_file", ITEM_FILE_OMITTED)] {
            let tool = shown(name);
            for field in hidden {
                assert!(!properties(&tool.input).contains(*field), "{name} shows `{field}`");
                assert!(properties(&whole[name]).contains(*field), "{name} reads `{field}`");
            }
        }
        let waits = shown("item_file").input.pointer("/properties/waits_on/items/description").and_then(Value::as_str).map(str::to_owned);
        assert_eq!(waits.as_deref(), Some(ITEM_FILE_OPAQUE_WAITS));
        // Each thing, what closes it and its claim in a line too, every
        // variant tag and key named; read whole; `holder` shown whole.
        let file = shown("item_file").input;
        assert_eq!(file.pointer("/properties/things/items"), Some(&json!({ "type": "object", "description": ITEM_FILE_OPAQUE_THINGS })));
        assert_eq!(file.pointer("/properties/closes_on"), Some(&json!({ "type": "object", "description": ITEM_FILE_OPAQUE_CLOSES_ON })));
        assert_eq!(file.pointer("/properties/claim"), Some(&json!({ "type": "object", "description": ITEM_FILE_OPAQUE_CLAIM })));
        for (said, names, at_most) in [
            (ITEM_FILE_OPAQUE_CLOSES_ON, &["manual", "answer", "event", "check", "kind", "ask", "pattern", "name", "version"][..], 180),
            (ITEM_FILE_OPAQUE_THINGS, &["key", "kind", "relation", "source", "title", "url"][..], 140),
            (ITEM_FILE_OPAQUE_CLAIM, &["thread", "lease"][..], 120),
        ] {
            assert!(said.len() <= at_most && said.chars().count() <= FIELD_DESCRIPTION_CHARS, "{said}");
            for name in names {
                assert!(said.contains(name), "`{name}` is not named in {said}");
            }
        }
        // Their own words first, whole, as a model read them before.
        assert!(ITEM_FILE_OPAQUE_CLAIM.starts_with("File and claim in one step. "), "{ITEM_FILE_OPAQUE_CLAIM}");
        assert!(ITEM_FILE_OPAQUE_CLOSES_ON.starts_with("What proves an item done. "), "{ITEM_FILE_OPAQUE_CLOSES_ON}");
        let holder = file.pointer("/properties/holder").unwrap().to_string();
        for kind in ["member", "outside", "agent", "system", "time", "none"] {
            assert!(holder.contains(&format!("\"const\":\"{kind}\"")), "`holder` shows `{kind}`: {holder}");
        }
        let read = whole["item_file"].to_string();
        for kind in ["\"answer\"", "\"event\"", "\"check\"", "\"manual\"", "\"relation\"", "\"lease\""] {
            assert!(read.contains(kind), "`item_file` reads {kind}: {read}");
        }
        let index = shown("threads_index");
        let listed = properties(&index.input);
        assert_eq!(listed, THREADS_INDEX_ADVERTISED.iter().map(|name| name.to_string()).collect::<HashSet<_>>());
        assert!(properties(&whole["threads_index"]).is_superset(&listed) && properties(&whole["threads_index"]).len() > listed.len());
        for name in THREADS_INDEX_FLATTENED {
            let field = &index.input["properties"][*name];
            assert_eq!(field["type"], "string", "{name}: {field}");
            assert!(field["enum"].as_array().is_some_and(|words| !words.is_empty()), "{name}: {field}");
        }
        assert_eq!(index.description, THREADS_INDEX_SAYS);
        for (at, piece) in THREADS_INDEX_SAYS.split('`').enumerate() {
            if at % 2 == 1 && piece != "thread_ask_peer" {
                assert!(listed.contains(piece), "`{piece}` is named but not shown");
            }
        }
    }

    /// The nearest names a refusal offers are only ever the caller's own.
    #[test]
    fn the_nearest_names_are_only_ever_ones_the_caller_may_call() {
        let worker = held_to(every(), &WORKER);
        assert_eq!(nearest("wiki_indx", &worker).first().copied(), Some("wiki_index"));
        for asked in ["outcome_propose", "assistant_contact_approve", "node_pair", "board_task_assign", "wiki_move", "no_such_tool"] {
            let said = not_one_of(asked, &worker, &WORKER);
            assert!(said.starts_with(&format!("`{asked}` is not one of this thread's tools")), "{said}");
            for name in nearest(asked, &worker) {
                assert!(allowed(name, &WORKER), "{asked}: {name}");
                assert_ne!(name, asked);
            }
        }
        assert_eq!(nearest("item_cloze", &worker).first().copied(), Some("item_close"));
        assert!(nearest("q", &[]).is_empty());
    }

    /// `tool_find`'s index says every family of the tools it is given, one
    /// line a family, the same for the same tools, and is never over 1.5
    /// KB, however many tools and however long their names.
    #[test]
    fn the_index_is_held_to_its_bytes_and_says_every_family() {
        for caller in callers().into_iter().filter(|caller| tier_of(caller).is_some()) {
            let (_, unlisted) = split(held_to(every(), &caller), &caller);
            let said = find_index(&unlisted);
            assert!(said.len() <= FIND_INDEX_BYTES, "{caller:?}: {} bytes", said.len());
            assert_eq!(said, find_index(&unlisted), "the same, every time");
            assert!(said.starts_with(FIND_SAYS));
            for tool in &unlisted {
                assert!(says_family(&said, family_of(&tool.name)), "{caller:?}: {} unsaid in {said}", tool.name);
            }
        }
        // Many families with long names: every head that fits, still within.
        let many: Vec<ToolSpec> = (0..400).map(|n| ToolSpec { name: format!("family{}_a_rather_long_tool_name_{n}", n % 90), ..ToolSpec::default() }).collect();
        assert!(find_index(&many).len() <= FIND_INDEX_BYTES);
        let few = vec![ToolSpec { name: "board_edit".into(), ..ToolSpec::default() }, ToolSpec { name: "board_delete".into(), ..ToolSpec::default() }];
        assert!(find_index(&few).ends_with("\nboard (2): delete, edit"), "{}", find_index(&few));
    }

    /// Whether `tool_find`'s index says a family: its head with its count
    /// (`board (12)`), or its name alone on a line of its own, as a long
    /// index says each.
    fn says_family(said: &str, family: &str) -> bool {
        said.contains(&format!("\n{family} (")) || said.lines().skip(1).any(|line| line == family || line.starts_with(&format!("{family}: ")))
    }

    /// PB-4B: Home's and the owner's many families are every one said
    /// (`usage`, `wait`, `wake`, `wiki`, `workspace` and the rest from `u`
    /// to `z` too), by name alone once their heads with counts are more
    /// than the room, and never over [`FIND_INDEX_BYTES`].
    #[test]
    fn a_long_index_says_every_family_by_name_within_its_bytes() {
        for caller in [AssistantCaller::Work, AssistantCaller::Owner, AssistantCaller::Hive, WORKER] {
            let (_, unlisted) = split(held_to(every(), &caller), &caller);
            let said = find_index(&unlisted);
            assert!(said.len() <= FIND_INDEX_BYTES, "{caller:?}: {} bytes", said.len());
            let families = families(&unlisted);
            let late: Vec<&&str> = families.keys().filter(|family| family.starts_with(['u', 'v', 'w', 'x', 'y', 'z'])).collect();
            for family in families.keys() {
                assert!(says_family(&said, family), "{caller:?}: `{family}` unsaid ({late:?} from u..z): {said}");
            }
        }
        // More families than their heads with counts fit: each by name.
        let many: Vec<ToolSpec> = (0..140).map(|n| ToolSpec { name: format!("fam{n:03}_tool"), ..ToolSpec::default() }).collect();
        let said = find_index(&many);
        assert!(said.len() <= FIND_INDEX_BYTES, "{} bytes", said.len());
        for n in 0..140 {
            assert!(says_family(&said, &format!("fam{n:03}")), "fam{n:03}: {said}");
        }
        assert!(!said.contains("fam000 ("), "said by name alone: {said}");
    }

    /// PB-4B: a word's forms under a light morphology, never a short stem
    /// that would start unrelated parts.
    #[test]
    fn a_words_forms_take_its_plurals_and_stems() {
        let has = |word: &str, form: &str| forms(word).iter().any(|one| one == form);
        for (word, form) in [("tasks", "task"), ("entries", "entry"), ("policies", "policy"), ("boxes", "box"), ("matches", "match"), ("scheduling", "schedule"), ("scheduled", "schedule"), ("pinned", "pin"), ("archived", "archive"), ("closed", "close"), ("writer", "write"), ("planner", "plan"), ("running", "runn")] {
            assert!(has(word, form), "{word} -> {form}: {:?}", forms(word));
        }
        assert_eq!(forms("view"), vec!["view".to_owned()]);
        assert!(!has("speed", "spe") && !has("thing", "th") && !has("string", "str"), "no short stem");
        for word in ["used", "red", "bed"] {
            assert!(forms(word).iter().all(|form| form.len() >= 3), "{word}: {:?}", forms(word));
        }
    }

    /// PB-4B: Pill's own words for what a query says in other words find
    /// the tools they mean, a word that is a part of a name always above
    /// one meaning it, and never inside a part (S6).
    #[test]
    fn tool_find_reads_pills_words_for_what_a_query_says_in_other_words() {
        let all = all_registered();
        let tool = |name: &str| all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is a tool"));
        let hive = held_to(all.clone(), &AssistantCaller::Hive);
        let names_for = |tools: &[ToolSpec], query: &str| -> Vec<String> { find(tools, &[], query, None)["matches"].as_array().unwrap().iter().map(|one| one["name"].as_str().unwrap().to_owned()).collect() };
        for (query, wanted) in [("goal", "outcome_"), ("milestones", "outcome_"), ("knowledge docs", "wiki_"), ("dashboard", "sidebar_page_"), ("cron", "routine_"), ("approval", "ask_")] {
            let names = names_for(&hive, query);
            assert!(names.iter().any(|name| name.starts_with(wanted)), "{query}: {names:?}");
        }
        let names = names_for(&hive, "second opinion");
        assert!(names.iter().any(|name| name == crate::consult::TOOL), "second opinion: {names:?}");
        // A word in the name above the same word meant in other words.
        assert!(score(tool("item_release"), "release") > score(tool("resource_give_back"), "release"));
        assert!(score(tool("board_task_block"), "block") > score(tool("resource_take"), "block"));
        // Meant in other words, above a part's start.
        let parts = |name: &str| words(name);
        assert!(holds_parts(&parts("outcome_update"), "outcome") && holds_parts(&parts("deliverables_list"), "deliverable") && holds_parts(&parts("sidebar_page_guide"), "sidebar_page"));
        assert!(!holds_parts(&parts("wiki_review_start"), "view") && !holds_parts(&parts("sidebar_guide"), "sidebar_page"));
        assert!(score(tool("sidebar_page_list"), "dashboard") >= 8);
        for name in ["wiki_review_start", "wiki_review_schedule_set", "deliverable_answer_review", "sandbox_preview"] {
            let description = tool(name).description.to_lowercase();
            let named = score(tool(name), "view") - if description.contains("view") { 2 } else { 0 };
            assert_eq!(named, 0, "`view` means no part of `{name}`");
        }
    }

    /// itm_01MACG03E9M47ZF2Q2DNC3MZ33: a cloud sandbox's thread asking
    /// for its forge or a shallow checkout in its own words finds the
    /// hub's Git and handoff tools at the top, by what the words mean (not
    /// a description's passing mention). `origin` is no such word: Pill's
    /// own `thread origin` still finds the thread tools first, and
    /// `origin fetch` finds the fetches by `fetch` alone.
    #[test]
    fn tool_find_reads_forge_shallow_and_origin_as_the_hubs_git_tools() {
        let all = all_registered();
        let tool = |name: &str| all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is a tool"));
        let worker = held_to(all.clone(), &AssistantCaller::Worker { drafts_outward: false });
        let names_for = |query: &str| -> Vec<String> { find(&worker, &[], query, None)["matches"].as_array().unwrap().iter().map(|one| one["name"].as_str().unwrap().to_owned()).collect() };
        // A forge's pull request kept as a card (`integration_pr_*`) is one
        // of its pull-request tools too.
        let gitish = |name: &str| ["git_", "branch_", "pr_", "integration_pr_"].iter().any(|head| name.starts_with(head));
        // A forge's name alone: its Git, branch and pull-request tools first.
        for forge in ["github", "gitlab"] {
            let names = names_for(forge);
            assert!(names.len() >= 3 && names.iter().take(3).all(|name| gitish(name)), "{forge}: {names:?}");
            assert!(score(tool("git_fetch"), forge) >= 8 && score(tool("branch_push"), forge) >= 8, "{forge}: meant, not mentioned");
        }
        for (query, wanted) in [("github push", "branch_push"), ("gitlab push", "branch_push")] {
            assert_eq!(names_for(query).first().map(String::as_str), Some(wanted), "{query}");
        }
        // A shallow checkout: the two fetches, on top, by meaning.
        let shallow = names_for("shallow");
        let mut top: Vec<&str> = shallow.iter().take(2).map(String::as_str).collect();
        top.sort();
        assert_eq!(top, ["branch_fetch", "git_fetch"], "shallow: {shallow:?}");
        for name in ["git_fetch", "branch_fetch"] {
            assert!(score(tool(name), "shallow") >= 8, "shallow means {name}: {}", score(tool(name), "shallow"));
        }
        assert_eq!(names_for("unshallow").first().map(String::as_str), Some("git_fetch"), "unshallow");
        assert!(score(tool("git_fetch"), "unshallow") > score(tool("branch_fetch"), "unshallow"));
        // `origin` means no tool: the fetches by `fetch`, the thread tools by `thread`.
        assert!(!LEXICON.iter().any(|(word, _)| *word == "origin"), "origin is no lexicon word");
        let origin_fetch = names_for("origin fetch");
        for name in ["git_fetch", "branch_fetch"] {
            assert!(origin_fetch.iter().any(|one| one == name), "origin fetch: {name} in {origin_fetch:?}");
        }
        let thread_origin = names_for("thread origin");
        let first = |pick: &dyn Fn(&str) -> bool| thread_origin.iter().position(|name| pick(name));
        let threads = first(&|name| name.starts_with("thread")).unwrap_or_else(|| panic!("thread origin: {thread_origin:?}"));
        assert_eq!(threads, 0, "thread origin: a thread tool first: {thread_origin:?}");
        if let Some(git) = first(&|name| name.starts_with("branch_") || name.starts_with("git_")) {
            assert!(threads < git, "thread origin: {thread_origin:?}");
        }
    }

    /// PB-4B: a named family is read singular or plural, or as the start
    /// of names by whole parts, and answers up to [`FIND_FAMILY_MOST`].
    #[test]
    fn a_family_is_read_singular_or_plural_and_answers_more() {
        for (asked, family) in [("deliverables", "deliverable"), ("items", "item"), ("threads", "thread"), ("sandboxes", "sandbox"), ("places", "place"), ("plugins", "plugin"), ("providers", "provider"), ("channels", "channel"), ("accounts", "account")] {
            assert_eq!(family_word(asked), family_word(family), "{asked}");
            assert!(of_family(&format!("{family}_list"), asked) && of_family(&format!("{asked}_list"), family), "{asked}");
        }
        assert!(of_family("sidebar_page_guide", "sidebar_page") && of_family("board_task_claim", "board_tasks") && !of_family("board_read", "board_task"));
        assert!(!of_family("wiki_read", "wikis_x") && !of_family("item_file", "items_closed"));
        let (_, unlisted) = split(held_to(every(), &WORKER), &WORKER);
        let deliverables = find(&unlisted, &[], "", Some("deliverables"));
        let names: Vec<&str> = deliverables["matches"].as_array().unwrap().iter().map(|one| one["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"deliverable_pin") && names.contains(&"deliverables_list"), "{deliverables}");
        assert!(deliverables.to_string().len() <= FIND_CAP);
        let board = find(&unlisted, &[], "", Some("board"));
        let count = unlisted.iter().filter(|tool| family_of(&tool.name) == "board").count();
        assert!(count > FIND_FAMILY_MOST, "{count}");
        assert_eq!(board["matches"].as_array().unwrap().len(), FIND_FAMILY_MOST, "{board}");
        assert_eq!(board["more"], json!(count - FIND_FAMILY_MOST));
        assert!(board.to_string().len() <= FIND_CAP, "{} B", board.to_string().len());
        let views = find(&unlisted, &[], "", Some("sidebar_page"));
        assert!(views["matches"].as_array().unwrap().iter().all(|one| one["name"].as_str().unwrap().starts_with("sidebar_page_")) && views["matches"].as_array().unwrap().len() > 1, "{views}");
        // Without a family, at most its most.
        assert!(find(&unlisted, &[], "board", None)["matches"].as_array().unwrap().len() == FIND_MOST);
        const _: () = assert!(FIND_MOST <= 10 && FIND_MOST < FIND_FAMILY_MOST);
    }

    /// PB-4B: a call whose arguments were wrong in shape is told the tool's
    /// call line, and a tool it is not listed its whole schema last; a
    /// refusal of what they asked is told no line, and a JSON refusal stays
    /// JSON.
    #[test]
    fn wrong_arguments_are_told_the_call_line() {
        let all = all_registered();
        let history = all.iter().find(|tool| tool.name == "wiki_history").unwrap();
        let shape = "the arguments of `wiki_history`: missing field `slug`";
        assert_eq!(ArgsWrong::of_text(shape), ArgsWrong::Shape);
        let seen = argument_hint(shape, history, ArgsWrong::Shape, false);
        let (why, line) = seen.split_once('\n').unwrap();
        assert_eq!(why, shape);
        assert!(line.starts_with("Expected: wiki_history(") && line.contains("slug") && line.len() <= EXPECTED_MOST, "{line}");
        assert!(!seen.contains("The input schema of"), "{seen}");
        let unseen = argument_hint(shape, history, ArgsWrong::Shape, true);
        assert!(unseen.contains("\nExpected: wiki_history("), "{unseen}");
        let (_, told) = unseen.split_once("\nThe input schema of").unwrap();
        let schema: Value = serde_json::from_str(told.split_once(": ").unwrap().1).unwrap();
        assert!(schema["properties"].get("slug").is_some(), "{schema}");
        // A refusal of what was asked: no line; its schema still, unseen.
        let chosen = "only a member or the hub may choose an id for a new row";
        assert_eq!(ArgsWrong::of_text(chosen), ArgsWrong::Refused);
        assert_eq!(argument_hint(chosen, history, ArgsWrong::Refused, false), chosen);
        let refused = argument_hint(chosen, history, ArgsWrong::Refused, true);
        assert!(!refused.contains("Expected:") && refused.starts_with(&format!("{chosen}\nThe input schema of `wiki_history`: {{")), "{refused}");
        assert_eq!(argument_hint(shape, history, ArgsWrong::None, true), shape);
        let refusal = r#"{"code":"invalid_arguments","message":"`patches` names at least one edit"}"#;
        assert_eq!(argument_hint(refusal, history, ArgsWrong::Shape, false), refusal);
        assert!(serde_json::from_str::<Value>(argument_hint(refusal, history, ArgsWrong::Shape, true).split("\nThe input schema of").next().unwrap()).is_ok());
        assert_eq!((ArgsWrong::shape_if(true), ArgsWrong::shape_if(false)), (ArgsWrong::Shape, ArgsWrong::None));
        for tool in &all {
            assert!(expected_line(tool).len() <= EXPECTED_MOST, "`{}`: {}", tool.name, expected_line(tool));
        }
        let long = ToolSpec { name: "long_tool".into(), input: json!({ "type": "object", "properties": (0..80).map(|n| (format!("field_number_{n}"), json!({ "type": "string" }))).collect::<serde_json::Map<String, Value>>() }), ..ToolSpec::default() };
        let line = expected_line(&long);
        assert!(line.len() <= EXPECTED_MOST && line.starts_with("Expected: long_tool(") && line.ends_with('…'), "{line}");
        // Cut on a character's edge, by bytes: a line of three-byte
        // characters keeps as many as its bytes hold, never a bare start.
        let wide = ToolSpec { name: "wide_tool".into(), input: json!({ "type": "object", "properties": (0..40).map(|n| (format!("{}{n}", "日".repeat(10)), json!({ "type": "string" }))).collect::<serde_json::Map<String, Value>>() }), ..ToolSpec::default() };
        let line = expected_line(&wide);
        assert!(line.len() <= EXPECTED_MOST && line.len() > EXPECTED_MOST - 8 && line.ends_with('…'), "{} B: {line}", line.len());
        assert!(line.chars().filter(|c| *c == '日').count() > 80, "{line}");
    }

    /// PB-4B M5: what `tool_find` says of how many it answers is what it
    /// answers.
    #[test]
    fn tool_finds_description_says_its_own_most() {
        assert!(FIND_SAYS.contains(&format!("up to {FIND_MOST} ({FIND_FAMILY_MOST} in a family)")), "{FIND_SAYS}");
    }

    /// PB-4B M2 and M6: `page` meant in other words is a page's own tool
    /// (`page_*`), never a View's (`sidebar_page_*`); and one part meant by
    /// two words of a query counts once.
    #[test]
    fn a_meant_part_is_held_to_its_place_and_counted_once() {
        let all = all_registered();
        let tool = |name: &str| all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is a tool"));
        let parts = |name: &str| words(name);
        assert!(holds_parts(&parts("page_create"), "^page") && !holds_parts(&parts("sidebar_page_list"), "^page") && holds_parts(&parts("sidebar_page_list"), "sidebar_page"));
        let named = |name: &str, query: &str| {
            let description = tool(name).description.to_lowercase();
            let said = Query::new(query).words.iter().filter(|(forms, _)| forms.iter().any(|form| description.contains(form.as_str()))).count();
            score(tool(name), query) - 2 * said
        };
        assert_eq!(named("page_create", "report"), 8);
        assert_eq!(named("sidebar_page_list", "report"), 0, "a View is no page meant");
        let outcome = all.iter().find(|tool| tool.name.starts_with("outcome_")).unwrap().name.clone();
        assert_eq!(named(&outcome, "goal"), 8);
        assert_eq!(named(&outcome, "goal objective"), 8, "one part meant twice counts once");
        assert_eq!(named(&outcome, "goal outcome"), 10, "nor again where it is said outright");
    }

    /// Listed every tool, a caller is never listed the two; on the tiered
    /// surface they come first, and only where something is left to find.
    #[test]
    fn the_full_surface_never_lists_the_two_and_the_tiered_one_lists_them_first() {
        use crate::config::ToolSurface;
        for caller in callers() {
            let held = held_to(every(), &caller);
            assert_eq!(listed_for(held.clone(), &caller, ToolSurface::Full), held);
            let tiered = listed_for(held.clone(), &caller, ToolSurface::Tiered);
            if tier_of(&caller).is_none() {
                assert_eq!(tiered, held);
                continue;
            }
            assert_eq!((tiered[0].name.as_str(), tiered[1].name.as_str()), (TOOL_FIND, TOOL_RUN));
            // Nothing left to find: no tool to find it with.
            let only: Vec<ToolSpec> = held.iter().filter(|tool| listed(&tool.name, &caller)).cloned().collect();
            let bare = listed_for(only.clone(), &caller, ToolSurface::Tiered);
            assert!(!bare.iter().any(|tool| META_TOOLS.contains(&tool.name.as_str())));
            assert_eq!(bare.len(), only.len());
        }
    }

    /// A core list's schema is whole: every `$ref` put in place and no
    /// `$defs` left. A place whose own keywords its definition has too is
    /// never written over (Phase 1 kept its `$ref` for that): both hold, as
    /// `allOf`. Inlined, a schema is cleaned as Phase 1 cleans one.
    #[test]
    fn a_schema_without_refs_keeps_what_both_a_place_and_its_type_say() {
        let schema = json!({
            "type": "object",
            "properties": {
                "short": { "$ref": "#/$defs/Name", "description": "Who." },
                "long": { "$ref": "#/$defs/Name", "minLength": 5, "description": "Who, at length." },
                "maybe": { "anyOf": [{ "$ref": "#/$defs/Name" }, { "type": "null" }] },
                "tree": { "$ref": "#/$defs/Tree" },
            },
            "$defs": {
                "Name": { "type": "string", "minLength": 3, "description": "A name." },
                "Tree": { "type": "object", "properties": { "under": { "$ref": "#/$defs/Tree" } } },
            },
        });
        let whole = without_refs(&schema);
        let text = whole.to_string();
        assert!(!text.contains("$ref") && !text.contains("$defs"), "{whole}");
        let properties = &whole["properties"];
        // No collision: put in place, both descriptions kept.
        assert_eq!(properties["short"]["type"], "string");
        assert_eq!(properties["short"]["minLength"], 3);
        assert!(properties["short"]["description"].as_str().unwrap().contains("Who.") && properties["short"]["description"].as_str().unwrap().contains("A name."), "{whole}");
        // A collision: both minimums hold, neither written over.
        let both = properties["long"]["allOf"].as_array().unwrap_or_else(|| panic!("{whole}"));
        assert_eq!((both[0]["minLength"].clone(), both[1]["minLength"].clone()), (json!(3), json!(5)), "{whole}");
        // A nullable place, cleaned: its type or null, no `anyOf` left.
        assert!(properties["maybe"].get("anyOf").is_none(), "{whole}");
        // A type that holds itself is followed once, then takes any value.
        assert_eq!(properties["tree"]["type"], "object");
        assert!(properties["tree"]["properties"]["under"].get("$ref").is_none());
        // A schema with nothing to put in place is as it was.
        let plain = json!({ "type": "object", "properties": { "a": { "type": "string" } } });
        assert_eq!(without_refs(&plain), plain);
        // Every listed tool of every caller: whole, and as it reads after
        // compacting again.
        for caller in callers().into_iter().filter(|caller| tier_of(caller).is_some()) {
            for tool in listed_for(held_to(every(), &caller), &caller, crate::config::ToolSurface::Tiered) {
                let text = tool.input.to_string();
                assert!(!text.contains("\"$ref\"") && !text.contains("\"$defs\""), "{caller:?}: {}", tool.name);
                assert_eq!(without_refs(&tool.input), tool.input, "{caller:?}: {}", tool.name);
            }
        }
    }

    /// A refusal of `tool_find`, `tool_run` or the node's own tool names
    /// no "nearest": nothing stands in for them.
    #[test]
    fn a_meta_tool_refused_names_no_nearest_tool() {
        let hive = held_to(every(), &AssistantCaller::Hive);
        for name in [TOOL_FIND, TOOL_RUN, WAIT_ON_BACKGROUND] {
            assert_eq!(not_one_of(name, &hive, &AssistantCaller::Hive), format!("`{name}` is not one of this thread's tools"));
        }
        assert!(not_one_of("queue_run_nxt", &hive, &AssistantCaller::Hive).contains("nearest of yours"));
    }

    /// A worker reaching for its Hive's Inbox notice tools is told whose
    /// they are, with no tool offered in their place (a board post is no
    /// notice); no other caller is told so, and who holds them is as it was.
    #[test]
    fn a_worker_reaching_for_a_notice_is_told_the_hive_posts_them() {
        let post = "only the project's Hive posts Inbox notices: hand finished work or deliverables back to your Hive";
        let withdraw = "only the project's Hive withdraws Inbox notices: ask your Hive to withdraw a stale notice";
        for name in ["notice_post", "notice_withdraw"] {
            assert!(HIVE_TOOLS.contains(&name) && !WORKER_TOOLS.contains(&name), "{name}");
        }
        for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }] {
            let held = held_to(every(), &caller);
            assert!(held.iter().any(|tool| tool.name == "board_post"));
            for (asked, hint) in [("notice_post", post), ("notice.post", post), ("notice-post", post), ("NOTICE_POST", post), (" notice_post ", post), ("notice_withdraw", withdraw), ("Notice.Withdraw", withdraw)] {
                assert!(!allowed(asked, &caller), "{asked}: {caller:?}");
                assert_eq!(not_one_of(asked, &held, &caller), format!("`{asked}` is not one of this thread's tools: {hint}"), "{caller:?}");
            }
            // Only those names.
            for asked in ["notice_dismiss", "notice", "notice_posts"] {
                assert_eq!(lookup_hint(asked, &held, &caller), None, "{asked}");
            }
            // Held, it is no one else's.
            let holding: Vec<ToolSpec> = every().into_iter().filter(|tool| tool.name == "notice_post").collect();
            assert_eq!(holding.len(), 1);
            assert_eq!(lookup_hint("notice.post", &holding, &caller), None);
        }
        let contact = AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into());
        for caller in [contact, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
            let held = held_to(every(), &caller);
            let without: Vec<ToolSpec> = held.iter().filter(|tool| !tool.name.starts_with("notice_")).cloned().collect();
            for asked in ["notice_post", "notice.post", "notice_withdraw", "NOTICE-WITHDRAW"] {
                assert_eq!(lookup_hint(asked, &held, &caller), None, "{asked}: {caller:?}");
                assert_eq!(lookup_hint(asked, &without, &caller), None, "{asked}: {caller:?}");
                let said = not_one_of(asked, &without, &caller);
                assert!(!said.contains("only the project's Hive") && !said.contains("your Hive"), "{caller:?}: {said}");
            }
        }
    }

    /// Wave 22B: `record_rows` asked for what a tool of its own reads names
    /// that tool in place of every collection, only to a caller that holds
    /// it, and only where the arguments could not be read.
    #[test]
    fn a_collection_a_tool_reads_is_answered_with_that_tool() {
        let hive = held_to(every(), &AssistantCaller::Hive);
        for (collection, reads) in COLLECTIONS_OF_A_TOOL {
            let asked = json!({ "collection": collection });
            assert!(serde_json::from_value::<pill_proto::reads::RowCollection>(json!(collection)).is_err(), "{collection}");
            let told = collection_of_a_tool("record_rows", &asked, ArgsWrong::Shape, &hive).unwrap();
            assert!(told.contains(&format!("read it with `{reads}`")) && !told.contains("unknown variant"), "{told}");
            assert_eq!(ArgsWrong::of_text(&told), ArgsWrong::Shape);
            let without: Vec<ToolSpec> = hive.iter().filter(|tool| tool.name != *reads).cloned().collect();
            assert_eq!(collection_of_a_tool("record_rows", &asked, ArgsWrong::Shape, &without), None);
            assert_eq!(collection_of_a_tool("record_rows", &asked, ArgsWrong::Refused, &hive), None);
            assert_eq!(collection_of_a_tool("items_closed", &asked, ArgsWrong::Shape, &hive), None);
        }
        for asked in [json!({ "collection": "bogus" }), json!({ "collection": 5 }), json!({}), Value::Null] {
            assert_eq!(collection_of_a_tool("record_rows", &asked, ArgsWrong::Shape, &hive), None, "{asked}");
        }
    }

    /// A name reaching to look rows up (`item_get`, `items_open`,
    /// `record_read`) is pointed at `record_rows` with its collection, and
    /// one for the check-in ledger at `project_check_in_state`: only ever
    /// where the caller holds that tool, never otherwise.
    #[test]
    fn a_lookup_name_refused_points_at_the_tool_that_reads_its_rows() {
        let hive = held_to(every(), &AssistantCaller::Hive);
        for caller in [&hive, &held_to(every(), &WORKER)] {
            assert!(caller.iter().any(|tool| tool.name == "record_rows"));
            for (asked, collection, one) in [
                ("item_get", "items", Some("itm_")),
                ("item_read", "items", Some("itm_")),
                ("item_list", "items", None),
                ("items_open", "items", None),
                ("items_list", "items", None),
                ("item_show", "items", Some("itm_")),
                ("thread_get", "threads", Some("thr_")),
                ("thread_read", "threads", Some("thr_")),
                ("ask_read", "asks", Some("ask_")),
                ("Outcome.Get", "outcomes", Some("out_")),
                ("roles-list", "roles", None),
                ("model_get", "models", None),
                ("connection_find", "connections", None),
                ("item_search", "items", None),
            ] {
                let said = not_one_of(asked, caller, &AssistantCaller::Hive);
                let hint = format!("`{asked}` is not one of this thread's tools: use `record_rows` with `collection: \"{collection}\"`");
                assert!(said.starts_with(&hint), "{said}");
                match one {
                    Some(prefix) => assert!(said.contains(&format!("(and `id: \"{prefix}...\"` for one row)")), "{said}"),
                    None => assert!(!said.contains("for one row"), "{said}"),
                }
                // Said once, in the hint, never again among the nearest.
                assert_eq!(said.matches("`record_rows`").count(), 1, "{said}");
            }
            for asked in ["record_read", "record_get", "record_list"] {
                let said = not_one_of(asked, caller, &AssistantCaller::Hive);
                assert!(said.starts_with(&format!("`{asked}` is not one of this thread's tools: use `record_rows` with its `collection`")), "{said}");
                assert!(!said.contains("for one row"), "{said}");
            }
        }
        // A real tool's name, written other ways, is that tool: no hint, and
        // the nearest names lead with it.
        let worker = held_to(every(), &WORKER);
        for (asked, real) in [("Threads_Search", "threads_search"), ("places-list", "places_list")] {
            assert!(worker.iter().any(|tool| tool.name == real), "{real}");
            let said = not_one_of(asked, &worker, &WORKER);
            assert!(!said.contains("record_rows"), "{said}");
            assert!(said.contains(&format!("; nearest of yours: `{real}` (")), "{said}");
        }
        // Names that read no rows are as they were.
        for asked in ["item_close", "itemget", "item_get_all", "wiki_get", "queue_run_nxt"] {
            assert!(!not_one_of(asked, &hive, &AssistantCaller::Hive).contains("use `record_rows`"), "{asked}");
        }
        // Not held, never said: nowhere in the answer.
        let without: Vec<ToolSpec> = hive.iter().filter(|tool| tool.name != "record_rows").cloned().collect();
        for asked in ["item_get", "item_read", "item_list", "items_open", "thread_get", "ask_read", "record_read", "record_rows_get"] {
            let said = not_one_of(asked, &without, &AssistantCaller::Hive);
            // The name asked is said back; nothing after it names the tool.
            let refused = format!("`{asked}` is not one of this thread's tools");
            assert!(said.starts_with(&refused), "{said}");
            assert!(!said[refused.len()..].contains("record_rows"), "{said}");
        }
        assert!(hive.iter().any(|tool| tool.name == "project_check_in_state"));
        assert!(hive.iter().any(|tool| tool.name == "project_set_check_in_ledger"));
        for asked in ["project_get_check_in_ledger", "get_check_in_ledger", "project_check_in_ledger"] {
            let said = not_one_of(asked, &hive, &AssistantCaller::Hive);
            assert!(said.starts_with(&format!("`{asked}` is not one of this thread's tools: read the check-in ledger with `project_check_in_state` (`project_set_check_in_ledger` writes it)")), "{said}");
            // Each tool the hint names, said once: never again among the nearest.
            for named in ["`project_check_in_state`", "`project_set_check_in_ledger`"] {
                assert_eq!(said.matches(named).count(), 1, "{named}: {said}");
            }
            // No writer held: none said.
            let reader: Vec<ToolSpec> = hive.iter().filter(|tool| tool.name != "project_set_check_in_ledger").cloned().collect();
            let said = not_one_of(asked, &reader, &AssistantCaller::Hive);
            assert!(said.starts_with(&format!("`{asked}` is not one of this thread's tools: read the check-in ledger with `project_check_in_state`")), "{said}");
            assert!(!said.contains("project_set_check_in_ledger"), "{said}");
            // No reader held: neither said.
            let neither: Vec<ToolSpec> = hive.iter().filter(|tool| !tool.name.starts_with("project_") || !tool.name.contains("check_in")).cloned().collect();
            let said = not_one_of(asked, &neither, &AssistantCaller::Hive);
            assert!(!said.contains("project_check_in_state") && !said.contains("project_set_check_in_ledger"), "{said}");
        }
    }

    /// Hill-Climb Wave 12A: a name reaching to read a job's state
    /// (`job_status`, 8x in rp23) points at `job_output` alone, never at
    /// `hub_status` or a tool that starts or stops a job, matched whole;
    /// without `job_output` held, the answer is what it was.
    #[test]
    fn a_job_status_name_refused_points_at_job_output_alone() {
        let hive = held_to(every(), &AssistantCaller::Hive);
        for (held, caller) in [(&hive, AssistantCaller::Hive), (&held_to(every(), &WORKER), WORKER)] {
            assert!(held.iter().any(|tool| tool.name == "job_output"));
            let mut asked_all: Vec<String> = JOB_STATUS_NAMES.iter().map(|name| (*name).to_owned()).collect();
            asked_all.extend(["Job-Status", "JOB.STATUS", " job_poll "].map(str::to_owned));
            for asked in &asked_all {
                let said = not_one_of(asked, held, &caller);
                assert_eq!(said, format!("`{asked}` is not one of this thread's tools: read a job's state and output with `job_output` (by its job id)"), "{asked}");
                // Only `job_output` is named: never `hub_status`, never a
                // tool that changes a job.
                let named: Vec<&str> = said.split('`').skip(3).step_by(2).collect();
                assert_eq!(named, vec!["job_output"], "{said}");
                for never in ["hub_status", "job_start", "job_stop", "job_cancel"] {
                    assert!(!said.contains(never), "{never}: {said}");
                }
            }
            // Without `job_output` held: no hint, the nearest names as ever.
            let without: Vec<ToolSpec> = held.iter().filter(|tool| tool.name != "job_output").cloned().collect();
            for asked in JOB_STATUS_NAMES {
                assert_eq!(lookup_hint(asked, &without, &caller), None, "{asked}");
                let said = not_one_of(asked, &without, &caller);
                let refused = format!("`{asked}` is not one of this thread's tools");
                let near = nearest(asked, &without);
                if near.is_empty() {
                    assert!(said == refused || said.starts_with(&format!("{refused}; nearest of yours: ")), "{said}");
                } else {
                    let listed: Vec<String> = near.iter().filter_map(|name| without.iter().find(|tool| tool.name == *name)).map(|tool| format!("`{}` ({})", tool.name, blurb(tool).replace('`', ""))).collect();
                    assert_eq!(said, format!("{refused}; nearest of yours: {}", listed.join("; ")), "{asked}");
                }
                assert!(!said.contains("job_output"), "{said}");
            }
            // A name held is never hinted, and fuzzy `job_` names are not
            // matched: only the whole names.
            assert_eq!(lookup_hint("job_output", held, &caller), None);
            for asked in ["job_statuses", "job_stat", "job", "jobstatus", "job_start_status"] {
                assert!(!not_one_of(asked, held, &caller).contains(": read a job's state"), "{asked}");
            }
        }
    }

    /// Hill-Climb Wave 18B (Cluster #4): `job_list` and `node_list` read
    /// their rows with `record_rows`, a job's state by name still reads
    /// `job_output` (and with no `job_output` held, no job's rows), a job
    /// stopped by another name still finds `job_stop` among the nearest, a
    /// node's `read`/`open`/`files`/exec-style names are as before, and
    /// `wiki_list` says `wiki_index` only where it is held.
    #[test]
    fn wave_18b_job_node_and_wiki_list_names_say_the_tool_that_reads_them() {
        let hive = held_to(every(), &AssistantCaller::Hive);
        for (held, caller) in [(&hive, AssistantCaller::Hive), (&held_to(every(), &WORKER), WORKER)] {
            for tool in ["record_rows", "job_output", "wiki_index"] {
                assert!(held.iter().any(|spec| spec.name == tool), "{tool}");
            }
            // A job's state, by name: `job_output`, before any job's rows.
            for asked in ["job_get", "job_status", "job_read"] {
                assert_eq!(lookup_hint(asked, held, &caller).as_deref(), Some("read a job's state and output with `job_output` (by its job id)"), "{asked}");
            }
            for (asked, collection, one) in [
                ("job_list", "jobs", None),
                ("jobs_list", "jobs", None),
                ("job_search", "jobs", None),
                ("job_show", "jobs", Some("job_")),
                ("node_list", "nodes", None),
                ("nodes_list", "nodes", None),
                ("Node.Find", "nodes", None),
                ("node_get", "nodes", Some("nod_")),
            ] {
                let said = not_one_of(asked, held, &caller);
                assert!(said.starts_with(&format!("`{asked}` is not one of this thread's tools: use `record_rows` with `collection: \"{collection}\"`")), "{said}");
                match one {
                    Some(prefix) => assert!(said.contains(&format!("(and `id: \"{prefix}...\"` for one row)")), "{said}"),
                    None => assert!(!said.contains("for one row"), "{said}"),
                }
                assert_eq!(said.matches("`record_rows`").count(), 1, "{said}");
            }
            // A job stopped by another name: no hint, the nearest names as
            // before (`job_kill`'s led by `job_stop`; `job_cancel`'s by the
            // other `*_cancel` tools, as ever).
            for asked in ["job_cancel", "job_kill"] {
                assert_eq!(lookup_hint(asked, held, &caller), None, "{asked}");
                let said = not_one_of(asked, held, &caller);
                assert!(!said.contains("record_rows"), "{said}");
                let listed: Vec<String> = nearest(asked, held).iter().filter_map(|name| held.iter().find(|tool| tool.name == *name)).map(|tool| format!("`{}` ({})", tool.name, blurb(tool).replace('`', ""))).collect();
                assert_eq!(said, format!("`{asked}` is not one of this thread's tools; nearest of yours: {}", listed.join("; ")), "{asked}");
            }
            if held.iter().any(|spec| spec.name == "job_stop") {
                assert_eq!(nearest("job_kill", held).first(), Some(&"job_stop"), "{:?}", nearest("job_kill", held));
            }
            // A node's file read or run: no hint, as before.
            for asked in ["node_read", "node_open", "node_files", "node_exec", "node_run", "node_shell"] {
                assert_eq!(lookup_hint(asked, held, &caller), None, "{asked}");
                assert!(!not_one_of(asked, held, &caller).contains("record_rows"), "{asked}");
            }
            // The wiki's pages listed: `wiki_index`, said once.
            let said = not_one_of("wiki_list", held, &caller);
            assert!(said.starts_with("`wiki_list` is not one of this thread's tools: list the wiki's pages with `wiki_index`"), "{said}");
            assert_eq!(said.matches("`wiki_index`").count(), 1, "{said}");
            for asked in ["wikis_list", "wiki_lists", "wiki_get"] {
                assert!(!lookup_hint(asked, held, &caller).is_some_and(|hint| hint.contains("wiki_index")), "{asked}: whole name only");
            }
            let without: Vec<ToolSpec> = held.iter().filter(|spec| spec.name != "wiki_index").cloned().collect();
            assert_eq!(lookup_hint("wiki_list", &without, &caller), None);
            assert!(!not_one_of("wiki_list", &without, &caller).contains("wiki_index"));
            // A job's state by name, with no `job_output` held: no job's rows.
            let without: Vec<ToolSpec> = held.iter().filter(|spec| spec.name != "job_output").cloned().collect();
            for asked in JOB_STATUS_NAMES {
                assert_eq!(lookup_hint(asked, &without, &caller), None, "{asked}");
            }
        }
    }

    /// Hill-Climb Wave 18B: every collection [`LOOKUP_NOUNS`] names is one
    /// `record_rows` reads, every id prefix one of an id's kind, and its
    /// hints are said only where `record_rows` is held.
    #[test]
    fn every_lookup_noun_names_a_record_rows_collection_and_needs_record_rows() {
        let hive = held_to(every(), &AssistantCaller::Hive);
        let without: Vec<ToolSpec> = hive.iter().filter(|spec| spec.name != "record_rows").cloned().collect();
        for (one, many, prefix) in LOOKUP_NOUNS {
            assert!(serde_json::from_value::<pill_proto::reads::RowCollection>(json!(many)).is_ok(), "`{many}` is no `record_rows` collection");
            if let Some(prefix) = prefix {
                assert!(pill_proto::ID_PREFIXES.iter().any(|(known, _)| known == prefix), "`{prefix}` is no id's prefix");
            }
            for asked in [format!("{one}_list"), format!("{many}_list"), format!("{one}_get"), format!("{many}_search")] {
                let said = lookup_hint(&asked, &hive, &AssistantCaller::Hive);
                // A real tool's name (`places_list`, `threads_search`) and a
                // job's state by name say no rows.
                if !JOB_STATUS_NAMES.contains(&asked.as_str()) && !hive.iter().any(|spec| spec.name == asked) {
                    assert!(said.as_deref().is_some_and(|hint| hint.contains(&format!("collection: \"{many}\""))), "{asked}: {said:?}");
                }
                let said = lookup_hint(&asked, &without, &AssistantCaller::Hive);
                assert!(said.as_deref().is_none_or(|hint| !hint.contains("record_rows")), "{asked}: {said:?}");
            }
        }
    }

    /// Hill-Climb Wave 18B (Cluster #3): `job_output`'s `from: 0` is read as
    /// `from: "head"` however the call came, by its own name, through
    /// `tool_run` (Claude Code's lazy tools; Antigravity's eager
    /// `mcp_pill_tool_run`) or `pill_call_tool` (Pi's `call_tool`): each unwraps to
    /// `job_output` before the one [`crate::tool_args::normalized`] reads
    /// it; and the schema it is served says only `"head"` and `"tail"`.
    #[test]
    fn job_output_from_zero_reads_as_head_on_every_way_in() {
        const JOB: &str = "job_01M9EP1RB5S2JDN5RBGCR35HKM";
        let args = json!({ "job": JOB, "from": 0, "after": 12 });
        for (tool, arguments) in [
            ("job_output", args.clone()),
            ("mcp_pill_tool_run", json!({ "name": "mcp_pill_job_output", "args": args.clone() })),
            (TOOL_RUN, json!({ "name": "job_output", "args": args.clone() })),
            (TOOL_RUN, json!({ "name": "mcp__pill__job_output", "arguments": args.clone() })),
            ("pill_call_tool", json!({ "name": "job_output", "args": args.clone() })),
            ("call_tool", json!({ "name": "pill:job_output", "arguments": args.clone() })),
        ] {
            let (mut inner, _) = unwrap_call(tool, arguments.clone());
            assert_eq!(inner.tool, "job_output", "{tool} {arguments}");
            let before = crate::tool_args::job_output_from_zero_hits();
            crate::tool_args::normalized(&inner.tool, &mut inner.arguments).unwrap_or_else(|why| panic!("{tool}: {why}"));
            assert_eq!(inner.arguments, json!({ "job": JOB, "from": "head", "after": 12 }), "{tool}");
            assert!(crate::tool_args::job_output_from_zero_hits() > before, "{tool}: counted");
            // Any other number, on every way in: refused, saying `after`.
            let mut wrong = inner.arguments.clone();
            wrong["from"] = json!(87302);
            let why = crate::tool_args::normalized(&inner.tool, &mut wrong).expect_err("refused");
            assert!(why.ends_with("for a byte offset pass `after: 87302`"), "{why}");
            assert_eq!(ArgsWrong::of_text(&why), ArgsWrong::Shape, "{why}");
        }
        let spec = all_registered().into_iter().find(|spec| spec.name == "job_output").expect("job_output");
        let from = spec.input["properties"]["from"].to_string();
        assert!(!from.contains("integer") && !from.contains("number"), "the schema says no number: {from}");
        assert!(spec.input.to_string().contains("\"head\"") && spec.input.to_string().contains("\"tail\""), "{}", spec.input);
    }

    /// A query word scores in a tool's name only as one of its parts or the
    /// start of one (Sidebar Pages S6 rebase): `view` is never found inside
    /// `review` or `preview`, so no `*_review` or `*_preview` tool leads a
    /// query for a View, while a part's start still counts (`sched`,
    /// `deliver`, and a plural's singular through `forms`).
    #[test]
    fn a_query_word_scores_in_a_name_only_as_a_part_or_a_parts_start() {
        let all = all_registered();
        let tool = |name: &str| all.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is a tool"));
        // What the name alone scores: less what its description adds.
        let named = |name: &str, query: &str| {
            let description = tool(name).description.to_lowercase();
            score(tool(name), query) - if forms(query).iter().any(|form| description.contains(form.as_str())) { 2 } else { 0 }
        };
        for name in ["wiki_review_start", "wiki_review_schedule_set", "deliverable_answer_review", "sandbox_preview"] {
            assert_eq!(named(name, "view"), 0, "`view` is no part of `{name}`");
        }
        assert_eq!(named("board_schedule", "sched"), 6, "a part's start");
        assert_eq!(named("deliverables_list", "deliver"), 6, "a part's start");
        assert_eq!(named("deliverables_list", "deliverables"), 10, "a whole part");
        assert_eq!(named("board_task_claim", "tasks"), 10, "a plural's singular is a whole part");
        assert_eq!(named("sidebar_page_guide", "guide"), 10);
        assert_eq!(named("thread_create", "read"), 0, "`read` is no part of `thread`");
    }

    /// Sidebar Pages S6 (itm_01M9P7255YT13YTKCR64S0ZAYX): the thirteen
    /// `sidebar_page_*` tools every tier is offered, and the four Home's and
    /// the owner's alone beside them (a View's bridge call, dataset and
    /// action run, lazy reads since TP-2, and `sidebar_page_auth`), stay
    /// unlisted under the tiered surface, and `tool_find` surfaces the two
    /// a thread starts from, the guide and the publish, within its five on
    /// the words a thread uses for a View. "Pin a deliverable" finds `deliverable_pin`
    /// first (pinning on a notice or an ask), whose words name
    /// `sidebar_page_upsert` for pinning on a sidebar.
    #[test]
    fn tool_find_surfaces_the_view_guide_and_publish_while_they_stay_unlisted() {
        let callers = [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner];
        for caller in callers {
            let held = held_to(all_registered(), &caller);
            let (listed_now, unlisted) = split(held, &caller);
            let mut views: Vec<&str> = unlisted.iter().map(|tool| tool.name.as_str()).filter(|name| name.starts_with("sidebar_page_")).collect();
            views.sort_unstable();
            let mut wanted: Vec<&str> = vec![
                "sidebar_page_guide",
                "sidebar_page_list",
                "sidebar_page_read",
                "sidebar_page_upsert",
                "sidebar_page_update_meta",
                "sidebar_page_archive",
                "sidebar_page_unarchive",
                "sidebar_page_revert",
                "sidebar_page_diagnostics",
                "sidebar_page_store_get",
                "sidebar_page_store_set",
                "sidebar_page_dataset_put",
                "sidebar_page_action_preflight",
                "sidebar_page_contract_store_list",
                "sidebar_page_contract_store_upsert",
            ];
            if matches!(caller, AssistantCaller::Work | AssistantCaller::Owner) {
                wanted.extend(["sidebar_page_call", "sidebar_page_dataset_get", "sidebar_page_action_run", crate::sign_in_tools::SIDEBAR_PAGE_AUTH]);
                // A View deleted for good, always asked of the member (TP-3).
                wanted.push("sidebar_page_delete");
            }
            wanted.sort_unstable();
            assert_eq!(views, wanted, "{caller:?}");
            assert!(!listed_now.iter().any(|tool| tool.name.starts_with("sidebar_page_")), "{caller:?}: a View tool is listed");
            let found = |query: &str| -> Vec<String> {
                let answer = find(&unlisted, &listed_now, query, None);
                answer["matches"].as_array().unwrap().iter().filter(|one| one.get("core").is_none()).map(|one| one["name"].as_str().unwrap().to_owned()).collect()
            };
            for query in ["sidebar view", "sidebar page", "sidebar guide", "persistent view"] {
                let names = found(query);
                assert!(names.len() <= FIND_MOST, "{caller:?} {query}: {names:?}");
                for wanted in ["sidebar_page_guide", "sidebar_page_upsert"] {
                    assert!(names.iter().any(|name| name == wanted), "{caller:?}: `{query}` finds {names:?}, not `{wanted}`");
                }
            }
            let names = found("pin deliverable");
            assert_eq!(names.first().map(String::as_str), Some("deliverable_pin"), "{caller:?}: {names:?}");
            let pin = unlisted.iter().find(|tool| tool.name == "deliverable_pin").unwrap();
            assert!(pin.description.contains("`sidebar_page_upsert`"), "{}", pin.description);
        }
        let upsert = every().into_iter().find(|tool| tool.name == "sidebar_page_upsert").unwrap();
        for said in ["persistent sidebar View", "never a throwaway diff, test or review", "read `sidebar_page_guide` first", "pin a `deliverable`", "`status: draft` suggests it once"] {
            assert!(upsert.description.contains(said), "{said:?}: {}", upsert.description);
        }
        let schema = upsert.input.to_string();
        assert!(schema.contains("at most 24 characters; no project name or `Dashboard`"), "{schema}");
        let create = every().into_iter().find(|tool| tool.name == "page_create").unwrap();
        assert!(create.description.starts_with("Create an evidence document") && !create.description.contains("a page"), "{}", create.description);
    }

    /// A query reading open rows of the record (a collection's noun and a
    /// read) scores `record_rows` above every tool sharing that noun alone,
    /// and is told it first (`core: true`) where a worker is listed it, in
    /// a family of the rows' or none; a write, a read of closed items or a
    /// family alone never is.
    #[test]
    fn a_read_of_the_records_rows_finds_record_rows_and_a_write_never() {
        for query in ["read item body", "item body", "get item", "open items", "list open asks", "list wakes", "list jobs", "show the task spec", "fetch outcome details", "check jobs", "job status", "find item", "item description", "list updated items", "list asks raised today", "list jobs started today"] {
            assert!(Query::new(query).reads_rows, "{query}");
        }
        for query in ["close item", "file item", "withdraw ask", "schedule wake", "closed items", "read closed items", "list done tasks", "read the wiki", "board"] {
            assert!(!Query::new(query).reads_rows, "{query}");
        }
        // `tool_find` leads with `threads_index` for threads; `open` or
        // `list` with a singular is a verb of another tool's (`open an
        // item`); a write, a job's log or a transcript is never a read of
        // rows.
        for query in [
            "list threads",
            "open threads",
            "open an item",
            "open an ask",
            "open a new thread",
            "open new item",
            "write the item spec",
            "start a full job",
            "file a task with the full spec",
            "read job log",
            "show job logs",
            "read job output",
            "read thread transcript",
            "update item status",
            "post the item spec",
            "change item status",
            "change the job status",
            "add item description",
        ] {
            assert!(!Query::new(query).reads_rows, "{query}");
        }
        // Threads read, however the query says it; never a search of them,
        // a write, closed ones, one thread, or another collection's rows.
        for query in ["list threads", "open threads", "show threads", "get threads", "threads list", "list my threads", "list running threads", "list project threads", "show project threads"] {
            assert!(Query::new(query).reads_threads, "{query}");
        }
        for query in ["find threads", "search threads", "threads", "list closed threads", "open new threads", "read threads transcript", "read thread", "list asks of my threads", "list items"] {
            assert!(!Query::new(query).reads_threads, "{query}");
        }
        assert!(Query::new("list asks of my threads").reads_rows);
        // A family of rows says the collection: a read alone reads it, a
        // write alone never.
        for (query, family) in [("read body", "item"), ("full body", "items"), ("show", "jobs"), ("open", "asks"), ("status", "job")] {
            assert!(Query::in_family(query, Some(family)).reads_rows, "{query} ({family})");
            assert!(!Query::new(query).reads_rows, "{query}: no collection without its family");
        }
        for (query, family) in [("write body", "item"), ("read log", "jobs"), ("read body", "wiki"), ("new", "item")] {
            assert!(!Query::in_family(query, Some(family)).reads_rows, "{query} ({family})");
        }
        assert!(["item", "items", "asks", "wake", "jobs", "outcomes"].iter().all(|family| family_of_rows(family)));
        assert!(!["board", "wiki", "deliverables", "sidebar_page"].iter().any(|family| family_of_rows(family)));
        let held = held_to(every(), &WORKER);
        let (listed_now, unlisted) = split(held, &WORKER);
        assert!(listed_now.iter().any(|tool| tool.name == RECORD_ROWS), "a tiered worker is listed record_rows");
        let rows = listed_now.iter().find(|tool| tool.name == RECORD_ROWS).unwrap();
        let closed = unlisted.iter().find(|tool| tool.name == "items_closed").unwrap();
        assert!(score(rows, "read item body") >= 16 && score(rows, "read item body") > score(closed, "read item body"));
        assert!(score(closed, "read closed items") > score(rows, "read closed items"));
        for (query, family) in [
            ("read item body", None),
            ("read item body", Some("item")),
            ("list open asks", Some("asks")),
            ("list wakes", None),
            ("list jobs", Some("job")),
            ("read body", Some("item")),
            ("full body", Some("item")),
            ("show", Some("jobs")),
            ("check jobs", None),
            ("job status", None),
            ("list updated items", None),
            ("list jobs of my threads", None),
        ] {
            let found = find(&unlisted, &listed_now, query, family);
            assert_eq!((&found["matches"][0]["name"], &found["matches"][0]["core"]), (&json!(RECORD_ROWS), &json!(true)), "`{query}` ({family:?}): {found}");
        }
        for (query, family) in [
            ("close item", None),
            ("close item", Some("item")),
            ("withdraw ask", Some("ask")),
            ("read closed items", None),
            ("", Some("item")),
            ("list threads", None),
            ("open threads", None),
            ("open an item", None),
            ("open an ask", None),
            ("open a new thread", None),
            ("open new item", None),
            ("write the item spec", None),
            ("start a full job", None),
            ("file a task with the full spec", None),
            ("read job log", None),
            ("show job logs", None),
            ("read thread transcript", None),
            ("write body", Some("item")),
            ("read log", Some("jobs")),
            ("change item status", None),
            ("change the job status", None),
            ("add item description", None),
        ] {
            let found = find(&unlisted, &listed_now, query, family);
            assert!(!found.to_string().contains("\"record_rows\""), "`{query}` ({family:?}): {found}");
        }
        assert_eq!(find(&unlisted, &listed_now, "read closed items", None)["matches"][0]["name"], "items_closed");
    }

    /// Foundations F1-A: `workflow_guide` is a hub tool in no tier's core
    /// list, unlisted for every thread of work (so no prompt pays for it)
    /// and found first by `tool_find` on the words a thread uses for it;
    /// never a contact's conversation's, whatever it may do.
    #[test]
    fn the_workflow_guide_tool_is_unlisted_findable_and_never_a_contacts() {
        let name = crate::workflow_guides::TOOL;
        assert!(hub_tools(None).iter().any(|tool| tool.name == name));
        assert!(hub_tools(Some(&["workflow.guide".to_owned()])).iter().any(|tool| tool.name == name));
        assert!(!hub_tools(Some(&["consult.model".to_owned()])).iter().any(|tool| tool.name == name));
        assert!(WORKER_TOOLS.contains(&name) && !HIVE_ONLY_TOOLS.contains(&name) && !OWNER_ONLY_TOOLS.contains(&name));
        for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
            assert!(allowed(name, &caller), "{caller:?}");
            assert!(!listed(name, &caller), "{caller:?}: never core");
            let (listed_now, unlisted) = split(held_to(all_registered(), &caller), &caller);
            assert!(!listed_now.iter().any(|tool| tool.name == name), "{caller:?}");
            assert!(unlisted.iter().any(|tool| tool.name == name), "{caller:?}");
            for query in ["workflow guide", "workflow_guide", "workflow defaults"] {
                let answer = find(&unlisted, &listed_now, query, None);
                let first = answer["matches"].as_array().and_then(|all| all.first()).and_then(|one| one["name"].as_str()).map(str::to_owned);
                assert_eq!(first.as_deref(), Some(name), "{caller:?} `{query}`: {answer}");
            }
            assert!(find_index(&unlisted).len() <= FIND_INDEX_BYTES);
        }
        let trusted = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
        let open = pill_proto::Capabilities { auto_reply: true, run_tools: true, a2a_enabled: true, ..trusted };
        for caps in [trusted, open] {
            let contact = AssistantCaller::Contact(caps.into());
            assert!(!allowed(name, &contact), "{contact:?}");
            assert!(!held_to(all_registered(), &contact).iter().any(|tool| tool.name == name), "{contact:?}");
        }
    }

    /// A call of a node's made `ago` ago, in `turn`.
    fn node_call(task: &tokio::task::JoinHandle<()>, turn: Option<u64>, ago: std::time::Duration) -> InFlight {
        let since = std::time::Instant::now().checked_sub(ago).expect("an instant that long ago");
        InFlight { tool: "board_read".into(), task: task.abort_handle(), stoppable: true, start: Arc::default(), timing: Arc::new(crate::record::CallTiming::new()), serial: 0, turn, since }
    }

    /// A call on the hub's socket made `ago` ago, in `turn`.
    fn socket_call(thread: &ThreadId, turn: Option<u64>, ago: std::time::Duration) -> SocketFlight {
        let since = std::time::Instant::now().checked_sub(ago).expect("an instant that long ago");
        SocketFlight { thread: thread.clone(), turn, since }
    }

    /// Only a thread's calls made in the turn asked about spare it, from its
    /// node or its socket alike; calls of an earlier turn, or of none, neither
    /// spare it nor, held long, take its sparing away; and the oldest call of
    /// the turn caps it, however young another of its calls is.
    #[tokio::test]
    async fn only_calls_of_the_turn_asked_about_spare_it_capped_by_the_oldest() {
        use std::time::Duration;
        let thread = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let other = ThreadId::parse("thr_01JD0000000000000000000012").unwrap();
        let most = Duration::from_secs(2);
        let (young, old) = (Duration::from_millis(10), Duration::from_secs(4));
        let task = tokio::spawn(std::future::pending::<()>());
        let key = |call: &str| (thread.clone(), call.to_owned());

        // Nothing held: not calling.
        let mut kept = Kept::default();
        assert!(!calling_in(&kept, &thread, 2, most));

        // (a) A node's call and a socket call of turn 2, each alone, spare it.
        kept.in_flight.insert(key("n1"), node_call(&task, Some(2), young));
        assert!(calling_in(&kept, &thread, 2, most));
        kept.in_flight.clear();
        kept.socket.insert(1, socket_call(&thread, Some(2), young));
        assert!(calling_in(&kept, &thread, 2, most));
        // Another thread's call spares nothing of this one's.
        assert!(!calling_in(&kept, &other, 2, most));
        kept.socket.clear();

        // (b) Calls of an earlier turn, or made with none running, never
        // spare turn 2, young or old...
        kept.in_flight.insert(key("n-earlier"), node_call(&task, Some(1), young));
        kept.socket.insert(2, socket_call(&thread, None, young));
        assert!(!calling_in(&kept, &thread, 2, most));
        // ...and, held past the most, never take turn 2's sparing away.
        kept.in_flight.insert(key("n-earlier-old"), node_call(&task, Some(1), old));
        kept.socket.insert(3, socket_call(&thread, None, old));
        kept.socket.insert(4, socket_call(&thread, Some(2), young));
        assert!(calling_in(&kept, &thread, 2, most));

        // (c) The oldest call of turn 2 caps it, even beside a younger one of
        // the same turn: from its node...
        kept.in_flight.insert(key("n-wedged"), node_call(&task, Some(2), old));
        assert!(!calling_in(&kept, &thread, 2, most));
        kept.in_flight.remove(&key("n-wedged"));
        assert!(calling_in(&kept, &thread, 2, most));
        // ...or on the socket.
        kept.socket.insert(5, socket_call(&thread, Some(2), old));
        assert!(!calling_in(&kept, &thread, 2, most));
        kept.socket.remove(&5);
        assert!(calling_in(&kept, &thread, 2, most));
        task.abort();
    }

    /// itm_01MAMYXYKMW19SANMJBV07116A: a question asked through a tool is
    /// known for its asker's own by the time its call answers, until the
    /// runner settles it; so an `op_wait` straight after the answer finds
    /// it, on a hub whose nodes keep no entry of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_question_asked_is_known_until_it_settles() {
        use pill_proto::{Command, Envelope, Output};
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!("pill-hub-tools-peer-asked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let mut threads = Vec::new();
        for title in ["Asker", "Peer"] {
            let create = Command::ThreadCreate(serde_json::from_value(json!({ "title": title })).unwrap());
            match hub.record.apply(Envelope::new(format!("peer-asked-{title}"), me.clone(), create)).await.unwrap().output {
                Output::Created { row } => threads.push(ThreadId::parse(&row.id).unwrap()),
                other => panic!("{other:?}"),
            }
        }
        let (asker, peer) = (threads[0].clone(), threads[1].clone());
        let (asked, error) = hub.tools.run_for_socket(&asker, false, "thread.ask_peer", json!({ "thread": peer, "text": "Which port?" }), "c1".into()).await;
        assert_eq!(error, None);
        let asked: Value = serde_json::from_str(&asked).unwrap();
        let question = asked["output"]["question"].as_str().expect("the question's id").to_owned();
        assert_eq!(hub.tools.peer_waits().asked_kept(), 1, "known as its call answers: {asked}");
        assert!(hub.tools.peer_waits().watch_op(&asker, &question).asked() && !hub.tools.peer_waits().watch_op(&peer, &question).asked(), "its asker's alone");

        let (_, error) = hub.tools.run_for_socket(&peer, false, "thread.answer_peer", json!({ "question": question, "text": "8443" }), "c2".into()).await;
        assert_eq!(error, None);
        let (said, error) = hub.tools.ops.call(&asker, "c3", crate::ops::WAIT, &AssistantCaller::Work, &json!({ "id": asked["op"], "wait_ms": 30_000 })).await;
        assert_eq!(error, None, "found straight after the answer");
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((said["status"].as_str(), said["answer"].as_str()), (Some("answered"), Some("8443")), "{said}");
        let settled = async {
            while hub.tools.peer_waits().asked_kept() != 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), settled).await.expect("let go as it settles");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent's `board_read` of one thread, as its harness calls it, is
    /// answered at once while every shared reader of the record is held by a
    /// long read and more wait behind them: whether it may call
    /// (`caller_if_it_may_call`), its board reader and its page are all read
    /// on the fast readers. A filtered read of the same thread waits its turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_agents_board_read_of_one_thread_is_answered_while_every_shared_reader_is_held() {
        use pill_proto::{BoardPostArgs, Command, Envelope, Output};
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!("pill-hub-tools-board-read-fast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let created = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = created(hub.record.apply(Envelope::new("tools-fast-project", me.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Work" })).unwrap()))).await.unwrap());
        let thread = created(hub.record.apply(Envelope::new("tools-fast-thread", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "project": project, "title": "Reads" })).unwrap()))).await.unwrap());
        let thread = ThreadId::parse(&thread).unwrap();
        let agent = Actor::Thread { thread: thread.clone() };
        let post = |key: &str, body: &str, reply: Option<u64>| {
            let args = BoardPostArgs { channel: reply.is_none().then(|| "dev/hub".to_owned()), thread: reply, body: body.into(), ..BoardPostArgs::default() };
            Envelope::new(key, agent.clone(), Command::BoardPost(args))
        };
        let root = match hub.record.apply(post("tools-fast-root", "A plan", None)).await.unwrap().output {
            Output::Board { board } => board.seq.expect("a seq"),
            other => panic!("{other:?}"),
        };
        hub.record.apply(post("tools-fast-reply", "One step", Some(root))).await.unwrap();
        let page = || json!({ "thread": root, "after": root, "view": "full" });
        // Answered when nothing holds the readers.
        let (content, error) = hub.tools.run_for_socket(&thread, true, "board.read", page(), "c0".into()).await;
        assert_eq!(error, None, "{content}");

        // Every shared reader held, and as many reads again waiting in line.
        let (held, long) = hold_every_shared_reader(&hub.record).await;

        let (content, error) = tokio::time::timeout(FAST_ANSWER, hub.tools.run_for_socket(&thread, true, "board.read", page(), "c1".into()))
            .await
            .expect("one thread's board_read is answered while every shared reader is held");
        assert_eq!(error, None, "{content}");
        assert!(content.contains("One step"), "{content}");
        // A filtered read of the same thread waits on the shared readers.
        let filtered = tokio::time::timeout(Duration::from_millis(300), hub.tools.run_for_socket(&thread, true, "board.read", json!({ "thread": root, "text": "step" }), "c2".into())).await;
        assert!(filtered.is_err(), "a filtered read waits on the shared readers: {filtered:?}");

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Foundations F4-A: `workflow_match` is, as `workflow_guide`, a hub
    /// tool in no tier's core list, unlisted for every thread of work and
    /// found first by `tool_find` on the words a thread uses for it, never
    /// a contact's conversation's; and it grows no core list and no
    /// `tool_find` family: every tier lists exactly what it listed without
    /// it, and its index says the `workflow` family it already said.
    #[test]
    fn the_workflow_match_tool_is_unlisted_findable_never_a_contacts_and_grows_no_core_list() {
        let name = crate::workflow_guides::MATCH_TOOL;
        assert_eq!(name, "workflow_match");
        assert!(hub_tools(None).iter().any(|tool| tool.name == name));
        assert!(hub_tools(Some(&["workflow.match".to_owned()])).iter().any(|tool| tool.name == name));
        assert!(!hub_tools(Some(&["workflow.guide".to_owned()])).iter().any(|tool| tool.name == name), "each named alone");
        assert!(!hub_tools(Some(&["consult.model".to_owned()])).iter().any(|tool| tool.name == name));
        assert!(WORKER_TOOLS.contains(&name) && !HIVE_ONLY_TOOLS.contains(&name) && !OWNER_ONLY_TOOLS.contains(&name));
        assert!(pill_proto::tool_run::HUB_OWN_TOOLS.contains(&name), "a node reads `tool_run` of it as the hub does");
        let without = |tools: Vec<ToolSpec>| tools.into_iter().filter(|tool| tool.name != name).collect::<Vec<_>>();
        let names = |tools: &[ToolSpec]| tools.iter().map(|tool| tool.name.clone()).collect::<std::collections::BTreeSet<_>>();
        for caller in [WORKER, AssistantCaller::Worker { drafts_outward: true }, AssistantCaller::Hive, AssistantCaller::Work, AssistantCaller::Owner] {
            assert!(allowed(name, &caller), "{caller:?}");
            assert!(!listed(name, &caller), "{caller:?}: never core");
            let (listed_now, unlisted) = split(held_to(all_registered(), &caller), &caller);
            assert!(!listed_now.iter().any(|tool| tool.name == name), "{caller:?}");
            assert!(unlisted.iter().any(|tool| tool.name == name), "{caller:?}");
            for query in ["workflow match", "workflow_match", "match workflow"] {
                let answer = find(&unlisted, &listed_now, query, None);
                let first = answer["matches"].as_array().and_then(|all| all.first()).and_then(|one| one["name"].as_str()).map(str::to_owned);
                assert_eq!(first.as_deref(), Some(name), "{caller:?} `{query}`: {answer}");
            }
            // `workflow_guide` keeps its own words.
            for query in ["workflow guide", "workflow_guide"] {
                let answer = find(&unlisted, &listed_now, query, None);
                let first = answer["matches"].as_array().and_then(|all| all.first()).and_then(|one| one["name"].as_str()).map(str::to_owned);
                assert_eq!(first.as_deref(), Some(crate::workflow_guides::TOOL), "{caller:?} `{query}`: {answer}");
            }
            // Zero core growth: the same core list, with it or without it.
            let (listed_before, unlisted_before) = split(held_to(without(all_registered()), &caller), &caller);
            assert_eq!(names(&listed_now), names(&listed_before), "{caller:?}: its core list is as it was");
            assert_eq!(families(&unlisted).keys().collect::<Vec<_>>(), families(&unlisted_before).keys().collect::<Vec<_>>(), "{caller:?}: no new family in `tool_find`'s index");
            assert!(find_index(&unlisted).len() <= FIND_INDEX_BYTES);
        }
        let trusted = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
        let open = pill_proto::Capabilities { auto_reply: true, run_tools: true, a2a_enabled: true, ..trusted };
        for caps in [trusted, open] {
            let contact = AssistantCaller::Contact(caps.into());
            assert!(!allowed(name, &contact), "{contact:?}");
            assert!(!held_to(all_registered(), &contact).iter().any(|tool| tool.name == name), "{contact:?}");
        }
        // Brief as sent: a short description, `query` required, `limit` 1 to 3.
        let spec = crate::workflow_guides::match_spec();
        assert!(spec.reads && spec.description.chars().count() <= TOOL_DESCRIPTION_CHARS);
        assert_eq!(spec.input["required"], json!(["query"]));
        assert_eq!((spec.input["properties"]["limit"]["minimum"].as_u64(), spec.input["properties"]["limit"]["maximum"].as_u64()), (Some(1), Some(3)));
    }
    /// A hub with a project, a thread of work in it, a page of its wiki and
    /// two board threads with a reply each, for the shared-reader tests of
    /// #52771: the hub, its folder, the thread and the two board roots.
    async fn a_hub_with_a_wiki_and_a_board(name: &str) -> (crate::Hub, std::path::PathBuf, ThreadId, Vec<u64>) {
        use pill_proto::{BoardPostArgs, Command, Envelope, Output};
        let dir = std::env::temp_dir().join(format!("pill-hub-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let created = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = created(hub.record.apply(Envelope::new(format!("{name}-project"), me.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Work" })).unwrap()))).await.unwrap());
        let thread = created(hub.record.apply(Envelope::new(format!("{name}-thread"), me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "project": project, "title": "Reads" })).unwrap()))).await.unwrap());
        let thread = ThreadId::parse(&thread).unwrap();
        let write = pill_proto::WikiWrite { project: Some(project.parse().unwrap()), slug: "ops/guide".into(), title: Some("Guide".into()), summary: Some("How it runs".into()), body: "Run it.".into(), ..Default::default() };
        hub.record.apply(Envelope::new(format!("{name}-wiki"), me.clone(), Command::WikiWrite(write))).await.unwrap();
        let agent = Actor::Thread { thread: thread.clone() };
        let post = |key: String, body: &str, reply: Option<u64>| {
            let args = BoardPostArgs { channel: reply.is_none().then(|| "dev/hub".to_owned()), thread: reply, body: body.into(), ..BoardPostArgs::default() };
            Envelope::new(key, agent.clone(), Command::BoardPost(args))
        };
        let mut roots = Vec::new();
        for r in 0..2 {
            // Each its own words: the same again is taken for a retry.
            let root = match hub.record.apply(post(format!("{name}-root-{r}"), &format!("Plan {r}"), None)).await.unwrap().output {
                Output::Board { board } => board.seq.expect("a seq"),
                other => panic!("{other:?}"),
            };
            hub.record.apply(post(format!("{name}-reply-{r}"), "One step", Some(root))).await.unwrap();
            roots.push(root);
        }
        (hub, dir, thread, roots)
    }

    /// Every shared reader of `record` held by a long read, and as many
    /// reads again waiting behind them: let go by storing `false`.
    async fn hold_every_shared_reader(record: &crate::record::Record) -> (Arc<std::sync::atomic::AtomicBool>, Vec<tokio::task::JoinHandle<Result<(), crate::record::RecordError>>>) {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::{Duration, Instant};
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..record.readers() * 2)
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        // Both: the last of the reads may still be on their way into the
        // queue once every reader is held.
        while (inside.load(Ordering::SeqCst) != record.readers() || record.read_queue_depth() < record.readers()) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let (inside, waiting, readers) = (inside.load(Ordering::SeqCst), record.read_queue_depth(), record.readers());
        assert_eq!(inside, readers, "every shared reader held: {inside} of {readers}, {waiting} waiting");
        assert!(waiting >= readers, "and as many waiting behind them: {waiting} waiting, {readers} readers");
        (held, long)
    }

    /// How long a call on the short readers may take while every shared
    /// reader is held. The readers are let go only once it has answered, so
    /// one that waits on them never does, however long this is: it only
    /// leaves a loaded machine room.
    const FAST_ANSWER: std::time::Duration = std::time::Duration::from_secs(5);

    /// Waits for the short readers to have taken every read queued for them:
    /// the hub's own may be passing through at any moment. One that stays
    /// queued fails.
    async fn wait_fast_read_queue_drained(record: &crate::record::Record) {
        use std::time::{Duration, Instant};
        let until = Instant::now() + Duration::from_secs(2);
        while record.fast_read_queue_depth() != 0 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(record.fast_read_queue_depth(), 0, "the short reads' queue drains");
    }

    /// A thread's direct call of `tool`, as its node sends it: admitted
    /// ([`Tools::admit`]) and done as any call is.
    async fn direct_call(tools: &Tools, thread: &ThreadId, call: &str, tool: &str, arguments: Value) -> (String, Option<String>) {
        let frame = ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: 1_900_000_000_000 };
        let Ran { content, error, .. } = Box::pin(tools.timed_run(&frame, &Via::Direct, Arc::new(crate::record::CallTiming::new()), &CallStart::default())).await;
        (content, error)
    }

    /// #52771 (the Crpko burst): with every shared reader held by a long
    /// read and more waiting behind them, a thread's `tool_find`, its
    /// `wiki_read` of a page (and of a missing one, with its folder's
    /// hint) and its `board_read` of a batch of threads, sent at once, are
    /// all answered, on the short readers alone; its
    /// `wiki_index` still waits its turn on the shared ones.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn tool_find_wiki_read_and_a_threads_batch_are_answered_while_every_shared_reader_is_held() {
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        let (hub, dir, thread, roots) = a_hub_with_a_wiki_and_a_board("burst").await;
        let tools = &hub.tools;
        // Answered when nothing holds the readers.
        let (found, error) = direct_call(tools, &thread, "f0", TOOL_FIND, json!({ "query": "wiki page" })).await;
        assert_eq!(error, None, "{found}");
        assert!(found.contains("matches"), "{found}");
        let (page, error) = tools.run_for_socket(&thread, true, "wiki.read", json!({ "slug": "ops/guide" }), "w0".into()).await;
        assert_eq!(error, None, "{page}");

        let (held, long) = hold_every_shared_reader(&hub.record).await;
        let burst = async {
            tokio::join!(
                direct_call(tools, &thread, "f1", TOOL_FIND, json!({ "query": "wiki page" })),
                tools.run_for_socket(&thread, true, "wiki.read", json!({ "slug": "ops/guide" }), "w1".into()),
                tools.run_for_socket(&thread, true, "wiki.read", json!({ "slug": "ops/nope" }), "w2".into()),
                tools.run_for_socket(&thread, true, "board.read", json!({ "threads": roots, "view": "full" }), "b1".into()),
            )
        };
        let (found, page, missing, batch) = tokio::time::timeout(FAST_ANSWER, burst).await.expect("the burst is answered while every shared reader is held");
        assert_eq!(found.1, None, "{}", found.0);
        assert!(found.0.contains("matches"), "{}", found.0);
        assert_eq!(page.1, None, "{}", page.0);
        assert!(page.0.contains("Run it."), "{}", page.0);
        let why = missing.1.expect("a missing page is refused");
        assert!(why.contains("no page `ops/nope`") && why.contains("under `ops/`: `ops/guide`"), "{why}");
        assert_eq!(batch.1, None, "{}", batch.0);
        let batch: Value = serde_json::from_str(&batch.0).unwrap();
        assert_eq!(batch["threads"].as_array().map(Vec::len), Some(2), "{batch}");
        wait_fast_read_queue_drained(&hub.record).await;
        // The wiki's index reads every page: it waits on the shared readers.
        let index = tokio::time::timeout(Duration::from_millis(300), tools.run_for_socket(&thread, true, "wiki.index", json!({}), "i1".into())).await;
        assert!(index.is_err(), "wiki_index waits on the shared readers: {index:?}");

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #52771: `tool_find` reads on the short readers alone, so a shared
    /// read queue past `max_read_queue` never turns it away as `hub_busy`,
    /// while any other call still is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn tool_find_is_admitted_while_the_shared_read_queue_is_past_its_cap() {
        use std::sync::atomic::Ordering;

        let (hub, dir, thread, _roots) = a_hub_with_a_wiki_and_a_board("admit").await;
        let tools = &hub.tools;
        tools.set_limits(ToolLimits { max_read_queue: 2, ..ToolLimits::default() });
        let (held, long) = hold_every_shared_reader(&hub.record).await;
        assert!(hub.record.read_queue_depth() >= 3, "{}", hub.record.read_queue_depth());
        wait_fast_read_queue_drained(&hub.record).await;

        let (content, error) = direct_call(tools, &thread, "r1", "reply_formats", json!({})).await;
        let why = error.unwrap_or_else(|| panic!("another call is turned away: {content}"));
        assert!(why.contains("hub_busy"), "{why}");

        let (found, error) = tokio::time::timeout(FAST_ANSWER, direct_call(tools, &thread, "f1", TOOL_FIND, json!({ "query": "wiki page" }))).await.expect("tool_find is answered while every shared reader is held");
        assert_eq!(error, None, "{found}");
        assert!(found.contains("matches"), "{found}");
        let log = tools.call_log_for_tests();
        assert!(!log.iter().any(|line| line.contains("hub_busy") && line.contains("tool=tool_find")), "{log:?}");

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
