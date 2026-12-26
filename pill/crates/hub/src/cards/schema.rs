//! What an interactive card's actions are held to: the names it declares
//! (`actions`, [`declared`]) and its `action_schema`, the JSON Schema (draft 2020-12)
//! every `POST /action` body is held to, in full ([`jsonschema`]).
//!
//! - **Checked when the card is made** ([`schema_ok`]): at most
//!   [`SCHEMA_BYTES_MOST`] and [`SCHEMA_DEPTH_MOST`] deep, a JSON object,
//!   draft 2020-12 (a `$schema` naming another is refused), valid against
//!   its meta-schema, and every `$ref` found within it.
//! - **Lets its card's actions through** ([`takes_declared`]): every action
//!   carries its name as `action`, so a schema that refuses that property,
//!   or one of the declared names in it, is refused with them.
//! - **Nothing fetched.** References resolve within the schema alone: one
//!   to anywhere else (`https:`, `file:`, a remote `$id`'s base) is refused,
//!   never retrieved, so an agent's schema never makes the hub reach out.
//! - **Bounded with every `$ref` written out** ([`Expansion`]). The
//!   validator walks a `$ref`'s target again on each way to it, and makes
//!   every error there before it hands over the first, so a few that each
//!   name the next twice are 2^n errors. What a schema comes to is counted
//!   before it is compiled: at most [`SCHEMA_EXPANDED_MOST`] and
//!   [`SCHEMA_EXPANDED_LEVELS_MOST`] deep, no `$ref` leading back to
//!   itself, each a `#/...` pointer the count can follow.
//! - **What is counted is what is walked** ([`Expansion::parts_ok`]). The
//!   validator finds a `#/...` by the `$id` it is under, and any part with
//!   the root's own takes the root's place, named by a `$ref` or not: so
//!   no part but the whole has one, wherever it sits.
//! - **Bounded each time it is walked** ([`Extent::work`]). For an
//!   `unevaluatedProperties` or `unevaluatedItems` the validator walks the
//!   parts beside it again, so one within another is walked 2.6^n times:
//!   at most [`SCHEMA_UNEVALUATED_MOST`] within one another, and
//!   [`SCHEMA_WORK_MOST`] with every walk counted. The `properties` beside
//!   an `unevaluatedProperties` are walked once all the same, so an object
//!   closed within a property of a closed object adds no walk, and is not
//!   counted as within it.
//! - **That once is the crate's doing, so look again when it is upgraded.**
//!   As read in `jsonschema` 0.66.1: where `unevaluatedProperties` checks
//!   the `properties` beside it (`checked_by_unevaluated`,
//!   `keywords/properties.rs`), `properties` itself says yes without
//!   looking (`CheckedBySiblingValidator`, `keywords/required.rs`); where
//!   it does not, it takes their names alone. Both compile those schemas,
//!   but a compiled one is reused by where it is (`find_compiled`,
//!   `compiler.rs`), so compiling does not double at each level either. A
//!   version that walks or compiles them twice makes the count here too
//!   low.
//! - **That is the yes or no** (`is_valid`). Saying why (`iter_errors`,
//!   `validate`) walks the branches of an `anyOf` or `oneOf` that failed
//!   once more at each level of them: up to `work` times how deep they
//!   nest, so linear in the depth, and that is at most
//!   [`SCHEMA_EXPANDED_LEVELS_MOST`].
//! - **Linear-time patterns.** `pattern` and `patternProperties` run on
//!   the `regex` engine, size-limited, never a backtracking one: a body a
//!   card's visitor posts cannot make a pattern run away. A pattern only a
//!   backtracking engine reads (look-around, back-references) is refused
//!   when the card is made.
//! - **Bounded bodies.** What is checked is already held to
//!   `ACTION_BODY_MOST`, its depth and its strings (`http.rs`).
//! - **Paid for first, off the runtime.** An action, by a public `POST
//!   /action` or from the app's frame, takes its card's rate limit before
//!   its body is checked, and the schema check (one compile, one validation)
//!   runs on a blocking thread (`Cards::blocking`), as do the checks when a
//!   card is made or changed.

use std::collections::{HashMap, HashSet};

use jsonschema::error::ValidationErrorKind;
use jsonschema::{PatternOptions, ValidationError, Validator};
use pill_proto::cards::CardVisibility;
use serde_json::Value;

/// The most bytes an `action_schema` takes, as JSON.
pub const SCHEMA_BYTES_MOST: usize = 16 * 1024;
/// The deepest an `action_schema` nests.
pub const SCHEMA_DEPTH_MOST: usize = 32;
/// The most bytes it comes to with every `$ref` written out as its target.
/// Past [`SCHEMA_BYTES_MOST`], so that only `$ref`s can reach it.
const SCHEMA_EXPANDED_MOST: usize = 64 * 1024;
/// The most schemas within schemas, written out so: the validator calls
/// itself for each, and a worker's stack is 2 MiB. Past what
/// [`SCHEMA_DEPTH_MOST`] leaves room for without a `$ref`.
const SCHEMA_EXPANDED_LEVELS_MOST: usize = 64;
/// The most schemas with an `unevaluatedProperties` or `unevaluatedItems`
/// within one another, written out so. One in the `properties` of another is
/// not within it here ([`Expansion::written_out`]).
const SCHEMA_UNEVALUATED_MOST: usize = 3;
/// The most bytes walked to check one value (yes or no), a part counted
/// each time it is: three within one another alone still allow thousands of
/// walks, with other keywords between them. Room for the largest schema 16
/// times over. Saying why one failed may walk that once more for each level
/// of `anyOf` and `oneOf`: linear in the depth, not held to this.
const SCHEMA_WORK_MOST: usize = 256 * 1024;
/// The most a refused action is explained for: its schema's bytes written
/// out, times its values. Each value may fail each part of the schema, and
/// saying why holds all of those errors at once.
const EXPLAINED_MOST: usize = 1024 * 1024;
/// A compiled pattern's size, and its lazy DFA's cache, at most: room for
/// what an action's field is held to, not for a grammar.
const PATTERN_BYTES_MOST: usize = 32 * 1024;
const PATTERN_DFA_BYTES_MOST: usize = 256 * 1024;
/// The most actions a card declares, and the longest name of one.
pub const ACTIONS_MOST: usize = 32;
pub const ACTION_NAME_MOST: usize = 64;
/// The most characters of why an action does not fit, as told.
const WHY_MOST: usize = 300;

/// The meta-schema an `action_schema` may name as its `$schema`.
const DRAFT_2020_12: [&str; 2] = ["https://json-schema.org/draft/2020-12/schema", "https://json-schema.org/draft/2020-12/schema#"];

fn depth_ok(value: &Value, depth: usize) -> bool {
    if depth > SCHEMA_DEPTH_MOST {
        return false;
    }
    match value {
        Value::Array(items) => items.iter().all(|v| depth_ok(v, depth + 1)),
        Value::Object(map) => map.values().all(|v| depth_ok(v, depth + 1)),
        _ => true,
    }
}

fn compile(schema: &Value) -> Result<Validator, String> {
    jsonschema::draft202012::options()
        .offline()
        .with_pattern_options(PatternOptions::regex().size_limit(PATTERN_BYTES_MOST).dfa_size_limit(PATTERN_DFA_BYTES_MOST))
        .build(schema)
        .map_err(|err| clip(&format!("`action_schema` is not a JSON Schema the hub can check: {}", err.masked())))
}

/// Whether `schema` is an `action_schema` a card may carry.
pub fn schema_ok(schema: &Value) -> Result<(), String> {
    checked(schema).map(|_| ())
}

