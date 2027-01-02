//! docs/plugins/pill-plugin.schema.json, checked as a JSON Schema and used:
//! it is Draft 2020-12 with all four kinds, the integration taxonomy is the
//! locked one, triggers are outbound only, the legacy webhook fields are
//! marked deprecated, every package under plugins/ and every manifest
//! example in the guides validates against it, each thing it forbids is
//! refused by exactly the rule meant to refuse it, the guides' relative
//! links resolve, and the template's icon is a small, plain SVG. The channel
//! brief's slice of it (`pill_plugin::brief::channel_schema`) is a small
//! schema of its own that every outbound channel validates against and that
//! refuses webhooks and the other kinds.
//!
//! The workspace has no JSON Schema crate, so this file carries a small
//! validator for the subset of Draft 2020-12 the schema uses. It refuses
//! any keyword it does not know and any keyword value of the wrong shape,
//! so the schema cannot quietly outgrow what is checked here. Its patterns
//! run on Rust's regex engine, not ECMA-262's: an ajv or python-jsonschema
//! check of the same schema stays the cross-check.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use pill_plugin::integration::{IntegrationManifest, PlaceCapabilities, PROVIDER_INSTEAD_SAYS_MOST, SANDBOX_CREATE};
use regex::Regex;
use serde_json::{json, Value};

fn pill_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

fn schema() -> Value {
    read_json(&pill_dir().join("docs/plugins/pill-plugin.schema.json"))
}

const GUIDES: [&str; 3] = ["docs/plugins/integration.md", "docs/plugins/place.md", "docs/plugins/channel.md"];
const TYPES: [&str; 7] = ["object", "array", "string", "boolean", "null", "number", "integer"];

/// One thing wrong with an instance: where (a JSON pointer, `""` for the
/// whole), the keyword that refused it, and why.
#[derive(Clone, Debug)]
struct Wrong {
    at: String,
    keyword: String,
    why: String,
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} {}: {}", self.at, self.keyword, self.why)
    }
}

struct Validator<'a> {
    root: &'a Value,
}

fn is_schema(value: &Value) -> bool {
    value.is_object() || value.is_boolean()
}

impl<'a> Validator<'a> {
    fn new(root: &'a Value) -> Self {
        Self { root }
    }

    fn resolve(&self, reference: &str) -> &'a Value {
        let pointer = reference.strip_prefix('#').unwrap_or_else(|| panic!("only local references are used: {reference}"));
        self.root.pointer(pointer).unwrap_or_else(|| panic!("{reference} names nothing"))
    }

    /// Every keyword anywhere in the schema is one this file applies or an
    /// annotation, its value has the shape Draft 2020-12 gives it, and every
    /// `$ref` resolves.
    fn audit(&self, schema: &Value, at: &str) {
        let object = match schema {
            Value::Bool(_) => return,
            Value::Object(object) => object,
            other => panic!("{at}: a schema is an object or a boolean, not {other}"),
        };
        let schemas = |value: &Value, here: &str| {
            let map = value.as_object().unwrap_or_else(|| panic!("{here}: not an object of schemas"));
            for (name, inner) in map {
                assert!(is_schema(inner), "{here}/{name}: not a schema");
                self.audit(inner, &format!("{here}/{name}"));
            }
        };
        let count = |value: &Value, here: &str| assert!(value.is_u64(), "{here}: not a non-negative integer: {value}");
        let text = |value: &Value, here: &str| assert!(value.is_string(), "{here}: not a string: {value}");
        for (key, value) in object {
            let here = format!("{at}/{key}");
            match key.as_str() {
                "$ref" => {
                    let target = value.as_str().unwrap_or_else(|| panic!("{here}: not a string"));
                    assert!(target.starts_with("#/"), "{here}: not a local reference");
                    assert!(is_schema(self.resolve(target)), "{here}: names no schema");
                }
                "type" => {
                    let kinds: Vec<&Value> = match value {
                        Value::Array(many) => many.iter().collect(),
                        one => vec![one],
                    };
                    assert!(!kinds.is_empty(), "{here}: no type");
                    let names: Vec<&str> = kinds.iter().map(|kind| kind.as_str().filter(|kind| TYPES.contains(kind)).unwrap_or_else(|| panic!("{here}: {kind} is not a JSON type"))).collect();
                    assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len(), "{here}: a type twice");
                }
                "enum" => assert!(value.as_array().is_some_and(|all| !all.is_empty()), "{here}: not a non-empty list"),
                "required" => {
                    let names = value.as_array().unwrap_or_else(|| panic!("{here}: not a list"));
                    let names: Vec<&str> = names.iter().map(|name| name.as_str().unwrap_or_else(|| panic!("{here}: {name} is not a name"))).collect();
                    assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len(), "{here}: a name twice");
                }
                "properties" | "$defs" => schemas(value, &here),
                "patternProperties" => {
                    schemas(value, &here);
                    for pattern in value.as_object().unwrap().keys() {
                        Regex::new(pattern).unwrap_or_else(|err| panic!("{here}: {err}"));
                    }
                }
                "items" | "additionalProperties" | "propertyNames" | "contains" | "not" | "if" | "then" | "else" => {
                    assert!(is_schema(value), "{here}: not a schema");
                    self.audit(value, &here);
                }
                "allOf" | "anyOf" | "oneOf" => {
                    let all = value.as_array().unwrap_or_else(|| panic!("{here}: not a list"));
                    assert!(!all.is_empty(), "{here}: empty");
                    for (n, inner) in all.iter().enumerate() {
                        assert!(is_schema(inner), "{here}/{n}: not a schema");
                        self.audit(inner, &format!("{here}/{n}"));
                    }
                }
                "minProperties" | "maxProperties" | "minItems" | "maxItems" | "minContains" | "maxContains" | "minLength" | "maxLength" => count(value, &here),
                "minimum" | "maximum" => assert!(value.is_number(), "{here}: not a number"),
                "uniqueItems" | "deprecated" => assert!(value.is_boolean(), "{here}: not true or false"),
                "pattern" => {
                    let pattern = value.as_str().unwrap_or_else(|| panic!("{here}: not a string"));
                    Regex::new(pattern).unwrap_or_else(|err| panic!("{here}: {err}"));
                }
                "$schema" | "$id" | "$comment" | "title" | "description" => text(value, &here),
                "examples" => assert!(value.is_array(), "{here}: not a list"),
                "const" | "default" => {}
                key => panic!("{here}: `{key}` is not a keyword this validator applies"),
            }
        }
        if object.contains_key("then") || object.contains_key("else") {
            assert!(object.contains_key("if"), "{at}: then or else with no if");
        }
    }

    fn validate(&self, instance: &Value) -> Vec<Wrong> {
        let mut wrong = Vec::new();
        self.check(self.root, instance, "", &mut wrong);
        wrong
    }

    fn passes(&self, schema: &Value, instance: &Value, at: &str) -> bool {
        let mut wrong = Vec::new();
        self.check(schema, instance, at, &mut wrong);
        wrong.is_empty()
    }

    fn check(&self, schema: &Value, instance: &Value, at: &str, wrong: &mut Vec<Wrong>) {
        let mut say = |keyword: &str, why: String| wrong.push(Wrong { at: at.to_owned(), keyword: keyword.to_owned(), why });
        let object = match schema {
            Value::Bool(true) => return,
            Value::Bool(false) => return say("false", "not allowed here".into()),
            Value::Object(object) => object,
            other => panic!("{at}: a schema is an object or a boolean, not {other}"),
        };
        if let Some(kind) = object.get("type") {
            let kinds: Vec<&str> = match kind {
                Value::Array(many) => many.iter().map(|k| k.as_str().unwrap()).collect(),
                one => vec![one.as_str().unwrap()],
            };
            if !kinds.iter().any(|kind| is_type(instance, kind)) {
                say("type", format!("{instance} is not {kinds:?}"));
            }
        }
        if let Some(options) = object.get("enum").and_then(Value::as_array) {
            if !options.contains(instance) {
                say("enum", format!("{instance} is not one of {}", Value::Array(options.clone())));
            }
        }
        if let Some(only) = object.get("const") {
            if only != instance {
                say("const", format!("{instance} is not {only}"));
            }
        }
        if let Value::Object(fields) = instance {
            if let Some(required) = object.get("required").and_then(Value::as_array) {
                for name in required.iter().filter_map(Value::as_str) {
                    if !fields.contains_key(name) {
                        say("required", format!("`{name}` is required"));
                    }
                }
            }
            if let Some(least) = object.get("minProperties").and_then(Value::as_u64) {
                if (fields.len() as u64) < least {
                    say("minProperties", format!("fewer than {least} fields"));
                }
            }
            if let Some(most) = object.get("maxProperties").and_then(Value::as_u64) {
                if fields.len() as u64 > most {
                    say("maxProperties", format!("more than {most} fields"));
                }
            }
        }
        if let Value::Array(items) = instance {
            if let Some(least) = object.get("minItems").and_then(Value::as_u64) {
                if (items.len() as u64) < least {
                    say("minItems", format!("fewer than {least} items"));
                }
            }
            if let Some(most) = object.get("maxItems").and_then(Value::as_u64) {
                if items.len() as u64 > most {
                    say("maxItems", format!("more than {most} items"));
                }
            }
            if object.get("uniqueItems") == Some(&Value::Bool(true)) {
                for (n, item) in items.iter().enumerate() {
                    if items[..n].contains(item) {
                        say("uniqueItems", format!("{item} is listed twice"));
                    }
                }
            }
        }
        if let Value::String(text) = instance {
            let chars = text.chars().count() as u64;
            if object.get("minLength").and_then(Value::as_u64).is_some_and(|least| chars < least) {
                say("minLength", format!("{text:?} is too short"));
            }
            if object.get("maxLength").and_then(Value::as_u64).is_some_and(|most| chars > most) {
                say("maxLength", format!("{text:?} is longer than {}", object["maxLength"]));
            }
            if let Some(pattern) = object.get("pattern").and_then(Value::as_str) {
                if !Regex::new(pattern).unwrap().is_match(text) {
                    say("pattern", format!("{text:?} does not match {pattern}"));
                }
            }
        }
        if let Some(number) = instance.as_f64() {
            if object.get("minimum").and_then(Value::as_f64).is_some_and(|least| number < least) {
                say("minimum", format!("{number} is below {}", object["minimum"]));
            }
            if object.get("maximum").and_then(Value::as_f64).is_some_and(|most| number > most) {
                say("maximum", format!("{number} is above {}", object["maximum"]));
            }
        }
        if let Some(any) = object.get("anyOf").and_then(Value::as_array) {
            if !any.iter().any(|inner| self.passes(inner, instance, at)) {
                say("anyOf", "matches none of anyOf".into());
            }
        }
        if let Some(one) = object.get("oneOf").and_then(Value::as_array) {
            let matched = one.iter().filter(|inner| self.passes(inner, instance, at)).count();
            if matched != 1 {
                say("oneOf", format!("matches {matched} of oneOf, not exactly one"));
            }
        }
        if let Some(not) = object.get("not") {
            if self.passes(not, instance, at) {
                say("not", format!("{instance} matches what `not` forbids"));
            }
        }
        if let (Value::Array(items), Some(wanted)) = (instance, object.get("contains")) {
            let held = items.iter().filter(|item| self.passes(wanted, item, at)).count() as u64;
            let least = object.get("minContains").and_then(Value::as_u64).unwrap_or(1);
            if held < least {
                say("contains", format!("{held} items match {wanted}, fewer than {least}"));
            }
            if let Some(most) = object.get("maxContains").and_then(Value::as_u64) {
                if held > most {
                    say("maxContains", format!("{held} items match {wanted}, more than {most}"));
                }
            }
        }
        // The keywords that look inside, below: each reports at its own place.
        if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
            self.check(self.resolve(reference), instance, at, wrong);
        }
        if let Value::Object(fields) = instance {
            let declared = object.get("properties").and_then(Value::as_object);
            let patterns: Vec<(Regex, &Value)> =
                object.get("patternProperties").and_then(Value::as_object).map(|all| all.iter().map(|(p, s)| (Regex::new(p).unwrap(), s)).collect()).unwrap_or_default();
            for (name, value) in fields {
                let here = format!("{at}/{name}");
                if let Some(names) = object.get("propertyNames") {
                    if !self.passes(names, &Value::String(name.clone()), &here) {
                        wrong.push(Wrong { at: here.clone(), keyword: "propertyNames".into(), why: format!("{name:?} is not a field this takes") });
                    }
                }
                let mut matched = false;
                if let Some(inner) = declared.and_then(|declared| declared.get(name)) {
                    matched = true;
                    self.check(inner, value, &here, wrong);
                }
                for (pattern, inner) in &patterns {
                    if pattern.is_match(name) {
                        matched = true;
                        self.check(inner, value, &here, wrong);
                    }
                }
                if !matched {
                    if let Some(extra) = object.get("additionalProperties") {
                        self.check(extra, value, &here, wrong);
                    }
                }
            }
        }
        if let (Value::Array(items), Some(each)) = (instance, object.get("items")) {
            for (n, item) in items.iter().enumerate() {
                self.check(each, item, &format!("{at}/{n}"), wrong);
            }
        }
        if let Some(all) = object.get("allOf").and_then(Value::as_array) {
            for inner in all {
                self.check(inner, instance, at, wrong);
            }
        }
        if let Some(condition) = object.get("if") {
            let branch = if self.passes(condition, instance, at) { object.get("then") } else { object.get("else") };
            if let Some(branch) = branch {
                self.check(branch, instance, at, wrong);
            }
        }
    }
}

fn is_type(instance: &Value, kind: &str) -> bool {
    match kind {
        "object" => instance.is_object(),
        "array" => instance.is_array(),
        "string" => instance.is_string(),
        "boolean" => instance.is_boolean(),
        "null" => instance.is_null(),
        "number" => instance.is_number(),
        "integer" => instance.is_i64() || instance.is_u64() || instance.as_f64().is_some_and(|f| f.fract() == 0.0),
        other => panic!("type {other} is not a JSON type"),
    }
}

fn strings(value: &Value) -> BTreeSet<String> {
    value.as_array().unwrap_or_else(|| panic!("{value} is not a list")).iter().map(|v| v.as_str().unwrap().to_owned()).collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn keys(value: &Value) -> BTreeSet<String> {
    value.as_object().unwrap().keys().cloned().collect()
}

/// Every key and every string anywhere under a schema.
fn all_words(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            for (key, inner) in object {
                into.push(key.clone());
                all_words(inner, into);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| all_words(item, into)),
        Value::String(text) => into.push(text.clone()),
        _ => {}
    }
}

/// The folders under `dir` that hold a package, sorted.
fn package_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().flatten().map(|entry| entry.path()).filter(|dir| dir.join("pill-plugin.json").is_file()).collect();
    dirs.sort();
    dirs
}

/// Every package's manifest under plugins/ and plugins/integrations/, by
/// folder: the top-level ones first, then the built-in integrations.
fn packages() -> Vec<(PathBuf, Value)> {
    let mut dirs = package_dirs(&pill_dir().join("plugins"));
    let integrations = pill_dir().join("plugins/integrations");
    if integrations.is_dir() {
        dirs.extend(package_dirs(&integrations));
    }
    dirs.into_iter().map(|dir| (dir.clone(), read_json(&dir.join("pill-plugin.json")))).collect()
}

/// A guide's text with its fenced code blocks taken out.
fn prose(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The ```json blocks of a guide that are whole manifests. A ```json block
/// that names a `"kind"` and does not parse is a mistake in the guide.
fn manifest_examples(guide: &str, text: &str) -> Vec<Value> {
    let mut found = Vec::new();
    let mut block: Option<String> = None;
    for line in text.lines() {
        let fence = line.trim_start().starts_with("```");
        if let Some(body) = block.as_mut() {
            if !fence {
                body.push_str(line);
                body.push('\n');
                continue;
            }
            let body = block.take().unwrap();
            match serde_json::from_str::<Value>(&body) {
                Ok(value) if value.get("kind").is_some() && value.get("id").is_some() => found.push(value),
                Ok(_) => {}
                Err(err) => assert!(!body.contains("\"kind\""), "{guide}: a ```json block names a kind and does not parse: {err}"),
            }
        } else if fence && line.trim() == "```json" {
            block = Some(String::new());
        }
    }
    found
}

fn template() -> Value {
    read_json(&pill_dir().join("plugins/template-integration/pill-plugin.json"))
}

fn remote() -> Value {
    json!({
        "spec": 1, "id": "dev.example.remote", "name": "Remote", "version": "1.0.0", "kind": "integration", "publisher": "Example", "icon": "icon.svg",
        "category": "files_documents", "tier": "official_remote_mcp", "license": "LicenseRef-Proprietary-Remote-MCP",
        "runtime": { "mode": "remote_mcp", "remote_mcp_url": "https://mcp.example.com/mcp", "os_support": ["macos", "linux", "windows"], "execution_locality": "hub_direct" },
        "auth": { "flow": "remote_mcp_oauth" },
        "agent_hints": { "summary_line": "Example's hosted MCP server." }
    })
}

fn place() -> Value {
    json!({
        "spec": 1, "id": "dev.example.sandbox", "name": "Example Sandbox", "version": "0.1.0", "kind": "place", "place_kind": "sandbox_provider",
        "publisher": "Example", "icon": "icon.svg", "run": { "command": "./pill-sandbox-example" }, "secrets": ["EXAMPLE_TOKEN"],
        "capabilities": { "fields": { "live_sandboxes": true }, "create": ["project", "ttl"] }, "permissions": { "network": ["api.example.com"] }
    })
}

fn sandbox() -> Value {
    json!({ "id": "dev.example.sandbox", "name": "Example Sandbox", "version": "0.1.0", "kind": "sandbox", "run": { "command": "./bin/provider" }, "secrets": ["EXAMPLE_TOKEN"] })
}

fn channel() -> Value {
    read_json(&pill_dir().join("plugins/sendblue/pill-plugin.json"))
}

fn stream_trigger() -> Value {
    json!({ "kind": "stream", "id": "deploys.events", "name": "Deploy events", "command_args": ["deploys", "watch", "--json"] })
}

fn tool_trigger() -> Value {
    json!({ "kind": "mcp_poll", "id": "items.new", "name": "New item", "tool_name": "list_items", "tool_args": { "limit": 20 }, "poll_interval_secs": 60, "dedupe_key": "id" })
}

/// Checks manifests against the schema, one change at a time.
struct Cases<'a> {
    validator: Validator<'a>,
}

impl Cases<'_> {
    /// `base` with `change` made validates, and the Rust validator agrees.
    fn valid(&self, what: &str, base: Value, change: impl Fn(&mut Value)) {
        let mut manifest = base;
        change(&mut manifest);
        let wrong = self.validator.validate(&manifest);
        assert!(wrong.is_empty(), "{what} is valid, yet: {}", list(&wrong));
        if let Some(Err(why)) = rust_verdict(&manifest) {
            panic!("{what}: the schema takes it and IntegrationManifest::check refuses it: {why}");
        }
    }

    /// `base` with `change` made is refused, and only by `keyword` at `at`:
    /// no other rule fires, so the rule meant is the one that refuses it.
    /// The Rust validator refuses it too.
    fn refused(&self, what: &str, base: Value, change: impl Fn(&mut Value), at: &str, keyword: &str) {
        let mut manifest = base;
        change(&mut manifest);
        let wrong = self.validator.validate(&manifest);
        assert!(!wrong.is_empty(), "{what} is refused");
        assert!(wrong.iter().all(|w| w.at == at && w.keyword == keyword), "{what} is refused by {keyword} at {at:?} alone, not: {}", list(&wrong));
        if let Some(Ok(())) = rust_verdict(&manifest) {
            panic!("{what}: the schema refuses it ({keyword} at {at:?}) and IntegrationManifest::check takes it");
        }
    }
}

/// What `IntegrationManifest` makes of an integration manifest: read, then
/// checked as a package pill ships when it says it is built in or wears a
/// badge (a tier other than `custom`), which only such a package may: the
/// schema cannot tell who ships a manifest, so that rule is Rust's alone.
/// `None` for the other kinds. The schema and the Rust validator must agree on every
/// case this file tries (`Cases`), each refusing what the other refuses.
fn rust_verdict(manifest: &Value) -> Option<Result<(), String>> {
    if manifest["kind"] != "integration" {
        return None;
    }
    let built_in = manifest["built_in"] == true || manifest["tier"].as_str().is_some_and(|tier| tier != "custom");
    Some(match IntegrationManifest::from_value(manifest.clone()) {
        Err(why) => Err(why),
        Ok(parsed) => parsed.check(None, built_in).map_err(|wrong| wrong.join("; ")),
    })
}

fn list(wrong: &[Wrong]) -> String {
    wrong.iter().map(Wrong::to_string).collect::<Vec<_>>().join("; ")
}

fn set_at(manifest: &mut Value, pointer: &str, value: Value) {
    let (parent, field) = pointer.rsplit_once('/').unwrap();
    let parent = if parent.is_empty() { manifest } else { manifest.pointer_mut(parent).unwrap_or_else(|| panic!("{parent} is not in the manifest")) };
    match parent {
        Value::Object(object) => {
            object.insert(field.to_owned(), value);
        }
        Value::Array(items) => items[field.parse::<usize>().unwrap()] = value,
        other => panic!("{pointer}: {other} holds no fields"),
    }
}

fn remove_at(manifest: &mut Value, pointer: &str) {
    let (parent, field) = pointer.rsplit_once('/').unwrap();
    let parent = if parent.is_empty() { manifest } else { manifest.pointer_mut(parent).unwrap() };
    assert!(parent.as_object_mut().unwrap().remove(field).is_some(), "{pointer} was there to remove");
}

#[test]
fn the_schema_is_draft_2020_12_with_all_its_kinds() {
    let schema = schema();
    assert_eq!(schema["$schema"], "https://json-schema.org/draft/2020-12/schema");
    assert_eq!(schema["$id"], "https://pill.dev/schemas/pill-plugin.schema.json");
    assert_eq!(schema["type"], "object");
    assert!(schema["$defs"].is_object() && schema["properties"].is_object());
    for key in ["id", "name", "version", "kind"] {
        assert!(strings(&schema["required"]).contains(key), "{key} is required of every kind");
    }
    Validator::new(&schema).audit(&schema, "#");

    // `sandbox` is how hubs load a sandbox provider today
    // (crates/proto's SandboxPluginManifest); `place` is the same contract
    // with room for the other place kinds.
    assert_eq!(strings(&schema["properties"]["kind"]["enum"]), set(&["channel", "integration", "place", "sandbox"]));
    let branches = schema["allOf"].as_array().unwrap();
    for kind in ["channel", "integration", "place", "sandbox"] {
        let branch = branches.iter().find(|branch| branch["if"]["properties"]["kind"]["const"] == kind).unwrap_or_else(|| panic!("no rules for kind {kind}"));
        assert_eq!(strings(&branch["if"]["required"]), set(&["kind"]), "{kind}: its rules apply only when kind is given");
        assert_eq!(branch["then"]["$ref"], format!("#/$defs/{kind}"));
        assert!(schema["$defs"][kind].is_object(), "$defs/{kind}");
    }
    for kind in ["channel", "integration", "place"] {
        let required = strings(&schema["$defs"][kind]["required"]);
        for key in ["spec", "publisher", "icon"] {
            // An integration's icon is a built-in's to give; a custom
            // plugin's is optional (the default icon shows).
            if kind == "integration" && key == "icon" {
                assert!(!required.contains(key), "a custom integration plugin may leave out its icon");
                continue;
            }
            assert!(required.contains(key), "{kind} requires {key}");
        }
    }
    let built_in_needs_icon = schema["$defs"]["integration"]["allOf"]
        .as_array()
        .unwrap()
        .iter()
        .any(|rule| rule["if"]["properties"]["built_in"]["const"] == true && rule["if"]["properties"].as_object().is_some_and(|p| p.len() == 1) && strings(&rule["then"]["required"]).contains("icon"));
    assert!(built_in_needs_icon, "a built-in integration names its icon");
    // The new kinds take no field they do not list.
    for kind in ["integration", "place", "sandbox"] {
        let allowed = strings(&schema["$defs"][kind]["propertyNames"]["enum"]);
        assert!(allowed.contains("$schema") && allowed.contains("id") && allowed.contains("kind"), "{kind}: {allowed:?}");
        if kind != "sandbox" {
            for channel_only in ["min_version", "max_version", "features", "pairing", "capabilities"] {
                if !(kind == "place" && channel_only == "capabilities") {
                    assert!(!allowed.contains(channel_only), "{kind} takes no {channel_only}");
                }
            }
            assert_eq!(schema["$defs"][kind]["properties"]["spec"]["const"], 1, "{kind} is spec 1");
        }
    }
    assert_eq!(strings(&schema["$defs"]["place"]["properties"]["place_kind"]["enum"]), set(&["folder", "repo_host", "sandbox_provider", "cloud_storage"]));
}

#[test]
fn the_integration_taxonomy_is_the_locked_one() {
    let schema = schema();
    let defs = &schema["$defs"];
    assert_eq!(
        strings(&defs["category"]["enum"]),
        set(&["everyday_personal", "files_documents", "web_media_design", "projects_tasks", "business_finance", "security_privacy", "research_data", "software_cloud"])
    );
    // Each category's shelves, as the catalog names them, and none for
    // Projects & Tasks.
    let shelves: Vec<(&str, &[&str])> = vec![
        ("everyday_personal", &["mail_calendar", "messaging", "health_rides"]),
        ("files_documents", &["docs_knowledge", "pdfs_conversion"]),
        ("web_media_design", &["web", "video_audio_images", "design_3d"]),
        ("projects_tasks", &[]),
        ("business_finance", &["payments_shops", "accounting_finance", "marketing_web_customers", "people_hiring"]),
        ("security_privacy", &["vaults_network", "compliance_audits"]),
        ("research_data", &["papers_reports", "notebooks_data"]),
        ("software_cloud", &["code", "cloud_servers", "app_hosting", "databases", "monitoring_testing"]),
    ];
    let rules = defs["integration"]["allOf"].as_array().unwrap();
    for (category, subs) in shelves {
        let rule = rules.iter().find(|rule| rule["if"]["properties"]["category"]["const"] == category).unwrap_or_else(|| panic!("no shelves for {category}"));
        let sub = &rule["then"]["properties"]["subcategory"];
        if subs.is_empty() {
            assert_eq!(*sub, json!(false), "{category} has no shelves");
        } else {
            assert_eq!(strings(&sub["enum"]), set(subs), "{category}'s shelves");
        }
    }
    assert_eq!(defs["integration"]["properties"]["display_name"]["allOf"][1]["maxLength"], 26);
    assert_eq!(defs["integration"]["properties"]["aliases"]["maxItems"], 12);
    assert_eq!(defs["integration"]["properties"]["aliases"]["items"]["maxLength"], 32);
    assert_eq!(strings(&defs["tier"]["enum"]), set(&["open_source_cli", "open_source_mcp", "official_remote_mcp", "custom"]));
    let flows = strings(&defs["integration_auth"]["properties"]["flow"]["enum"]);
    let nine = set(&["oauth_pkce", "device_code", "qr_code", "api_key_guided", "local_permission", "session_vault", "browser_session", "remote_mcp_oauth", "extension_pair"]);
    assert!(flows.is_superset(&nine), "all nine setup flows: {flows:?}");
    assert_eq!(flows.difference(&nine).cloned().collect::<Vec<_>>(), vec!["none".to_owned()]);
    assert_eq!(defs["auth_provider"]["properties"]["flow"], defs["integration_auth"]["properties"]["flow"], "a provider signs in with the same flows");
    assert_eq!(strings(&defs["integration_field"]["properties"]["type"]["enum"]), set(&["text", "email", "url", "host", "select"]));
    assert_eq!(strings(&defs["integration_secret"]["properties"]["kind"]["enum"]), set(&["text", "file"]));
    assert_eq!(strings(&defs["levels"]["propertyNames"]["enum"]), set(&["read_only", "standard", "admin"]));
    assert_eq!(defs["runtime"]["properties"]["per_machine"]["type"], "boolean");
    let install = &defs["install"]["properties"];
    assert_eq!(strings(&install["strategy"]["enum"]), set(&["github_release", "npm", "uv", "cargo", "brew_fallback", "system_binary", "remote_mcp"]));
    let platforms = set(&["darwin_arm64", "darwin_x86_64", "linux_x86_64", "linux_arm64", "windows_x86_64"]);
    assert_eq!(strings(&install["sha256"]["propertyNames"]["enum"]), platforms);
    assert_eq!(strings(&install["download_urls"]["propertyNames"]["enum"]), platforms);
    assert_eq!(install["no_auto_update"]["const"], true, "upstream binaries never update themselves");
    let runtime = &defs["runtime"]["properties"];
    assert_eq!(strings(&runtime["mode"]["enum"]), set(&["cli", "stdio_mcp", "remote_mcp"]));
    assert_eq!(strings(&runtime["execution_locality"]["enum"]), set(&["any_node", "macos_node_only", "local_host_only", "hub_direct"]));
    assert_eq!(strings(&runtime["os_support"]["items"]["enum"]), set(&["macos", "linux", "windows"]));
    assert_eq!(strings(&runtime["capability_tiers"]["items"]["enum"]), set(&["read_only", "standard", "admin"]));
    assert_eq!(runtime["proxy_allowed"]["type"], "boolean");
    assert_eq!(strings(&runtime["proxy_max_tier"]["enum"]), set(&["read_only", "standard", "admin"]));
    assert!(defs["integration"]["properties"]["tags"]["uniqueItems"] == true);
    assert_eq!(defs["profiles"]["properties"]["default_profile"]["type"], "string");
    assert_eq!(strings(&defs["profiles"]["properties"]["isolation"]["enum"]), set(&["xdg_env", "config_dir_flag", "profile_flag", "keychain_namespace", "oauth_token_set"]));
    assert_eq!(strings(&defs["integration"]["properties"]["permissions"]["propertyNames"]["enum"]), set(&["network", "network_cidrs", "files", "os_permissions", "unix_sockets", "public_webhook"]));
    assert_eq!(defs["agent_hints"]["properties"]["summary_line"]["maxLength"], 120);
    assert_eq!(defs["agent_hints"]["properties"]["recommend_when"]["maxLength"], 280);
    assert_eq!(defs["agent_hints"]["properties"]["recommend_when"]["minLength"], 1);
    let exclude = &defs["agent_hints"]["properties"]["exclude_terms"];
    assert_eq!(exclude["maxItems"], 48);
    assert_eq!(exclude["uniqueItems"], true);
    assert_eq!(exclude["items"]["minLength"], 2);
    assert_eq!(exclude["items"]["maxLength"], 32);
    // The integration's own objects take no field they do not declare.
    for def in [
        "install",
        "runtime",
        "profiles",
        "integration_auth",
        "integration_secret",
        "integration_trigger",
        "agent_hints",
        "agent_managed_node",
        "place_capabilities",
        "integration_field",
        "integration_field_option",
        "integration_oauth",
        "integration_vault",
        "extension_pair",
        "auth_provider",
        "mcp_test_tool",
        "levels",
    ] {
        assert!(defs[def]["propertyNames"]["enum"].is_array(), "$defs/{def} is closed");
    }
}

/// Whether the outbound-only scan lets `word` through in `$defs/{def}`:
/// `public_webhook` anywhere (the permission every manifest must leave
/// false), and `ssh_tunnel` only in `agent_managed_node`, where it is the
/// transport in which the hub dials out to the server over SSH (wiki
/// `architecture/agent-managed-cloud-nodes` 3.1): no port on the hub and
/// no listener a manifest declares. Anywhere else it is still refused.
fn outbound_word(def: &str, word: &str) -> bool {
    word == "public_webhook" || (def == "agent_managed_node" && word == "ssh_tunnel")
}

