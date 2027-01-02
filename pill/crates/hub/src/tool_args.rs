//! A tool call's arguments, read against the tool's schema before the hub
//! acts on them (B104).
//!
//! Some harnesses call a tool through an untyped wrapper that sends every
//! nested object or list as a JSON string: `"labels": "{\"k\":\"v\"}"`
//! where the tool takes `"labels": {"k": "v"}`. Serde refuses those, and
//! the agent is left retrying a call it wrote correctly. So where the
//! schema takes an object or a list, and never a string, a string that is
//! one whole JSON object (or list) is read as that value, and what is in
//! it is read the same way.
//!
//! Nothing else is touched. A field whose schema allows a string (`body`,
//! `title`, `note`), or anything at all (`board_post`'s `data`), keeps its
//! string however JSON-like. A string that is not clean JSON stays as it
//! was, so serde still refuses it with its own error. Local `$ref`s
//! (`#/$defs/..`, `#/definitions/..`) are followed and `anyOf`/`oneOf` read
//! as every branch they name. `allOf` reads as every branch too, but for a
//! branch that allows anything as a whole (a description beside a `$ref`),
//! which narrows nothing; a branch that allows anything only in one of its
//! alternatives is kept whole, and so is that "anything". Where the
//! reading is unsure it fails closed, as "anything", so nothing is
//! unwrapped: a `$ref` that names itself or goes nowhere, a schema or a
//! value nested past [`MOST_DEPTH`], more than [`MOST_BRANCHES`] branches,
//! and a field or item that a branch allowing anything leaves open.

use pill_proto::tool_run::keys_listed;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};

/// How deep a value is read, and how deep a schema's branches and `$ref`s
/// are followed for one value.
pub(crate) const MOST_DEPTH: usize = 64;
/// The most branches one value is read against: past them it reads as
/// anything.
pub(crate) const MOST_BRANCHES: usize = 512;

/// A schema allowing anything: what an unreadable or cyclic branch reads as.
static ANY: Value = Value::Bool(true);

/// `arguments` with every object or list sent as a JSON string, where
/// `schema` takes an object or a list and no string, read as that value.
pub fn coerced(schema: &Value, mut arguments: Value) -> Value {
    coerce(&mut arguments, &[schema], schema, 0);
    arguments
}

/// A tool's schema kept only as far as [`coerced`] looks at it, as JSON
/// text: read again for a call that sent something it may change, which few
/// do. Hundreds of whole ones kept as read held the hub megabytes, most of it
/// what they say in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoerceSchema(Box<str>);

impl CoerceSchema {
    pub fn of(schema: &Value) -> CoerceSchema {
        CoerceSchema(shape_of(schema).to_string().into())
    }

    /// The schema as kept: anything, should it not read.
    pub(crate) fn schema(&self) -> Value {
        serde_json::from_str(&self.0).unwrap_or(Value::Bool(true))
    }

    /// `arguments` as [`coerced`] reads them against the whole schema.
    pub fn coerced(&self, arguments: Value) -> Value {
        if holds_json_text(&arguments) {
            coerced(&self.schema(), arguments)
        } else {
            arguments
        }
    }
}

/// Whether a value holds a string [`unwrapped`] might read: with none, there
/// is nothing in it to coerce.
fn holds_json_text(value: &Value) -> bool {
    match value {
        Value::String(text) => text.trim_start().starts_with(['{', '[']),
        Value::Array(items) => items.iter().any(holds_json_text),
        Value::Object(fields) => fields.values().any(holds_json_text),
        _ => false,
    }
}

/// `schema` with the keywords coercion reads alone. Each is kept where it is,
/// so a `$ref` still finds what it names; every name of a property or a
/// definition is kept, whatever it is called (`description`, `default`).
fn shape_of(schema: &Value) -> Value {
    let Value::Object(map) = schema else { return schema.clone() };
    let each = |schemas: &Value| match schemas {
        Value::Object(named) => Value::Object(named.iter().map(|(name, schema)| (name.clone(), shape_of(schema))).collect()),
        other => other.clone(),
    };
    let one_or_all = |schemas: &Value| match schemas {
        Value::Array(all) => Value::Array(all.iter().map(shape_of).collect()),
        one => shape_of(one),
    };
    let kept = map.iter().filter_map(|(keyword, said)| {
        let said = match keyword.as_str() {
            "$ref" | "type" | "enum" | "const" => said.clone(),
            "properties" | "patternProperties" | "$defs" | "definitions" => each(said),
            "anyOf" | "oneOf" | "allOf" | "items" | "prefixItems" | "additionalItems" | "unevaluatedItems" | "additionalProperties" | "unevaluatedProperties" => one_or_all(said),
            _ => return None,
        };
        Some((keyword.clone(), said))
    });
    Value::Object(kept.collect())
}

/// What a set of schemas lets a value be, as far as coercion cares.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Kinds {
    object: bool,
    array: bool,
    string: bool,
    /// Anything at all: no type said, a freeform schema, an unreadable one.
    any: bool,
}

impl Kinds {
    fn add(&mut self, other: Kinds) {
        self.object |= other.object;
        self.array |= other.array;
        self.string |= other.string;
        self.any |= other.any;
    }

    /// Whether a string may be read as an object or a list: only where one
    /// is wanted and a string never is.
    fn unwraps(&self) -> bool {
        (self.object || self.array) && !self.string && !self.any
    }
}

fn coerce(value: &mut Value, schemas: &[&Value], root: &Value, depth: usize) {
    if depth > MOST_DEPTH || schemas.is_empty() {
        return;
    }
    let mut branches = Vec::new();
    for schema in schemas {
        leaves(schema, root, &mut branches, &mut Vec::new(), 0);
    }
    let mut kinds = Kinds::default();
    for branch in &branches {
        kinds.add(kinds_of(branch));
    }
    if let Value::String(text) = value {
        if kinds.unwraps() {
            if let Some(read) = unwrapped(text, kinds) {
                *value = read;
            }
        }
    }
    match value {
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                let mut wanted = Vec::new();
                for branch in &branches {
                    property_schema(branch, key, &mut wanted);
                }
                coerce(field, &wanted, root, depth + 1);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter_mut().enumerate() {
                let mut wanted = Vec::new();
                for branch in &branches {
                    item_schema(branch, index, &mut wanted);
                }
                coerce(item, &wanted, root, depth + 1);
            }
        }
        _ => {}
    }
}

/// A string that is one whole JSON object (or list), where `kinds` wants
/// one: that value. Anything else, nothing.
fn unwrapped(text: &str, kinds: Kinds) -> Option<Value> {
    let trimmed = text.trim();
    let opens_object = kinds.object && trimmed.starts_with('{');
    let opens_array = kinds.array && trimmed.starts_with('[');
    if !opens_object && !opens_array {
        return None;
    }
    match serde_json::from_str::<Value>(trimmed).ok()? {
        read @ Value::Object(_) if opens_object => Some(read),
        read @ Value::Array(_) if opens_array => Some(read),
        _ => None,
    }
}

/// The schemas `schema` stands for, through `$ref`, `anyOf`, `oneOf` and
/// `allOf`: the ones that say what a value is. Past [`MOST_BRANCHES`] the
/// rest is not read, and [`ANY`] stands for it: a branch not read might
/// allow a string.
fn leaves<'a>(schema: &'a Value, root: &'a Value, out: &mut Vec<&'a Value>, refs: &mut Vec<&'a str>, depth: usize) {
    if out.len() >= MOST_BRANCHES {
        out.push(&ANY);
        return;
    }
    if depth > MOST_DEPTH {
        out.push(&ANY);
        return;
    }
    let Value::Object(map) = schema else {
        out.push(schema);
        return;
    };
    let mut composed = false;
    if let Some(reference) = map.get("$ref") {
        composed = true;
        match reference.as_str().and_then(|r| target(root, r).map(|t| (r, t))) {
            // A `$ref` met again while reading one value names itself:
            // nothing more is learnt from it.
            Some((reference, _)) if refs.contains(&reference) => out.push(&ANY),
            Some((reference, target)) => {
                refs.push(reference);
                leaves(target, root, out, refs, depth + 1);
                refs.pop();
            }
            None => out.push(&ANY),
        }
    }
    for keyword in ["anyOf", "oneOf"] {
        if let Some(branches) = map.get(keyword) {
            composed = true;
            match branches.as_array() {
                Some(branches) => branches.iter().for_each(|branch| leaves(branch, root, out, refs, depth + 1)),
                None => out.push(&ANY),
            }
        }
    }
    if let Some(branches) = map.get("allOf") {
        composed = true;
        match branches.as_array() {
            // Every branch holds at once: one that allows anything as a
            // whole (a description beside a `$ref`) narrows nothing and is
            // left out. One that allows anything in only some of its
            // alternatives is kept whole, its "anything" too.
            Some(branches) => {
                for branch in branches {
                    let mut said = Vec::new();
                    leaves(branch, root, &mut said, refs, depth + 1);
                    if !said.iter().all(|leaf| kinds_of(leaf).any) {
                        out.extend(said);
                    }
                    if out.len() > MOST_BRANCHES {
                        out.push(&ANY);
                        break;
                    }
                }
            }
            None => out.push(&ANY),
        }
    }
    if !composed || says_a_shape(map) {
        out.push(schema);
    }
}

/// Whether a schema says something of a value's shape itself, beside any
/// branches it names.
fn says_a_shape(map: &Map<String, Value>) -> bool {
    ["type", "const", "enum", "properties", "additionalProperties", "patternProperties", "items", "prefixItems"].iter().any(|key| map.contains_key(*key))
}

/// The schema a local `$ref` names: `#`, `#/$defs/..`, `#/definitions/..`
/// or any JSON pointer into the root.
fn target<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    let pointer = reference.strip_prefix('#')?;
    if pointer.is_empty() {
        return Some(root);
    }
    root.pointer(pointer)
}

/// What one schema (already through its branches) lets a value be.
fn kinds_of(schema: &Value) -> Kinds {
    let mut kinds = Kinds::default();
    let map = match schema {
        Value::Bool(true) => {
            kinds.any = true;
            return kinds;
        }
        Value::Object(map) => map,
        // `false`, or something that is no schema: no value.
        _ => return kinds,
    };
    match map.get("type") {
        Some(Value::String(name)) => add_type(&mut kinds, name),
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).for_each(|name| add_type(&mut kinds, name)),
        Some(_) => kinds.any = true,
        None => {
            let mut values: Vec<&Value> = map.get("enum").and_then(Value::as_array).map(|list| list.iter().collect()).unwrap_or_default();
            values.extend(map.get("const"));
            if map.contains_key("enum") || map.contains_key("const") {
                for value in values {
                    match value {
                        Value::String(_) => kinds.string = true,
                        Value::Object(_) => kinds.object = true,
                        Value::Array(_) => kinds.array = true,
                        _ => {}
                    }
                }
            } else {
                // No type said: a freeform schema, never coerced.
                kinds.any = true;
            }
        }
    }
    kinds
}

fn add_type(kinds: &mut Kinds, name: &str) {
    match name {
        "object" => kinds.object = true,
        "array" => kinds.array = true,
        "string" => kinds.string = true,
        _ => {}
    }
}

/// What a keyword that holds the rest of an object's fields or a list's
/// items (`additionalProperties`, `unevaluatedProperties`,
/// `additionalItems`, `unevaluatedItems`) gives one of them: its schema,
/// [`ANY`] for `true`, nothing for `false` (none is allowed).
fn rest<'a>(more: &'a Value, out: &mut Vec<&'a Value>) {
    match more {
        Value::Bool(false) => {}
        Value::Bool(true) => out.push(&ANY),
        more => out.push(more),
    }
}

/// The schema one branch gives a field `key` of an object, if it reads one:
/// its property, else its `additionalProperties` (or
/// `unevaluatedProperties`). A branch that allows anything, or an object
/// whose fields it says nothing of (no `properties`), leaves the field open
/// ([`ANY`]); so does one with `patternProperties`, which are not matched
/// here. A field a branch with `properties` does not name is left to the
/// other branches (serde skips what a struct does not name), and a branch
/// that is no object gives nothing.
fn property_schema<'a>(branch: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    let map = match branch {
        Value::Object(map) => map,
        Value::Bool(true) => return out.push(&ANY),
        _ => return,
    };
    if let Some(field) = map.get("properties").and_then(|properties| properties.get(key)) {
        out.push(field);
        return;
    }
    if map.contains_key("patternProperties") {
        return out.push(&ANY);
    }
    if let Some(more) = map.get("additionalProperties").or_else(|| map.get("unevaluatedProperties")) {
        return rest(more, out);
    }
    let kinds = kinds_of(branch);
    if kinds.any || (kinds.object && !map.contains_key("properties")) {
        out.push(&ANY);
    }
}

/// The schema one branch gives a list's item at `index`: `prefixItems`,
/// then `items` (a list of schemas being the older tuple form, followed by
/// `additionalItems`), then `unevaluatedItems`. A branch that allows
/// anything, or a list whose items it says nothing of, leaves the item
/// open ([`ANY`]); a branch that is no list gives nothing.
fn item_schema<'a>(branch: &'a Value, index: usize, out: &mut Vec<&'a Value>) {
    let map = match branch {
        Value::Object(map) => map,
        Value::Bool(true) => return out.push(&ANY),
        _ => return,
    };
    let prefix = map.get("prefixItems").and_then(Value::as_array);
    if let Some(item) = prefix.and_then(|prefix| prefix.get(index)) {
        out.push(item);
        return;
    }
    match map.get("items") {
        Some(Value::Array(tuple)) => match tuple.get(index) {
            Some(item) => out.push(item),
            None => match map.get("additionalItems").or_else(|| map.get("unevaluatedItems")) {
                Some(more) => rest(more, out),
                None => out.push(&ANY),
            },
        },
        Some(item) => rest(item, out),
        None => match map.get("unevaluatedItems") {
            Some(more) => rest(more, out),
            None => {
                let kinds = kinds_of(branch);
                if kinds.any || kinds.array {
                    out.push(&ANY);
                }
            }
        },
    }
}

/// The most bytes [`kinds_at`]'s words take, each in backticks.
const KINDS_SAID: usize = 320;

/// The words `field` takes at `at` in a tool's arguments
/// (`parts[0]`, empty at their top), each in backticks, where the schema holds
/// it to two or more: what tells a union's kinds apart, whether each kind is
/// a branch of its own (`oneOf`) or all are said flat, as one `enum`
/// (`ask_raise`'s `parts`). As the schema lists them, as many as fit
/// [`KINDS_SAID`], then `+N more`. None where the schema does not say
/// (`ask_raise`'s `blocks`, an open branch).
pub(crate) fn kinds_at(schema: &Value, at: &str, field: &str) -> Vec<String> {
    let mut branches = branches_of(schema, &[schema]);
    for step in at.split(['.', '[']).filter(|step| !step.is_empty()) {
        let mut inner = Vec::new();
        for branch in &branches {
            match step.strip_suffix(']') {
                Some(index) => index.parse().into_iter().for_each(|index| item_schema(branch, index, &mut inner)),
                None => property_schema(branch, step, &mut inner),
            }
        }
        branches = branches_of(schema, &inner);
    }
    let mut kinds: Vec<&str> = Vec::new();
    for branch in &branches {
        let mut held = Vec::new();
        property_schema(branch, field, &mut held);
        let words = branches_of(schema, &held).into_iter().flat_map(|one| one.get("const").into_iter().chain(one.get("enum").and_then(Value::as_array).into_iter().flatten()));
        for word in words.filter_map(Value::as_str) {
            if !kinds.contains(&word) {
                kinds.push(word);
            }
        }
    }
    if kinds.len() < 2 {
        return Vec::new();
    }
    let (mut said, mut used) = (Vec::new(), 0);
    for word in &kinds {
        used += word.len() + 4;
        if used > KINDS_SAID {
            said.push(format!("+{} more", kinds.len() - said.len()));
            break;
        }
        said.push(format!("`{word}`"));
    }
    said
}

/// The value sent at `at` in a call's arguments, `at` as [`kinds_at`] reads
/// it. None where they hold nothing there, or hold it as JSON text.
pub(crate) fn sent_at<'a>(sent: &'a Value, at: &str) -> Option<&'a Value> {
    at.split(['.', '[']).filter(|step| !step.is_empty()).try_fold(sent, |value, step| match step.strip_suffix(']') {
        Some(index) => value.get(index.parse::<usize>().ok()?),
        None => value.get(step),
    })
}

/// The branches `schemas` stand for together ([`leaves`]).
fn branches_of<'a>(root: &'a Value, schemas: &[&'a Value]) -> Vec<&'a Value> {
    let mut out = Vec::new();
    for schema in schemas {
        leaves(schema, root, &mut out, &mut Vec::new(), 0);
    }
    out
}

// ------------------------------------------- where an argument went wrong
//
// Serde's own error names what is wrong but not where: `missing field
// `kind`` from `ask.raise` could be any part, block, attachment or brief
// line (B114). Read with `serde_path_to_error`, an error names the path to
// it first: `parts[0]: missing field `kind``. A command is read by its
// arguments' own type, not through the tagged `Command` (which buffers its
// arguments and loses the path), in one pass over the owned arguments.

/// `args` read as `T`, an error naming where in them it went wrong, with
/// what it quotes of them cut and made plain ([`said`]).
pub(crate) fn from_args<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, serde_json::Error> {
    let sent = holds_null_list(&args).then(|| args.clone());
    serde_path_to_error::deserialize(args).map_err(|err| {
        let why = sent.and_then(|sent| null_listed::<T>(err.path(), sent)).unwrap_or_else(|| said(err));
        <serde_json::Error as serde::de::Error>::custom(why)
    })
}

/// Where in `raw` reading it as `T` fails with `expected_error`, serde's own
/// words: for a file's error already said without its field (a plugin's
/// manifest, by its `from_json`). None where it reads, fails otherwise, or
/// fails at its top. The path alone, never `T` nor serde's words, so nothing
/// reads a caller's arguments by it past [`from_args`], and
/// `serde_path_to_error` stays in this file. Its names are the file's own,
/// whole (`$schema`, `adapters.work.items@1`), never made plain as [`at`]'s
/// are: whoever reads the error looks for them there.
pub(crate) fn error_path_for<T: serde::de::DeserializeOwned>(raw: &Value, expected_error: &str) -> Option<String> {
    match serde_path_to_error::deserialize::<_, T>(raw) {
        Err(err) if err.inner().to_string() == expected_error => at_verbatim(err.path()),
        _ => None,
    }
}

/// A path as far as it is known, every name in it as it was written: for
/// [`error_path_for`] alone. None at the top.
fn at_verbatim(path: &serde_path_to_error::Path) -> Option<String> {
    use serde_path_to_error::Segment;
    let mut at = String::new();
    for segment in path {
        match segment {
            Segment::Seq { index } => at.push_str(&format!("[{index}]")),
            Segment::Map { key: name } | Segment::Enum { variant: name } => {
                if !at.is_empty() {
                    at.push('.');
                }
                at.push_str(name);
            }
            Segment::Unknown => break,
        }
    }
    (!at.is_empty()).then_some(at)
}

/// The most characters of one step of a path said: past any field of the
/// protocol's (35 the longest), so only a map's key, the caller's own text,
/// is ever cut.
const PATH_SEGMENT_CHARS: usize = 48;
/// The most steps of a path said.
const PATH_SEGMENTS_MOST: usize = 16;

/// A path worth saying, as far as it is known (`parts[0].blocks[1]`): none
/// at the arguments' top. Past a value serde buffered (a flattened field, a
/// tagged enum's body) the path is unknown, and stops there.
fn at(path: &serde_path_to_error::Path) -> Option<String> {
    at_segments(&path.iter().collect::<Vec<_>>())
}

/// [`at`], of a path's steps: the first [`PATH_SEGMENTS_MOST`] of them, a
/// `…` where more are known, each name made plain ([`plain_segment`]).
fn at_segments(segments: &[&serde_path_to_error::Segment]) -> Option<String> {
    use serde_path_to_error::Segment;
    let mut at = String::new();
    for (step, segment) in segments.iter().enumerate() {
        let more = step == PATH_SEGMENTS_MOST;
        match segment {
            Segment::Seq { .. } if more => at.push('…'),
            Segment::Seq { index } => at.push_str(&format!("[{index}]")),
            Segment::Map { key: name } | Segment::Enum { variant: name } => {
                if !at.is_empty() {
                    at.push('.');
                }
                at.push_str(&if more { "…".to_owned() } else { plain_segment(name) });
            }
            Segment::Unknown => break,
        }
        if more {
            break;
        }
    }
    (!at.is_empty()).then_some(at)
}

/// A step's name as a path says it: cut to [`PATH_SEGMENT_CHARS`], every
/// character no field's name holds made a `?`. A field's is said as it is.
fn plain_segment(name: &str) -> String {
    plain_token(name, PATH_SEGMENT_CHARS)
}

/// `text`, the caller's own, as a refusal says a name or a handle back: cut
/// to `most` characters (a `…` where there was more), every one but
/// `[A-Za-z0-9_.-]` made a `?`.
pub(crate) fn plain_token(text: &str, most: usize) -> String {
    let mut chars = text.chars();
    let mut said: String = chars.by_ref().take(most).map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '?' }).collect();
    if chars.next().is_some() {
        said.push('…');
    }
    said
}

/// Whether `path`, as far as it is known, is `steps`: told by the steps
/// themselves, as two keys may be said alike once cut and made plain.
fn same_segments(path: &serde_path_to_error::Path, steps: &[&serde_path_to_error::Segment]) -> bool {
    use serde_path_to_error::Segment;
    let known: Vec<&Segment> = path.iter().take_while(|segment| !matches!(segment, Segment::Unknown)).collect();
    known.len() == steps.len()
        && known.iter().zip(steps).all(|pair| match pair {
            (Segment::Seq { index: a }, Segment::Seq { index: b }) => a == b,
            (Segment::Map { key: a }, Segment::Map { key: b }) | (Segment::Enum { variant: a }, Segment::Enum { variant: b }) => a == b,
            _ => false,
        })
}

/// `err` said with its path first, when it has one, and what it quotes of
/// the arguments cut and made plain ([`plain_serde_error`]).
fn said<E: std::fmt::Display>(err: serde_path_to_error::Error<E>) -> String {
    let why = plain_serde_error(&err.inner().to_string());
    match at(err.path()) {
        Some(at) => format!("{at}: {why}"),
        None => why,
    }
}

/// The most characters said of an error that is none of serde's own shapes
/// quoting the caller: past any the protocol's types say of themselves (some
/// 170 the longest).
const SERDE_ERROR_CHARS: usize = 256;
/// What an ask's part puts before an error inside its `spec`.
const SPEC_STEP: &str = "spec: ";
/// The most [`SPEC_STEP`]s read as such.
const SPEC_STEPS_MOST: usize = 4;

/// Serde's words for an error, with the caller's own text in them (a string
/// of the wrong type, a field or a variant there is none of) cut to
/// [`ECHO_CHARS`] and made plain, and serde's (`expected one of ...`) whole.
/// Any other error is cut to [`SERDE_ERROR_CHARS`], as a type's own words may
/// quote the caller anywhere. One short and plain is said as it is.
fn plain_serde_error(raw: &str) -> String {
    let (mut said, mut rest) = (String::new(), raw);
    for _ in 0..SPEC_STEPS_MOST {
        let Some(inner) = rest.strip_prefix(SPEC_STEP) else { break };
        said.push_str(SPEC_STEP);
        rest = inner;
    }
    for begins in ["invalid type: string \"", "invalid value: string \""] {
        let quoted = rest.strip_prefix(begins).and_then(clipped_debug);
        if let Some((text, expected)) = quoted.filter(|(_, after)| after.starts_with(", expected ")) {
            return format!("{said}{begins}{text}\"{}", controls_escaped(expected));
        }
    }
    for begins in ["unknown field `", "unknown variant `"] {
        if let Some((name, expected)) = rest.strip_prefix(begins).and_then(split_unknown) {
            return format!("{said}{begins}{}{}", clipped_escaped(name), controls_escaped(expected));
        }
    }
    said + &clipped_plain(rest)
}

/// `text`, an error that may quote anyone anywhere, on one line: cut to
/// [`SERDE_ERROR_CHARS`] characters (a `…` where there was more, never a part
/// of an escape), with each that breaks a line, or is no text, escaped.
pub(crate) fn clipped_plain(text: &str) -> String {
    let (mut said, mut left) = (String::new(), SERDE_ERROR_CHARS);
    for c in text.chars() {
        let escaped = breaks_a_line(c).then(|| c.escape_debug());
        let Some(after) = left.checked_sub(escaped.as_ref().map_or(1, ExactSizeIterator::len)) else {
            said.push('…');
            break;
        };
        left = after;
        match escaped {
            Some(escaped) => said.extend(escaped),
            None => said.push(c),
        }
    }
    said
}

/// The string `text` begins with, as `{:?}` writes one, read from past its
/// opening quote: no more than [`ECHO_CHARS`] characters of what is in it (a
/// `…` where there was more, never a part of an escape), a backtick made a
/// `?`; and what follows its closing quote. None where it does not close.
fn clipped_debug(text: &str) -> Option<(String, &str)> {
    let (mut said, mut rest) = (String::new(), text);
    let mut left = Some(ECHO_CHARS);
    loop {
        if let Some(after) = rest.strip_prefix('"') {
            return Some((said, after));
        }
        let (unit, after) = rest.split_at(debug_unit(rest)?);
        rest = after;
        let Some(room) = left else { continue };
        left = room.checked_sub(unit.chars().count());
        match left {
            Some(_) => said.extend(unit.chars().map(|c| if c == '`' || breaks_a_line(c) { '?' } else { c })),
            None => said.push('…'),
        }
    }
}

/// How many bytes the first character of `text` takes, as `{:?}` writes it
/// in a string: an escape (`\n`, `\"`, `\u{1b}`) whole. None at its end.
fn debug_unit(text: &str) -> Option<usize> {
    /// `\u{10ffff}`, the longest escape.
    const ESCAPE_MOST: usize = 10;
    let mut chars = text.chars();
    let first = chars.next()?;
    if first != '\\' {
        return Some(first.len_utf8());
    }
    let second = chars.next()?;
    let unicode = text.starts_with("\\u{").then(|| text.bytes().take(ESCAPE_MOST).position(|b| b == b'}')).flatten();
    Some(unicode.map_or(1 + second.len_utf8(), |end| end + 1))
}

/// Serde's words after ``unknown field ` `` or ``unknown variant ` ``, split
/// into the name the caller sent and what serde says from its closing
/// backtick on. The split is at the last place it can be: a name may hold
/// those words too, and nothing serde says after it does. None where what
/// follows is not as serde says it, so it may be the caller's.
///
/// Serde also ends an unknown field at its closing backtick, with nothing
/// after, for a struct with both `#[serde(flatten)]` and
/// `#[serde(deny_unknown_fields)]`. No struct in `pill/crates` has both, so
/// that is not read here: should one, its field's name would be said by the
/// last case of [`plain_serde_error`], cut to [`SERDE_ERROR_CHARS`] rather
/// than [`ECHO_CHARS`] and its backticks left as they are.
fn split_unknown(text: &str) -> Option<(&str, &str)> {
    const EXPECTED: &str = "`, expected ";
    let none = ["`, there are no fields", "`, there are no variants"].into_iter().find_map(|none| text.strip_suffix(none));
    let end = none.map(str::len).or_else(|| text.rfind(EXPECTED).filter(|end| names_expected(&text[end + EXPECTED.len()..])))?;
    Some(text.split_at(end))
}

/// Whether `text` is what serde says it expected: names between backticks
/// (`` `a` ``, `` `a` or `b` ``, `` one of `a`, `b`, `c` ``), none past
/// [`ECHO_CHARS`].
fn names_expected(text: &str) -> bool {
    let parts: Vec<&str> = text.strip_prefix("one of ").unwrap_or(text).split('`').collect();
    let last = parts.len() - 1;
    last >= 2
        && last % 2 == 0
        && parts.iter().enumerate().all(|(at, part)| match at {
            _ if at % 2 == 1 => !part.is_empty() && part.chars().count() <= ECHO_CHARS,
            _ if at == 0 || at == last => part.is_empty(),
            _ => matches!(*part, ", " | " or "),
        })
}

/// `text` with each character that breaks a line, or is no text, escaped.
fn controls_escaped(text: &str) -> String {
    let mut said = String::with_capacity(text.len());
    for c in text.chars() {
        if breaks_a_line(c) {
            said.extend(c.escape_debug());
        } else {
            said.push(c);
        }
    }
    said
}

/// Whether `c` is a control character or a line separator.
fn breaks_a_line(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Whether a `[null]` is anywhere in `args`: only then are they kept to say
/// so ([`null_listed`]).
fn holds_null_list(args: &Value) -> bool {
    match args {
        Value::Array(items) => matches!(items.as_slice(), [Value::Null]) || items.iter().any(holds_null_list),
        Value::Object(map) => map.values().any(holds_null_list),
        _ => false,
    }
}

/// What to say of `[null]` sent where one value goes (`parent`, `holder`):
/// serde reads a struct or a tagged enum from a list too, so its own words
/// name the `null` in it (`parent[0]: invalid type: null`), never that no
/// list goes there. `path` is where reading `args` as `T` failed: the
/// `null`, or (a value buffered first, a plain id) the field itself. None
/// where a list does go (`labels: [null]`): an empty one reads there.
fn null_listed<T: serde::de::DeserializeOwned>(path: &serde_path_to_error::Path, mut args: Value) -> Option<String> {
    use serde_path_to_error::Segment;
    let segments: Vec<&Segment> = path.iter().collect();
    let within = match segments.split_last() {
        Some((Segment::Seq { index: 0 }, field)) => Some(field),
        _ => None,
    };
    let (field, said) = [within, Some(segments.as_slice())].into_iter().flatten().find_map(|field| {
        let said = at_segments(field)?;
        let nulled = matches!(value_at(&mut args, field)?.as_array().map(Vec::as_slice), Some([Value::Null]));
        nulled.then_some((field, said))
    })?;
    *value_at(&mut args, field)? = Value::Array(Vec::new());
    let refused = serde_path_to_error::deserialize::<_, T>(args).err()?;
    same_segments(refused.path(), field).then(|| format!("`{said}`: pass a single value (or object) or omit it, not `[null]`"))
}

/// The value in `args` a path names, where every step of it is known.
fn value_at<'a>(args: &'a mut Value, path: &[&serde_path_to_error::Segment]) -> Option<&'a mut Value> {
    use serde_path_to_error::Segment;
    path.iter().try_fold(args, |value, segment| match segment {
        Segment::Seq { index } => value.get_mut(*index),
        Segment::Map { key } => value.get_mut(key.as_str()),
        Segment::Enum { .. } | Segment::Unknown => None,
    })
}

/// Reads a command's arguments by their own type, an error with its path.
pub(crate) struct WithPath;

impl pill_proto::ReadArgs for WithPath {
    type Error = String;

    fn read<T: serde::de::DeserializeOwned>(&mut self, args: Value) -> Result<T, String> {
        let sent = holds_null_list(&args).then(|| args.clone());
        serde_path_to_error::deserialize(args).map_err(|err| sent.and_then(|sent| null_listed::<T>(err.path(), sent)).unwrap_or_else(|| said(err)))
    }
}

/// `ask.raise`'s arguments. Its brief is flattened in, so serde buffers it
/// and an error inside it comes with no path; read on its own, the brief
/// says where (`not_measured[0]: missing field `kind``). An error the brief
/// does not explain (no `title`, say) is the ask's own.
///
/// `gate` sent as a list, as `item_file` takes it, is read as `gates`.
fn ask_raise(mut args: Value) -> Result<pill_proto::command::AskRaise, String> {
    gate_list_as_gates(&mut args);
    let args = &args;
    serde_path_to_error::deserialize(args).map_err(|err| {
        if let Some(why) = null_listed::<pill_proto::command::AskRaise>(err.path(), args.clone()) {
            return why;
        }
        if at(err.path()).is_none() {
            if let Err(brief) = serde_path_to_error::deserialize::<_, pill_proto::ask::Brief>(args) {
                if at(brief.path()).is_some() {
                    return said(brief);
                }
            }
        }
        said(err)
    })
}

/// `gate: [...]` moved into `gates`, before any it names already. Beside a
/// `gates` that is no list, both are left as sent, for serde to refuse; what
/// is in the list is not judged here.
fn gate_list_as_gates(args: &mut Value) {
    let Some(fields) = args.as_object_mut() else { return };
    if !fields.get("gate").is_some_and(Value::is_array) || !matches!(fields.get("gates"), None | Some(Value::Null | Value::Array(_))) {
        return;
    }
    let Some(Value::Array(mut gates)) = fields.remove("gate") else { return };
    if let Some(Value::Array(named)) = fields.remove("gates") {
        gates.extend(named);
    }
    fields.insert("gates".to_owned(), Value::Array(gates));
}

/// No command `name`, said with nothing of what is expected.
fn unknown_command(name: &str) -> String {
    format!("unknown variant `{}`", clipped_escaped(name))
}

/// The command `name` with `args`, as the record reads it; refused, why,
/// with where in `args` it went wrong when that is known.
pub(crate) fn command(name: &str, args: Value) -> Result<pill_proto::Command, String> {
    use serde::Deserialize;
    if name == "ask.raise" {
        return ask_raise(args).map(pill_proto::Command::AskRaise);
    }
    match pill_proto::Command::read_with(name, args, &mut WithPath) {
        Some(read) => read,
        // No such command: serde's own word for it.
        None => Err(match pill_proto::Command::deserialize(serde_json::json!({ "name": name, "args": {} })) {
            Err(err) => plain_serde_error(&err.to_string()),
            Ok(_) => unknown_command(name),
        }),
    }
}