/// What a schema comes to with every `$ref` written out as its target.
#[derive(Clone, Copy, Default)]
struct Extent {
    /// Its JSON: what the validator may make errors of, for one value.
    bytes: usize,
    /// Schemas within schemas: how deep the validator calls itself.
    levels: usize,
    /// Schemas with an `unevaluatedProperties` or `unevaluatedItems`,
    /// within one another, but for one's own `properties`.
    unevaluated: usize,
    /// Its JSON, as many times as the validator walks it to say whether one
    /// value fits (`is_valid`). Not what collecting the errors of one that
    /// does not walks (`iter_errors`): see [`SCHEMA_WORK_MOST`].
    work: usize,
    /// What an `unevaluated*` over it walks, to find what it evaluates: it
    /// and the parts of it that see the same value, again. At most: each
    /// may be asked about once for every one of those parts.
    evaluates: usize,
    /// Those parts, itself among them.
    parts: usize,
}

impl Extent {
    /// JSON that holds no schema.
    fn written(value: &Value) -> Extent {
        let bytes = serde_json::to_vec(value).map(|b| b.len()).unwrap_or(usize::MAX);
        Extent { bytes, work: bytes, evaluates: bytes, ..Extent::default() }
    }

    /// This and another beside it.
    fn beside(self, other: Extent) -> Extent {
        Extent {
            bytes: self.bytes.saturating_add(other.bytes),
            levels: self.levels.max(other.levels),
            unevaluated: self.unevaluated.max(other.unevaluated),
            work: self.work.saturating_add(other.work),
            evaluates: self.evaluates.saturating_add(other.evaluates),
            parts: self.parts.saturating_add(other.parts),
        }
    }

    /// This under a name of `name` bytes: its quotes, `:` and `,` too.
    fn named(self, name: &str) -> Extent {
        let name = name.len() + 4;
        Extent { bytes: self.bytes.saturating_add(name), work: self.work.saturating_add(name), evaluates: self.evaluates.saturating_add(name), ..self }
    }
}

/// Counts an [`Extent`]. Each `$ref`'s target is counted once and
/// remembered, so counting is quick however far they fan out.
struct Expansion<'a> {
    root: &'a Value,
    /// By target; none while it is being counted, so meeting that again is
    /// a `$ref` that leads back to itself.
    targets: HashMap<*const Value, Option<Extent>>,
}

impl<'a> Expansion<'a> {
    fn of(root: &'a Value) -> Result<Extent, String> {
        let mut expansion = Expansion { root, targets: HashMap::new() };
        expansion.parts_ok()?;
        expansion.target(root, 0)
    }

    /// Whether every part of the schema, named by a `$ref` or not, is one
    /// the validator reads as this module does. It looks for a part's own
    /// address wherever a schema may be, `$defs` and what an unused `$ref`
    /// names included, and lets a later one replace the root's.
    fn parts_ok(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        let mut parts = vec![self.root];
        while let Some(part) = parts.pop() {
            let Value::Object(map) = part else { continue };
            if !seen.insert(std::ptr::from_ref(part)) {
                continue;
            }
            if !std::ptr::eq(part, self.root) {
                own_base_refused(part)?;
            }
            for (keyword, value) in map {
                match (keyword.as_str(), value) {
                    ("$ref", Value::String(to)) => parts.push(self.find(to)?),
                    ("$dynamicRef" | "$recursiveRef", _) => return Err(REFS_BY_POINTER.into()),
                    // A `$ref` into one of these is followed as any is.
                    (keyword, _) if VALUES.contains(&keyword) => {}
                    (keyword, Value::Object(named)) if BY_NAME.contains(&keyword) || PARTS_KEPT.contains(&keyword) => parts.extend(named.values()),
                    (_, Value::Array(items)) => parts.extend(items),
                    (_, value) => parts.push(value),
                }
            }
        }
        Ok(())
    }

    /// `schema` with its `$ref`s written out, `above` levels down.
    fn target(&mut self, schema: &'a Value, above: usize) -> Result<Extent, String> {
        let extent = match self.targets.get(&std::ptr::from_ref(schema)) {
            Some(None) => return Err("`action_schema` has a `$ref` that leads back to itself: write that part out as deep as an action goes".into()),
            Some(Some(extent)) => *extent,
            None => {
                self.targets.insert(schema, None);
                let extent = self.written_out(schema, above)?;
                self.targets.insert(schema, Some(extent));
                extent
            }
        };
        levels_ok(above + extent.levels)?;
        Ok(extent)
    }

    /// `schema` with its `$ref`s written out, counted from its keywords. One
    /// not known here is read as holding schemas that see the same value,
    /// so none that does is passed over.
    fn written_out(&mut self, schema: &'a Value, above: usize) -> Result<Extent, String> {
        let Value::Object(map) = schema else { return Ok(Extent::written(schema)) };
        // On the way down, so that counting never goes deeper than this either.
        levels_ok(above + 1)?;
        let mut all = Extent { bytes: 2, work: 2, evaluates: 2, parts: 1, ..Extent::default() };
        let (mut unevaluated, mut condition, mut by_name) = (0, 0, 0);
        for (keyword, value) in map {
            let mut within = match (keyword.as_str(), value) {
                ("$ref", Value::String(to)) => {
                    let target = self.find(to)?;
                    self.target(target, above + 1)?
                }
                // Schemas in `$defs` count where a `$ref` names them.
                (keyword, _) if VALUES.contains(&keyword) || PARTS_KEPT.contains(&keyword) => Extent::written(value),
                (keyword, Value::Object(named)) if BY_NAME.contains(&keyword) => {
                    named.iter().try_fold(Extent::default(), |all, (name, schema)| Ok::<_, String>(all.beside(self.written_out(schema, above + 1)?.named(name))))?
                }
                (_, Value::Array(items)) => items.iter().try_fold(Extent::default(), |all, schema| Ok::<_, String>(all.beside(self.written_out(schema, above + 1)?.named(""))))?,
                (_, value) => self.written_out(value, above + 1)?,
            };
            match keyword.as_str() {
                "unevaluatedProperties" | "unevaluatedItems" => unevaluated += 1,
                "if" => condition = within.work,
                // Beside an `unevaluatedProperties` these are walked once,
                // never by two keywords (as of `jsonschema` 0.66.1: see the
                // module's words, and look again when it is upgraded), so
                // one in here is not within it: only as deep as it is
                // itself. What does walk them again (an
                // `unevaluated*` further out, over an `anyOf` say) counts
                // that depth and its own.
                "properties" => {
                    by_name = within.unevaluated;
                    within = Extent { unevaluated: 0, evaluates: 0, parts: 0, ..within };
                }
                keyword if OF_OTHER_VALUES.contains(&keyword) => within = Extent { evaluates: 0, parts: 0, ..within },
                _ => {}
            }
            all = all.beside(within.named(keyword));
        }
        if unevaluated > 0 {
            all.unevaluated += 1;
            unevaluated_ok(all.unevaluated)?;
        }
        all.unevaluated = all.unevaluated.max(by_name);
        // Asked for each part that holds only under it.
        all.evaluates = all.evaluates.saturating_add(condition.saturating_mul(all.parts));
        all.work = all.work.saturating_add(all.evaluates.saturating_mul(unevaluated));
        all.evaluates = all.evaluates.saturating_add(all.work.saturating_mul(all.parts));
        all.levels += 1;
        Ok(all)
    }