#[test]
fn triggers_are_outbound_only() {
    let schema = schema();
    let trigger = &schema["$defs"]["integration_trigger"];
    assert_eq!(strings(&trigger["properties"]["kind"]["enum"]), set(&["stream", "poll", "mcp_poll"]));
    assert_eq!(trigger["properties"]["poll_interval_secs"]["minimum"], 5);
    // Nothing an integration, place or sandbox declares names a webhook or
    // a listener, but the shared permission they must leave false.
    for def in [
        "integration",
        "install",
        "runtime",
        "profiles",
        "integration_auth",
        "integration_secret",
        "integration_trigger",
        "agent_hints",
        "agent_managed_node",
        "place",
        "place_capabilities",
        "sandbox",
        "integration_field",
        "integration_field_option",
        "integration_oauth",
        "extension_pair",
        "auth_provider",
    ] {
        let mut words = Vec::new();
        all_words(&schema["$defs"][def]["propertyNames"], &mut words);
        all_words(&schema["$defs"][def]["properties"], &mut words);
        let hooks: Vec<&String> =
            words.iter().filter(|word| !word.contains(' ') && ["webhook", "listen", "tunnel", "callback"].iter().any(|bad| word.to_lowercase().contains(bad)) && !outbound_word(def, word)).collect();
        assert!(hooks.is_empty(), "$defs/{def} names {hooks:?}");
    }
    // The one tunnel word let through is an agent-managed node's own two
    // transports: the list can't grow without this test changing.
    let transports = &schema["$defs"]["agent_managed_node"]["properties"]["transports"];
    assert_eq!(transports["items"]["enum"], json!(["ssh_tunnel", "outbound_join"]));
    assert_eq!(transports["default"], json!(["ssh_tunnel", "outbound_join"]));
    assert!(outbound_word("agent_managed_node", "ssh_tunnel") && !["runtime", "place", "sandbox", "integration_trigger", "agent_hints"].iter().any(|def| outbound_word(def, "ssh_tunnel")));
    assert_eq!(schema["$defs"]["integration"]["properties"]["permissions"]["properties"]["public_webhook"]["const"], false);

    let cases = Cases { validator: Validator::new(&schema) };
    let with_trigger = |trigger: Value| {
        let mut manifest = template();
        manifest["triggers"] = json!([trigger]);
        manifest
    };
    cases.valid("the template's poll", template(), |_| {});
    cases.valid("a stream", with_trigger(stream_trigger()), |_| {});
    // A stream has no interval, so the kind alone is what refuses this.
    cases.refused("a webhook trigger", with_trigger(stream_trigger()), |m| m["triggers"][0]["kind"] = json!("webhook"), "/triggers/0/kind", "enum");
    for field in ["webhook_url", "listen_port", "callback_url"] {
        cases.refused(&format!("a trigger with {field}"), with_trigger(stream_trigger()), |m| m["triggers"][0][field] = json!("https://hooks.example.com/in"), &format!("/triggers/0/{field}"), "propertyNames");
    }
    cases.refused("a poll more often than every 5 seconds", template(), |m| m["triggers"][0]["poll_interval_secs"] = json!(1), "/triggers/0/poll_interval_secs", "minimum");
    cases.refused("a poll with no cursor", template(), |m| remove_at(m, "/triggers/0/cursor_field"), "/triggers/0", "required");
    cases.refused("a stream with an interval", with_trigger(stream_trigger()), |m| m["triggers"][0]["poll_interval_secs"] = json!(30), "/triggers/0/poll_interval_secs", "false");
    // A poll's page as one JSON object, listed newest first.
    cases.valid("a poll of an envelope, newest first", template(), |m| {
        m["triggers"][0]["items_path"] = json!("data");
        m["triggers"][0]["order"] = json!("newest_first");
    });
    cases.valid("a poll's nested items_path", template(), |m| m["triggers"][0]["items_path"] = json!("result.items"));
    cases.valid("a poll said oldest first", template(), |m| m["triggers"][0]["order"] = json!("oldest_first"));
    cases.valid("a stream said oldest first", with_trigger(stream_trigger()), |m| m["triggers"][0]["order"] = json!("oldest_first"));
    for bad in ["", "data.", ".data", "a..b", "$.data", "data[0]", "da ta"] {
        cases.refused(&format!("items_path {bad:?}"), template(), |m| m["triggers"][0]["items_path"] = json!(bad), "/triggers/0/items_path", "pattern");
    }
    cases.refused("a deeper items_path than 16 parts", template(), |m| m["triggers"][0]["items_path"] = json!(vec!["a"; 17].join(".")), "/triggers/0/items_path", "pattern");
    cases.refused("an order of another word", template(), |m| m["triggers"][0]["order"] = json!("newest"), "/triggers/0/order", "enum");
    cases.refused("a stream with an items_path", with_trigger(stream_trigger()), |m| m["triggers"][0]["items_path"] = json!("data"), "/triggers/0/items_path", "false");
    cases.refused("a stream newest first", with_trigger(stream_trigger()), |m| m["triggers"][0]["order"] = json!("newest_first"), "/triggers/0/order", "const");
    // A poll's quiet ending: its code and the words it says, never a stream's.
    cases.valid("a poll's quiet ending", template(), |m| m["triggers"][0]["empty_exit"] = json!({ "code": 1, "stderr_contains": "No result found" }));
    for code in [0, 256, -1] {
        cases.refused(&format!("empty_exit code {code}"), template(), |m| m["triggers"][0]["empty_exit"] = json!({ "code": code, "stderr_contains": "No result found" }), "/triggers/0/empty_exit/code", if code > 255 { "maximum" } else { "minimum" });
    }
    for bad in ["   ", "two\nlines", "tab\there", "c1\u{85}control"] {
        cases.refused(&format!("empty_exit words {bad:?}"), template(), |m| m["triggers"][0]["empty_exit"] = json!({ "code": 1, "stderr_contains": bad }), "/triggers/0/empty_exit/stderr_contains", "pattern");
    }
    cases.refused("empty_exit words over 128", template(), |m| m["triggers"][0]["empty_exit"] = json!({ "code": 1, "stderr_contains": "x".repeat(129) }), "/triggers/0/empty_exit/stderr_contains", "maxLength");
    cases.refused("empty_exit with no words", template(), |m| m["triggers"][0]["empty_exit"] = json!({ "code": 1 }), "/triggers/0/empty_exit", "required");
    cases.refused("empty_exit with another key", template(), |m| m["triggers"][0]["empty_exit"] = json!({ "code": 1, "stderr_contains": "x", "stdout": "" }), "/triggers/0/empty_exit/stdout", "false");
    cases.refused("a stream with a quiet ending", with_trigger(stream_trigger()), |m| m["triggers"][0]["empty_exit"] = json!({ "code": 1, "stderr_contains": "x" }), "/triggers/0/empty_exit", "false");
}

#[test]
fn the_legacy_webhook_fields_are_marked_deprecated() {
    let schema = schema();
    let props = &schema["properties"];
    let inbound = &props["capabilities"]["properties"]["inbound"];
    assert_eq!(inbound["if"]["const"], "webhook");
    assert_eq!(inbound["then"]["deprecated"], true);
    let auth_kind = &props["auth"]["items"]["properties"]["kind"];
    assert_eq!(auth_kind["if"]["const"], "webhook_secret");
    assert_eq!(auth_kind["then"]["deprecated"], true);
    assert_eq!(props["permissions"]["properties"]["public_webhook"]["deprecated"], true);
    for text in [&inbound["description"], &auth_kind["description"], &props["permissions"]["properties"]["public_webhook"]["description"]] {
        let text = text.as_str().unwrap();
        assert!(text.contains("eprecated") && text.contains("egacy"), "{text}");
    }
    // Still accepted on a channel, so the manifests that use them keep loading.
    let validator = Validator::new(&schema);
    let legacy = webhook_fixture();
    assert_eq!(legacy["capabilities"]["inbound"], "webhook");
    assert!(validator.validate(&legacy).is_empty());
}

/// One rule for a version, wherever a manifest is read: the published
/// schema, the record's and the hub's own check, and the check of each kind
/// of manifest take and refuse the same ones.
#[test]
fn a_version_is_one_to_the_schema_and_to_every_check_alike() {
    let schema = schema();
    let pattern = Regex::new(schema["properties"]["version"]["pattern"].as_str().unwrap()).unwrap();
    let most = usize::try_from(schema["properties"]["version"]["maxLength"].as_u64().unwrap()).unwrap();
    assert_eq!(most, pill_proto::places::PLUGIN_VERSION_MOST, "the schema and the checks: one length");
    let validator = Validator::new(&schema);
    // As long as it may be, and one more, by its numbers, a pre-release or a
    // build.
    let long = |start: &str, over: usize| format!("{start}{}", "7".repeat(most + over - start.len()));
    let [numbers, pre, build] = ["1.0.", "1.0.0-", "1.0.0+"].map(|start| (long(start, 0), long(start, 1)));
    let cases = [
        (numbers.0.as_str(), true),
        (numbers.1.as_str(), false),
        (pre.0.as_str(), true),
        (pre.1.as_str(), false),
        (build.0.as_str(), true),
        (build.1.as_str(), false),
        ("0.0.0", true),
        ("0.1.0", true),
        ("10.20.30", true),
        ("1.0.0-rc.1", true),
        ("1.0.0+build.5", true),
        ("1.0.0-rc.1+build.5", true),
        ("1.0.0-0.3.7", true),
        ("1.0.0-rc-1.x+b-5", true),
        ("1.0.0--", true),
        // A date: numbers may start with 0, as they always might.
        ("2026.01.05", true),
        ("", false),
        ("1", false),
        ("1.0", false),
        ("1.0.0.0", false),
        ("v1.0.0", false),
        ("1.0.x", false),
        (" 1.0.0", false),
        ("1.0.0 ", false),
        ("1.0.0\n", false),
        ("1.0.0-", false),
        ("1.0.0+", false),
        ("1.0.0-+", false),
        ("1.0.0-+build.5", false),
        ("1.0.0-rc.", false),
        ("1.0.0-.rc", false),
        ("1.0.0-rc..1", false),
        ("1.0.0-rc.1+", false),
        ("1.0.0+a..b", false),
        ("1.0.0+a+b", false),
        ("1.0.0-rc_1", false),
        ("1.0.0-rc\n1", false),
        ("1.0.0-\u{202E}x", false),
        ("1.0.0-é", false),
        // Digits, and not ASCII's.
        ("\u{661}.0.0", false),
    ];
    for (version, ok) in cases {
        assert_eq!(pattern.is_match(version) && version.chars().count() <= most, ok, "the schema: {version:?}");
        assert_eq!(pill_proto::places::plugin_version_ok(version), ok, "the record and the hub: {version:?}");
        let with = |mut manifest: Value| {
            manifest["version"] = json!(version);
            manifest
        };
        for base in [channel(), template(), sandbox()] {
            let wrong = validator.validate(&with(base));
            assert_eq!(wrong.is_empty(), ok, "{version:?}: {}", list(&wrong));
        }
        let versioned = |wrong: &[String]| !wrong.iter().any(|why| why.contains("version"));
        let said: pill_plugin::manifest::Manifest = serde_json::from_value(with(channel())).unwrap();
        assert_eq!(versioned(&said.check(None)), ok, "a channel's: {version:?}: {:?}", said.check(None));
        assert_eq!(rust_verdict(&with(template())).unwrap().is_ok(), ok, "an integration's: {version:?}");
        let said = pill_proto::places::SandboxPluginManifest { id: "dev.example.lab".into(), name: "Lab".into(), version: version.into(), kind: "sandbox".into(), run: pill_proto::places::SandboxPluginRun { command: "./lab".into() }, secrets: Vec::new(), setup_url: None, setup_note: None };
        assert_eq!(versioned(&said.check()), ok, "a sandbox provider's: {version:?}: {:?}", said.check());
    }
}

/// One rule for an id too: what the published schema takes, the record's
/// check of an install and the check of each kind of manifest do.
#[test]
fn an_id_is_one_to_the_schema_and_to_every_check_alike() {
    let schema = schema();
    let pattern = Regex::new(schema["properties"]["id"]["pattern"].as_str().unwrap()).unwrap();
    let validator = Validator::new(&schema);
    for (id, ok) in [
        ("dev.example", true),
        ("dev.example.chat", true),
        ("me.a-b.c1", true),
        ("d.0", true),
        ("a-.b-", true),
        ("", false),
        ("dev", false),
        ("dev.", false),
        (".dev", false),
        ("dev..chat", false),
        ("1dev.example", false),
        ("-dev.example", false),
        ("dev.-example", false),
        ("Dev.example", false),
        ("dev.exa_mple", false),
        ("dev.example\n", false),
        (" dev.example", false),
        ("dev.example.ch\u{200D}at", false),
        ("dev.example.ch\u{200C}at", false),
        ("dev.example.chat\u{FE0F}", false),
        ("dev.example.chat\u{E0100}", false),
        ("dev.example.ch\u{202E}at", false),
        ("dev.example.ch\u{430}t", false),
    ] {
        assert_eq!(pattern.is_match(id), ok, "the schema: {id:?}");
        assert_eq!(pill_proto::places::plugin_id_ok(id), ok, "the record: {id:?}");
        let with = |mut manifest: Value| {
            manifest["id"] = json!(id);
            manifest
        };
        let refuses = |wrong: &[Wrong]| wrong.iter().any(|why| why.at == "/id");
        for base in [channel(), template(), sandbox()] {
            assert_eq!(refuses(&validator.validate(&with(base))), !ok, "{id:?}");
        }
        let named = |wrong: &[String]| !wrong.iter().any(|why| why.contains("reverse-DNS"));
        let said: pill_plugin::manifest::Manifest = serde_json::from_value(with(channel())).unwrap();
        assert_eq!(named(&said.check(None)), ok, "a channel's: {id:?}: {:?}", said.check(None));
        assert_eq!(rust_verdict(&with(template())).unwrap().err().is_none_or(|why| !why.contains("reverse-DNS")), ok, "an integration's: {id:?}");
        let said: pill_proto::places::SandboxPluginManifest = serde_json::from_value(with(sandbox())).unwrap();
        assert_eq!(named(&said.check()), ok, "a sandbox provider's: {id:?}: {:?}", said.check());
    }
}

#[test]
fn every_package_and_fixture_validates() {
    let schema = schema();
    let validator = Validator::new(&schema);
    let mut seen = BTreeSet::new();
    let fixtures: Vec<PathBuf> = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")).unwrap().flatten().map(|entry| entry.path()).filter(|dir| dir.join("pill-plugin.json").is_file()).collect();
    let mut all = packages();
    all.extend(fixtures.into_iter().map(|dir| (dir.clone(), read_json(&dir.join("pill-plugin.json")))));
    let integrations = pill_dir().join("plugins/integrations");
    let mut built_in_integrations = 0;
    for (dir, manifest) in &all {
        let wrong = validator.validate(manifest);
        assert!(wrong.is_empty(), "{}: {}", dir.display(), list(&wrong));
        let icon = manifest["icon"].as_str().unwrap_or_else(|| panic!("{}: no icon", dir.display()));
        if dir.starts_with(&integrations) {
            // The built-in integrations name their icon, and their icon.svg
            // files come with the catalog icon pass
            // (itm_01M9QGEQP5P0TT8NQ9RTFZW91Q): until then one named need not
            // be there yet, but one that is there is a plain file.
            built_in_integrations += 1;
            assert!(!icon.is_empty(), "{}: its icon is named by nothing", dir.display());
            if dir.join(icon).exists() {
                assert!(dir.join(icon).is_file(), "{}: its icon {icon} is not a file", dir.display());
            }
        } else {
            assert!(dir.join(icon).is_file(), "{}: its icon {icon} is not in the package", dir.display());
        }
        seen.insert(manifest["kind"].as_str().unwrap().to_owned());
    }
    let names: BTreeSet<String> = packages().iter().map(|(dir, _)| dir.file_name().unwrap().to_string_lossy().into_owned()).collect();
    for name in ["sendblue", "linq", "photon", "telegram", "whatsapp", "template-channel", "template-integration", "your-browser", "blender"] {
        assert!(names.contains(name), "plugins/{name} is checked");
    }
    // The walk into plugins/integrations/ is live: each built-in
    // integration's manifest was validated above.
    assert!(built_in_integrations >= 65, "every package under plugins/integrations/ was validated, found {built_in_integrations}");
    for dropped in ["actual-budget", "papis"] {
        assert!(!names.contains(dropped), "plugins/integrations/{dropped} was taken out of the catalog");
    }
    assert_eq!(seen, set(&["channel", "integration"]));
    let template = template();
    assert_eq!(template["kind"], "integration");
    assert_ne!(template["built_in"], true, "a template is never built in");
    assert_eq!(template["auth"]["flow"], "api_key_guided");
    assert_eq!(template["triggers"][0]["kind"], "poll");
    assert_eq!(template["install"]["strategy"], "github_release");
    assert_eq!(keys(&template["install"]["sha256"]), keys(&template["install"]["download_urls"]));
    assert!(template["agent_hints"]["summary_line"].is_string());
}

#[test]
fn every_manifest_example_in_the_guides_validates() {
    let schema = schema();
    let validator = Validator::new(&schema);
    let mut kinds = BTreeSet::new();
    let mut tiers = BTreeSet::new();
    for guide in GUIDES {
        let text = std::fs::read_to_string(pill_dir().join(guide)).unwrap();
        let examples = manifest_examples(guide, &text);
        assert!(!examples.is_empty(), "{guide} shows a whole manifest");
        for example in examples {
            let wrong = validator.validate(&example);
            assert!(wrong.is_empty(), "{guide}, {}: {}", example["id"], list(&wrong));
            kinds.insert(example["kind"].as_str().unwrap().to_owned());
            if let Some(tier) = example["tier"].as_str() {
                tiers.insert(tier.to_owned());
            }
            // The guides teach the outbound rule: no example uses a webhook.
            assert_ne!(example["capabilities"]["inbound"], "webhook", "{guide}: {}", example["id"]);
            assert_ne!(example["permissions"]["public_webhook"], true, "{guide}: {}", example["id"]);
        }
    }
    assert!(kinds.is_superset(&set(&["channel", "integration", "place", "sandbox"])), "{kinds:?}");
    assert!(tiers.contains("official_remote_mcp") && tiers.contains("open_source_cli"), "both starters: {tiers:?}");
    // A guide block that names a kind and does not parse is caught.
    let broken = "```json\n{ \"kind\": \"integration\", }\n```\n";
    assert!(std::panic::catch_unwind(|| manifest_examples("broken.md", broken)).is_err());
}

#[test]
fn installs_are_pinned() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for version in ["1.2.3", "v2.0.1", "7.1.1-41", "1.40", "1.2.3+build.5"] {
        cases.valid(&format!("version {version}"), template(), |m| m["install"]["version"] = json!(version));
    }
    for version in ["latest", "stable", "*", "^1.2.3", "~1.2", ">=1", "<2", "=1.2.3", "1.2|1.3", "1.2.3 ", "1.x", "1"] {
        cases.refused(&format!("version {version:?}"), template(), |m| m["install"]["version"] = json!(version), "/install/version", "pattern");
    }
    cases.refused("a remote_mcp install for a program", template(), |m| m["install"] = json!({ "strategy": "remote_mcp" }), "/install/strategy", "not");
    cases.refused("a program with nothing to install", template(), |m| remove_at(m, "/install"), "", "required");
    cases.refused("a release with no checksums", template(), |m| remove_at(m, "/install/sha256"), "/install", "required");
    cases.refused("a checksum that is not SHA-256", template(), |m| m["install"]["sha256"]["darwin_arm64"] = json!("abc"), "/install/sha256/darwin_arm64", "pattern");
    cases.refused("a platform not listed", template(), |m| m["install"]["sha256"]["plan9_mips"] = json!("0".repeat(64)), "/install/sha256/plan9_mips", "propertyNames");
    cases.refused("a checksum with no download", template(), |m| m["install"]["sha256"]["darwin_x86_64"] = json!("a".repeat(64)), "/install/download_urls", "required");
    cases.refused("a download with no checksum", template(), |m| m["install"]["download_urls"]["darwin_x86_64"] = json!("https://example.com/a.tar.gz"), "/install/sha256", "required");
    cases.refused("a plain-HTTP download", template(), |m| m["install"]["download_urls"]["darwin_arm64"] = json!("http://example.com/a.tar.gz"), "/install/download_urls/darwin_arm64", "pattern");
    cases.refused("an archive path that climbs out", template(), |m| m["install"]["asset_pattern"] = json!("../bin/example"), "/install/asset_pattern", "not");
    cases.refused("an absolute archive path", template(), |m| m["install"]["asset_pattern"] = json!("/bin/example"), "/install/asset_pattern", "pattern");
    cases.refused("an install that updates itself", template(), |m| m["install"]["no_auto_update"] = json!(false), "/install/no_auto_update", "const");
    cases.refused("a package with no version", template(), |m| m["install"] = json!({ "strategy": "npm", "package_spec": "example-cli" }), "/install", "required");
    for (strategy, spec) in [("npm", "example-cli@latest"), ("npm", "example-cli@^1"), ("uv", "tool>=1"), ("uv", "tool==1.0.0"), ("cargo", "tool@1.0.0"), ("brew_fallback", "--HEAD"), ("brew_fallback", "tool@1 --force")] {
        cases.refused(&format!("{strategy} package_spec {spec:?}"), template(), |m| m["install"] = json!({ "strategy": strategy, "version": "1.0.0", "package_spec": spec }), "/install/package_spec", "pattern");
    }
    for (strategy, spec) in [("npm", "@scope/cli"), ("uv", "tool"), ("cargo", "tool"), ("brew_fallback", "owner/tap/tool")] {
        cases.valid(&format!("{strategy} {spec}"), template(), |m| m["install"] = json!({ "strategy": strategy, "version": "1.0.0", "package_spec": spec }));
    }
    cases.refused("Homebrew with no version", template(), |m| m["install"] = json!({ "strategy": "brew_fallback", "package_spec": "tool" }), "/install", "required");
    cases.valid("a program already on the node", template(), |m| m["install"] = json!({ "strategy": "system_binary", "package_spec": "tool" }));
    cases.refused("install scripts outside npm and uv", template(), |m| m["install"] = json!({ "strategy": "cargo", "version": "1.0.0", "package_spec": "tool", "allow_scripts": true }), "/install/allow_scripts", "false");
    cases.refused("a package install for a remote MCP", remote(), |m| m["install"] = json!({ "strategy": "npm", "version": "1.0.0", "package_spec": "tool" }), "/install/strategy", "const");
    cases.valid("a remote MCP's empty install", remote(), |m| m["install"] = json!({ "strategy": "remote_mcp" }));
    cases.refused("a version on a remote MCP's install", remote(), |m| m["install"] = json!({ "strategy": "remote_mcp", "version": "1.0.0" }), "/install/version", "propertyNames");
}

/// A release's own caps (`install.max_download_bytes`,
/// `install.max_unpacked_bytes`): an audited built-in's alone (built in,
/// not `custom`), `github_release` only, 1 byte up to 2 GiB and 4 GiB. The
/// schema and the Rust validator agree on each.
#[test]
fn a_releases_own_caps_are_an_audited_built_ins_alone() {
    const GIB: u64 = 1024 * 1024 * 1024;
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    // A built-in's line is held to its own rules (at most 56 characters,
    // no stop): the template's custom one is not.
    let audited = |m: &mut Value| {
        m["built_in"] = json!(true);
        m["tier"] = json!("open_source_cli");
        m["summary"] = json!("Deploys and their status");
    };
    cases.valid("an audited built-in's own caps", template(), |m| {
        audited(m);
        m["install"]["max_download_bytes"] = json!(768 * 1024 * 1024);
        m["install"]["max_unpacked_bytes"] = json!(3 * GIB);
    });
    cases.valid("an audited built-in's caps at the ceilings", template(), |m| {
        audited(m);
        m["install"]["max_download_bytes"] = json!(2 * GIB);
        m["install"]["max_unpacked_bytes"] = json!(4 * GIB);
    });
    cases.refused("a custom manifest's own download cap", template(), |m| m["install"]["max_download_bytes"] = json!(768 * 1024 * 1024), "/install/max_download_bytes", "false");
    cases.refused("a custom manifest's own unpacked cap", template(), |m| m["install"]["max_unpacked_bytes"] = json!(2 * GIB), "/install/max_unpacked_bytes", "false");
    cases.refused("a custom-tier manifest that says it is built in", template(), |m| {
        m["built_in"] = json!(true);
        m["summary"] = json!("Deploys and their status");
        m["install"]["max_unpacked_bytes"] = json!(2 * GIB);
    }, "/install/max_unpacked_bytes", "false");
    cases.refused("a badge on a manifest not built in", template(), |m| {
        m["tier"] = json!("open_source_cli");
        m["install"]["max_download_bytes"] = json!(768 * 1024 * 1024);
    }, "/install/max_download_bytes", "false");
    cases.refused("a download cap past 2 GiB", template(), |m| {
        audited(m);
        m["install"]["max_download_bytes"] = json!(2 * GIB + 1);
    }, "/install/max_download_bytes", "maximum");
    cases.refused("an unpacked cap past 4 GiB", template(), |m| {
        audited(m);
        m["install"]["max_unpacked_bytes"] = json!(4 * GIB + 1);
    }, "/install/max_unpacked_bytes", "maximum");
    cases.refused("a cap of nothing", template(), |m| {
        audited(m);
        m["install"]["max_download_bytes"] = json!(0);
    }, "/install/max_download_bytes", "minimum");
    cases.refused("a cap on a package install", template(), |m| {
        audited(m);
        m["install"] = json!({ "strategy": "cargo", "version": "1.0.0", "package_spec": "tool", "max_unpacked_bytes": 2 * GIB });
    }, "/install/max_unpacked_bytes", "false");
}

#[test]
fn the_new_kinds_are_closed() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    cases.valid("a remote MCP", remote(), |_| {});
    cases.valid("a place", place(), |_| {});
    cases.valid("a sandbox", sandbox(), |_| {});
    cases.valid("a $schema line", template(), |m| m["$schema"] = json!("https://pill.dev/schemas/pill-plugin.schema.json"));
    let unknown = [
        ("webhook_url", json!("https://hooks.example.com/in")),
        ("inbound", json!("webhook")),
        ("listen_port", json!(8080)),
        ("trigger", json!([])),
        ("min_version", json!(1)),
        ("max_version", json!(1)),
        ("features", json!([])),
    ];
    for (base, kind) in [(template(), "integration"), (place(), "place"), (sandbox(), "sandbox")] {
        for (field, value) in &unknown {
            cases.refused(&format!("{kind} with {field}"), base.clone(), |m| m[*field] = value.clone(), &format!("/{field}"), "propertyNames");
        }
        cases.refused(&format!("{kind} with a tunnel permission"), base.clone(), |m| set_at(m, "/permissions", json!({ "tunnel": true })), "/permissions/tunnel", "propertyNames");
        cases.refused(&format!("{kind} with a public webhook"), base.clone(), |m| set_at(m, "/permissions", json!({ "public_webhook": true })), "/permissions/public_webhook", "const");
    }
    cases.refused("an integration with settings", template(), |m| m["settings"] = json!([]), "/settings", "propertyNames");
    cases.refused("an integration with a program", template(), |m| m["run"] = json!({ "command": "example" }), "/run", "propertyNames");
    cases.refused("an integration with channel capabilities", template(), |m| m["capabilities"] = json!({}), "/capabilities", "propertyNames");
    cases.valid("an integration's OS permissions", template(), |m| m["permissions"]["os_permissions"] = json!(["contacts"]));
    cases.refused("a place with a webhook secret", place(), |m| m["auth"] = json!([{ "name": "hook", "kind": "webhook_secret" }]), "/auth/0/kind", "enum");
    cases.refused("a place checking a signature", place(), |m| m["auth"] = json!([{ "name": "key", "kind": "secret", "verify": { "header": "x-sig", "scheme": "equals" } }]), "/auth/0/verify", "false");
    cases.valid("a place with a key", place(), |m| m["auth"] = json!([{ "name": "key", "kind": "secret" }]));
    cases.refused("a sandbox with auth", sandbox(), |m| m["auth"] = json!({ "webhook": { "path": "/in" } }), "/auth", "false");
    cases.refused("a sandbox with settings", sandbox(), |m| m["settings"] = json!([]), "/settings", "false");
    cases.refused("a sandbox with run.args, which hubs drop", sandbox(), |m| m["run"]["args"] = json!(["--x"]), "/run/args", "propertyNames");
    cases.refused("a sandbox with a blank name", sandbox(), |m| m["name"] = json!("   "), "/name", "pattern");
    cases.refused("a sandbox with a blank program", sandbox(), |m| m["run"]["command"] = json!("  "), "/run/command", "pattern");
    cases.refused("a sandbox with no program", sandbox(), |m| remove_at(m, "/run"), "", "required");
    cases.refused("a place with a blank program", place(), |m| m["run"]["command"] = json!("  "), "/run/command", "pattern");
    cases.refused("an integration at spec 2", template(), |m| m["spec"] = json!(2), "/spec", "const");
    cases.refused("a place at spec 2", place(), |m| m["spec"] = json!(2), "/spec", "const");
    cases.refused("an unknown kind", template(), |m| m["kind"] = json!("widget"), "/kind", "enum");
    // A sandbox provider place says what it reports, in describe's words.
    cases.refused("a sandbox provider that reports nothing", place(), |m| m["capabilities"] = json!({ "create": ["ttl"] }), "/capabilities", "required");
    cases.refused("a field describe does not know", place(), |m| m["capabilities"]["fields"]["gpu"] = json!(true), "/capabilities/fields/gpu", "propertyNames");
    cases.refused("a closed inbound mode create cannot take", place(), |m| m["capabilities"]["closed_inbound"] = json!("private-only"), "/capabilities/create", "contains");
    cases.valid("a closed inbound mode", place(), |m| {
        m["capabilities"]["closed_inbound"] = json!("private-only");
        m["capabilities"]["create"] = json!(["inbound"]);
    });
    cases.refused("an endpoint port with no endpoint", place(), |m| m["capabilities"]["create"] = json!(["endpoint_port"]), "/capabilities", "required");
    cases.refused(
        "an endpoint port where endpoint is false",
        place(),
        |m| {
            m["capabilities"]["create"] = json!(["endpoint_port"]);
            m["capabilities"]["endpoint"] = json!(false);
        },
        "/capabilities/endpoint",
        "const",
    );
    cases.valid("an endpoint port", place(), |m| {
        m["capabilities"]["create"] = json!(["endpoint_port"]);
        m["capabilities"]["endpoint"] = json!(true);
    });
    // The capabilities since v1.2; a misspelt one is still refused.
    for key in ["bind_all_interfaces", "endpoint_revoke", "renew", "screen", "screen_stream", "screen_vnc", "daemon", "upload_tar"] {
        cases.valid(&format!("a place that says {key}"), place(), |m| m["capabilities"][key] = json!(true));
        cases.refused(&format!("a place whose {key} is no boolean"), place(), |m| m["capabilities"][key] = json!("yes"), &format!("/capabilities/{key}"), "type");
    }
    cases.refused("a misspelt capability", place(), |m| m["capabilities"]["endpoint_revokes"] = json!(true), "/capabilities/endpoint_revokes", "propertyNames");
}