// Hill-Climb Wave 6E: two argument slips agents make again and again, read
// as what they meant before anything reads the arguments, with no schema or
// prompt saying more.
//
// `thread_ask_peer` sent a `wait` but no `blocking`: only a blocking
// question waits, so a `wait` of more than nothing asks for one. A
// `blocking: false` said outright beside it is kept, and refused as before.
// A `wait` of 0 on a question that does not block asks for no wait, and is
// dropped; on one said blocking it is kept, and refused as before.
//
// A board message's `thread` is its seq, a number. Sent as a string of
// digits (`"10758"`) it is read as that number. A conversation thread's id
// (`thr_…`) or a board post's id (`bpo_…`) is refused at once, saying which
// is which. Any other string (`"-1"`, `"1.0"`, one past `u64`) is left for
// serde to refuse.

/// The tools whose `thread` is a board message's seq.
const BOARD_THREAD_TOOLS: &[&str] = &["board_read", "board_reply", "board_post", "board_schedule"];

// Hill-Climb Wave 14A: a required field sent by another name a model
// reaches for (`recall_ask`'s `query`, `record_rows`'s `table`), read as the
// field. Only when the field itself is left out (or `null`) and exactly one
// of its other names is sent, as a string (or, for a board `thread`, a
// number): two of them, or the field beside one, are left as sent, for serde
// to refuse. No schema or prompt says these names, and none is a field of
// its tool (a test holds every one against the offered schemas).

/// `(tool, field, another name for it)`.
const SYNONYMS: &[(&str, &str, &str)] = &[
    ("recall_ask", "question", "query"),
    ("record_rows", "collection", "table"),
    ("record_rows", "collection", "kind"),
    ("thread_register", "short_desc", "description"),
    ("thread_register", "short_desc", "summary"),
    ("thread_register", "short_desc", "focus"),
    ("board_reply", "thread", "post"),
    ("board_reply", "thread", "parent"),
    ("board_reply", "thread", "re"),
    ("board_reply", "thread", "seq"),
    // Hill-Climb Wave 15C-1: a page, an item, a job or a watch named by
    // another name. Each is read only as what its field takes: a slug a
    // page may have (never a file's `.md` path), or an id with its kind's
    // prefix (`itm_…`, `job_…`, `bwt_…`), so an unrelated id is never read
    // as one.
    ("wiki_read", "slug", "path"),
    ("wiki_read", "slug", "page"),
    ("item_close", "item", "id"),
    ("item_close", "item", "item_id"),
    ("item_renew", "item", "id"),
    ("item_renew", "item", "item_id"),
    ("item_claim", "item", "id"),
    ("item_claim", "item", "item_id"),
    ("job_output", "job", "job_id"),
    ("board_unwatch", "watch", "id"),
    // Hill-Climb Wave 33A: a channel or a thread to read, named by another
    // name. Neither is required, so one left unread is refused by
    // [`board_read_keys`], never dropped (a read of more than was asked).
    // Not `re`, a filter of its own, nor `parent`.
    ("board_read", "channel", "board"),
    ("board_read", "thread", "seq"),
    ("board_read", "thread", "post"),
    ("board_read", "thread", "root"),
];

/// `(tool, field, another name serde itself reads it by)`: a
/// `#[serde(alias = …)]` no schema says. Only of a tool one of
/// [`SYNONYMS`] is for, or one that can still lack another field once sent
/// it, so be told of its keys (`tools::missing_hint`).
const SERDE_NAMES: &[(&str, &str, &str)] = &[
    // `JobOutputArgs::job` (B95).
    ("job_output", "job", "id"),
    // `BoardSearchArgs` (B125).
    ("board_search", "query", "text"),
    ("board_search", "in", "channel"),
    ("project_set_places", "threads", "tasks"),
    ("role_create", "text", "when_to_use"),
    ("role_update", "text", "when_to_use"),
    // `BoardFence::token`, sent as `claim`. Not `board_task_move`'s: its
    // schema says neither `claim` nor `token`, as the hub fills in the claim
    // the thread holds, so neither is a name to send it.
    ("board_task_renew", "claim", "token"),
    ("board_task_complete", "claim", "token"),
    ("board_task_fail", "claim", "token"),
    ("board_task_block", "claim", "token"),
    ("board_task_release", "claim", "token"),
];

/// Whether `key`, one of `sent` to `tool`, is read as one of its fields
/// though its schema names it by another: by [`crate::tool_aliases`], by
/// serde ([`SERDE_NAMES`]), or as the one of [`SYNONYMS`] this call has read
/// for a field ([`synonym_read`]). A synonym left as sent (two of them, one
/// beside its field, or one its field does not take) is not.
pub(crate) fn read_as_a_field(tool: &str, sent: &Map<String, Value>, key: &str) -> bool {
    crate::tool_aliases::is_alias(tool, key)
        || SERDE_NAMES.iter().any(|(t, _, name)| *t == tool && *name == key)
        || SYNONYMS.iter().any(|(t, field, alias)| *t == tool && *alias == key && synonym_read(tool, field, sent).is_some_and(|at| SYNONYMS[at].2 == key))
}

/// How often each of [`SYNONYMS`] was read as its field, so the slips
/// still made stay seen.
static SYNONYM_HITS: [AtomicU64; SYNONYMS.len()] = [const { AtomicU64::new(0) }; SYNONYMS.len()];

/// Each of [`SYNONYMS`] read as its field so far: `(tool, other name, times)`.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn synonym_hits() -> Vec<(&'static str, &'static str, u64)> {
    SYNONYMS.iter().zip(&SYNONYM_HITS).map(|((tool, _, alias), hits)| (*tool, *alias, hits.load(Ordering::Relaxed))).collect()
}

/// Which of [`SYNONYMS`] is read as `field` of `tool`: the one of its other
/// names `fields` has, where the field itself is left out and takes what was
/// sent ([`stands_for`]).
fn synonym_read(tool: &str, field: &str, fields: &Map<String, Value>) -> Option<usize> {
    let said = |key: &str| fields.get(key).is_some_and(|value| !value.is_null());
    if said(field) || SERDE_NAMES.iter().any(|(t, f, name)| *t == tool && *f == field && said(name)) {
        return None;
    }
    let sent: Vec<usize> = SYNONYMS.iter().enumerate().filter(|(_, (t, f, alias))| *t == tool && *f == field && said(alias)).map(|(at, _)| at).collect();
    let &[at] = sent.as_slice() else { return None };
    let alias = SYNONYMS[at].2;
    stands_for(field, alias, &fields[alias]).then_some(at)
}

/// `fields` of `tool` with the one other name sent for a field left out
/// read as that field.
fn read_synonyms(tool: &str, fields: &mut Map<String, Value>) {
    let mut fields_of_tool: Vec<&str> = SYNONYMS.iter().filter(|(t, _, _)| *t == tool).map(|(_, field, _)| *field).collect();
    fields_of_tool.dedup();
    for field in fields_of_tool {
        let Some(at) = synonym_read(tool, field, fields) else { continue };
        let alias = SYNONYMS[at].2;
        let Some(value) = fields.remove(alias) else { continue };
        fields.insert(field.to_owned(), value);
        let hits = SYNONYM_HITS[at].fetch_add(1, Ordering::Relaxed) + 1;
        eprintln!("pill-hub: `{tool}` sent `{field}` as `{alias}`, read as `{field}` ({hits} so far)");
    }
}

/// Every field `thread_register` reads (`ThreadRegister`'s own: a test
/// holds this to it).
const THREAD_REGISTER_FIELDS: &[&str] = &["thread", "title", "short_desc", "focus_paths", "lineage_note", "reason", "expect_revision"];

/// A `thread_register` with no `short_desc` (or a blank one) and something
/// sent under a name it does not read: one of the field's other names left
/// unread by [`read_synonyms`] (two of them, one beside a blank
/// `short_desc`, or a `focus` that is a path), or any other (`desc`,
/// `paths`). Refused, naming them ([`hinted`]), never read as an update that
/// keeps the registered words and drops what was sent. One that says its
/// `short_desc` is read as it always was, whatever is beside it. The hub's
/// own `idempotency_key`, still there as this reads (`tools::take_idempotency_key`
/// strips it later), is never one of them.
fn words_not_read(fields: &Map<String, Value>) -> Result<(), String> {
    let said = |key: &str| fields.get(key).is_some_and(|value| !value.is_null());
    let blank = fields.get("short_desc").and_then(Value::as_str).is_some_and(|text| text.trim().is_empty());
    if said("short_desc") && !blank {
        return Ok(());
    }
    // Its other names first, in their own order, so the few said never leave
    // one out for a key that only sorts before it; then any other, sorted.
    let others = SYNONYMS.iter().filter(|(tool, field, _)| *tool == "thread_register" && *field == "short_desc").map(|(_, _, alias)| *alias);
    let mut unread: Vec<&str> = others.filter(|alias| said(alias)).collect();
    let mut rest: Vec<&str> = fields.keys().map(String::as_str).filter(|key| said(key) && *key != crate::tools::IDEMPOTENCY_KEY && !THREAD_REGISTER_FIELDS.contains(key) && !unread.contains(key)).collect();
    rest.sort_unstable();
    unread.extend(rest);
    if unread.is_empty() {
        return Ok(());
    }
    // With no hints, said in that order: at most a few, each cut and made
    // plain, as a name is the caller's own text.
    let named = hinted(&unread, |_| None);
    let are = if unread.len() == 1 { "is" } else { "are" };
    Err(format!("the arguments of `thread_register`: missing field `short_desc`: {named} {are} not read: say what the thread is doing as `short_desc`, and its files as `focus_paths`"))
}

/// Whether `value`, sent as `alias`, is what `field` takes: a string (a
/// board `thread` a number too). Not a `focus` that reads as a path (it
/// meant `focus_paths`: as `short_desc` its path would be lost), nor a
/// `table` or `kind` that names no collection (`kind: "item"` beside an
/// `itm_…` id is left for the id to name the collection), nor a `slug`
/// no page could have (a file's `.md` path among them: never trimmed to
/// one), nor an `item`, `job` or `watch` id without its kind's prefix.
fn stands_for(field: &str, alias: &str, value: &Value) -> bool {
    match value {
        Value::String(text) => match (field, alias) {
            ("short_desc", "focus") => !reads_as_a_path(text),
            ("collection", _) => serde_json::from_value::<pill_proto::reads::RowCollection>(value.clone()).is_ok(),
            ("slug", _) => !text.ends_with(".md") && pill_proto::wiki::wiki_slug_known(text).is_ok(),
            ("item", _) => text.starts_with("itm_"),
            ("job", _) => text.starts_with("job_"),
            ("watch", _) => text.starts_with("bwt_"),
            _ => true,
        },
        Value::Number(_) => field == "thread",
        _ => false,
    }
}

/// One word with a slash, a backslash or a dot in it: a file or a folder.
fn reads_as_a_path(text: &str) -> bool {
    !text.chars().any(char::is_whitespace) && (text.contains('/') || text.contains('\\') || text.contains('.'))
}

/// `arguments` of `tool` with a `wait` that asks for a blocking peer
/// question, a board `thread` sent as a string of digits, and a field sent
/// by one other name ([`SYNONYMS`]), read as meant: an error (about the
/// arguments) for a board `thread` that names a conversation thread or a
/// board post by its id, for a reply sent `to` something with no
/// `thread`, for a `job_start` key none of it reads ([`job_start_keys`]),
/// for a key of an `item_hold` or an `item_file`, or of its `holder`, that is
/// not read ([`item_keys`]),
/// for a `files_grep` `pattern` with no `query` ([`GREP_PATTERN_SAID`]),
/// for board `labels` listed as `"key=value"` when any is no label
/// ([`labels_listed`]), for a key `board_read` does not have
/// ([`board_read_keys`]), and for a board read's filter `labels` sent as an
/// object when any is no filter ([`labels_mapped`]). A running sandbox
/// named with `keep: true` is read as not kept ([`named_sandbox_not_kept`]), and a `job_output`'s `from: 0`
/// as `from: "head"`, any other `from` neither `"head"` nor `"tail"`
/// refused ([`job_output_from`]); a `job_output` with a `wait`, whatever its
/// value, is refused before that ([`JOB_OUTPUT_WAIT_SAID`]).
pub(crate) fn normalized(tool: &str, arguments: &mut Value) -> Result<(), String> {
    let Value::Object(fields) = arguments else { return Ok(()) };
    if tool == "job_start" {
        job_start_keys(fields)?;
        named_sandbox_not_kept(fields);
    }
    read_synonyms(tool, fields);
    if tool == "board_read" {
        board_read_keys(fields)?;
    }
    if tool == "item_hold" || tool == "item_file" {
        item_keys(tool, fields)?;
    }
    if tool == "thread_register" {
        words_not_read(fields)?;
    }
    if tool == "job_output" {
        if fields.contains_key("wait") {
            return Err(JOB_OUTPUT_WAIT_SAID.to_owned());
        }
        job_output_from(fields)?;
    }
    if tool == "files_grep" && fields.get("query").is_none_or(Value::is_null) && fields.get("pattern").is_some_and(|pattern| !pattern.is_null()) {
        return Err(GREP_PATTERN_SAID.to_owned());
    }
    if tool == "board_post" || tool == "board_reply" {
        labels_listed(tool, fields)?;
    }
    labels_mapped(tool, fields)?;
    // A reply's `to` may name a post, a thread or a person: never guessed,
    // as it writes where others read.
    // A `reply_to` alone names the message answered, and its thread with
    // it: the record reads that, and `to` beside it is left alone.
    if tool == "board_reply"
        && fields.get("thread").is_none_or(Value::is_null)
        && fields.get("reply_to").is_none_or(Value::is_null)
        && fields.get("to").is_some_and(|to| !to.is_null())
    {
        return Err("the arguments of `board_reply`: `board_reply` needs `thread` (board post seq integer); unknown key `to`".to_owned());
    }
    if tool == "thread_ask_peer" {
        let not_blocking = matches!(fields.get("blocking"), None | Some(Value::Null) | Some(Value::Bool(false)));
        if not_blocking && fields.get("wait").and_then(Value::as_u64) == Some(0) {
            fields.remove("wait");
        }
        if waits_unsaid(fields) {
            fields.insert("blocking".to_owned(), Value::Bool(true));
        }
    } else if BOARD_THREAD_TOOLS.contains(&tool) {
        if let Some(Value::String(text)) = fields.get("thread") {
            if text.starts_with("thr_") {
                return Err(format!(
                    "the arguments of `{tool}`: `thread` expects a board post number (the integer seq `board_read` shows, like 10758), not a conversation thread id (`thr_…`); for a conversation thread use `recall_read` or `thread_send`"
                ));
            }
            if text.starts_with("bpo_") {
                return Err(format!(
                    "the arguments of `{tool}`: `thread` expects a board post number (the integer seq `board_read` shows, like 10758), not a board post id (`bpo_…`); send that post's `seq`"
                ));
            }
            if let Some(seq) = digits(text) {
                fields.insert("thread".to_owned(), Value::from(seq));
            }
        }
    }
    Ok(())
}

/// Why a `job_output` with a `wait` is refused: nothing in it waits.
const JOB_OUTPUT_WAIT_SAID: &str = "the arguments of `job_output`: `wait` is no argument of `job_output`; a job's end wakes its thread, and `job_output` reads kept output immediately (pass `job`, and optionally `after`, `max_bytes`, `from`, `grep`, `regex`, `case_sensitive`)";

// Hill-Climb Wave 18B (Cluster #3): `job_output`'s `from` sent as a
// number (`from: 0`, `from: 87302`), where it is `"head"` or `"tail"`.
// Only `0` is read, as `"head"`: the start in every unit, so it is what
// any `from: 0` meant (an `after` beside it is left as sent). Any other
// number is a unit no one can tell (sibling tools take `from` as a line or
// a seq), so it is refused saying a byte offset is `after`, with the number
// sent. `"0"`, `0.0`, a boolean and any other string are refused the same
// way. No other tool's `from` is touched, and the schema says what it did.

/// How often `job_output`'s `from: 0` was read as `from: "head"`.
static JOB_OUTPUT_FROM_ZERO: AtomicU64 = AtomicU64::new(0);

/// `job_output`'s `from: 0` read as `from: "head"` so far.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn job_output_from_zero_hits() -> u64 {
    JOB_OUTPUT_FROM_ZERO.load(Ordering::Relaxed)
}

/// The most characters of a value the caller sent that a refusal says back.
const ECHO_CHARS: usize = 64;

/// `value` as a refusal says it back between backticks: its JSON, written no
/// further than [`ECHO_CHARS`] characters (a `…` where there was more), with
/// a backtick, a control character or a line separator made a `?`.
fn clipped_json(value: &Value) -> String {
    struct Clipped {
        said: String,
        left: usize,
    }
    impl std::fmt::Write for Clipped {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            for c in text.chars() {
                // Refused, so nothing more of the value is written.
                self.left = self.left.checked_sub(1).ok_or(std::fmt::Error)?;
                self.said.push(if c == '`' || breaks_a_line(c) { '?' } else { c });
            }
            Ok(())
        }
    }
    let mut out = Clipped { said: String::new(), left: ECHO_CHARS };
    if std::fmt::Write::write_fmt(&mut out, format_args!("{value}")).is_err() {
        out.said.push('…');
    }
    out.said
}

/// `text` as a refusal says it back between backticks: escaped, no more
/// than [`ECHO_CHARS`] characters of that (a `…` where there was more), with
/// a backtick made a `?`.
pub(crate) fn clipped_escaped(text: &str) -> String {
    let mut chars = text.chars().map(|c| if c == '`' { '?' } else { c }).flat_map(char::escape_debug);
    let mut said: String = chars.by_ref().take(ECHO_CHARS).collect();
    if chars.next().is_some() {
        said.push('…');
    }
    said
}

/// `fields` of a `job_output` with `from: 0` read as `from: "head"`; an
/// error (about the arguments) for any other `from` that is neither
/// `"head"` nor `"tail"`.
fn job_output_from(fields: &mut Map<String, Value>) -> Result<(), String> {
    let refused = |offset: &str| format!("the arguments of `job_output`: `from` is \"head\" or \"tail\"; for a byte offset pass `after: {offset}`");
    match fields.get("from") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(text)) if text == "head" || text == "tail" => Ok(()),
        Some(Value::Number(number)) if number.as_u64() == Some(0) || number.as_i64() == Some(0) => {
            fields.insert("from".to_owned(), Value::String("head".to_owned()));
            let hits = JOB_OUTPUT_FROM_ZERO.fetch_add(1, Ordering::Relaxed) + 1;
            eprintln!("pill-hub: `job_output` sent `from: 0`, read as `from: \"head\"` ({hits} so far)");
            Ok(())
        }
        Some(other) => Err(match other.as_u64() {
            Some(offset) => refused(&offset.to_string()),
            None => format!("{} (a whole number of bytes, 0 for the start), not `from: {}`", refused("<N>"), clipped_json(other)),
        }),
    }
}

// Hill-Climb Wave 15C-1: `files_grep` sent its text as `pattern`. Never
// read as `query`: a `query` is matched as plain text unless `regex: true`,
// so a regular expression sent as `pattern` would be searched for
// literally and find nothing, quietly. The call is refused saying both.

/// Why a `files_grep` with a `pattern` and no `query` is refused.
const GREP_PATTERN_SAID: &str = "the arguments of `files_grep`: missing field `query`; `pattern` is no argument of `files_grep`: send the text to find as `query` (plain text by default; add `regex: true` for a regular expression)";

// Hill-Climb Wave 15C-1: a board message's `labels` sent as a list of
// `"key=value"` strings, where they are an object (`{"key": "value"}`):
// read as that object when every one of them is a label, split at its first
// `=` (`"a=b=c"` is `a: "b=c"`). One that is no string, has no `=`, a key no
// label may have, a value none may hold, or a key said twice, and none of
// them is read: the call is refused, showing the object. A list sent as a
// JSON string is a string, and stays one for serde to refuse
// ([`coerced`] unwraps only what the schema wants: an object).

/// `fields`' `labels`, sent as a list of `"key=value"`, read as an object;
/// an error (about the arguments) when any of them is no label.
fn labels_listed(tool: &str, fields: &mut Map<String, Value>) -> Result<(), String> {
    let Some(Value::Array(listed)) = fields.get("labels") else { return Ok(()) };
    let refused = |why: String| {
        format!("the arguments of `{tool}`: `labels` is an object of label keys to values (`labels: {{\"kind\": \"bug\", \"area\": \"hub\"}}`), not a list; {why}")
    };
    let mut labels = Map::new();
    for (at, label) in listed.iter().enumerate() {
        let Value::String(label) = label else { return Err(refused(format!("`labels[{at}]` is no `\"key=value\"` string"))) };
        let Some((key, value)) = label.split_once('=') else { return Err(refused(format!("`labels[{at}]` (`{}`) has no `=`", clipped_escaped(label)))) };
        pill_proto::board::check_label_key(key).map_err(|why| refused(format!("`labels[{at}]`: {why}")))?;
        pill_proto::board::check_label_value(value).map_err(|why| refused(format!("`labels[{at}]`: {why}")))?;
        if labels.insert(key.to_owned(), Value::String(value.to_owned())).is_some() {
            return Err(refused(format!("`labels[{at}]` says `{key}` again")));
        }
    }
    fields.insert("labels".to_owned(), Value::Object(labels));
    Ok(())
}

// Hill-Climb Wave 33A: the other way round, a board read's filter `labels`
// sent as an object (`{"status": "ready"}`, as `board_post` takes them)
// where they are a list of `"key=value"` filters: read as that list, in the
// order of its keys. Only what is surely meant: a value that is no string,
// or says no value (which as a filter would match any), refuses the call,
// showing the list. Any other shape of `labels` is left as sent.

/// The tools whose `labels` are filters, and the field those are in (none:
/// the tool's own). Never `board_post` or `board_reply`, whose `labels` are
/// an object ([`labels_listed`]).
const LABEL_FILTER_TOOLS: &[(&str, Option<&str>)] = &[("board_read", None), ("board_tasks", None), ("board_task_claim", None), ("board_watch", Some("filter"))];

/// `fields`' filter `labels`, sent as an object, read as the list of
/// `"key=value"` they are; an error (about the arguments) for the first, by
/// key, that is no filter, with nothing read.
fn labels_mapped(tool: &str, fields: &mut Map<String, Value>) -> Result<(), String> {
    let Some((_, inside)) = LABEL_FILTER_TOOLS.iter().find(|(name, _)| *name == tool) else { return Ok(()) };
    let (path, fields) = match inside {
        None => ("labels".to_owned(), fields),
        Some(field) => match fields.get_mut(*field) {
            Some(Value::Object(inner)) => (format!("{field}.labels"), inner),
            _ => return Ok(()),
        },
    };
    let Some(Value::Object(map)) = fields.get("labels") else { return Ok(()) };
    let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let listed = keys
        .into_iter()
        .map(|key| {
            label_filter(key, &map[key]).map(Value::String).map_err(|why| {
                format!("the arguments of `{tool}`: `{path}.{}`: {why}. Filter labels are a list such as [\"status=ready\", \"lane=a|b\", \"blocked\"]", clipped_escaped(key))
            })
        })
        .collect::<Result<Vec<Value>, String>>()?;
    fields.insert("labels".to_owned(), Value::Array(listed));
    Ok(())
}

/// The filter `key` and `value` are, as sent (`a|b` is either), or why they
/// are none.
fn label_filter(key: &str, value: &Value) -> Result<String, String> {
    pill_proto::board::check_label_key(key)?;
    let value = match value {
        Value::String(value) => value,
        Value::Null => return Err("must be a string, got null".to_owned()),
        Value::Bool(_) => return Err("must be a string, got boolean".to_owned()),
        Value::Number(_) => return Err("must be a string, got number".to_owned()),
        Value::Array(_) => return Err("must be a string, got array".to_owned()),
        Value::Object(_) => return Err("must be a string, got object".to_owned()),
    };
    let raw = format!("{key}={value}");
    let parsed = pill_proto::board::LabelMatch::parse(&raw)?;
    // Blank, or nothing but `|`: as a filter it would match any value.
    if parsed.values.is_empty() {
        return Err(format!("is empty; use \"{key}\" in the list to match any value"));
    }
    parsed.values.iter().try_for_each(|value| pill_proto::board::check_label_value(value))?;
    Ok(raw)
}

// Hill-Climb Wave 15C-1 (Cluster #4): a `job_start` in a sandbox already
// running, by name, sent `keep: true` beside it. A job never destroys a
// sandbox it did not make, so it is kept whatever `keep` says: `keep` is
// read as `false`, for every reader after (`JobSandbox::check_for`, the
// record's job). Anything else said beside the name that a running sandbox
// already has (`image`, `from`, `ttl_s`) is refused as before.

/// `fields`' `sandbox`, naming a sandbox already running and `keep: true`,
/// with `keep` read as `false`.
fn named_sandbox_not_kept(fields: &mut Map<String, Value>) {
    let Some(Value::Object(sandbox)) = fields.get_mut("sandbox") else { return };
    let named = sandbox.get("sandbox").and_then(Value::as_str).is_some_and(|name| !name.trim().is_empty());
    if named && sandbox.get("keep") == Some(&Value::Bool(true)) {
        sandbox.insert("keep".to_owned(), Value::Bool(false));
        eprintln!("pill-hub: `job_start` sent `keep: true` beside a running `sandbox`, read as `keep: false` (a job never destroys a sandbox it did not make)");
    }
}

// A `job_start`'s arguments, held to the keys it reads. Serde drops a key
// `JobStart`, `JobSandbox` or `JobPull` does not name (they stay open, as
// the record replays old commands), so a `timeout_s` sent beside `sandbox`
// rather than in it was dropped, and the job stopped at the default hour.
// A key no part of `job_start` reads is refused here, at the call, even
// sent `null`: one sent a level off says where it goes, any other names
// the keys there are, and one refusal names every key refused, in order.
// A test holds these lists to `job_start`'s schema.

/// `job_start`'s own keys: [`pill_proto::command::JobStart`]'s, then the
/// hub's, taken out before the record reads it (`wait_ms`,
/// `idempotency_key`).
/// `node` and `folder` are RC-1's remote command's (a machine of the
/// workspace, and the folder there): `folder` at the top is that, never a
/// misplaced `sandbox.folder`.
const JOB_START_KEYS: &[&str] = &["command", "sandbox", "place", "node", "folder", "secrets", "secret_ask", "notify_on_end", "if_allowed", "id", "thread", "wait_ms", "secret_leases", crate::tools::IDEMPOTENCY_KEY];
/// The keys of [`JOB_START_KEYS`] read but not offered, so never named in
/// a refusal: `id` (the record mints a job's, [`crate::tools::CHOSEN_ID_COMMANDS`])
/// and `idempotency_key` (not in `job_start`'s schema).
const JOB_START_UNOFFERED: &[&str] = &["id", crate::tools::IDEMPOTENCY_KEY];
/// The hub's keys of [`JOB_START_KEYS`], no field of `JobStart`'s.
#[cfg(test)]
const JOB_START_HUB_KEYS: &[&str] = &["wait_ms", "secret_leases", crate::tools::IDEMPOTENCY_KEY];
/// `sandbox`'s keys: [`pill_proto::sandbox_jobs::JobSandbox`]'s.
const JOB_SANDBOX_KEYS: &[&str] = &[
    "size", "timeout_s", "ttl_s", "folder", "upload", "keep", "snapshots", "pull", "provider", "providers", "sandbox", "image", "from", "os", "vcpu", "ram_gb", "gpu", "overflow", "reuse_verified", "force", "priority",
];
/// `sandbox.pull`'s keys: [`pill_proto::sandbox_jobs::JobPull`]'s.
const JOB_PULL_KEYS: &[&str] = &["paths", "to"];

/// The keys of [`JOB_START_KEYS`] a thread is offered: those a refusal
/// names.
fn job_start_offered() -> Vec<&'static str> {
    JOB_START_KEYS.iter().copied().filter(|key| !JOB_START_UNOFFERED.contains(key)).collect()
}

/// Why `fields` of a `job_start` are refused: every key at its top, in its
/// `sandbox` or in `sandbox.pull` that none of them reads, each part in
/// order: keys sent a level off (and where they go), then those no part
/// reads (and the keys there are).
fn job_start_keys(fields: &Map<String, Value>) -> Result<(), String> {
    let mut why = Vec::new();
    let offered = job_start_offered();
    let (misplaced, unknown): (Vec<&str>, Vec<&str>) = unknown_keys(fields, JOB_START_KEYS).into_iter().partition(|key| JOB_SANDBOX_KEYS.contains(key));
    if !misplaced.is_empty() {
        let inside = misplaced.iter().map(|key| format!("{key}: ...")).collect::<Vec<_>>().join(", ");
        why.push(format!("{} inside `sandbox` (`sandbox: {{ {inside} }}`), not at the top level of `job_start`", belong(&misplaced)));
    }
    if !unknown.is_empty() {
        let keys = hinted(&unknown, |key| meant(key, JOB_SANDBOX_KEYS).map(|key| format!(" (for `sandbox.{key}`{}, send `sandbox: {{ {key}: ... }}`)", in_seconds(key))));
        let (what, are) = if unknown.len() == 1 { ("argument", "is") } else { ("arguments", "are") };
        why.push(format!("{keys} {are} no {what} of `job_start`; its arguments are {}", listed(&offered, ", ")));
    }
    if let Some(Value::Object(sandbox)) = fields.get("sandbox") {
        let unknown = unknown_keys(sandbox, JOB_SANDBOX_KEYS);
        // A top key sent in `sandbox` (`sandbox` itself is one of its own),
        // and a key of `pull` sent in `sandbox` rather than in its `pull`.
        let (top, unknown): (Vec<&str>, Vec<&str>) = unknown.into_iter().partition(|key| offered.contains(key));
        let (pull, unknown): (Vec<&str>, Vec<&str>) = unknown.into_iter().partition(|key| JOB_PULL_KEYS.contains(key));
        if !top.is_empty() {
            why.push(format!("{} at the top level of `job_start`, beside `sandbox`, not inside it", belong(&top)));
        }
        if !pull.is_empty() {
            let inside = pull.iter().map(|key| format!("{key}: ...")).collect::<Vec<_>>().join(", ");
            why.push(format!("{} inside `sandbox.pull` (`sandbox: {{ pull: {{ {inside} }} }}`), not directly inside `sandbox`", belong(&pull)));
        }
        if !unknown.is_empty() {
            why.push(no_such_keys("sandbox", &unknown, JOB_SANDBOX_KEYS));
        }
        if let Some(Value::Object(pull)) = sandbox.get("pull") {
            let unknown = unknown_keys(pull, JOB_PULL_KEYS);
            if !unknown.is_empty() {
                why.push(no_such_keys("sandbox.pull", &unknown, JOB_PULL_KEYS));
            }
        }
    }
    if why.is_empty() {
        return Ok(());
    }
    Err(format!("the arguments of `job_start`: {}", why.join("; ")))
}

// An `item_hold`'s and an `item_file`'s arguments, and the `holder` object
// they take, held to the keys they read. `ItemHold`, `ItemFile` and `Holder`
// stay open too (rows and old commands are read again), so an
// `auto_dispatch` sent in `holder` was dropped with the call answered done,
// and a `role_id` handed the item to an agent of any role. Refused here as
// a `job_start`'s keys are, even sent `null`, all in one refusal. A test
// holds these lists to the tools' schemas.

/// `item_hold`'s keys: [`pill_proto::command::ItemHold`]'s, then the hub's.
/// A worker's `auto_dispatch` is read: the record ignores a `true`, and the
/// answer says so ([`crate::tools::ITEM_HOLD_HIVES_ALONE`]).
const ITEM_HOLD_KEYS: &[&str] = &["item", "holder", "note", "epoch", "auto_dispatch", "target", "clear_target", "handoff", "handoff_post", crate::tools::IDEMPOTENCY_KEY];
/// The keys of [`ITEM_HOLD_KEYS`] read but not offered
/// ([`crate::tools::ITEM_HOLD_OMITTED`], and the hub's), so never listed as
/// its arguments.
const ITEM_HOLD_UNOFFERED: &[&str] = &["clear_target", "epoch", crate::tools::IDEMPOTENCY_KEY];
/// The hub's keys of [`ITEM_HOLD_KEYS`], no field of `ItemHold`'s.
#[cfg(test)]
const ITEM_HOLD_HUB_KEYS: &[&str] = &[crate::tools::IDEMPOTENCY_KEY];
/// `item_file`'s keys, for one sent in its `holder`: all of
/// [`pill_proto::command::ItemFile`]'s but `id`, which the record mints
/// ([`crate::tools::CHOSEN_ID_COMMANDS`]).
const ITEM_FILE_KEYS: &[&str] = &[
    "project", "outcome", "thread", "title", "body", "rank", "holder", "closes_on", "waits_on", "gate", "things", "source", "claim", "max_runs", "place", "paths", "repo", "auto_dispatch", "lanes",
    "touches", "target",
];
/// `item_file`'s keys at its top: [`ITEM_FILE_KEYS`], `id` (a chosen one is
/// refused later, in words of its own) and the hub's.
const ITEM_FILE_TOP_KEYS: &[&str] = &[
    "id", "project", "outcome", "thread", "title", "body", "rank", "holder", "closes_on", "waits_on", "gate", "things", "source", "claim", "max_runs", "place", "paths", "repo", "auto_dispatch",
    "lanes", "touches", "target", crate::tools::IDEMPOTENCY_KEY,
];
/// The keys of [`ITEM_FILE_TOP_KEYS`] read but not offered (`id`,
/// [`crate::tools::ITEM_FILE_OMITTED`] and the hub's), so never listed as
/// its arguments.
const ITEM_FILE_UNOFFERED: &[&str] = &["id", "source", "rank", crate::tools::IDEMPOTENCY_KEY];
/// The hub's keys of [`ITEM_FILE_TOP_KEYS`], no field of `ItemFile`'s.
#[cfg(test)]
const ITEM_FILE_HUB_KEYS: &[&str] = &[crate::tools::IDEMPOTENCY_KEY];
/// The keys of each kind of [`pill_proto::Holder`], by its `kind`.
const HOLDER_VARIANT_KEYS: &[(&str, &[&str])] = &[
    ("agent", &["kind", "role"]),
    ("member", &["kind", "member"]),
    ("outside", &["kind", "who"]),
    ("system", &["kind", "name"]),
    ("time", &["kind", "until"]),
    ("none", &["kind"]),
];
/// The keys of a `holder` that, sent beside it, are said to go in it: not
/// `name`, which may be meant for the item.
const HOLDER_KEYS_SENT_BESIDE: &[&str] = &["kind", "role", "member", "who", "until"];