    /// What a `$ref` names, as the validator finds it, or a refusal.
    fn find(&self, to: &str) -> Result<&'a Value, String> {
        let pointer = to.strip_prefix('#').filter(|p| p.is_empty() || p.starts_with('/')).ok_or(REFS_BY_POINTER)?;
        // The validator reads `%25` as `%`, and this does not: refused, not
        // counted as something else.
        if pointer.contains('%') {
            return Err(REFS_BY_POINTER.into());
        }
        let mut at = self.root;
        for part in pointer.split('/').skip(1) {
            at = at.pointer(&format!("/{part}")).ok_or_else(|| clip(&format!("`action_schema` is not a JSON Schema the hub can check: it has no `{to}`")))?;
            own_base_refused(at)?;
        }
        Ok(at)
    }
}

/// Keywords that hold values, not schemas.
const VALUES: [&str; 4] = ["const", "enum", "default", "examples"];
/// Keywords that hold schemas by name: a name in one is never a keyword.
const BY_NAME: [&str; 4] = ["properties", "patternProperties", "dependentSchemas", "dependencies"];
/// As those, but only for `$ref`s to name.
const PARTS_KEPT: [&str; 2] = ["$defs", "definitions"];
/// Keywords whose schemas say nothing of what an `unevaluated*` beside them
/// asks: they see another value, or evaluate none of this one. As
/// `properties` does, which is counted on its own.
const OF_OTHER_VALUES: [&str; 5] = ["items", "prefixItems", "propertyNames", "contentSchema", "not"];

fn levels_ok(levels: usize) -> Result<(), String> {
    if levels > SCHEMA_EXPANDED_LEVELS_MOST {
        return Err(format!("`action_schema` nests more than {SCHEMA_EXPANDED_LEVELS_MOST} schemas deep with each `$ref` written out"));
    }
    Ok(())
}

fn unevaluated_ok(within: usize) -> Result<(), String> {
    if within > SCHEMA_UNEVALUATED_MOST {
        return Err(format!("`action_schema` has more than {SCHEMA_UNEVALUATED_MOST} `unevaluatedProperties` or `unevaluatedItems` within one another, with each `$ref` written out: `additionalProperties` closes a part by itself"));
    }
    Ok(())
}

/// Why a `$ref` this module cannot follow is refused.
const REFS_BY_POINTER: &str = "`action_schema` is not a JSON Schema the hub can check: each `$ref` in it names a part of it, as `#/$defs/name` does (no other address, `$anchor`, `$dynamicRef` or `%`)";

/// A part with its own `$id` or `$schema` is where the `$ref`s in it start
/// from, or changes how they are read, or takes the place of the whole
/// under the same `$id`, so they are not what they look like. (Draft 4's
/// `id` is one only under a `$schema` that says so: a plain word here.)
fn own_base_refused(part: &Value) -> Result<(), String> {
    if ["$id", "$schema", "$anchor", "$dynamicAnchor"].iter().any(|k| part.get(k).is_some_and(Value::is_string)) {
        return Err("`action_schema` is not a JSON Schema the hub can check: a part of it has its own `$id`, `$schema` or `$anchor`, which only the whole may".into());
    }
    Ok(())
}

/// `schema` held to its bounds and compiled, once.
fn checked(schema: &Value) -> Result<Validator, String> {
    measured(schema).map(|(validator, _)| validator)
}

/// [`checked`], and what the schema comes to written out.
fn measured(schema: &Value) -> Result<(Validator, usize), String> {
    let Some(object) = schema.as_object() else { return Err("`action_schema` is a JSON Schema object".into()) };
    if serde_json::to_vec(schema).map(|b| b.len()).unwrap_or(usize::MAX) > SCHEMA_BYTES_MOST {
        return Err(format!("`action_schema` is at most {} KiB", SCHEMA_BYTES_MOST / 1024));
    }
    if !depth_ok(schema, 0) {
        return Err(format!("`action_schema` nests at most {SCHEMA_DEPTH_MOST} deep"));
    }
    if let Some(named) = object.get("$schema") {
        if !named.as_str().is_some_and(|n| DRAFT_2020_12.contains(&n)) {
            return Err("`action_schema` is JSON Schema draft 2020-12: leave out `$schema`, or name that draft".into());
        }
    }
    let Extent { bytes: size, work, .. } = Expansion::of(schema)?;
    if size > SCHEMA_EXPANDED_MOST {
        return Err(format!("`action_schema` comes to more than {} KiB with each `$ref` written out: name fewer parts, or the same one less often", SCHEMA_EXPANDED_MOST / 1024));
    }
    if work > SCHEMA_WORK_MOST {
        return Err("`action_schema` takes too long to check: put fewer parts under an `unevaluatedProperties` or `unevaluatedItems`".into());
    }
    Ok((compile(schema)?, size))
}

/// Whether `schema` lets through each of the `actions` declared beside it,
/// by its `action` alone. What else a schema asks for (another property
/// that is required, say) is not looked at, and where that decides whether
/// `action` is taken, the schema is given the benefit of the doubt.
pub fn takes_declared(schema: &Value, actions: &[String]) -> Result<(), String> {
    if actions.is_empty() {
        return Ok(());
    }
    let validator = checked(schema)?;
    let elsewhere = may_name_action(schema);
    for name in actions {
        let action = serde_json::json!({ "action": name });
        // Every error is made before the first is seen (`iter_errors` is not
        // lazy), so none is left unread. `checked` bounds how many: by the
        // schema's size written out. Its `work` bounds only the yes or no;
        // these walk a failed `anyOf` or `oneOf` once more at each level, so
        // up to that times the depth. Callers run this off the runtime.
        if validator.iter_errors(&action).any(|err| refuses_action(&err, elsewhere)) {
            return Err(format!("`action_schema` refuses `{name}`, which `actions` declares: every action carries its name as `action`, so allow that in the schema's `properties`, e.g. `\"action\": {{ \"type\": \"string\" }}`"));
        }
    }
    Ok(())
}

/// Whether this error of an action that is its `action` alone would stand
/// whatever else the action carried.
fn refuses_action(err: &ValidationError<'_>, elsewhere: bool) -> bool {
    // `then` and `else` are chosen by properties this action leaves out.
    if err.evaluation_path().as_str().split('/').any(|part| matches!(part, "then" | "else")) {
        return false;
    }
    match err.kind() {
        _ if err.instance_path().as_str() == "/action" => true,
        // Its one property is `action`; and no object is taken at all.
        ValidationErrorKind::AdditionalProperties { .. } | ValidationErrorKind::PropertyNames { .. } | ValidationErrorKind::MaxProperties { limit: 0 } => true,
        ValidationErrorKind::Type { .. } | ValidationErrorKind::FalseSchema => true,
        // A part that did not fit for want of another property may name it.
        ValidationErrorKind::UnevaluatedProperties { .. } => !elsewhere,
        ValidationErrorKind::AnyOf { context } | ValidationErrorKind::OneOfNotValid { context } => context.iter().all(|branch| branch.iter().any(|err| refuses_action(err, elsewhere))),
        _ => false,
    }
}

/// Whether some part of `schema` may be what evaluates `action`, for an
/// `unevaluatedProperties` beside it.
fn may_name_action(schema: &Value) -> bool {
    match schema {
        Value::Object(map) => {
            map.get("properties").is_some_and(|p| p.get("action").is_some())
                || map.contains_key("patternProperties")
                || map.get("additionalProperties").is_some_and(|p| *p != Value::Bool(false))
                || map.values().any(may_name_action)
        }
        Value::Array(items) => items.iter().any(may_name_action),
        _ => false,
    }
}