/// The hub's `CREATE_OPTIONS`, read from its source: this crate does not
/// depend on the hub. Only a declaration that starts its line counts, never
/// one commented out. Panics if the const has moved or changed shape.
fn hub_create_options() -> Vec<String> {
    let path = pill_dir().join("crates/hub/src/sandboxes.rs");
    let source = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let declared = Regex::new(r"(?m)^pub const CREATE_OPTIONS: \[&str; (\d+)\] = \[([^\]]*)\];").unwrap();
    let found: Vec<_> = declared.captures_iter(&source).collect();
    assert_eq!(found.len(), 1, "{} declares `pub const CREATE_OPTIONS: [&str; N] = [...];` once", path.display());
    let options: Vec<String> = Regex::new(r#""([^"]*)""#).unwrap().captures_iter(&found[0][2]).map(|option| option[1].to_owned()).collect();
    assert_eq!(options.len(), found[0][1].parse::<usize>().unwrap(), "every one of CREATE_OPTIONS is read: {options:?}");
    options
}

/// The options place.md says `create` takes, read from its one list of them.
/// Panics if that sentence has moved or changed shape.
fn documented_create_options() -> Vec<String> {
    let path = pill_dir().join("docs/plugins/place.md");
    let guide = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let sentence = Regex::new(r"`create`\s+lists\s+the\s+options\s+`create`\s+takes\s+\(((?:`[a-z_]+`,\s+)*`[a-z_]+`)\)").unwrap();
    let found: Vec<_> = sentence.captures_iter(&guide).collect();
    assert_eq!(found.len(), 1, "{} says \"`create` lists the options `create` takes (`a`, `b`, ...)\" once", path.display());
    found[0][1].split(',').map(|option| option.trim().trim_matches('`').to_owned()).collect()
}

#[test]
fn a_places_create_options_are_the_hubs_own() {
    let schema = schema();
    let options = set(SANDBOX_CREATE);
    assert_eq!(options.len(), SANDBOX_CREATE.len(), "SANDBOX_CREATE names an option twice: {SANDBOX_CREATE:?}");
    let listed = &schema["$defs"]["place_capabilities"]["properties"]["create"]["items"]["enum"];
    assert_eq!(strings(listed), options, "the schema's create options are SANDBOX_CREATE");
    assert_eq!(listed.as_array().unwrap().len(), SANDBOX_CREATE.len(), "the schema names a create option twice: {listed}");
    let hub = hub_create_options();
    assert_eq!(hub.iter().cloned().collect::<BTreeSet<_>>(), options, "SANDBOX_CREATE is the hub's CREATE_OPTIONS");
    assert_eq!(hub.len(), SANDBOX_CREATE.len(), "CREATE_OPTIONS names an option twice: {hub:?}");
    let documented = documented_create_options();
    assert_eq!(documented.iter().cloned().collect::<BTreeSet<_>>(), options, "place.md's create options are SANDBOX_CREATE");
    assert_eq!(documented.len(), SANDBOX_CREATE.len(), "place.md names a create option twice: {documented:?}");

    let cases = Cases { validator: Validator::new(&schema) };
    cases.valid("a place whose create takes every option", place(), |m| {
        m["capabilities"]["create"] = json!(SANDBOX_CREATE);
        m["capabilities"]["endpoint"] = json!(true);
    });
    cases.refused("a create option the hub does not know", place(), |m| m["capabilities"]["create"] = json!(["project", "disk_gb"]), "/capabilities/create/1", "enum");
}

/// The `capabilities` the hub reads from `describe`, from its source
/// (`described`), as [`hub_create_options`] is: each `flag("...")`, and
/// each `said.get("...")` that is text. Comments do not count. Panics if
/// the function has moved or reads none so.
fn hub_capabilities() -> BTreeSet<String> {
    let path = pill_dir().join("crates/hub/src/sandboxes.rs");
    let source = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let body = Regex::new(r"(?ms)^pub fn described\(.*?^\}").unwrap();
    let found: Vec<_> = body.find_iter(&source).collect();
    assert_eq!(found.len(), 1, "{} has one `pub fn described(`", path.display());
    let code: String = found[0].as_str().lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    let read: BTreeSet<String> = Regex::new(r#"\b(?:flag|said\s*\.get)\("([^"]*)"\)"#).unwrap().captures_iter(&code).map(|key| key[1].to_owned()).collect();
    assert!(read.contains("endpoint") && read.contains("closed_inbound"), "`described` reads its capabilities as this looks for them: {read:?}");
    read
}

#[test]
fn a_places_capabilities_are_the_hubs_own() {
    // Every key named, so a new one does not compile until it is here.
    let all = PlaceCapabilities {
        fields: Some([("active_count".to_owned(), true)].into()),
        create: vec!["inbound".into()],
        endpoint: true,
        resume: true,
        closed_inbound: Some("private-only".into()),
        bind_all_interfaces: true,
        endpoint_revoke: true,
        renew: true,
        screen: true,
        screen_stream: true,
        screen_vnc: true,
        daemon: true,
        upload_tar: true,
    };
    let all = serde_json::to_value(all).unwrap();
    // `describe` says these two beside its `capabilities`, not in them.
    let mut hub = hub_capabilities();
    hub.extend(["fields".to_owned(), "create".to_owned()]);
    assert_eq!(keys(&all), hub, "PlaceCapabilities is what the hub reads from `describe`");

    let schema = schema();
    let listed = &schema["$defs"]["place_capabilities"];
    assert_eq!(strings(&listed["propertyNames"]["enum"]), hub, "the schema takes the hub's capabilities");
    assert_eq!(keys(&listed["properties"]), hub, "the schema describes the hub's capabilities");

    let path = pill_dir().join("docs/plugins/place.md");
    let guide = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let bullet = Regex::new(r"(?ms)^- \*\*capabilities\*\*.*?^- \*\*").unwrap();
    let bullet = bullet.find(&guide).unwrap_or_else(|| panic!("{} has a `capabilities` bullet", path.display())).as_str();
    for key in &hub {
        assert!(bullet.contains(&format!("`{key}`")), "place.md's `capabilities` says `{key}`");
    }

    let cases = Cases { validator: Validator::new(&schema) };
    cases.valid("a place that says every capability", place(), |m| m["capabilities"] = all.clone());
}

#[test]
fn a_token_audience_is_an_https_address_a_name_or_one_for_any_uuid() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let with = |audiences: Value| {
        move |m: &mut Value| {
            m["auth"]["remote_mcp_oauth"] = json!({ "token_audiences": audiences.clone() });
            m["permissions"] = json!({ "network": ["mcp.example.com", "id.example.com"] });
        }
    };
    cases.valid("an audience on a declared host", remote(), with(json!(["https://id.example.com/resources"])));
    cases.valid("no audiences", remote(), with(json!([])));
    // A name that is no address is a built-in's alone. The schema's pattern
    // is one for all, so in any other plugin the manifest's own check alone
    // refuses it.
    let built_in = || {
        let mut m = remote();
        m["built_in"] = json!(true);
        m["summary"] = json!("Files on Example's server");
        m["setup_url"] = json!("https://example.com/docs");
        m
    };
    let longest = "a".repeat(128);
    for name in ["elevenlabs-api", "a", "Some_API-2", longest.as_str()] {
        cases.valid("a built-in's name that is no address", built_in(), with(json!([name])));
        let mut own = remote();
        with(json!([name]))(&mut own);
        assert!(cases.validator.validate(&own).is_empty(), "{name}");
        let why = rust_verdict(&own).unwrap().unwrap_err();
        assert!(why.contains("is not an https:// address"), "{name}: {why}");
    }
    // So is one that stands for any UUID, up to the longest scheme and name.
    let for_uuid = |scheme: usize, name: usize| format!("{}:{}/{{uuid}}", "a".repeat(scheme), "a".repeat(name));
    let (longest_name, longest) = (for_uuid(3, 87), for_uuid(32, 87));
    for audience in ["ari:cloud:rovo::site/{uuid}", "ari:cloud:jira::site/{uuid}", "ari:cloud:confluence::site/{uuid}", "urn:x/{uuid}", longest_name.as_str(), longest.as_str()] {
        cases.valid("a built-in's audience for any UUID", built_in(), with(json!([audience])));
        let mut own = remote();
        with(json!([audience]))(&mut own);
        assert!(cases.validator.validate(&own).is_empty(), "{audience}");
        let why = rust_verdict(&own).unwrap().unwrap_err();
        assert!(why.contains("has a placeholder"), "{audience}: {why}");
    }
    let too_long = "a".repeat(129);
    let (name_too_long, scheme_too_long) = (for_uuid(3, 88), for_uuid(33, 1));
    for (what, audience) in [
        ("a name too long before the UUID", name_too_long.as_str()),
        ("a scheme too long before the UUID", scheme_too_long.as_str()),
        ("an address for any UUID", "https://example.com/{uuid}"),
        ("a UUID alone", "{uuid}"),
        ("no name before the UUID", "ari:/{uuid}"),
        ("a name of a colon alone", "ari::/{uuid}"),
        ("a name that ends in a colon", "ari:cloud:rovo::/{uuid}"),
        ("a scheme of one letter", "a:b/{uuid}"),
        ("an upper-case scheme", "ARI:cloud:rovo::site/{uuid}"),
        ("another placeholder", "ari:cloud:rovo::site/{x}"),
        ("two placeholders", "ari:cloud:{uuid}::site/{uuid}"),
        ("a wildcard for the UUID", "ari:cloud:rovo::site/*"),
        ("more after the UUID", "ari:cloud:rovo::site/{uuid}/x"),
        ("a path before the UUID", "ari:cloud:rovo::a/b/{uuid}"),
        ("one site written out", "ari:cloud:rovo::site/0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9"),
        ("a scheme and a name", "a:b"),
        ("a bare host", "oauth.zoom.us"),
        ("a bare path", "a/b"),
        ("a bare wildcard", "*"),
        ("a name with a wildcard", "elevenlabs-*"),
        ("a bare placeholder", "{x}"),
        ("a URN", "urn:example:api"),
        ("a name that starts with a hyphen", "-bad"),
        ("a name with a space", "a b"),
        ("a name too long", too_long.as_str()),
        ("a wildcard host", "https://*.example.com/resources"),
        ("a wildcard path", "https://id.example.com/*"),
        ("plain HTTP", "http://id.example.com/resources"),
        ("an empty audience", ""),
        ("a user", "https://u@id.example.com/resources"),
        ("a query", "https://id.example.com/resources?x=1"),
        ("a fragment", "https://id.example.com/resources#f"),
        ("a placeholder", "https://{host}/resources"),
    ] {
        for base in [remote(), built_in()] {
            cases.refused(what, base, with(json!([audience])), "/auth/remote_mcp_oauth/token_audiences/0", "pattern");
        }
    }
    cases.refused("an audience listed twice", remote(), with(json!(["https://id.example.com/r", "https://id.example.com/r"])), "/auth/remote_mcp_oauth/token_audiences", "uniqueItems");
    cases.refused("one audience, not a list", remote(), with(json!("https://id.example.com/r")), "/auth/remote_mcp_oauth/token_audiences", "type");
}

/// A `sibling_audiences` entry names its server, its audience and, where it
/// pins one, its issuer, each an address written out whole. That only a
/// built-in lists any is the manifest's own check's alone to say: the schema
/// cannot tell who ships one.
#[test]
fn a_sibling_audience_is_one_servers_and_its_addresses_are_written_out_whole() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let at = "/auth/remote_mcp_oauth/sibling_audiences";
    let with = |pairs: Value| {
        move |m: &mut Value| {
            m["auth"]["remote_mcp_oauth"] = json!({ "sibling_audiences": pairs.clone() });
            m["permissions"] = json!({ "network": ["mcp.example.com", "aud.example.com", "id.example.net"] });
        }
    };
    let built_in = || {
        let mut m = remote();
        m["built_in"] = json!(true);
        m["summary"] = json!("Files on Example's server");
        m["setup_url"] = json!("https://example.com/docs");
        m
    };
    let pair = json!({ "resource": "https://mcp.example.com/mcp", "audience": "https://aud.example.com" });
    let mut pinned = pair.clone();
    pinned["issuer"] = json!("https://id.example.net/");
    for pairs in [json!([pair]), json!([pinned])] {
        cases.valid("a built-in's sibling audience", built_in(), with(pairs.clone()));
        let mut own = remote();
        with(pairs)(&mut own);
        assert!(cases.validator.validate(&own).is_empty());
        let why = rust_verdict(&own).unwrap().unwrap_err();
        assert!(why.contains("sibling_audiences is a built-in's alone"), "{why}");
    }
    cases.valid("no sibling audiences", remote(), with(json!([])));
    for name in ["resource", "audience", "issuer"] {
        for (what, url) in [
            ("a wildcard host", "https://*.example.com"),
            ("a wildcard path", "https://aud.example.com/*"),
            ("plain HTTP", "http://aud.example.com"),
            ("a bare host", "aud.example.com"),
            ("a name that is no address", "elevenlabs-api"),
            ("an audience for any UUID", "ari:cloud:jira::site/{uuid}"),
            ("a user", "https://u@aud.example.com"),
            ("a query", "https://aud.example.com?x=1"),
            ("a fragment", "https://aud.example.com#f"),
            ("a placeholder", "https://{host}"),
            ("an empty address", ""),
        ] {
            let mut bad = pinned.clone();
            bad[name] = json!(url);
            cases.refused(&format!("{what} as its {name}"), built_in(), with(json!([bad])), &format!("{at}/0/{name}"), "pattern");
        }
    }
    for (what, missing) in [("no server", json!({ "audience": "https://aud.example.com" })), ("no audience", json!({ "resource": "https://mcp.example.com/mcp" }))] {
        cases.refused(what, built_in(), with(json!([missing])), &format!("{at}/0"), "required");
    }
    cases.refused("one pair listed twice", built_in(), with(json!([pair, pair])), at, "uniqueItems");
    cases.refused("one pair, not a list", built_in(), with(pair.clone()), at, "type");
    cases.refused("an audience alone", built_in(), with(json!(["https://aud.example.com"])), &format!("{at}/0"), "type");
}

/// A field for an app the member makes says what to tick by level, as a
/// secret does.
#[test]
fn a_fields_permissions_are_listed_by_level() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let ticks = |permissions: Value| {
        move |m: &mut Value| {
            m["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
            m["auth"]["fields"] = json!([{ "name": "client_id", "label": "Client ID", "create_url": "https://example.com/apps", "permissions": permissions }]);
        }
    };
    let at = "/auth/fields/0/permissions";
    cases.valid("a field's permissions by level", remote(), ticks(json!({ "read_only": ["files.read"], "standard": ["files.read", "files.write"] })));
    cases.refused("a field's permissions at no level", remote(), ticks(json!({})), at, "minProperties");
    cases.refused("a field's permissions, none at a level", remote(), ticks(json!({ "read_only": [] })), &format!("{at}/read_only"), "minItems");
    cases.refused("a field's permission listed twice", remote(), ticks(json!({ "standard": ["files.read", "files.read"] })), &format!("{at}/standard"), "uniqueItems");
}

#[test]
fn a_fallback_redirect_address_is_a_built_ins_alone() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let own = |spec: Value| move |m: &mut Value| m["auth"]["remote_mcp_oauth"] = spec.clone();
    let fallback = "http://localhost:51200/callback";
    cases.refused("an owner's plugin with a fallback address", remote(), own(json!({ "registration": "byo_client", "client_id": "pill", "fallback_redirect_uri": fallback })), "/auth/remote_mcp_oauth/fallback_redirect_uri", "false");
}

#[test]
fn require_granted_scope_is_only_for_read_only_held_by_scopes() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let with = |spec: Value| {
        move |m: &mut Value| {
            m["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
            m["auth"]["remote_mcp_oauth"] = spec.clone();
        }
    };
    let levels = json!({ "read_only": ["files.read"], "standard": ["files.read", "files.write"] });
    for enforcement in ["oauth_scopes", "both"] {
        cases.valid(&format!("required under {enforcement}"), remote(), with(json!({ "scopes": levels, "read_only_enforcement": enforcement, "require_granted_scope": true })));
        cases.valid(&format!("not required under {enforcement}"), remote(), with(json!({ "scopes": levels, "read_only_enforcement": enforcement, "require_granted_scope": false })));
    }
    cases.valid("false, with tool annotations", remote(), with(json!({ "require_granted_scope": false })));
    cases.refused("required with tool annotations", remote(), with(json!({ "read_only_enforcement": "tool_annotations", "require_granted_scope": true })), "/auth/remote_mcp_oauth/read_only_enforcement", "enum");
    cases.refused("required with no enforcement named", remote(), with(json!({ "scopes": levels, "require_granted_scope": true })), "/auth/remote_mcp_oauth", "required");
    cases.refused("required as text", remote(), with(json!({ "scopes": levels, "read_only_enforcement": "both", "require_granted_scope": "true" })), "/auth/remote_mcp_oauth/require_granted_scope", "type");
}

#[test]
fn a_hosted_sign_ins_extra_params_are_plain_and_never_its_own() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let with = |params: Value| move |m: &mut Value| m["auth"]["remote_mcp_oauth"] = json!({ "extra_params": params.clone() });
    let at = "/auth/remote_mcp_oauth/extra_params";
    let some = |n: usize| -> Value { (0..n).map(|i| (format!("p{i}"), json!("x"))).collect::<serde_json::Map<_, _>>().into() };
    cases.valid("an offline sign-in", remote(), with(json!({ "token_access_type": "offline" })));
    cases.valid("eight", remote(), with(some(8)));
    cases.refused("nine", remote(), with(some(9)), at, "maxProperties");
    cases.refused("a name in capitals", remote(), with(json!({ "Prompt": "x" })), &format!("{at}/Prompt"), "propertyNames");
    for own in pill_plugin::integration::REMOTE_MCP_OAUTH_OWN_PARAMS {
        cases.refused(own, remote(), with(json!({ *own: "x" })), &format!("{at}/{own}"), "propertyNames");
    }
    cases.refused("a value that adds a parameter", remote(), with(json!({ "prompt": "a&state=x" })), &format!("{at}/prompt"), "pattern");
    cases.refused("a value that is not text", remote(), with(json!({ "prompt": true })), &format!("{at}/prompt"), "type");
}

/// Each `extra_params` of the schema reserves exactly the names its check
/// does, and its description says every one of them; so do the guide's.
#[test]
fn the_schema_reserves_the_sign_ins_own_parameters_by_name_and_in_words() {
    use pill_plugin::integration::{OAUTH_OWN_PARAMS, REMOTE_MCP_OAUTH_OWN_PARAMS};
    let schema = schema();
    let guide = std::fs::read_to_string(pill_dir().join(GUIDES[0])).unwrap();
    let rows: Vec<&str> = guide.lines().filter(|line| line.starts_with("| `extra_params` |")).collect();
    assert_eq!(rows.len(), 2, "one for each sign-in");
    for (def, own, row) in [("integration_oauth", OAUTH_OWN_PARAMS, rows[0]), ("remote_mcp_oauth_spec", REMOTE_MCP_OAUTH_OWN_PARAMS, rows[1])] {
        let params = &schema["$defs"][def]["properties"]["extra_params"];
        let reserved: Vec<&str> = params["propertyNames"]["not"]["enum"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect();
        assert_eq!(reserved, own, "{def}");
        let said = params["description"].as_str().unwrap();
        for name in own {
            assert!(said.contains(&format!("`{name}`")) && row.contains(&format!("`{name}`")), "{def} does not say {name}");
        }
    }
}

/// A hosted sign-in never reads `auth.oauth`, so it takes none.
#[test]
fn a_hosted_sign_in_takes_no_oauth_block() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let block = json!({ "authorize_url": "https://vendor.example.com/authorize", "token_url": "https://vendor.example.com/token", "client_id": "app" });
    cases.refused("an oauth block beside a hosted sign-in", remote(), |m| m["auth"]["oauth"] = block.clone(), "/auth/oauth", "false");
}

/// `auth.oauth.authorize_url` takes no query and no fragment, and
/// `audience` is a parameter of that sign-in's; the other addresses, and
/// every other templated link, are as they were.
#[test]
fn a_sign_in_address_has_no_query_and_no_fragment() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let with = |key: &'static str, value: Value| {
        move |m: &mut Value| {
            m["auth"] = json!({ "flow": "oauth_pkce", "oauth": { "authorize_url": "https://example.com/authorize", "token_url": "https://example.com/token", "client_id": "pill" } });
            m["auth"]["oauth"][key] = value.clone();
        }
    };
    for smuggled in ["?x=1", "?", "#", "?request_uri=https%3A%2F%2Fevil.example%2Fro", "?response_mode=fragment", "?client_id=EVIL#"] {
        cases.refused(smuggled, template(), with("authorize_url", json!(format!("https://example.com/authorize{smuggled}"))), "/auth/oauth/authorize_url", "pattern");
    }
    cases.valid("a token address with a query", template(), with("token_url", json!("https://example.com/token?tenant=t1")));
    cases.valid("an audience", template(), with("extra_params", json!({ "audience": "api.atlassian.com" })));
    for own in pill_plugin::integration::OAUTH_OWN_PARAMS {
        cases.refused(own, template(), with("extra_params", json!({ *own: "x" })), &format!("/auth/oauth/extra_params/{own}"), "propertyNames");
    }
}

#[test]
fn remote_mcps_run_no_program() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    cases.refused("a program called by the hub itself", template(), |m| m["runtime"]["execution_locality"] = json!("hub_direct"), "/runtime/execution_locality", "not");
    cases.refused("a remote MCP run on a node", remote(), |m| m["runtime"]["execution_locality"] = json!("any_node"), "/runtime/execution_locality", "const");
    for (field, value) in [("command", json!("npx")), ("args", json!(["-y"])), ("blocked_subcommands", json!([["x"]])), ("requires_socket_gate", json!(false)), ("block_dotted_flags", json!(false)), ("block_dotted_flags", json!(true)), ("normalize_blocked_flags", json!(false)), ("normalize_blocked_flags", json!(true)), ("argparse_clusters", json!(false)), ("argparse_clusters", json!(true)), ("block_bare_env_vars", json!(false)), ("block_bare_env_vars", json!(true)), ("block_coder_paths", json!(false)), ("block_coder_paths", json!(true)), ("block_ffmpeg_paths", json!(false))] {
        cases.refused(&format!("a remote MCP with {field}"), remote(), |m| m["runtime"][field] = value.clone(), &format!("/runtime/{field}"), "false");
    }
    // On, it also asks for `block_coder_paths`, which a remote MCP never has.
    let mut on = remote();
    on["runtime"]["block_ffmpeg_paths"] = json!(true);
    let wrong = cases.validator.validate(&on);
    assert!(wrong.iter().any(|w| w.at == "/runtime/block_ffmpeg_paths" && w.keyword == "false"), "a remote MCP with block_ffmpeg_paths on: {}", list(&wrong));
    assert!(matches!(rust_verdict(&on), Some(Err(_))), "IntegrationManifest::check refuses it too");
    // Fixed headers: a hosted server's alone, plain names no one else sets,
    // values written out.
    let with = |headers: Value| move |m: &mut Value| m["runtime"]["remote_mcp_headers"] = headers.clone();
    let at = "/runtime/remote_mcp_headers";
    cases.valid("a vendor's own switch", remote(), with(json!({ "x-vendor-mode": "split", "x": "a b; c=\"d|e~\"" })));
    cases.refused("fixed headers for a program", template(), with(json!({ "x-vendor-mode": "split" })), at, "false");
    for name in ["authorization", "x-api-key", "cookie", "host", "content-type", "transfer-encoding", "mcp-session-id", "proxy-x", "sec-x", "X-Vendor", "x-", "1x", "x y", "x:y", "x\r\ny", ""] {
        cases.refused(&format!("the fixed header {name:?}"), remote(), with(json!({ name: "on" })), &format!("{at}/{name}"), "propertyNames");
    }
    for value in [" on", "on ", "a\r\nb: 1", "on\n", "a\tb", "\u{e9}", "{token}", "a}"] {
        cases.refused(&format!("the fixed value {value:?}"), remote(), with(json!({ "x-a": value })), "/runtime/remote_mcp_headers/x-a", "pattern");
    }
    cases.refused("a fixed value too long", remote(), with(json!({ "x-a": "v".repeat(257) })), "/runtime/remote_mcp_headers/x-a", "maxLength");
    let many: serde_json::Map<String, Value> = (0..17).map(|n| (format!("x-vendor-{n}"), json!("on"))).collect();
    cases.refused("seventeen fixed headers", remote(), with(Value::Object(many)), at, "maxProperties");
    cases.refused("a remote MCP over plain HTTP", remote(), |m| m["runtime"]["remote_mcp_url"] = json!("http://mcp.example.com/mcp"), "/runtime/remote_mcp_url", "pattern");
    cases.refused("a program signed in by a remote MCP's OAuth", template(), |m| m["auth"]["flow"] = json!("remote_mcp_oauth"), "/runtime/mode", "const");
    // A hosted server's API key is proved by the hub's own tool call, never a
    // program's arguments.
    cases.refused(
        "a remote MCP's key proved by a program",
        remote(),
        |m| m["auth"] = json!({ "flow": "api_key_guided", "secrets": [{ "name": "key", "env": "EXAMPLE_KEY", "label": "Key" }], "test_args": ["whoami"] }),
        "/auth/test_args",
        "false",
    );
    let keyed = |m: &mut Value| {
        m["auth"] = json!({
            "flow": "api_key_guided",
            "secrets": [{ "name": "key", "env": "EXAMPLE_KEY", "label": "Key" }],
            "test_mcp_tool": { "name": "list_things", "arguments": {} },
            "remote_mcp_api_key": { "read_only_enforcement": "tool_allowlist", "read_only_tools": ["list_things"] }
        });
    };
    cases.valid("a remote MCP with a pasted key", remote(), keyed);
    cases.valid("a remote MCP's key in an allowlisted header", remote(), |m| {
        keyed(m);
        m["auth"]["remote_mcp_api_key"] = json!({ "header": "x-api-key" });
    });
    for scheme in ["bearer", "api_key"] {
        cases.valid("a remote MCP's key after an allowlisted scheme", remote(), |m| {
            keyed(m);
            m["auth"]["remote_mcp_api_key"]["auth_scheme"] = json!(scheme);
        });
        cases.valid("the same, its header written out", remote(), |m| {
            keyed(m);
            m["auth"]["remote_mcp_api_key"] = json!({ "header": "authorization", "auth_scheme": scheme });
        });
        cases.refused(
            "a scheme in a header that carries the key bare",
            remote(),
            |m| {
                keyed(m);
                m["auth"]["remote_mcp_api_key"] = json!({ "header": "x-api-key", "auth_scheme": scheme });
            },
            "/auth/remote_mcp_api_key/auth_scheme",
            "false",
        );
    }
    cases.refused(
        "a remote MCP's key after another scheme",
        remote(),
        |m| {
            keyed(m);
            m["auth"]["remote_mcp_api_key"]["auth_scheme"] = json!("basic");
        },
        "/auth/remote_mcp_api_key/auth_scheme",
        "enum",
    );
    cases.refused(
        "a remote MCP's key in a cookie",
        remote(),
        |m| {
            keyed(m);
            m["auth"]["remote_mcp_api_key"]["header"] = json!("cookie");
        },
        "/auth/remote_mcp_api_key/header",
        "enum",
    );
    cases.refused(
        "an allowlist that names no tools",
        remote(),
        |m| {
            keyed(m);
            m["auth"]["remote_mcp_api_key"].as_object_mut().unwrap().remove("read_only_tools");
        },
        "/auth/remote_mcp_api_key",
        "required",
    );
    cases.refused(
        "read-only tools held by annotations",
        remote(),
        |m| {
            keyed(m);
            m["auth"]["remote_mcp_api_key"]["read_only_enforcement"] = json!("tool_annotations");
        },
        "/auth/remote_mcp_api_key/read_only_tools",
        "false",
    );
    cases.refused(
        "a key's header in another case",
        remote(),
        |m| {
            keyed(m);
            m["auth"]["remote_mcp_api_key"] = json!({ "header": "X-API-Key" });
        },
        "/auth/remote_mcp_api_key/header",
        "enum",
    );
    cases.refused(
        "a hosted OAuth sign-in proved by a tool call",
        remote(),
        |m| m["auth"]["test_mcp_tool"] = json!({ "name": "list_things" }),
        "/auth/flow",
        "const",
    );
    cases.refused(
        "a key's header on an OAuth sign-in",
        remote(),
        |m| m["auth"]["remote_mcp_api_key"] = json!({}),
        "/auth/flow",
        "const",
    );
    cases.refused("a remote MCP that runs a command for its trigger", remote(), |m| m["triggers"] = json!([stream_trigger()]), "/triggers/0/kind", "const");
    cases.valid("a remote MCP whose trigger polls a tool", remote(), |m| m["triggers"] = json!([tool_trigger()]));
    let polled = |what: &str, change: &dyn Fn(&mut Value), at: &str, keyword: &str| {
        cases.refused(
            what,
            remote(),
            |m| {
                m["triggers"] = json!([tool_trigger()]);
                change(&mut m["triggers"][0]);
            },
            at,
            keyword,
        );
    };
    polled("a tool's poll that names no tool", &|t| drop(t.as_object_mut().unwrap().remove("tool_name")), "/triggers/0", "required");
    polled("a tool's poll with a command", &|t| t["command_args"] = json!(["list"]), "/triggers/0/command_args", "false");
    polled("a tool's poll with a command's empty answer", &|t| t["empty_exit"] = json!({ "code": 1, "stderr_contains": "none" }), "/triggers/0/empty_exit", "false");
    polled("a tool's poll with nothing to know an event by", &|t| drop(t.as_object_mut().unwrap().remove("dedupe_key")), "/triggers/0", "anyOf");
    cases.refused("a command's trigger that names a tool", template(), |m| m["triggers"][0]["tool_name"] = json!("list_items"), "/triggers/0/tool_name", "false");
    cases.refused("an official remote MCP run as a CLI", template(), |m| m["tier"] = json!("official_remote_mcp"), "/runtime/mode", "const");
    cases.refused(
        "an open-source CLI run as an MCP server",
        template(),
        |m| {
            m["tier"] = json!("open_source_cli");
            m["runtime"]["mode"] = json!("stdio_mcp");
            // Its triggers are a command's, which an MCP server has none of.
            m.as_object_mut().unwrap().remove("triggers");
        },
        "/runtime/mode",
        "const",
    );
    cases.refused(
        "a macOS-only program on Linux",
        template(),
        |m| {
            m["runtime"]["execution_locality"] = json!("macos_node_only");
            m["runtime"]["os_support"] = json!(["linux"]);
        },
        "/runtime/os_support",
        "contains",
    );
    cases.valid("a macOS-only program", template(), |m| {
        m["runtime"]["execution_locality"] = json!("macos_node_only");
        m["runtime"]["os_support"] = json!(["macos"]);
    });
    cases.refused(
        "a keychain namespace no variable names",
        template(),
        |m| m["profiles"] = json!({ "multi_profile": true, "isolation": "keychain_namespace" }),
        "",
        "anyOf",
    );
    cases.valid("a remote MCP's token sets", remote(), |m| m["profiles"] = json!({ "multi_profile": true, "isolation": "oauth_token_set" }));
}

/// `runtime.block_dotted_flags` (`itm_01M9SP7G86TJJTMJSEVA6TVFNJ`): a
/// boolean for a local program, never a remote MCP's (above).
#[test]
fn dotted_flags_are_blocked_by_a_boolean() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for on in [true, false] {
        cases.valid(&format!("block_dotted_flags {on}"), template(), |m| m["runtime"]["block_dotted_flags"] = json!(on));
    }
    for value in [json!("true"), json!(1), json!([true])] {
        cases.refused(&format!("block_dotted_flags {value}"), template(), |m| m["runtime"]["block_dotted_flags"] = value.clone(), "/runtime/block_dotted_flags", "type");
    }
}

/// `runtime.normalize_blocked_flags` (`itm_01MA5RBKF4PTHMCHHGBJH7RFMG`): a
/// boolean for a local program, never a remote MCP's (above).
#[test]
fn flag_spellings_are_normalized_by_a_boolean() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for on in [true, false] {
        cases.valid(&format!("normalize_blocked_flags {on}"), template(), |m| m["runtime"]["normalize_blocked_flags"] = json!(on));
    }
    for value in [json!("true"), json!(1), json!([true])] {
        cases.refused(&format!("normalize_blocked_flags {value}"), template(), |m| m["runtime"]["normalize_blocked_flags"] = value.clone(), "/runtime/normalize_blocked_flags", "type");
    }
}

/// `runtime.argparse_clusters` (`itm_01MAC4HQ3Y1Z4RXS34BRRC0BND`): a
/// boolean for a local program, never a remote MCP's (above).
#[test]
fn older_argparse_clusters_are_read_by_a_boolean() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for on in [true, false] {
        cases.valid(&format!("argparse_clusters {on}"), template(), |m| m["runtime"]["argparse_clusters"] = json!(on));
    }
    for value in [json!("true"), json!(1), json!([true])] {
        cases.refused(&format!("argparse_clusters {value}"), template(), |m| m["runtime"]["argparse_clusters"] = value.clone(), "/runtime/argparse_clusters", "type");
    }
}

/// `runtime.block_bare_env_vars` (`#19298` Review 2 m2) and
/// `runtime.block_coder_paths` (`#25091` Step 4): booleans for a local
/// program, never a remote MCP's (above).
#[test]
fn bare_variables_and_coder_paths_are_blocked_by_a_boolean() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for field in ["block_bare_env_vars", "block_coder_paths", "block_ffmpeg_paths"] {
        for on in [true, false] {
            // The template's trigger left out: coder paths never go with one (below).
            cases.valid(&format!("{field} {on}"), template(), |m| {
                if field == "block_ffmpeg_paths" {
                    m["runtime"]["block_coder_paths"] = json!(true);
                }
                m["runtime"][field] = json!(on);
                m["triggers"] = json!([]);
            });
        }
        for value in [json!("true"), json!(1), json!([true])] {
            cases.refused(&format!("{field} {value}"), template(), |m| m["runtime"][field] = value.clone(), &format!("/runtime/{field}"), "type");
        }
    }
}

/// `#51068` N1: `runtime.block_coder_paths: true` and `triggers` are never
/// combined (a trigger runs its program unattended on words a service
/// sends back); the schema and `IntegrationManifest::check` refuse it
/// alike. Off, or with no trigger, either is fine.
#[test]
fn coder_paths_are_never_combined_with_triggers() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    assert!(!template()["triggers"].as_array().unwrap().is_empty(), "the template has a trigger");
    cases.refused("block_coder_paths with a trigger", template(), |m| m["runtime"]["block_coder_paths"] = json!(true), "/triggers", "maxItems");
    cases.valid("block_coder_paths off with a trigger", template(), |m| m["runtime"]["block_coder_paths"] = json!(false));
    cases.valid("block_coder_paths with no trigger", template(), |m| {
        m["runtime"]["block_coder_paths"] = json!(true);
        m.as_object_mut().unwrap().remove("triggers");
    });
    cases.valid("block_bare_env_vars with a trigger", template(), |m| m["runtime"]["block_bare_env_vars"] = json!(true));
}

/// `runtime.block_ffmpeg_paths: true` only adds to `block_coder_paths: true`,
/// and is refused without it, as by `IntegrationManifest::check`.
#[test]
fn ffmpeg_paths_are_never_blocked_without_coder_paths() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    cases.refused("block_ffmpeg_paths alone", template(), |m| m["runtime"]["block_ffmpeg_paths"] = json!(true), "/runtime", "required");
    cases.refused("block_ffmpeg_paths with block_coder_paths off", template(), |m| {
        m["runtime"]["block_ffmpeg_paths"] = json!(true);
        m["runtime"]["block_coder_paths"] = json!(false);
    }, "/runtime/block_coder_paths", "const");
    cases.valid("block_ffmpeg_paths off alone", template(), |m| m["runtime"]["block_ffmpeg_paths"] = json!(false));
}

/// Fix Wave L7-A: `runtime.run_folder` is one of two words for an audited
/// built-in CLI, never a custom plugin's, an MCP server's or a remote one's;
/// the schema and `IntegrationManifest::check` refuse it alike.
#[test]
fn a_run_folder_is_an_audited_built_in_clis_word() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    // One Pill ships, as it is.
    let pandoc = || read_json(&pill_dir().join("plugins/integrations/pandoc/pill-plugin.json"));
    for word in ["thread", "thread_or_profile"] {
        cases.valid(&format!("run_folder {word}"), pandoc(), |m| m["runtime"]["run_folder"] = json!(word));
        cases.refused(&format!("a custom plugin with run_folder {word}"), template(), |m| m["runtime"]["run_folder"] = json!(word), "/runtime/run_folder", "false");
        cases.refused(&format!("a remote MCP with run_folder {word}"), remote(), |m| m["runtime"]["run_folder"] = json!(word), "/runtime/run_folder", "false");
        cases.refused(
            &format!("a stdio MCP server with run_folder {word}"),
            template(),
            |m| {
                m["runtime"]["mode"] = json!("stdio_mcp");
                m.as_object_mut().unwrap().remove("triggers");
                m["runtime"]["run_folder"] = json!(word);
            },
            "/runtime/run_folder",
            "false",
        );
    }
    cases.refused("a run_folder of its own making", pandoc(), |m| m["runtime"]["run_folder"] = json!("/tmp"), "/runtime/run_folder", "enum");
}