/// The keys of [`ITEM_HOLD_KEYS`] offered: those a refusal lists. The same
/// for every caller (`tools::offered(None)`'s, `auto_dispatch` among them):
/// who calls is not known here, a worker may send `auto_dispatch: false`,
/// and [`crate::tools::argument_hint`] adds the caller's own `Expected:`
/// line.
fn item_hold_offered() -> Vec<&'static str> {
    ITEM_HOLD_KEYS.iter().copied().filter(|key| !ITEM_HOLD_UNOFFERED.contains(key)).collect()
}

/// The keys of [`ITEM_FILE_TOP_KEYS`] offered: those a refusal lists.
fn item_file_offered() -> Vec<&'static str> {
    ITEM_FILE_TOP_KEYS.iter().copied().filter(|key| !ITEM_FILE_UNOFFERED.contains(key)).collect()
}

/// Why `fields` of an `item_hold` or an `item_file` are refused: every key
/// at its top, then in its `holder`, that is not read.
fn item_keys(tool: &str, fields: &Map<String, Value>) -> Result<(), String> {
    let mut why = if tool == "item_hold" { item_hold_keys(fields) } else { item_file_keys(fields) };
    why.extend(holder_keys(tool, fields));
    if why.is_empty() {
        return Ok(());
    }
    Err(format!("the arguments of `{tool}`: {}", why.join("; ")))
}

/// What is wrong with the keys at the top of an `item_hold`.
fn item_hold_keys(fields: &Map<String, Value>) -> Vec<String> {
    item_top_keys("item_hold", fields, ITEM_HOLD_KEYS, &item_hold_offered())
}

/// What is wrong with the keys at the top of an `item_file`.
fn item_file_keys(fields: &Map<String, Value>) -> Vec<String> {
    item_top_keys("item_file", fields, ITEM_FILE_TOP_KEYS, &item_file_offered())
}

/// What is wrong with the keys at the top of `tool`, which reads `known`:
/// those that go in `holder`, then those it does not have, with the ones it
/// is `offered`.
fn item_top_keys(tool: &str, fields: &Map<String, Value>, known: &[&str], offered: &[&str]) -> Vec<String> {
    let mut why = Vec::new();
    let (misplaced, unknown): (Vec<&str>, Vec<&str>) = unknown_keys(fields, known).into_iter().partition(|key| HOLDER_KEYS_SENT_BESIDE.contains(key));
    if !misplaced.is_empty() {
        let inside = std::iter::once("kind").chain(misplaced.iter().copied().filter(|key| *key != "kind")).map(|key| format!("{key}: ...")).collect::<Vec<_>>().join(", ");
        why.push(format!("{} inside `holder` (`holder: {{ {inside} }}`, or `holder` as a string like `\"rol_...\"`), not at the top level of `{tool}`", belong(&misplaced)));
    }
    if !unknown.is_empty() {
        let (what, are) = if unknown.len() == 1 { ("argument", "is") } else { ("arguments", "are") };
        why.push(format!("{} {are} no {what} of `{tool}`; its arguments are {}", keys_listed(unknown), listed(offered, ", ")));
    }
    why
}

/// What is wrong with the keys of the `holder` object `tool` was sent:
/// those that go at its top, then those its `kind` does not have. A holder
/// said in words, or of no `kind` there is, is left for serde to read or
/// refuse.
fn holder_keys(tool: &str, fields: &Map<String, Value>) -> Vec<String> {
    let mut why = Vec::new();
    let Some(Value::Object(holder)) = fields.get("holder") else { return why };
    let Some((kind, known)) = holder.get("kind").and_then(Value::as_str).and_then(|kind| HOLDER_VARIANT_KEYS.iter().find(|(name, _)| *name == kind)) else { return why };
    let top = if tool == "item_hold" { ITEM_HOLD_KEYS } else { ITEM_FILE_KEYS };
    let goes_at_top = |key: &str| key != "holder" && key != crate::tools::IDEMPOTENCY_KEY && top.contains(&key);
    let (misplaced, unknown): (Vec<&str>, Vec<&str>) = unknown_keys(holder, known).into_iter().partition(|key| goes_at_top(key));
    if !misplaced.is_empty() {
        // A worker that only moved a `true` to the top would have it
        // ignored; its `false` is read there.
        let hives = if tool == "item_hold" && misplaced.contains(&"auto_dispatch") {
            " (only Hive or the member can set `auto_dispatch: true`; a worker's `true` is ignored — pass `auto_dispatch: false` at the top level to hold back, or omit it / pass `holder` as a string like `\"rol_...\"`)"
        } else {
            ""
        };
        why.push(format!("{} at the top level of `{tool}`, not inside `holder`{hives}", belong(&misplaced)));
    }
    if !unknown.is_empty() {
        let what = if unknown.len() == 1 { "key" } else { "keys" };
        let words = crate::tools::ITEM_HOLDER_WORDS.trim_end_matches('.');
        // Read in words too, and said only to a caller that means it.
        let system = if *kind == "system" { ", `system:<name>`" } else { "" };
        why.push(format!("`holder` of `kind: \"{kind}\"` has no {what} {}; its keys are {} (or send `holder` as a string: {words}{system})", keys_listed(unknown), listed(known, ", ")));
    }
    why
}

// Hill-Climb Wave 33A: a `board_read`'s arguments, held to the keys it
// reads. Serde drops a key `BoardReadArgs` does not name, so a `scope` or a
// `label` sent was dropped and the whole board (or channel) was read as if
// that were what was asked. A key it does not have is refused here, even
// sent `null`, one refusal naming every one, in order; those a model reaches
// for say what to send. What any other may have meant is never guessed.
// A test holds these lists to `board_read`'s schema.

/// `board_read`'s own keys: [`pill_proto::board::BoardReadArgs`]'s, its
/// filter's among them, then the hub's `idempotency_key`, which any call may
/// carry.
const BOARD_READ_KEYS: &[&str] = &[
    "project", "channel", "thread", "threads", "all", "by", "labels", "text", "re", "mentions", "after", "before", "limit", "wait", "notices", "view", "fields", "latest_only", crate::tools::IDEMPOTENCY_KEY,
];
/// The keys of [`BOARD_READ_KEYS`] read but not offered, so never named in
/// a refusal: `project`, which a project's threads are not shown
/// ([`crate::tools::OWN_PROJECT_ONLY`]), and the hub's.
const BOARD_READ_UNOFFERED: &[&str] = &["project", crate::tools::IDEMPOTENCY_KEY];
/// The hub's keys of [`BOARD_READ_KEYS`], no field of `BoardReadArgs`'s.
#[cfg(test)]
const BOARD_READ_HUB_KEYS: &[&str] = &[crate::tools::IDEMPOTENCY_KEY];

/// The keys of [`BOARD_READ_KEYS`] a thread is offered: those a refusal
/// lists.
fn board_read_offered() -> Vec<&'static str> {
    BOARD_READ_KEYS.iter().copied().filter(|key| !BOARD_READ_UNOFFERED.contains(key)).collect()
}

/// Why `fields` of a `board_read` are refused: every key it does not have
/// (another name for a field left unread by [`read_synonyms`] among them),
/// with what to send for each there is a word for, then, for any other, the
/// keys there are. The names are the caller's text, so said as
/// [`keys_listed`] says them: a few, cut and made plain. A hint says its
/// key too, so none with one is ever left out.
fn board_read_keys(fields: &Map<String, Value>) -> Result<(), String> {
    let unknown = unknown_keys(fields, BOARD_READ_KEYS);
    if unknown.is_empty() {
        return Ok(());
    }
    let hints: Vec<String> = unknown.iter().filter_map(|key| board_read_hint(key, fields)).collect();
    let others = (hints.len() < unknown.len()).then(|| format!("its arguments are {}", listed(&board_read_offered(), ", ")));
    let said = hints.into_iter().chain(others).collect::<Vec<_>>().join("; ");
    Err(format!("the arguments of `board_read`: `board_read` has no {}: {said}", keys_listed(unknown)))
}

/// What to send `board_read` for `key`, which it does not have, where there
/// is a word for it.
fn board_read_hint(key: &str, fields: &Map<String, Value>) -> Option<String> {
    let said = |field: &str| fields.get(field).is_some_and(|value| !value.is_null());
    let hint = match key {
        "board" if said("channel") => "`channel` is already set",
        "board" => "use `channel` (string)",
        "seq" | "post" | "root" if said("thread") => "`thread` is already set",
        "seq" | "post" | "root" => "use `thread` (integer seq)",
        "label" => "use `labels` (list such as `[\"status=ready\"]`)",
        "board_channel" | "path" => "use `channel`",
        "since_seq" => "use `after`",
        "filter" | "where" => "filters are top-level: `labels`, `by`, `text`, `re`, `mentions`",
        "scope" => "use `channel`, `thread` or `all`",
        "shape" => "use `view` or `fields`",
        "roots_only" => "reading a `channel` already returns one summary per thread (there is no `roots_only` field)",
        _ => return None,
    };
    Some(format!("`{key}`: {hint}"))
}

/// The keys of `fields` not in `known`, sorted (so a refusal names the
/// same keys in the same order each time).
fn unknown_keys<'a>(fields: &'a Map<String, Value>, known: &[&str]) -> Vec<&'a str> {
    let mut unknown: Vec<&str> = fields.keys().map(String::as_str).filter(|key| !known.contains(key)).collect();
    unknown.sort_unstable();
    unknown
}

/// `keys`, listed, and the verb they take: "`a` belongs", "`a`, `b` belong".
fn belong(keys: &[&str]) -> String {
    format!("{} {}", listed(keys, ", "), if keys.len() == 1 { "belongs" } else { "belong" })
}

/// How many keys a caller sent [`hinted`] says: as many as [`keys_listed`].
const KEYS_SAID: usize = 6;

/// `keys` a caller sent, said as [`keys_listed`] says them (the first
/// [`KEYS_SAID`], each cut and made plain), each followed by its hint, read
/// from the key as sent. Those with a hint come first, so the cap never drops
/// one for a key with nothing to say; each group keeps the order given.
fn hinted(keys: &[&str], hint: impl Fn(&str) -> Option<String>) -> String {
    let (with, without): (Vec<_>, Vec<_>) = keys.iter().map(|key| (*key, hint(key))).partition(|(_, hint)| hint.is_some());
    let said: Vec<String> = with.into_iter().chain(without).take(KEYS_SAID).map(|(key, hint)| format!("{}{}", keys_listed(vec![key]), hint.unwrap_or_default())).collect();
    let more = match keys.len().saturating_sub(KEYS_SAID) {
        0 => String::new(),
        more => format!(" +{more} more"),
    };
    format!("{}{more}", said.join(", "))
}

/// Why `keys` are refused in the object at `at`, naming its keys.
fn no_such_keys(at: &str, keys: &[&str], known: &[&str]) -> String {
    let what = if keys.len() == 1 { "key" } else { "keys" };
    let keys = hinted(keys, |key| meant(key, known).map(|key| format!(" (did you mean `{key}`{}?)", in_seconds(key))));
    format!("`{at}` has no {what} {keys}; its keys are {}", listed(known, ", "))
}

/// The key of `known` that `key` most likely meant: itself in seconds
/// (`timeout` for `timeout_s`) or more than one (`path` for `paths`), or,
/// for any key that starts `timeout` or `ttl` (`timeout_ms`,
/// `ttlSeconds`), `timeout_s` or `ttl_s`: a job's time is in seconds, never
/// `wait_ms`.
fn meant<'a>(key: &str, known: &[&'a str]) -> Option<&'a str> {
    let named = |name: &str| known.iter().copied().find(|known| *known == name);
    let lower = key.to_ascii_lowercase();
    [format!("{key}_s"), format!("{key}s")]
        .into_iter()
        .find_map(|guess| named(&guess))
        .or_else(|| [("timeout", "timeout_s"), ("ttl", "ttl_s")].into_iter().find(|(prefix, _)| lower.starts_with(prefix)).and_then(|(_, name)| named(name)))
}

/// ", in seconds" for a key in seconds (`timeout_s`), else nothing.
fn in_seconds(key: &str) -> &'static str {
    if key.ends_with("_s") { ", in seconds" } else { "" }
}

/// `keys` each in backticks, joined by `by`: names of the tools' own, never
/// a caller's ([`keys_listed`], [`hinted`]).
fn listed(keys: &[&str], by: &str) -> String {
    keys.iter().map(|key| format!("`{key}`")).collect::<Vec<_>>().join(by)
}

/// A `thread_ask_peer`'s `wait` of more than nothing, with no `blocking`
/// said (left out, or `null`): a question that asks to be blocking.
pub(crate) fn waits_unsaid(fields: &Map<String, Value>) -> bool {
    fields.get("blocking").is_none_or(Value::is_null) && fields.get("wait").and_then(Value::as_u64).is_some_and(|wait| wait > 0)
}