/// Whether an action fits its card's schema: always a JSON object, and
/// with a schema, one it accepts.
pub fn action_fits(payload: &Value, schema: Option<&Value>) -> Result<(), String> {
    if !payload.is_object() {
        return Err("an action is a JSON object".into());
    }
    let Some(schema) = schema else { return Ok(()) };
    // Checked again, not trusted: a card kept before the check was made.
    let (validator, size) = measured(schema).map_err(|_| "this card's actions cannot be checked: its owner must make it again".to_owned())?;
    if size.saturating_mul(values(payload)) > EXPLAINED_MOST {
        return if validator.is_valid(payload) { Ok(()) } else { Err("the action does not fit".into()) };
    }
    match validator.validate(payload) {
        Ok(()) => Ok(()),
        Err(err) => {
            let at = err.instance_path().to_string();
            let why = err.masked().to_string();
            Err(clip(&if at.is_empty() { format!("the action does not fit: {why}") } else { format!("the action does not fit at `{at}`: {why}") }))
        }
    }
}

/// How many values `value` holds, itself among them.
fn values(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(values).sum(),
        Value::Object(map) => map.values().map(values).sum(),
        _ => 0,
    }
}

/// Whether `names` are actions a card may declare: a few, each once, of
/// `[A-Za-z0-9._-]`.
pub fn names_ok(names: &[String]) -> Result<(), String> {
    if names.len() > ACTIONS_MOST {
        return Err(format!("a card declares at most {ACTIONS_MOST} `actions`"));
    }
    for (at, name) in names.iter().enumerate() {
        if name.is_empty() || name.len() > ACTION_NAME_MOST || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
            return Err(format!("each of `actions` is a name of 1 to {ACTION_NAME_MOST} of `[A-Za-z0-9._-]`"));
        }
        if names[..at].contains(name) {
            return Err(format!("`actions` names `{name}` twice"));
        }
    }
    Ok(())
}

/// Whether a card takes this action by its name: its `action` is one the
/// card declares. A public card that declares none takes none; one kept in
/// Pill, where only the member presses, takes any.
pub fn declared(payload: &Value, actions: &[String], visibility: CardVisibility) -> Result<(), String> {
    if actions.is_empty() {
        return match visibility {
            CardVisibility::PublicLink => Err(NO_ACTIONS.into()),
            CardVisibility::InAppOnly => Ok(()),
        };
    }
    match payload.get("action").and_then(Value::as_str) {
        Some(name) if actions.iter().any(|a| a == name) => Ok(()),
        _ => Err("the action's `action` is not one this card declares".into()),
    }
}

/// What a card that takes no actions answers one.
pub const NO_ACTIONS: &str = "this card takes no actions";