/// `runtime.remote_browser` is an audited built-in CLI's switch, never a
/// custom plugin's, an MCP server's or a remote one's.
#[test]
fn a_remote_browser_is_an_audited_built_in_clis_switch() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let browser = || read_json(&pill_dir().join("plugins/integrations/agent-browser/pill-plugin.json"));
    cases.valid("the one Pill ships", browser(), |m| assert_eq!(m["runtime"]["remote_browser"], json!(true)));
    cases.valid("left out", browser(), |m| drop(m["runtime"].as_object_mut().unwrap().remove("remote_browser")));
    cases.refused("a word", browser(), |m| m["runtime"]["remote_browser"] = json!("yes"), "/runtime/remote_browser", "type");
    cases.refused("a custom plugin", template(), |m| m["runtime"]["remote_browser"] = json!(true), "/runtime/remote_browser", "false");
    cases.refused("a remote MCP", remote(), |m| m["runtime"]["remote_browser"] = json!(true), "/runtime/remote_browser", "false");
    cases.refused("given files", browser(), |m| m["runtime"]["allow_input_files"] = json!(true), "/runtime/remote_browser", "const");
    cases.valid("given none", browser(), |m| m["runtime"]["allow_input_files"] = json!(false));
}

/// A run given files starts where they are put: `runtime.run_folder` is
/// never beside `runtime.allow_input_files: true`, which the schema and
/// `IntegrationManifest::check` refuse alike.
#[test]
fn a_run_folder_is_never_beside_input_files() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let pandoc = || read_json(&pill_dir().join("plugins/integrations/pandoc/pill-plugin.json"));
    for word in ["thread", "thread_or_profile"] {
        let with = |on: bool| {
            move |m: &mut Value| {
                m["runtime"]["run_folder"] = json!(word);
                m["runtime"]["allow_input_files"] = json!(on);
            }
        };
        cases.valid(&format!("run_folder {word}, given no files"), pandoc(), with(false));
        cases.refused(&format!("run_folder {word} with allow_input_files"), pandoc(), with(true), "/runtime/run_folder", "false");
    }
}

/// INT-10 N1: `runtime.allow_read_only_stdin` is a boolean for a CLI
/// alone, never an MCP server's either way, and `true` only where the
/// levels it names offer `read_only` (or it names none); the schema and
/// `IntegrationManifest::check` refuse it alike.
#[test]
fn read_only_stdin_is_a_clis_boolean_at_a_level_it_offers() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for on in [true, false] {
        cases.valid(&format!("allow_read_only_stdin {on}"), template(), |m| m["runtime"]["allow_read_only_stdin"] = json!(on));
        cases.refused(&format!("a remote MCP with allow_read_only_stdin {on}"), remote(), |m| m["runtime"]["allow_read_only_stdin"] = json!(on), "/runtime/allow_read_only_stdin", "false");
        cases.refused(
            &format!("a stdio MCP server with allow_read_only_stdin {on}"),
            template(),
            |m| {
                m["runtime"]["mode"] = json!("stdio_mcp");
                m.as_object_mut().unwrap().remove("triggers");
                m["runtime"]["allow_read_only_stdin"] = json!(on);
            },
            "/runtime/allow_read_only_stdin",
            "false",
        );
    }
    for value in [json!("true"), json!(1), json!([true])] {
        cases.refused(&format!("allow_read_only_stdin {value}"), template(), |m| m["runtime"]["allow_read_only_stdin"] = value.clone(), "/runtime/allow_read_only_stdin", "type");
    }
    cases.valid("an opt-in naming no levels", template(), |m| {
        m["runtime"].as_object_mut().unwrap().remove("capability_tiers");
        m["runtime"]["allow_read_only_stdin"] = json!(true);
    });
    cases.valid("no opt-in where read_only is not offered", template(), |m| {
        m["runtime"]["capability_tiers"] = json!(["standard", "admin"]);
        m["runtime"]["allow_read_only_stdin"] = json!(false);
    });
    cases.refused(
        "an opt-in where read_only is not offered",
        template(),
        |m| {
            m["runtime"]["capability_tiers"] = json!(["standard", "admin"]);
            m["runtime"]["allow_read_only_stdin"] = json!(true);
        },
        "/runtime/capability_tiers",
        "contains",
    );
    // Betterleaks' own, as shipped.
    let betterleaks = read_json(&pill_dir().join("plugins/integrations/betterleaks/pill-plugin.json"));
    assert_eq!(betterleaks["runtime"]["allow_read_only_stdin"], json!(true));
    cases.valid("Betterleaks", betterleaks, |_| {});
}

/// `runtime.allow_input_files` and `runtime.blocked_input_files`
/// (`itm_01MAV1TTW6DE80AX90GWEYV67J`, P1-1): a CLI's alone, the second only
/// with the first; the schema and `IntegrationManifest::check` refuse them
/// alike.
#[test]
fn input_files_are_a_clis_boolean_and_its_blocked_names() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for on in [true, false] {
        cases.valid(&format!("allow_input_files {on}"), template(), |m| m["runtime"]["allow_input_files"] = json!(on));
        cases.refused(&format!("a remote MCP with allow_input_files {on}"), remote(), |m| m["runtime"]["allow_input_files"] = json!(on), "/runtime/allow_input_files", "false");
        cases.refused(
            &format!("a stdio MCP server with allow_input_files {on}"),
            template(),
            |m| {
                m["runtime"]["mode"] = json!("stdio_mcp");
                m.as_object_mut().unwrap().remove("triggers");
                m["runtime"]["allow_input_files"] = json!(on);
            },
            "/runtime/allow_input_files",
            "false",
        );
    }
    cases.refused("allow_input_files as text", template(), |m| m["runtime"]["allow_input_files"] = json!("true"), "/runtime/allow_input_files", "type");
    cases.refused(
        "an opt-in where only read_only is offered",
        template(),
        |m| {
            m["runtime"]["capability_tiers"] = json!(["read_only"]);
            m["runtime"]["allow_input_files"] = json!(true);
        },
        "/runtime/capability_tiers",
        "contains",
    );
    let blocking = |entries: Value| {
        move |m: &mut Value| {
            m["runtime"]["allow_input_files"] = json!(true);
            m["runtime"]["blocked_input_files"] = entries.clone();
        }
    };
    cases.valid("names and paths from the top", template(), blocking(json!(["cloudflare.config.ts", ".a", "with space.txt", "/package.json", "/conf/a.toml"])));
    for bad in ["/", "a/b", "a/", "//a", "*.ts", "a?", "{a,b}", "a\\b", "c:a", "a ", "a\nb"] {
        cases.refused(&format!("blocked_input_files {bad:?}"), template(), blocking(json!([bad])), "/runtime/blocked_input_files/0", "pattern");
    }
    for bad in [".", "..", "/..", "/a/../b", "~", "~a"] {
        cases.refused(&format!("blocked_input_files {bad:?}"), template(), blocking(json!([bad])), "/runtime/blocked_input_files/0", "not");
    }
    cases.refused("an entry twice", template(), blocking(json!(["a", "a"])), "/runtime/blocked_input_files", "uniqueItems");
    cases.refused("blocked_input_files with no opt-in", template(), |m| m["runtime"]["blocked_input_files"] = json!(["a"]), "/runtime", "required");
    let cloudflare = read_json(&pill_dir().join("plugins/integrations/cloudflare/pill-plugin.json"));
    assert_eq!(cloudflare["runtime"]["allow_input_files"], json!(true));
    cases.valid("Cloudflare", cloudflare, |_| {});
}

/// `runtime.deny_stdin` (`itm_01MADT366ZAE6DGBED467BD085`): a boolean for
/// a CLI alone, never an MCP server's either way, and never `true` beside
/// `allow_read_only_stdin: true`; the schema and `IntegrationManifest::check`
/// refuse it alike.
#[test]
fn deny_stdin_is_a_clis_boolean_never_beside_the_read_only_opt_in() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for on in [true, false] {
        cases.valid(&format!("deny_stdin {on}"), template(), |m| m["runtime"]["deny_stdin"] = json!(on));
        cases.refused(&format!("a remote MCP with deny_stdin {on}"), remote(), |m| m["runtime"]["deny_stdin"] = json!(on), "/runtime/deny_stdin", "false");
        cases.refused(
            &format!("a stdio MCP server with deny_stdin {on}"),
            template(),
            |m| {
                m["runtime"]["mode"] = json!("stdio_mcp");
                m.as_object_mut().unwrap().remove("triggers");
                m["runtime"]["deny_stdin"] = json!(on);
            },
            "/runtime/deny_stdin",
            "false",
        );
    }
    for value in [json!("true"), json!(1), json!([true])] {
        cases.refused(&format!("deny_stdin {value}"), template(), |m| m["runtime"]["deny_stdin"] = value.clone(), "/runtime/deny_stdin", "type");
    }
    cases.valid("deny_stdin beside a read-only opt-in left off", template(), |m| {
        m["runtime"]["deny_stdin"] = json!(true);
        m["runtime"]["allow_read_only_stdin"] = json!(false);
    });
    cases.refused(
        "deny_stdin beside a read-only opt-in",
        template(),
        |m| {
            m["runtime"]["deny_stdin"] = json!(true);
            m["runtime"]["allow_read_only_stdin"] = json!(true);
        },
        "/runtime/allow_read_only_stdin",
        "const",
    );
    // Each path whole, for the merge train's guard of what tests read.
    for (folder, path) in [
        ("ffmpeg", pill_dir().join("plugins/integrations/ffmpeg/pill-plugin.json")),
        ("imagemagick", pill_dir().join("plugins/integrations/imagemagick/pill-plugin.json")),
        ("mustang", pill_dir().join("plugins/integrations/mustang/pill-plugin.json")),
        ("samtools", pill_dir().join("plugins/integrations/samtools/pill-plugin.json")),
        ("tesseract-ocr", pill_dir().join("plugins/integrations/tesseract-ocr/pill-plugin.json")),
    ] {
        let shipped = read_json(&path);
        assert_eq!(shipped["runtime"]["deny_stdin"], json!(true), "{folder}");
        cases.valid(folder, shipped, |_| {});
    }
}

/// `#20329`: `runtime.proxy_max_tier` is a level, only on a cli with a
/// `tier_subcommands` list (`#26009`: whatever `proxy_allowed` says); the
/// schema and `IntegrationManifest::check` refuse it alike. (That the
/// level is offered and every offered level up to it is listed is the Rust
/// check's alone: `integration_manifest.rs`.)
#[test]
fn a_proxy_max_tier_comes_only_with_an_allowlist() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let held = |m: &mut Value| {
        m["runtime"]["proxy_allowed"] = json!(true);
        m["runtime"]["proxy_max_tier"] = json!("read_only");
        m["runtime"]["tier_subcommands"] = json!({ "read_only": [["list"]] });
    };
    cases.valid("a read-only hold", template(), held);
    cases.valid("a standard hold", template(), |m| {
        held(m);
        m["runtime"]["proxy_max_tier"] = json!("standard");
        m["runtime"]["tier_subcommands"] = json!({ "read_only": [["list"]], "standard": [["list"], ["add"]] });
    });
    cases.valid("a hold with no opt-in", template(), |m| {
        held(m);
        m["runtime"].as_object_mut().unwrap().remove("proxy_allowed");
    });
    cases.valid("a hold its manifest says off", template(), |m| {
        held(m);
        m["runtime"]["proxy_allowed"] = json!(false);
    });
    cases.refused(
        "a hold with no allowlist",
        template(),
        |m| {
            held(m);
            m["runtime"].as_object_mut().unwrap().remove("tier_subcommands");
        },
        "/runtime",
        "required",
    );
    cases.refused(
        "a hold at no level",
        template(),
        |m| {
            held(m);
            m["runtime"]["proxy_max_tier"] = json!("owner");
        },
        "/runtime/proxy_max_tier",
        "enum",
    );
}

/// `runtime.tier_tools`: per level, an MCP server's tools by name, only
/// on one `remote_mcp` server (never a bundle) or a `stdio_mcp` one that
/// names its levels; each level 1 to 256 unique tool names. The schema and
/// `IntegrationManifest::check` refuse it alike. (That each level is
/// offered, a lower level within a higher one, the Read-only tools said in
/// one place and every probe a Read-only read are the Rust check's alone:
/// `tier_tools.rs`.)
#[test]
fn tier_tools_are_for_one_mcp_server_that_names_its_levels() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let perplexity = read_json(&pill_dir().join("plugins/integrations/perplexity/pill-plugin.json"));
    let bundle = read_json(&pill_dir().join("plugins/integrations/google-workspace/pill-plugin.json"));
    let held = |m: &mut Value| {
        m["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
        m["runtime"]["tier_tools"] = json!({ "standard": ["search", "create_page"] });
    };
    cases.valid("a hosted server's Standard list", remote(), held);
    cases.valid("a hosted server's every level", remote(), |m| {
        held(m);
        m["runtime"]["capability_tiers"] = json!(["read_only", "standard", "admin"]);
        m["runtime"]["tier_tools"] = json!({ "read_only": ["search"], "standard": ["search", "create_page"], "admin": ["search", "create_page", "delete_page"] });
    });
    cases.valid("a stdio server's lists", perplexity.clone(), |m| {
        m["runtime"]["capability_tiers"] = json!(["read_only", "standard"]);
        m["runtime"]["tier_tools"] = json!({ "read_only": ["perplexity_search"], "standard": ["perplexity_search", "perplexity_ask"] });
    });
    cases.valid("256 tools", remote(), |m| {
        held(m);
        m["runtime"]["tier_tools"]["standard"] = json!((0..256).map(|n| format!("tool_{n}")).collect::<Vec<_>>());
    });
    cases.refused(
        "tier tools on a cli",
        template(),
        |m| m["runtime"]["tier_tools"] = json!({ "standard": ["search"] }),
        "/runtime/mode",
        "enum",
    );
    cases.refused(
        "tier tools on a bundle",
        bundle,
        |m| m["runtime"]["tier_tools"] = json!({ "standard": ["search_threads"] }),
        "/runtime/remote_mcp_servers",
        "false",
    );
    cases.refused(
        "tier tools with no levels offered",
        remote(),
        |m| {
            held(m);
            m["runtime"].as_object_mut().unwrap().remove("capability_tiers");
        },
        "/runtime",
        "required",
    );
    cases.refused(
        "tier tools with an empty list of levels offered",
        remote(),
        |m| {
            held(m);
            m["runtime"]["capability_tiers"] = json!([]);
        },
        "/runtime/capability_tiers",
        "minItems",
    );
    cases.refused("no level listed", remote(), |m| {
        held(m);
        m["runtime"]["tier_tools"] = json!({});
    }, "/runtime/tier_tools", "minProperties");
    cases.refused("an unknown level", remote(), |m| {
        held(m);
        m["runtime"]["tier_tools"]["owner"] = json!(["search"]);
    }, "/runtime/tier_tools/owner", "propertyNames");
    cases.refused("a level listing nothing", remote(), |m| {
        held(m);
        m["runtime"]["tier_tools"]["standard"] = json!([]);
    }, "/runtime/tier_tools/standard", "minItems");
    cases.refused("a tool named twice", remote(), |m| {
        held(m);
        m["runtime"]["tier_tools"]["standard"] = json!(["search", "search"]);
    }, "/runtime/tier_tools/standard", "uniqueItems");
    cases.refused("257 tools", remote(), |m| {
        held(m);
        m["runtime"]["tier_tools"]["standard"] = json!((0..257).map(|n| format!("tool_{n}")).collect::<Vec<_>>());
    }, "/runtime/tier_tools/standard", "maxItems");
    for bad in ["", "two words", "a/b", "ünïcode", &"x".repeat(129)] {
        cases.refused(&format!("tool name {bad:?}"), remote(), |m| {
            held(m);
            m["runtime"]["tier_tools"]["standard"] = json!(["search", bad]);
        }, "/runtime/tier_tools/standard/1", "pattern");
    }
}

#[test]
fn the_environment_cannot_be_hijacked() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for name in ["PATH", "PSMODULEPATH", "IFS", "BASH_ENV", "ENV", "HOME", "NODE_OPTIONS", "PYTHONSTARTUP", "PYTHONPATH", "GIT_SSH_COMMAND", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "XDG_CONFIG_HOME", "do_not_track"] {
        cases.refused(&format!("an override of {name}"), template(), |m| m["runtime"]["env_overrides"][name] = json!("x"), &format!("/runtime/env_overrides/{name}"), "propertyNames");
    }
    cases.refused("a pager that runs something", template(), |m| m["runtime"]["env_overrides"]["AWS_PAGER"] = json!("less"), "/runtime/env_overrides/AWS_PAGER", "const");
    cases.valid("a pager turned off", template(), |m| m["runtime"]["env_overrides"]["AWS_PAGER"] = json!(""));
    // What pill-node keeps as the person's own (`env_reserved`) is refused
    // even emptied: the node would refuse the manifest at every run.
    for name in ["EDITOR", "VISUAL", "PAGER", "USER", "LOGNAME", "GEM_HOME", "GEM_PATH", "CLASSPATH", "GIT_CONFIG", "GIT_CONFIG_NOSYSTEM", "BUN_INSPECTOR_HOME", "PILL_THREAD_ID"] {
        cases.refused(&format!("an emptied {name}"), template(), |m| m["runtime"]["env_overrides"][name] = json!(""), &format!("/runtime/env_overrides/{name}"), "propertyNames");
    }
    cases.refused("a secret in PILL_THREAD_ID", template(), |m| m["auth"]["secrets"][0]["env"] = json!("PILL_THREAD_ID"), "/auth/secrets/0/env", "not");
    cases.refused("a secret in USER", template(), |m| m["auth"]["secrets"][0]["env"] = json!("USER"), "/auth/secrets/0/env", "not");
    cases.valid("a tool's own editor turned off", template(), |m| m["runtime"]["env_overrides"]["TOOL_EDITOR"] = json!(""));
    cases.refused("a secret in LD_PRELOAD", template(), |m| m["auth"]["secrets"][0]["env"] = json!("LD_PRELOAD"), "/auth/secrets/0/env", "not");
    cases.refused("a config folder in XDG_CONFIG_HOME", template(), |m| m["profiles"]["config_dir_env"] = json!("XDG_CONFIG_HOME"), "/profiles/config_dir_env", "not");
    cases.refused("a blocked subcommand written as a flag", template(), |m| m["runtime"]["blocked_subcommands"] = json!([["--update"]]), "/runtime/blocked_subcommands/0/0", "pattern");
    cases.refused("a program that is a shell line", template(), |m| m["runtime"]["command"] = json!("sh -c example"), "/runtime/command", "pattern");
}

#[test]
fn setup_flows_say_what_they_need() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let oauth = |flow: &str, oauth: Value| json!({ "flow": flow, "oauth": oauth });
    cases.refused("a guided key with no key", template(), |m| m["auth"]["secrets"] = json!([]), "/auth/secrets", "minItems");
    cases.refused("a guided key with no test call", template(), |m| remove_at(m, "/auth/test_args"), "/auth", "anyOf");
    cases.refused("an unknown setup flow", template(), |m| m["auth"]["flow"] = json!("magic_link"), "/auth/flow", "enum");
    cases.refused("a field the setup flow does not take", template(), |m| m["auth"]["webhook_secret"] = json!("x"), "/auth/webhook_secret", "propertyNames");
    let pkce = json!({ "authorize_url": "https://example.com/authorize", "token_url": "https://example.com/token", "client_id": "pill" });
    cases.valid("OAuth with PKCE", template(), |m| m["auth"] = oauth("oauth_pkce", pkce.clone()));
    cases.refused("PKCE with no client id", template(), |m| m["auth"] = oauth("oauth_pkce", json!({ "authorize_url": "https://example.com/authorize", "token_url": "https://example.com/token" })), "/auth/oauth", "required");
    // Its client kept by a broker, its addresses in a discovery document: a
    // built-in's alone.
    let shipped = read_json(&pill_dir().join("plugins/integrations/quickbooks/pill-plugin.json"));
    cases.valid("a client kept by a broker", shipped.clone(), |_| {});
    cases.refused("a broker with no redirect of its own", shipped.clone(), |m| remove_at(m, "/auth/oauth/redirect_uri"), "/auth/oauth", "required");
    cases.refused(
        "a broker with nowhere to send the browser",
        shipped,
        |m| {
            remove_at(m, "/auth/oauth/discovery_url");
            remove_at(m, "/auth/oauth/authorize_url");
        },
        "/auth/oauth",
        "required",
    );
    let own = |key: &'static str, value: &'static str| {
        let mut oauth = pkce.clone();
        oauth[key] = json!(value);
        oauth
    };
    cases.refused("a discovery document of an owner's plugin", template(), |m| m["auth"] = oauth("oauth_pkce", own("discovery_url", "https://example.com/.well-known/openid_configuration")), "/auth/oauth/discovery_url", "false");
    cases.refused("one in a way of several", template(), |m| m["auth"] = json!({ "providers": [{ "id": "browser", "name": "Browser", "flow": "oauth_pkce", "oauth": own("discovery_url", "https://example.com/.well-known/openid_configuration") }, { "id": "device", "name": "Device", "flow": "device_code", "login_args": ["auth", "login"] }] }), "/auth/providers/0/oauth/discovery_url", "false");
    cases.refused(
        "a broker of an owner's plugin",
        template(),
        |m| m["auth"] = oauth("oauth_pkce", json!({ "authorize_url": "https://example.com/authorize", "token_url": "https://example.com/token", "broker_url": "https://broker.example.com/x", "redirect_uri": "https://broker.example.com/x/back" })),
        "/auth/oauth/broker_url",
        "false",
    );
    let pkce_said = |used: bool| {
        move |m: &mut Value| m["auth"] = json!({ "flow": "oauth_pkce", "secrets": [{ "name": "client_secret", "env": "EXAMPLE_CLIENT_SECRET", "label": "Client secret" }], "oauth": { "authorize_url": "https://example.com/authorize", "token_url": "https://example.com/token", "client_id": "pill", "client_secret": "{client_secret}", "token_env": "EXAMPLE_ACCESS_TOKEN", "use_pkce": used }, "test_args": ["whoami"] })
    };
    cases.refused("an owner's plugin that signs in without PKCE", template(), pkce_said(false), "/auth/oauth/use_pkce", "const");
    cases.valid("one that says it uses it", template(), pkce_said(true));
    cases.refused("OAuth with no token address", template(), |m| m["auth"] = oauth("oauth_pkce", json!({ "authorize_url": "https://example.com/authorize", "client_id": "pill" })), "/auth/oauth", "required");
    cases.refused("a device code with no device address", template(), |m| m["auth"] = oauth("device_code", json!({ "token_url": "https://example.com/token" })), "/auth/oauth", "required");
    cases.valid("a device code by OAuth", template(), |m| m["auth"] = oauth("device_code", json!({ "token_url": "https://example.com/token", "device_url": "https://example.com/device" })));
    cases.valid("a device code by the tool", template(), |m| m["auth"] = json!({ "flow": "device_code", "login_args": ["auth", "login"] }));
    let pasted = |more: Value| {
        let mut auth = json!({ "flow": "oauth_pkce", "login_args": ["login"] });
        auth.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        auth
    };
    cases.valid("a code pasted to the waiting tool", template(), |m| m["auth"] = pasted(json!({ "login_stdin_code": true })));
    cases.valid("a code pasted to the tool's second step", template(), |m| m["auth"] = pasted(json!({ "login_complete_args": ["login", "{code}"] })));
    cases.refused("PKCE by the tool with nowhere for its code", template(), |m| m["auth"] = pasted(json!({ "login_stdin_code": false })), "/auth", "required");
    cases.refused("a pasted code taken both ways", template(), |m| m["auth"] = pasted(json!({ "login_stdin_code": true, "login_complete_args": ["login", "{code}"] })), "/auth", "not");
    cases.refused("a second step with no code in it", template(), |m| m["auth"] = pasted(json!({ "login_complete_args": ["login"] })), "/auth/login_complete_args", "contains");
    cases.refused("a second step with its code twice", template(), |m| m["auth"] = pasted(json!({ "login_complete_args": ["login", "{code}", "{code}"] })), "/auth/login_complete_args", "maxContains");
    let way = |args: Value| json!({ "providers": [{ "id": "browser", "name": "Google account", "flow": "oauth_pkce", "login_args": ["login"], "login_complete_args": args, "test_args": ["me"] }, { "id": "waits", "name": "Waits", "flow": "oauth_pkce", "login_args": ["login"], "login_stdin_code": true, "test_args": ["me"] }] });
    cases.valid("a way in with a second step", template(), |m| m["auth"] = way(json!(["login", "{code}"])));
    cases.refused("a way in with its code twice", template(), |m| m["auth"] = way(json!(["login", "{code}", "{code}"])), "/auth/providers/0/login_complete_args", "maxContains");
    cases.refused("a pasted code with no sign-in to start", template(), |m| m["auth"] = json!({ "flow": "oauth_pkce", "login_stdin_code": true }), "/auth", "required");
    cases.refused("a pasted code of a device code flow", template(), |m| m["auth"] = json!({ "flow": "device_code", "login_args": ["login"], "login_stdin_code": true }), "/auth", "anyOf");
    cases.refused("a device code with no way to get one", template(), |m| m["auth"] = json!({ "flow": "device_code" }), "/auth", "anyOf");
    cases.refused("a vault with no unlock", template(), |m| m["auth"] = json!({ "flow": "session_vault" }), "/auth", "required");
    cases.refused("a vault session with no variable", template(), |m| m["auth"] = json!({ "flow": "session_vault", "vault": { "unlock_args": ["unlock", "--raw"] } }), "/auth/vault", "required");
    cases.refused("a browser session with no browser", template(), |m| m["auth"] = json!({ "flow": "browser_session" }), "/auth", "required");
    cases.refused("a profile flag that is not named", template(), |m| m["profiles"] = json!({ "multi_profile": true, "isolation": "profile_flag" }), "/profiles", "required");
    cases.refused("a summary line past 120 characters", template(), |m| m["agent_hints"]["summary_line"] = json!("x".repeat(121)), "/agent_hints/summary_line", "maxLength");
    cases.valid("a note on when to recommend it", template(), |m| m["agent_hints"]["recommend_when"] = json!("Suggest it when the owner wants deploy logs or a rollback; not for DNS."));
    cases.valid("a recommend-when note of exactly 280 characters", template(), |m| m["agent_hints"]["recommend_when"] = json!("x".repeat(280)));
    cases.refused("a recommend-when note past 280 characters", template(), |m| m["agent_hints"]["recommend_when"] = json!("x".repeat(281)), "/agent_hints/recommend_when", "maxLength");
    cases.refused("an empty recommend-when note", template(), |m| m["agent_hints"]["recommend_when"] = json!(""), "/agent_hints/recommend_when", "minLength");
    cases.refused("a recommend-when note of two lines", template(), |m| m["agent_hints"]["recommend_when"] = json!("Deploys.\nLogs."), "/agent_hints/recommend_when", "pattern");
    for (name, note) in [("a C1 control", "Deploys.\u{85}Logs."), ("a line separator", "Deploys.\u{2028}Logs."), ("a paragraph separator", "Deploys.\u{2029}Logs.")] {
        cases.refused(&format!("a recommend-when note broken by {name}"), template(), |m| m["agent_hints"]["recommend_when"] = json!(note), "/agent_hints/recommend_when", "pattern");
    }
    cases.refused("a recommend-when note that is only spaces", template(), |m| m["agent_hints"]["recommend_when"] = json!("   "), "/agent_hints/recommend_when", "pattern");
    cases.refused("an unknown category", template(), |m| m["category"] = json!("games"), "/category", "enum");
    cases.refused("an unknown tier", template(), |m| m["tier"] = json!("audited_oss"), "/tier", "enum");
    cases.valid("an SPDX expression", template(), |m| m["license"] = json!("(MIT OR Apache-2.0) AND BSD-3-Clause"));
    cases.refused("a license that is not SPDX", template(), |m| m["license"] = json!("MIT; see LICENSE"), "/license", "pattern");
    cases.refused(
        "an open-source CLI under a proprietary license",
        template(),
        |m| {
            m["tier"] = json!("open_source_cli");
            m["license"] = json!("LicenseRef-Proprietary-Remote-MCP");
        },
        "/license",
        "not",
    );
}

#[test]
fn channels_keep_their_rules() {
    // The whole schema and the channel brief's slice of it alike.
    for schema in [schema(), channel_slice()] {
        let cases = Cases { validator: Validator::new(&schema) };
        cases.valid("Sendblue", channel(), |_| {});
        cases.refused("a channel without a program", channel(), |m| remove_at(m, "/run"), "", "required");
        cases.refused("a channel without addresses", channel(), |m| remove_at(m, "/capabilities/addresses"), "/capabilities", "required");
        cases.refused("a channel whose auth is one object", channel(), |m| m["auth"] = json!({ "flow": "none" }), "/auth", "type");
    }
}

#[test]
fn the_guides_links_resolve_and_cross_link() {
    let link = Regex::new(r"\[[^\]]*\]\(([^)\s]+)\)").unwrap();
    for guide in GUIDES {
        let path = pill_dir().join(guide);
        let text = std::fs::read_to_string(&path).unwrap();
        let dir = path.parent().unwrap();
        let mut targets = BTreeSet::new();
        for found in link.captures_iter(&prose(&text)) {
            let target = &found[1];
            if target.starts_with('#') || target.contains("://") || target.starts_with("mailto:") {
                continue;
            }
            let file = target.split('#').next().unwrap();
            assert!(dir.join(file).exists(), "{guide}: the link {target} names nothing");
            targets.insert(dir.join(file).canonicalize().unwrap());
        }
        let name = path.file_name().unwrap().to_str().unwrap();
        for other in ["integration.md", "place.md", "channel.md", "pill-plugin.schema.json"] {
            if other != name {
                assert!(targets.contains(&dir.join(other).canonicalize().unwrap()), "{guide} links {other}");
            }
        }
    }
    let place = std::fs::read_to_string(pill_dir().join("docs/plugins/place.md")).unwrap();
    let spec = "../pill-sandbox-plugin-spec.md";
    assert!(place.contains(&format!("]({spec}")), "place.md links {spec}");
}