/// `text` as a `u64` when it is only ASCII digits and fits one.
fn digits(text: &str) -> Option<u64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::Command;
    use serde_json::json;
    use std::collections::HashMap;

    const ITEM: &str = "itm_01M9EP1RB5S2JDN5RBGCR35HKM";
    const ROLE: &str = "rol_01M97F0HQDXDRZVGH1J6FCRH5N";
    const JOB: &str = "job_01M9EP1RB5S2JDN5RBGCR35HKM";
    const WATCH: &str = "bwt_01ARZ3NDEKTSV4RRFFQ69G5FAV";

    /// [`super::coerced`], held to what the hub reads calls with
    /// ([`CoerceSchema`]): the same, for every schema and value tried here.
    fn coerced(schema: &Value, arguments: Value) -> Value {
        let read = super::coerced(schema, arguments.clone());
        assert_eq!(CoerceSchema::of(schema).coerced(arguments), read, "kept only as far as it is looked at");
        read
    }

    /// Every tool, sent every field its schema has, however deep, with each
    /// object and list as a JSON string (B104's wrapper at its worst), reads
    /// the same against the schema as kept as against the whole.
    #[test]
    fn a_schema_kept_reads_every_tools_calls_as_the_whole_one_does() {
        /// A value of every field `schemas` say, each object and list in it a string.
        fn wrapped(schemas: &[&Value], root: &Value, depth: usize) -> Value {
            let mut branches = Vec::new();
            for schema in schemas {
                leaves(schema, root, &mut branches, &mut Vec::new(), 0);
            }
            if depth < 6 {
                let named: std::collections::BTreeSet<&String> = branches.iter().filter_map(|branch| branch.get("properties")?.as_object()).flat_map(Map::keys).collect();
                if !named.is_empty() {
                    let mut fields = Map::new();
                    for key in named.into_iter().map(String::as_str).chain(["not_a_field"]) {
                        let mut wanted = Vec::new();
                        branches.iter().for_each(|branch| property_schema(branch, key, &mut wanted));
                        fields.insert(key.to_owned(), wrapped(&wanted, root, depth + 1));
                    }
                    return Value::Object(fields).to_string().into();
                }
                if branches.iter().any(|branch| kinds_of(branch).array) {
                    let mut wanted = Vec::new();
                    branches.iter().for_each(|branch| item_schema(branch, 0, &mut wanted));
                    return json!([wrapped(&wanted, root, depth + 1)]).to_string().into();
                }
            }
            json!("{\"a\":\"[1]\"}")
        }
        let schemas = schemas();
        assert!(schemas.len() > 100, "{} tools", schemas.len());
        let (mut changed, mut whole, mut kept) = (0, 0, 0);
        for (tool, schema) in &schemas {
            let compact = CoerceSchema::of(schema);
            assert!(compact.schema().is_object(), "{tool}'s reads again");
            (whole, kept) = (whole + schema.to_string().len(), kept + compact.0.len());
            let Value::String(text) = wrapped(&[schema], schema, 0) else { unreachable!("always a string") };
            // As a string whole, and as a harness sends them: an object of strings.
            for sent in [json!(text), serde_json::from_str(&text).unwrap()] {
                let read = super::coerced(schema, sent.clone());
                assert_eq!(compact.coerced(sent.clone()), read, "{tool}");
                changed += usize::from(read != sent);
            }
        }
        assert!(changed > 100, "only {changed} calls had anything to read");
        assert!(kept * 2 < whole, "{kept} bytes kept of {whole}");
    }

    /// A property named as a keyword is a property still, and what a keyword
    /// says in words is not kept.
    #[test]
    fn a_kept_schema_drops_words_and_never_a_property() {
        let list = json!({ "type": "array", "items": { "type": "object", "title": "T" }, "description": "words" });
        let schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "Args",
            "type": "object",
            "properties": { "description": list, "default": list, "title": { "$ref": "#/$defs/examples" } },
            "$defs": { "examples": { "type": ["object", "null"], "examples": [{}], "default": null } },
        });
        let bare = json!({ "type": "array", "items": { "type": "object" } });
        assert_eq!(
            CoerceSchema::of(&schema).schema(),
            json!({ "type": "object", "properties": { "description": bare, "default": bare, "title": { "$ref": "#/$defs/examples" } }, "$defs": { "examples": { "type": ["object", "null"] } } })
        );
        let read = coerced(&schema, json!({ "description": "[\"{}\"]", "default": "[]", "title": "{\"a\":1}" }));
        assert_eq!(read, json!({ "description": [{}], "default": [], "title": { "a": 1 } }));
    }

    /// Every tool's argument schema, as the hub reads calls against them.
    fn schemas() -> HashMap<String, Value> {
        crate::tools::argument_schemas(&crate::tools::offered(None), &crate::tools::read_tools(None), &crate::tools::hub_tools(None))
    }

    /// A call of `tool` with `arguments`, read as the hub reads it.
    fn read(tool: &str, arguments: Value) -> Value {
        let schemas = schemas();
        let schema = schemas.get(tool).unwrap_or_else(|| panic!("{tool} has a schema"));
        coerced(schema, arguments)
    }

    /// The command a call is, as the record reads it.
    fn command(name: &str, args: Value) -> Result<Command, serde_json::Error> {
        serde_json::from_value(json!({ "name": name, "args": args }))
    }

    /// Hill-Climb Wave 6E: a board `thread` sent as a string of digits is
    /// read as its seq on every board tool that takes one, a number is left
    /// as it is, a conversation thread's id is refused saying which is
    /// which, and any other string is left for serde to refuse.
    #[test]
    fn a_board_thread_sent_as_digits_is_its_seq_and_a_conversation_id_is_refused() {
        for tool in ["board_read", "board_reply", "board_post", "board_schedule"] {
            // `board_read` has no `body`, and refuses a key it does not have.
            let rest = if tool == "board_read" { "text" } else { "body" };
            for (sent, read) in [(json!("10758"), json!(10758)), (json!(10758), json!(10758)), (json!("0"), json!(0)), (json!("18446744073709551615"), json!(u64::MAX))] {
                let mut args = json!({ "thread": sent, rest: "Hi" });
                normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {sent}: {why}"));
                assert_eq!(args["thread"], read, "{tool} {sent}");
                assert_eq!(args[rest], "Hi", "{tool}: the rest untouched");
            }
            let mut args = json!({ "thread": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0", rest: "Hi" });
            let why = normalized(tool, &mut args).expect_err("a conversation id is refused");
            assert!(why.starts_with(&format!("the arguments of `{tool}`: `thread` expects a board post number")), "{why}");
            assert!(why.contains("not a conversation thread id") && why.contains("`recall_read` or `thread_send`"), "{why}");
            let mut args = json!({ "thread": "bpo_01M9SB85D2PMCJ5SQ1XVXPF0TF", rest: "Hi" });
            let why = normalized(tool, &mut args).expect_err("a post id is refused");
            assert!(why.starts_with(&format!("the arguments of `{tool}`: `thread` expects a board post number")), "{why}");
            assert!(why.contains("not a board post id (`bpo_…`)") && why.contains("`seq`"), "{why}");
            for bad in ["-1", "1.0", "999999999999999999999999", "18446744073709551616", "", " 1", "1 ", "+1", "1e3", "seq-1", "٣"] {
                let mut args = json!({ "thread": bad, rest: "Hi" });
                normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {bad:?}: {why}"));
                assert_eq!(args["thread"], json!(bad), "{tool} {bad:?}: left for serde to refuse");
            }
            for absent in [json!({ rest: "Hi" }), json!({ "thread": null, rest: "Hi" })] {
                let mut args = absent.clone();
                normalized(tool, &mut args).unwrap();
                assert_eq!(args, absent, "{tool}: nothing to read");
            }
        }
        // Read as the record and the board read them: a quoted seq is that
        // seq; a bad one is still refused.
        let mut reply = json!({ "thread": "10758", "body": "Hi" });
        normalized("board_reply", &mut reply).unwrap();
        let Ok(Command::BoardReply(reply)) = command("board.reply", reply) else { panic!("a quoted seq replies") };
        assert_eq!(reply.thread, Some(10758));
        let mut read = json!({ "thread": "10758" });
        normalized("board_read", &mut read).unwrap();
        let read: pill_proto::board::BoardReadArgs = from_args(read).expect("a quoted seq reads");
        assert_eq!(read.thread, Some(10758));
        for bad in ["-1", "1.0", "999999999999999999999999"] {
            let mut reply = json!({ "thread": bad, "body": "Hi" });
            normalized("board_reply", &mut reply).unwrap();
            assert!(command("board.reply", reply).is_err(), "{bad}");
            let mut read = json!({ "thread": bad });
            normalized("board_read", &mut read).unwrap();
            assert!(from_args::<pill_proto::board::BoardReadArgs>(read).is_err(), "{bad}");
        }
        // A tool outside the board-seq set keeps its `thread` as sent,
        // whatever it names (`thread_send`'s and `recall_read`'s name a
        // conversation thread).
        for tool in ["thread_send", "recall_read", "board_search"] {
            let mut args = json!({ "thread": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0" });
            normalized(tool, &mut args).unwrap();
            assert_eq!(args["thread"], "thr_01M9RGWQCG2B5RVPQDZ15TP7M0", "{tool}");
        }
    }

    /// Hill-Climb Wave 14A: no other name read as a field is a field its
    /// tool's offered schema declares, and every field it stands for is.
    #[test]
    fn no_synonym_is_a_field_of_its_tool() {
        let schemas = schemas();
        for (tool, field, alias) in SYNONYMS {
            let schema = schemas.get(*tool).unwrap_or_else(|| panic!("{tool} has a schema"));
            let properties = schema.get("properties").and_then(Value::as_object).unwrap_or_else(|| panic!("{tool} names its fields"));
            assert!(properties.contains_key(*field), "{tool}.{field} is a field");
            assert!(!properties.contains_key(*alias), "{tool}.{alias} is a field of its own: it may not stand for `{field}`");
        }
        // `board_reply` shows only some of `board_post`'s fields, and the
        // record reads every one of them: none of them is a synonym either.
        let (post_fields, _) = pill_proto::reads::schema_keys::<pill_proto::board::BoardPostArgs>();
        assert!(post_fields.iter().any(|key| key == "thread") && post_fields.iter().any(|key| key == "reply_to"), "{post_fields:?}");
        for (_, field, alias) in SYNONYMS.iter().filter(|(tool, _, _)| *tool == "board_reply") {
            assert!(!post_fields.iter().any(|key| key == alias), "board_reply.{alias} is a `BoardPostArgs` field: it may not stand for `{field}`");
        }
    }

    /// Hill-Climb Wave 11B: every name of [`SERDE_NAMES`] is one its tool's
    /// schema does not say, for a field it does. (An alias with no row here
    /// is not seen by this.)
    #[test]
    fn wave_11b_no_serde_name_is_a_field_of_its_tool() {
        let schemas = schemas();
        for (tool, field, name) in SERDE_NAMES {
            let schema = schemas.get(*tool).unwrap_or_else(|| panic!("{tool} has a schema"));
            let properties = schema.get("properties").and_then(Value::as_object).unwrap_or_else(|| panic!("{tool} names its fields"));
            assert!(properties.contains_key(*field), "{tool}.{field} is a field");
            assert!(!properties.contains_key(*name), "{tool}.{name} is in the schema: it is no other name for `{field}`");
        }
    }

    /// Review 1 P2-1: a `focus` that reads as a path meant `focus_paths`:
    /// never read as `short_desc`, so the call is refused, not read as an
    /// update that names nothing; a `focus` in words is.
    #[test]
    fn a_focus_that_reads_as_a_path_is_never_a_short_desc() {
        for path in ["pill/crates/hub/src/tool_args.rs", "tool_args.rs", "crates\\hub\\src", "src/"] {
            let sent = json!({ "title": "Wave 14A", "focus": path });
            let mut args = sent.clone();
            let why = normalized("thread_register", &mut args).expect_err(path);
            assert_eq!(args, sent, "{path}: left as sent");
            // Never an update that keeps the words and drops the path.
            assert!(why.contains("missing field `short_desc`") && why.contains("`focus`") && why.contains("`focus_paths`"), "{path}: {why}");
        }
        for words in ["Fixing the synonyms", "synonyms", "Wave 14A: tool_args.rs fixes"] {
            let mut args = json!({ "title": "Wave 14A", "focus": words });
            normalized("thread_register", &mut args).unwrap();
            let Ok(Command::ThreadRegister(register)) = command("thread.register", args.clone()) else { panic!("{words}: {args}") };
            assert_eq!(register.short_desc, words);
        }
        // `description` and `summary` say words whatever they hold.
        let mut args = json!({ "title": "Wave 14A", "summary": "tool_args.rs" });
        normalized("thread_register", &mut args).unwrap();
        assert_eq!(args["short_desc"], "tool_args.rs");
    }

    /// Review 1 M1: a `table` or `kind` that names no collection is left
    /// as sent, so an `id`'s prefix still names it (`kind: "item"` beside
    /// an `itm_…`); one that names a collection is read as it.
    #[test]
    fn a_kind_that_names_no_collection_leaves_the_id_to_name_it() {
        use pill_proto::reads::RowCollection;
        let sent = json!({ "id": ITEM, "kind": "item" });
        let mut args = sent.clone();
        normalized("record_rows", &mut args).unwrap();
        assert_eq!(args, sent, "left as sent");
        assert_eq!(crate::tool_aliases::record_rows_collection(&mut args).unwrap(), Some(RowCollection::Items));
        assert_eq!(args["collection"], "items");
        for (alias, name, collection) in [("table", "jobs", RowCollection::Jobs), ("kind", "jobs", RowCollection::Jobs), ("table", "items", RowCollection::Items), ("kind", "items", RowCollection::Items)] {
            let mut args = json!({ "id": ITEM, alias: name });
            normalized("record_rows", &mut args).unwrap();
            assert_eq!(args, json!({ "id": ITEM, "collection": name }), "{alias}: {name}");
            assert_eq!(crate::tool_aliases::record_rows_collection(&mut args).unwrap(), None, "given, not inferred");
            let rows: pill_proto::reads::RecordRowsArgs = from_args(args).expect("rows");
            assert_eq!(rows.collection, collection, "{alias}: {name}");
        }
    }

    /// Hill-Climb Wave 14A: each other name, sent alone for a field left
    /// out, is that field, read as the record reads it, and counted.
    #[test]
    fn a_field_sent_by_one_other_name_is_read_as_the_field() {
        let before: HashMap<(&str, &str), u64> = synonym_hits().into_iter().map(|(tool, alias, hits)| ((tool, alias), hits)).collect();
        for (tool, field, alias) in SYNONYMS {
            let value = match *field {
                "question" => json!("what shipped?"),
                "collection" => json!("items"),
                "short_desc" => json!("Wave 14A"),
                "slug" => json!("playbooks/gemini-led-gate"),
                "item" => json!(ITEM),
                "job" => json!(JOB),
                "watch" => json!(WATCH),
                "channel" => json!("ops/deploys"),
                _ => json!(10758),
            };
            let mut args = json!({ (*alias): value.clone(), "limit": 5 });
            normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool}.{alias}: {why}"));
            assert_eq!(args, json!({ (*field): value, "limit": 5 }), "{tool}.{alias}");
            // Sent `null` beside it, the field is still read from it.
            let mut args = json!({ (*field): null, (*alias): value.clone() });
            normalized(tool, &mut args).unwrap();
            assert_eq!(args, json!({ (*field): value }), "{tool}.{alias} beside a null {field}");
        }
        for ((tool, alias, hits), (_, field, _)) in synonym_hits().into_iter().zip(SYNONYMS) {
            assert!(hits >= before[&(tool, alias)] + 2, "{tool}.{alias} -> {field} counted");
        }

        // Read as the record reads them.
        let mut ask = json!({ "query": "what shipped?" });
        normalized("recall_ask", &mut ask).unwrap();
        let ask: pill_proto::reads::RecallAskArgs = from_args(ask).expect("a recall question");
        assert_eq!(ask.question, "what shipped?");
        for alias in ["table", "kind"] {
            let mut rows = json!({ alias: "items", "limit": 5 });
            normalized("record_rows", &mut rows).unwrap();
            let rows: pill_proto::reads::RecordRowsArgs = from_args(rows).expect("rows");
            assert_eq!(rows.collection, pill_proto::reads::RowCollection::Items, "{alias}");
            // One that names no collection is left as sent: `collection`
            // is still missing.
            let mut rows = json!({ alias: "nope" });
            normalized("record_rows", &mut rows).unwrap();
            assert_eq!(rows, json!({ alias: "nope" }), "{alias}");
            let why = from_args::<pill_proto::reads::RecordRowsArgs>(rows).expect_err("no collection").to_string();
            assert!(why.contains("missing field `collection`"), "{why}");
        }
        for alias in ["description", "summary", "focus"] {
            let mut args = json!({ "title": "Wave 14A", alias: "Synonyms", "focus_paths": ["pill/crates/hub/src/tool_args.rs"] });
            normalized("thread_register", &mut args).unwrap();
            let Ok(Command::ThreadRegister(register)) = command("thread.register", args.clone()) else { panic!("{alias}: {args}") };
            assert_eq!((register.short_desc.as_str(), register.focus_paths.as_ref().map_or(0, Vec::len)), ("Synonyms", 1), "{alias}");
        }
        for alias in ["post", "parent", "re", "seq"] {
            // A string of digits is its seq, as a `thread` sent so is.
            for sent in [json!(10758), json!("10758")] {
                let mut args = json!({ alias: sent, "body": "Hi" });
                normalized("board_reply", &mut args).unwrap();
                assert_eq!(args, json!({ "thread": 10758, "body": "Hi" }), "{alias} {sent}");
                let Ok(Command::BoardReply(reply)) = command("board.reply", args) else { panic!("{alias}: a reply") };
                assert_eq!(reply.thread, Some(10758));
            }
            // A conversation thread's id, or a post's, is refused as a
            // `thread` sent so is.
            for (id, says) in [("thr_01M9RGWQCG2B5RVPQDZ15TP7M0", "not a conversation thread id"), ("bpo_01M9SB85D2PMCJ5SQ1XVXPF0TF", "not a board post id")] {
                let mut args = json!({ alias: id, "body": "Hi" });
                let why = normalized("board_reply", &mut args).expect_err(id);
                assert!(why.starts_with("the arguments of `board_reply`: `thread` expects a board post number") && why.contains(says), "{alias}: {why}");
            }
        }
        // Another tool's names are its own.
        for (tool, args) in [("board_post", json!({ "post": 7, "body": "Hi" })), ("recall_read", json!({ "query": "x" })), ("thread_send", json!({ "summary": "x" })), ("records", json!({ "table": "items" }))] {
            let mut read = args.clone();
            normalized(tool, &mut read).unwrap();
            assert_eq!(read, args, "{tool}");
        }
    }

    /// Hill-Climb Wave 14A: the field sent beside another name, two other
    /// names sent at once, or one that is no string (nor, for a `thread`, a
    /// number), are left as sent: which was meant is never guessed.
    #[test]
    fn a_synonym_beside_its_field_or_another_is_left_as_sent() {
        let cases = [
            ("recall_ask", json!({ "question": "a", "query": "b" })),
            ("record_rows", json!({ "collection": "items", "table": "asks" })),
            ("record_rows", json!({ "table": "items", "kind": "asks" })),
            ("record_rows", json!({ "table": "items", "kind": "items" })),
            ("thread_register", json!({ "title": "t", "short_desc": "a", "summary": "b" })),
            ("board_reply", json!({ "thread": 7, "post": 8, "body": "Hi" })),
            ("board_reply", json!({ "post": 7, "parent": 8, "body": "Hi" })),
            ("board_reply", json!({ "re": 7, "seq": 7, "body": "Hi" })),
            ("board_reply", json!({ "post": { "seq": 7 }, "body": "Hi" })),
            ("recall_ask", json!({ "query": ["a"] })),
            ("record_rows", json!({ "table": 3 })),
        ];
        for (tool, sent) in cases {
            let mut args = sent.clone();
            normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {sent}: {why}"));
            assert_eq!(args, sent, "{tool}: left as sent");
        }
        // A question sent both ways is still asked, as its `question`: a
        // serde alias for `query` would refuse it as sent twice (Hill-Climb
        // 8C).
        let both: pill_proto::reads::RecallAskArgs = from_args(json!({ "question": "a", "query": "b" })).expect("a recall question");
        assert_eq!(both.question, "a");
        // A registration whose words are left so is refused for the field it
        // wants, naming what was sent: never kept as it was, unsaid.
        for sent in [json!({ "title": "t", "description": "a", "summary": "b" }), json!({ "title": "t", "description": "a", "summary": "b", "focus": "c" }), json!({ "title": "t", "focus": ["pill/crates/hub/src"] })] {
            let mut args = sent.clone();
            let why = normalized("thread_register", &mut args).expect_err("no short_desc");
            assert_eq!(args, sent, "left as sent");
            assert!(why.contains("missing field `short_desc`"), "{why}");
        }
        // So too a name that is no field's, alone or beside a blank
        // `short_desc`, and each of them is named.
        for (sent, unread) in [
            (json!({ "title": "t", "desc": "a" }), vec!["`desc` is not read"]),
            (json!({ "title": "t", "short_description": "a" }), vec!["`short_description` is not read"]),
            (json!({ "title": "t", "paths": ["pill/crates/hub/src/tool_args.rs"] }), vec!["`paths` is not read", "`focus_paths`"]),
            (json!({ "title": "t", "short_desc": "", "summary": "a" }), vec!["`summary` is not read"]),
            (json!({ "title": "t", "short_desc": " \n", "focus": "src/a.rs" }), vec!["`focus` is not read"]),
            (json!({ "short_desc": "", "desc": "a", "paths": ["src/a.rs"], "description": "b" }), vec!["`description`", "`desc`", "`paths`", "are not read"]),
        ] {
            let mut args = sent.clone();
            let why = normalized("thread_register", &mut args).expect_err("something is not read");
            assert_eq!(args, sent, "left as sent");
            assert!(why.contains("missing field `short_desc`") && unread.iter().all(|says| why.contains(says)), "{sent}: {why}");
        }
        // A `null` says nothing, and one that says its `short_desc` is read
        // as ever.
        for sent in [
            json!({ "title": "t", "desc": null, "summary": null, "focus_paths": [] }),
            json!({ "title": "t", "short_desc": "", "thread": null, "reason": "hourly_refresh", "lineage_note": "n", "expect_revision": 1 }),
            json!({ "title": "t", "short_desc": "a", "paths": ["src/a.rs"] }),
        ] {
            let mut args = sent.clone();
            normalized("thread_register", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!(args, sent, "left as sent");
        }
        // With none of them sent, it is an update that keeps its words.
        let mut args = json!({ "focus_paths": ["pill/crates/hub/src/tool_args.rs"] });
        normalized("thread_register", &mut args).unwrap();
        let Ok(Command::ThreadRegister(register)) = command("thread.register", args) else { panic!("an update") };
        assert_eq!((register.title.as_str(), register.short_desc.as_str()), ("", ""));
    }

    /// Hill-Climb 5B: an update of a registration's paths alone may carry the
    /// hub's `idempotency_key`, not yet stripped: it is no word left unread,
    /// and is never named beside one that is.
    #[test]
    fn a_registration_may_carry_an_idempotency_key() {
        for sent in [
            json!({ "focus_paths": ["pill/crates/hub/src/tool_args.rs"], "idempotency_key": "k-1" }),
            json!({ "short_desc": "", "focus_paths": [], "idempotency_key": "k-1" }),
        ] {
            let mut args = sent.clone();
            normalized("thread_register", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!(args, sent, "left as sent, its key for the hub to take");
        }
        let mut args = json!({ "paths": ["src/a.rs"], "idempotency_key": "k-1" });
        let why = normalized("thread_register", &mut args).expect_err("`paths` is not read");
        assert!(why.contains("`paths` is not read") && !why.contains(crate::tools::IDEMPOTENCY_KEY), "{why}");
    }

    /// [`THREAD_REGISTER_FIELDS`] is every field `ThreadRegister` reads: a
    /// field added to it is read here too, never refused as no field.
    #[test]
    fn every_field_of_a_registration_is_known() {
        let commands = pill_proto::registry();
        let read = commands.iter().find(|spec| spec.name == "thread.register").expect("it is a command");
        let mut fields: Vec<&str> = read.args["properties"].as_object().expect("its fields").keys().map(String::as_str).collect();
        // The hub's own, which no schema shows.
        fields.push("expect_revision");
        fields.sort_unstable();
        let mut known = THREAD_REGISTER_FIELDS.to_vec();
        known.sort_unstable();
        assert_eq!(known, fields);
    }

    /// Hill-Climb Wave 14A: a reply sent `to` something with no `thread`
    /// is refused naming both, never written; with a `thread` (or one
    /// other name for it), `to` is left for the record.
    #[test]
    fn a_reply_sent_to_something_with_no_thread_is_refused() {
        let hint = "the arguments of `board_reply`: `board_reply` needs `thread` (board post seq integer); unknown key `to`";
        for sent in [json!({ "to": 10758, "body": "Hi" }), json!({ "to": "10758", "body": "Hi" }), json!({ "to": "@hive", "thread": null, "body": "Hi" }), json!({ "to": 7, "post": 7, "parent": 8, "body": "Hi" })] {
            let mut args = sent.clone();
            assert_eq!(normalized("board_reply", &mut args).expect_err("refused"), hint, "{sent}");
        }
        let mut args = json!({ "to": 7, "thread": 9, "body": "Hi" });
        normalized("board_reply", &mut args).unwrap();
        assert_eq!(args["thread"], 9);
        let mut args = json!({ "to": 7, "post": 9, "body": "Hi" });
        normalized("board_reply", &mut args).unwrap();
        assert_eq!((args["thread"].clone(), args["to"].clone()), (json!(9), json!(7)));
        let mut args = json!({ "to": null, "body": "Hi" });
        normalized("board_reply", &mut args).unwrap();
        // Review 1 P2-2: a `reply_to` names the message answered, and its
        // thread with it: `to` beside it is left for the record.
        let mut args = json!({ "reply_to": 7, "to": "hive", "body": "Hi" });
        normalized("board_reply", &mut args).expect("a reply_to replies");
        assert_eq!(args, json!({ "reply_to": 7, "to": "hive", "body": "Hi" }));
        let Ok(Command::BoardReply(reply)) = command("board.reply", args) else { panic!("a reply") };
        assert_eq!((reply.reply_to, reply.thread), (Some(7), None));
        let mut args = json!({ "reply_to": null, "to": "hive", "body": "Hi" });
        assert!(normalized("board_reply", &mut args).is_err(), "a null reply_to names nothing");
        // Only `board_reply` reads `to` so.
        let mut args = json!({ "to": 7, "body": "Hi" });
        normalized("board_post", &mut args).unwrap();
    }

    /// `jobs` is a `record_rows` collection (`RowCollection::Jobs`): named
    /// as `collection`, or as `table`, it reads as one, never refused.
    #[test]
    fn record_rows_reads_jobs_as_a_collection() {
        for sent in [json!({ "collection": "jobs" }), json!({ "table": "jobs" }), json!({ "kind": "jobs" })] {
            let mut args = sent.clone();
            normalized("record_rows", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            let rows: pill_proto::reads::RecordRowsArgs = from_args(args).expect("jobs rows");
            assert_eq!(rows.collection, pill_proto::reads::RowCollection::Jobs, "{sent}");
        }
    }

    /// Hill-Climb Wave 6E: a `thread_ask_peer` `wait` of more than nothing
    /// with no `blocking` asks a blocking question; a `wait` of 0, or a
    /// `blocking` said outright, is left as sent.
    #[test]
    fn a_peer_question_with_a_wait_and_no_blocking_blocks() {
        let cases = [
            (json!({ "wait": 30 }), Some(json!(true))),
            (json!({ "wait": 30, "blocking": null }), Some(json!(true))),
            (json!({ "wait": 0 }), None),
            (json!({ "wait": 0, "blocking": null }), Some(Value::Null)),
            (json!({ "wait": 0, "blocking": false }), Some(json!(false))),
            (json!({ "wait": 0, "blocking": true }), Some(json!(true))),
            (json!({ "wait": 30, "blocking": false }), Some(json!(false))),
            (json!({ "wait": 30, "blocking": true }), Some(json!(true))),
            (json!({ "blocking": false }), Some(json!(false))),
            (json!({}), None),
            (json!({ "wait": null }), None),
            (json!({ "wait": -5 }), None),
            (json!({ "wait": 1.5 }), None),
            (json!({ "wait": "30" }), None),
        ];
        for (sent, blocking) in cases {
            let mut args = sent.clone();
            args["thread"] = json!("thr_01M9RGWQCG2B5RVPQDZ15TP7M0");
            args["text"] = json!("Which port?");
            normalized("thread_ask_peer", &mut args).unwrap();
            assert_eq!(args.get("blocking").cloned(), blocking, "{sent}");
            // A `wait` of 0 on a question that does not block is dropped;
            // every other `wait` is left as sent.
            let dropped = sent.get("wait") == Some(&json!(0)) && sent.get("blocking") != Some(&json!(true));
            let kept = if dropped { None } else { sent.get("wait") };
            assert_eq!(args.get("wait"), kept, "{sent}");
        }
        // Read as the record reads it: blocking with its wait; said not
        // blocking, kept so (and the record refuses it as before).
        let mut args = json!({ "thread": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0", "text": "Which port?", "wait": 30 });
        normalized("thread_ask_peer", &mut args).unwrap();
        let Ok(Command::ThreadAskPeer(asked)) = command("thread.ask_peer", args) else { panic!("a peer question") };
        assert!(asked.blocking && asked.wait == Some(30), "{asked:?}");
        let mut args = json!({ "thread": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0", "text": "Which port?", "wait": 30, "blocking": false });
        normalized("thread_ask_peer", &mut args).unwrap();
        let Ok(Command::ThreadAskPeer(asked)) = command("thread.ask_peer", args) else { panic!("a peer question") };
        assert!(!asked.blocking && asked.wait == Some(30), "{asked:?}");
        // A `wait` of 0, not blocking: no wait at all, and not blocking.
        for sent in [json!({ "wait": 0 }), json!({ "wait": 0, "blocking": false }), json!({ "wait": 0, "blocking": null })] {
            let mut args = sent.clone();
            args["thread"] = json!("thr_01M9RGWQCG2B5RVPQDZ15TP7M0");
            args["text"] = json!("Which port?");
            normalized("thread_ask_peer", &mut args).unwrap();
            let Ok(Command::ThreadAskPeer(asked)) = command("thread.ask_peer", args) else { panic!("{sent}: a peer question") };
            assert!(!asked.blocking && asked.wait.is_none(), "{sent}: {asked:?}");
        }
        // Said blocking with a `wait` of 0: kept, for the record to refuse.
        let mut args = json!({ "thread": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0", "text": "Which port?", "wait": 0, "blocking": true });
        normalized("thread_ask_peer", &mut args).unwrap();
        let Ok(Command::ThreadAskPeer(asked)) = command("thread.ask_peer", args) else { panic!("a peer question") };
        assert!(asked.blocking && asked.wait == Some(0), "{asked:?}");
        // Another tool's `wait` is its own.
        let mut args = json!({ "wait": 30 });
        normalized("board_read", &mut args).unwrap();
        assert_eq!(args, json!({ "wait": 30 }));
    }

    #[test]
    fn board_post_and_reply_read_labels_sent_as_a_string() {
        for (tool, name) in [("board_post", "board.post"), ("board_reply", "board.reply")] {
            for (sent, wanted) in [("{}", json!({})), ("{\"k\":\"v\"}", json!({ "k": "v" })), ("  {\"step\": \"1\", \"bug\": \"B104\"}\n", json!({ "step": "1", "bug": "B104" }))] {
                let mut args = json!({ "channel": "waves/active", "body": "hi", "labels": sent });
                if tool == "board_reply" {
                    args["thread"] = json!(7);
                }
                let args = read(tool, args);
                assert_eq!(args["labels"], wanted, "{tool}: {sent}");
                assert_eq!(args["body"], "hi");
                command(name, args.clone()).unwrap_or_else(|e| panic!("{tool}: {args}: {e}"));
            }
        }
    }

    /// `board_reply`'s own small schema still has the hub read `labels`
    /// and `attachments` sent as JSON strings, and leaves every other
    /// `board_post` field it does not show as sent, for the record to read.
    #[test]
    fn board_reply_reads_nested_fields_sent_as_strings_and_keeps_the_rest() {
        let args = read(
            "board_reply",
            json!({
                "thread": 7, "body": "hi", "reply_to": 9, "after": 9, "channel": "waves/active",
                "labels": "{\"kind\": \"bug\"}",
                "attachments": "[{\"name\": \"log\", \"file\": \"/tmp/log\"}]",
                "data": "{\"stays\": \"a string\"}",
            }),
        );
        assert_eq!(args["labels"], json!({ "kind": "bug" }));
        assert_eq!(args["attachments"], json!([{ "name": "log", "file": "/tmp/log" }]));
        assert_eq!(args["data"], json!("{\"stays\": \"a string\"}"));
        assert_eq!((args["after"].clone(), args["channel"].clone()), (json!(9), json!("waves/active")));
        let Ok(Command::BoardReply(reply)) = command("board.reply", args.clone()) else { panic!("{args}") };
        assert_eq!((reply.thread, reply.reply_to, reply.after, reply.attachments.len()), (Some(7), Some(9), Some(9), 1));

        let post = read("board_post", json!({ "channel": "waves/active", "body": "hi", "labels": "{\"k\":\"v\"}", "attachments": "[{\"name\":\"log\",\"file\":\"/tmp/log\"}]" }));
        assert_eq!((post["labels"].clone(), post["attachments"][0]["name"].clone()), (json!({ "k": "v" }), json!("log")));
        assert!(matches!(command("board.post", post.clone()), Ok(Command::BoardPost(_))), "{post}");
    }

    /// `item_file` takes a bare role ID for `holder` as sent, and `null`
    /// for `closes_on`; a `Holder` sent as a JSON string is still unwrapped.
    #[test]
    fn item_file_takes_a_bare_role_holder_and_a_null_closes_on() {
        let file = read("item_file", json!({ "title": "t", "holder": ROLE, "closes_on": null }));
        assert_eq!((file["holder"].clone(), file["closes_on"].clone()), (json!(ROLE), Value::Null));
        let Ok(Command::ItemFile(item)) = command("item.file", file.clone()) else { panic!("{file}") };
        assert_eq!(item.holder, Some(pill_proto::Holder::Agent { role: Some(pill_proto::RoleId::parse(ROLE).unwrap()) }));
        assert_eq!(item.closes_on, pill_proto::ClosesOn::Manual);
    }

    #[test]
    fn tagged_enums_sent_as_a_string_are_read() {
        let file = read(
            "item_file",
            json!({
                "title": "t",
                "holder": format!("{{\"kind\":\"agent\",\"role\":\"{ROLE}\"}}"),
                "closes_on": "{\"kind\":\"check\",\"name\":\"ci\"}",
            }),
        );
        assert_eq!(file["holder"], json!({ "kind": "agent", "role": ROLE }));
        assert_eq!(file["closes_on"], json!({ "kind": "check", "name": "ci" }));
        assert!(matches!(command("item.file", file.clone()), Ok(Command::ItemFile(_))), "{file}");

        let hold = read("item_hold", json!({ "item": ITEM, "holder": "{\"kind\": \"none\"}" }));
        assert_eq!(hold["holder"], json!({ "kind": "none" }));
        assert!(matches!(command("item.hold", hold.clone()), Ok(Command::ItemHold(_))), "{hold}");

        let close = read("item_close", json!({ "item": ITEM, "proof": "{\"kind\":\"manual\",\"note\":\"done {see} [here]\"}" }));
        assert_eq!(close["proof"], json!({ "kind": "manual", "note": "done {see} [here]" }));
        assert!(matches!(command("item.close", close.clone()), Ok(Command::ItemClose(_))), "{close}");
    }

    #[test]
    fn structs_and_lists_of_objects_sent_as_a_string_are_read() {
        let watch = read("board_watch", json!({ "scope": "waves", "filter": "{\"labels\":[\"step=1\"],\"text\":\"[x]\"}", "until_closed": format!("{{\"kind\":\"item\",\"id\":\"{ITEM}\"}}") }));
        assert_eq!(watch["filter"], json!({ "labels": ["step=1"], "text": "[x]" }));
        assert_eq!(watch["until_closed"], json!({ "kind": "item", "id": ITEM }));
        assert!(matches!(command("board.watch", watch.clone()), Ok(Command::BoardWatch(_))), "{watch}");

        // A list sent as a string, and objects in it sent as strings too.
        let file = read(
            "item_file",
            json!({
                "title": "t",
                "things": "[{\"key\":\"pr:1\",\"kind\":\"pr\"}, \"{\\\"key\\\":\\\"pr:2\\\"}\"]",
                "waits_on": [ "{\"on\":{\"kind\":\"event\",\"pattern\":\"ask.answered\"}}" ],
            }),
        );
        assert_eq!(file["things"], json!([{ "key": "pr:1", "kind": "pr" }, { "key": "pr:2" }]));
        assert_eq!(file["waits_on"], json!([{ "on": { "kind": "event", "pattern": "ask.answered" } }]));
        assert!(matches!(command("item.file", file.clone()), Ok(Command::ItemFile(_))), "{file}");

        let post = read("board_post", json!({ "body": "b", "attachments": "[{\"name\":\"a.png\",\"file\":\"/tmp/a.png\"}]" }));
        assert_eq!(post["attachments"], json!([{ "name": "a.png", "file": "/tmp/a.png" }]));
        assert!(matches!(command("board.post", post.clone()), Ok(Command::BoardPost(_))), "{post}");

        let raise = read("ask_raise", json!({ "title": "Ship it?", "parts": "[{\"kind\":\"text\",\"question\":\"Where?\"}]" }));
        assert_eq!(raise["parts"], json!([{ "kind": "text", "question": "Where?" }]));
        assert!(matches!(command("ask.raise", raise.clone()), Ok(Command::AskRaise(_))), "{raise}");
    }

    /// B104: every list or object field of `ask_raise` (the ask's, a
    /// part's and an option's), sent as a JSON string, even inside another
    /// one sent so, is read against the schema `ask_raise` is offered with,
    /// and the ask then reads with nothing lost.
    #[test]
    fn every_list_and_object_of_ask_raise_sent_as_a_string_is_read() {
        let s = |value: Value| Value::String(value.to_string());
        let option_blocks = json!([{ "kind": "link", "url": "https://example.com" }]);
        let options = json!([
            { "id": "a", "label": "A", "consequence": "Ships A.", "blocks": s(option_blocks.clone()) },
            { "id": "b", "label": "B", "consequence": "Ships B." }
        ]);
        let part_blocks = json!([{ "kind": "quote", "text": "Ship it." }]);
        let on = json!({ "last_message": "Ready?" });
        let messages = json!(["Hi.", "Bye."]);
        let proofs = json!([{ "what": "Counsel's review", "version": "draft 7" }]);
        let from = json!(["Legal", "Design"]);
        let of = json!({ "kind": "rule" });
        let accept = json!([".pdf", "image/*"]);
        let when = json!({ "answered": { "part": "p1" } });
        let parts = json!([
            { "kind": "choice", "id": "p1", "question": "Which?", "options": s(options.clone()), "blocks": s(part_blocks.clone()), "on": s(on.clone()) },
            { "kind": "draft", "recipient": "Ana", "text": "Hi.\n\nBye.", "messages": s(messages.clone()) },
            { "kind": "sign_off", "what": "The contract", "proofs": s(proofs.clone()) },
            { "kind": "pick", "question": "Who?", "from": s(from.clone()) },
            { "kind": "change", "of": s(of.clone()), "after": "Never after 18:00." },
            { "kind": "file", "question": "The statement", "accept": s(accept.clone()) },
            { "kind": "text", "question": "Why?", "when": s(when.clone()) }
        ]);
        let attachments = json!([{ "kind": "link", "at": "https://example.com/pr/1", "title": "The pull request" }]);
        let figures = json!([{ "label": "Size", "value": "3.9 KB" }]);
        let plan = json!([{ "text": "Merge it.", "stops_if": "CI fails." }]);
        let not_measured = json!([{ "kind": "pending", "text": "Live latency." }]);
        let blocks = json!([{ "kind": "link", "url": "https://example.com" }]);
        let raise = read(
            "ask_raise",
            json!({
                "title": "Ship it?",
                "context": "Whether to ship the smaller ask_raise schema to every thread now.",
                "parts": s(parts),
                "attachments": s(attachments.clone()),
                "figures": s(figures.clone()),
                "plan": s(plan.clone()),
                "not_measured": s(not_measured.clone()),
                "blocks": s(blocks.clone()),
            }),
        );
        for (name, wanted) in [("attachments", &attachments), ("figures", &figures), ("plan", &plan), ("not_measured", &not_measured), ("blocks", &blocks)] {
            assert_eq!(&raise[name], wanted, "{name}");
        }
        let read_parts = &raise["parts"];
        assert_eq!(read_parts[0]["options"][0]["blocks"], option_blocks);
        assert_eq!(read_parts[0]["options"][1], options[1]);
        for (at, name, wanted) in [
            (0, "blocks", &part_blocks),
            (0, "on", &on),
            (1, "messages", &messages),
            (2, "proofs", &proofs),
            (3, "from", &from),
            (4, "of", &of),
            (5, "accept", &accept),
            (6, "when", &when),
        ] {
            assert_eq!(&read_parts[at][name], wanted, "part {at}'s `{name}`");
        }
        // Words stay words.
        assert_eq!(read_parts[1]["text"], "Hi.\n\nBye.");
        let Ok(Command::AskRaise(ask)) = command("ask.raise", raise.clone()) else { panic!("{raise}") };
        assert_eq!(ask.parts.len(), 7);
        assert!(pill_proto::ask::check_parts(&ask.parts).is_empty(), "{:?}", pill_proto::ask::check_parts(&ask.parts));
        assert_eq!((ask.attachments.len(), ask.brief.figures.len(), ask.brief.plan.len(), ask.brief.not_measured.len(), ask.blocks.len()), (1, 1, 1, 1, 1));
        assert!(matches!(&ask.parts[0].spec, pill_proto::PartSpec::Choice { options, .. } if options[0].blocks.len() == 1));
        assert!(ask.parts[0].on.as_ref().is_some_and(|on| on.last_message.as_deref() == Some("Ready?")));
        assert!(ask.parts[6].when.is_some() && ask.parts[0].blocks.len() == 1);
    }

    /// Several gates read alike however an agent sends them: in `gates`, as
    /// the list `item_file` takes in `gate`, as a string holding the list,
    /// or in both. What is no list of names is refused, saying where.
    #[test]
    fn an_asks_gates_are_read_however_they_are_sent() {
        let ask = |extra: Value| {
            let mut args = json!({ "title": "Ship it?", "context": "The release goes out.", "parts": [approve_part()] });
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            super::command("ask.raise", read("ask_raise", args))
        };
        let both = ["outside", "irreversible"];
        for (sent, wanted) in [
            (json!({ "gates": both }), &both[..]),
            (json!({ "gate": both }), &both[..]),
            (json!({ "gate": both, "gates": null }), &both[..]),
            (json!({ "gates": "[\"outside\",\"irreversible\"]" }), &both[..]),
            (json!({ "gate": "outside", "gates": ["irreversible"] }), &both[..]),
            (json!({ "gate": ["outside"], "gates": ["irreversible", "outside"] }), &both[..]),
            (json!({ "gate": "outside" }), &both[..1]),
            (json!({ "gate": ["outside"] }), &both[..1]),
            (json!({ "gate": [] }), &[]),
            (json!({ "gate": null }), &[]),
        ] {
            let Ok(Command::AskRaise(raise)) = ask(sent.clone()) else { panic!("{sent}: {:?}", ask(sent.clone())) };
            assert_eq!(raise.all_gates(), wanted, "{sent}");
        }
        for (sent, says) in [
            (json!({ "gate": ["outside", 7] }), "integer"),
            (json!({ "gate": { "name": "outside" } }), "map"),
            (json!({ "gate": ["outside"], "gates": "irreversible" }), "gate"),
            (json!({ "gates": "irreversible" }), "gates"),
        ] {
            let why = ask(sent.clone()).expect_err("refused");
            assert!(why.contains(says), "{sent}: {why}");
        }
    }

    fn approve_part() -> Value {
        json!({ "kind": "approve", "action": "Ship it", "does": "Ships it.", "where": "The site", "undo": "Roll back." })
    }

    #[test]
    fn strings_and_freeform_fields_stay_strings() {
        let post = read(
            "board_post",
            json!({ "channel": "c", "body": "{\"not\":\"coerced\"}", "data": "{\"stays\":\"a string\"}", "schema": "[keep]", "labels": { "k": "{\"v\":1}" } }),
        );
        assert_eq!(post["body"], "{\"not\":\"coerced\"}");
        assert_eq!(post["data"], "{\"stays\":\"a string\"}");
        assert_eq!(post["schema"], "[keep]");
        // A label's value is a string: kept as sent.
        assert_eq!(post["labels"]["k"], "{\"v\":1}");

        let file = read("item_file", json!({ "title": "[keep]", "body": "{\"a\":1}", "note": "[1,2]" }));
        assert_eq!(file["title"], "[keep]");
        assert_eq!(file["body"], "{\"a\":1}");
        assert_eq!(file["note"], "[1,2]");
    }

    #[test]
    fn a_string_that_is_not_clean_json_is_left_for_serde_to_refuse() {
        for bad in ["{\"k\":", "{k: v}", "{} trailing", "[1,2", "\"{}\"", "k=v"] {
            let post = read("board_post", json!({ "body": "b", "labels": bad }));
            assert_eq!(post["labels"], bad, "{bad}");
            let error = command("board.post", post).expect_err(bad).to_string();
            assert!(error.contains("invalid type: string"), "{bad}: {error}");
        }
        // An object's string that is a list, or a list's that is an
        // object, is not the shape wanted: left as it was.
        let post = read("board_post", json!({ "body": "b", "labels": "[\"k=v\"]", "attachments": "{\"name\":\"a\"}" }));
        assert_eq!(post["labels"], "[\"k=v\"]");
        assert_eq!(post["attachments"], "{\"name\":\"a\"}");
        assert!(command("board.post", post).is_err());
    }

    #[test]
    fn arguments_sent_whole_as_a_string_are_read() {
        let post = read("board_post", json!("{\"body\":\"b\",\"labels\":\"{\\\"k\\\":\\\"v\\\"}\"}"));
        assert_eq!(post, json!({ "body": "b", "labels": { "k": "v" } }));
    }

    #[test]
    fn nullable_and_branching_schemas() {
        let schema = json!({
            "type": "object",
            "properties": {
                "nullable_ref": { "anyOf": [{ "$ref": "#/$defs/Thing" }, { "type": "null" }] },
                "nullable_type": { "type": ["object", "null"], "properties": { "list": { "type": ["array", "null"], "items": { "$ref": "#/definitions/Old" } } } },
                "or_string": { "anyOf": [{ "type": "object" }, { "type": "string" }] },
                "one_of_string": { "oneOf": [{ "$ref": "#/$defs/Thing" }, { "$ref": "#/$defs/Name" }] },
                "described_ref": { "allOf": [{ "$ref": "#/$defs/Thing" }, { "description": "words only" }] },
                "ref_beside_words": { "$ref": "#/$defs/Thing", "description": "a thing" },
                "untyped": { "description": "anything" },
                "bare": {},
                "anything": true,
                "kinds": { "enum": ["a", "b"] },
                "string_list": { "type": "array", "items": { "type": "string" } },
                "map": { "type": "object", "additionalProperties": { "$ref": "#/$defs/Thing" } },
                "tuple": { "type": "array", "prefixItems": [{ "type": "string" }, { "type": "object" }], "items": { "type": "array" } },
            },
            "$defs": {
                "Thing": { "type": "object", "properties": { "inner": { "type": "array", "items": { "type": "integer" } } } },
                "Name": { "type": "string" },
            },
            "definitions": { "Old": { "type": "object" } },
        });
        let read = coerced(
            &schema,
            json!({
                "nullable_ref": "{\"inner\":\"[1,2]\"}",
                "nullable_type": "{\"list\":\"[\\\"{}\\\"]\"}",
                "or_string": "{\"a\":1}",
                "one_of_string": "{\"a\":1}",
                "described_ref": "{\"inner\":\"[3]\"}",
                "ref_beside_words": "{}",
                "untyped": "{\"a\":1}",
                "bare": "[1]",
                "anything": "{}",
                "kinds": "{}",
                "string_list": "[\"[1]\", \"{}\"]",
                "map": "{\"x\":\"{\\\"inner\\\":\\\"[4]\\\"}\"}",
                "tuple": ["[s]", "{\"o\":1}", "[1]"],
            }),
        );
        assert_eq!(read["nullable_ref"], json!({ "inner": [1, 2] }));
        assert_eq!(read["nullable_type"], json!({ "list": [{}] }));
        assert_eq!(read["or_string"], "{\"a\":1}");
        assert_eq!(read["one_of_string"], "{\"a\":1}");
        assert_eq!(read["described_ref"], json!({ "inner": [3] }));
        assert_eq!(read["ref_beside_words"], json!({}));
        assert_eq!(read["untyped"], "{\"a\":1}");
        assert_eq!(read["bare"], "[1]");
        assert_eq!(read["anything"], "{}");
        assert_eq!(read["kinds"], "{}");
        assert_eq!(read["string_list"], json!(["[1]", "{}"]));
        assert_eq!(read["map"], json!({ "x": { "inner": [4] } }));
        assert_eq!(read["tuple"], json!(["[s]", { "o": 1 }, [1]]));
        // Null and values already the right shape pass as they are.
        let same = json!({ "nullable_ref": null, "nullable_type": { "list": null }, "map": {} });
        assert_eq!(coerced(&schema, same.clone()), same);
    }

    /// P2-1: an `allOf` branch is left out only when it allows anything
    /// as a whole; one whose alternatives include "anything" keeps it.
    #[test]
    fn all_of_keeps_an_alternative_that_allows_anything() {
        let schema = json!({
            "type": "object",
            "properties": {
                "meta": { "allOf": [{ "anyOf": [{ "type": "object" }, true] }] },
                "untyped_alternative": { "allOf": [{ "$ref": "#/$defs/Thing" }, { "oneOf": [{ "type": "object" }, { "description": "anything" }] }] },
                "described": { "allOf": [{ "$ref": "#/$defs/Thing" }, { "description": "words only" }, true] },
            },
            "$defs": { "Thing": { "type": "object" } },
        });
        let read = coerced(&schema, json!({ "meta": "{\"a\":1}", "untyped_alternative": "{\"a\":1}", "described": "{\"a\":1}" }));
        assert_eq!(read["meta"], "{\"a\":1}");
        assert_eq!(read["untyped_alternative"], "{\"a\":1}");
        assert_eq!(read["described"], json!({ "a": 1 }));
    }

    /// P2-2: a branch that allows anything (or an object or list it says
    /// nothing more of) leaves its fields and items open, so a sibling
    /// branch that names them does not decide alone.
    #[test]
    fn a_branch_that_allows_anything_leaves_its_fields_and_items_open() {
        let typed = json!({ "type": "object", "properties": { "meta": { "type": "object" } } });
        let open_fields = [
            json!(true),
            json!({}),
            json!({ "description": "anything" }),
            json!({ "type": "object" }),
            json!({ "type": "object", "additionalProperties": true }),
            json!({ "type": "object", "properties": {}, "unevaluatedProperties": true }),
            json!({ "type": "object", "properties": {}, "patternProperties": { "^m": { "type": "string" } } }),
        ];
        for sibling in &open_fields {
            let schema = json!({ "type": "object", "properties": { "payload": { "anyOf": [typed, sibling] } } });
            let read = coerced(&schema, json!({ "payload": { "meta": "{\"a\":1}" } }));
            assert_eq!(read["payload"]["meta"], "{\"a\":1}", "beside {sibling}");
        }
        // A sibling that says what the field is, or is no object, leaves
        // the typed branch to decide.
        for sibling in [json!({ "type": "null" }), json!({ "type": "string" }), json!({ "type": "object", "properties": { "other": { "type": "string" } } }), json!({ "type": "object", "additionalProperties": false })] {
            let schema = json!({ "type": "object", "properties": { "payload": { "anyOf": [typed, sibling] } } });
            let read = coerced(&schema, json!({ "payload": { "meta": "{\"a\":1}" } }));
            assert_eq!(read["payload"]["meta"], json!({ "a": 1 }), "beside {sibling}");
        }
        // `unevaluatedProperties` holding a schema is read as
        // `additionalProperties` is.
        let rest = json!({ "type": "object", "properties": {}, "unevaluatedProperties": { "type": "object" } });
        assert_eq!(coerced(&rest, json!({ "x": "{}" })), json!({ "x": {} }));

        // Items: the same for lists.
        let typed = json!({ "type": "array", "items": { "type": "object" } });
        for sibling in [json!(true), json!({}), json!({ "type": "array" }), json!({ "type": "array", "items": true }), json!({ "type": "array", "prefixItems": [true] })] {
            let schema = json!({ "type": "object", "properties": { "list": { "anyOf": [typed, sibling] } } });
            let read = coerced(&schema, json!({ "list": ["{\"a\":1}", "{}"] }));
            assert_eq!(read["list"], json!(["{\"a\":1}", "{}"]), "beside {sibling}");
        }
        for sibling in [json!({ "type": "null" }), json!({ "type": "array", "items": { "type": "object" } }), json!({ "type": "array", "unevaluatedItems": { "type": "object" } })] {
            let schema = json!({ "type": "object", "properties": { "list": { "anyOf": [typed, sibling] } } });
            let read = coerced(&schema, json!({ "list": ["{\"a\":1}"] }));
            assert_eq!(read["list"], json!([{ "a": 1 }]), "beside {sibling}");
        }
        // A tuple past its items, with nothing said of the rest, is open.
        let tuple = json!({ "type": "array", "items": [{ "type": "object" }] });
        assert_eq!(coerced(&tuple, json!(["{}", "{}"])), json!([{}, "{}"]));
    }

    /// P2-3: past [`MOST_BRANCHES`] the branches not read stand as
    /// anything, so nothing is unwrapped, through `anyOf` and `allOf`.
    #[test]
    fn past_the_branch_cap_nothing_is_unwrapped() {
        let objects = |n: usize| (0..n).map(|_| json!({ "type": "object" })).collect::<Vec<_>>();
        let with_string = |n: usize| {
            let mut branches = objects(n);
            branches.push(json!({ "type": "string" }));
            branches
        };
        let field = |schema: Value| json!({ "type": "object", "properties": { "f": schema } });
        let read = |schema: Value| coerced(&field(schema), json!({ "f": "{\"a\":1}" }))["f"].clone();

        // A string branch past the cap still keeps the string.
        assert_eq!(read(json!({ "anyOf": with_string(MOST_BRANCHES + 88) })), "{\"a\":1}");
        assert_eq!(read(json!({ "anyOf": with_string(10) })), "{\"a\":1}");
        // Too many branches, all objects: unsure, so left as it was.
        assert_eq!(read(json!({ "anyOf": objects(MOST_BRANCHES + 1) })), "{\"a\":1}");
        assert_eq!(read(json!({ "anyOf": objects(10) })), json!({ "a": 1 }));
        // `allOf` branches read apart are held to the same cap together.
        let half = MOST_BRANCHES / 2 + 44;
        assert_eq!(read(json!({ "allOf": [{ "anyOf": objects(half) }, { "anyOf": objects(half) }] })), "{\"a\":1}");
        assert_eq!(read(json!({ "allOf": [{ "anyOf": objects(10) }, { "anyOf": objects(10) }] })), json!({ "a": 1 }));
        // A field of a value read past the cap is left open too; below
        // it, the one branch naming the field decides.
        let named = |n: usize| {
            let mut many: Vec<Value> = (0..n).map(|_| json!({ "type": "object", "properties": {} })).collect();
            many[0] = json!({ "type": "object", "properties": { "meta": { "type": "object" } } });
            coerced(&field(json!({ "anyOf": many })), json!({ "f": { "meta": "{}" } }))["f"]["meta"].clone()
        };
        assert_eq!(named(MOST_BRANCHES + 1), "{}");
        assert_eq!(named(10), json!({}));
    }

    /// M8: every top-level field a tool's offered schema says is a string
    /// keeps JSON-looking text as it was sent, in every offered tool. One
    /// said to be an object too (`item_file`'s `holder`, which words also
    /// say) is no such field: the JSON text of an object is that object.
    #[test]
    fn no_tools_string_field_is_ever_unwrapped() {
        let schemas = schemas();
        let says_string = |field: &Value| {
            let names_string = |schema: &Value| match schema.get("type") {
                Some(Value::String(name)) => name == "string",
                Some(Value::Array(names)) => names.iter().any(|name| name == "string"),
                _ => false,
            };
            if field.get("type").and_then(Value::as_array).is_some_and(|names| names.iter().any(|name| name == "object")) {
                return false;
            }
            names_string(field) || ["anyOf", "oneOf"].iter().any(|key| field.get(*key).and_then(Value::as_array).is_some_and(|branches| branches.iter().any(names_string)))
        };
        let mut tools: Vec<pill_proto::wire::ToolSpec> = crate::tools::offered(None).into_iter().map(|(tool, _)| tool).collect();
        tools.extend(crate::tools::read_tools(None).into_iter().map(|(tool, _)| tool));
        tools.extend(crate::tools::hub_tools(None));
        let mut checked = 0;
        for tool in &tools {
            let schema = schemas.get(&tool.name).unwrap_or_else(|| panic!("{} has a schema", tool.name));
            let Some(fields) = tool.input.get("properties").and_then(Value::as_object) else { continue };
            for (key, field) in fields {
                if !says_string(field) {
                    continue;
                }
                for text in ["{\"a\":1}", "[1,2]", "{}", "[]", "  {\"k\": [\"v\"]}\n", "[{\"kind\":\"manual\"}]"] {
                    let sent = json!({ key: text });
                    assert_eq!(coerced(schema, sent.clone()), sent, "{}.{key}", tool.name);
                }
                checked += 1;
            }
        }
        assert!(checked > 200, "only {checked} string fields checked");
    }

    #[test]
    fn cyclic_schemas_and_deep_values_end() {
        // A `$ref` that names itself, directly and through a branch.
        let schema = json!({
            "$ref": "#/$defs/Loop",
            "$defs": {
                "Loop": { "anyOf": [{ "$ref": "#/$defs/Loop" }, { "$ref": "#/$defs/Tree" }] },
                "Tree": { "type": "object", "properties": { "child": { "$ref": "#/$defs/Tree" }, "self": { "$ref": "#" } } },
            },
        });
        // The cycle reads as "anything", so the root string stays.
        assert_eq!(coerced(&schema, json!("{}")), json!("{}"));
        // A recursive type over a deep value ends at the depth cap.
        let tree = json!({ "type": "object", "properties": { "child": { "$ref": "#" } } });
        let mut deep = json!({});
        for _ in 0..(MOST_DEPTH * 3) {
            deep = json!({ "child": deep });
        }
        let read = coerced(&tree, deep.clone());
        assert_eq!(read, deep);
        // Strings nested within the cap are read all the way down.
        let nested = coerced(&tree, json!({ "child": "{\"child\":\"{\\\"child\\\":{}}\"}" }));
        assert_eq!(nested, json!({ "child": { "child": { "child": {} } } }));
        // A schema whose `$ref`s go nowhere, or are not local.
        let lost = json!({ "type": "object", "properties": { "a": { "$ref": "#/$defs/Gone" }, "b": { "$ref": "https://example.com/x" } } });
        assert_eq!(coerced(&lost, json!({ "a": "{}", "b": "{}" })), json!({ "a": "{}", "b": "{}" }));
    }

    #[test]
    fn every_tool_has_a_schema_and_a_well_formed_call_is_unchanged() {
        let schemas = schemas();
        for tool in crate::tools::offered(None).iter().map(|(t, _)| &t.name).chain(crate::tools::read_tools(None).iter().map(|(t, _)| &t.name)) {
            assert!(schemas.contains_key(tool), "{tool}");
        }
        assert!(schemas.contains_key(crate::consult::TOOL));
        let call = json!({ "channel": "c", "body": "b", "labels": { "k": "v" }, "attachments": [{ "name": "a" }], "data": { "x": [1] } });
        assert_eq!(read("board_post", call.clone()), call);
    }

    /// Wave 21A: `[null]` where one value goes is refused saying so, and
    /// never read as nothing; where a list goes, serde's own words stand.
    #[test]
    fn a_null_in_a_list_where_one_value_goes_is_refused_saying_so() {
        let hint = |field: &str| format!("`{field}`: pass a single value (or object) or omit it, not `[null]`");
        for (name, tool, args, field) in [
            ("thread.create", "thread_create", json!({ "title": "t", "parent": [null] }), "parent"),
            ("item.file", "item_file", json!({ "title": "t", "project": "prj_01M97EWDP5QCEZDEZM20FGYDE0", "holder": [null] }), "holder"),
            ("outcome.create", "outcome_create", json!({ "title": "t", "project": "prj_01M97EWDP5QCEZDEZM20FGYDE0", "parent": [null] }), "parent"),
        ] {
            assert_eq!(super::command(name, read(tool, args)).unwrap_err(), hint(field), "{name}");
        }
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)]
        struct Asked {
            #[serde(default)]
            parent: Option<pill_proto::ThreadParent>,
            #[serde(default)]
            holders: Vec<pill_proto::Holder>,
            #[serde(default)]
            labels: Vec<String>,
        }
        let refused = |args: Value| from_args::<Asked>(args).unwrap_err().to_string();
        assert_eq!(refused(json!({ "parent": [null] })), hint("parent"));
        assert_eq!(refused(json!({ "holders": [{ "kind": "none" }, [null]] })), hint("holders[1]"));
        // A list's own null, and a list of more than a null.
        for (args, at) in [(json!({ "labels": [null] }), "labels[0]: invalid type: null"), (json!({ "holders": [null] }), "holders[0]: "), (json!({ "parent": [null, "helper"] }), "parent[0]: invalid type: null")] {
            let said = refused(args.clone());
            assert!(said.starts_with(at) && !said.contains("single value"), "{args}: {said}");
        }
        assert!(from_args::<Asked>(json!({ "parent": null, "labels": ["a"] })).is_ok());
    }

    /// A path said names a map's keys, the caller's own text: each cut and
    /// made plain, and no more than [`PATH_SEGMENTS_MOST`] steps of it.
    #[test]
    fn a_path_said_is_cut_and_made_plain() {
        let dirty = "a\nb\u{1b}[1m`c`: d é";
        let long = "k".repeat(PATH_SEGMENT_CHARS + 1);
        for (key, plain) in [
            ("area", "area".to_owned()),
            (dirty, "a?b??1m?c???d??".to_owned()),
            (&long[1..], long[1..].to_owned()),
            (long.as_str(), format!("{}…", &long[1..])),
        ] {
            let why = super::command("board.post", json!({ "body": "Hi", "labels": { (key): 7 } })).unwrap_err();
            assert!(why.starts_with(&format!("labels.{plain}: invalid type: integer `7`")), "{key:?}: {why}");
            let why = from_args::<HashMap<String, HashMap<String, u32>>>(json!({ (key): { "n": "x" } })).unwrap_err().to_string();
            assert!(why.starts_with(&format!("{plain}.n: invalid type: string \"x\"")), "{key:?}: {why}");
        }
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)]
        struct Nest {
            next: Option<Box<Nest>>,
            list: Option<Vec<Nest>>,
            n: Option<u32>,
            parent: Option<pill_proto::ThreadParent>,
        }
        // `inner`, under `steps` of `next`.
        let nested = |steps: usize, inner: Value| {
            let args = (0..steps).fold(inner, |args, _| json!({ "next": args }));
            from_args::<Nest>(args).unwrap_err().to_string()
        };
        let next = |steps: usize| vec!["next"; steps].join(".");
        let most = PATH_SEGMENTS_MOST;
        let whole = nested(most - 1, json!({ "n": "x" }));
        assert!(whole.starts_with(&format!("{}.n: invalid type", next(most - 1))), "{whole}");
        for steps in [most, most + 1, 40] {
            let cut = nested(steps, json!({ "n": "x" }));
            assert!(cut.starts_with(&format!("{}.…: invalid type", next(most))), "{steps}: {cut}");
        }
        let cut = nested(most - 1, json!({ "list": [{ "n": "x" }] }));
        assert!(cut.starts_with(&format!("{}.list…: invalid type", next(most - 1))), "{cut}");
        // A `[null]` past the last step said is still told.
        assert_eq!(nested(40, json!({ "parent": [null] })), format!("`{}.…`: pass a single value (or object) or omit it, not `[null]`", next(most)));
    }

    /// A `[null]` under a key the caller made up is told by the path itself,
    /// never by how it is said: a list's own null stays serde's to refuse
    /// though another key, refused too, is said alike.
    #[test]
    fn a_null_in_a_list_is_told_by_its_path_not_by_how_it_is_said() {
        let long = "k".repeat(PATH_SEGMENT_CHARS);
        for (first, other, plain) in [("a\nb".to_owned(), "a`b".to_owned(), "a?b".to_owned()), (format!("{long}1"), format!("{long}2"), format!("{long}…"))] {
            assert_eq!((plain_segment(&first), plain_segment(&other)), (plain.clone(), plain.clone()), "the premise");
            let why = from_args::<HashMap<String, Vec<String>>>(json!({ (first.as_str()): [null], (other.as_str()): 7 })).unwrap_err().to_string();
            assert!(why.starts_with(&format!("{plain}[0]: invalid type: null")) && !why.contains("single value"), "{why}");
            // Where one value goes under it, it is told, said plain.
            let why = from_args::<HashMap<String, pill_proto::Holder>>(json!({ (first.as_str()): [null] })).unwrap_err().to_string();
            assert_eq!(why, format!("`{plain}`: pass a single value (or object) or omit it, not `[null]`"));
        }
    }

    /// Hill-Climb Wave 16B: the kinds a union tells apart are read from the
    /// schema a thread is served, at the place a refusal names; a field held
    /// to no words, a path the schema does not have and an open branch give
    /// none; and they are capped, saying how many are left.
    #[test]
    fn wave_16b_the_kinds_of_a_union_are_read_from_the_schema() {
        let ask = crate::tools::offered(None).into_iter().map(|(tool, _)| tool).find(|tool| tool.name == "ask_raise").expect("ask_raise").input;
        for (at, some) in [("parts[0]", ["`text`", "`choice`"]), ("parts[3]", ["`text`", "`approve`"]), ("attachments[1]", ["`file`", "`link`"])] {
            let kinds = kinds_at(&ask, at, "kind");
            for one in some {
                assert!(kinds.iter().any(|kind| kind == one), "{at}: {one} in {kinds:?}");
            }
            assert!(kinds.join(", ").len() <= KINDS_SAID + 16, "{at}: {kinds:?}");
        }
        for (at, field) in [("", "title"), ("", "kind"), ("parts", "kind"), ("parts[0]", "question"), ("nowhere[0]", "kind"), ("parts[x]", "kind"), ("parts[0].nowhere", "kind"), ("blocks[0]", "kind"), ("parts[0].blocks[0]", "kind")] {
            assert_eq!(kinds_at(&ask, at, field), Vec::<String>::new(), "{at} {field}");
        }
        // One kind alone is no choice.
        let one = json!({ "properties": { "a": { "type": "object", "properties": { "kind": { "const": "x" } } } } });
        assert!(kinds_at(&one, "a", "kind").is_empty());
        // Through `$ref`, `const` and `enum` alike, each said once.
        let two = json!({
            "properties": { "a": { "$ref": "#/$defs/A" } },
            "$defs": { "A": { "oneOf": [
                { "type": "object", "properties": { "kind": { "const": "x" } } },
                { "type": "object", "properties": { "kind": { "enum": ["y", "x"] } } },
                true,
            ] } }
        });
        assert_eq!(kinds_at(&two, "a", "kind"), ["`x`", "`y`"]);
        let many = json!({ "oneOf": (0..100).map(|n| json!({ "type": "object", "properties": { "kind": { "const": format!("kind_{n:03}") } } })).collect::<Vec<_>>() });
        let said = kinds_at(&many, "", "kind");
        let shown = said.len() - 1;
        assert_eq!(said.last().unwrap(), &format!("+{} more", 100 - shown));
        assert!(shown > 5 && said.join(", ").len() <= KINDS_SAID + 16, "{said:?}");
    }

    /// What was sent at a place a refusal names, and nothing where the
    /// arguments do not reach it.
    #[test]
    fn what_was_sent_is_found_by_its_path() {
        let sent = json!({ "parts": [{ "of": { "rule": "r" } }, 7], "text": "[{}]" });
        assert_eq!(sent_at(&sent, ""), Some(&sent));
        assert_eq!(sent_at(&sent, "parts[0].of"), Some(&json!({ "rule": "r" })));
        assert_eq!(sent_at(&sent, "parts[1]"), Some(&json!(7)));
        for nowhere in ["parts[2]", "parts[x]", "parts.of", "gone", "text[0]", "parts[0].of.rule.deeper"] {
            assert_eq!(sent_at(&sent, nowhere), None, "{nowhere}");
        }
    }

    /// B114: an `ask_raise` refused for its arguments says where in them
    /// (`parts[1]`, `blocks[1]`, `attachments[0]`...), not a bare
    /// `missing field `kind``; one that reads is read as it always was.
    #[test]
    fn a_refused_command_says_where_in_its_arguments() {
        let raise = |extra: Value| {
            let mut args = json!({ "title": "Ship it?", "parts": [{ "kind": "text", "question": "Where?" }] });
            for (key, value) in extra.as_object().expect("an object") {
                args[key] = value.clone();
            }
            super::command("ask.raise", read("ask_raise", args))
        };
        let refused = |extra: Value| raise(extra.clone()).expect_err(&extra.to_string());
        let cases = [
            (json!({ "parts": [{ "kind": "text", "question": "Where?" }, { "question": "When?" }] }), "parts[1]: missing field `kind`"),
            (json!({ "blocks": [{ "kind": "quote", "text": "a" }, { "text": "b" }] }), "blocks[1]: missing field `kind`"),
            (json!({ "attachments": [{ "at": "x.png" }] }), "attachments[0]: missing field `kind`"),
            (json!({ "parts": [{ "kind": "text", "question": "Where?", "blocks": [{ "text": "b" }] }] }), "parts[0].blocks[0]: missing field `kind`"),
            (json!({ "parts": [{ "id": "p1", "spec": { "question": "Where?" } }] }), "parts[0]: spec: missing field `kind`"),
            (json!({ "parts": [{ "kind": "text", "spec": { "kind": "text", "question": "Where?" } }] }), "parts[0]: `kind` is outside `spec`"),
            (json!({ "title": 7 }), "title: invalid type: integer `7`, expected a string"),
        ];
        for (extra, wanted) in cases {
            let error = refused(extra.clone());
            assert!(error.starts_with(wanted), "{extra}: {error}");
        }
        // The flattened brief, buffered by serde, is read again on its own
        // to say where in it.
        let brief = refused(json!({ "not_measured": [{ "text": "Load at peak." }] }));
        assert!(brief.starts_with("not_measured[0]: missing field `kind`"), "{brief}");
        // What the brief does not explain is the ask's own, said as serde
        // says it.
        let untitled = super::command("ask.raise", json!({ "parts": [{ "kind": "text", "question": "Where?" }] })).expect_err("no title");
        assert_eq!(untitled, "missing field `title`");

        // A part nested as an ask's row reads it raises as the flat one.
        let nested = raise(json!({ "parts": [{ "id": "where", "required": true, "spec": { "kind": "text", "question": "Where?" } }] })).expect("nested");
        let flat = raise(json!({ "parts": [{ "id": "where", "required": true, "kind": "text", "question": "Where?" }] })).expect("flat");
        assert_eq!(nested, flat);
        assert!(matches!(&flat, Command::AskRaise(raise) if raise.parts.len() == 1), "{flat:?}");

        // No such command: serde's own word, as before.
        let unknown = super::command("no.such", json!({})).expect_err("no such command");
        assert!(unknown.contains("unknown variant"), "{unknown}");
    }

    /// B114: a read's arguments refused say where in them too; at their top
    /// level, serde's own words alone.
    #[test]
    fn a_refused_read_says_where_in_its_arguments() {
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)]
        struct Outer {
            list: Vec<Inner>,
        }
        #[derive(Debug, serde::Deserialize)]
        #[allow(dead_code)]
        struct Inner {
            n: u32,
        }
        let deep = from_args::<Outer>(json!({ "list": [{ "n": 1 }, { "n": "x" }] })).expect_err("a string").to_string();
        assert!(deep.starts_with("list[1].n: invalid type: string"), "{deep}");
        let top = from_args::<Outer>(json!({})).expect_err("no list").to_string();
        assert_eq!(top, "missing field `list`");
        from_args::<Outer>(json!({ "list": [{ "n": 1 }] })).expect("reads");
    }

    /// What a refusal quotes of a string of the wrong type is cut to
    /// [`ECHO_CHARS`], never within an escape, and made plain, wherever the
    /// string ends as serde wrote it; what serde expected is said whole, and
    /// a short plain string as it is.
    #[test]
    fn a_string_a_refusal_quotes_is_cut_and_made_plain() {
        let cut = |c: &str| format!("{}…", c.repeat(ECHO_CHARS));
        let x = |less: usize| "x".repeat(ECHO_CHARS - less);
        for (sent, says) in [
            ("x".to_owned(), "x".to_owned()),
            (String::new(), String::new()),
            (x(0), x(0)),
            ("x".repeat(ECHO_CHARS + 1), cut("x")),
            ("é".repeat(100_000), cut("é")),
            // Its own quotes and serde's words in it do not end it.
            (r#"a", expected b"#.to_owned(), r#"a\", expected b"#.to_owned()),
            (format!(r#"a\", expected {}"#, x(0)), format!(r#"a\\\", expected {}…"#, x(16))),
            ("a`b` c".to_owned(), "a?b? c".to_owned()),
            ("a\n\r\t\0\u{1b}\u{7f}\u{2028}'".to_owned(), r"a\n\r\t\0\u{1b}\u{7f}\u{2028}'".to_owned()),
            // An escape is said whole or not at all.
            (format!("{}\u{1b}", x(6)), format!(r"{}\u{{1b}}", x(6))),
            (format!("{}\u{1b}z", x(5)), format!("{}…", x(5))),
            (format!("{}\"", x(1)), format!("{}…", x(1))),
            (format!("{}\\", x(2)), format!(r"{}\\", x(2))),
        ] {
            let kind = format!("invalid type: string \"{says}\", expected u32");
            let nested = from_args::<HashMap<String, u32>>(json!({ "n": sent })).unwrap_err().to_string();
            assert_eq!(nested, format!("n: {kind}"), "{sent:?}");
            assert_eq!(from_args::<u32>(json!(sent)).unwrap_err().to_string(), kind, "{sent:?}: at the top");
            let raw = format!("invalid value: string {sent:?}, expected a day");
            assert_eq!(plain_serde_error(&raw), format!("invalid value: string \"{says}\", expected a day"), "{sent:?}");
            // A command's arguments, read by their own type.
            let why = super::command("board.post", json!({ "body": "Hi", "labels": sent })).unwrap_err();
            assert!(why.starts_with(&format!("labels: invalid type: string \"{says}\", expected ")), "{sent:?}: {why}");
        }
    }

    /// A field or a variant there is none of is said back cut and made
    /// plain, whatever of serde's own words is in it, and every name serde
    /// says it expected is still said.
    #[test]
    fn an_unknown_name_is_said_back_cut_and_made_plain() {
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct Strict {
            alpha: Option<u32>,
            beta: Option<u32>,
            gamma: Option<Box<Strict>>,
        }
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Bare {}
        #[derive(Debug, serde::Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Pick {
            One,
            Two,
            Three,
        }
        let commands = super::command("no.such", json!({})).unwrap_err();
        let commands = commands.strip_prefix("unknown variant `no.such`").expect("serde's own word");
        assert!(commands.starts_with(", expected one of `") && commands.contains("`ask.raise`") && commands.chars().count() > SERDE_ERROR_CHARS, "{commands}");
        for (sent, says) in [
            ("delta".to_owned(), "delta".to_owned()),
            ("d".repeat(ECHO_CHARS), "d".repeat(ECHO_CHARS)),
            ("d".repeat(5_000), format!("{}…", "d".repeat(ECHO_CHARS))),
            ("a\nb\u{1b}c`d".to_owned(), r"a\nb\u{1b}c?d".to_owned()),
            ("a`, expected `b".to_owned(), "a?, expected ?b".to_owned()),
            ("a`, there are no fields".to_owned(), "a?, there are no fields".to_owned()),
        ] {
            let field = format!("unknown field `{says}`, expected one of `alpha`, `beta`, `gamma`");
            let top = from_args::<Strict>(json!({ (sent.as_str()): 1 })).unwrap_err().to_string();
            assert!(top.ends_with(&field), "{sent:?}: {top}");
            let nested = from_args::<Strict>(json!({ "gamma": { (sent.as_str()): 1 } })).unwrap_err().to_string();
            assert!(nested.starts_with("gamma") && nested.ends_with(&field), "{sent:?}: {nested}");
            let bare = from_args::<Bare>(json!({ (sent.as_str()): 1 })).unwrap_err().to_string();
            assert!(bare.ends_with(&format!("unknown field `{says}`, there are no fields")), "{sent:?}: {bare}");
            let variant = from_args::<Vec<Pick>>(json!(["one", sent])).unwrap_err().to_string();
            assert!(variant.ends_with(&format!("unknown variant `{says}`, expected one of `one`, `two`, `three`")), "{sent:?}: {variant}");
            assert_eq!(super::command(&sent, json!({})).unwrap_err(), format!("unknown variant `{says}`{commands}"), "{sent:?}");
            // With nothing said of what is expected.
            assert_eq!(plain_serde_error(&format!("unknown variant `{sent}`, there are no variants")), format!("unknown variant `{says}`, there are no variants"));
        }
    }

    /// A command there is none of, said with nothing expected, is cut like
    /// any name, whatever of serde's own words is in it; and words that only
    /// begin as serde's are never taken for its list of what it expected.
    #[test]
    fn a_name_that_holds_serdes_words_is_still_cut() {
        for (sent, says) in [
            ("no.such".to_owned(), "no.such".to_owned()),
            ("a`b\n".to_owned(), r"a?b\n".to_owned()),
            ("d".repeat(5_000), format!("{}…", "d".repeat(ECHO_CHARS))),
            (format!("a`, expected `{}", "z".repeat(5_000)), format!("a?, expected ?{}…", "z".repeat(ECHO_CHARS - 14))),
            (format!("a`, expected one of `{}`", "z`, `".repeat(5_000)), format!("a?, expected one of ?{}…", "z?, ?".repeat(9).chars().take(ECHO_CHARS - 21).collect::<String>())),
        ] {
            assert_eq!(unknown_command(&sent), format!("unknown variant `{says}`"), "{sent:?}");
            // Serde's own words after it are still found, and said whole.
            for expected in ["`one`", "`one` or `two`", "one of `one`, `two`, `three`"] {
                assert_eq!(plain_serde_error(&format!("unknown field `{sent}`, expected {expected}")), format!("unknown field `{says}`, expected {expected}"), "{sent:?}");
            }
        }
        for not_serdes in [format!("`{}`", "z".repeat(ECHO_CHARS + 1)), "z".repeat(5_000), format!("`a`{}`b`", " ".repeat(5_000)), format!("`a` or `{}", "z".repeat(5_000))] {
            assert!(!names_expected(&not_serdes), "{not_serdes}");
            assert!(plain_serde_error(&format!("unknown variant `a`, expected {not_serdes}")).chars().count() <= SERDE_ERROR_CHARS + 1);
        }
        for command in pill_proto::command::registry() {
            assert!(names_expected(&format!("`{}`", command.name)), "`{}` is not said whole", command.name);
        }
    }

    /// `item_file`'s holder, proof and waits refused in words say what to say
    /// instead whole, however long or strange what was sent.
    #[test]
    fn an_items_words_refused_keep_their_remedy() {
        use pill_proto::rows::{CLOSES_ON_WORDS, HOLDER_WORDS, WAIT_ON_WORDS};
        for sent in ["x".repeat(100_000), "`\n\u{1b}\u{2028}".repeat(1_000), format!("a`, expected `{}", "z".repeat(5_000))] {
            for (field, value, remedy) in [
                ("holder", json!(sent), HOLDER_WORDS),
                ("holder", json!(format!("time:{sent}")), "say `time:<ms>`, in ms since 1970"),
                ("closes_on", json!(sent), CLOSES_ON_WORDS),
                ("waits_on", json!([sent]), WAIT_ON_WORDS),
                ("waits_on", json!([format!("itm_{sent}")]), "does not end in a ULID"),
            ] {
                let why = super::command("item.file", json!({ "title": "t", (field): value })).unwrap_err();
                assert!(why.starts_with(field) && why.contains(remedy) && !why.contains(breaks_a_line), "{field}: {why}");
                assert!(why.chars().count() <= SERDE_ERROR_CHARS + 32, "{field}: {why}");
            }
        }
    }

    /// The hub's reads that do say serde's raw error, each by its file, words
    /// of it that no other raw read in that file holds, and why it may: what
    /// is read is no caller's arguments.
    const RAW_READS: &[(&str, &str, &str)] = &[
        ("agent_managed_nodes.rs", "<TunnelSpec>(entry)", "the hub's own kept file, to its log"),
        ("channels.rs", "json!(capabilities.audience)", "a manifest already read"),
        ("collision.rs", r#"json!({ "name": name, "args": args })"#, "a test's own command"),
        ("custom_plugins.rs", "<StoredCustomPlugin>(raw.clone())", "the hub's own kept file"),
        ("dictation.rs", "serde_json::from_value).map_err", "an account the hub wrote out itself"),
        ("file_stream.rs", r#"read.get("deliverable")"#, "the record's own answer"),
        ("integrations/appdrop.rs", r#"json!({ "name": name, "args": args })"#, "a test's own command"),
        ("integrations/git_forge/tests.rs", r#"json!({ "name": name, "args": args })"#, "a test's own command"),
        ("integrations/stripe_link.rs", "from_value(raise)", "an ask the hub makes, to its log"),
        ("integrations/web_deploy.rs", "from_value(raise)", "an ask the hub makes"),
        ("main.rs", r#"["row"]["connection"]"#, "the hub's own answer to its command line"),
        ("readers.rs", "from_value(file)", "an item the hub makes"),
        ("retention.rs", "<Matcher>(job.matcher.clone())", "a kept job's matcher"),
        ("runner/idle_compaction.rs", "<pill_proto::IdleCompact>(detail.clone())", "the record's own event, to the hub's log"),
        ("sandboxes.rs", "from_value(Value::Object(fields.clone()))", "a sandbox plugin's `describe`, for who writes it"),
        ("sandboxes.rs", "<pill_proto::PluginTier>(tier.clone())", "a sandbox plugin's `describe`, for who writes it"),
        ("sandboxes.rs", "<SandboxResources>(said.clone())", "a sandbox plugin's `describe`, for who writes it"),
        ("secret_intake.rs", r#""through": "a secret form""#, "an answer the hub makes"),
        ("sidebar_page_bridge.rs", r#""why": "a sidebar page's bridge""#, "a row the hub makes"),
        ("vault_unlock.rs", r#""value": { "kind": "no" }"#, "an answer the hub makes"),
        ("way_in.rs", r#""value": { "kind": "given" }"#, "an answer the hub makes"),
    ];

    /// `source`, each byte in its place, with what its comments, strings and
    /// characters hold blanked: what is left is code, its brackets in pairs.
    fn code_only(source: &str) -> String {
        let bytes = source.as_bytes();
        let from = |at: usize, what: &str| source[at..].find(what).map_or(source.len(), |found| at + found);
        let mut out = bytes.to_vec();
        let mut at = 0;
        while at < bytes.len() {
            let rest = &source[at..];
            let in_word = at > 0 && (bytes[at - 1] == b'_' || bytes[at - 1].is_ascii_alphanumeric());
            let raw = rest.strip_prefix('b').unwrap_or(rest).strip_prefix('r').map(|raw| raw.len() - raw.trim_start_matches('#').len());
            let end = if rest.starts_with("//") {
                from(at, "\n")
            } else if rest.starts_with("/*") {
                let (mut depth, mut end) = (1, at + 2);
                while depth > 0 && end < bytes.len() {
                    let (open, close) = (bytes[end..].starts_with(b"/*"), bytes[end..].starts_with(b"*/"));
                    depth = if open { depth + 1 } else { depth - usize::from(close) };
                    end += if open || close { 2 } else { 1 };
                }
                end
            } else if let Some(hashes) = raw.filter(|hashes| !in_word && rest.trim_start_matches(['b', 'r', '#']).starts_with('"') && rest.find('"').is_some_and(|quote| quote <= hashes + 2)) {
                let close = format!("\"{}", "#".repeat(hashes));
                from(from(at, "\"") + 1, &close) + close.len()
            } else if rest.starts_with('"') {
                let mut end = at + 1;
                while end < bytes.len() && bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                end + 1
            } else if rest.starts_with("'\\") {
                from(at + 3, "'") + 1
            } else if let Some(c) = rest.strip_prefix('\'').and_then(|rest| rest.chars().next()).filter(|c| rest[1 + c.len_utf8()..].starts_with('\'')) {
                // Not a lifetime, which no `'` closes.
                at + c.len_utf8() + 2
            } else {
                at += 1;
                continue;
            };
            let end = end.min(bytes.len());
            out[at..end].iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
            at = end;
        }
        String::from_utf8(out).expect("blanked whole")
    }

    /// Past the bracket that closes the one `code` has at `open`.
    fn past_close(code: &str, open: usize) -> usize {
        let mut depth = 0usize;
        for (at, b) in code.bytes().enumerate().skip(open) {
            match b {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return at + 1;
                    }
                }
                _ => {}
            }
        }
        code.len()
    }

    /// Whether an arm of the `match` whose block is `block` takes the error:
    /// `Err(err) =>`, never `Err(_) =>`.
    fn an_arm_takes_the_error(block: &str) -> bool {
        block.match_indices("Err(").any(|(at, _)| {
            let depth = block[..at].bytes().fold(0i32, |depth, b| depth + i32::from(matches!(b, b'(' | b'[' | b'{')) - i32::from(matches!(b, b')' | b']' | b'}')));
            let end = past_close(block, at + 3);
            let after = block[end..].trim_start();
            depth == 1 && (after.starts_with("=>") || after.starts_with("if ")) && block[at + 4..end - 1].trim() != "_"
        })
    }

    /// Where in `code` ([`code_only`]) a `serde_json::from_value` is read and
    /// serde's own error for it taken, to be said: each as its first byte and
    /// its last. Taken is by a `map_err` (or `map_or_else`, `or_else`,
    /// `unwrap_or_else`, `inspect_err`) that does not drop it (`|_|`), an arm
    /// of the read's `match` or an `if let Err(err)`, over however many lines.
    ///
    /// An `unwrap_or_else(|err| panic!(..))` alone is let through: it is an
    /// `.expect(..)` that says more, and no riskier than one or an
    /// `.unwrap()`, which are not found either. A panic's words can still
    /// reach a caller (`heavy_on` in `deliverables.rs` says a task's
    /// `JoinError`), but all there are in the hub are in its tests.
    ///
    /// It reads words, not types, so these are not found, and are a
    /// reviewer's to see:
    /// - a result kept in a `let` first, its error taken from there;
    /// - an error handed on with a bare `?`, to be said further up;
    /// - one taken by `.err()`, `.unwrap_err()`, `.context(..)` or
    ///   `.is_err_and(..)`;
    /// - a `match` arm that binds the whole result (`other => ..`);
    /// - a read in parentheses of its own, `(from_value(args)).map_err(..)`;
    /// - a read by the type's own `T::deserialize(&args)`;
    /// - a `from_value` brought in by a `use` and called by its bare name.
    fn raw_reads(code: &str) -> Vec<(usize, usize)> {
        const READ: &str = concat!("serde_json::from_", "value");
        let past_space = |at: usize| at + (code[at..].len() - code[at..].trim_start().len());
        let mut found = Vec::new();
        for (start, _) in code.match_indices(READ) {
            let mut at = past_space(start + READ.len());
            if code[at..].starts_with("::<") {
                let mut depth = 0usize;
                let types = code[at..].bytes().zip(code[at + 1..].bytes()).position(|(b, _)| {
                    depth = if b == b'<' { depth + 1 } else { depth - usize::from(b == b'>') };
                    b == b'>' && depth == 0
                });
                at = past_space(at + types.expect("its type closes") + 1);
            }
            if code[at..].starts_with('(') {
                at = past_close(code, at);
            } else {
                // Passed on by its name: `.and_then(serde_json::from_value)`.
                at += code[at..].len() - code[at..].trim_start_matches(|c: char| c == ')' || c.is_whitespace()).len();
            }
            let mut taken = false;
            // What is called on it, a method at a time.
            while let Some(call) = code[past_space(at)..].strip_prefix('.') {
                let name = code.len() - call.len();
                let open = name + call.find(|c: char| c != '_' && !c.is_ascii_alphanumeric()).unwrap_or(call.len());
                if !code[open..].starts_with('(') {
                    break;
                }
                let end = past_close(code, open);
                let given = code[open + 1..end].trim_start();
                let panics = given.strip_prefix('|').and_then(|given| given.split_once('|')).is_some_and(|(_, does)| does.trim_start().starts_with("panic!("));
                let name = &code[name..open];
                let drops = given.starts_with("|_|") || given.starts_with("||") || (name == "unwrap_or_else" && panics);
                taken |= matches!(name, "map_err" | "map_or_else" | "or_else" | "unwrap_or_else" | "inspect_err") && !drops;
                at = end;
            }
            let before = code[..start].trim_end();
            if before.ends_with("match") && code[past_space(at)..].starts_with('{') {
                let open = past_space(at);
                at = past_close(code, open);
                taken |= an_arm_takes_the_error(&code[open..at]);
            } else if let Some(pattern) = before.strip_suffix('=').and_then(|before| before.rsplit_once("let ")) {
                let pattern = pattern.1.trim();
                taken |= pattern.starts_with("Err(") && pattern != "Err(_)";
            }
            if taken {
                found.push((start, at));
            }
        }
        found
    }

    /// The lines of `source` with a raw read ([`raw_reads`]) that is none of
    /// `kept`'s for the file `name`; one that is, is counted in `met`, beside
    /// its entry.
    fn reads_not_kept(kept: &[(&str, &str, &str)], name: &str, source: &str, met: &mut [usize]) -> Vec<usize> {
        let mut lines = Vec::new();
        for (start, end) in raw_reads(&code_only(source)) {
            let mut known = false;
            for (at, _) in kept.iter().enumerate().filter(|(_, (file, words, _))| *file == name && source[start..end].contains(words)) {
                met[at] += 1;
                known = true;
            }
            if !known {
                lines.push(source[..start].matches('\n').count() + 1);
            }
        }
        lines
    }

    /// Each of `kept` that `met` does not count exactly once, and its count:
    /// at none its read is gone, past one a read nobody looked at passes as
    /// the one that was.
    fn not_met_once<'a>(kept: &'a [(&'a str, &'a str, &'a str)], met: &[usize]) -> Vec<(&'a str, &'a str, usize)> {
        kept.iter().zip(met).filter(|(_, met)| **met != 1).map(|((file, words, _), met)| (*file, *words, *met)).collect()
    }

    /// [`error_path_for`] says a field's path for the very error it is given,
    /// and nothing for another, for one at the top, or for what reads.
    #[test]
    fn an_errors_path_is_said_for_that_error_alone() {
        #[derive(Debug, serde::Deserialize)]
        struct File {
            #[serde(rename = "auth")]
            _auth: Auth,
        }
        #[derive(Debug, serde::Deserialize)]
        struct Auth {
            #[serde(rename = "secrets")]
            _secrets: Vec<Secret>,
        }
        #[derive(Debug, serde::Deserialize)]
        struct Secret {
            #[serde(rename = "label")]
            _label: String,
        }
        let why = |raw: &Value| <File as serde::Deserialize>::deserialize(raw).unwrap_err().to_string();

        let nested = json!({ "auth": { "secrets": [{ "label": "Key" }, { "label": 7 }] } });
        assert_eq!(error_path_for::<File>(&nested, &why(&nested)).as_deref(), Some("auth.secrets[1].label"));
        assert_eq!(error_path_for::<File>(&nested, "missing field `label`"), None, "another error's");

        let top = json!({});
        assert_eq!(error_path_for::<File>(&top, &why(&top)), None, "at the top");

        let reads = json!({ "auth": { "secrets": [{ "label": "Key" }] } });
        assert_eq!(error_path_for::<File>(&reads, &why(&nested)), None, "it reads");
    }

    /// [`error_path_for`] says a file's keys as the file has them, where
    /// [`from_args`] makes the same ones plain and cuts them.
    #[test]
    fn an_errors_path_keeps_the_files_own_keys_whole() {
        #[derive(Debug, serde::Deserialize)]
        struct File {
            #[serde(rename = "$schema", default)]
            _schema: Option<String>,
            #[serde(rename = "adapters", default)]
            _adapters: std::collections::BTreeMap<String, String>,
        }
        let long = "K".repeat(PATH_SEGMENT_CHARS + 12);
        for (raw, whole, plain) in [
            (json!({ "$schema": 5 }), "$schema".to_owned(), "?schema".to_owned()),
            (json!({ "adapters": { "work.items@1": 5 } }), "adapters.work.items@1".to_owned(), "adapters.work.items?1".to_owned()),
            (json!({ "adapters": { long.as_str(): 5 } }), format!("adapters.{long}"), format!("adapters.{}…", "K".repeat(PATH_SEGMENT_CHARS))),
        ] {
            let why = <File as serde::Deserialize>::deserialize(&raw).unwrap_err().to_string();
            assert_eq!(error_path_for::<File>(&raw, &why), Some(whole));
            let said = from_args::<File>(raw).unwrap_err().to_string();
            assert!(said.starts_with(&format!("{plain}: ")), "{said}");
        }
    }

    /// Every read of a caller's arguments says what is wrong in them through
    /// [`from_args`], never with serde's raw error, which quotes the caller
    /// whole. Held over all the hub's source: a `serde_json::from_value`
    /// whose error is taken to be said ([`raw_reads`], which says what it
    /// does not find) is one of [`RAW_READS`], each of them one read alone,
    /// and nothing but this file reads by `serde_path_to_error`.
    #[test]
    fn no_read_says_serdes_raw_error_of_its_arguments() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let (mut folders, mut files) = (vec![src.clone()], 0);
        let mut met = vec![0; RAW_READS.len()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") {
                    continue;
                }
                files += 1;
                let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
                let source = std::fs::read_to_string(&path).unwrap();
                let unknown = reads_not_kept(RAW_READS, &name, &source, &mut met);
                assert!(unknown.is_empty(), "{name}, lines {unknown:?}: read a caller's arguments with `crate::tool_args::from_args`; what is none of a caller's goes in `RAW_READS`, with why");
                if name != "tool_args.rs" {
                    let direct = code_only(&source).find("serde_path_to_error").map(|at| source[..at].matches('\n').count() + 1);
                    assert!(direct.is_none(), "{name}:{}: read them with `crate::tool_args::from_args`", direct.unwrap_or_default());
                }
            }
        }
        assert!(files > 100, "the hub's source was not found: {files} files");
        let wrong = not_met_once(RAW_READS, &met);
        assert!(wrong.is_empty(), "each of `RAW_READS` is one read: take out one met 0 times, and say more words of one met more than once: {wrong:?}");
    }

    /// An entry of the allowlist lets through the one read it was written
    /// for: a second in its file with the same words, or none, fails.
    #[test]
    fn an_allowed_raw_read_is_exactly_one() {
        let read = concat!("serde_json::from_", "value(raw).map_err(|err| no(err))?;\n");
        let kept = [("a.rs", "(raw)", "the hub's own")];
        let checked = |name: &str, source: &str| {
            let mut met = [0];
            let lines = reads_not_kept(&kept, name, source, &mut met);
            (lines, not_met_once(&kept, &met).into_iter().map(|(_, _, met)| met).collect::<Vec<_>>())
        };
        assert_eq!(checked("a.rs", read), (vec![], vec![]));
        assert_eq!(checked("a.rs", &read.repeat(2)), (vec![], vec![2]), "a second read passes as the first");
        assert_eq!(checked("a.rs", "let a = 1;\n"), (vec![], vec![0]), "its read is gone");
        assert_eq!(checked("b.rs", &format!("\n{read}")), (vec![2], vec![0]), "another file's");
    }

    /// [`raw_reads`] finds a raw error taken however the read is laid out,
    /// and none where it is dropped, or in a comment or a string.
    #[test]
    fn a_raw_read_is_found_however_it_is_laid_out() {
        let read = concat!("serde_json::from_", "value");
        for (code, found) in [
            ("let a: A = READ(args).map_err(|err| format!(\"the arguments of `{tool}`: {err}\"))?;", true),
            ("let a: A = READ(args.clone())\n    .map_err(|err| {\n        no(format!(\"`{name}`: {err}\"))\n    })?;", true),
            ("let a = READ::<Vec<A>>(args)\n    .map(B::of)\n    .map_err(shape)?;", true),
            ("match READ::<A>(args) {\n    Ok(a) => { one(a); two().await }\n    Err(err) => return (String::new(), Some(format!(\"{err}\")), true),\n}", true),
            ("match READ(args) {\n    Err(why) if strict => no(why),\n    _ => ok(),\n}", true),
            ("if let Err(err) = READ::<A>(args) { return no(err); }", true),
            ("to_value(a).and_then(READ).map_err(|err| err.to_string())", true),
            ("READ(args).unwrap_or_else(|err| {\n    no(format!(\"{err}\"))\n})", true),
            ("READ::<A>(args)\n    .unwrap_or_else(refused)", true),
            ("READ(args).inspect_err(|err| told.push(err.to_string())).ok()", true),
            ("f('\"', '\\'', r#\"\"{\"#, b\"(\"); READ(args).map_err(|err| no(err))", true),
            // Only `unwrap_or_else` may panic with it.
            ("READ(args).map_err(|err| panic!(\"{name}: {err}\"))?", true),
            ("READ(args).map_or_else(|err| panic!(\"{name}: {err}\"), A::of)", true),
            ("READ(args).or_else(|err| panic!(\"{name}: {err}\"))", true),
            ("READ(args).inspect_err(|err| panic!(\"{name}: {err}\"))", true),
            ("READ(args).map_err(|_| \"no such thing\".to_owned())?", false),
            ("READ(args).ok().or_else(|| other())", false),
            ("READ(args).unwrap_or_default()", false),
            ("READ(args).unwrap_or_else(|_| A::none())", false),
            ("READ(args).ok().unwrap_or_else(|| A::none())", false),
            ("READ(args).inspect_err(|_| count()).ok()", false),
            ("READ(args).unwrap_or_else(|err| panic!(\"{name}: {err}\"))", false),
            ("READ::<A>(args)\n    .unwrap_or_else(|err| panic!(\"{name}: {err}\"))", false),
            ("let Ok(a) = READ::<A>(args) else { return Err(\"none\".into()) };", false),
            ("match READ::<A>(args) { Ok(a) => Err(no(a)), Err(_) => ok() }", false),
            ("if let Ok(a) = READ::<A>(args) { b(a).map_err(|err| no(err))?; }", false),
            ("one(READ(args).ok()).map_err(|err| no(err))", false),
            ("// READ(args).map_err(|err| no(err))\n/* /* */ READ(args).map_err(shape) */", false),
            ("\"READ(args).map_err(shape)\"; r\"READ(args).map_err(shape)\"", false),
        ] {
            let code = code.replace("READ", read);
            assert_eq!(raw_reads(&code_only(&code)).len(), usize::from(found), "{code}");
        }
    }

    /// Where a task runs, refused, says what it may be whole, however long
    /// or strange what was sent.
    #[test]
    fn a_place_target_refused_keeps_its_remedy() {
        for sent in ["x".repeat(100_000), "`\n\u{1b}\u{2028}".repeat(1_000), format!("a`, expected `{}", "z".repeat(5_000))] {
            for (target, remedy) in [
                (sent.clone(), "is not a place target: sandbox:<id>, vm:<node>, node:<node> or place:<id>"),
                (format!("{sent}:x"), "is not a kind of place target: sandbox, vm, node or place"),
                (format!("vm:{sent}"), "expected an id starting with `nod_`"),
                (format!("sandbox:sbx_{sent}"), "does not end in a ULID"),
            ] {
                let why = from_args::<HashMap<String, pill_proto::RunsAt>>(json!({ "target": target })).unwrap_err().to_string();
                assert!(why.starts_with("target: `") && why.contains(remedy) && !why.contains(breaks_a_line), "{why}");
                assert!(why.chars().count() <= SERDE_ERROR_CHARS, "{why}");
            }
        }
    }

    /// A type's own words for an error are cut to [`SERDE_ERROR_CHARS`] and
    /// hold no control character, and otherwise are said as they are.
    #[test]
    fn a_types_own_error_is_cut_and_holds_no_control_character() {
        let holder = |text: &str| from_args::<HashMap<String, pill_proto::ItemId>>(json!({ "item": text })).unwrap_err().to_string();
        let long = holder(&format!("itm_\n{}", "x".repeat(100_000)));
        assert_eq!(long, format!(r"item: `itm_\n{}…` does not end in a ULID", "x".repeat(ECHO_CHARS - 6)));
        let dirty = holder("itm_\n\r\u{1b}\u{7f}\u{2028}\u{2029}");
        assert_eq!(dirty, r"item: `itm_\n\r\u{1b}\u{7f}\u{2028}\u{2029}` does not end in a ULID");
        let top = from_args::<pill_proto::ItemId>(json!("y".repeat(5_000))).unwrap_err().to_string();
        assert_eq!(top, format!("expected an id starting with `itm_`, got `{}…`", "y".repeat(ECHO_CHARS)));

        for (text, says) in [
            ("e".repeat(SERDE_ERROR_CHARS), "e".repeat(SERDE_ERROR_CHARS)),
            ("e".repeat(SERDE_ERROR_CHARS + 1), format!("{}…", "e".repeat(SERDE_ERROR_CHARS))),
            // An escape is said whole or not at all.
            (format!("{}\n", "e".repeat(SERDE_ERROR_CHARS - 1)), format!("{}…", "e".repeat(SERDE_ERROR_CHARS - 1))),
            // Words that begin as serde's and go on as none of its own.
            (format!("invalid type: string \"{}", "e".repeat(5_000)), format!("invalid type: string \"{}…", "e".repeat(SERDE_ERROR_CHARS - 22))),
            (format!("invalid type: string \"a\" {}", "e".repeat(5_000)), format!("invalid type: string \"a\" {}…", "e".repeat(SERDE_ERROR_CHARS - 25))),
            ("missing field `kind`".to_owned(), "missing field `kind`".to_owned()),
        ] {
            assert_eq!(plain_serde_error(&text), says);
        }
        let closed = from_args::<pill_proto::reads::RecordRowsArgs>(json!({ "collection": "items_closed" })).unwrap_err().to_string();
        assert_eq!(closed, format!("collection: {}", pill_proto::reads::ITEMS_CLOSED_IS_A_TOOL));
    }

    /// An error inside a part's `spec` keeps its `spec: `, and what it quotes
    /// of the caller is cut as any other is.
    #[test]
    fn an_error_in_a_parts_spec_is_cut_past_its_prefix() {
        let raise = |spec: Value| super::command("ask.raise", json!({ "title": "Ship it?", "parts": [{ "id": "p1", "spec": spec }] })).expect_err("refused");
        let why = raise(json!({ "kind": "z".repeat(5_000) }));
        assert!(why.starts_with(&format!("parts[0]: spec: unknown variant `{}…`, expected one of `", "z".repeat(ECHO_CHARS))), "{why}");
        let why = raise(json!({ "kind": "choice", "question": "Which?", "options": "o".repeat(5_000) }));
        assert!(why.starts_with(&format!("parts[0]: spec: invalid type: string \"{}…\", expected ", "o".repeat(ECHO_CHARS))), "{why}");
        // However many of the prefix: the first few as they are, the rest
        // as any other words.
        let many = format!("{}missing field `kind`", SPEC_STEP.repeat(SPEC_STEPS_MOST + 1));
        assert_eq!(plain_serde_error(&many), many);
        assert!(plain_serde_error(&SPEC_STEP.repeat(5_000)).chars().count() <= SPEC_STEPS_MOST * SPEC_STEP.len() + SERDE_ERROR_CHARS + 1);
    }

    /// The keys an object schema names, through its `$ref`s and branches.
    fn keys_of(schemas: &[&Value], root: &Value) -> std::collections::BTreeSet<String> {
        let mut out = Vec::new();
        schemas.iter().for_each(|schema| leaves(schema, root, &mut out, &mut Vec::new(), 0));
        out.iter().filter_map(|leaf| leaf.get("properties").and_then(Value::as_object)).flat_map(|properties| properties.keys().cloned()).collect()
    }

    /// The schemas `schemas` give their field `key`.
    fn field_of<'a>(schemas: &[&'a Value], root: &'a Value, key: &str) -> Vec<&'a Value> {
        let mut branches = Vec::new();
        schemas.iter().for_each(|schema| leaves(schema, root, &mut branches, &mut Vec::new(), 0));
        let mut fields = Vec::new();
        branches.iter().for_each(|branch| property_schema(branch, key, &mut fields));
        fields
    }

    fn keys(keys: &[&str]) -> std::collections::BTreeSet<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    /// A `job_start` refused: why.
    fn job_refused(arguments: Value) -> String {
        let mut args = arguments.clone();
        let why = normalized("job_start", &mut args).expect_err(&format!("refused: {arguments}"));
        assert!(why.starts_with("the arguments of `job_start`: "), "{why}");
        assert_eq!(args, arguments, "a refused call is left as sent");
        why
    }

    /// The keys `job_start` is held to are its schema's, at its top, in its
    /// `sandbox` and in `sandbox.pull`: a field added to `JobStart`,
    /// `JobSandbox` or `JobPull` (or a key the hub adds to the tool) fails
    /// here until it is added to them too.
    #[test]
    fn job_start_keys_are_its_schemas() {
        let schemas = schemas();
        let root = schemas.get("job_start").expect("job_start has a schema");
        let own: std::collections::BTreeSet<String> = keys(JOB_START_KEYS).difference(&keys(JOB_START_HUB_KEYS)).cloned().collect();
        assert_eq!(keys_of(&[root], root), own, "JobStart's fields");
        let sandbox = field_of(&[root], root, "sandbox");
        assert_eq!(keys_of(&sandbox, root), keys(JOB_SANDBOX_KEYS), "JobSandbox's fields");
        let pull = field_of(&sandbox, root, "pull");
        assert_eq!(keys_of(&pull, root), keys(JOB_PULL_KEYS), "JobPull's fields");
        // What the thread is offered: the record's fields (but those the
        // hub fills) and the hub's own.
        let (offered, _) = crate::tools::offered(None).into_iter().find(|(tool, _)| tool.name == "job_start").expect("job_start is offered");
        let said: std::collections::BTreeSet<String> = offered.input["properties"].as_object().expect("properties").keys().cloned().collect();
        assert_eq!(said, keys(&job_start_offered()), "a refusal names what the thread is offered, no more");
        assert!(said.contains("wait_ms"), "{said:?}");
        for unoffered in JOB_START_UNOFFERED {
            assert!(JOB_START_KEYS.contains(unoffered) && !said.contains(*unoffered), "{unoffered}");
        }
        for hub in JOB_START_HUB_KEYS {
            assert!(!own.contains(*hub), "{hub} is the hub's, no field of JobStart");
        }
    }

    /// Four `xlarge` jobs stopped at the default hour: their `timeout_s` was
    /// sent beside `sandbox`, not in it, and serde dropped it. A key of
    /// `sandbox`'s sent at `job_start`'s top is refused, saying where it
    /// goes, with or without a `sandbox`, even `null`.
    #[test]
    fn a_sandbox_key_sent_at_job_starts_top_is_refused_saying_it_goes_in_sandbox() {
        let why = job_refused(json!({ "command": "cargo test", "sandbox": { "size": "xlarge", "ttl_s": 14400 }, "timeout_s": 14000 }));
        assert_eq!(why, "the arguments of `job_start`: `timeout_s` belongs inside `sandbox` (`sandbox: { timeout_s: ... }`), not at the top level of `job_start`");
        let sent = [
            ("timeout_s", json!(14000)),
            ("ttl_s", json!(14400)),
            ("size", json!("xlarge")),
            ("keep", json!(true)),
            ("snapshots", json!(false)),
            ("pull", json!({ "paths": ["out"] })),
            ("from", json!("warm")),
            ("image", json!("ubuntu")),
            ("upload", json!(false)),
            ("provider", json!("boat")),
            ("providers", json!(["boat"])),
            ("force", json!(true)),
            ("priority", json!("high")),
            ("reuse_verified", json!(false)),
            ("os", json!("macos")),
            ("timeout_s", Value::Null),
        ];
        for (key, value) in sent {
            for sandbox in [None, Some(json!({})), Some(json!({ "size": "large" })), Some(Value::Null)] {
                let mut args = json!({ "command": "make" });
                args[key] = value.clone();
                if let Some(sandbox) = sandbox {
                    args["sandbox"] = sandbox;
                }
                let why = job_refused(args);
                assert!(why.contains(&format!("`{key}` belongs inside `sandbox` (`sandbox: {{ {key}: ... }}`)")), "{why}");
            }
        }
        // Every one of them, and more than one at once, all named (but
        // `folder`, a remote command's folder at the top: RC-1).
        for key in JOB_SANDBOX_KEYS.iter().filter(|key| !JOB_START_KEYS.contains(*key)) {
            let mut args = json!({ "command": "make" });
            args[*key] = json!(1);
            assert!(job_refused(args).contains(&format!("`{key}` belongs inside `sandbox`")), "{key}");
        }
        let why = job_refused(json!({ "command": "make", "timeout_s": 7200, "size": "large" }));
        assert!(why.ends_with("`size`, `timeout_s` belong inside `sandbox` (`sandbox: { size: ..., timeout_s: ... }`), not at the top level of `job_start`"), "{why}");
        // Only `job_start`'s: another tool's arguments are its own.
        let mut other = json!({ "job": "job_1", "timeout_s": 5 });
        normalized("job_output", &mut other).unwrap();
    }

    /// A key no part of `job_start` reads is refused where it is sent,
    /// naming the keys there are, and the one it most likely meant.
    #[test]
    fn a_key_job_start_does_not_read_is_refused_naming_the_keys_it_does() {
        let why = job_refused(json!({ "command": "make", "timeout": 7200 }));
        assert!(why.contains("`timeout` (for `sandbox.timeout_s`, in seconds, send `sandbox: { timeout_s: ... }`) is no argument of `job_start`"), "{why}");
        assert!(why.contains("its arguments are `command`, `sandbox`"), "{why}");
        let why = job_refused(json!({ "command": "make", "sandbox": {}, "ttl": 600 }));
        assert!(why.contains("`ttl` (for `sandbox.ttl_s`, in seconds, send `sandbox: { ttl_s: ... }`) is no argument"), "{why}");
        let why = job_refused(json!({ "command": "make", "cwd": null }));
        assert!(why.ends_with("`cwd` is no argument of `job_start`; its arguments are `command`, `sandbox`, `place`, `node`, `folder`, `secrets`, `secret_ask`, `notify_on_end`, `if_allowed`, `thread`, `wait_ms`, `secret_leases`"), "{why}");
        assert!(!why.contains("did you mean"), "{why}");

        let why = job_refused(json!({ "command": "make", "sandbox": { "size": "xlarge", "timeout": 7200 } }));
        assert!(why.starts_with("the arguments of `job_start`: `sandbox` has no key `timeout` (did you mean `timeout_s`, in seconds?); its keys are `size`, `timeout_s`, `ttl_s`"), "{why}");
        let why = job_refused(json!({ "command": "make", "sandbox": { "ttl": null } }));
        assert!(why.contains("`sandbox` has no key `ttl` (did you mean `ttl_s`, in seconds?)"), "{why}");
        let why = job_refused(json!({ "command": "make", "sandbox": { "unknown": 1, "also": 2 } }));
        assert!(why.contains("`sandbox` has no keys `also`, `unknown`; its keys are "), "both, in order: {why}");
        let why = job_refused(json!({ "command": "make", "sandbox": { "keep": true, "snapshot": false } }));
        assert!(why.contains("`sandbox` has no key `snapshot` (did you mean `snapshots`?)"), "{why}");
        let why = job_refused(json!({ "command": "make", "snapshot": false }));
        assert!(why.contains("`snapshot` (for `sandbox.snapshots`, send `sandbox: { snapshots: ... }`) is no argument of `job_start`"), "{why}");

        let why = job_refused(json!({ "command": "make", "sandbox": { "pull": { "path": "out" } } }));
        assert!(why.ends_with("`sandbox.pull` has no key `path` (did you mean `paths`?); its keys are `paths`, `to`"), "{why}");
        let why = job_refused(json!({ "command": "make", "sandbox": { "pull": { "paths": ["out"], "dest": "~/out" } } }));
        assert!(why.ends_with("`sandbox.pull` has no key `dest`; its keys are `paths`, `to`"), "{why}");
    }

    /// M1: any key that starts `timeout` or `ttl`, at the top or in
    /// `sandbox`, any case, is pointed at `sandbox.timeout_s` or
    /// `sandbox.ttl_s` (in seconds), never at `wait_ms`.
    #[test]
    fn a_timeout_or_ttl_key_in_other_units_points_at_sandbox_seconds() {
        for (sent, meant) in [
            ("timeout_ms", "timeout_s"),
            ("timeout_secs", "timeout_s"),
            ("timeout_seconds", "timeout_s"),
            ("timeoutMs", "timeout_s"),
            ("Timeout", "timeout_s"),
            ("timeoutt", "timeout_s"),
            ("ttl_ms", "ttl_s"),
            ("ttl_secs", "ttl_s"),
            ("ttlSeconds", "ttl_s"),
            ("TTL", "ttl_s"),
        ] {
            let why = job_refused(json!({ "command": "make", sent: 600 }));
            assert!(why.contains(&format!("`{sent}` (for `sandbox.{meant}`, in seconds, send `sandbox: {{ {meant}: ... }}`) is no argument of `job_start`")), "{why}");
            assert!(!why.contains("`wait_ms` (") && !why.contains("did you mean `wait_ms`"), "{why}");
            let why = job_refused(json!({ "command": "make", "sandbox": { sent: 600 } }));
            assert!(why.contains(&format!("`sandbox` has no key `{sent}` (did you mean `{meant}`, in seconds?)")), "{why}");
        }
        // Only those: another key is hinted at nothing it does not mean.
        let why = job_refused(json!({ "command": "make", "wait": 600 }));
        assert!(why.contains("`wait` is no argument of `job_start`; its arguments"), "{why}");
        let why = job_refused(json!({ "command": "make", "sandbox": { "pull": { "timeout": 5 } } }));
        assert!(why.ends_with("`sandbox.pull` has no key `timeout`; its keys are `paths`, `to`"), "{why}");
    }

    /// M2: a refusal names the arguments `job_start` is offered, never `id`
    /// (refused as the record's to mint) nor `idempotency_key` (not in its
    /// schema), though both are still read as before.
    #[test]
    fn a_refusal_names_only_the_arguments_job_start_is_offered() {
        let why = job_refused(json!({ "command": "make", "cwd": "/w" }));
        let listed = why.split("its arguments are ").nth(1).expect("its arguments listed");
        assert_eq!(listed, "`command`, `sandbox`, `place`, `node`, `folder`, `secrets`, `secret_ask`, `notify_on_end`, `if_allowed`, `thread`, `wait_ms`, `secret_leases`", "{why}");
        assert!(!why.contains("`id`") && !why.contains("idempotency_key"), "{why}");
        let mut args = json!({ "command": "make", "id": null, "idempotency_key": "retry-1" });
        normalized("job_start", &mut args).expect("the keys read are unchanged");
    }

    /// M3: one refusal names every key refused, at every level, those with a
    /// hint first and each group sorted, so a misplaced key never hides an
    /// unknown one, nor one unknown another.
    #[test]
    fn one_refusal_names_every_key_refused_in_order() {
        let why = job_refused(json!({ "command": "make", "timeout_s": 7200, "cwd": "/w" }));
        assert_eq!(
            why,
            "the arguments of `job_start`: `timeout_s` belongs inside `sandbox` (`sandbox: { timeout_s: ... }`), not at the top level of `job_start`; \
             `cwd` is no argument of `job_start`; its arguments are `command`, `sandbox`, `place`, `node`, `folder`, `secrets`, `secret_ask`, `notify_on_end`, `if_allowed`, `thread`, `wait_ms`, `secret_leases`"
        );
        let why = job_refused(json!({ "command": "make", "sandbox": { "ttl": 600, "timeout": 7200 } }));
        assert!(
            why.starts_with("the arguments of `job_start`: `sandbox` has no keys `timeout` (did you mean `timeout_s`, in seconds?), `ttl` (did you mean `ttl_s`, in seconds?); its keys are "),
            "{why}"
        );
        let why = job_refused(json!({ "command": "make", "zeta": 1, "alpha": 2, "timeout_ms": 3 }));
        assert!(why.contains("`timeout_ms` (for `sandbox.timeout_s`, in seconds, send `sandbox: { timeout_s: ... }`), `alpha`, `zeta` are no arguments of `job_start`; its arguments are "), "{why}");
        // Every level at once, in one refusal, each part in its order.
        let all = json!({
            "command": "make", "size": "xlarge", "cwd": "/w",
            "sandbox": { "wait_ms": 1, "paths": ["out"], "bogus": 1, "pull": { "dest": "~/out", "path": "out" } }
        });
        let why = job_refused(all.clone());
        let sandbox_keys = format!("its keys are {}", listed(JOB_SANDBOX_KEYS, ", "));
        let parts: Vec<&str> = why.trim_start_matches("the arguments of `job_start`: ").split("; ").collect();
        assert_eq!(
            parts,
            [
                "`size` belongs inside `sandbox` (`sandbox: { size: ... }`), not at the top level of `job_start`",
                "`cwd` is no argument of `job_start`",
                "its arguments are `command`, `sandbox`, `place`, `node`, `folder`, `secrets`, `secret_ask`, `notify_on_end`, `if_allowed`, `thread`, `wait_ms`, `secret_leases`",
                "`wait_ms` belongs at the top level of `job_start`, beside `sandbox`, not inside it",
                "`paths` belongs inside `sandbox.pull` (`sandbox: { pull: { paths: ... } }`), not directly inside `sandbox`",
                "`sandbox` has no key `bogus`",
                sandbox_keys.as_str(),
                "`sandbox.pull` has no keys `path` (did you mean `paths`?), `dest`",
                "its keys are `paths`, `to`",
            ],
            "{why}"
        );
        assert_eq!(job_refused(all), why, "the same each time");
    }

    /// M4: a key sent a level too deep in `sandbox` says where it goes: one
    /// of `job_start`'s own to its top, one of `pull`'s into `sandbox.pull`.
    #[test]
    fn a_key_sent_inside_sandbox_a_level_off_says_where_it_goes() {
        // A key of `sandbox`'s own is its own there: `sandbox`, and RC-1's
        // `folder` (a remote command's at the top, a sandbox's inside it).
        for key in job_start_offered().into_iter().filter(|key| !JOB_SANDBOX_KEYS.contains(key)) {
            let why = job_refused(json!({ "command": "make", "sandbox": { key: 1 } }));
            assert!(why.ends_with(&format!("`{key}` belongs at the top level of `job_start`, beside `sandbox`, not inside it")), "{why}");
        }
        let why = job_refused(json!({ "command": "make", "sandbox": { "size": "xlarge", "secrets": { "T": "t" }, "notify_on_end": true, "wait_ms": 1 } }));
        assert!(why.ends_with("`notify_on_end`, `secrets`, `wait_ms` belong at the top level of `job_start`, beside `sandbox`, not inside it"), "{why}");
        for key in JOB_PULL_KEYS.iter().copied() {
            let why = job_refused(json!({ "command": "make", "sandbox": { key: "out" } }));
            assert!(why.ends_with(&format!("`{key}` belongs inside `sandbox.pull` (`sandbox: {{ pull: {{ {key}: ... }} }}`), not directly inside `sandbox`")), "{why}");
        }
        let why = job_refused(json!({ "command": "make", "sandbox": { "paths": ["out"], "to": "~/out" } }));
        assert!(why.ends_with("`paths`, `to` belong inside `sandbox.pull` (`sandbox: { pull: { paths: ..., to: ... } }`), not directly inside `sandbox`"), "{why}");
        // Unoffered top keys are not pointed at; `sandbox` in `sandbox` is its own.
        let why = job_refused(json!({ "command": "make", "sandbox": { "id": 1, "idempotency_key": "k" } }));
        assert!(why.contains("`sandbox` has no keys `id`, `idempotency_key`; its keys are"), "{why}");
        let mut args = json!({ "command": "make", "sandbox": { "sandbox": "sbx_1" } });
        normalized("job_start", &mut args).unwrap();
    }

    /// A well-formed `job_start` is left as sent, nulls and all, and the
    /// record reads it.
    #[test]
    fn a_well_formed_job_start_is_unchanged() {
        let thread = "thr_01JD0000000000000000000009";
        let calls = [
            json!({
                "command": "cargo test", "thread": thread, "id": null, "place": null, "secrets": { "GITHUB_TOKEN": "github-token" }, "notify_on_end": true,
                "wait_ms": 60_000, "idempotency_key": "retry-1",
                "sandbox": {
                    "provider": null, "sandbox": null, "folder": "~/work/app", "upload": true, "image": null, "keep": false, "timeout_s": 14000, "overflow": true,
                    "from": null, "ttl_s": 14400, "size": "xlarge", "vcpu": null, "ram_gb": null, "gpu": null, "reuse_verified": true, "force": false, "os": null,
                    "pull": { "paths": ["target/out"], "to": null }
                }
            }),
            json!({ "command": "make", "thread": thread, "sandbox": null }),
            json!({ "command": "make", "thread": thread }),
            json!({ "command": "make", "thread": thread, "sandbox": {} }),
            json!({ "command": "make", "thread": thread, "sandbox": { "timeout_s": null, "pull": null } }),
            json!({ "command": "make", "thread": thread, "sandbox": { "keep": true, "ttl_s": 7200, "snapshots": false } }),
            json!({ "command": "make", "thread": thread, "sandbox": { "snapshots": null } }),
            json!({ "command": "make", "thread": thread, "sandbox": { "providers": ["sbx_01JD0000000000000000000002", "sbx_01JD0000000000000000000001"], "overflow": false } }),
            json!({ "command": "make", "thread": thread, "sandbox": { "providers": null } }),
            json!({ "command": "make", "thread": thread, "node": "nod_01JD0000000000000000000001", "folder": "~/work/app" }),
        ];
        for call in calls {
            let mut args = call.clone();
            normalized("job_start", &mut args).unwrap_or_else(|why| panic!("{call}: {why}"));
            assert_eq!(args, call);
            crate::tools::take_idempotency_key(&mut args).unwrap();
            crate::tools::take_job_wait(&mut args).unwrap();
            from_args::<pill_proto::command::JobStart>(args).unwrap_or_else(|err| panic!("{call}: {err}"));
        }
    }

    /// `if_allowed` is `job_start`'s own, a boolean: on, off or `null` (off),
    /// beside `sandbox`, never in it; anything else is refused.
    #[test]
    fn a_job_start_takes_if_allowed_as_a_boolean_at_its_top() {
        let read = |sent: Value| {
            let mut args = json!({ "command": "make", "thread": "thr_01JD0000000000000000000009", "if_allowed": sent });
            normalized("job_start", &mut args).unwrap_or_else(|why| panic!("{why}"));
            from_args::<pill_proto::command::JobStart>(args).map(|start| start.if_allowed)
        };
        for (sent, reads) in [(json!(true), true), (json!(false), false), (Value::Null, false)] {
            assert_eq!(read(sent.clone()).unwrap_or_else(|err| panic!("{sent}: {err}")), reads, "{sent}");
        }
        for odd in [json!("yes"), json!(1), json!([true]), json!({ "on": true })] {
            assert!(read(odd.clone()).is_err(), "{odd} is no boolean");
        }
        let why = job_refused(json!({ "command": "make", "sandbox": { "if_allowed": true } }));
        assert!(why.ends_with("`if_allowed` belongs at the top level of `job_start`, beside `sandbox`, not inside it"), "{why}");
    }

    // ------------------------------------------------ Hill-Climb Wave 15C-1

    /// A page, an item, a job and a watch sent by another name are read as
    /// the record reads them.
    #[test]
    fn wave_15c1_other_names_are_read_as_the_record_reads_them() {
        for alias in ["path", "page"] {
            for slug in ["rules", "playbooks/gemini-led-gate", "ops/whats-new-staging"] {
                let mut args = json!({ alias: slug, "view": "brief" });
                normalized("wiki_read", &mut args).unwrap();
                let read: pill_proto::wiki::WikiReadArgs = from_args(args).unwrap_or_else(|err| panic!("{alias}: {err}"));
                assert_eq!(read.slug, slug, "{alias}: the slug as sent");
            }
        }
        for alias in ["id", "item_id"] {
            let mut close = json!({ alias: ITEM, "proof": { "kind": "manual", "note": "done" } });
            normalized("item_close", &mut close).unwrap();
            let Ok(Command::ItemClose(close)) = command("item.close", close) else { panic!("{alias}: a close") };
            assert_eq!(close.item.to_string(), ITEM, "{alias}");
            for (tool, name) in [("item_claim", "item.claim"), ("item_renew", "item.renew")] {
                let mut claim = json!({ alias: ITEM });
                normalized(tool, &mut claim).unwrap();
                let claim = match command(name, claim) {
                    Ok(Command::ItemClaim(claim)) | Ok(Command::ItemRenew(claim)) => claim,
                    other => panic!("{tool}.{alias}: {other:?}"),
                };
                assert_eq!(claim.item.to_string(), ITEM, "{tool}.{alias}");
            }
        }
        let mut output = json!({ "job_id": JOB, "after": 10 });
        normalized("job_output", &mut output).unwrap();
        assert_eq!(output, json!({ "job": JOB, "after": 10 }));
        let output: pill_proto::reads::JobOutputArgs = from_args(output).expect("job output");
        assert_eq!((output.job.to_string().as_str(), output.after), (JOB, Some(10)));
        let mut unwatch = json!({ "id": WATCH });
        normalized("board_unwatch", &mut unwatch).unwrap();
        let Ok(Command::BoardUnwatch(unwatch)) = command("board.unwatch", unwatch) else { panic!("an unwatch") };
        assert_eq!(unwatch.watch.to_string(), WATCH);
    }

    /// The field beside another name (or `job_output`'s `id`, serde's own),
    /// two other names at once, or one that is not what the field takes (a
    /// file's `.md` path, no slug, an id of another kind, no string) are
    /// left as sent, for serde to refuse or read.
    #[test]
    fn wave_15c1_other_names_beside_the_field_or_not_its_kind_are_left_as_sent() {
        const OTHER_ITEM: &str = "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let mut cases = vec![
            ("wiki_read", json!({ "slug": "rules", "path": "design-system-and-ux" })),
            ("wiki_read", json!({ "slug": "rules", "page": "design-system-and-ux" })),
            ("wiki_read", json!({ "path": "rules", "page": "design-system-and-ux" })),
            ("wiki_read", json!({ "path": "wiki/rules.md" })),
            ("wiki_read", json!({ "page": "rules.md" })),
            ("wiki_read", json!({ "path": "/Volumes/External/pill/README" })),
            ("wiki_read", json!({ "path": "Design System" })),
            ("wiki_read", json!({ "page": "" })),
            ("wiki_read", json!({ "page": 3 })),
            ("job_output", json!({ "job": JOB, "job_id": JOB })),
            ("job_output", json!({ "id": JOB, "job_id": JOB })),
            ("job_output", json!({ "id": JOB, "job_id": "job_01ARZ3NDEKTSV4RRFFQ69G5FAV" })),
            ("job_output", json!({ "job_id": ITEM })),
            ("job_output", json!({ "job_id": 7 })),
            ("board_unwatch", json!({ "watch": WATCH, "id": WATCH })),
            ("board_unwatch", json!({ "id": "bpo_01M9SB85D2PMCJ5SQ1XVXPF0TF" })),
            ("board_unwatch", json!({ "id": 7 })),
        ];
        for tool in ["item_close", "item_renew", "item_claim"] {
            cases.extend([
                (tool, json!({ "item": ITEM, "id": OTHER_ITEM })),
                (tool, json!({ "item": ITEM, "item_id": OTHER_ITEM })),
                (tool, json!({ "id": ITEM, "item_id": ITEM })),
                (tool, json!({ "id": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0" })),
                (tool, json!({ "item_id": JOB })),
                (tool, json!({ "id": "ITM_01M9EP1RB5S2JDN5RBGCR35HKM" })),
                (tool, json!({ "item_id": { "id": ITEM } })),
            ]);
        }
        for (tool, sent) in cases {
            let mut args = sent.clone();
            normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {sent}: {why}"));
            assert_eq!(args, sent, "{tool}: left as sent");
        }
        // Left so, the record still refuses it for the field it wants, and
        // refuses a key it does not take: `JobOutputArgs` reads `id` by
        // serde's own alias, so the `job_id` left beside it is unknown.
        let mut args = json!({ "page": "rules.md" });
        normalized("wiki_read", &mut args).unwrap();
        let why = from_args::<pill_proto::wiki::WikiReadArgs>(args).expect_err("no slug").to_string();
        assert!(why.contains("missing field `slug`"), "{why}");
        let mut args = json!({ "id": JOB, "job_id": "job_01ARZ3NDEKTSV4RRFFQ69G5FAV" });
        normalized("job_output", &mut args).unwrap();
        let why = from_args::<pill_proto::reads::JobOutputArgs>(args).expect_err("`job_id` beside `id` is unknown").to_string();
        assert!(why.contains("unknown field `job_id`"), "{why}");
        let mut args = json!({ "id": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0", "proof": { "kind": "manual", "note": "x" } });
        normalized("item_close", &mut args).unwrap();
        let why = command("item.close", args).expect_err("no item").to_string();
        assert!(why.contains("missing field `item`"), "{why}");
    }

    /// `files_grep`'s text sent as `pattern` with no `query` is refused
    /// naming `query` and `regex: true`, never read as `query` (which is
    /// matched as plain text); beside a `query`, or `null`, it is left.
    #[test]
    fn wave_15c1_a_grep_pattern_with_no_query_says_query_and_regex() {
        for sent in [
            json!({ "pattern": "fn \\w+_ok", "path": "~/pill" }),
            json!({ "pattern": "needle", "path": "~/pill", "query": null }),
            json!({ "pattern": "needle", "path": "~/pill", "regex": true }),
        ] {
            let mut args = sent.clone();
            let why = normalized("files_grep", &mut args).expect_err("refused");
            assert_eq!(why, GREP_PATTERN_SAID);
            assert!(why.starts_with("the arguments of `files_grep`: missing field `query`"), "{why}");
            assert!(why.contains("as `query`") && why.contains("`regex: true`"), "{why}");
            assert_eq!(args, sent, "left as sent");
        }
        for sent in [
            json!({ "query": "needle", "path": "~/pill" }),
            json!({ "query": "needle", "pattern": "other", "path": "~/pill" }),
            json!({ "query": "needle", "pattern": null, "path": "~/pill" }),
            json!({ "path": "~/pill", "pattern": null }),
        ] {
            let mut args = sent.clone();
            normalized("files_grep", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!(args, sent, "left as sent");
        }
        let grep: pill_proto::node_files::NodeGrepArgs = from_args(json!({ "query": "needle", "path": "~/pill" })).expect("a grep");
        assert!(!grep.regex, "plain text unless said");
        // Another tool's `pattern` is its own.
        let sent = json!({ "pattern": "*.rs", "path": "~/pill" });
        let mut args = sent.clone();
        normalized("files_find", &mut args).unwrap();
        assert_eq!(args, sent);
    }

    /// A board message's `labels` listed as `"key=value"` are read as the
    /// object, each split at its first `=`, on `board_post` and
    /// `board_reply`, and the record reads them.
    #[test]
    fn wave_15c1_labels_listed_as_key_value_are_the_object() {
        for (tool, extra) in [("board_post", json!({})), ("board_reply", json!({ "thread": 10758 }))] {
            let mut args = json!({ "body": "Hi", "labels": ["k=v", "a=b=c", "empty="] });
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool}: {why}"));
            assert_eq!(args["labels"], json!({ "k": "v", "a": "b=c", "empty": "" }), "{tool}");
            assert_eq!(args["body"], "Hi");
            let labels = match command(&tool.replace('_', "."), args) {
                Ok(Command::BoardPost(post)) => post.labels,
                Ok(Command::BoardReply(reply)) => reply.labels,
                other => panic!("{tool}: {other:?}"),
            };
            assert_eq!(labels.get("a").map(String::as_str), Some("b=c"), "{tool}");
            // None listed: none.
            let mut args = json!({ "body": "Hi", "labels": [] });
            normalized(tool, &mut args).unwrap();
            assert_eq!(args["labels"], json!({}), "{tool}");
            // Already an object, a JSON string, or `null`: left as sent.
            for labels in [json!({ "k": "v" }), json!("[\"k=v\"]"), Value::Null] {
                let sent = json!({ "body": "Hi", "labels": labels });
                let mut args = sent.clone();
                normalized(tool, &mut args).unwrap();
                assert_eq!(args, sent, "{tool}");
            }
        }
        // As the hub reads a call: a list sent as a JSON string stays a
        // string (the schema wants an object), and serde refuses it.
        let mut post = read("board_post", json!({ "body": "b", "labels": "[\"k=v\"]" }));
        normalized("board_post", &mut post).unwrap();
        assert_eq!(post["labels"], "[\"k=v\"]");
        assert!(command("board.post", post).is_err());
        // Another board tool's labels are a list of filters: its own.
        let sent = json!({ "labels": ["kind=bug", "area"] });
        let mut args = sent.clone();
        normalized("board_search", &mut args).unwrap();
        assert_eq!(args, sent);
    }

    /// One listed label that is no label, and none is read: the call is
    /// refused showing the object, its arguments left as sent.
    #[test]
    fn wave_15c1_labels_listed_with_any_bad_one_are_refused_whole() {
        let cases = [
            (json!(["k=v", "k=w"]), "`labels[1]` says `k` again"),
            (json!(["k=v", "kv"]), "`labels[1]` (`kv`) has no `=`"),
            (json!(["=v"]), "`labels[0]`: a label key is lowercase"),
            (json!(["Kind=bug"]), "`labels[0]`: a label key is lowercase"),
            (json!(["k=v", 3]), "`labels[1]` is no `\"key=value\"` string"),
            (json!([{ "k": "v" }]), "`labels[0]` is no `\"key=value\"` string"),
            (json!(["k=a\nb"]), "`labels[0]`: a label value holds no control characters"),
        ];
        for tool in ["board_post", "board_reply"] {
            for (labels, says) in &cases {
                let sent = json!({ "thread": 7, "body": "Hi", "labels": labels });
                let mut args = sent.clone();
                let why = normalized(tool, &mut args).expect_err(&labels.to_string());
                assert!(why.starts_with(&format!("the arguments of `{tool}`: `labels` is an object of label keys to values (`labels: {{\"kind\": \"bug\", \"area\": \"hub\"}}`), not a list; ")), "{why}");
                assert!(why.contains(says), "{labels}: {why}");
                assert_eq!(args, sent, "{tool} {labels}: nothing read");
            }
        }
    }

    /// A listed label refused is said back cut to [`ECHO_CHARS`] and with
    /// nothing in it that ends the backticks it is between, with no `=` or
    /// for its key.
    #[test]
    fn a_listed_label_refused_is_said_back_cut_and_made_plain() {
        let cut = |c: &str| format!("{}…", c.repeat(ECHO_CHARS));
        let no_equals = |label: &str| format!("`labels[1]` (`{label}`) has no `=`");
        let bad_key = |key: &str| format!("`labels[1]`: a label key is lowercase, starts with a letter and is at most 64 characters: `{key}`");
        for (label, says) in [
            ("x".repeat(ECHO_CHARS), no_equals(&"x".repeat(ECHO_CHARS))),
            ("x".repeat(5_000), no_equals(&cut("x"))),
            ("a\nb\u{1b}c`d\u{2028}".to_owned(), no_equals(r"a\nb\u{1b}c?d\u{2028}")),
            (format!("{}=v", "k".repeat(ECHO_CHARS + 1)), bad_key(&cut("k"))),
            (format!("{}=v", "K".repeat(5_000)), bad_key(&cut("K"))),
            ("a\nb\u{1b}c`d=v".to_owned(), bad_key(r"a\nb\u{1b}c?d")),
            ("Kind=bug".to_owned(), bad_key("Kind")),
        ] {
            let mut args = json!({ "body": "Hi", "labels": ["k=v", label] });
            let why = normalized("board_post", &mut args).expect_err("refused");
            assert!(why.ends_with(&format!(", not a list; {says}")), "{label:?}: {why}");
        }
    }

    /// A `job_start` in a sandbox already running, by name, with `keep:
    /// true` is read as not kept, and passes the sandbox's checks; with a
    /// base, a warm base or a time to live beside the name it is still
    /// refused there, and a sandbox made for the job keeps its `keep`.
    #[test]
    fn wave_15c1_a_named_sandbox_sent_keep_is_not_kept() {
        let thread = "thr_01JD0000000000000000000009";
        let read = |sandbox: Value| {
            let mut args = json!({ "command": "make", "thread": thread, "sandbox": sandbox });
            normalized("job_start", &mut args).unwrap_or_else(|why| panic!("{why}"));
            let start: pill_proto::command::JobStart = from_args(args.clone()).unwrap_or_else(|err| panic!("{args}: {err}"));
            (args, start.sandbox.expect("a sandbox"))
        };
        let (args, sandbox) = read(json!({ "sandbox": "sbx_build-1", "keep": true, "timeout_s": 600 }));
        assert_eq!(args["sandbox"], json!({ "sandbox": "sbx_build-1", "keep": false, "timeout_s": 600 }));
        assert!(!sandbox.keep);
        sandbox.check_for(None).expect("a running sandbox, not kept by the job");
        assert!(!sandbox.destroys(), "a running sandbox is never destroyed by a job");

        for (beside, why) in [
            (json!({ "image": "ubuntu" }), "name the sandbox or the base"),
            (json!({ "from": "warm" }), "name the sandbox or a warm base"),
            (json!({ "ttl_s": 7200 }), "leave out `ttl_s`"),
            (json!({ "size": "large" }), "leave out `size`"),
        ] {
            let mut sent = json!({ "sandbox": "sbx_build-1", "keep": true });
            sent.as_object_mut().unwrap().extend(beside.as_object().unwrap().clone());
            let (args, sandbox) = read(sent);
            assert_eq!(args["sandbox"]["keep"], false, "{beside}");
            let refused = sandbox.check_for(None).expect_err(&beside.to_string());
            assert!(refused.contains(why), "{beside}: {refused}");
        }

        // No sandbox named (left out, `null`, empty): `keep` is the job's.
        for sandbox in [json!({ "keep": true }), json!({ "sandbox": null, "keep": true }), json!({ "sandbox": "", "keep": true }), json!({ "sandbox": "  ", "keep": true })] {
            let sent = json!({ "command": "make", "sandbox": sandbox });
            let mut args = sent.clone();
            normalized("job_start", &mut args).unwrap();
            assert_eq!(args, sent, "{sandbox}: left as sent");
        }
        // `keep: false`, or none, beside a name: as sent.
        for sandbox in [json!({ "sandbox": "sbx_build-1", "keep": false }), json!({ "sandbox": "sbx_build-1" })] {
            let sent = json!({ "command": "make", "sandbox": sandbox });
            let mut args = sent.clone();
            normalized("job_start", &mut args).unwrap();
            assert_eq!(args, sent, "{sandbox}");
        }
        // A key no part of `job_start` reads is still refused first.
        let why = job_refused(json!({ "command": "make", "sandbox": { "sandbox": "sbx_build-1", "keep": true, "ttl": 60 } }));
        assert!(why.contains("`sandbox` has no key `ttl`"), "{why}");
    }

    /// Hill-Climb Wave 18B (Cluster #3): `job_output`'s `from: 0` (an
    /// integer, with or without `after`) is read as `from: "head"`, its
    /// `after` left as sent, and counted; any other number, `"0"`, `0.0` or
    /// a boolean is refused saying `from` is `"head"` or `"tail"` and a byte
    /// offset is `after` (with the number sent, when it is one); `"head"`
    /// and `"tail"` are as sent. No other tool's `from` is touched.
    #[test]
    fn wave_18b_job_output_from_zero_reads_as_head_and_other_numbers_say_after() {
        for (sent, read) in [
            (json!({ "job": JOB, "from": 0 }), json!({ "job": JOB, "from": "head" })),
            (json!({ "job": JOB, "from": 0, "after": 4096 }), json!({ "job": JOB, "from": "head", "after": 4096 })),
            (json!({ "id": JOB, "from": 0, "after": 0 }), json!({ "id": JOB, "from": "head", "after": 0 })),
            (serde_json::from_str(&format!(r#"{{ "job": "{JOB}", "from": -0 }}"#)).unwrap(), json!({ "job": JOB, "from": "head" })),
        ] {
            if sent["from"].is_f64() {
                continue; // JSON `-0` read as a float: refused, as `0.0` is.
            }
            let before = job_output_from_zero_hits();
            let mut args = sent.clone();
            normalized("job_output", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!(args, read, "{sent}");
            assert!(job_output_from_zero_hits() > before, "counted: {sent}");
            let output: pill_proto::reads::JobOutputArgs = from_args(args).expect("reads");
            assert_eq!(output.from, Some(pill_proto::reads::JobOutputFrom::Head));
            assert_eq!(output.after, sent.get("after").and_then(Value::as_u64), "{sent}: `after` as sent");
        }
        for (from, offset) in [(json!(87302), "87302"), (json!(120000), "120000"), (json!(1), "1")] {
            let sent = json!({ "job": JOB, "from": from });
            let mut args = sent.clone();
            let why = normalized("job_output", &mut args).expect_err("refused");
            assert_eq!(why, format!("the arguments of `job_output`: `from` is \"head\" or \"tail\"; for a byte offset pass `after: {offset}`"), "{sent}");
            assert_eq!(args, sent, "left as sent");
            let mut args = json!({ "job": JOB, "from": from, "after": 7 });
            assert!(normalized("job_output", &mut args).is_err(), "beside an `after` too");
        }
        for from in [json!(-1), json!(0.0), json!(1.5), json!("0"), json!("87302"), json!(true), json!(false), json!("middle"), json!([0]), json!({ "at": 0 })] {
            let sent = json!({ "job": JOB, "from": from });
            let mut args = sent.clone();
            let why = normalized("job_output", &mut args).expect_err("refused");
            assert!(why.starts_with("the arguments of `job_output`: `from` is \"head\" or \"tail\"; for a byte offset pass `after: <N>` (a whole number of bytes, 0 for the start)"), "{why}");
            assert!(why.ends_with(&format!("not `from: {from}`")), "echoes what was sent: {why}");
            assert_eq!(args, sent, "left as sent");
        }
        for from in ["head", "tail"] {
            let sent = json!({ "job": JOB, "from": from, "after": 0 });
            let mut args = sent.clone();
            normalized("job_output", &mut args).unwrap();
            assert_eq!(args, sent);
        }
        let sent = json!({ "job": JOB, "from": null });
        let mut args = sent.clone();
        normalized("job_output", &mut args).unwrap();
        assert_eq!(args, sent);
        // Another tool's `from` is its own: a line or a seq, never touched.
        for tool in ["files_read_from_node", "files_find", "board_tasks", "recall_read"] {
            for from in [json!(0), json!(87302), json!("0"), json!(true)] {
                let sent = json!({ "path": "~/pill/x.log", "from": from });
                let mut args = sent.clone();
                normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {sent}: {why}"));
                assert_eq!(args, sent, "{tool}");
            }
        }
    }

    /// A `from` refused is said back as JSON, cut to [`ECHO_CHARS`] and with
    /// nothing in it that ends the backticks it is between.
    #[test]
    fn a_job_output_from_refused_is_said_back_cut_and_made_plain() {
        let cut = |json: String| format!("{}…", json.chars().take(ECHO_CHARS).collect::<String>());
        let numbers = Value::from(vec![7; 10_000]);
        let object = json!({ "at": { "deep": vec!["x"; 10_000] } });
        for (from, says) in [
            (json!("x".repeat(ECHO_CHARS - 2)), format!("\"{}\"", "x".repeat(ECHO_CHARS - 2))),
            (json!("x".repeat(ECHO_CHARS - 1)), format!("\"{}…", "x".repeat(ECHO_CHARS - 1))),
            (json!("é".repeat(100_000)), format!("\"{}…", "é".repeat(ECHO_CHARS - 1))),
            (numbers.clone(), cut(numbers.to_string())),
            (object.clone(), cut(object.to_string())),
            (json!("a`b` c"), "\"a?b? c\"".to_owned()),
            (json!({ "`": "`" }), "{\"?\":\"?\"}".to_owned()),
            (json!("a\n\u{1b}\u{7f}\u{85}\u{2028}\u{2029}b"), r#""a\n\u001b????b""#.to_owned()),
        ] {
            let mut args = json!({ "job": JOB, "from": from });
            let why = normalized("job_output", &mut args).expect_err("refused");
            assert!(why.ends_with(&format!("(a whole number of bytes, 0 for the start), not `from: {says}`")), "{why}");
        }
    }

    const MEMBER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    const HIVES_ALONE: &str = "`auto_dispatch` belongs at the top level of `item_hold`, not inside `holder` (only Hive or the member can set `auto_dispatch: true`; a worker's `true` is ignored — pass `auto_dispatch: false` at the top level to hold back, or omit it / pass `holder` as a string like `\"rol_...\"`)";

    /// An `item_hold` or `item_file` refused, and left as sent: why.
    fn item_refused(tool: &str, arguments: Value) -> String {
        let mut args = arguments.clone();
        let why = normalized(tool, &mut args).expect_err(&format!("refused: {tool} {arguments}"));
        assert!(why.starts_with(&format!("the arguments of `{tool}`: ")), "{why}");
        assert_eq!(args, arguments, "a refused call is left as sent");
        why
    }

    /// A call of `tool` naming `holder`, with what else it needs.
    fn holding(tool: &str, holder: Value) -> Value {
        if tool == "item_hold" { json!({ "item": ITEM, "holder": holder }) } else { json!({ "title": "t", "holder": holder }) }
    }

    /// A holder of each kind, whole.
    fn holders() -> Vec<Value> {
        vec![
            json!({ "kind": "agent", "role": ROLE }),
            json!({ "kind": "member", "member": MEMBER }),
            json!({ "kind": "outside", "who": "the printer" }),
            json!({ "kind": "system", "name": "ci" }),
            json!({ "kind": "time", "until": 1_900_000_000_000_i64 }),
            json!({ "kind": "none" }),
        ]
    }

    /// The keys `item_hold`, `item_file` and each kind of `holder` are held
    /// to are their schemas': a field added to `ItemHold`, `ItemFile` or
    /// `Holder` fails here until it is added to them too.
    #[test]
    fn item_hold_keys_and_holder_variants_match_schemas() {
        let schemas = schemas();
        let hold = schemas.get("item_hold").expect("item_hold has a schema");
        let own: std::collections::BTreeSet<String> = keys(ITEM_HOLD_KEYS).difference(&keys(ITEM_HOLD_HUB_KEYS)).cloned().collect();
        assert_eq!(keys_of(&[hold], hold), own, "ItemHold's fields");
        for hub in ITEM_HOLD_HUB_KEYS {
            assert!(ITEM_HOLD_KEYS.contains(hub) && !own.contains(*hub), "{hub} is the hub's, no field of ItemHold");
        }
        let (offered, _) = crate::tools::offered(None).into_iter().find(|(tool, _)| tool.name == "item_hold").expect("item_hold is offered");
        let said: std::collections::BTreeSet<String> = offered.input["properties"].as_object().expect("properties").keys().cloned().collect();
        assert_eq!(said, keys(&item_hold_offered()), "a refusal lists what is offered, no more");
        for unoffered in ITEM_HOLD_UNOFFERED {
            assert!(ITEM_HOLD_KEYS.contains(unoffered) && !said.contains(*unoffered), "{unoffered}");
        }

        let file = schemas.get("item_file").expect("item_file has a schema");
        let mut own = keys(ITEM_FILE_KEYS);
        assert!(own.insert("id".to_owned()), "`id` is the record's to mint");
        assert_eq!(keys_of(&[file], file), own, "ItemFile's fields");
        let top: std::collections::BTreeSet<String> = keys(ITEM_FILE_TOP_KEYS).difference(&keys(ITEM_FILE_HUB_KEYS)).cloned().collect();
        assert_eq!(top, own, "ItemFile's fields, at its top");
        for hub in ITEM_FILE_HUB_KEYS {
            assert!(ITEM_FILE_TOP_KEYS.contains(hub) && !own.contains(*hub), "{hub} is the hub's, no field of ItemFile");
        }
        let (offered, _) = crate::tools::offered(None).into_iter().find(|(tool, _)| tool.name == "item_file").expect("item_file is offered");
        let said: std::collections::BTreeSet<String> = offered.input["properties"].as_object().expect("properties").keys().cloned().collect();
        assert_eq!(said, keys(&item_file_offered()), "a refusal lists what is offered, no more");
        for unoffered in ITEM_FILE_UNOFFERED {
            assert!(ITEM_FILE_TOP_KEYS.contains(unoffered) && !said.contains(*unoffered), "{unoffered}");
        }
        for omitted in crate::tools::ITEM_FILE_OMITTED {
            assert!(ITEM_FILE_UNOFFERED.contains(omitted), "{omitted}");
        }

        let known: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = HOLDER_VARIANT_KEYS.iter().map(|(kind, known)| ((*kind).to_owned(), keys(known))).collect();
        assert_eq!(known.len(), HOLDER_VARIANT_KEYS.len(), "each kind once");
        for (tool, root) in [("item_hold", hold), ("item_file", file)] {
            let mut kinds = Vec::new();
            field_of(&[root], root, "holder").into_iter().for_each(|schema| leaves(schema, root, &mut kinds, &mut Vec::new(), 0));
            let variants: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = kinds
                .iter()
                .filter_map(|variant| variant.get("properties")?.as_object())
                .map(|properties| {
                    let kind = properties["kind"].get("const").or_else(|| properties["kind"].pointer("/enum/0")).and_then(Value::as_str).expect("a kind names itself");
                    (kind.to_owned(), properties.keys().cloned().collect())
                })
                .collect();
            assert_eq!(variants, known, "{tool}: Holder's kinds and their fields");
        }
        for key in HOLDER_KEYS_SENT_BESIDE {
            assert!(known.values().any(|known| known.contains(*key)) && !ITEM_HOLD_KEYS.contains(key) && !ITEM_FILE_TOP_KEYS.contains(key), "{key}");
        }
    }

    /// A worker's `auto_dispatch: true` sent in `holder` was dropped, and
    /// the call answered done. It is refused, saying where it goes and whose
    /// it is, with `holder` an object or the JSON text of one.
    #[test]
    fn an_auto_dispatch_sent_in_holder_is_refused_saying_where_it_goes_and_whose_it_is() {
        let holder = json!({ "kind": "agent", "role": ROLE, "auto_dispatch": true });
        let said = format!("the arguments of `item_hold`: {HIVES_ALONE}");
        assert_eq!(item_refused("item_hold", holding("item_hold", holder.clone())), said);
        let unwrapped = read("item_hold", holding("item_hold", json!(holder.to_string())));
        assert_eq!(unwrapped["holder"], holder, "read as the object");
        assert_eq!(item_refused("item_hold", unwrapped), said);
        for value in [json!(false), Value::Null] {
            assert_eq!(item_refused("item_hold", holding("item_hold", json!({ "kind": "none", "auto_dispatch": value }))), said);
        }
        // On `item_file` it is anyone's to say.
        let filed = read("item_file", holding("item_file", json!(holder.to_string())));
        assert_eq!(item_refused("item_file", filed), "the arguments of `item_file`: `auto_dispatch` belongs at the top level of `item_file`, not inside `holder`");
    }

    /// Any other key of the tool's own sent in `holder` is said to go at its
    /// top, all of them at once and in order, before a key nothing reads.
    #[test]
    fn a_tools_own_key_sent_in_holder_is_refused_saying_it_goes_at_the_top() {
        for (tool, top) in [("item_hold", ITEM_HOLD_KEYS), ("item_file", ITEM_FILE_KEYS)] {
            for key in top.iter().filter(|key| !["holder", crate::tools::IDEMPOTENCY_KEY].contains(*key)) {
                for value in [json!(1), Value::Null] {
                    let mut holder = json!({ "kind": "agent", "role": ROLE });
                    holder[*key] = value;
                    let why = item_refused(tool, holding(tool, holder));
                    assert!(why.contains(&format!("`{key}` belongs at the top level of `{tool}`, not inside `holder`")), "{why}");
                    assert_eq!(why.contains("only Hive or the member"), tool == "item_hold" && *key == "auto_dispatch", "{why}");
                }
            }
            // Neither goes at the top: a holder in itself, and a key the
            // tool's schema never says.
            for key in ["holder", crate::tools::IDEMPOTENCY_KEY] {
                let mut holder = json!({ "kind": "none" });
                holder[key] = json!("x");
                assert!(item_refused(tool, holding(tool, holder)).contains(&format!("has no key `{key}`; its keys are `kind` (")), "{tool} {key}");
            }
        }
        let why = item_refused("item_hold", holding("item_hold", json!({ "kind": "agent", "role_id": ROLE, "note": "done", "handoff_post": 7 })));
        assert_eq!(
            why,
            "the arguments of `item_hold`: `handoff_post`, `note` belong at the top level of `item_hold`, not inside `holder`; \
             `holder` of `kind: \"agent\"` has no key `role_id`; its keys are `kind`, `role` (or send `holder` as a string: `rol_…`, `agent`, `none`, `mem_…`, `outside:who`, `time:ms`)"
        );
    }

    /// A key a holder's kind does not have (`role_id`, which left the item
    /// to an agent of any role, or another kind's own) is refused, naming
    /// the ones it does.
    #[test]
    fn a_key_a_holders_kind_does_not_have_is_refused_naming_the_keys_it_does() {
        for tool in ["item_hold", "item_file"] {
            for holder in holders() {
                let kind = holder["kind"].as_str().unwrap();
                let known = HOLDER_VARIANT_KEYS.iter().find(|(name, _)| *name == kind).unwrap().1;
                for (key, value) in [("role_id", json!(ROLE)), ("foo", Value::Null), ("role", json!(ROLE)), ("until", json!(1))] {
                    if known.contains(&key) {
                        continue;
                    }
                    let mut sent = holder.clone();
                    sent[key] = value;
                    let why = item_refused(tool, holding(tool, sent));
                    assert!(why.contains(&format!("`holder` of `kind: \"{kind}\"` has no key `{key}`; its keys are {} (or send `holder` as a string: `rol_…`", listed(known, ", "))), "{why}");
                    assert!(why.ends_with(if kind == "system" { "`time:ms`, `system:<name>`)" } else { "`time:ms`)" }), "its own words, to a `system` alone: {why}");
                }
                let mut sent = holder.clone();
                sent["zeta"] = json!(1);
                sent["alpha"] = json!(2);
                assert!(item_refused(tool, holding(tool, sent)).contains("has no keys `alpha`, `zeta`; its keys are "), "both, in order");
            }
        }
        // A chosen `id` is refused at `item_file`'s top: never sent there.
        assert!(item_refused("item_file", holding("item_file", json!({ "kind": "agent", "id": ROLE }))).contains("has no key `id`"));
    }

    /// Every holder read before is read still, as sent; one with no `kind`,
    /// or none there is, is left for serde to refuse in its own words.
    #[test]
    fn a_holder_that_reads_is_left_as_sent_and_a_wrong_kind_is_serdes_to_refuse() {
        let words = [ROLE, "agent", "none", MEMBER, "outside:the printer", "system:ci", "time:1900000000000"].map(|words| json!(words));
        for (tool, name) in [("item_hold", "item.hold"), ("item_file", "item.file")] {
            for holder in holders().into_iter().chain(words.clone()).chain([json!({ "kind": "agent" }), json!({ "kind": "agent", "role": null })]) {
                let sent = holding(tool, holder);
                let mut args = sent.clone();
                normalized(tool, &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
                assert_eq!(args, sent);
                command(name, args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            }
            for (holder, said) in [(json!({ "role": ROLE, "foo": 1 }), "kind"), (json!({ "kind": "robot", "foo": 1 }), "robot"), (json!({ "kind": 1, "foo": 1 }), ""), (json!([]), "")] {
                let sent = holding(tool, holder);
                let mut args = sent.clone();
                normalized(tool, &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
                assert_eq!(args, sent);
                let why = command(name, args).expect_err("serde refuses it").to_string();
                assert!(why.contains(said), "{why}");
            }
        }
        for sent in [json!({ "title": "t", "holder": null }), json!({ "title": "t" })] {
            let mut args = sent.clone();
            normalized("item_file", &mut args).unwrap();
            assert_eq!(args, sent);
            command("item.file", args).unwrap();
        }
        // Another tool's `holder` is its own.
        normalized("record_rows", &mut json!({ "collection": "items", "holder": { "kind": "none", "foo": 1 } })).unwrap();
    }

    /// A key `item_hold` does not read is refused at its top, even `null`,
    /// one of `holder`'s saying it goes in it; every key it reads passes.
    #[test]
    fn a_key_item_hold_does_not_read_is_refused_naming_the_keys_it_does() {
        let arguments = "its arguments are `item`, `holder`, `note`, `auto_dispatch`, `target`, `handoff`, `handoff_post`";
        for key in ["autoDispatch", "reason", "name", "retention_sources"] {
            for value in [json!("x"), Value::Null] {
                let mut args = holding("item_hold", json!(ROLE));
                args[key] = value;
                assert_eq!(item_refused("item_hold", args), format!("the arguments of `item_hold`: `{key}` is no argument of `item_hold`; {arguments}"));
            }
        }
        for key in ["role", "member", "who", "until"] {
            for value in [json!("x"), Value::Null] {
                let mut args = json!({ "item": ITEM });
                args[key] = value;
                assert_eq!(
                    item_refused("item_hold", args),
                    format!("the arguments of `item_hold`: `{key}` belongs inside `holder` (`holder: {{ kind: ..., {key}: ... }}`, or `holder` as a string like `\"rol_...\"`), not at the top level of `item_hold`")
                );
            }
        }
        // Everything refused at once, the top's first.
        let why = item_refused("item_hold", json!({ "item": ITEM, "kind": "agent", "role": ROLE, "zeta": 1, "alpha": 2, "holder": { "kind": "none", "auto_dispatch": true } }));
        assert_eq!(
            why,
            format!(
                "the arguments of `item_hold`: `kind`, `role` belong inside `holder` (`holder: {{ kind: ..., role: ... }}`, or `holder` as a string like `\"rol_...\"`), not at the top level of `item_hold`; \
                 `alpha`, `zeta` are no arguments of `item_hold`; {arguments}; {HIVES_ALONE}"
            )
        );

        let whole = json!({
            "item": ITEM, "holder": ROLE, "note": "n", "epoch": 3, "auto_dispatch": true, "target": null, "clear_target": true,
            "handoff": null, "handoff_post": 7, "idempotency_key": "retry-1",
        });
        assert_eq!(whole.as_object().unwrap().keys().cloned().collect::<std::collections::BTreeSet<_>>(), keys(ITEM_HOLD_KEYS), "every key it reads");
        let mut args = whole.clone();
        normalized("item_hold", &mut args).expect("every key it reads");
        assert_eq!(args, whole);
    }

    /// The same of `item_file`: a key it does not read (`description`, which
    /// serde dropped as the item was filed without it) is refused at its
    /// top, even `null`; every key it reads passes, offered or not.
    #[test]
    fn a_key_item_file_does_not_read_is_refused_naming_the_keys_it_does() {
        let arguments = "its arguments are `project`, `outcome`, `thread`, `title`, `body`, `holder`, `closes_on`, `waits_on`, `gate`, `things`, `claim`, `max_runs`, `place`, `paths`, `repo`, `auto_dispatch`, `lanes`, `touches`, `target`";
        for key in ["autoDispatch", "description", "name", "item", "note"] {
            for value in [json!("x"), Value::Null] {
                let mut args = holding("item_file", json!(ROLE));
                args[key] = value;
                assert_eq!(item_refused("item_file", args), format!("the arguments of `item_file`: `{key}` is no argument of `item_file`; {arguments}"));
            }
        }
        for key in ["role", "member", "who", "until"] {
            for value in [json!("x"), Value::Null] {
                let mut args = json!({ "title": "t" });
                args[key] = value;
                assert_eq!(
                    item_refused("item_file", args),
                    format!("the arguments of `item_file`: `{key}` belongs inside `holder` (`holder: {{ kind: ..., {key}: ... }}`, or `holder` as a string like `\"rol_...\"`), not at the top level of `item_file`")
                );
            }
        }
        // Everything refused at once, the top's first.
        let why = item_refused("item_file", json!({ "title": "t", "kind": "agent", "role": ROLE, "zeta": 1, "alpha": 2, "holder": { "kind": "none", "auto_dispatch": false, "foo": 1 } }));
        assert_eq!(
            why,
            format!(
                "the arguments of `item_file`: `kind`, `role` belong inside `holder` (`holder: {{ kind: ..., role: ... }}`, or `holder` as a string like `\"rol_...\"`), not at the top level of `item_file`; \
                 `alpha`, `zeta` are no arguments of `item_file`; {arguments}; \
                 `auto_dispatch` belongs at the top level of `item_file`, not inside `holder`; \
                 `holder` of `kind: \"none\"` has no key `foo`; its keys are `kind` (or send `holder` as a string: `rol_…`, `agent`, `none`, `mem_…`, `outside:who`, `time:ms`)"
            )
        );

        let whole: Value = ITEM_FILE_TOP_KEYS.iter().map(|key| ((*key).to_owned(), Value::Null)).collect::<Map<_, _>>().into();
        let mut args = whole.clone();
        normalized("item_file", &mut args).expect("every key it reads");
        assert_eq!(args, whole);
        // One read but not offered passes alone, a chosen `id` for the hub to
        // refuse in its own words.
        for (key, value) in [("id", json!(ITEM)), ("source", json!({ "kind": "member", "member": MEMBER })), ("rank", json!("a")), (crate::tools::IDEMPOTENCY_KEY, json!("retry-1"))] {
            let mut sent = json!({ "title": "t" });
            sent[key] = value;
            let mut args = sent.clone();
            normalized("item_file", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!(args, sent);
        }
    }

    /// An unknown key's name is the caller's own text: every refusal says at
    /// most six, each cut to 32 characters and made plain, as `tool_run`'s
    /// does ([`keys_listed`]), and what a key may have meant is read from it
    /// as sent.
    #[test]
    fn unknown_keys_are_said_at_most_six_each_cut_and_made_plain() {
        let long = "k".repeat(40);
        let beside = |mut sent: Value, keys: &[&str]| {
            keys.iter().for_each(|key| sent[*key] = json!(1));
            sent
        };
        // Each place a key is refused: the call that sends `keys` there, and
        // what is said right after them (one, and more than one).
        type Place<'a> = (&'a str, Box<dyn Fn(&[&str]) -> Value + 'a>, &'a str, &'a str);
        let places: [Place<'_>; 7] = [
            ("item_hold", Box::new(|keys| beside(holding("item_hold", json!(ROLE)), keys)), " is no argument of `item_hold`; ", " are no arguments of `item_hold`; "),
            ("item_file", Box::new(|keys| beside(holding("item_file", json!(ROLE)), keys)), " is no argument of `item_file`; ", " are no arguments of `item_file`; "),
            ("item_hold", Box::new(|keys| holding("item_hold", beside(json!({ "kind": "none" }), keys))), "; its keys are ", "; its keys are "),
            ("item_file", Box::new(|keys| holding("item_file", beside(json!({ "kind": "none" }), keys))), "; its keys are ", "; its keys are "),
            ("job_start", Box::new(|keys| beside(json!({ "command": "make" }), keys)), " is no argument of `job_start`; ", " are no arguments of `job_start`; "),
            ("job_start", Box::new(|keys| json!({ "command": "make", "sandbox": beside(json!({}), keys) })), "; its keys are ", "; its keys are "),
            ("job_start", Box::new(|keys| json!({ "command": "make", "sandbox": { "pull": beside(json!({}), keys) } })), "; its keys are ", "; its keys are "),
        ];
        for (tool, sent, one, many) in &places {
            let refused = |keys: &[&str]| if *tool == "job_start" { job_refused(sent(keys)) } else { item_refused(tool, sent(keys)) };
            let why = refused(&["z1", "z2", "z3", "z4", "z5", "z6"]);
            assert!(why.contains(&format!("`z1`, `z2`, `z3`, `z4`, `z5`, `z6`{many}")), "six, all said: {why}");
            let why = refused(&["z8", "z7", "z6", "z5", "z4", "z3", "z2", "z1"]);
            assert!(why.contains(&format!("`z1`, `z2`, `z3`, `z4`, `z5`, `z6` +2 more{many}")), "{why}");
            assert!(!why.contains("z7") && !why.contains("z8"), "{why}");
            let why = refused(&[&long]);
            assert!(why.contains(&format!("`{}`{one}", "k".repeat(32))), "{why}");
            let why = refused(&["a`b\nc\u{1b}d é"]);
            assert!(why.contains(&format!("`a?b?c?d??`{one}")), "{why}");
            assert!(!why.contains(['\n', '\u{1b}', 'é']), "{why}");
        }
        // Hinted by the whole key, though it is said cut and made plain.
        let sent = format!("timeout`\n{long}");
        let said = format!("`timeout??{}`", "k".repeat(23));
        let why = job_refused(json!({ "command": "make", &sent: 1 }));
        assert!(why.contains(&format!("{said} (for `sandbox.timeout_s`, in seconds, send `sandbox: {{ timeout_s: ... }}`) is no argument")), "{why}");
        let why = job_refused(json!({ "command": "make", "sandbox": { &sent: 1 } }));
        assert!(why.contains(&format!("has no key {said} (did you mean `timeout_s`, in seconds?); ")), "{why}");
        // With nothing to hint, the very words of `keys_listed`.
        let many = ["a", "b", "c", "d", "e", "f", "g", "h`", long.as_str()];
        for keys in [&many[..1], &many[..6], &many[..7], &many[..], &many[7..]] {
            assert_eq!(hinted(keys, |_| None), keys_listed(keys.to_vec()));
        }
    }

    /// A key with a hint is said before those with none, so six that only sort
    /// before it never push it into `+N more`: at `job_start`'s top, in its
    /// `sandbox` and in `sandbox.pull`.
    #[test]
    fn a_hinted_key_is_said_before_the_cap_drops_any() {
        let with = |keys: &[&str]| Value::Object(["a1", "a2", "a3", "a4", "a5", "a6"].iter().chain(keys).map(|key| ((*key).to_owned(), json!(1))).collect());
        let top = |keys: &[&str]| {
            let mut sent = with(keys);
            sent["command"] = json!("make");
            job_refused(sent)
        };
        let sandbox = |keys: &[&str]| job_refused(json!({ "command": "make", "sandbox": with(keys) }));
        let pull = |keys: &[&str]| job_refused(json!({ "command": "make", "sandbox": { "pull": with(keys) } }));

        for (key, meant) in [("timeout", "timeout_s"), ("ttl", "ttl_s")] {
            let why = top(&[key]);
            let said = format!("`{key}` (for `sandbox.{meant}`, in seconds, send `sandbox: {{ {meant}: ... }}`), `a1`, `a2`, `a3`, `a4`, `a5` +1 more are no arguments of `job_start`; ");
            assert!(why.contains(&said), "{why}");
            let why = sandbox(&[key]);
            assert!(why.contains(&format!("`sandbox` has no keys `{key}` (did you mean `{meant}`, in seconds?), `a1`, `a2`, `a3`, `a4`, `a5` +1 more; its keys are ")), "{why}");
        }
        let why = pull(&["path"]);
        assert!(why.ends_with("`sandbox.pull` has no keys `path` (did you mean `paths`?), `a1`, `a2`, `a3`, `a4`, `a5` +1 more; its keys are `paths`, `to`"), "{why}");

        // More than one keep their order among themselves, before the rest.
        let why = sandbox(&["ttl", "snapshot", "timeout"]);
        assert!(
            why.contains(
                "`sandbox` has no keys `snapshot` (did you mean `snapshots`?), `timeout` (did you mean `timeout_s`, in seconds?), `ttl` (did you mean `ttl_s`, in seconds?), `a1`, `a2`, `a3` +3 more; "
            ),
            "{why}"
        );
        // More than six with a hint are held to the cap too.
        let hints = ["ttl_1", "ttl_2", "ttl_3", "ttl_4", "ttl_5", "ttl_6", "ttl_7", "ttl_8"];
        let said = hints[..6].iter().map(|key| format!("`{key}` (did you mean `ttl_s`, in seconds?)")).collect::<Vec<_>>().join(", ");
        let why = sandbox(&hints);
        assert!(why.contains(&format!("`sandbox` has no keys {said} +8 more; ")), "{why}");
    }

    /// A `thread_register` refused for want of its `short_desc` says what it
    /// did not read as every other refusal does: at most six, each cut to 32
    /// characters and made plain, the field's other names before the rest.
    #[test]
    fn a_registrations_unread_keys_are_said_at_most_six_each_cut_and_made_plain() {
        let refused = |keys: &[&str]| {
            let mut args = json!({ "title": "t", "short_desc": "" });
            keys.iter().for_each(|key| args[*key] = json!("src/a.rs"));
            normalized("thread_register", &mut args).expect_err("something is not read")
        };
        let said = |named: &str| format!("the arguments of `thread_register`: missing field `short_desc`: {named} not read: say what the thread is doing as `short_desc`, and its files as `focus_paths`");

        // Six are all said, and any past them counted: sorted, whatever the
        // order sent.
        assert_eq!(refused(&["a6", "a5", "a4", "a3", "a2", "a1"]), said("`a1`, `a2`, `a3`, `a4`, `a5`, `a6` are"));
        assert_eq!(refused(&["a8", "a7", "a6", "a5", "a4", "a3", "a2", "a1"]), said("`a1`, `a2`, `a3`, `a4`, `a5`, `a6` +2 more are"));
        // Its other names stay ahead of keys that sort before them, in
        // their own order.
        assert_eq!(refused(&["a1", "a2", "a3", "a4", "a5", "a6", "summary"]), said("`summary`, `a1`, `a2`, `a3`, `a4`, `a5` +1 more are"));
        assert_eq!(refused(&["a1", "a2", "a3", "a4", "a5", "a6", "focus", "summary", "description"]), said("`description`, `summary`, `focus`, `a1`, `a2`, `a3` +3 more are"));
        assert_eq!(refused(&[&"k".repeat(40)]), said(&format!("`{}` is", "k".repeat(32))));
        assert_eq!(refused(&["a`b\nc\u{1b}d é"]), said("`a?b?c?d??` is"));
    }

    /// A `job_output` with a `wait` (a number, `0`, `null` or a string; its
    /// job sent as `job`, `id` or `job_id`) is refused saying a job's end
    /// wakes its thread, before its `from: 0` is read or counted. Without
    /// one it reads as before, and a tool that takes a `wait` keeps it.
    #[test]
    fn a_job_output_wait_is_refused_saying_a_jobs_end_wakes_its_thread() {
        let said = "the arguments of `job_output`: `wait` is no argument of `job_output`; a job's end wakes its thread, and `job_output` reads kept output immediately (pass `job`, and optionally `after`, `max_bytes`, `from`, `grep`, `regex`, `case_sensitive`)";
        for name in ["job", "id", "job_id"] {
            for wait in [json!(30), json!(0), Value::Null, json!("30s")] {
                let mut args = json!({ "wait": wait });
                args[name] = json!(JOB);
                assert_eq!(normalized("job_output", &mut args), Err(said.to_owned()), "{name}, wait {wait}");
            }
        }
        // The count is the whole process's, and tests beside this one add a
        // few to it: far fewer than the calls refused here.
        const CALLS: u64 = 1_000;
        let sent = json!({ "job": JOB, "from": 0, "wait": 30 });
        let before = job_output_from_zero_hits();
        for _ in 0..CALLS {
            let mut args = sent.clone();
            assert_eq!(normalized("job_output", &mut args), Err(said.to_owned()));
            assert_eq!(args, sent, "left as sent");
        }
        assert!(job_output_from_zero_hits() - before < CALLS, "a refused call's `from: 0` is not counted");

        for (tool, sent) in [
            ("job_output", json!({ "job": JOB })),
            ("job_output", json!({ "job": JOB, "after": 4096, "max_bytes": 1024, "from": "head", "grep": "wait", "regex": true, "case_sensitive": false })),
            ("board_read", json!({ "thread": 10758, "after": 10758, "wait": 30 })),
            ("thread_ask_peer", json!({ "to": "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV", "question": "Done?", "blocking": true, "wait": 30 })),
        ] {
            let mut args = sent.clone();
            normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {sent}: {why}"));
            assert_eq!(args, sent, "{tool}");
        }
    }

    /// Hill-Climb Wave 33A: `tool`'s arguments with its filter labels `labels`.
    fn filtering(tool: &str, labels: &Value) -> Value {
        if tool == "board_watch" { json!({ "scope": "ops/deploys", "filter": { "labels": labels } }) } else { json!({ "labels": labels }) }
    }

    /// Hill-Climb Wave 33A: a board read's filter `labels` sent as an object
    /// are the list of `"key=value"` they mean, sorted by key, on each tool
    /// that filters by them, and the record reads them.
    #[test]
    fn wave_33a_filter_labels_sent_as_an_object_are_the_list() {
        for (sent, read) in [
            (json!({ "channel": "ops/deploys", "labels": { "lane": "C", "status": "ready" } }), json!({ "channel": "ops/deploys", "labels": ["lane=C", "status=ready"] })),
            (json!({ "all": true, "labels": { "status": "ready|blocked" } }), json!({ "all": true, "labels": ["status=ready|blocked"] })),
            // Both at once: never a read of more than the channel named.
            (json!({ "board": "ops/deploys", "labels": { "lane": "C", "status": "ready" } }), json!({ "channel": "ops/deploys", "labels": ["lane=C", "status=ready"] })),
        ] {
            let mut args = sent.clone();
            normalized("board_read", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!(args, read, "{sent}");
            let asked: pill_proto::board::BoardReadArgs = from_args(args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!((asked.channel.as_deref(), json!(asked.filter.labels)), (read["channel"].as_str(), read["labels"].clone()), "{sent}");
        }
        for (tool, _) in LABEL_FILTER_TOOLS {
            for (labels, list) in [
                (json!({ "status": "ready", "lane": "a|b", "area": "x=y" }), json!(["area=x=y", "lane=a|b", "status=ready"])),
                (json!({ "area": "x=y", "lane": "a|b", "status": "ready" }), json!(["area=x=y", "lane=a|b", "status=ready"])),
                (json!({}), json!([])),
            ] {
                let mut args = filtering(tool, &labels);
                normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {labels}: {why}"));
                assert_eq!(args, filtering(tool, &list), "{tool} {labels}");
            }
            // A list, `null`, no labels at all, or what serde refuses: as sent.
            for labels in [json!(["a=b"]), json!(["b", "a=c"]), Value::Null, json!("status=ready"), json!(3)] {
                let sent = filtering(tool, &labels);
                let mut args = sent.clone();
                normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool} {labels}: {why}"));
                assert_eq!(args.to_string(), sent.to_string(), "{tool}");
            }
            let mut args = json!({});
            normalized(tool, &mut args).unwrap();
            assert_eq!(args, json!({}), "{tool}");
        }
        // The record reads each as its filter.
        let mut tasks = json!({ "labels": { "status": "ready" } });
        normalized("board_tasks", &mut tasks).unwrap();
        let tasks: pill_proto::board::BoardTasksArgs = from_args(tasks).expect("a read of tasks");
        assert_eq!(tasks.labels, ["status=ready"]);
        let mut claim = json!({ "ready": "ops/deploys", "labels": { "status": "ready" } });
        normalized("board_task_claim", &mut claim).unwrap();
        let claim: pill_proto::board::BoardTaskClaim = from_args(claim).expect("a claim");
        assert_eq!(claim.labels, ["status=ready"]);
        // A watch's `filter` sent as a string is read first, as the hub does.
        let mut watch = read("board_watch", json!({ "scope": "ops/deploys", "filter": "{\"labels\":{\"status\":\"ready\"}}" }));
        normalized("board_watch", &mut watch).unwrap();
        let Ok(Command::BoardWatch(watch)) = command("board.watch", watch.clone()) else { panic!("a watch: {watch}") };
        assert_eq!(watch.filter.labels, ["status=ready"]);
        // A watch's filters are in its `filter` alone; one that is no object
        // is serde's to refuse.
        for sent in [json!({ "labels": { "status": "ready" } }), json!({ "filter": null }), json!({ "filter": ["status=ready"] })] {
            let mut args = sent.clone();
            normalized("board_watch", &mut args).unwrap();
            assert_eq!(args, sent);
        }
    }

    /// Hill-Climb Wave 33A: a message's own `labels` are an object, and stay
    /// one, and no other tool's are touched.
    #[test]
    fn wave_33a_labels_that_are_no_filter_stay_an_object() {
        for tool in ["board_post", "board_reply", "board_schedule", "board_task_create"] {
            let sent = json!({ "thread": 7, "body": "Hi", "labels": { "status": "ready", "n": 3 } });
            let mut args = sent.clone();
            normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool}: {why}"));
            assert_eq!(args, sent, "{tool}");
        }
    }

    /// Hill-Climb Wave 33A: a filter label that says no value, or is none,
    /// refuses the call in one line, naming it by its path and showing the
    /// list; the first by key, and nothing is read.
    #[test]
    fn wave_33a_a_filter_label_that_is_none_is_refused_naming_it() {
        const EMPTY: &str = "is empty; use \"status\" in the list to match any value";
        const KEY: &str = "a label key is lowercase, starts with a letter and is at most 64 characters";
        for (tool, inside) in LABEL_FILTER_TOOLS {
            let path = inside.map_or("labels".to_owned(), |field| format!("{field}.labels"));
            for (labels, key, says) in [
                (json!({ "status": "" }), "status", EMPTY),
                (json!({ "status": "   " }), "status", EMPTY),
                (json!({ "status": "|" }), "status", EMPTY),
                (json!({ "status": " | " }), "status", EMPTY),
                (json!({ "status": null }), "status", "must be a string, got null"),
                (json!({ "status": true }), "status", "must be a string, got boolean"),
                (json!({ "status": 42 }), "status", "must be a string, got number"),
                (json!({ "status": ["a", "b"] }), "status", "must be a string, got array"),
                (json!({ "status": { "nested": "x" } }), "status", "must be a string, got object"),
                (json!({ "BadKey": "x" }), "BadKey", KEY),
                (json!({ "a=b": "x" }), "a=b", KEY),
                (json!({ "status": "a\nb" }), "status", "a label value holds no control characters"),
                (json!({ "status": "ok|a\u{7}b" }), "status", "a label value holds no control characters"),
                (json!({ "status": "x".repeat(257) }), "status", "a label value is at most 256 bytes"),
                // The first by key, whatever order they came in.
                (json!({ "zeta": 1, "status": "", "area": "ok" }), "status", EMPTY),
                (json!({ "area": "ok", "status": "", "zeta": 1 }), "status", EMPTY),
            ] {
                let sent = filtering(tool, &labels);
                let mut args = sent.clone();
                let why = normalized(tool, &mut args).expect_err(&format!("{tool} {labels}"));
                assert!(why.starts_with(&format!("the arguments of `{tool}`: `{path}.{key}`: {says}")), "{labels}: {why}");
                assert!(why.ends_with(". Filter labels are a list such as [\"status=ready\", \"lane=a|b\", \"blocked\"]"), "{labels}: {why}");
                assert_eq!(why.lines().count(), 1, "{why}");
                assert_eq!(args, sent, "{tool} {labels}: nothing read");
            }
            // A key is the caller's text: said cut, and plain.
            let mut args = filtering(tool, &json!({ format!("a\n`{}", "x".repeat(5_000)): "v" }));
            let why = normalized(tool, &mut args).expect_err("no key");
            assert!(why.contains(&format!("`{path}.a\\n?xxx")) && why.len() < 500 && why.lines().count() == 1, "{why}");
        }
    }

    /// A `board_read` refused: why.
    fn board_read_refused(arguments: Value) -> String {
        let why = normalized("board_read", &mut arguments.clone()).expect_err(&format!("refused: {arguments}"));
        assert!(why.starts_with("the arguments of `board_read`: `board_read` has no `"), "{why}");
        assert_eq!(why.lines().count(), 1, "{why}");
        why
    }

    /// Hill-Climb Wave 33A: the keys `board_read` is held to are its
    /// schema's: a field added to `BoardReadArgs` or `BoardFilter`, or one
    /// offered or no longer, fails here until it is said there too.
    #[test]
    fn board_read_keys_are_its_schemas() {
        let all = keys(BOARD_READ_KEYS);
        let own: std::collections::BTreeSet<String> = all.difference(&keys(BOARD_READ_HUB_KEYS)).cloned().collect();
        let (fields, _) = pill_proto::reads::schema_keys::<pill_proto::board::BoardReadArgs>();
        assert_eq!(fields.into_iter().collect::<std::collections::BTreeSet<String>>(), own, "BoardReadArgs' fields");
        // What a project's threads are shown, its Hive's and its workers'.
        for caller in [crate::tools::AssistantCaller::Hive, crate::tools::AssistantCaller::Worker { drafts_outward: false }] {
            let reads = crate::tools::read_tools(None).into_iter().map(|(tool, _)| tool).collect();
            let shown = crate::tools::held_to(reads, &caller).into_iter().find(|tool| tool.name == "board_read").expect("board_read is offered");
            let said: std::collections::BTreeSet<String> = shown.input["properties"].as_object().expect("properties").keys().cloned().collect();
            assert!(said.is_subset(&all), "{caller:?}: {said:?}");
            assert_eq!(all.difference(&said).cloned().collect::<std::collections::BTreeSet<String>>(), keys(BOARD_READ_UNOFFERED), "{caller:?}");
            assert_eq!(said, keys(&board_read_offered()), "{caller:?}: a refusal names what the thread is offered, no more");
        }
    }

    /// Hill-Climb Wave 33A: every field there is passes, and the record
    /// reads each.
    #[test]
    fn wave_33a_board_read_takes_every_key_it_has() {
        let sent = json!({
            "project": "prj_01M9EP1RB5S2JDN5RBGCR35HKM", "channel": "ops/deploys", "thread": 7, "threads": [7, 8], "all": false, "by": ["workhorse-4f"], "labels": ["status=ready"], "text": "x", "re": 100, "mentions": "me",
            "after": 1, "before": 9, "limit": 5, "wait": 0, "notices": true, "view": "full", "fields": ["seq"], "latest_only": true, "idempotency_key": "k1",
        });
        assert_eq!(keys_sent(&sent), keys(BOARD_READ_KEYS));
        let mut args = sent.clone();
        normalized("board_read", &mut args).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(args, sent, "left as sent");
        let asked: pill_proto::board::BoardReadArgs = from_args(args).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!((asked.channel.as_deref(), asked.thread, asked.filter.re, asked.limit, asked.latest_only), (Some("ops/deploys"), Some(7), Some(100), Some(5), true));
        // `re` is a filter here, never another name for `thread`.
        let mut args = json!({ "re": 100 });
        normalized("board_read", &mut args).unwrap();
        let asked: pill_proto::board::BoardReadArgs = from_args(args).unwrap();
        assert_eq!((asked.filter.re, asked.thread), (Some(100), None));
    }

    fn keys_sent(sent: &Value) -> std::collections::BTreeSet<String> {
        sent.as_object().expect("an object").keys().cloned().collect()
    }

    /// Hill-Climb Wave 33A: each key a model sent `board_read` that it does
    /// not have is read as the field it names, or refused saying what to
    /// send: never dropped.
    #[test]
    fn wave_33a_a_key_board_read_does_not_have_is_read_or_refused() {
        for (sent, read) in [
            (json!({ "board": "ops/deploys" }), json!({ "channel": "ops/deploys" })),
            (json!({ "seq": 42 }), json!({ "thread": 42 })),
            (json!({ "seq": "42" }), json!({ "thread": 42 })),
            (json!({ "post": 42 }), json!({ "thread": 42 })),
            (json!({ "root": 42, "thread": null }), json!({ "thread": 42 })),
            (json!({ "board": "ops/deploys", "root": "42" }), json!({ "channel": "ops/deploys", "thread": 42 })),
        ] {
            let mut args = sent.clone();
            normalized("board_read", &mut args).unwrap_or_else(|why| panic!("{sent}: {why}"));
            assert_eq!(args, read, "{sent}");
            from_args::<pill_proto::board::BoardReadArgs>(args).unwrap_or_else(|why| panic!("{sent}: {why}"));
        }
        for (key, hint) in [
            ("label", "use `labels` (list such as `[\"status=ready\"]`)"),
            ("board_channel", "use `channel`"),
            ("path", "use `channel`"),
            ("since_seq", "use `after`"),
            ("filter", "filters are top-level: `labels`, `by`, `text`, `re`, `mentions`"),
            ("where", "filters are top-level: `labels`, `by`, `text`, `re`, `mentions`"),
            ("scope", "use `channel`, `thread` or `all`"),
            ("shape", "use `view` or `fields`"),
            ("roots_only", "reading a `channel` already returns one summary per thread (there is no `roots_only` field)"),
        ] {
            for value in [json!("x"), json!(true), Value::Null] {
                let why = board_read_refused(json!({ "channel": "ops/deploys", key: value }));
                assert_eq!(why, format!("the arguments of `board_read`: `board_read` has no `{key}`: `{key}`: {hint}"));
            }
        }
        // Any other: the keys there are, never a guess.
        for key in ["bogus", "chanel", "parent"] {
            assert_eq!(
                board_read_refused(json!({ key: 1 })),
                format!("the arguments of `board_read`: `board_read` has no `{key}`: its arguments are `channel`, `thread`, `threads`, `all`, `by`, `labels`, `text`, `re`, `mentions`, `after`, `before`, `limit`, `wait`, `notices`, `view`, `fields`, `latest_only`")
            );
        }
    }

    /// Hill-Climb Wave 33A: another name beside its field or another, or for
    /// what the field does not take, is refused, never dropped or guessed.
    #[test]
    fn wave_33a_a_board_read_synonym_left_unread_is_refused() {
        for (sent, says) in [
            (json!({ "board": "a", "channel": "b" }), "`board_read` has no `board`: `board`: `channel` is already set"),
            (json!({ "seq": 1, "thread": 2 }), "`board_read` has no `seq`: `seq`: `thread` is already set"),
            (json!({ "post": 1, "thread": 2 }), "`board_read` has no `post`: `post`: `thread` is already set"),
            (json!({ "root": 1, "thread": 2 }), "`board_read` has no `root`: `root`: `thread` is already set"),
            (json!({ "seq": 10, "post": 20 }), "`board_read` has no `post`, `seq`: `post`: use `thread` (integer seq); `seq`: use `thread` (integer seq)"),
            (json!({ "board": 123 }), "`board_read` has no `board`: `board`: use `channel` (string)"),
            (json!({ "board": null }), "`board_read` has no `board`: `board`: use `channel` (string)"),
            (json!({ "seq": true }), "`board_read` has no `seq`: `seq`: use `thread` (integer seq)"),
        ] {
            assert_eq!(board_read_refused(sent.clone()), format!("the arguments of `board_read`: {says}"), "{sent}");
        }
    }

    /// Hill-Climb Wave 33A: one refusal says every key refused, in order,
    /// before the labels and the thread are looked at; the names are cut and
    /// made plain, and no hint is lost to how many there are. Another board
    /// tool's keys are its own.
    #[test]
    fn wave_33a_board_read_refuses_every_unknown_key_at_once_and_first() {
        let why = board_read_refused(json!({ "where": {}, "bogus": 1, "label": "x", "channel": "a/b" }));
        assert!(why.contains("has no `bogus`, `label`, `where`: `label`: use `labels` (list such as `[\"status=ready\"]`); `where`: filters are top-level: `labels`, `by`, `text`, `re`, `mentions`; its arguments are `channel`, "), "{why}");
        // Unknown key, then the labels, then the thread.
        let why = board_read_refused(json!({ "scope": "ops/", "labels": { "bad": 42 }, "thread": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0" }));
        assert!(why.contains("`scope`: use `channel`, `thread` or `all`") && !why.contains("labels.bad"), "{why}");
        let why = normalized("board_read", &mut json!({ "labels": { "bad": 42 }, "thread": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0" })).expect_err("bad labels");
        assert!(why.starts_with("the arguments of `board_read`: `labels.bad`: must be a string, got number"), "{why}");
        let why = normalized("board_read", &mut json!({ "labels": { "ok": "42" }, "seq": "thr_01M9RGWQCG2B5RVPQDZ15TP7M0" })).expect_err("a conversation's id");
        assert!(why.starts_with("the arguments of `board_read`: `thread` expects a board post number"), "{why}");
        // Many, and long ones that would end the backticks or the line.
        let mut many: Map<String, Value> = (0..1_000).map(|n| (format!("a{n}`\n{}", "x".repeat(1_000)), json!(1))).collect();
        many.insert("where".to_owned(), json!({}));
        let why = board_read_refused(Value::Object(many));
        assert!(why.contains(" +995 more: `where`: filters are top-level") && why.len() < 1_000, "{why}");

        let sent = json!({ "scope": "ops/", "bogus": 1, "board": "a" });
        for tool in ["board_tasks", "board_watch", "board_task_claim", "board_search"] {
            let mut args = sent.clone();
            normalized(tool, &mut args).unwrap_or_else(|why| panic!("{tool}: {why}"));
            assert_eq!(args, sent, "{tool}");
        }
    }
}