fn clip(text: &str) -> String {
    match text.char_indices().nth(WHY_MOST) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn poll() -> Value {
        json!({
            "type": "object",
            "required": ["choice"],
            "properties": {
                "choice": { "enum": ["yes", "no"] },
                "note": { "type": "string", "maxLength": 20, "pattern": "^[a-z ]*$" },
                "name": { "type": "string", "pattern": "^[A-Za-z][A-Za-z .'-]{0,63}$" },
                "votes": { "type": "array", "items": { "$ref": "#/$defs/vote" }, "maxItems": 3 }
            },
            "$defs": { "vote": { "type": "integer", "minimum": 1, "maximum": 5 } },
            "additionalProperties": false
        })
    }

    #[test]
    fn an_action_is_held_to_its_schema_in_full() {
        let schema = poll();
        schema_ok(&schema).unwrap();
        action_fits(&json!({ "choice": "yes", "note": "fine by me", "votes": [1, 5], "name": "Zoe O'Neil" }), Some(&schema)).unwrap();
        // What the old checks (required, additionalProperties, a property's
        // `type`) let through: an enum, a length, a pattern, a `$ref`'d item,
        // a count.
        for bad in [
            json!({ "choice": "maybe" }),
            json!({ "choice": "yes", "note": "x".repeat(21) }),
            json!({ "choice": "yes", "note": "NO SHOUTING" }),
            json!({ "choice": "yes", "votes": [9] }),
            json!({ "choice": "yes", "votes": [1, 2, 3, 4] }),
            json!({ "choice": "yes", "extra": 1 }),
            json!({ "choice": "yes", "name": " leading space" }),
            json!({}),
        ] {
            assert!(action_fits(&bad, Some(&schema)).is_err(), "{bad}");
        }
        assert_eq!(action_fits(&json!(["yes"]), Some(&schema)).unwrap_err(), "an action is a JSON object");
        assert_eq!(action_fits(&json!("yes"), None).unwrap_err(), "an action is a JSON object");
        action_fits(&json!({ "anything": [1] }), None).unwrap();
    }

    #[test]
    fn a_public_card_takes_only_the_actions_it_declares() {
        let vote = ["vote".to_owned()];
        for visibility in [CardVisibility::PublicLink, CardVisibility::InAppOnly] {
            declared(&json!({ "action": "vote", "choice": 1 }), &vote, visibility).unwrap();
            for bad in [json!({ "action": "pay" }), json!({ "action": "Vote" }), json!({ "action": ["vote"] }), json!({ "choice": "vote" }), json!({})] {
                assert!(declared(&bad, &vote, visibility).is_err(), "{bad}");
            }
        }
        assert_eq!(declared(&json!({ "action": "vote" }), &[], CardVisibility::PublicLink).unwrap_err(), NO_ACTIONS);
        declared(&json!({ "choice": 1 }), &[], CardVisibility::InAppOnly).unwrap();
        names_ok(&["vote".into(), "sign-up.v2".into()]).unwrap();
        for bad in [vec![String::new()], vec!["a b".into()], vec!["vote".into(), "vote".into()], vec!["x".repeat(ACTION_NAME_MOST + 1)], (0..=ACTIONS_MOST).map(|n| format!("a{n}")).collect()] {
            assert!(names_ok(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_schema_that_refuses_the_declared_actions_is_refused_with_them() {
        let vote = ["vote".to_owned()];
        let choice = json!({ "choice": { "enum": ["yes", "no"] } });
        for refuses in [
            poll(),
            json!({ "additionalProperties": false }),
            json!({ "properties": choice, "required": ["choice"], "additionalProperties": false }),
            json!({ "properties": choice, "required": ["choice"], "unevaluatedProperties": false }),
            json!({ "allOf": [{ "properties": choice, "required": ["choice"] }], "unevaluatedProperties": false }),
            json!({ "$ref": "#/$defs/closed", "$defs": { "closed": { "properties": choice, "additionalProperties": false } } }),
            json!({ "patternProperties": { "^choice$": true }, "additionalProperties": false }),
            json!({ "properties": { "action": false } }),
            json!({ "properties": { "action": { "const": "pay" } } }),
            json!({ "properties": { "action": { "type": "integer" } } }),
            json!({ "additionalProperties": { "type": "integer" } }),
            json!({ "propertyNames": { "enum": ["choice"] } }),
            json!({ "maxProperties": 0 }),
            json!({ "type": "array" }),
            json!({ "anyOf": [{ "type": "string" }, { "properties": choice, "additionalProperties": false }] }),
            json!({ "oneOf": [{ "properties": { "action": { "const": "pay" } } }, { "properties": { "action": { "const": "sign" } } }] }),
        ] {
            let why = takes_declared(&refuses, &vote).unwrap_err();
            assert!(why.contains("refuses `vote`") && why.contains("allow that in the schema's `properties`"), "{refuses}: {why}");
            takes_declared(&refuses, &[]).unwrap();
        }
        let one = |name: &str, needs: &str| json!({ "properties": { "action": { "const": name }, needs: true }, "required": ["action", needs], "additionalProperties": false });
        for takes in [
            json!({}),
            json!({ "type": "object", "required": ["choice"], "properties": choice }),
            json!({ "properties": { "action": { "type": "string" }, "choice": true }, "required": ["action", "choice"], "additionalProperties": false }),
            json!({ "patternProperties": { "^a": { "type": "string" } }, "additionalProperties": false }),
            // One shape an action: neither fits yet, one takes `vote`.
            json!({ "oneOf": [one("vote", "choice"), one("pay", "amount")] }),
            json!({ "anyOf": [one("vote", "choice"), { "type": "string" }] }),
            json!({ "allOf": [{ "properties": { "action": true, "choice": true }, "required": ["choice"] }], "unevaluatedProperties": false }),
            json!({ "enum": [{ "action": "vote", "choice": "yes" }] }),
            json!({ "if": { "properties": { "choice": { "const": "yes" } } }, "then": { "properties": { "action": { "const": "pay" } } } }),
            json!({ "not": { "properties": { "choice": { "const": "no" } } } }),
        ] {
            schema_ok(&takes).unwrap();
            takes_declared(&takes, &vote).unwrap_or_else(|why| panic!("{takes}: {why}"));
        }
        // Each of them, not only the first.
        let both = ["vote".to_owned(), "pay".to_owned()];
        assert!(takes_declared(&json!({ "properties": { "action": { "const": "vote" } } }), &both).unwrap_err().contains("refuses `pay`"));
        takes_declared(&json!({ "properties": { "action": { "enum": ["vote", "pay"] } }, "additionalProperties": false }), &both).unwrap();
    }

    #[test]
    fn why_an_action_does_not_fit_says_where_and_is_clipped() {
        let schema = poll();
        let why = action_fits(&json!({ "choice": "yes", "votes": [1, 9] }), Some(&schema)).unwrap_err();
        assert!(why.contains("/votes/1"), "{why}");
        let long = json!({ "type": "object", "properties": { "k": { "enum": (0..400).map(|n| format!("value-{n}")).collect::<Vec<_>>() } } });
        schema_ok(&long).unwrap();
        let why = action_fits(&json!({ "k": "nope" }), Some(&long)).unwrap_err();
        assert!(why.chars().count() <= WHY_MOST + 1, "{}", why.len());
    }

    #[test]
    fn a_schema_is_refused_that_reaches_out_or_runs_away() {
        for (schema, says) in [
            (json!({ "$ref": "https://example.com/schema.json" }), "not a JSON Schema the hub can check"),
            (json!({ "$id": "https://example.com/root.json", "properties": { "a": { "$ref": "other.json" } } }), "not a JSON Schema the hub can check"),
            (json!({ "$ref": "file:///etc/passwd" }), "not a JSON Schema the hub can check"),
            (json!({ "$ref": "#/$defs/missing" }), "not a JSON Schema the hub can check"),
            (json!({ "properties": { "a": { "type": "strnig" } } }), "not a JSON Schema the hub can check"),
            // A back-reference needs a backtracking engine: refused.
            (json!({ "properties": { "a": { "type": "string", "pattern": "^(a+)\\1$" } } }), "not a JSON Schema the hub can check"),
            (json!({ "$schema": "http://json-schema.org/draft-07/schema#" }), "draft 2020-12"),
            (json!(true), "a JSON Schema object"),
            (json!({ "description": "x".repeat(SCHEMA_BYTES_MOST) }), "at most 16 KiB"),
        ] {
            let why = schema_ok(&schema).unwrap_err();
            assert!(why.contains(says), "{schema}: {why}");
        }
        let mut deep = json!({ "type": "object" });
        for _ in 0..SCHEMA_DEPTH_MOST {
            deep = json!({ "properties": { "a": deep } });
        }
        assert!(schema_ok(&deep).unwrap_err().contains("nests at most"));
        // A pattern past the compiled-size limit: refused when made.
        let huge = json!({ "properties": { "a": { "type": "string", "pattern": "^([a-z]{100}){100}$" } } });
        assert!(schema_ok(&huge).unwrap_err().contains("not a JSON Schema the hub can check"));
        schema_ok(&json!({ "$schema": DRAFT_2020_12[0], "type": "object" })).unwrap();
    }

    /// `levels` parts that each name the next one twice under `keyword`,
    /// down to one no bare action fits: 2^levels ways to it.
    fn fan_out(keyword: &str, levels: usize) -> Value {
        let mut defs = serde_json::Map::new();
        for n in 0..levels {
            let next = json!({ "$ref": format!("#/$defs/d{}", n + 1) });
            defs.insert(format!("d{n}"), json!({ keyword: [next, next] }));
        }
        defs.insert(format!("d{levels}"), json!({ "required": ["choice"] }));
        json!({ "$ref": "#/$defs/d0", "$defs": defs })
    }

    #[test]
    fn a_schema_whose_refs_fan_out_is_refused_before_it_is_walked() {
        let vote = ["vote".to_owned()];
        let start = std::time::Instant::now();
        for keyword in ["allOf", "anyOf", "oneOf", "prefixItems"] {
            for levels in [12, 30] {
                let schema = fan_out(keyword, levels);
                for why in [checked(&schema).err().unwrap(), schema_ok(&schema).unwrap_err(), takes_declared(&schema, &vote).unwrap_err()] {
                    assert!(why.contains("more than 64 KiB with each `$ref` written out"), "{keyword} {levels}: {why}");
                }
                // One kept from before is not walked for a visitor either.
                assert!(action_fits(&json!({ "action": "vote" }), Some(&schema)).unwrap_err().contains("cannot be checked"));
            }
            schema_ok(&fan_out(keyword, 5)).unwrap();
        }
        // Whatever keyword holds them, and by whatever name.
        let wide = json!({ "allOf": vec![json!({ "$ref": "#/$defs/d0" }); 2] });
        for holds in [
            json!({ "properties": { "enum": wide } }),
            json!({ "patternProperties": { "^a": wide } }),
            json!({ "additionalProperties": wide }),
            json!({ "dependentSchemas": { "a": wide } }),
            json!({ "items": wide }),
            json!({ "contains": wide }),
            json!({ "not": wide }),
            json!({ "if": true, "then": wide }),
            json!({ "if": false, "else": wide }),
            json!({ "unevaluatedProperties": wide }),
            json!({ "propertyNames": wide }),
        ] {
            let mut schema = fan_out("allOf", 30);
            schema.as_object_mut().unwrap().remove("$ref");
            schema.as_object_mut().unwrap().extend(holds.as_object().unwrap().clone());
            assert!(schema_ok(&schema).unwrap_err().contains("written out"), "{holds}");
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
    }

    #[test]
    fn a_long_line_of_refs_is_refused_before_it_runs_out_of_stack() {
        let vote = ["vote".to_owned()];
        // Each names the next once, `anyOf` the deepest the validator goes for it.
        let line = |parts: usize| {
            let mut defs: serde_json::Map<String, Value> = (0..parts).map(|n| (n.to_string(), json!({ "anyOf": [{ "$ref": format!("#/$defs/{}", n + 1) }] }))).collect();
            defs.insert(parts.to_string(), json!({ "required": ["choice"] }));
            json!({ "$ref": "#/$defs/0", "$defs": defs })
        };
        // The longest there is room for; and its parts named from the far
        // end first, when most of it is counted already.
        let long = line(380);
        assert!(serde_json::to_vec(&long).unwrap().len() <= SCHEMA_BYTES_MOST);
        let mut backwards = line(60);
        backwards["allOf"] = (0..=60).rev().map(|n| json!({ "$ref": format!("#/$defs/{n}") })).collect();
        backwards.as_object_mut().unwrap().remove("$ref");
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                for deep in [long, backwards] {
                    assert!(takes_declared(&deep, &vote).unwrap_err().contains("nests more than 64 schemas deep"));
                }
                takes_declared(&line(30), &vote).unwrap();
                assert!(schema_ok(&line(32)).is_err());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn a_ref_that_leads_back_to_itself_is_refused() {
        for schema in [
            json!({ "$ref": "#" }),
            json!({ "properties": { "reply": { "$ref": "#" } } }),
            json!({ "$ref": "#/$defs/a", "$defs": { "a": { "$ref": "#/$defs/a" } } }),
            json!({ "$ref": "#/$defs/a", "$defs": { "a": { "items": { "$ref": "#/$defs/b" } }, "b": { "anyOf": [{ "$ref": "#/$defs/a" }, true] } } }),
            json!({ "properties": { "a": { "properties": { "b": { "$ref": "#/properties/a" } } } } }),
        ] {
            assert!(schema_ok(&schema).unwrap_err().contains("leads back to itself"), "{schema}");
            assert!(takes_declared(&schema, &["vote".to_owned()]).is_err(), "{schema}");
        }
    }

    #[test]
    fn a_ref_the_count_cannot_follow_is_refused() {
        // Each is a way to fan out, or to name another part than it seems to.
        for schema in [
            json!({ "$ref": "#a", "$defs": { "a": { "$anchor": "a", "type": "object" } } }),
            json!({ "$dynamicRef": "#a", "$defs": { "a": { "$dynamicAnchor": "a", "type": "object" } } }),
            json!({ "$ref": "https://json-schema.org/draft/2020-12/schema" }),
            json!({ "$ref": "#/$defs/a%20b", "$defs": { "a b": { "type": "object" } } }),
            json!({ "$ref": "#/$defs/a", "$defs": { "a": { "$id": "https://example.com/a", "type": "object" } } }),
            json!({ "$ref": "#/$defs/a/$defs/b", "$defs": { "a": { "$id": "https://example.com/a", "$defs": { "b": { "type": "object" } } } } }),
            json!({ "properties": { "a": { "$id": "https://example.com/a", "type": "object" } } }),
        ] {
            assert!(schema_ok(&schema).unwrap_err().contains("not a JSON Schema the hub can check"), "{schema}");
        }
    }

    /// Runs `check` on a thread of its own: what it guards against does not
    /// fail, it never ends or takes all the memory there is.
    fn within_seconds(what: &str, check: impl FnOnce() + Send + 'static) {
        let (done, ended) = std::sync::mpsc::channel();
        let run = std::thread::spawn(move || {
            check();
            let _ = done.send(());
        });
        match ended.recv_timeout(std::time::Duration::from_secs(20)) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("{what}: still running after 20 s"),
            _ => run.join().unwrap(),
        }
    }

    /// `schema` refused for what `says`, by each way to the validator.
    fn refused_everywhere(schema: Value, says: &'static str) {
        within_seconds(&schema.to_string(), move || {
            let vote = ["vote".to_owned()];
            for why in [checked(&schema).err().unwrap(), schema_ok(&schema).unwrap_err(), takes_declared(&schema, &vote).unwrap_err()] {
                assert!(why.contains(says), "{schema}: {why}");
            }
            assert!(action_fits(&json!({ "action": "vote" }), Some(&schema)).unwrap_err().contains("cannot be checked"), "{schema}");
        });
    }

    #[test]
    fn a_part_that_takes_the_roots_place_is_refused_though_nothing_names_it() {
        let own = "its own `$id`, `$schema` or `$anchor`";
        // `$defs` that fan out, for a part to put where the empty `d0` is.
        let far = fan_out("allOf", 30)["$defs"].clone();
        let root = "https://a.co/t";
        let hidden = |id: &str| json!({ "$id": "https://a.co/m", "$defs": { "e": { "$id": id, "$defs": far } } });
        refused_everywhere(json!({ "$id": root, "$ref": "#/$defs/d0", "$defs": { "d0": {}, "m": hidden(root) } }), own);
        // The address of a root that gives none.
        refused_everywhere(json!({ "$ref": "#/$defs/d0", "$defs": { "d0": {}, "m": hidden("json-schema:///") } }), own);
        // Draft 4's name for it, under the `$schema` that makes it one.
        let old = json!({ "$schema": "http://json-schema.org/draft-04/schema#", "id": root, "$defs": far });
        refused_everywhere(json!({ "$id": root, "$ref": "#/$defs/d0", "$defs": { "d0": {}, "m": old } }), own);
        // Wherever it sits, and whichever unused `$ref` leads the validator there.
        let part = json!({ "$id": root, "$defs": far });
        for holds in [
            json!({ "definitions": { "m": part } }),
            json!({ "$defs": { "d0": {}, "m": { "definitions": { "n": { "not": part } } } } }),
            json!({ "$defs": { "d0": {}, "m": { "allOf": [true, part] } } }),
            json!({ "$defs": { "d0": {}, "m": { "properties": { "enum": part } } } }),
            json!({ "$defs": { "d0": {}, "m": { "contentSchema": part } } }),
            json!({ "then": part }),
            json!({ "$defs": { "d0": {}, "m": { "$ref": "#/default/x" } }, "default": { "x": part } }),
            json!({ "$defs": { "d0": {}, "m": { "$ref": "#/$defs/n/const/0" }, "n": { "const": [part] } } }),
        ] {
            let mut schema = json!({ "$id": root, "$ref": "#/$defs/d0", "$defs": { "d0": {} } });
            schema.as_object_mut().unwrap().extend(holds.as_object().unwrap().clone());
            refused_everywhere(schema, own);
        }
        for (part, says) in [
            (json!({ "$anchor": "a" }), own),
            (json!({ "$dynamicAnchor": "a" }), own),
            (json!({ "$schema": DRAFT_2020_12[0] }), own),
            (json!({ "$dynamicRef": "#a" }), "each `$ref` in it names a part of it"),
            (json!({ "$ref": "https://example.com/x" }), "each `$ref` in it names a part of it"),
        ] {
            refused_everywhere(json!({ "$defs": { "m": part } }), says);
        }
    }

    #[test]
    fn an_id_that_is_only_a_word_is_taken() {
        let ids = json!({ "id": { "type": "string" }, "$id": { "type": "string" }, "$schema": { "type": "string" }, "$anchor": { "type": "string" } });
        let schema = json!({ "$id": "https://a.co/t", "type": "object", "required": ["id"], "properties": ids, "$defs": { "unused": { "properties": ids, "required": ["id"] } } });
        schema_ok(&schema).unwrap();
        takes_declared(&schema, &["vote".to_owned()]).unwrap();
        action_fits(&json!({ "action": "vote", "id": "a", "$id": "b" }), Some(&schema)).unwrap();
        action_fits(&json!({ "action": "vote", "id": 1 }), Some(&schema)).unwrap_err();
        action_fits(&json!({ "action": "vote" }), Some(&schema)).unwrap_err();
        // Values that look like a part with an address are not one.
        schema_ok(&json!({ "enum": [{ "$id": "https://a.co/t" }], "default": { "$id": "https://a.co/t" } })).unwrap();
        // Draft 4's `id` is not one here: the part that is named is held to.
        let schema = json!({ "$id": "https://a.co/t", "$ref": "#/$defs/d0", "$defs": { "d0": { "required": ["id"] }, "m": { "id": "https://a.co/t", "$defs": { "d0": {} } } } });
        action_fits(&json!({ "id": 1 }), Some(&schema)).unwrap();
        action_fits(&json!({}), Some(&schema)).unwrap_err();
    }

    /// `levels` schemas, each within an `anyOf` beside the next `keyword`.
    fn unevaluated(keyword: &str, levels: usize, last: Value) -> Value {
        (0..levels).fold(last, |next, _| json!({ "anyOf": [next], keyword: { "type": "string" } }))
    }

    #[test]
    fn unevaluated_parts_within_one_another_are_refused_past_three() {
        let says = "more than 3 `unevaluatedProperties` or `unevaluatedItems` within one another";
        for keyword in ["unevaluatedProperties", "unevaluatedItems"] {
            // 60 levels, 14 in each part: some 10^23 steps for one small action.
            let mut parts: serde_json::Map<String, Value> = (1..3).map(|n| (format!("d{n}"), unevaluated(keyword, 14, json!({ "$ref": format!("#/$defs/d{}", n + 1) })))).collect();
            parts.insert("d3".into(), unevaluated(keyword, 14, json!({})));
            let mut chained = unevaluated(keyword, 14, json!({ "$ref": "#/$defs/d1" }));
            chained["$defs"] = Value::Object(parts);
            assert!(serde_json::to_vec(&chained).unwrap().len() < 4 * 1024);
            refused_everywhere(chained, says);
            for levels in [4, 15] {
                refused_everywhere(unevaluated(keyword, levels, json!({})), says);
            }
            // Counted again where one counted already is named from inside others.
            let mut named_first = json!({ "allOf": [{ "$ref": "#/$defs/two" }, unevaluated(keyword, 2, json!({ "$ref": "#/$defs/two" }))] });
            named_first["$defs"] = json!({ "two": unevaluated(keyword, 2, json!({})) });
            refused_everywhere(named_first, says);
            // Whatever holds them.
            for holds in ["allOf", "oneOf", "prefixItems"] {
                refused_everywhere((0..4).fold(json!({}), |next, _| json!({ holds: [next], keyword: false })), says);
            }
            for holds in ["not", "if", "then", "contains", "items", "additionalProperties", "unevaluatedProperties"] {
                refused_everywhere((0..5).fold(json!({}), |next, _| json!({ holds: next, "allOf": [{ keyword: next }] })), says);
            }
            for levels in 1..=3 {
                schema_ok(&unevaluated(keyword, levels, json!({}))).unwrap();
            }
            // Side by side they are not within one another.
            schema_ok(&json!({ "allOf": vec![unevaluated(keyword, 1, json!({})); 12] })).unwrap();
        }
        // One of each, turn about.
        refused_everywhere((0..4).fold(json!({}), |next, n| json!({ "anyOf": [next], ["unevaluatedProperties", "unevaluatedItems"][n % 2]: false })), says);
    }

    /// `levels` objects, each a property `a` of the next, all closed.
    fn closed(levels: usize, last: Value) -> Value {
        (0..levels).fold(last, |next, _| json!({ "type": "object", "properties": { "action": { "type": "string" }, "a": next }, "unevaluatedProperties": false }))
    }

    /// An action with `levels` objects within one another, and `last` in them.
    fn reaching(levels: usize, last: Value) -> Value {
        (0..levels).fold(last, |next, _| json!({ "a": next }))
    }

    #[test]
    fn objects_closed_within_one_another_by_name_are_taken_and_enforced() {
        let four = closed(4, json!({ "type": "integer" }));
        assert!(serde_json::to_vec(&four).unwrap().len() < 512);
        schema_ok(&four).unwrap();
        takes_declared(&four, &["vote".to_owned()]).unwrap();
        action_fits(&reaching(4, json!(1)), Some(&four)).unwrap();
        action_fits(&reaching(4, json!("one")), Some(&four)).unwrap_err();
        // Each of the four is closed.
        for depth in 0..4 {
            let more = reaching(depth, json!({ "more": 1 }));
            assert!(action_fits(&more, Some(&four)).is_err(), "{more}");
        }
        // Each a shared part and more, as a form is put together.
        let mut shared = (0..6).fold(json!({}), |next, _| json!({ "allOf": [{ "$ref": "#/$defs/named" }], "properties": { "a": next }, "unevaluatedProperties": false }));
        shared["$defs"] = json!({ "named": { "properties": { "name": { "type": "string" } } } });
        schema_ok(&shared).unwrap();
        action_fits(&json!({ "name": "x", "a": { "name": "y", "a": { "name": "z" } } }), Some(&shared)).unwrap();
        action_fits(&json!({ "name": "x", "a": { "name": "y", "a": { "nom": "z" } } }), Some(&shared)).unwrap_err();
    }

    /// The deepest such objects go costs next to nothing, made, taken or
    /// refused: 14 written within one another, and 60 by `$ref`.
    #[test]
    fn objects_closed_within_one_another_by_name_are_quick_however_deep() {
        for keyword in ["unevaluatedProperties", "unevaluatedItems"] {
            let part = |next: Value| json!({ "properties": { "action": true, "a": next }, keyword: false });
            let written = (0..14).fold(json!({ "required": ["choice"] }), |next, _| part(next));
            let mut parts: serde_json::Map<String, Value> = (0..60).map(|n| (format!("d{n}"), part(json!({ "$ref": format!("#/$defs/d{}", n + 1) })))).collect();
            parts.insert("d60".into(), json!({ "required": ["choice"] }));
            // Two levels a part: its `$ref`, and what that names.
            let named = |from: usize| json!({ "$ref": format!("#/$defs/d{from}"), "$defs": parts });
            assert!(schema_ok(&named(0)).unwrap_err().contains("schemas deep"));
            for (schema, depth) in [(written, 14), (named(30), 30)] {
                within_seconds(&format!("{keyword}, {depth} deep"), move || {
                    let start = std::time::Instant::now();
                    schema_ok(&schema).unwrap();
                    takes_declared(&schema, &["vote".to_owned()]).unwrap();
                    action_fits(&reaching(depth, json!({ "choice": 1 })), Some(&schema)).unwrap();
                    action_fits(&reaching(depth, json!({})), Some(&schema)).unwrap_err();
                    assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
                });
            }
        }
    }

    /// Only one's own `properties` add nothing: what walks them again from
    /// further out still counts every part on the way.
    #[test]
    fn parts_under_a_name_still_count_for_what_walks_them_again() {
        let says = "more than 3 `unevaluatedProperties` or `unevaluatedItems` within one another";
        for keyword in ["unevaluatedProperties", "unevaluatedItems"] {
            let turn = |levels: usize| (0..levels).fold(json!({}), |next, _| json!({ "anyOf": [{ "properties": { "a": next }, keyword: false }], keyword: false }));
            schema_ok(&turn(2)).unwrap();
            for levels in [3, 7] {
                refused_everywhere(turn(levels), says);
            }
            // Three, under a name, are three still.
            schema_ok(&closed(4, unevaluated(keyword, 3, json!({})))).unwrap();
            refused_everywhere(closed(4, unevaluated(keyword, 4, json!({}))), says);
            refused_everywhere(json!({ "anyOf": [closed(4, unevaluated(keyword, 3, json!({})))], keyword: false }), says);
        }
    }

    #[test]
    fn a_schema_walked_too_often_is_refused_though_its_parts_are_few() {
        // Three within one another and no more, 16 levels apart: thousands
        // of walks of what is under them, for each of an action's values.
        let far = |unevaluated: &[usize]| {
            let mut next = json!({ "properties": { "a": { "items": { "allOf": vec![json!({ "type": "string" }); 500] } } } });
            let mut parts = serde_json::Map::new();
            for level in 0..48 {
                next = json!({ "oneOf": [next] });
                if unevaluated.contains(&level) {
                    next["unevaluatedProperties"] = json!({ "type": ["string", "array"] });
                }
                if level % 12 == 11 && level < 47 {
                    parts.insert(format!("d{level}"), next);
                    next = json!({ "$ref": format!("#/$defs/d{level}") });
                }
            }
            next["$defs"] = Value::Object(parts);
            next
        };
        let says = "takes too long to check";
        refused_everywhere(far(&[15, 31, 47]), says);
        schema_ok(&far(&[])).unwrap();
        // Asked again for each of the many parts under one condition.
        let costly = json!({ "not": { "properties": { "a": { "items": { "allOf": vec![json!({ "type": "string" }); 300] } } } } });
        let each: Vec<Value> = (0..60).map(|n| json!({ "dependentSchemas": { "action": { "properties": { format!("k{n}"): true } } } })).collect();
        refused_everywhere(json!({ "if": costly, "then": { "allOf": each }, "unevaluatedProperties": false }), says);
        // A long form, one shape for each of its answers, closed once.
        let when = |n: usize| {
            let asks: serde_json::Map<String, Value> = (0..12).map(|k| (format!("answer-{n}-{k}"), json!({ "type": "string", "maxLength": 200 }))).collect();
            json!({ "if": { "properties": { "choice": { "const": n } }, "required": ["choice"] }, "then": { "properties": asks } })
        };
        let form = json!({
            "type": "object",
            "properties": { "action": { "const": "vote" }, "choice": { "type": "integer" } },
            "allOf": (0..24).map(when).collect::<Vec<_>>(),
            "unevaluatedProperties": false
        });
        assert!(serde_json::to_vec(&form).unwrap().len() > SCHEMA_BYTES_MOST * 3 / 4);
        within_seconds("a long form", move || {
            schema_ok(&form).unwrap();
            takes_declared(&form, &["vote".to_owned()]).unwrap();
            action_fits(&json!({ "action": "vote", "choice": 3, "answer-3-1": "yes" }), Some(&form)).unwrap();
            action_fits(&json!({ "action": "vote", "choice": 3, "answer-4-1": "yes" }), Some(&form)).unwrap_err();
        });
    }

    #[test]
    fn a_few_unevaluated_parts_are_taken_and_enforced() {
        let place = json!({ "properties": { "city": { "type": "string" } }, "required": ["city"] });
        let schema = json!({
            "allOf": [{ "$ref": "#/$defs/place" }],
            "properties": {
                "action": { "const": "book" },
                "to": { "allOf": [{ "$ref": "#/$defs/place" }], "properties": { "seats": { "prefixItems": [{ "type": "integer" }], "unevaluatedItems": false } }, "unevaluatedProperties": false }
            },
            "unevaluatedProperties": false,
            "$defs": { "place": place }
        });
        schema_ok(&schema).unwrap();
        takes_declared(&schema, &["book".to_owned()]).unwrap();
        action_fits(&json!({ "action": "book", "city": "Riga", "to": { "city": "Tartu", "seats": [1] } }), Some(&schema)).unwrap();
        for bad in [
            json!({ "action": "book", "city": "Riga", "more": 1 }),
            json!({ "action": "book", "city": "Riga", "to": { "city": "Tartu", "more": 1 } }),
            json!({ "action": "book", "city": "Riga", "to": { "city": "Tartu", "seats": [1, 2] } }),
        ] {
            assert!(action_fits(&bad, Some(&schema)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_part_named_several_times_is_taken_and_enforced_each_time() {
        let schema = json!({
            "$id": "https://example.com/trip",
            "type": "object",
            "required": ["action", "from", "to"],
            "properties": {
                "action": { "const": "book" },
                "from": { "$ref": "#/$defs/place" },
                "to": { "$ref": "#/$defs/place" },
                "via": { "type": "array", "items": { "$ref": "#/$defs/place" } },
                "seat": { "$ref": "#/$defs/a~1b~0c" },
                "bag": { "$ref": "#/$defs/kinds/anyOf/1" },
                // Names a form may use, and a value that only looks like one.
                "$id": { "type": "string" },
                "$ref": { "enum": [{ "$ref": "#/nowhere" }] }
            },
            "$defs": {
                "place": { "type": "object", "required": ["city"], "properties": { "city": { "$ref": "#/$defs/name" } } },
                "name": { "type": "string", "maxLength": 10 },
                "a/b~c": { "enum": ["aisle", "window"] },
                "kinds": { "anyOf": [{ "type": "null" }, { "type": "integer", "maximum": 2 }] }
            },
            "additionalProperties": false
        });
        schema_ok(&schema).unwrap();
        takes_declared(&schema, &["book".to_owned()]).unwrap();
        let trip = |more: Value| {
            let mut trip = json!({ "action": "book", "from": { "city": "Tallinn" }, "to": { "city": "Riga" } });
            trip.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            action_fits(&trip, Some(&schema))
        };
        trip(json!({ "via": [{ "city": "Tartu" }], "seat": "aisle", "bag": 1 })).unwrap();
        for bad in [json!({ "from": {} }), json!({ "to": { "city": "x".repeat(11) } }), json!({ "via": [{ "city": 1 }] }), json!({ "seat": "wing" }), json!({ "bag": 3 })] {
            assert!(trip(bad.clone()).is_err(), "{bad}");
        }
        // As large as one may be, without a `$ref`: never past the count.
        let large = json!({ "properties": (0..550).map(|n| (format!("f{n}"), json!({ "type": "string" }))).collect::<serde_json::Map<_, _>>() });
        assert!(serde_json::to_vec(&large).unwrap().len() > SCHEMA_BYTES_MOST * 3 / 4);
        schema_ok(&large).unwrap();
    }

    #[test]
    fn a_large_action_that_does_not_fit_is_refused_without_every_reason() {
        // Without a `$ref`: each of thousands of values fails each of
        // hundreds of parts, millions of errors to say one thing.
        let schema = json!({ "anyOf": [{ "properties": { "a": { "items": { "allOf": vec![json!({ "type": "string" }); 700] } } } }, false] });
        schema_ok(&schema).unwrap();
        let start = std::time::Instant::now();
        assert_eq!(action_fits(&json!({ "a": vec![1; 4000] }), Some(&schema)).unwrap_err(), "the action does not fit");
        action_fits(&json!({ "a": vec!["x"; 2000] }), Some(&schema)).unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
        // A small one is still told why.
        assert!(action_fits(&json!({ "a": [1] }), Some(&schema)).unwrap_err().contains("the action does not fit: "));
    }

    #[test]
    fn a_pattern_runs_in_linear_time() {
        // Catastrophic for a backtracking engine on a 2 KiB string; the
        // `regex` engine reads it once.
        let schema = json!({ "type": "object", "properties": { "s": { "type": "string", "pattern": "^(a|a)*$" } } });
        schema_ok(&schema).unwrap();
        let start = std::time::Instant::now();
        let s = format!("{}b", "a".repeat(2047));
        assert!(action_fits(&json!({ "s": s }), Some(&schema)).is_err());
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "{:?}", start.elapsed());
    }

    #[test]
    fn a_card_kept_with_a_schema_the_hub_cannot_check_takes_no_actions() {
        let bad = json!({ "$ref": "https://example.com/x.json" });
        assert_eq!(action_fits(&json!({}), Some(&bad)).unwrap_err(), "this card's actions cannot be checked: its owner must make it again");
    }
}