#[test]
fn the_template_icon_is_a_small_plain_svg() {
    let path = pill_dir().join("plugins/template-integration/icon.svg");
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() < 2048, "{} bytes: well under the 8 KiB a catalog carries", bytes.len());
    let svg = String::from_utf8(bytes).unwrap();
    let svg = svg.trim();
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"), "one <svg> element");
    assert!(svg.contains(r#"xmlns="http://www.w3.org/2000/svg""#));
    assert!(svg.contains("viewBox="));
    let lower = svg.to_lowercase();
    for banned in ["<script", "javascript:", "href=", "<foreignobject", "<image", "<style"] {
        assert!(!lower.contains(banned), "the icon holds {banned:?}");
    }
    assert!(!Regex::new(r"\son[a-z]+\s*=").unwrap().is_match(&lower), "no event handlers");
    assert!(lower.contains("currentcolor"), "monochrome: drawn in the text's colour");
    // Every element that opens is closed: tags are opening, closing or
    // self-closing, and as many open as close.
    let tags = svg.matches('<').count();
    let closing = svg.matches("</").count();
    let self_closing = svg.matches("/>").count();
    assert_eq!(tags - closing - self_closing, closing, "every tag is closed");
}

/// The channel brief's slice of the schema (`pill_plugin::brief::channel_schema`).
fn channel_slice() -> Value {
    serde_json::from_str(pill_plugin::brief::channel_schema()).expect("the channel slice is JSON")
}

/// The shipped template, as is: what a channel built from the brief looks
/// like. It polls, backfills and takes no webhooks.
fn outbound_template() -> Value {
    let manifest = read_json(&pill_dir().join("plugins/template-channel/pill-plugin.json"));
    assert_eq!(manifest["capabilities"]["inbound"], "poll");
    assert_eq!(manifest["capabilities"]["backfill"], true);
    assert!(manifest["auth"].as_array().unwrap().iter().all(|field| field["kind"] != "webhook_secret"), "the template has no webhook secret");
    assert!(manifest["permissions"].get("public_webhook").is_none(), "the template asks for no public webhook");
    manifest
}

/// The legacy webhook channel, kept for the tests only.
fn webhook_fixture() -> Value {
    read_json(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/webhook-channel/pill-plugin.json"))
}

#[test]
fn the_channel_slice_is_a_small_draft_2020_12_schema() {
    let slice = channel_slice();
    let text = pill_plugin::brief::channel_schema();
    let whole = std::fs::read_to_string(pill_dir().join("docs/plugins/pill-plugin.schema.json")).unwrap();
    assert!(text.len() < 25 * 1024, "{} bytes", text.len());
    assert!(text.len() * 4 < whole.len(), "{} of {} bytes", text.len(), whole.len());
    assert_eq!(slice["$schema"], "https://json-schema.org/draft/2020-12/schema");
    // Every keyword is one Draft 2020-12 gives, of the right shape, and every
    // `$ref` resolves inside the slice itself.
    let validator = Validator::new(&slice);
    validator.audit(&slice, "");
    let defs = keys(&slice["$defs"]);
    assert!(defs.contains("channel"), "{defs:?}");
    for other in ["integration", "place", "sandbox", "install", "runtime", "profiles", "integration_auth", "integration_trigger", "place_capabilities", "agent_hints"] {
        assert!(!defs.contains(other), "{other} is not a channel's: {defs:?}");
    }
    // Nothing in it speaks of another kind.
    let mut words = Vec::new();
    all_words(&slice, &mut words);
    for word in &words {
        for other in ["integration", "place_", "sandbox", "webhook_secret", "deprecated"] {
            assert!(!word.contains(other), "{other} in {word:?}");
        }
    }
}

#[test]
fn every_channel_validates_against_the_channel_slice() {
    let slice = channel_slice();
    let validator = Validator::new(&slice);
    let mut channels = BTreeSet::new();
    for (dir, manifest) in packages() {
        if manifest["kind"] != "channel" {
            continue;
        }
        // No channel Pill ships takes webhooks: the legacy path lives only
        // in a test fixture.
        assert_ne!(manifest["capabilities"]["inbound"], "webhook", "{}", dir.display());
        let wrong = validator.validate(&manifest);
        assert!(wrong.is_empty(), "{}: {}", dir.display(), list(&wrong));
        channels.insert(dir.file_name().unwrap().to_string_lossy().into_owned());
    }
    assert!(channels.is_superset(&set(&["sendblue", "linq", "photon", "telegram", "whatsapp", "template-channel"])), "{channels:?}");
    // A channel made from the template.
    let wrong = validator.validate(&outbound_template());
    assert!(wrong.is_empty(), "the outbound template: {}", list(&wrong));
    // And the channel examples the guide shows.
    let guide = std::fs::read_to_string(pill_dir().join("docs/plugins/channel.md")).unwrap();
    let examples: Vec<Value> = manifest_examples("docs/plugins/channel.md", &guide).into_iter().filter(|example| example["kind"] == "channel").collect();
    assert!(!examples.is_empty(), "channel.md shows a channel manifest");
    for example in examples {
        let wrong = validator.validate(&example);
        assert!(wrong.is_empty(), "channel.md, {}: {}", example["id"], list(&wrong));
    }
}

#[test]
fn the_channel_slice_refuses_webhooks_and_other_kinds() {
    let slice = channel_slice();
    let cases = Cases { validator: Validator::new(&slice) };
    cases.valid("Sendblue", channel(), |_| {});
    cases.valid("Template channel", outbound_template(), |_| {});
    cases.refused("a public webhook", outbound_template(), |m| m["permissions"]["public_webhook"] = json!(true), "/permissions/public_webhook", "false");
    cases.refused("a public webhook said false", outbound_template(), |m| m["permissions"]["public_webhook"] = json!(false), "/permissions/public_webhook", "false");
    cases.refused(
        "a webhook secret",
        outbound_template(),
        |m| m["auth"].as_array_mut().unwrap().push(json!({ "name": "webhook", "kind": "webhook_secret", "label": "Webhook secret" })),
        "/auth/1/kind",
        "enum",
    );
    cases.refused("inbound by webhook", outbound_template(), |m| m["capabilities"]["inbound"] = json!("webhook"), "/capabilities/inbound", "enum");
    cases.refused("another kind", channel(), |m| m["kind"] = json!("integration"), "/kind", "const");
    cases.refused("a channel without addresses", channel(), |m| remove_at(m, "/capabilities/addresses"), "/capabilities", "required");
    cases.refused("a channel whose auth is one object", channel(), |m| m["auth"] = json!({ "flow": "none" }), "/auth", "type");
    cases.refused(
        "a webhook check on a sign-in",
        outbound_template(),
        |m| m["auth"][0]["verify"] = json!({ "header": "x-example-signature", "scheme": "hmac_sha256" }),
        "/auth/0/verify",
        "false",
    );
    // The legacy webhook fixture (the path the tests still cover) is
    // refused by exactly its webhook fields.
    let legacy = webhook_fixture();
    let wrong = cases.validator.validate(&legacy);
    let mut refused: Vec<(String, String)> = wrong.iter().map(|w| (w.at.clone(), w.keyword.clone())).collect();
    refused.sort();
    assert_eq!(
        refused,
        [("/auth/1/kind", "enum"), ("/auth/1/verify", "false"), ("/capabilities/inbound", "enum"), ("/permissions/public_webhook", "false")].map(|(at, keyword)| (at.to_owned(), keyword.to_owned())),
        "{}",
        list(&wrong)
    );
}

/// The slice keeps the whole schema's top-level `allOf` only in part: of
/// its `kind` branches, the channel's. A rule added there for every kind
/// would not reach the slice, so it must be carried into both slicers
/// (`brief.rs` `channel_slice`, `briefs.ts` `channelSchema`) first.
#[test]
fn the_top_level_all_of_holds_only_the_kind_branches() {
    let schema = schema();
    let branches = schema["allOf"].as_array().expect("a top-level allOf");
    let kinds: Vec<Value> = branches
        .iter()
        .map(|branch| {
            assert_eq!(keys(branch), set(&["if", "then"]), "only kind branches, so the channel slice misses no rule: {branch}");
            let kind = &branch["if"]["properties"]["kind"]["const"];
            assert_eq!(branch["if"], json!({ "type": "object", "properties": { "kind": { "const": kind } }, "required": ["kind"] }));
            assert_eq!(branch["then"], json!({ "$ref": format!("#/$defs/{}", kind.as_str().unwrap()) }));
            kind.clone()
        })
        .collect();
    assert_eq!(kinds, [json!("channel"), json!("integration"), json!("place"), json!("sandbox")]);
    assert_eq!(channel_slice()["allOf"], json!([{ "$ref": "#/$defs/channel" }]));
}

/// The pointers under `at` where `whole` and `slice` differ, as paths.
fn differences(whole: &Value, slice: &Value, at: &mut Vec<String>, into: &mut Vec<Vec<String>>) {
    if whole == slice {
        return;
    }
    match (whole, slice) {
        (Value::Object(a), Value::Object(b)) => {
            let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for name in names {
                at.push(name.clone());
                differences(a.get(name).unwrap_or(&Value::Null), b.get(name).unwrap_or(&Value::Null), at, into);
                at.pop();
            }
        }
        _ => into.push(at.clone()),
    }
}

/// A value as `briefs.ts` writes it: each piece of it that the source holds
/// word for word (a string or `false` whole; an object's fields one by one).
fn ts_pieces(value: &Value) -> Vec<String> {
    fn literal(value: &Value) -> String {
        match value {
            Value::Array(items) => format!("[{}]", items.iter().map(literal).collect::<Vec<_>>().join(", ")),
            other => other.to_string(),
        }
    }
    match value {
        Value::Object(fields) => fields.iter().map(|(name, inner)| format!("{name}: {}", literal(inner))).collect(),
        other => vec![literal(other)],
    }
}

/// The Settings brief (`briefs.ts`, `channelSchema`) slices the schema as
/// `brief.rs` does: it changes the same fields, each to the same words, and
/// keeps the rest of the slice the same.
#[test]
fn the_settings_brief_slices_alike() {
    let source = std::fs::read_to_string(pill_dir().join("client/app/src/settings/briefs.ts")).unwrap();
    let body = source.split("export function channelSchema(").nth(1).expect("briefs.ts has channelSchema");
    let body = &body[..body.find("\n}\n").expect("channelSchema ends")];
    let whole = schema();
    let slice = channel_slice();

    // Each field briefs.ts sets, in order, and where its setting ends.
    let call = Regex::new(r#"\bset\(\[((?:"[a-z_]+"(?:, )?)+)\], "#).unwrap();
    let calls: Vec<(Vec<String>, usize, usize)> = call
        .captures_iter(body)
        .map(|found| {
            let path = found[1].split(", ").map(|name| name.trim_matches('"').to_owned()).collect();
            let all = found.get(0).unwrap();
            (path, all.start(), all.end())
        })
        .collect();
    assert!(calls.len() >= 10, "{calls:?}");
    let rest_at = body.find("const slice").expect("the slice is put together");
    for (n, (path, _, end)) in calls.iter().enumerate() {
        let until = calls.get(n + 1).map_or(rest_at, |next| next.1);
        let written = &body[*end..until];
        let pointer = format!("/{}", path.join("/"));
        let value = slice["properties"].pointer(&pointer).unwrap_or_else(|| panic!("brief.rs's slice has no {pointer}"));
        for piece in ts_pieces(value) {
            assert!(written.contains(&piece), "briefs.ts sets {pointer} to what brief.rs does: {piece} is not in {written:?}");
        }
    }

    // brief.rs changes no field briefs.ts leaves as it is.
    let mut changed = Vec::new();
    differences(&whole["properties"], &slice["properties"], &mut Vec::new(), &mut changed);
    assert!(!changed.is_empty());
    for path in changed {
        assert!(calls.iter().any(|(set, _, _)| path.starts_with(set)), "brief.rs changes /{} and briefs.ts does not", path.join("/"));
    }

    // The rest: the same title and description, `$id`, `allOf`, and the
    // whole schema's own `$schema`, `type`, `required` and `$defs`.
    let rest = &body[rest_at..];
    for field in ["title", "description"] {
        let piece = format!("{field}: {}", slice[field]);
        assert!(rest.contains(&piece), "briefs.ts's {field}: {piece}");
    }
    assert!(rest.contains(r#".replace(".schema.json", ".channel.schema.json")"#));
    assert_eq!(slice["$id"].as_str().unwrap(), whole["$id"].as_str().unwrap().replace(".schema.json", ".channel.schema.json"));
    assert!(rest.contains(r##"allOf: [{ $ref: "#/$defs/channel" }]"##));
    assert_eq!(keys(&slice), set(&["$schema", "$id", "title", "description", "type", "required", "properties", "allOf", "$defs"]));
    for same in ["$schema", "type", "required"] {
        assert_eq!(slice[same], whole[same], "{same}");
        assert!(rest.contains(&format!("{same}: whole.{same}")), "briefs.ts keeps {same}");
    }
    for (name, def) in slice["$defs"].as_object().unwrap() {
        assert_eq!(def, &whole["$defs"][name], "$defs/{name} is the whole schema's");
    }
}

#[test]
fn blocked_flags_are_one_flag_each_and_only_for_a_program() {
    let schema = schema();
    let runtime = &schema["$defs"]["runtime"]["properties"];
    let entry = &runtime["blocked_flags"]["items"];
    // One rule in the schema and in `IntegrationManifest::check`, and the
    // subcommand words are the blocked subcommands' own.
    assert_eq!(entry["properties"]["flag"]["pattern"], pill_plugin::integration::BLOCKED_FLAG_PATTERN);
    assert_eq!(entry["properties"]["subcommand"]["items"], runtime["blocked_subcommands"]["items"]["items"]);
    assert_eq!(entry["additionalProperties"], false);
    assert_eq!(entry["properties"]["subcommand"]["minItems"], 1);

    let cases = Cases { validator: Validator::new(&schema) };
    for (what, flags) in [
        ("a global long flag", json!([{ "flag": "--rc" }])),
        ("a short flag", json!([{ "flag": "-L" }])),
        ("a single-dash long flag", json!([{ "flag": "-rc" }])),
        ("a flag under one subcommand", json!([{ "subcommand": ["sync"], "flag": "--webhook" }])),
        ("a flag under two subcommand words", json!([{ "subcommand": ["alias", "set"], "flag": "-s" }])),
        ("a flag named like a webhook secret", json!([{ "subcommand": ["sync"], "flag": "--webhook-secret" }])),
    ] {
        cases.valid(what, template(), |m| m["runtime"]["blocked_flags"] = flags.clone());
    }
    cases.refused("blocked flags on a remote MCP", remote(), |m| m["runtime"]["blocked_flags"] = json!([{ "flag": "--rc" }]), "/runtime/blocked_flags", "false");
    // A level's own block (`tier`): below a level that may pass it, never admin.
    for tier in ["read_only", "standard"] {
        cases.valid(&format!("a flag blocked at {tier}"), template(), |m| m["runtime"]["blocked_flags"] = json!([{ "subcommand": ["sync"], "flag": "--include", "tier": tier }]));
    }
    cases.refused("a flag blocked at admin alone", template(), |m| m["runtime"]["blocked_flags"] = json!([{ "flag": "--include", "tier": "admin" }]), "/runtime/blocked_flags/0/tier", "enum");
    cases.refused("an entry with no flag", template(), |m| m["runtime"]["blocked_flags"] = json!([{ "subcommand": ["sync"] }]), "/runtime/blocked_flags/0", "required");
    cases.refused("an entry with an unknown field", template(), |m| m["runtime"]["blocked_flags"] = json!([{ "flag": "--rc", "why": "x" }]), "/runtime/blocked_flags/0/why", "false");
    for flag in ["rc", "-", "--", "---bad", "--flag=val", "--flag val", "-=", "", " --rc", "--rc\t", "--rc\n"] {
        cases.refused(&format!("the flag {flag:?}"), template(), |m| m["runtime"]["blocked_flags"] = json!([{ "flag": flag }]), "/runtime/blocked_flags/0/flag", "pattern");
    }
    cases.refused("an empty subcommand", template(), |m| m["runtime"]["blocked_flags"] = json!([{ "subcommand": [], "flag": "--rc" }]), "/runtime/blocked_flags/0/subcommand", "minItems");
    cases.refused("a subcommand written as a flag", template(), |m| m["runtime"]["blocked_flags"] = json!([{ "subcommand": ["--flag"], "flag": "--rc" }]), "/runtime/blocked_flags/0/subcommand/0", "pattern");
    cases.refused("a subcommand of two words in one", template(), |m| m["runtime"]["blocked_flags"] = json!([{ "subcommand": ["alias set"], "flag": "-s" }]), "/runtime/blocked_flags/0/subcommand/0", "pattern");
    cases.refused("blocked flags as one object", template(), |m| m["runtime"]["blocked_flags"] = json!({ "flag": "--rc" }), "/runtime/blocked_flags", "type");
}

#[test]
fn a_non_path_flag_allows_a_leading_slash_or_several_values_under_a_subcommand_alone() {
    let schema = schema();
    let entry = &schema["$defs"]["runtime"]["properties"]["non_path_flags"]["items"];
    assert_eq!(entry["properties"]["flag"]["pattern"], pill_plugin::integration::NON_PATH_FLAG_PATTERN);
    assert_eq!(entry["properties"]["allow_leading_slash"]["default"], false);
    assert_eq!(entry["properties"]["multiple"]["default"], false);
    let cases = Cases { validator: Validator::new(&schema) };
    for (what, rules) in [
        ("a filter everywhere", json!([{ "flag": "--jq" }])),
        ("a key under an operation", json!([{ "subcommand": ["ssm", "get-parameter"], "flag": "--name", "allow_leading_slash": true }])),
        ("keys under an operation", json!([{ "subcommand": ["ssm", "get-parameters"], "flag": "--names", "allow_leading_slash": true, "multiple": true }])),
        ("several values, no leading slash", json!([{ "subcommand": ["ssm", "describe-parameters"], "flag": "--parameter-filters", "multiple": true }])),
        ("both off everywhere", json!([{ "flag": "--jq", "allow_leading_slash": false, "multiple": false }])),
    ] {
        cases.valid(what, template(), |m| m["runtime"]["non_path_flags"] = rules.clone());
    }
    cases.refused("a leading slash everywhere", template(), |m| m["runtime"]["non_path_flags"] = json!([{ "flag": "--name", "allow_leading_slash": true }]), "/runtime/non_path_flags/0", "required");
    cases.refused("several values everywhere", template(), |m| m["runtime"]["non_path_flags"] = json!([{ "flag": "--names", "multiple": true }]), "/runtime/non_path_flags/0", "required");
    cases.refused("a leading slash as a word", template(), |m| m["runtime"]["non_path_flags"] = json!([{ "subcommand": ["ssm", "get-parameter"], "flag": "--name", "allow_leading_slash": "yes" }]), "/runtime/non_path_flags/0/allow_leading_slash", "type");
}

#[test]
fn a_non_path_positional_is_scoped_to_a_subcommand_and_only_for_a_cli() {
    let schema = schema();
    let runtime = &schema["$defs"]["runtime"]["properties"];
    let entry = &runtime["non_path_positionals"]["items"];
    // One rule in the schema and in `IntegrationManifest::check`.
    assert_eq!(entry["properties"]["value_flags"]["items"]["pattern"], pill_plugin::integration::NON_PATH_FLAG_PATTERN);
    assert_eq!(entry["properties"]["subcommand"]["items"], runtime["non_path_flags"]["items"]["properties"]["subcommand"]["items"]);
    assert_eq!(entry["properties"]["allow_leading_slash"]["default"], false);
    let cases = Cases { validator: Validator::new(&schema) };
    let rule = json!({ "subcommand": ["search", "code"], "allow_leading_slash": true, "value_flags": ["--owner", "-L"] });
    for (what, rules) in [("a search", json!([rule.clone()])), ("a subcommand alone", json!([{ "subcommand": ["search"] }])), ("none", json!([]))] {
        cases.valid(what, template(), |m| m["runtime"]["non_path_positionals"] = rules.clone());
    }
    cases.refused("positionals on a remote MCP", remote(), |m| m["runtime"]["non_path_positionals"] = json!([rule.clone()]), "/runtime/non_path_positionals", "false");
    // Its triggers are a command's, which an MCP server has none of.
    cases.refused("positionals on a stdio MCP", template(), |m| { m["runtime"]["mode"] = json!("stdio_mcp"); m.as_object_mut().unwrap().remove("triggers"); m["runtime"]["non_path_positionals"] = json!([rule.clone()]); }, "/runtime/non_path_positionals", "false");
    cases.refused("positionals everywhere", template(), |m| m["runtime"]["non_path_positionals"] = json!([{ "allow_leading_slash": true }]), "/runtime/non_path_positionals/0", "required");
    cases.refused("an empty subcommand", template(), |m| m["runtime"]["non_path_positionals"] = json!([{ "subcommand": [] }]), "/runtime/non_path_positionals/0/subcommand", "minItems");
    for token in ["-R", "", "a b"] {
        cases.refused(&format!("the subcommand word {token:?}"), template(), |m| m["runtime"]["non_path_positionals"] = json!([{ "subcommand": [token] }]), "/runtime/non_path_positionals/0/subcommand/0", "pattern");
    }
    for flag in ["-", "--", "-qx", "--owner=", "owner", ""] {
        cases.refused(&format!("the value flag {flag:?}"), template(), |m| m["runtime"]["non_path_positionals"] = json!([{ "subcommand": ["search"], "value_flags": [flag] }]), "/runtime/non_path_positionals/0/value_flags/0", "pattern");
    }
    cases.refused("a value flag twice", template(), |m| m["runtime"]["non_path_positionals"] = json!([{ "subcommand": ["search"], "value_flags": ["--owner", "-L", "--owner"] }]), "/runtime/non_path_positionals/0/value_flags", "uniqueItems");
    cases.refused("a leading slash as a word", template(), |m| m["runtime"]["non_path_positionals"] = json!([{ "subcommand": ["search"], "allow_leading_slash": "yes" }]), "/runtime/non_path_positionals/0/allow_leading_slash", "type");
    cases.refused("an unknown field", template(), |m| m["runtime"]["non_path_positionals"] = json!([{ "subcommand": ["search"], "flag": "--jq" }]), "/runtime/non_path_positionals/0/flag", "false");
}

#[test]
fn blocked_arg_prefixes_are_short_words_and_only_for_a_program() {
    let schema = schema();
    let runtime = &schema["$defs"]["runtime"]["properties"];
    let entry = &runtime["blocked_arg_prefixes"]["items"];
    // One rule in the schema and in `IntegrationManifest::check`: a word as
    // a blocked subcommand's is, at most `BLOCKED_ARG_PREFIX_MAX` long.
    assert_eq!(entry["pattern"], runtime["blocked_subcommands"]["items"]["items"]["pattern"]);
    assert_eq!(entry["maxLength"], pill_plugin::integration::BLOCKED_ARG_PREFIX_MAX);
    assert_eq!(runtime["blocked_arg_prefixes"]["uniqueItems"], true);

    let cases = Cases { validator: Validator::new(&schema) };
    for (what, prefixes) in [("a pipe", json!(["|"])), ("addresses", json!(["|", "http://", "https://"])), ("none", json!([]))] {
        cases.valid(what, template(), |m| m["runtime"]["blocked_arg_prefixes"] = prefixes.clone());
    }
    cases.refused("value prefixes on a remote MCP", remote(), |m| m["runtime"]["blocked_arg_prefixes"] = json!(["|"]), "/runtime/blocked_arg_prefixes", "false");
    for prefix in ["", "-x", " |", "a b", "|\t"] {
        cases.refused(&format!("the prefix {prefix:?}"), template(), |m| m["runtime"]["blocked_arg_prefixes"] = json!([prefix]), "/runtime/blocked_arg_prefixes/0", "pattern");
    }
    cases.refused("a prefix too long", template(), |m| m["runtime"]["blocked_arg_prefixes"] = json!(["x".repeat(33)]), "/runtime/blocked_arg_prefixes/0", "maxLength");
    cases.refused("a prefix twice", template(), |m| m["runtime"]["blocked_arg_prefixes"] = json!(["|", "|"]), "/runtime/blocked_arg_prefixes", "uniqueItems");
    cases.refused("value prefixes as one string", template(), |m| m["runtime"]["blocked_arg_prefixes"] = json!("|"), "/runtime/blocked_arg_prefixes", "type");
}

#[test]
fn blocked_unquoted_names_start_with_a_letter_and_are_only_for_a_cli() {
    let schema = schema();
    let field = &schema["$defs"]["runtime"]["properties"]["blocked_unquoted_names"];
    assert_eq!(field["items"]["maxLength"], pill_plugin::integration::BLOCKED_UNQUOTED_NAME_MAX);
    let cases = Cases { validator: Validator::new(&schema) };
    for (what, names) in [("a scheme and an option", json!(["data:", "format_opts"])), ("none", json!([]))] {
        cases.valid(what, template(), |m| m["runtime"]["blocked_unquoted_names"] = names.clone());
    }
    cases.refused("names on a remote MCP", remote(), |m| m["runtime"]["blocked_unquoted_names"] = json!(["data:"]), "/runtime/blocked_unquoted_names", "false");
    for name in ["", ":x", "-x", "a b", "a\\b", "a'b", "a\"b", "a\t"] {
        cases.refused(&format!("the name {name:?}"), template(), |m| m["runtime"]["blocked_unquoted_names"] = json!([name]), "/runtime/blocked_unquoted_names/0", "pattern");
    }
    cases.refused("a name too long", template(), |m| m["runtime"]["blocked_unquoted_names"] = json!(["x".repeat(65)]), "/runtime/blocked_unquoted_names/0", "maxLength");
    cases.refused("a name twice", template(), |m| m["runtime"]["blocked_unquoted_names"] = json!(["a", "a"]), "/runtime/blocked_unquoted_names", "uniqueItems");
}

#[test]
fn blocked_flag_value_suffixes_are_one_flag_a_short_suffix_and_only_for_a_cli() {
    let schema = schema();
    let runtime = &schema["$defs"]["runtime"]["properties"];
    let entry = &runtime["blocked_flag_value_suffixes"]["items"];
    // One rule in the schema and in `IntegrationManifest::check`.
    assert_eq!(entry["properties"]["flag"]["pattern"], pill_plugin::integration::NON_PATH_FLAG_PATTERN);
    assert_eq!(entry["properties"]["suffix"]["maxLength"], pill_plugin::integration::BLOCKED_FLAG_VALUE_SUFFIX_MAX);
    assert_eq!(entry["properties"]["strip_after"]["items"]["maxLength"], pill_plugin::integration::BLOCKED_FLAG_VALUE_STRIP_AFTER_MAX);
    let cases = Cases { validator: Validator::new(&schema) };
    let rule = json!({ "flag": "-t", "suffix": "lua", "strip_after": ["+", "-"] });
    for (what, rules) in [("a short flag", json!([rule.clone()])), ("a long flag, no strip_after", json!([{ "flag": "--to", "suffix": "lua" }])), ("none", json!([]))] {
        cases.valid(what, template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = rules.clone());
    }
    cases.refused("value suffixes on a remote MCP", remote(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([rule.clone()]), "/runtime/blocked_flag_value_suffixes", "false");
    for flag in ["-st", "--to=x", "-", "--", "t", "--t o"] {
        cases.refused(&format!("the flag {flag:?}"), template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([{ "flag": flag, "suffix": "lua" }]), "/runtime/blocked_flag_value_suffixes/0/flag", "pattern");
    }
    cases.refused("a suffix with whitespace", template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([{ "flag": "-t", "suffix": "l ua" }]), "/runtime/blocked_flag_value_suffixes/0/suffix", "pattern");
    cases.refused("a suffix too long", template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([{ "flag": "-t", "suffix": "x".repeat(65) }]), "/runtime/blocked_flag_value_suffixes/0/suffix", "maxLength");
    cases.refused("a delimiter twice", template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([{ "flag": "-t", "suffix": "lua", "strip_after": ["+", "+"] }]), "/runtime/blocked_flag_value_suffixes/0/strip_after", "uniqueItems");
    cases.refused("a delimiter too long", template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([{ "flag": "-t", "suffix": "lua", "strip_after": ["123456789"] }]), "/runtime/blocked_flag_value_suffixes/0/strip_after/0", "maxLength");
    cases.refused("no suffix", template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([{ "flag": "-t" }]), "/runtime/blocked_flag_value_suffixes/0", "required");
    cases.refused("an unknown field", template(), |m| m["runtime"]["blocked_flag_value_suffixes"] = json!([{ "flag": "-t", "suffix": "lua", "strip": ["+"] }]), "/runtime/blocked_flag_value_suffixes/0/strip", "false");
}

#[test]
fn the_flag_value_rules_are_one_rule_in_the_schema_and_the_check() {
    use pill_plugin::integration::{BLOCKED_ARG_PREFIX_MAX, BLOCKED_ARG_SUBSTRING_MAX, BLOCKED_FLAG_VALUE_SUBSTRINGS_MOST, FLAG_VALUE_HOSTS_MOST, NON_PATH_FLAG_PATTERN};
    let schema = schema();
    let entry = |field: &str| &schema["$defs"]["runtime"]["properties"][field]["items"]["properties"];
    let (subs, hosts) = (entry("blocked_flag_value_substrings"), entry("flag_value_hosts"));
    assert_eq!(subs["flag"]["pattern"], NON_PATH_FLAG_PATTERN);
    assert_eq!(hosts["flag"]["pattern"], NON_PATH_FLAG_PATTERN);
    assert_eq!(subs["substrings"]["maxItems"], BLOCKED_FLAG_VALUE_SUBSTRINGS_MOST);
    assert_eq!(subs["substrings"]["items"]["maxLength"], BLOCKED_ARG_SUBSTRING_MAX);
    assert_eq!(hosts["hosts"]["maxItems"], FLAG_VALUE_HOSTS_MOST);
    assert_eq!(entry("tier_blocked_arg_prefixes")["prefix"]["maxLength"], BLOCKED_ARG_PREFIX_MAX);

    let cases = Cases { validator: Validator::new(&schema) };
    let set = |field: &'static str, value: Value| move |m: &mut Value| m["runtime"][field] = value.clone();
    const SUBS: &str = "blocked_flag_value_substrings";
    const HOSTS: &str = "flag_value_hosts";
    const PREFIXES: &str = "tier_blocked_arg_prefixes";
    let whole = json!([{ "subcommand": ["user", "show"], "flag": "--id", "abbrev_from": "--i", "substrings": ["/", "%"], "tier": "read_only" }, { "subcommand": ["image"], "substrings": ["x"] }, { "flag": "-n", "substrings": ["/"] }]);
    cases.valid("value substrings", template(), set(SUBS, whole.clone()));
    let host = json!([{ "subcommand": ["secret"], "flag": "--id", "abbrev_from": "--i", "hosts": ["*.vault.example.net", "a.example"], "tier": "standard" }]);
    cases.valid("value hosts", template(), set(HOSTS, host.clone()));
    let prefix = json!([{ "prefix": "@", "tier": "read_only" }]);
    cases.valid("a level's prefixes", template(), set(PREFIXES, prefix.clone()));
    for (field, value) in [(SUBS, whole), (HOSTS, host), (PREFIXES, prefix)] {
        cases.refused(&format!("{field} on a remote MCP"), remote(), set(field, value), &format!("/runtime/{field}"), "false");
    }
    cases.refused("neither a flag nor a subcommand", template(), set(SUBS, json!([{ "substrings": ["/"] }])), "/runtime/blocked_flag_value_substrings/0", "anyOf");
    cases.refused("an abbreviation of no flag", template(), set(SUBS, json!([{ "subcommand": ["x"], "abbrev_from": "--i", "substrings": ["/"] }])), "/runtime/blocked_flag_value_substrings/0", "required");
    cases.refused("no substrings", template(), set(SUBS, json!([{ "flag": "--id" }])), "/runtime/blocked_flag_value_substrings/0", "required");
    cases.refused("an empty list of substrings", template(), set(SUBS, json!([{ "flag": "--id", "substrings": [] }])), "/runtime/blocked_flag_value_substrings/0/substrings", "minItems");
    cases.refused("a cluster", template(), set(SUBS, json!([{ "flag": "-st", "substrings": ["/"] }])), "/runtime/blocked_flag_value_substrings/0/flag", "pattern");
    cases.refused("admin", template(), set(SUBS, json!([{ "flag": "--id", "substrings": ["/"], "tier": "admin" }])), "/runtime/blocked_flag_value_substrings/0/tier", "enum");
    for bad in ["*", "*.com", "A.example", "https://a.example", "a.example:443", "a_b.example", "a.example."] {
        cases.refused(&format!("the host {bad:?}"), template(), set(HOSTS, json!([{ "flag": "--id", "hosts": [bad] }])), "/runtime/flag_value_hosts/0/hosts/0", "pattern");
    }
    cases.refused("a prefix at no level", template(), set(PREFIXES, json!([{ "prefix": "@" }])), "/runtime/tier_blocked_arg_prefixes/0", "required");
}

/// A whole `extension_pair`, as Your Browser declares it.
fn extension_pair() -> Value {
    json!({
        "extension_name": "Example",
        "stores": [{ "browser": "chrome", "name": "Chrome", "label": "Chrome Web Store", "url": "https://chromewebstore.google.com/detail/abc" }],
        "enable_instructions": "Add the extension to {browser}.",
        "pair_args": ["daemon", "pair"],
        "pair_link_regex": "ws://127\\.0\\.0\\.1:[0-9]+/#pair\\.[A-Za-z0-9]+",
        "pair_instructions": "Paste the link into the extension.",
        "pair_note": "So nothing else on this machine can pose as Pill",
        "verify_args": ["doctor", "--json"],
        "smoke_test_args": ["session", "start", "--json"],
        "smoke_cleanup_args": ["session", "stop", "{session_id}"],
        "test_note": "A window opens and closes in the background",
        "revoke_one_args": ["daemon", "revoke", "{browser_id}"],
        "trust_disclosure": ["Agents work in your own {browser}.", "They work in a window of their own."]
    })
}

/// Two ways in: a browser sign-in and a token, both on a server typed first.
fn two_ways() -> Value {
    let host = json!({ "name": "host", "label": "Server", "type": "host", "env": "EXAMPLE_HOST", "default": "example.com" });
    json!({
        "providers_label": "How to connect",
        "providers": [
            { "id": "browser", "name": "Browser sign-in", "flow": "oauth_pkce", "fields": [host],
              "oauth": { "authorize_url": "https://{host}/oauth/authorize", "token_url": "https://{host}/oauth/token", "client_id": "pill",
                         "scopes": { "read_only": ["read"], "standard": ["read", "write"] } } },
            { "id": "token", "name": "Access token", "flow": "api_key_guided", "fields": [host],
              "secrets": [{ "name": "token", "env": "EXAMPLE_TOKEN", "label": "Token", "create_url": "https://{host}/-/tokens",
                            "permissions": { "read_only": ["read_api"], "standard": ["api"] } }],
              "test_args": ["auth", "status"] }
        ]
    })
}

/// Sections 6.6 and 6.7 of the integrations spec, and `extension_pair`:
/// each rule refuses exactly what it is meant to, alone.
#[test]
fn the_catalog_and_sign_in_contract_refuse_what_they_should() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let built_in = |m: &mut Value| m["built_in"] = json!(true);

    // What each level lets agents do, in words: a list per level.
    cases.valid("a way's permissions by level", template(), |m| m["auth"]["permissions"] = json!({ "read_only": ["Read deploys"] }));
    cases.refused("a level with no words", template(), |m| m["auth"]["permissions"] = json!({ "read_only": [] }), "/auth/permissions/read_only", "minItems");
    cases.refused("permissions for no level", template(), |m| m["auth"]["permissions"] = json!({}), "/auth/permissions", "minProperties");

    // Names and shelves.
    cases.valid("a job's name with other names", template(), |m| {
        m["display_name"] = json!("Deploy Status");
        m["aliases"] = json!(["Example", "CI"]);
    });
    cases.refused("a shelf of another category", template(), |m| m["subcategory"] = json!("web"), "/subcategory", "enum");
    cases.refused("a shelf where there are none", template(), |m| m["category"] = json!("projects_tasks"), "/subcategory", "false");
    cases.valid("no shelf where there are none", template(), |m| {
        m["category"] = json!("projects_tasks");
        remove_at(m, "/subcategory");
    });
    cases.refused("a display name past 26 characters", template(), |m| m["display_name"] = json!("A Name Far Too Long To Read"), "/display_name", "maxLength");
    cases.refused("more than 12 other names", template(), |m| m["aliases"] = json!((0..13).map(|n| format!("alias {n}")).collect::<Vec<_>>()), "/aliases", "maxItems");
    cases.refused("another name past 32 characters", template(), |m| m["aliases"] = json!(["x".repeat(33)]), "/aliases/0", "maxLength");

    // A built-in's line: at most 56 characters, no stop, no jargon.
    cases.valid("a custom plugin keeps 90 characters", template(), |m| m["summary"] = json!("x".repeat(90)));
    cases.refused("a built-in line past 56 characters", template(), |m| {
        built_in(m);
        m["summary"] = json!("x".repeat(57));
    }, "/summary", "maxLength");
    cases.refused("a built-in line with a full stop", template(), |m| {
        built_in(m);
        m["summary"] = json!("Deploys and their status.");
    }, "/summary", "pattern");
    for jargon in ["Runs the CLI for you", "Syncs CalDAV calendars", "Runs sql over files", "A headless renderer"] {
        cases.refused(&format!("a built-in line that says {jargon:?}"), template(), |m| {
            built_in(m);
            m["summary"] = json!(jargon);
        }, "/summary", "not");
    }
    cases.valid("a banned word inside another word is not one", template(), |m| {
        built_in(m);
        m["summary"] = json!("Clicks through markdowns of client sites");
    });
    cases.refused("a built-in with no line", template(), |m| {
        built_in(m);
        remove_at(m, "/summary");
    }, "", "required");

    // One way in, or several, never both.
    cases.valid("two ways in", template(), |m| m["auth"] = two_ways());
    cases.refused("a flow and providers", template(), |m| {
        m["auth"] = two_ways();
        m["auth"]["flow"] = json!("none");
    }, "/auth/flow", "propertyNames");
    cases.refused("one provider", template(), |m| {
        let mut ways = two_ways();
        ways["providers"].as_array_mut().unwrap().truncate(1);
        m["auth"] = ways;
    }, "/auth/providers", "minItems");
    cases.refused("neither a flow nor providers", template(), |m| m["auth"] = json!({}), "/auth", "required");
    cases.refused("a providers label with no providers", template(), |m| m["auth"]["providers_label"] = json!("Provider"), "/auth/providers_label", "false");
    cases.refused("a provider that cannot sign in", template(), |m| {
        let mut ways = two_ways();
        remove_at(&mut ways, "/providers/1/secrets");
        m["auth"] = ways;
    }, "/auth/providers/1", "required");
    // One of several ways may leave its proof to the hub's own probe.
    cases.valid("a provider proved by the hub's own probe", template(), |m| {
        let mut ways = two_ways();
        remove_at(&mut ways, "/providers/1/test_args");
        m["auth"] = ways;
    });
    cases.refused("a remote MCP with several ways in", remote(), |m| m["auth"] = two_ways(), "/auth", "required");

    // A way in that recommends another integration: a whole sentence, which
    // the manifest's own `instead` never is.
    let recommends = |instead: Value| {
        move |m: &mut Value| {
            m["auth"] = two_ways();
            m["auth"]["providers"][1]["instead"] = instead.clone();
        }
    };
    let to = |says: &str| recommends(json!({ "id": "dev.example.other", "says": says }));
    let longest = format!("{}.", "x".repeat(PROVIDER_INSTEAD_SAYS_MOST - 1));
    for says in ["Does more with one sign-in.", "Want your calendar too?", "One sign-in for everything!", &longest] {
        cases.valid(&format!("a way in that recommends another with {says:?}"), template(), to(says));
    }
    let at = "/auth/providers/1/instead";
    for says in ["", " ", " Does more.", "Does more. ", "Does more with one sign-in", "To do more, use:", "Does more\nthan this.", "Does\tmore.", "Does \u{202e}erom."] {
        cases.refused(&format!("a way in that recommends another with {says:?}"), template(), to(says), &format!("{at}/says"), "pattern");
    }
    cases.refused("a recommendation past 180 characters", template(), to(&format!("x{longest}")), &format!("{at}/says"), "maxLength");
    cases.refused("a recommendation of no integration id", template(), recommends(json!({ "id": "Other", "says": "Does more." })), &format!("{at}/id"), "pattern");
    cases.refused("a recommendation with no id", template(), recommends(json!({ "says": "Does more." })), at, "required");
    cases.refused("a recommendation that says nothing", template(), recommends(json!({ "id": "dev.example.other" })), at, "required");
    cases.refused("a recommendation with a link of its own", template(), recommends(json!({ "id": "dev.example.other", "says": "Does more.", "url": "https://example.com" })), &format!("{at}/url"), "false");
    cases.refused("a recommendation on an auth with one way in", template(), |m| m["auth"]["instead"] = json!({ "id": "dev.example.other", "says": "Does more." }), "/auth/instead", "propertyNames");

    // Inputs.
    let field = |m: &mut Value, field: Value| m["auth"]["fields"] = json!([field]);
    cases.valid("a select that moves a port", template(), |m| {
        m["auth"]["fields"] = json!([
            { "name": "imap_host", "label": "IMAP server", "type": "host", "port": { "name": "imap_port", "default": 993 } },
            { "name": "imap_security", "label": "IMAP security", "type": "select", "default": "tls",
              "options": [{ "value": "tls", "label": "TLS", "set": { "imap_port": 993 } }, { "value": "starttls", "label": "STARTTLS", "set": { "imap_port": 143 } }] }
        ]);
    });
    cases.refused("a select with no options", template(), |m| field(m, json!({ "name": "region", "label": "Region", "type": "select" })), "/auth/fields/0", "required");
    cases.refused("options on a text field", template(), |m| field(m, json!({ "name": "org", "label": "Organization", "options": [{ "value": "a", "label": "A" }] })), "/auth/fields/0/options", "false");
    cases.refused("a port on a text field", template(), |m| field(m, json!({ "name": "org", "label": "Organization", "port": { "name": "p", "default": 1 } })), "/auth/fields/0/port", "false");
    cases.refused("a field of an unknown type", template(), |m| field(m, json!({ "name": "org", "label": "Organization", "type": "password" })), "/auth/fields/0/type", "enum");
    cases.refused("a key page over plain http", template(), |m| m["auth"]["secrets"][0]["create_url"] = json!("http://example.com/tokens"), "/auth/secrets/0/create_url", "pattern");
    cases.valid("a key page that follows a choice", template(), |m| {
        m["auth"]["fields"] = json!([{ "name": "site", "label": "Site", "type": "select", "options": [{ "value": "us", "label": "US", "vars": { "app": "app.example.com" } }, { "value": "eu", "label": "EU", "vars": { "app": "app.example.eu" } }] }]);
        m["auth"]["secrets"][0]["create_url"] = json!("https://{site.app}/settings/api-keys");
    });
    cases.refused("a file secret with a pattern", template(), |m| {
        m["auth"]["secrets"][0]["kind"] = json!("file");
        m["auth"]["secrets"][0]["pattern"] = json!("^.+$");
    }, "/auth/secrets/0/pattern", "false");
    cases.refused("permissions at a level that is not one", template(), |m| m["auth"]["secrets"][0]["permissions"] = json!({ "owner": ["Everything"] }), "/auth/secrets/0/permissions/owner", "propertyNames");
    cases.refused("scopes at a level that is not one", template(), |m| {
        m["auth"] = json!({ "flow": "oauth_pkce", "oauth": { "authorize_url": "https://example.com/a", "token_url": "https://example.com/t", "client_id": "pill", "scopes": { "owner": ["all"] } } });
    }, "/auth/oauth/scopes", "anyOf");

    // Browser extensions: on the browser's own machine, as a local program.
    let paired = |m: &mut Value| {
        m["auth"] = json!({ "flow": "extension_pair", "extension_pair": extension_pair() });
        m["runtime"]["execution_locality"] = json!("local_host_only");
    };
    cases.valid("a paired browser extension", template(), paired);
    cases.refused("an extension pair on any machine", template(), |m| {
        paired(m);
        m["runtime"]["execution_locality"] = json!("any_node");
    }, "/runtime/execution_locality", "const");
    cases.refused("extension_pair with nothing to pair", template(), |m| {
        paired(m);
        remove_at(m, "/auth/extension_pair");
    }, "/auth", "required");
    cases.refused("an extension pair under another flow", template(), |m| m["auth"]["extension_pair"] = extension_pair(), "/auth/flow", "const");
    cases.refused("a smoke cleanup with no smoke test", template(), |m| {
        paired(m);
        remove_at(m, "/auth/extension_pair/smoke_test_args");
    }, "/auth/extension_pair", "required");
    cases.refused("a pairing link that lasts a day", template(), |m| {
        paired(m);
        m["auth"]["extension_pair"]["pair_ttl_secs"] = json!(86400);
    }, "/auth/extension_pair/pair_ttl_secs", "maximum");
    cases.refused("a store that is not a browser", template(), |m| {
        paired(m);
        m["auth"]["extension_pair"]["stores"][0]["browser"] = json!("netscape");
    }, "/auth/extension_pair/stores/0/browser", "enum");
    cases.refused("an extension pair that discloses nothing", template(), |m| {
        paired(m);
        remove_at(m, "/auth/extension_pair/trust_disclosure");
    }, "/auth/extension_pair", "required");
    cases.refused("a disclosure that is one string, not paragraphs", template(), |m| {
        paired(m);
        m["auth"]["extension_pair"]["trust_disclosure"] = json!("Agents act in your own browser.");
    }, "/auth/extension_pair/trust_disclosure", "type");
    cases.refused("a pairing row with a full stop", template(), |m| {
        paired(m);
        m["auth"]["extension_pair"]["pair_note"] = json!("So nothing else can pose as Pill.");
    }, "/auth/extension_pair/pair_note", "pattern");
    cases.refused("a test row past 56 characters", template(), |m| {
        paired(m);
        m["auth"]["extension_pair"]["test_note"] = json!("x".repeat(57));
    }, "/auth/extension_pair/test_note", "maxLength");
    cases.refused("a store with no name for the choice", template(), |m| {
        paired(m);
        remove_at(m, "/auth/extension_pair/stores/0/name");
    }, "/auth/extension_pair/stores/0", "required");
    cases.refused("an extension pair with nothing to say while it waits", template(), |m| {
        paired(m);
        remove_at(m, "/auth/extension_pair/enable_instructions");
    }, "/auth/extension_pair", "required");

    // About and instead (6.7, B0.6b).
    cases.valid("a page sentence and the entry it is taken for", template(), |m| {
        m["about"] = json!("It starts with none of your sign-ins.");
        m["instead"] = json!({ "id": "dev.example.other", "says": "To use your own instead, use" });
    });
    cases.valid("words for the setup page's link", template(), |m| m["setup_label"] = json!("Token guide"));
    cases.refused("a setup link with nothing to say", template(), |m| m["setup_label"] = json!(""), "/setup_label", "minLength");
    cases.refused("a setup link past 40 characters", template(), |m| m["setup_label"] = json!("x".repeat(41)), "/setup_label", "maxLength");
    cases.refused("a setup link with a space at its end", template(), |m| m["setup_label"] = json!("Token guide "), "/setup_label", "pattern");
    cases.refused("a setup link on two lines", template(), |m| m["setup_label"] = json!("Token\nguide"), "/setup_label", "pattern");
    cases.refused("a setup link a bidi override reorders", template(), |m| m["setup_label"] = json!("Token \u{202e}ediug"), "/setup_label", "pattern");
    cases.refused("a setup link that hides a zero-width space", template(), |m| m["setup_label"] = json!("Token\u{200b}guide"), "/setup_label", "pattern");
    cases.refused("a setup link with no page to open", template(), |m| {
        m["setup_label"] = json!("Token guide");
        remove_at(m, "/setup_url");
    }, "", "required");
    cases.refused("an about with no stop", template(), |m| m["about"] = json!("It starts with none of your sign-ins"), "/about", "pattern");
    cases.refused("an about past 120 characters", template(), |m| m["about"] = json!(format!("{}.", "x".repeat(120))), "/about", "maxLength");
    cases.refused("an instead with no id", template(), |m| m["instead"] = json!({ "says": "Use" }), "/instead", "required");
    cases.refused("an instead that ends in a stop", template(), |m| m["instead"] = json!({ "id": "dev.example.other", "says": "Use this." }), "/instead/says", "pattern");
    cases.refused("an instead with a space at its end", template(), |m| m["instead"] = json!({ "id": "dev.example.other", "says": "Use " }), "/instead/says", "pattern");
    cases.refused("an about with a space at its start", template(), |m| m["about"] = json!(" It starts with none of your sign-ins."), "/about", "pattern");
    cases.refused("a built-in line with a space at its end", template(), |m| {
        built_in(m);
        m["summary"] = json!("Deploys and their status ");
    }, "/summary", "pattern");
    cases.refused("a level that lists nothing", template(), |m| m["auth"]["secrets"][0]["permissions"] = json!({ "read_only": ["Read"], "admin": [] }), "/auth/secrets/0/permissions/admin", "minItems");

    // B0.7 Step 4: the browser's machine, setup-only cleanups and levels.
    // `#26009`: other machines reach it by default; its manifest's word is read, never refused.
    cases.valid("an extension pair whose manifest says other machines may reach it", template(), |m| {
        paired(m);
        m["runtime"]["proxy_allowed"] = json!(true);
    });
    cases.refused("an extension pair no machine keeps", template(), |m| {
        paired(m);
        m["runtime"]["per_machine"] = json!(false);
    }, "/runtime/per_machine", "const");
    cases.refused("a provider that pairs a browser on any machine", template(), |m| {
        m["auth"] = json!({ "providers": [
            { "id": "browser", "name": "Browser", "flow": "extension_pair", "extension_pair": extension_pair() },
            { "id": "none", "name": "Nothing", "flow": "none" }
        ] });
    }, "/runtime/execution_locality", "const");
    cases.refused("a provider signing in to a hosted server from a program", template(), |m| {
        m["auth"] = json!({ "providers": [
            { "id": "remote", "name": "Hosted", "flow": "remote_mcp_oauth" },
            { "id": "none", "name": "Nothing", "flow": "none" }
        ] });
    }, "/runtime/mode", "const");
    cases.refused("a smoke test with no cleanup", template(), |m| {
        paired(m);
        remove_at(m, "/auth/extension_pair/smoke_cleanup_args");
    }, "/auth/extension_pair", "required");
    cases.valid("no smoke test, and no test row", template(), |m| {
        paired(m);
        for key in ["smoke_test_args", "smoke_cleanup_args", "test_note"] {
            remove_at(m, &format!("/auth/extension_pair/{key}"));
        }
    });
    cases.refused("a test row with no test", template(), |m| {
        paired(m);
        remove_at(m, "/auth/extension_pair/smoke_test_args");
        remove_at(m, "/auth/extension_pair/smoke_cleanup_args");
    }, "/auth/extension_pair", "required");
    cases.refused("a Chrome store that is not the Chrome Web Store", template(), |m| {
        paired(m);
        m["auth"]["extension_pair"]["stores"][0]["url"] = json!("https://extensions.example.com/chrome/abc");
    }, "/auth/extension_pair/stores/0/url", "pattern");
    cases.refused("a test cleanup with no test", template(), |m| {
        m["auth"] = json!({ "flow": "none", "test_cleanup_args": ["session", "stop"] });
    }, "/auth", "required");
    cases.valid("a test and its cleanup", template(), |m| m["auth"]["test_cleanup_args"] = json!(["session", "stop"]));
    cases.valid("Read-only runs only what it lists", template(), |m| m["runtime"]["tier_subcommands"] = json!({ "read_only": [["status"], ["deploys", "list"]] }));
    cases.refused("a level that is not one", template(), |m| m["runtime"]["tier_subcommands"] = json!({ "owner": [["status"]] }), "/runtime/tier_subcommands/owner", "propertyNames");
    cases.refused("a level that allows nothing", template(), |m| m["runtime"]["tier_subcommands"] = json!({ "read_only": [] }), "/runtime/tier_subcommands/read_only", "minItems");
    cases.refused("a level that allows a flag", template(), |m| m["runtime"]["tier_subcommands"] = json!({ "read_only": [["--all"]] }), "/runtime/tier_subcommands/read_only/0/0", "pattern");
    cases.valid("one config folder per machine", template(), |m| {
        m["runtime"]["execution_locality"] = json!("local_host_only");
        m["profiles"]["config_dir_scope"] = json!("per_machine");
    });
    cases.refused("a config folder per something else", template(), |m| m["profiles"]["config_dir_scope"] = json!("per_user"), "/profiles/config_dir_scope", "enum");
}

/// A `uv` `package_spec` may carry PEP 508 extras, and the schema and the
/// Rust validator agree on every form.
#[test]
fn uv_package_specs_may_carry_extras() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let uv = |spec: &str| json!({ "strategy": "uv", "version": "6.6.0", "package_spec": spec });
    for spec in ["edgartools", "edgartools[ai]", "pkg[a,b-c]", "Pkg.Name[x_y,z.w]"] {
        cases.valid(&format!("uv {spec}"), template(), |m| m["install"] = uv(spec));
    }
    for spec in ["pkg[]", "pkg[a, b]", "pkg [a]", "pkg[a,]", "pkg[,a]", "pkg[-a]", "pkg[[a]]", "pkg[a][b]", "pkg[a", "pkg[a]@https://evil.example/x.whl", "pkg@https://evil.example/x.whl", "pkg;python_version>'3'", "pkg[a];sys_platform=='linux'", "pkg[a]==1.0", "pkg>=1", "./pkg", "-pkg"] {
        cases.refused(&format!("uv package_spec {spec:?}"), template(), |m| m["install"] = uv(spec), "/install/package_spec", "pattern");
    }
    // Extras are uv's alone.
    for strategy in ["npm", "cargo", "brew_fallback"] {
        cases.refused(&format!("{strategy} with extras"), template(), |m| m["install"] = json!({ "strategy": strategy, "version": "1.0.0", "package_spec": "tool[ai]" }), "/install/package_spec", "pattern");
    }
}

/// `auth.oauth.token_env` is a secret's variable: named like one, never one
/// that hijacks the program or one pill forces.
#[test]
fn an_oauth_token_variable_is_a_secret_variable() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let device = |token_env: &str| json!({ "flow": "device_code", "oauth": { "token_url": "https://example.com/token", "device_url": "https://example.com/device", "token_env": token_env } });
    cases.valid("an OAuth token variable", template(), |m| m["auth"] = device("EXAMPLE_ACCESS_TOKEN"));
    cases.valid("PKCE with a token variable", template(), |m| m["auth"] = json!({ "flow": "oauth_pkce", "oauth": { "authorize_url": "https://example.com/authorize", "token_url": "https://example.com/token", "client_id": "pill", "token_env": "SF_ACCESS_TOKEN" } }));
    for name in ["PATH", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "NODE_TLS_REJECT_UNAUTHORIZED", "HTTPS_PROXY", "DO_NOT_TRACK"] {
        cases.refused(&format!("an OAuth token in {name}"), template(), |m| m["auth"] = device(name), "/auth/oauth/token_env", "not");
    }
    let pkce = |format: &str| json!({
        "flow": "oauth_pkce",
        "secrets": [{ "name": "client_secret", "env": "SF_CLIENT_SECRET", "label": "Client secret", "required": true }],
        "oauth": { "authorize_url": "https://example.com/authorize", "token_url": "https://example.com/token", "client_id": "pill", "client_secret": "{client_secret}", "token_env": "SF_ACCESS_TOKEN", "token_format": format },
    });
    cases.valid("a sign-in handed over as its access token", template(), |m| m["auth"] = pkce("access_token"));
    cases.refused("an owner's plugin handed what renews its sign-in", template(), |m| m["auth"] = pkce("google_authorized_user_file"), "/auth/oauth/token_format", "not");
    cases.refused("one in a way of several", template(), |m| {
        let mut way = pkce("google_authorized_user_file");
        way.as_object_mut().unwrap().extend([("id".to_owned(), json!("browser")), ("name".to_owned(), json!("Browser"))]);
        m["auth"] = json!({ "providers": [way, { "id": "device", "name": "Device", "flow": "device_code", "login_args": ["auth", "login"] }] });
    }, "/auth/providers/0/oauth/token_format", "not");
    cases.refused("a token format not in the list", template(), |m| m["auth"] = pkce("id_token"), "/auth/oauth/token_format", "enum");
    cases.refused("an OAuth key not in the list", template(), |m| m["auth"] = json!({ "flow": "device_code", "oauth": { "token_url": "https://example.com/token", "device_url": "https://example.com/device", "token_file": "x" } }), "/auth/oauth/token_file", "propertyNames");
}

/// `asset_pattern`'s placeholders are documented as filled in, `{goarch}`
/// among them, and a pattern using them validates.
#[test]
fn asset_pattern_placeholders_are_live() {
    let schema = schema();
    let description = schema["$defs"]["install"]["properties"]["asset_pattern"]["description"].as_str().expect("asset_pattern is described");
    for placeholder in ["{version}", "{os}", "{arch}", "{goarch}", "{platform}"] {
        assert!(description.contains(placeholder), "{placeholder} is documented: {description}");
    }
    assert!(!description.contains("do not use them yet"), "{description}");
    let cases = Cases { validator: Validator::new(&schema) };
    for pattern in ["{os}-{arch}/example", "{os}-{goarch}/example", "example-{version}/{platform}/example"] {
        cases.valid(&format!("asset_pattern {pattern}"), template(), |m| m["install"]["asset_pattern"] = json!(pattern));
    }
}

// ------------------------------- Plugin Validator & Installer Hardening
// `waves/active` #13283: the schema and the Rust validator agree on Bun's
// escape hatches, a uv install's dependency bounds, and optional secrets
// under `flow: none`. (A bound repeated under another spelling of one name,
// or one on the package itself, is a cross-field rule the schema cannot
// say: `uv_verify.rs` holds those for the Rust validator.)

#[test]
fn buns_escape_hatches_cannot_be_set() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let names = [
        "BUN_BE_BUN", "BUN_OPTIONS", "bun_be_bun", "bun_options",
        // Review 1 P2-1 (#13527): the debugger, and code loaded before the program.
        "BUN_INSPECT", "BUN_INSPECT_PRELOAD", "BUN_INSPECT_CONNECT_TO", "BUN_INSPECT_NOTIFY", "bun_inspect", "bun_inspect_preload", "bun_inspect_connect_to", "bun_inspect_notify",
        // Where Bun, Deno, Node and Python keep the code they run later.
        "DENO_DIR", "BUN_INSTALL", "BUN_INSTALL_CACHE_DIR", "BUN_INSTALL_GLOBAL_DIR", "BUN_INSTALL_BIN", "BUN_CONFIG_CACHE_DIR", "BUN_RUNTIME_TRANSPILER_CACHE_PATH", "NODE_COMPILE_CACHE", "PYTHONPYCACHEPREFIX",
    ];
    for name in names {
        for value in ["1", "0", ""] {
            cases.refused(&format!("an override {name}={value:?}"), template(), |m| m["runtime"]["env_overrides"][name] = json!(value), &format!("/runtime/env_overrides/{name}"), "propertyNames");
        }
    }
    for name in ["BUN_BE_BUN", "BUN_OPTIONS", "BUN_INSPECT", "BUN_INSPECT_PRELOAD", "BUN_INSPECT_CONNECT_TO", "BUN_INSPECT_NOTIFY", "DENO_DIR", "BUN_INSTALL_CACHE_DIR", "BUN_CONFIG_CACHE_DIR"] {
        cases.refused(&format!("a secret in {name}"), template(), |m| m["auth"]["secrets"][0]["env"] = json!(name), "/auth/secrets/0/env", "not");
        cases.refused(&format!("a config folder in {name}"), template(), |m| m["profiles"]["config_dir_env"] = json!(name), "/profiles/config_dir_env", "not");
    }
    cases.valid("Bun's telemetry turned off", template(), |m| m["runtime"]["env_overrides"]["BUN_DISABLE_TELEMETRY"] = json!("1"));
    // Not Bun's debugger, but pill-node's backstop (`env_reserved`) refuses
    // every `BUN_INSPECT*` at every run, so the schema does too.
    cases.refused("a variable that only starts like Bun's debugger", template(), |m| m["auth"]["secrets"][0]["env"] = json!("BUN_INSPECTOR_TOKEN"), "/auth/secrets/0/env", "not");
}

/// Where Lua loads code from, under its plain names and those of one version
/// (`LUA_PATH_5_4`), is never set nor named by a secret.
#[test]
fn where_lua_loads_code_from_cannot_be_set() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for name in ["LUA_INIT", "LUA_INIT_5_4", "LUA_PATH", "LUA_PATH_5_4", "LUA_CPATH", "LUA_CPATH_5_4"] {
        cases.refused(&format!("an override {name}"), template(), |m| m["runtime"]["env_overrides"][name] = json!("1"), &format!("/runtime/env_overrides/{name}"), "propertyNames");
        cases.refused(&format!("a secret in {name}"), template(), |m| m["auth"]["secrets"][0]["env"] = json!(name), "/auth/secrets/0/env", "not");
    }
    cases.valid("a variable that only starts like Lua's", template(), |m| m["auth"]["secrets"][0]["env"] = json!("LUA_PATHS_TOKEN"));
}

/// Platform Enabler E2 Review 1 P2-1 / M4: a JVM's escape hatches (its
/// class path, IBM's and OpenJ9's options, the `java` macOS's stub runs and
/// its native library path) are never set, nor named by a secret or a
/// profile's config variable, whatever their case: the schema refuses what
/// `DANGEROUS_ENV` refuses.
#[test]
fn jvm_escape_hatches_cannot_be_set() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let names = ["CLASSPATH", "IBM_JAVA_OPTIONS", "OPENJ9_JAVA_OPTIONS", "JAVA_HOME", "JAVA_LIBRARY_PATH"];
    for name in names.iter().flat_map(|name| [name.to_string(), name.to_ascii_lowercase()]) {
        for value in ["1", "0", ""] {
            cases.refused(&format!("an override {name}={value:?}"), template(), |m| m["runtime"]["env_overrides"][name.as_str()] = json!(value), &format!("/runtime/env_overrides/{name}"), "propertyNames");
        }
    }
    for name in names {
        cases.refused(&format!("a secret in {name}"), template(), |m| m["auth"]["secrets"][0]["env"] = json!(name), "/auth/secrets/0/env", "not");
        cases.refused(&format!("a config folder in {name}"), template(), |m| m["profiles"]["config_dir_env"] = json!(name), "/profiles/config_dir_env", "not");
    }
    cases.valid("a variable that only starts like a JVM's", template(), |m| m["auth"]["secrets"][0]["env"] = json!("JAVA_HOME_TOKEN"));
}

/// `#51068` (Review 1 N1, Step 4 P2-2): ImageMagick's configuration and
/// coder module folders, and its install folder (`MAGICK_HOME`), are never
/// set, nor named by a secret or a profile's config
/// variable, whatever their case: the node points `MAGICK_CONFIGURE_PATH` at
/// its own strict `policy.xml` on a proxied run.
#[test]
fn imagemagicks_policy_and_coder_folders_cannot_be_set() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let names = ["MAGICK_CONFIGURE_PATH", "MAGICK_CODER_MODULE_PATH", "MAGICK_CODER_FILTER_PATH", "MAGICK_HOME"];
    for name in names.iter().flat_map(|name| [name.to_string(), name.to_ascii_lowercase()]) {
        cases.refused(&format!("an override {name}"), template(), |m| m["runtime"]["env_overrides"][name.as_str()] = json!("1"), &format!("/runtime/env_overrides/{name}"), "propertyNames");
    }
    for name in names {
        cases.refused(&format!("a secret in {name}"), template(), |m| m["auth"]["secrets"][0]["env"] = json!(name), "/auth/secrets/0/env", "not");
        cases.refused(&format!("a config folder in {name}"), template(), |m| m["profiles"]["config_dir_env"] = json!(name), "/profiles/config_dir_env", "not");
    }
    cases.valid("a variable that only starts like ImageMagick's", template(), |m| m["auth"]["secrets"][0]["env"] = json!("MAGICK_THREAD_LIMIT"));
}

/// #47908 R2: GHC's runtime options (`GHCRTS=-S<file>` writes a file even
/// behind a pinned `--RTS`) are never set, nor named by a secret or a
/// profile's config variable, whatever their case.
#[test]
fn ghc_runtime_options_cannot_be_set() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for name in ["GHCRTS", "ghcrts"] {
        for value in ["-S/tmp/x", ""] {
            cases.refused(&format!("an override {name}={value:?}"), template(), |m| m["runtime"]["env_overrides"][name] = json!(value), &format!("/runtime/env_overrides/{name}"), "propertyNames");
        }
    }
    cases.refused("a secret in GHCRTS", template(), |m| m["auth"]["secrets"][0]["env"] = json!("GHCRTS"), "/auth/secrets/0/env", "not");
    cases.refused("a config folder in GHCRTS", template(), |m| m["profiles"]["config_dir_env"] = json!("GHCRTS"), "/profiles/config_dir_env", "not");
    cases.valid("a variable that only starts like GHC's", template(), |m| m["auth"]["secrets"][0]["env"] = json!("GHCRTS_TOKEN"));
}

#[test]
fn uv_constraints_are_bounded_and_uv_only() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let uv = |constraints: Value| json!({ "strategy": "uv", "version": "0.1.0", "package_spec": "inbody-api-mcp", "constraints": constraints });
    for constraints in [json!(["mcp<2"]), json!(["mcp>=1.0,<2", "pydantic~=2.9.0", "httpx!=0.28.0"]), json!(["anyio>=4.0.0rc1,<5.dev0", "Foo.Bar==1.0.post2"]), json!([])] {
        cases.valid(&format!("uv constraints {constraints}"), template(), |m| m["install"] = uv(constraints.clone()));
    }
    for bad in [
        "mcp",
        "-r",
        "--index-url=https://evil.example.com",
        "mcp @ https://evil.example.com/mcp.whl",
        "mcp@https://evil.example.com/mcp.whl",
        "./mcp",
        "/tmp/mcp<2",
        "mcp<2;python_version<'3.12'",
        "mcp < 2",
        "mcp[cli]<2",
        "mcp==1.*",
        "mcp<2,",
        "mcp=2",
    ] {
        cases.refused(&format!("uv constraint {bad:?}"), template(), |m| m["install"] = uv(json!([bad])), "/install/constraints/0", "pattern");
    }
    // Review 1 M1 (#13527): `~=` takes two release segments at least.
    for good in ["pydantic~=2.9", "pydantic~=2.9.0", "mcp~=1.2a1"] {
        cases.valid(&format!("uv constraint {good}"), template(), |m| m["install"] = uv(json!([good])));
    }
    for bad in ["mcp~=1", "mcp~=1a1", "mcp>=1.0,~=2"] {
        cases.refused(&format!("uv constraint {bad:?}"), template(), |m| m["install"] = uv(json!([bad])), "/install/constraints/0", "pattern");
    }
    let long = format!("{}<2", "a".repeat(127));
    cases.refused("a uv constraint past 128 characters", template(), |m| m["install"] = uv(json!([long])), "/install/constraints/0", "maxLength");
    let seventeen: Vec<String> = (0..17).map(|n| format!("p{n}<2")).collect();
    cases.refused("17 uv constraints", template(), |m| m["install"] = uv(json!(seventeen)), "/install/constraints", "maxItems");
    for (strategy, spec) in [("npm", "tool"), ("cargo", "tool"), ("brew_fallback", "tool")] {
        cases.refused(&format!("constraints on {strategy}"), template(), |m| m["install"] = json!({ "strategy": strategy, "version": "1.0.0", "package_spec": spec, "constraints": ["mcp<2"] }), "/install/constraints", "false");
    }
    cases.refused("constraints on a program already on the node", template(), |m| m["install"] = json!({ "strategy": "system_binary", "package_spec": "tool", "constraints": ["mcp<2"] }), "/install/constraints", "false");
    cases.refused("constraints on a release download", template(), |m| m["install"]["constraints"] = json!(["mcp<2"]), "/install/constraints", "false");
}

/// #33009 M2: a plugin's `id` names its install's folder on a machine, so
/// it is at most 128 bytes (`INSTALL_COMPONENT_MAX_LEN`): the schema's
/// `maxLength` and the Rust check agree at the boundary.
#[test]
fn a_plugin_id_is_at_most_128_bytes() {
    let schema = schema();
    assert_eq!(schema["properties"]["id"]["maxLength"], json!(pill_plugin::installer::INSTALL_COMPONENT_MAX_LEN));
    let cases = Cases { validator: Validator::new(&schema) };
    let id = |len: usize| format!("dev.example.{}", "a".repeat(len - "dev.example.".len()));
    cases.valid("a 128-byte id", template(), |m| m["id"] = json!(id(128)));
    cases.refused("a 129-byte id", template(), |m| m["id"] = json!(id(129)), "/id", "maxLength");
}

/// `install.with` (packages installed beside a uv package, for one it
/// imports but does not declare): an audited built-in's alone (built in,
/// not `custom`), uv only, 1 to 8 exact `name==version` pins of at most
/// 128 characters. The schema and the Rust validator agree on each.
#[test]
fn packages_installed_beside_a_uv_package_are_exact_pins_of_an_audited_built_in_alone() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let audited = |m: &mut Value| {
        m["built_in"] = json!(true);
        m["tier"] = json!("open_source_cli");
        m["summary"] = json!("Deploys and their status");
    };
    let uv = |with: Value| json!({ "strategy": "uv", "version": "12.0.4", "package_spec": "citeurl", "no_auto_update": true, "with": with });
    for with in [json!(["markdown==3.11.4"]), json!(["a==1", "Foo_Bar.baz==1.0.post2", "pkg==2.0rc1", "dev==1.0a3.dev4"])] {
        cases.valid(&format!("an audited built-in's install.with {with}"), template(), |m| {
            audited(m);
            m["install"] = uv(with.clone());
        });
    }
    for bad in [
        "markdown",
        "markdown>=3.11",
        "markdown<4",
        "markdown~=3.11",
        "markdown!=3.11.4",
        "markdown===3.11.4",
        "markdown==3.*",
        "markdown==3.11.4+local",
        "markdown[extra]==3.11.4",
        "markdown==3.11.4;python_version<'3.13'",
        "markdown @ https://example.com/m.whl",
        "markdown@https://example.com/m.whl",
        "./markdown-3.11.4-py3-none-any.whl",
        "-e markdown==3.11.4",
        "--index-url=https://evil.example==1",
        " markdown==3.11.4",
        "markdown ==3.11.4",
        "markdown==3.11.4\n",
        "markdown==v3.11.4",
        "-markdown==3.11.4",
    ] {
        cases.refused(&format!("install.with {bad:?}"), template(), |m| {
            audited(m);
            m["install"] = uv(json!([bad]));
        }, "/install/with/0", "pattern");
    }
    let long = format!("{}==1", "a".repeat(126));
    cases.refused("an install.with pin past 128 characters", template(), |m| {
        audited(m);
        m["install"] = uv(json!([long]));
    }, "/install/with/0", "maxLength");
    let nine: Vec<String> = (0..9).map(|n| format!("p{n}==1")).collect();
    cases.refused("9 install.with pins", template(), |m| {
        audited(m);
        m["install"] = uv(json!(nine));
    }, "/install/with", "maxItems");
    cases.refused("an empty install.with", template(), |m| {
        audited(m);
        m["install"] = uv(json!([]));
    }, "/install/with", "minItems");
    // uv only, even for a built-in.
    for (strategy, spec) in [("npm", "tool"), ("cargo", "tool"), ("brew_fallback", "tool")] {
        cases.refused(&format!("install.with on {strategy}"), template(), |m| {
            audited(m);
            m["install"] = json!({ "strategy": strategy, "version": "1.0.0", "package_spec": spec, "with": ["markdown==3.11.4"] });
        }, "/install/with", "false");
    }
    cases.refused("install.with on a program already on the node", template(), |m| {
        audited(m);
        m["install"] = json!({ "strategy": "system_binary", "package_spec": "tool", "with": ["markdown==3.11.4"] });
    }, "/install/with", "false");
    cases.refused("install.with on a release download", template(), |m| {
        audited(m);
        m["install"]["with"] = json!(["markdown==3.11.4"]);
    }, "/install/with", "false");
    // An audited built-in's alone.
    cases.refused("a custom manifest's install.with", template(), |m| m["install"] = uv(json!(["markdown==3.11.4"])), "/install/with", "false");
    cases.refused("a custom-tier manifest that says it is built in", template(), |m| {
        m["built_in"] = json!(true);
        m["summary"] = json!("Deploys and their status");
        m["install"] = uv(json!(["markdown==3.11.4"]));
    }, "/install/with", "false");
    cases.refused("a badge on a manifest not built in", template(), |m| {
        m["tier"] = json!("open_source_cli");
        m["install"] = uv(json!(["markdown==3.11.4"]));
    }, "/install/with", "false");
}

#[test]
fn a_no_sign_in_way_takes_only_optional_secrets() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let none = |secret: Value| json!({ "flow": "none", "secrets": [secret], "test_args": ["--help"] });
    let token = json!({ "name": "rpc_token", "env": "EXAMPLE_RPC_TOKEN", "label": "RPC auth token (optional)", "hint": "Only if you set one in the app." });
    let mut optional = token.clone();
    optional["required"] = json!(false);
    cases.valid("an optional secret with no sign-in", template(), |m| m["auth"] = none(optional.clone()));
    cases.valid("no sign-in and no secrets", template(), |m| m["auth"] = json!({ "flow": "none" }));
    let mut required = token.clone();
    required["required"] = json!(true);
    cases.refused("a required secret with no sign-in", template(), |m| m["auth"] = none(required.clone()), "/auth/secrets/0/required", "const");
    cases.refused("a secret required by default with no sign-in", template(), |m| m["auth"] = none(token.clone()), "/auth/secrets/0", "required");
    // A guided key still takes a required one.
    cases.valid("a required key, guided", template(), |m| m["auth"]["secrets"][0]["required"] = json!(true));
}

/// A stdio MCP server's `test_mcp_tool`: the schema and the Rust validator
/// agree on it (itm_01M9STCSF89DRC9NP2EB6X5D9S).
#[test]
fn a_stdio_mcp_servers_test_tool_is_checked_alike() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let perplexity = read_json(&pill_dir().join("plugins/integrations/perplexity/pill-plugin.json"));
    assert_eq!(perplexity["auth"]["test_mcp_tool"]["name"], "perplexity_search");
    cases.valid("Perplexity as shipped", perplexity.clone(), |_| {});
    cases.valid("a stdio MCP server with a CLI self-check instead", perplexity.clone(), |m| {
        m["auth"].as_object_mut().unwrap().remove("test_mcp_tool");
        m["auth"]["test_args"] = json!(["--self-check"]);
    });
    cases.refused("both proofs on one way", perplexity.clone(), |m| m["auth"]["test_args"] = json!(["--help"]), "/auth/test_args", "false");
    // A test tool's answer may be held to a JSON check (`#20512`): a server
    // that returns its own error as an ordinary answer then fails.
    cases.valid("a test tool whose answer is checked", perplexity.clone(), |m| m["auth"]["test_json_match"] = json!({ "status": "success" }));
    cases.refused("a JSON check of a test tool, expecting an object", perplexity.clone(), |m| m["auth"]["test_json_match"] = json!({ "status": { "ok": true } }), "/auth/test_json_match/status", "anyOf");
    cases.refused("an api_key_guided server with no proof", perplexity.clone(), |m| {
        m["auth"].as_object_mut().unwrap().remove("test_mcp_tool");
    }, "/auth", "anyOf");
    cases.refused("a tool name MCP does not spell", perplexity.clone(), |m| m["auth"]["test_mcp_tool"]["name"] = json!("a b"), "/auth/test_mcp_tool/name", "pattern");
    cases.refused("a key the test tool does not take", perplexity, |m| m["auth"]["test_mcp_tool"]["argumnets"] = json!({}), "/auth/test_mcp_tool/argumnets", "propertyNames");
    cases.refused("a CLI's test tool", template(), |m| {
        m["auth"].as_object_mut().unwrap().remove("test_args");
        m["auth"]["test_mcp_tool"] = json!({ "name": "search" });
    }, "/runtime/mode", "enum");
}

/// `auth.local_secret_import` and a way's own `os_support`
/// (`itm_01MA50PFGAF2FQVRDQZ6010EBE`, Flighty's one-click sign-in): the
/// schema and `IntegrationManifest::check` take and refuse the same ways.
/// That only a built-in may name an importer is Rust's alone: the schema
/// cannot tell who ships a manifest.
#[test]
fn a_local_secret_import_reads_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let flighty = read_json(&pill_dir().join("plugins/integrations/flighty/pill-plugin.json"));
    assert_eq!(flighty["auth"]["providers"][0]["local_secret_import"], "flighty_macos_app");
    cases.valid("Flighty as shipped", flighty.clone(), |_| {});
    cases.valid("a pasted token on Linux alone", flighty.clone(), |m| m["auth"]["providers"][1]["os_support"] = json!(["linux"]));
    cases.valid("a pasted token on every system", flighty.clone(), |m| {
        m["auth"]["providers"][1].as_object_mut().unwrap().remove("os_support");
    });
    cases.refused("an importer pill does not carry", flighty.clone(), |m| m["auth"]["providers"][0]["local_secret_import"] = json!("chrome_cookies"), "/auth/providers/0/local_secret_import", "enum");
    cases.refused("an importer on Linux too", flighty.clone(), |m| m["auth"]["providers"][0]["os_support"] = json!(["macos", "linux"]), "/auth/providers/0/os_support", "const");
    cases.refused("an importer on any system", flighty.clone(), |m| {
        m["auth"]["providers"][0].as_object_mut().unwrap().remove("os_support");
    }, "/auth/providers/0", "required");
    cases.refused("an importer reading two secrets", flighty.clone(), |m| m["auth"]["providers"][0]["secrets"].as_array_mut().unwrap().push(json!({ "name": "other", "label": "Other", "env": "FLIGHTY_OTHER" })), "/auth/providers/0/secrets", "maxItems");
    cases.refused("a system pill does not know", flighty.clone(), |m| m["auth"]["providers"][1]["os_support"] = json!(["beos"]), "/auth/providers/1/os_support/0", "enum");
    cases.refused("a system twice", flighty.clone(), |m| m["auth"]["providers"][1]["os_support"] = json!(["linux", "linux"]), "/auth/providers/1/os_support", "uniqueItems");
    cases.refused("a way's systems as text", flighty, |m| m["auth"]["providers"][1]["os_support"] = json!("linux"), "/auth/providers/1/os_support", "type");
}

/// A way's `import_from` and `setup_steps`: the schema and
/// `IntegrationManifest::check` take and refuse the same. That only a
/// built-in may name another's profile, and that what it names is there, are
/// Rust's alone.
#[test]
fn an_import_reads_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let calendars = read_json(&pill_dir().join("plugins/integrations/vdirsyncer/pill-plugin.json"));
    const AT: &str = "/auth/providers/0/import_from";
    cases.valid("Calendar & Contacts as shipped", calendars.clone(), |_| {});
    cases.valid("no import", calendars.clone(), |m| {
        m["auth"]["providers"][0].as_object_mut().unwrap().remove("import_from");
    });
    cases.refused("a plugin of one's own as a source", calendars.clone(), |m| m["auth"]["providers"][0]["import_from"][0]["integration_id"] = json!("com.example.mail"), &format!("{AT}/0/integration_id"), "pattern");
    cases.refused("no secret", calendars.clone(), |m| m["auth"]["providers"][0]["import_from"][0]["secrets"] = json!({}), &format!("{AT}/0/secrets"), "minProperties");
    cases.refused("a key pill does not know", calendars.clone(), |m| m["auth"]["providers"][0]["import_from"][0]["label"] = json!("x"), &format!("{AT}/0/label"), "propertyNames");
    cases.refused("a hint too long", calendars.clone(), |m| m["auth"]["providers"][0]["import_from"][0]["scope_mismatch_hint"] = json!("x".repeat(201)), &format!("{AT}/0/scope_mismatch_hint"), "maxLength");
    cases.refused("a step on a plain page", calendars.clone(), |m| m["auth"]["providers"][1]["setup_steps"][0]["url"] = json!("http://example.com"), "/auth/providers/1/setup_steps/0/url", "pattern");
    cases.refused("a step with no words", calendars, |m| {
        m["auth"]["providers"][1]["setup_steps"][0].as_object_mut().unwrap().remove("text");
    }, "/auth/providers/1/setup_steps/0", "required");
}

/// `auth.test_metered` (IH-2b): a test that costs money is the manifest's
/// to say, a boolean of the integration's, beside one way in or several;
/// the schema and the Rust validator agree on it, and the built-ins whose
/// test calls a metered API say it.
#[test]
fn a_metered_test_is_said_by_its_manifest() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    for (id, shipped) in [
        ("exa", read_json(&pill_dir().join("plugins/integrations/exa/pill-plugin.json"))),
        ("perplexity", read_json(&pill_dir().join("plugins/integrations/perplexity/pill-plugin.json"))),
        ("google-places", read_json(&pill_dir().join("plugins/integrations/google-places/pill-plugin.json"))),
    ] {
        assert_eq!(shipped["auth"]["test_metered"], json!(true), "{id} says its test is metered");
        cases.valid(&format!("{id} as shipped"), shipped, |_| {});
    }
    cases.valid("a metered test", template(), |m| m["auth"]["test_metered"] = json!(true));
    cases.valid("a test said not metered", template(), |m| m["auth"]["test_metered"] = json!(false));
    cases.valid("a metered test beside two ways in", template(), |m| {
        m["auth"] = two_ways();
        m["auth"]["test_metered"] = json!(true);
    });
    cases.refused("metered as text", template(), |m| m["auth"]["test_metered"] = json!("true"), "/auth/test_metered", "type");
    cases.refused("metered on one way in", template(), |m| {
        m["auth"] = two_ways();
        m["auth"]["providers"][1]["test_metered"] = json!(true);
    }, "/auth/providers/1/test_metered", "propertyNames");
    let read: pill_plugin::integration::IntegrationAuth = serde_json::from_value(json!({ "flow": "none" })).unwrap();
    assert!(!read.test_metered, "left out, not metered");
    assert!(serde_json::to_value(&read).unwrap().get("test_metered").is_none(), "false is left out as written");
}

/// `itm_01M9WFBJET4S81Z8PMY4NYWDV1`: a probe's JSON check, the owner's
/// sign-out, a profile's file variables and an integration's own output
/// redaction, as the schema and `IntegrationManifest::check` both read them.
#[test]
fn the_third_runtime_waves_fields_read_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    cases.valid("a test whose JSON is checked", template(), |m| m["auth"]["test_json_match"] = json!({ "authenticated": true, "data.user.ok": 1, "state": "active", "error": null }));
    cases.refused("a JSON check with no test", template(), |m| m["auth"] = json!({ "flow": "none", "test_json_match": { "authenticated": true } }), "/auth", "required");
    cases.refused("a JSON check expecting an object", template(), |m| m["auth"]["test_json_match"] = json!({ "data": { "ok": true } }), "/auth/test_json_match/data", "anyOf");
    cases.refused("a JSON check with a path that is no dot path", template(), |m| m["auth"]["test_json_match"] = json!({ "a..b": true }), "/auth/test_json_match/a..b", "propertyNames");
    cases.valid("the owner's sign-out", template(), |m| m["auth"]["logout_args"] = json!(["auth", "logout"]));
    cases.refused("a sign-out with an empty word", template(), |m| m["auth"]["logout_args"] = json!(["auth", ""]), "/auth/logout_args/1", "minLength");
    cases.valid("a file of the profile's own", template(), |m| m["profiles"]["file_envs"] = json!({ "EXAMPLE_AUTH_FILE": "example/session.json" }));
    cases.refused("a file out of the profile", template(), |m| m["profiles"]["file_envs"] = json!({ "EXAMPLE_AUTH_FILE": "../session.json" }), "/profiles/file_envs/EXAMPLE_AUTH_FILE", "pattern");
    cases.refused("a file named as the profile's secrets", template(), |m| m["profiles"]["file_envs"] = json!({ "EXAMPLE_AUTH_FILE": "example/secrets.json" }), "/profiles/file_envs/EXAMPLE_AUTH_FILE", "not");
    cases.refused("a file variable pill sets", template(), |m| m["profiles"]["file_envs"] = json!({ "HOME": "example/session.json" }), "/profiles/file_envs/HOME", "propertyNames");
    cases.valid("card numbers scrubbed", template(), |m| m["runtime"]["output_redaction"] = json!({ "presets": ["payment_card"] }));
    cases.valid("a pattern of its own scrubbed", template(), |m| m["runtime"]["output_redaction"] = json!({ "patterns": ["tok_[A-Za-z0-9]+"] }));
    cases.refused("an output redaction that scrubs nothing", template(), |m| m["runtime"]["output_redaction"] = json!({}), "/runtime/output_redaction", "anyOf");
    cases.refused("a preset pill does not know", template(), |m| m["runtime"]["output_redaction"] = json!({ "presets": ["ssn"] }), "/runtime/output_redaction/presets/0", "enum");
    cases.refused("an output redaction on a remote MCP", remote(), |m| m["runtime"]["output_redaction"] = json!({ "presets": ["payment_card"] }), "/runtime/output_redaction", "false");
    // Review 1: a stdio MCP server's tool calls are not scrubbed by it, so it is refused there too.
    cases.refused("an output redaction on a stdio MCP server", template(), |m| {
        m["runtime"]["mode"] = json!("stdio_mcp");
        // Its triggers are a command's, which an MCP server has none of.
        m.as_object_mut().unwrap().remove("triggers");
        m["runtime"]["output_redaction"] = json!({ "presets": ["payment_card"] });
    }, "/runtime/output_redaction", "false");
    cases.refused("a JSON check of more than 8 paths", template(), |m| m["auth"]["test_json_match"] = json!({ "a": 1, "b": 1, "c": 1, "d": 1, "e": 1, "f": 1, "g": 1, "h": 1, "i": 1 }), "/auth/test_json_match", "maxProperties");
    cases.refused("a pattern of only spaces", template(), |m| m["runtime"]["output_redaction"] = json!({ "patterns": ["  "] }), "/runtime/output_redaction/patterns/0", "pattern");
    cases.refused("a file named as one of the profile's own folders, any case", template(), |m| m["profiles"]["file_envs"] = json!({ "EXAMPLE_AUTH_FILE": "Config" }), "/profiles/file_envs/EXAMPLE_AUTH_FILE", "not");
}

/// Wave AMN-1b: `profiles.secret_config_file` (Contabo's `cntb --config`),
/// as the schema and `IntegrationManifest::check` both read it.
#[test]
fn a_secret_config_file_reads_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let contabo = read_json(&pill_dir().join("plugins/integrations/contabo/pill-plugin.json"));
    assert_eq!(contabo["profiles"]["secret_config_file"]["flag"], "--config");
    cases.valid("Contabo as shipped", contabo.clone(), |_| {});
    cases.valid("a joined flag and the format left out", contabo.clone(), |m| {
        m["profiles"]["secret_config_file"]["flag"] = json!("--config=");
        m["profiles"]["secret_config_file"].as_object_mut().unwrap().remove("format");
    });
    cases.valid("a TOML file of one secret", contabo.clone(), |m| {
        m["profiles"]["secret_config_file"]["format"] = json!("toml");
        m["profiles"]["secret_config_file"]["entries"] = json!({ "password": { "secret": "api_password" } });
    });
    let at = "/profiles/secret_config_file";
    cases.refused("a key the file does not take", contabo.clone(), |m| m["profiles"]["secret_config_file"]["path"] = json!("x.yaml"), &format!("{at}/path"), "propertyNames");
    cases.refused("a flag that is no flag", contabo.clone(), |m| m["profiles"]["secret_config_file"]["flag"] = json!("config"), &format!("{at}/flag"), "pattern");
    cases.refused("a flag with a value", contabo.clone(), |m| m["profiles"]["secret_config_file"]["flag"] = json!("--config=/tmp/x"), &format!("{at}/flag"), "pattern");
    cases.refused("a format pill cannot write", contabo.clone(), |m| m["profiles"]["secret_config_file"]["format"] = json!("ini"), &format!("{at}/format"), "enum");
    cases.refused("no entries", contabo.clone(), |m| m["profiles"]["secret_config_file"]["entries"] = json!({}), &format!("{at}/entries"), "minProperties");
    cases.refused("a dotted key", contabo.clone(), |m| m["profiles"]["secret_config_file"]["entries"]["oauth2.password"] = json!({ "secret": "api_password" }), &format!("{at}/entries/oauth2.password"), "propertyNames");
    cases.refused("a secret and a field at once", contabo.clone(), |m| m["profiles"]["secret_config_file"]["entries"]["oauth2-password"] = json!({ "secret": "api_password", "field": "api_user" }), &format!("{at}/entries/oauth2-password"), "oneOf");
    cases.refused("a source pill does not know", contabo.clone(), |m| m["profiles"]["secret_config_file"]["entries"]["oauth2-password"] = json!({ "env": "CNTB_OAUTH2_PASSWORD" }), &format!("{at}/entries/oauth2-password"), "oneOf");
    cases.refused("a secret that is no name", contabo.clone(), |m| m["profiles"]["secret_config_file"]["entries"]["oauth2-password"] = json!({ "secret": "API_PASSWORD" }), &format!("{at}/entries/oauth2-password"), "oneOf");
    cases.refused("no flag", contabo, |m| {
        m["profiles"]["secret_config_file"].as_object_mut().unwrap().remove("flag");
    }, at, "required");
    cases.refused("a stdio MCP server's file", template(), |m| {
        m["runtime"]["mode"] = json!("stdio_mcp");
        m.as_object_mut().unwrap().remove("triggers");
        m["runtime"]["blocked_flags"] = json!([{ "flag": "--config" }]);
        m["profiles"]["secret_config_file"] = json!({ "flag": "--config", "entries": { "token": { "secret": "token" } } });
    }, at, "false");
}

/// `itm_01MA5TKEHPPHYTZ38Y4XRV0RAG`: `profiles.pinned_config_file`
/// (Conftest's `conftest --config-file`), as the schema and
/// `IntegrationManifest::check` both read it.
#[test]
fn a_pinned_config_file_reads_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let conftest = read_json(&pill_dir().join("plugins/integrations/conftest/pill-plugin.json"));
    assert_eq!(conftest["profiles"]["pinned_config_file"], json!({ "flag": "--config-file", "extension": "toml" }));
    let set = |key: &'static str, value: Value| move |m: &mut Value| m["profiles"]["pinned_config_file"][key] = value.clone();
    cases.valid("Conftest as shipped", conftest.clone(), |_| {});
    cases.valid("a joined flag", conftest.clone(), set("flag", json!("--config-file=")));
    cases.valid("a text of its own", conftest.clone(), set("content", json!("[a]\r\n\tb = \"é\"\n")));
    let at = "/profiles/pinned_config_file";
    cases.refused("a key the file does not take", conftest.clone(), set("path", json!("x.toml")), &format!("{at}/path"), "propertyNames");
    cases.refused("a flag that is no flag", conftest.clone(), set("flag", json!("config-file")), &format!("{at}/flag"), "pattern");
    cases.refused("a flag with a value", conftest.clone(), set("flag", json!("--config-file=/tmp/x")), &format!("{at}/flag"), "pattern");
    for extension in ["", ".toml", "TOML", "tar.gz", "../x", "abcdefghijklmnopq"] {
        cases.refused("an extension that is none", conftest.clone(), set("extension", json!(extension)), &format!("{at}/extension"), "pattern");
    }
    for content in ["a\u{0}b", "a\u{1b}[31m", "a\u{85}b"] {
        cases.refused("a control character", conftest.clone(), set("content", json!(content)), &format!("{at}/content"), "pattern");
    }
    cases.refused("a text past its cap", conftest.clone(), set("content", json!("x".repeat(65_537))), &format!("{at}/content"), "maxLength");
    for key in ["flag", "extension"] {
        cases.refused("one left out", conftest.clone(), move |m| {
            m["profiles"]["pinned_config_file"].as_object_mut().unwrap().remove(key);
        }, at, "required");
    }
    let pinned = |m: &mut Value| {
        m["runtime"]["blocked_flags"] = json!([{ "flag": "--config" }]);
        m["profiles"]["pinned_config_file"] = json!({ "flag": "--config", "extension": "toml" });
    };
    // An audited built-in's alone.
    cases.refused("a custom plugin's file", template(), pinned, at, "false");
    cases.refused("a file of one that is not built in", conftest.clone(), |m| m["built_in"] = json!(false), at, "false");
    cases.refused("a stdio MCP server's file", template(), |m| {
        m["runtime"]["mode"] = json!("stdio_mcp");
        m.as_object_mut().unwrap().remove("triggers");
        pinned(m);
    }, at, "false");
    // A run has one config file.
    let contabo = read_json(&pill_dir().join("plugins/integrations/contabo/pill-plugin.json"));
    cases.refused("both config files", contabo, |m| {
        m["runtime"]["blocked_flags"].as_array_mut().unwrap().push(json!({ "flag": "--settings" }));
        m["profiles"]["pinned_config_file"] = json!({ "flag": "--settings", "extension": "toml" });
    }, "/profiles", "not");
}

/// `itm_01MAXR18ZPA5CN0MSC5XQDS0MB`: `profiles.session_scope_env`, a `cli`'s
/// alone, as the schema and `IntegrationManifest::check` both read it.
#[test]
fn a_session_scope_reads_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let at = "/profiles/session_scope_env";
    cases.valid("a cli that names one", template(), |m| m["profiles"]["session_scope_env"] = json!("EXAMPLE_SCOPE"));
    cases.refused("a name that is no variable's", template(), |m| m["profiles"]["session_scope_env"] = json!("example scope"), at, "pattern");
    cases.refused("more than a name", template(), |m| m["profiles"]["session_scope_env"] = json!({ "env": "EXAMPLE_SCOPE" }), at, "type");
    cases.refused("a stdio MCP server", template(), |m| {
        m["profiles"]["session_scope_env"] = json!("EXAMPLE_SCOPE");
        m["runtime"]["mode"] = json!("stdio_mcp");
        m.as_object_mut().unwrap().remove("triggers");
    }, "/runtime/mode", "const");
}

/// `itm_01MA17E4M7D0DXKKTVH85CTSAS`: `profiles.isolate_home`, a `cli`'s or
/// a built-in's `stdio_mcp` server's and never beside what macOS finds from
/// the person's own `HOME`, as the schema and `IntegrationManifest::check`
/// both read it.
#[test]
fn isolate_home_reads_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let on = || {
        let mut manifest = template();
        manifest["profiles"]["isolate_home"] = json!(true);
        manifest
    };
    let at = "/profiles/isolate_home";
    cases.valid("a cli that asks for it", on(), |_| {});
    cases.valid("one that says it does not", template(), |m| m["profiles"]["isolate_home"] = json!(false));
    cases.valid("no OS permission, said as an empty list", on(), |m| m["permissions"]["os_permissions"] = json!([]));
    cases.valid("off, beside a Keychain namespace", template(), |m| {
        m["profiles"]["isolate_home"] = json!(false);
        m["profiles"]["isolation"] = json!("keychain_namespace");
        m["profiles"]["profile_env_var"] = json!("EXAMPLE_PROFILE");
    });
    cases.refused("a word for it", template(), |m| m["profiles"]["isolate_home"] = json!("yes"), at, "type");
    let server = |built_in: bool| {
        let mut manifest = on();
        manifest["runtime"]["mode"] = json!("stdio_mcp");
        manifest.as_object_mut().unwrap().remove("triggers");
        if built_in {
            manifest["built_in"] = json!(true);
            manifest["tier"] = json!("open_source_mcp");
            manifest["summary"] = json!("Deploys and their status");
        }
        manifest
    };
    cases.valid("a built-in's stdio MCP server", server(true), |_| {});
    cases.refused("a plugin's own stdio MCP server", server(false), |_| {}, at, "const");
    cases.refused("a built-in's in a plugin's tier", server(true), |m| m["tier"] = json!("custom"), at, "const");
    cases.refused("one that says it is not built in", server(false), |m| m["built_in"] = json!(false), at, "const");
    cases.refused("a built-in's remote MCP server", remote(), |m| {
        m["built_in"] = json!(true);
        m["summary"] = json!("Deploys and their status");
        m["profiles"] = json!({ "multi_profile": true, "isolation": "xdg_env", "isolate_home": true });
    }, at, "const");
    cases.refused("a remote MCP server", remote(), |m| m["profiles"] = json!({ "multi_profile": true, "isolation": "xdg_env", "isolate_home": true }), at, "const");
    for (who, asks) in [("a cli", on()), ("a built-in's server", server(true))] {
        cases.refused(&format!("{who} with a Keychain namespace"), asks.clone(), |m| {
            m["profiles"]["isolation"] = json!("keychain_namespace");
            m["profiles"]["profile_env_var"] = json!("EXAMPLE_PROFILE");
        }, "/profiles/isolation", "not");
        cases.refused(&format!("{who} in a folder the machine's profiles share"), asks.clone(), |m| {
            m["profiles"]["config_dir_scope"] = json!("per_machine");
            m["runtime"]["per_machine"] = json!(true);
            m["runtime"]["execution_locality"] = json!("local_host_only");
        }, "/profiles/config_dir_scope", "not");
        cases.refused(&format!("{who} for macOS only"), asks.clone(), |m| {
            m["runtime"]["execution_locality"] = json!("macos_node_only");
            m["runtime"]["os_support"] = json!(["macos"]);
        }, "/runtime/execution_locality", "not");
        cases.refused(&format!("{who} with an OS permission"), asks.clone(), |m| m["permissions"]["os_permissions"] = json!(["automation"]), "/permissions/os_permissions", "maxItems");
        cases.refused(&format!("{who} with a way in's OS permission"), asks, |m| m["auth"]["os_permissions"] = json!(["contacts"]), "/auth/os_permissions", "false");
    }
    let ways = |asks: bool| {
        let mut manifest = on();
        let mut plain = manifest["auth"].take();
        plain["id"] = json!("plain");
        plain["name"] = json!("Plain");
        let mut other = plain.clone();
        other["id"] = json!("other");
        other["name"] = json!("Other");
        if asks {
            other["os_permissions"] = json!(["contacts"]);
        }
        manifest["auth"] = json!({ "providers": [plain, other] });
        manifest
    };
    cases.valid("two ways in, neither asking for an OS permission", ways(false), |_| {});
    cases.refused("one of several ways in's OS permission", ways(true), |_| {}, "/auth/providers/1/os_permissions", "false");
}

/// `itm_01MAH8HM8XH85AXPADP0ZCZAZW`: how a `device_code` way's own command
/// signs in (at a terminal, with a key to give it, with a page and no
/// code), and a device sign-in the hosting machine runs itself, as the
/// schema and `IntegrationManifest::check` both read them.
#[test]
fn device_sign_ins_read_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let tool = || {
        let mut manifest = template();
        manifest["auth"] = json!({ "flow": "device_code", "login_args": ["auth", "login"], "test_args": ["auth", "status"] });
        manifest
    };
    cases.valid("a page and no code", tool(), |m| m["auth"]["login_url_only"] = json!(true));
    cases.valid("a terminal", tool(), |m| m["auth"]["login_terminal"] = json!(true));
    cases.valid("approved from its machine's own network", tool(), |m| m["auth"]["login_same_network"] = json!(true));
    // A page that may show a code instead: the page alone, on pipes.
    let coded = |more: Value| {
        let mut manifest = tool();
        manifest["auth"]["login_url_only"] = json!(true);
        manifest["auth"]["login_complete_args"] = json!(["auth", "login", "--code", "{code}"]);
        manifest["auth"].as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        manifest
    };
    cases.valid("a page that may show a code", coded(json!({})), |_| {});
    cases.refused("a second step with no code in it", coded(json!({})), |m| m["auth"]["login_complete_args"] = json!(["auth", "login"]), "/auth/login_complete_args", "contains");
    cases.refused("a code to paste back beside one to type there", coded(json!({})), |m| remove_at(m, "/auth/login_url_only"), "/auth", "anyOf");
    cases.refused("a second step beside a terminal", coded(json!({ "login_terminal": true })), |_| {}, "/auth", "anyOf");
    cases.valid("each of them said off, on any way", template(), |m| {
        m["auth"]["login_url_only"] = json!(false);
        m["auth"]["login_same_network"] = json!(false);
        m["auth"]["login_terminal"] = json!(false);
    });
    let at_terminal = || {
        let mut manifest = tool();
        manifest["auth"]["login_terminal"] = json!(true);
        manifest["auth"]["login_terminal_enter_on"] = json!("Press any key");
        manifest
    };
    cases.valid("a key it waits for", at_terminal(), |_| {});
    cases.valid("64 characters", at_terminal(), |m| m["auth"]["login_terminal_enter_on"] = json!("x".repeat(64)));
    let words = "/auth/login_terminal_enter_on";
    cases.refused("65 characters", at_terminal(), |m| m["auth"]["login_terminal_enter_on"] = json!("x".repeat(65)), words, "maxLength");
    for bad in ["", "  ", "Press\nany", "Press\tany", "caf\u{e9}"] {
        cases.refused(&format!("{bad:?}"), at_terminal(), |m| m["auth"]["login_terminal_enter_on"] = json!(bad), words, "pattern");
    }
    cases.refused("a key with no terminal", at_terminal(), |m| remove_at(m, "/auth/login_terminal"), "/auth", "required");
    cases.refused("a key with the terminal off", at_terminal(), |m| m["auth"]["login_terminal"] = json!(false), "/auth/login_terminal", "const");
    for key in ["login_terminal", "login_url_only", "login_same_network"] {
        cases.refused(&format!("{key} with no login_args"), template(), |m| {
            m["auth"] = json!({ "flow": "device_code", "oauth": { "token_url": "https://example.com/token", "device_url": "https://example.com/device" } });
            m["auth"][key] = json!(true);
        }, "/auth", "required");
        cases.refused(&format!("{key} on another flow"), template(), |m| {
            m["auth"] = json!({ "flow": "qr_code", "login_args": ["auth"] });
            m["auth"][key] = json!(true);
        }, "/auth/flow", "const");
    }

    let device = || {
        let mut manifest = template();
        manifest["permissions"]["network"] = json!(["auth.example.com", "api.example.com"]);
        manifest["auth"] = json!({ "flow": "device_code", "oauth": {
            "device_url": "https://auth.example.com/oauth/authorize_device", "token_url": "https://auth.example.com/oauth/token", "revoke_url": "https://auth.example.com/oauth/revoke",
            "client_id": "wzzk-YKO_f", "scopes": ["read_user", "repo:read"], "token_env": "EXAMPLE_API_TOKEN" }, "test_args": ["auth", "status"] });
        manifest
    };
    cases.valid("a device sign-in the machine runs", device(), |_| {});
    cases.valid("one with nothing to revoke it at and no scopes", device(), |m| {
        remove_at(m, "/auth/oauth/revoke_url");
        remove_at(m, "/auth/oauth/scopes");
    });
    for key in ["device_url", "token_url", "revoke_url"] {
        let at = format!("/auth/oauth/{key}");
        for bad in ["https://auth.example.com/x?y=1", "https://auth.example.com:8443/x", "https://127.0.0.1/x"] {
            cases.refused(&format!("{key} {bad}"), device(), |m| m["auth"]["oauth"][key] = json!(bad), &at, "pattern");
        }
    }
    cases.refused("a client id of the member's own", device(), |m| {
        m["auth"]["fields"] = json!([{ "name": "client_id", "label": "Client ID" }]);
        m["auth"]["oauth"]["client_id"] = json!("{client_id}");
    }, "/auth/oauth/client_id", "pattern");
    cases.refused("a scope with a space", device(), |m| m["auth"]["oauth"]["scopes"] = json!(["read user"]), "/auth/oauth/scopes/0", "pattern");
    cases.refused("scopes by level", device(), |m| m["auth"]["oauth"]["scopes"] = json!({ "read_only": ["read_user"] }), "/auth/oauth/scopes", "type");
    cases.refused("no test", device(), |m| remove_at(m, "/auth/test_args"), "/auth", "required");
    cases.refused("a secret beside its token", device(), |m| m["auth"]["secrets"] = json!([{ "name": "key", "env": "EXAMPLE_KEY", "label": "Key" }]), "/auth/secrets", "maxItems");
    cases.refused("a sign-out of the program's", device(), |m| m["auth"]["logout_args"] = json!(["auth", "logout"]), "/auth/logout_args", "maxItems");
    // Only the validator and the audit script see two parts at once.
    for (what, change) in [
        ("a host the network does not name", (|m: &mut Value| m["permissions"]["network"] = json!(["api.example.com"])) as fn(&mut Value)),
        ("an MCP server", |m| m["runtime"]["mode"] = json!("stdio_mcp")),
    ] {
        let mut manifest = device();
        change(&mut manifest);
        let why = rust_verdict(&manifest).expect("an integration").expect_err(what);
        assert!(why.contains("permissions.network does not name") || why.contains("runtime.mode cli"), "{what}: {why}");
    }
}

/// `agent_hints.agent_managed_node` (Wave AMN-1, wiki
/// `architecture/agent-managed-cloud-nodes` 4): the schema and
/// `IntegrationManifest::check` take and refuse the same blocks.
#[test]
fn an_agent_managed_node_hint_reads_alike_in_the_schema_and_the_validator() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let node = || {
        json!({
            "supported": true,
            "transports": ["ssh_tunnel", "outbound_join"],
            "cloud_init_flag": "--user-data",
            "provisioning_steps": [
                "Create the server: example server create --name <label> --ssh-key pill-<project> --user-data '<cloud-init text>'",
                "Attach it with agent_node_attach: integration_id example, transport ssh_tunnel, ssh.host <ipv4>, ssh.user root, and no key or key path."
            ],
            "ssh_key_setup": "The project's hub_ssh_public_key from agent_node_list, registered once per project; no key or key path to agent_node_attach.",
            "firewall_guidance": "SSH from the hub only, then the workload's own ports.",
            "session_guidance": "A dedicated session for a long-lived server; a cloud sandbox for builds.",
            "teardown_command": "example server delete <label>"
        })
    };
    let with = |change: fn(&mut Value)| {
        let mut block = node();
        change(&mut block);
        block
    };
    const AT: &str = "/agent_hints/agent_managed_node";
    cases.valid("a whole agent-managed node hint", template(), |m| m["agent_hints"]["agent_managed_node"] = node());
    cases.valid("the least hint: supported and its steps", template(), |m| m["agent_hints"]["agent_managed_node"] = json!({ "supported": true, "provisioning_steps": ["example server create --name <label>"] }));
    cases.valid("one transport", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["transports"] = json!(["outbound_join"])));
    cases.valid("a short cloud-init flag", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["cloud_init_flag"] = json!("-u")));
    cases.valid("a dotted cloud-init flag (argparse)", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["cloud_init_flag"] = json!("--metadata.user_data")));
    cases.valid("16 steps", template(), |m| m["agent_hints"]["agent_managed_node"] = json!({ "supported": true, "provisioning_steps": (0..16).map(|i| format!("step {i}")).collect::<Vec<_>>() }));
    cases.valid("a step of exactly 400 characters", template(), |m| m["agent_hints"]["agent_managed_node"] = json!({ "supported": true, "provisioning_steps": ["x".repeat(400)] }));
    cases.valid("guidance of exactly 800 characters", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["session_guidance"] = json!("x".repeat(800))));
    cases.refused("a hint that says it is not supported", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["supported"] = json!(false)), &format!("{AT}/supported"), "const");
    cases.refused("a hint with no steps", template(), |m| m["agent_hints"]["agent_managed_node"] = json!({ "supported": true }), AT, "required");
    cases.refused("a hint with no supported", template(), |m| m["agent_hints"]["agent_managed_node"] = json!({ "provisioning_steps": ["x"] }), AT, "required");
    cases.refused("an empty list of steps", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["provisioning_steps"] = json!([])), &format!("{AT}/provisioning_steps"), "minItems");
    cases.refused("17 steps", template(), |m| m["agent_hints"]["agent_managed_node"] = json!({ "supported": true, "provisioning_steps": (0..17).map(|i| format!("step {i}")).collect::<Vec<_>>() }), &format!("{AT}/provisioning_steps"), "maxItems");
    cases.refused("a step listed twice", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["provisioning_steps"] = json!(["same", "same"])), &format!("{AT}/provisioning_steps"), "uniqueItems");
    cases.refused("a step past 400 characters", template(), |m| m["agent_hints"]["agent_managed_node"] = json!({ "supported": true, "provisioning_steps": ["x".repeat(401)] }), &format!("{AT}/provisioning_steps/0"), "maxLength");
    cases.refused("a step of two lines", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["provisioning_steps"] = json!(["create\nattach"])), &format!("{AT}/provisioning_steps/0"), "pattern");
    cases.refused("a step that ends in a space", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["provisioning_steps"] = json!(["create "])), &format!("{AT}/provisioning_steps/0"), "pattern");
    cases.refused("a step that starts with a byte order mark", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["provisioning_steps"] = json!(["\u{feff}create"])), &format!("{AT}/provisioning_steps/0"), "pattern");
    cases.refused("a step that hides a zero-width space", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["provisioning_steps"] = json!(["cre\u{200b}ate"])), &format!("{AT}/provisioning_steps/0"), "pattern");
    cases.refused("guidance a bidi override reorders", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["firewall_guidance"] = json!("SSH \u{202e}ylno.")), &format!("{AT}/firewall_guidance"), "pattern");
    cases.refused("a teardown that hides a zero-width space", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["teardown_command"] = json!("example\u{200b} delete")), &format!("{AT}/teardown_command"), "pattern");
    cases.refused("an empty step", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["provisioning_steps"] = json!([""])), &format!("{AT}/provisioning_steps/0"), "minLength");
    cases.refused("no transport", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["transports"] = json!([])), &format!("{AT}/transports"), "minItems");
    cases.refused("a transport named twice", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["transports"] = json!(["ssh_tunnel", "ssh_tunnel"])), &format!("{AT}/transports"), "uniqueItems");
    cases.refused("a transport pill does not know", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["transports"] = json!(["webhook"])), &format!("{AT}/transports/0"), "enum");
    cases.refused("a cloud-init flag that is a word", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["cloud_init_flag"] = json!("user-data")), &format!("{AT}/cloud_init_flag"), "pattern");
    cases.refused("a cloud-init flag with a value", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["cloud_init_flag"] = json!("--user-data=cloud-init.yaml")), &format!("{AT}/cloud_init_flag"), "pattern");
    cases.refused("a cloud-init flag past 64 characters", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["cloud_init_flag"] = json!(format!("--{}", "x".repeat(63)))), &format!("{AT}/cloud_init_flag"), "maxLength");
    cases.refused("guidance past 800 characters", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["firewall_guidance"] = json!("x".repeat(801))), &format!("{AT}/firewall_guidance"), "maxLength");
    cases.refused("guidance of two lines", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["ssh_key_setup"] = json!("one\u{2028}two")), &format!("{AT}/ssh_key_setup"), "pattern");
    cases.refused("a teardown of only spaces", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["teardown_command"] = json!("   ")), &format!("{AT}/teardown_command"), "pattern");
    cases.refused("a teardown past 400 characters", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["teardown_command"] = json!("x".repeat(401))), &format!("{AT}/teardown_command"), "maxLength");
    cases.refused("a field the hint does not take", template(), |m| m["agent_hints"]["agent_managed_node"] = with(|b| b["listen_port"] = json!(8080)), &format!("{AT}/listen_port"), "propertyNames");
    cases.refused("a hint that is not an object", template(), |m| m["agent_hints"]["agent_managed_node"] = json!(true), AT, "type");
}

/// The schema's `shown_as_written` refuses the very characters
/// `check_hint_line` does (`pill_proto::ask::spoofs`), each and no other.
#[test]
fn text_shown_as_written_refuses_the_validators_own_format_characters() {
    let schema = schema();
    let pattern = Regex::new(schema["$defs"]["shown_as_written"]["pattern"].as_str().unwrap()).unwrap();
    for c in '\0'..=char::MAX {
        let text = format!("a{c}b");
        assert_eq!(pattern.is_match(&text), !pill_proto::ask::spoofs(&text, false), "U+{:04X}", c as u32);
    }
}

/// `permissions.unix_sockets` reads alike in the schema and the validator: a
/// `cli`'s alone, each one exact path, never beside a held browser, and none
/// in `~/` beside a `HOME` of the profile's own. But for its length: JSON
/// Schema counts characters, the validator the bytes a socket's path takes.
#[test]
fn unix_sockets_read_alike_in_the_schema_and_the_validator() {
    use pill_proto::integrations_exec::unix_socket_path_check;
    let schema = schema();
    let validator = Validator::new(&schema);
    let whole = |manifest: &Value| (validator.validate(manifest).is_empty(), rust_verdict(manifest).unwrap().is_ok());
    let with = |base: Value, sockets: Value, change: &dyn Fn(&mut Value)| {
        let mut manifest = base;
        if manifest["permissions"].is_null() {
            manifest["permissions"] = json!({});
        }
        manifest["permissions"]["unix_sockets"] = sockets;
        change(&mut manifest);
        manifest
    };
    let nothing = |_: &mut Value| {};
    let isolated = |m: &mut Value| m["profiles"]["isolate_home"] = json!(true);
    for good in [json!([]), json!(["/var/run/app.sock"]), json!(["~/.daemon/app.sock", "/tmp/a.sock"])] {
        assert_eq!(whole(&with(template(), good.clone(), &nothing)), (true, true), "{good}");
    }
    assert_eq!(whole(&with(template(), json!(["/var/run/app.sock"]), &isolated)), (true, true), "an absolute one beside isolate_home");
    let many: Vec<String> = (0..9).map(|n| format!("/run/{n}.sock")).collect();
    for bad in [json!("/run/a.sock"), json!([1]), json!(["/run/a.sock", "/run/a.sock"]), json!(many)] {
        assert_eq!(whole(&with(template(), bad.clone(), &nothing)), (false, false), "{bad}");
    }
    assert_eq!(whole(&with(template(), json!(["~/.daemon/app.sock"]), &isolated)), (false, false), "`~/` beside isolate_home");
    assert_eq!(whole(&with(remote(), json!(["/run/a.sock"]), &nothing)), (false, false), "a remote MCP server");
    assert_eq!(whole(&with(template(), json!(["/run/a.sock"]), &|m| m["runtime"]["remote_browser"] = json!(true))), (false, false), "a held browser");

    let item = schema.pointer("/$defs/integration/properties/permissions/properties/unix_sockets/items").expect("an item schema");
    let (longest, too_long) = (format!("/run/{}", "a".repeat(251)), format!("/run/{}", "a".repeat(252)));
    for path in [
        "/var/run/app.sock", "~/.app.sock", "~/Library/Application Support/App/a.sock", "/run/a..b/...", "", "/", "~", "~/", "~root/a.sock", "a.sock", "./a.sock", "/a.sock", "/run//a.sock", "/run/a.sock/", "/run/./a.sock", "/run/../a.sock", "~/..", "~/.", " /run/a.sock", "/run/a.sock ",
        "/run/a\nb", "/run/a.sock\n", "/run/a\u{7f}", "/run/*.sock", "/run/a?", "/run/[a]", "/run/a\"", "/run/a'", "/run/a\\b", "/run/$A/b", "/run/`a`", "/run/a;b", "/run/a|b", "/run/a&b", "/run/(a)", "/run/{a}", "/run/a\u{80}b", "/run/a\u{85}b", "/run/a\u{9f}b", "/run/a\u{a0}b", "/run/a\u{2028}b", "/run/a\u{2029}b", "/r\u{85}n/a.sock", "/run/caf\u{e9}.sock", too_long.as_str(), longest.as_str(),
    ] {
        assert_eq!(validator.passes(item, &json!(path), "/permissions/unix_sockets/0"), unix_socket_path_check(path).is_ok(), "{path:?}");
    }
    // 131 characters, 257 bytes: the validator's to refuse.
    let wide = format!("/run/{}", "\u{e9}".repeat(126));
    assert_eq!((wide.chars().count(), wide.len()), (131, 257));
    assert!(validator.passes(item, &json!(wide), "/permissions/unix_sockets/0") && unix_socket_path_check(&wide).is_err());
    assert_eq!(whole(&with(template(), json!([wide]), &nothing)), (true, false), "bytes, not characters");
}

/// `#21275` Minor 4: the schema's `runtime.exec_helpers` item refuses
/// every name the node's own list does (`EXEC_HELPERS_REFUSED`, checked by
/// `exec_helper_check`), in any case, with a version suffix and with
/// `.exe` after one, so a name added to one is never missed by the other.
#[test]
fn exec_helpers_refused_in_the_schema_match_the_nodes_own_list() {
    use pill_proto::integrations_exec::{exec_helper_check, EXEC_HELPERS_REFUSED};
    let schema = schema();
    let validator = Validator::new(&schema);
    let item = schema.pointer("/$defs/runtime/properties/exec_helpers/items").expect("runtime.exec_helpers has an item schema");
    let schema_takes = |name: &str| validator.passes(item, &json!(name), "/runtime/exec_helpers/0");
    let mut missed = Vec::new();
    for refused in EXEC_HELPERS_REFUSED {
        let upper = refused.to_ascii_uppercase();
        for name in [refused.to_string(), upper.clone(), format!("{refused}5"), format!("{refused}-5.2"), format!("{upper}.EXE"), format!("{upper}5.EXE")] {
            assert!(exec_helper_check(&name).is_err(), "{name}: the node refuses it");
            if schema_takes(&name) {
                missed.push(name);
            }
        }
    }
    assert!(missed.is_empty(), "the schema's exec_helpers takes what EXEC_HELPERS_REFUSED refuses (add them to its `not` pattern): {missed:?}");
    assert!(!schema_takes("a..b") && exec_helper_check("a..b").is_err(), "`..` is refused by both");
    for name in ["node", "python3", "jq", "Node.exe"] {
        assert!(schema_takes(name) && exec_helper_check(name).is_ok(), "{name}: taken by both");
    }
}

/// The schema's `runtime.egress_ports` item takes a port exactly when a run
/// may name it (`egress_port_check`), and one of `port` and `port_field`.
#[test]
fn egress_ports_in_the_schema_match_the_nodes_own_rule() {
    use pill_proto::integrations_exec::{egress_port_check, EGRESS_PORTS_MOST};
    let schema = schema();
    let validator = Validator::new(&schema);
    let ports = schema.pointer("/$defs/runtime/properties/egress_ports").expect("runtime.egress_ports has a schema");
    assert_eq!(ports["maxItems"], EGRESS_PORTS_MOST);
    let takes = |item: Value| validator.passes(&ports["items"], &item, "/runtime/egress_ports/0");
    for port in (0..=1100).chain([2525, 8443, 65535]) {
        for security in ["tls", "smtp_starttls"] {
            assert_eq!(takes(json!({ "port": port, "security": security })), egress_port_check(port).is_ok(), "{port} {security}");
        }
    }
    assert!(takes(json!({ "port_field": "smtp_port", "security": "smtp_starttls" })));
    for bad in [
        json!({ "port": 65536, "security": "tls" }),
        json!({ "port": 993 }),
        json!({ "security": "tls" }),
        json!({ "port": 993, "port_field": "imap_port", "security": "tls" }),
        json!({ "port": 993, "security": "none" }),
        json!({ "port": 993, "security": "tls", "host": "imap.example.com" }),
    ] {
        assert!(!takes(bad.clone()), "{bad}");
    }
}

/// A sound contract adapter (Foundations F3) on the CLI template: `list`
/// and `set_state` of `work.items@1`, refreshed by the template's poll.
fn with_adapter(mut manifest: Value) -> Value {
    manifest["provides"] = json!(["work.items@1"]);
    manifest["adapters"] = json!({ "work.items@1": {
        "version": "1.0.0",
        "mode": "read_write",
        "refresh": { "poll": "deploys.failed" },
        "ops": {
            "list": { "kind": "cli", "argv": ["deploys", "list", { "arg": "/limit", "as": "int", "prefix": "--limit=" }, "--json"],
                "result": { "items": "/pages/*/items/*", "next": "/next", "id": "/id", "rev": "/updated_at",
                    "fields": { "title": "/name", "state": { "pointer": "/status", "value_map": { "failed": "blocked", "ok": "done" }, "default": "open" } } } },
            "set_state": { "kind": "cli", "argv": ["deploys", "set", { "arg": "/id", "as": "id" }, { "arg": "/state", "as": "enum", "prefix": "--state=", "map": { "done": "finished" } }],
                "result": { "id": "/id", "fields": { "state": "/state" } }, "requires_ask": true }
        }
    } });
    manifest
}

/// Foundations F3: `provides` and `adapters` say what the types and the
/// starter catalog say, and the schema and `IntegrationManifest::check`
/// agree on a sound adapter and on what its closed objects refuse.
#[test]
fn contract_adapters_are_the_types_and_the_catalog() {
    use pill_plugin::integration::ContractAdapterSpec;
    use pill_proto::view_contracts::STARTER_CONTRACTS;
    let schema = schema();
    let defs = &schema["$defs"];
    assert_eq!(strings(&defs["contract_name"]["enum"]), STARTER_CONTRACTS.iter().map(|spec| spec.contract.to_owned()).collect::<BTreeSet<_>>());
    assert_eq!(strings(&defs["contract_adapter"]["properties"]["ops"]["propertyNames"]["enum"]), STARTER_CONTRACTS.iter().flat_map(|spec| spec.ops.iter().map(|op| op.name.to_owned())).collect::<BTreeSet<_>>());
    assert_eq!(strings(&defs["contract_adapter"]["properties"]["mode"]["enum"]), set(&["read_only", "read_write"]));
    assert_eq!(strings(&defs["adapter_effect"]["enum"]), set(&["destructive", "external", "sensitive", "costly"]));
    assert_eq!(strings(&defs["arg_ref"]["properties"]["as"]["enum"]), set(&["id", "int", "enum", "cursor", "bool", "text", "json"]));
    // An adapter with every field filled, as the types write it.
    let full: ContractAdapterSpec = serde_json::from_value(json!({
        "version": "1.0.0", "mode": "read_write", "refresh": { "stream": "a", "poll": "b" },
        "ops": {
            "list": { "kind": "cli", "argv": ["x", { "arg": "/state", "as": "enum", "prefix": "s=", "map": { "done": "d" } }],
                "result": { "items": "", "next": "/n", "id": "/id", "rev": "/r", "fields": { "state": { "pointer": "/s", "value_map": { "a": "done" }, "default": "open" } } },
                "effect_override": "costly", "requires_ask": true,
                "conflict": { "exit_codes": [4], "text_contains": ["stale"], "json_pointer": "/e", "json_values": ["STALE"] } },
            "set_state": { "kind": "mcp", "server": "default", "tool": "t", "args": { "a": 1 }, "tool_schema_sha256": format!("sha256:{}", "0".repeat(64)), "result": {}, "effect_override": "external", "requires_ask": true,
                "conflict": { "error_codes": [-32009], "text_contains": ["stale"], "json_pointer": "/e", "json_values": ["STALE"] } }
        }
    }))
    .unwrap();
    let written = serde_json::to_value(&full).unwrap();
    assert_eq!(keys(&written), keys(&defs["contract_adapter"]["properties"]));
    assert_eq!(keys(&written["refresh"]), keys(&defs["adapter_refresh"]["properties"]));
    assert_eq!(keys(&written["ops"]["list"]), keys(&defs["adapter_cli_op"]["properties"]));
    assert_eq!(keys(&written["ops"]["set_state"]), keys(&defs["adapter_mcp_op"]["properties"]));
    // F3 follow-up: a write's `conflict`, each runtime's own matchers.
    assert_eq!(keys(&written["ops"]["list"]["conflict"]), keys(&defs["adapter_cli_conflict"]["properties"]));
    assert_eq!(keys(&written["ops"]["set_state"]["conflict"]), keys(&defs["adapter_mcp_conflict"]["properties"]));
    assert_eq!(keys(&written["ops"]["list"]["argv"][1]), keys(&defs["arg_ref"]["properties"]));
    assert_eq!(keys(&written["ops"]["list"]["result"]), keys(&defs["result_projection"]["properties"]));
    assert_eq!(keys(&written["ops"]["list"]["result"]["fields"]["state"]), keys(&defs["field_projection"]["oneOf"][1]["properties"]));

    let cases = Cases { validator: Validator::new(&schema) };
    const AT: &str = "/adapters/work.items@1";
    cases.valid("a sound adapter", with_adapter(template()), |_| {});
    cases.valid("a read_only adapter", with_adapter(template()), |m| {
        m["adapters"]["work.items@1"]["mode"] = json!("read_only");
        m["adapters"]["work.items@1"]["ops"].as_object_mut().unwrap().remove("set_state");
    });
    cases.refused("provides twice", with_adapter(template()), |m| m["provides"] = json!(["work.items@1", "work.items@1"]), "/provides", "uniqueItems");
    cases.refused("a `transform` in an adapter", with_adapter(template()), |m| m["adapters"]["work.items@1"]["transform"] = json!("jq ."), &format!("{AT}/transform"), "false");
    cases.refused("a `transform` in an op", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["list"]["transform"] = json!("jq ."), &format!("{AT}/ops/list/transform"), "false");
    cases.refused("an op of no kind", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["list"]["kind"] = json!("shell"), &format!("{AT}/ops/list/kind"), "enum");
    cases.refused("a two-part version", with_adapter(template()), |m| m["adapters"]["work.items@1"]["version"] = json!("1.0"), &format!("{AT}/version"), "pattern");
    cases.refused("a refresh naming nothing", with_adapter(template()), |m| m["adapters"]["work.items@1"]["refresh"] = json!({}), &format!("{AT}/refresh"), "minProperties");
    // F3 follow-up: a CAS write's `conflict`, closed and per runtime.
    let cas = |m: &mut Value, conflict: Value| {
        let set_state = &mut m["adapters"]["work.items@1"]["ops"]["set_state"];
        set_state["argv"].as_array_mut().unwrap().push(json!({ "arg": "/expected_rev", "as": "cursor", "prefix": "rev=" }));
        set_state["conflict"] = conflict;
    };
    cases.valid("a CAS write saying its lost compare-and-set", with_adapter(template()), |m| cas(m, json!({ "exit_codes": [4], "text_contains": ["stale"], "json_pointer": "/error/code", "json_values": ["412"] })));
    cases.refused("an unknown conflict matcher", with_adapter(template()), |m| cas(m, json!({ "regex": ".*" })), &format!("{AT}/ops/set_state/conflict/regex"), "false");
    cases.refused("an MCP error code on a CLI write", with_adapter(template()), |m| cas(m, json!({ "error_codes": [-32009] })), &format!("{AT}/ops/set_state/conflict/error_codes"), "false");
    cases.refused("an empty list of exit codes", with_adapter(template()), |m| cas(m, json!({ "exit_codes": [] })), &format!("{AT}/ops/set_state/conflict/exit_codes"), "minItems");
    cases.refused("a pointer with an empty list of values", with_adapter(template()), |m| cas(m, json!({ "json_pointer": "/e", "json_values": [] })), &format!("{AT}/ops/set_state/conflict/json_values"), "minItems");
    cases.refused("a `*` in an id pointer", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["list"]["result"]["id"] = json!("/items/*/id"), &format!("{AT}/ops/list/result/id"), "pattern");
    // Review M6: every adapter limit counts characters, as `maxLength`
    // does: non-ASCII text at each limit passes the schema and Rust alike.
    let e = |n: usize| "\u{e9}".repeat(n);
    cases.valid("a literal word of 4096 non-ASCII characters", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["list"]["argv"].as_array_mut().unwrap().push(json!(e(4096))));
    cases.valid("a map value of 128 non-ASCII characters", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["set_state"]["argv"][3]["map"]["done"] = json!(e(128)));
    cases.valid("a value_map key of 128 non-ASCII characters", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["list"]["result"]["fields"]["state"]["value_map"][e(128)] = json!("done"));
    cases.valid("a pointer of 256 non-ASCII characters", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["list"]["result"]["rev"] = json!(format!("/{}", e(255))));
    cases.refused("a pointer of 257 non-ASCII characters", with_adapter(template()), |m| m["adapters"]["work.items@1"]["ops"]["list"]["result"]["rev"] = json!(format!("/{}", e(256))), &format!("{AT}/ops/list/result/rev"), "maxLength");
}

/// Review M6: scripts/audit-integrations.mjs keeps its own copy of the
/// starter contract catalog (`STARTER_CONTRACTS`), which it checks every
/// built-in's adapters against: it is pinned here, field for field, to
/// `pill_proto::view_contracts::STARTER_CONTRACTS` (contracts in order, each
/// field's name, kind with its enum words or text `most`, and nullable;
/// each op's name, whether it reads, and its params). Fails where `node`
/// is not on PATH, unless `PILL_ALLOW_MISSING_NODE=1` opts out (then
/// skipped, saying so): a missing `node` never passes the parity silently.
#[test]
fn the_audits_contract_catalog_is_rusts() {
    use pill_proto::view_contracts::STARTER_CONTRACTS;
    let script = pill_dir().join("scripts/audit-integrations.mjs");
    let output = match std::process::Command::new("node").arg(&script).arg("--print-contracts").output() {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if std::env::var("PILL_ALLOW_MISSING_NODE").is_ok_and(|v| v == "1") {
                eprintln!("SKIPPED the_audits_contract_catalog_is_rusts: `node` is not on PATH (PILL_ALLOW_MISSING_NODE=1), so audit-integrations.mjs's STARTER_CONTRACTS went unchecked");
                return;
            }
            panic!("`node` is not on PATH, so audit-integrations.mjs's STARTER_CONTRACTS cannot be checked against Rust's: install node, or set PILL_ALLOW_MISSING_NODE=1 to skip this parity check knowingly");
        }
        Err(err) => panic!("running node {}: {err}", script.display()),
    };
    assert!(output.status.success(), "node {} --print-contracts failed: {}", script.display(), String::from_utf8_lossy(&output.stderr));
    let audit: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|err| panic!("--print-contracts printed no JSON: {err}"));
    let audit = audit.as_array().expect("--print-contracts prints an array");
    // Rust's catalog, in the audit's shape. A kind is said as the contract
    // describes it (`{type, most}`, `{type: "enum", of}`, `{type}`).
    let rust: Vec<Value> = STARTER_CONTRACTS
        .iter()
        .map(|spec| {
            let described = spec.described();
            json!({
                "contract": spec.contract,
                "fields": described["row"]["fields"].clone(),
                "ops": spec.ops.iter().zip(described["ops"].as_array().unwrap()).map(|(op, said)| json!({ "name": op.name, "reads": op.reads(), "params": said["params"].clone() })).collect::<Vec<_>>(),
            })
        })
        .collect();
    let names = |list: &[Value]| list.iter().map(|c| c["contract"].as_str().unwrap_or("?").to_owned()).collect::<Vec<_>>();
    assert_eq!(names(audit.as_slice()), names(rust.as_slice()), "the audit's contracts, in order");
    for (theirs, ours) in audit.iter().zip(&rust) {
        let contract = &ours["contract"];
        assert_eq!(theirs.as_object().map(|o| o.keys().cloned().collect::<BTreeSet<_>>()), Some(set(&["contract", "fields", "ops"])), "{contract}: the audit's keys");
        assert_eq!(theirs["fields"], ours["fields"], "{contract}: fields (name, kind, nullable)");
        assert_eq!(theirs["ops"], ours["ops"], "{contract}: ops (name, reads, params)");
    }
    // The shape compared is the one the audit reads: no kind went unsaid.
    for f in rust.iter().flat_map(|c| c["fields"].as_array().unwrap().iter().chain(c["ops"].as_array().unwrap().iter().flat_map(|op| op["params"].as_array().unwrap()))) {
        assert!(f["kind"]["type"].is_string() && f["nullable"].is_boolean() && f["name"].is_string(), "{f}");
    }
}

/// An integration's icon: a built-in's always, a custom plugin's only when
/// it has one (without, screens show the default icon).
#[test]
fn an_icon_is_a_built_ins_always_and_a_custom_plugins_when_it_has_one() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let audited = |m: &mut Value| {
        m["built_in"] = json!(true);
        m["tier"] = json!("open_source_cli");
        m["summary"] = json!("Deploys and their status");
    };
    cases.valid("a custom plugin with no icon", template(), |m| remove_at(m, "/icon"));
    cases.valid("a built-in with its icon", template(), audited);
    cases.refused("a built-in with no icon", template(), |m| {
        audited(m);
        remove_at(m, "/icon");
    }, "", "required");
    cases.refused("a custom plugin's icon that is not an SVG", template(), |m| m["icon"] = json!("icon.png"), "/icon", "pattern");
}

/// A seed file's ways in and variable, as the schema and the Rust validator
/// both hold them (which ways the manifest has is Rust's alone to say).
#[test]
fn a_seed_file_names_each_way_in_once_and_a_safe_variable() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let seed = |extra: Value| {
        move |m: &mut Value| {
            let mut file = json!({ "path": "config/example/config.ini", "mode": "template", "content": "dir = {{data_dir}}" });
            file.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            m["profiles"]["seed_files"] = json!([file]);
        }
    };
    cases.valid("a seed file its variable points at", template(), seed(json!({ "env": "EXAMPLE_SETTINGS" })));
    cases.valid("a seed file for every way in", template(), seed(json!({ "providers": [] })));
    cases.refused("a way in named twice", template(), seed(json!({ "providers": ["cloud", "cloud"] })), "/profiles/seed_files/0/providers", "uniqueItems");
    cases.refused("a way in that is no id", template(), seed(json!({ "providers": ["Cloud"] })), "/profiles/seed_files/0/providers/0", "pattern");
    for name in ["PATH", "HOME", "lower"] {
        let mut manifest = template();
        seed(json!({ "env": name }))(&mut manifest);
        assert!(!cases.validator.validate(&manifest).is_empty(), "{name}: the schema");
        assert!(matches!(rust_verdict(&manifest), Some(Err(_))), "{name}: the Rust validator");
    }
}

/// `itm_01MA5SQGX3CNSSV42TQMD6WCFC`: `runtime.working_folder_envs` names at
/// most four upper-case variables, each once, for a CLI alone; never one
/// a secret may not go in (`secret_env_name`: `HOME`, `LD_*`, `XDG_*`,
/// `NODE_OPTIONS`, the CA and proxy variables, the zero-telemetry
/// baseline), one pill isolates (`TMPDIR`, `TMP`, `TEMP`, `USERPROFILE`)
/// nor a search path ending `PATH`. The schema and `IntegrationManifest::check`
/// refuse it alike (what else the node reserves is the Rust check's
/// alone: `integration_manifest.rs`).
#[test]
fn working_folder_envs_are_a_clis_own_folder_list_variables() {
    let schema = schema();
    let cases = Cases { validator: Validator::new(&schema) };
    let names = |names: &[&str]| json!(names);
    cases.valid("safe-docx's", template(), |m| m["runtime"]["working_folder_envs"] = names(&["SAFE_DOCX_ALLOWED_ROOTS"]));
    cases.valid("four", template(), |m| m["runtime"]["working_folder_envs"] = names(&["A_ROOTS", "B_ROOTS", "C_ROOTS", "_D_ROOTS"]));
    cases.refused("five", template(), |m| m["runtime"]["working_folder_envs"] = names(&["A_ROOTS", "B_ROOTS", "C_ROOTS", "D_ROOTS", "E_ROOTS"]), "/runtime/working_folder_envs", "maxItems");
    cases.refused("one twice", template(), |m| m["runtime"]["working_folder_envs"] = names(&["A_ROOTS", "A_ROOTS"]), "/runtime/working_folder_envs", "uniqueItems");
    for name in ["HOME", "TMPDIR", "TMP", "TEMP", "USERPROFILE", "PATH", "NODE_PATH", "PYTHONPATH", "LD_PRELOAD", "NODE_OPTIONS", "DO_NOT_TRACK", "XDG_CONFIG_HOME", "SSL_CERT_DIR", "DYLD_INSERT_LIBRARIES", "HTTPS_PROXY"] {
        cases.refused(name, template(), |m| m["runtime"]["working_folder_envs"] = names(&[name]), "/runtime/working_folder_envs/0", "not");
    }
    for name in ["safe_docx_roots", "1ROOTS", "A-B", "A B", ""] {
        cases.refused(&format!("{name:?}"), template(), |m| m["runtime"]["working_folder_envs"] = names(&[name]), "/runtime/working_folder_envs/0", "pattern");
    }
    cases.refused("a string", template(), |m| m["runtime"]["working_folder_envs"] = json!("A_ROOTS"), "/runtime/working_folder_envs", "type");
    cases.refused("a remote MCP's", remote(), |m| m["runtime"]["working_folder_envs"] = names(&["A_ROOTS"]), "/runtime/working_folder_envs", "false");
    cases.refused(
        "a stdio MCP server's",
        template(),
        |m| {
            m["runtime"]["mode"] = json!("stdio_mcp");
            m.as_object_mut().unwrap().remove("triggers");
            m["runtime"]["working_folder_envs"] = names(&["A_ROOTS"]);
        },
        "/runtime/working_folder_envs",
        "false",
    );
}
