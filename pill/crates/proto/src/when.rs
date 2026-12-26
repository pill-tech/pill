//! When a part of an ask is asked (Asks v2, slice 3b): a condition on the
//! answers to other parts of the same ask. A part with none is always asked;
//! one with a `when` only while it holds, so choosing an option can open a
//! follow-up and close another. The conditions form no cycle, and at least
//! one part is asked before anything is answered.
//!
//! A leaf reads one part's answer, and only while that part is itself asked:
//! a part that is not asked counts as unanswered, whatever it once held. A
//! private value is never read: `equals` and `any_of` never match one, while
//! `answered` and `non_empty` only see that it was given.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ask::{AnswerValue, PartSpec};

/// How deep conditions nest.
pub const WHEN_DEPTH_MOST: usize = 8;
/// How many conditions one part's `when` holds in all.
pub const WHEN_NODES_MOST: usize = 32;
/// How many conditions an `all` or an `any` joins.
pub const WHEN_CHILDREN_MOST: usize = 16;

/// A condition on the answers to other parts of the same ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// The part's answer chose this option.
    Selected { part: String, option: String },
    /// The part's answer is this value: `yes`, `no`, `always`, the words
    /// (trimmed), the one option chosen, or the model picked (its name,
    /// trimmed; `default` for "Use default").
    Equals { part: String, value: String },
    /// The part's answer is one of these values; for several options
    /// chosen, any of them is.
    AnyOf { part: String, values: Vec<String> },
    /// The part is answered.
    Answered { part: String },
    /// The part is answered with something: words that are not blank, at
    /// least one option, a model picked (not "Use default"), a yes or a no.
    NonEmpty { part: String },
    /// Every one of these holds.
    All(Vec<When>),
    /// At least one of these holds.
    Any(Vec<When>),
    /// This does not hold.
    Not(Box<When>),
}

/// The tool's schema names only the shapes: `reply_formats` gives them whole
/// (`ask_when`), so every tool that takes a part stays small.
impl JsonSchema for When {
    fn schema_name() -> Cow<'static, str> {
        "When".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "Asked only while this holds of other parts' answers: one of selected, equals, any_of, answered, non_empty, all, any, not. Shapes: reply_formats, ask_when."
        })
    }
}

/// A part's answer as a leaf reads it: none while the part is not asked or
/// not answered.
pub type Look<'a> = &'a dyn Fn(&str) -> Option<&'a AnswerValue>;

/// The words an answer is, for `equals` and `any_of`: never a private value.
fn value_words(value: &AnswerValue) -> Option<Cow<'_, str>> {
    match value {
        AnswerValue::Yes => Some("yes".into()),
        AnswerValue::No => Some("no".into()),
        AnswerValue::Always { .. } => Some("always".into()),
        AnswerValue::Text { text } => Some(text.trim().into()),
        AnswerValue::Chosen { options } if options.len() == 1 => Some(options[0].as_str().into()),
        // A model picked reads as its name; "Use default" as `default`.
        AnswerValue::Model { model: Some(model) } => Some(model.model.trim().into()),
        AnswerValue::Model { model: None } => Some("default".into()),
        AnswerValue::Chosen { .. } | AnswerValue::Given { .. } | AnswerValue::Files { .. } => None,
    }
}

impl When {
    /// Whether it holds, reading each part's answer through `look`.
    pub fn holds(&self, look: Look<'_>) -> bool {
        match self {
            When::Selected { part, option } => matches!(look(part), Some(AnswerValue::Chosen { options }) if options.iter().any(|o| o == option)),
            When::Equals { part, value } => look(part).and_then(value_words).is_some_and(|words| words == value.as_str()),
            When::AnyOf { part, values } => match look(part) {
                Some(AnswerValue::Chosen { options }) => options.iter().any(|o| values.contains(o)),
                Some(other) => value_words(other).is_some_and(|words| values.iter().any(|v| v == words.as_ref())),
                None => false,
            },
            When::Answered { part } => look(part).is_some(),
            When::NonEmpty { part } => match look(part) {
                Some(AnswerValue::Text { text }) => !text.trim().is_empty(),
                Some(AnswerValue::Chosen { options }) => !options.is_empty(),
                Some(AnswerValue::Files { files, .. }) => !files.is_empty(),
                // "Use default" picks no model: answered, but empty.
                Some(AnswerValue::Model { model }) => model.as_ref().is_some_and(|m| !m.model.trim().is_empty()),
                Some(_) => true,
                None => false,
            },
            When::All(all) => all.iter().all(|w| w.holds(look)),
            When::Any(any) => any.iter().any(|w| w.holds(look)),
            When::Not(not) => !not.holds(look),
        }
    }

    /// The parts it reads, each once, in order.
    pub fn parts(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        self.each_part(&mut |p| {
            if !out.contains(&p) {
                out.push(p);
            }
        });
        out
    }

    fn each_part<'a>(&'a self, f: &mut impl FnMut(&'a str)) {
        match self {
            When::Selected { part, .. } | When::Equals { part, .. } | When::AnyOf { part, .. } | When::Answered { part } | When::NonEmpty { part } => f(part),
            When::All(list) | When::Any(list) => list.iter().for_each(|w| w.each_part(f)),
            When::Not(not) => not.each_part(f),
        }
    }

    /// Each `selected` in it, however deep: the part it reads and the option
    /// it names. The first `Err` ends the walk.
    fn try_each_selected(&self, f: &mut impl FnMut(&str, &str) -> Result<(), String>) -> Result<(), String> {
        match self {
            When::Selected { part, option } => f(part, option),
            When::Equals { .. } | When::AnyOf { .. } | When::Answered { .. } | When::NonEmpty { .. } => Ok(()),
            When::All(list) | When::Any(list) => list.iter().try_for_each(|w| w.try_each_selected(f)),
            When::Not(not) => not.try_each_selected(f),
        }
    }

    /// Its shape on its own: depth, size, nothing empty.
    pub fn check(&self) -> Result<(), String> {
        let mut nodes = 0;
        self.check_at(1, &mut nodes)?;
        if nodes > WHEN_NODES_MOST {
            return Err(format!("a `when` holds at most {WHEN_NODES_MOST} conditions in all"));
        }
        Ok(())
    }

    fn check_at(&self, depth: usize, nodes: &mut usize) -> Result<(), String> {
        if depth > WHEN_DEPTH_MOST {
            return Err(format!("a `when` nests at most {WHEN_DEPTH_MOST} deep"));
        }
        *nodes += 1;
        if *nodes > WHEN_NODES_MOST {
            return Err(format!("a `when` holds at most {WHEN_NODES_MOST} conditions in all"));
        }
        let named = |part: &str| -> Result<(), String> {
            if part.trim().is_empty() {
                Err("a condition names the `part` it reads".into())
            } else {
                Ok(())
            }
        };
        match self {
            When::Selected { part, option } => {
                named(part)?;
                if option.trim().is_empty() {
                    return Err("`selected` names the `option`".into());
                }
                Ok(())
            }
            When::Equals { part, .. } | When::Answered { part } | When::NonEmpty { part } => named(part),
            When::AnyOf { part, values } => {
                named(part)?;
                if values.is_empty() {
                    return Err("`any_of` lists at least one of the `values`".into());
                }
                Ok(())
            }
            When::All(list) | When::Any(list) => {
                if list.is_empty() || list.len() > WHEN_CHILDREN_MOST {
                    return Err(format!("`all` and `any` join 1 to {WHEN_CHILDREN_MOST} conditions"));
                }
                list.iter().try_for_each(|w| w.check_at(depth + 1, nodes))
            }
            When::Not(not) => not.check_at(depth + 1, nodes),
        }
    }
}

/// Which parts are asked, in the order given: each part's id, its `when`
/// and its answer. A part is asked when it has no `when`, or its `when`
/// holds of the parts that are asked; a part that is not asked reads as
/// unanswered. Conditions that form a cycle (refused as an ask is raised)
/// read as not holding.
pub fn active_parts(parts: &[(&str, Option<&When>, Option<&AnswerValue>)]) -> Vec<bool> {
    let index: BTreeMap<&str, usize> = parts.iter().enumerate().map(|(i, (id, _, _))| (*id, i)).collect();
    // 0: not yet known, 1: being worked out, 2: asked, 3: not asked.
    let mut state = vec![0u8; parts.len()];
    fn visit(i: usize, parts: &[(&str, Option<&When>, Option<&AnswerValue>)], index: &BTreeMap<&str, usize>, state: &mut Vec<u8>) -> bool {
        match state[i] {
            2 => return true,
            3 | 1 => return false,
            _ => {}
        }
        let Some(when) = parts[i].1 else {
            state[i] = 2;
            return true;
        };
        state[i] = 1;
        let mut active = BTreeMap::new();
        for p in when.parts() {
            let on = match index.get(p) {
                Some(&j) => visit(j, parts, index, state),
                None => false,
            };
            active.insert(p, on);
        }
        let look = |p: &str| -> Option<&AnswerValue> {
            match (active.get(p), index.get(p)) {
                (Some(true), Some(&j)) => parts[j].2,
                _ => None,
            }
        };
        let holds = when.holds(&look);
        state[i] = if holds { 2 } else { 3 };
        holds
    }
    (0..parts.len()).map(|i| visit(i, parts, &index, &mut state)).collect()
}

/// Checks the conditions of an ask's parts as it is raised or updated: each
/// within its bounds, naming only other parts of the ask, with no cycle, and
/// at least one part asked before anything is answered.
pub fn check_when_graph(parts: &[(&str, Option<&When>)]) -> Result<(), String> {
    let ids: BTreeSet<&str> = parts.iter().map(|(id, _)| *id).collect();
    for (id, when) in parts {
        let Some(when) = when else { continue };
        when.check().map_err(|why| format!("part `{id}`'s `when`: {why}"))?;
        for p in when.parts() {
            if p == *id {
                return Err(format!("part `{id}`'s `when` reads its own answer"));
            }
            if !ids.contains(p) {
                return Err(format!("part `{id}`'s `when` reads part `{p}`, which the ask does not have"));
            }
        }
    }
    // No cycle: depth first, naming the parts that go round.
    let edges: BTreeMap<&str, Vec<&str>> = parts.iter().map(|(id, when)| (*id, when.map(|w| w.parts()).unwrap_or_default())).collect();
    let mut state: BTreeMap<&str, u8> = BTreeMap::new();
    fn walk<'a>(id: &'a str, edges: &BTreeMap<&'a str, Vec<&'a str>>, state: &mut BTreeMap<&'a str, u8>, path: &mut Vec<&'a str>) -> Result<(), String> {
        match state.get(id) {
            Some(2) => return Ok(()),
            Some(1) => {
                let from = path.iter().position(|p| *p == id).unwrap_or(0);
                let mut round: Vec<String> = path[from..].iter().map(|p| format!("`{p}`")).collect();
                round.push(format!("`{id}`"));
                return Err(format!("the parts' `when`s go round in a cycle: {}", round.join(" reads ")));
            }
            _ => {}
        }
        state.insert(id, 1);
        path.push(id);
        for next in edges.get(id).into_iter().flatten() {
            walk(next, edges, state, path)?;
        }
        path.pop();
        state.insert(id, 2);
        Ok(())
    }
    for (id, _) in parts {
        walk(id, &edges, &mut state, &mut Vec::new())?;
    }
    let asked = active_parts(&parts.iter().map(|(id, when)| (*id, *when, None)).collect::<Vec<_>>());
    if !asked.iter().any(|on| *on) {
        return Err("no part is asked before anything is answered: at least one part has no `when`, or one that holds with no answers".into());
    }
    Ok(())
}

/// [`check_when_graph`], and each `selected` names an option its part has:
/// one of a `choice`'s ids or a `pick`'s entries. One naming any other
/// option, or reading a part of another kind, could never hold, so what it
/// opens would never be asked. `equals` and `any_of` name any value: every
/// part may be answered in words.
pub fn check_when_parts(parts: &[(&str, &PartSpec, Option<&When>)]) -> Result<(), String> {
    check_when_graph(&parts.iter().map(|(id, _, when)| (*id, *when)).collect::<Vec<_>>())?;
    let specs: BTreeMap<&str, &PartSpec> = parts.iter().map(|(id, spec, _)| (*id, *spec)).collect();
    for (id, _, when) in parts {
        let Some(when) = when else { continue };
        when.try_each_selected(&mut |target, option| match specs.get(target) {
            Some(PartSpec::Choice { options, .. }) if options.iter().any(|o| o.id == option) => Ok(()),
            Some(PartSpec::Pick { from, .. }) if from.iter().any(|name| name == option) => Ok(()),
            Some(PartSpec::Choice { .. }) => Err(format!("part `{id}`'s `when` selects option `{option}` of part `{target}`, which has no option with that id")),
            Some(PartSpec::Pick { .. }) => Err(format!("part `{id}`'s `when` selects `{option}` of part `{target}`, which is not in its list (`from`)")),
            Some(spec) => Err(format!(
                "part `{id}`'s `when` has `selected` read part `{target}`, a `{}` part: `selected` only reads a `choice` or `pick` part (use `equals`, `answered` or `non_empty` for another)",
                spec.kind().as_str()
            )),
            // Refused above: every part a `when` reads is one the ask has.
            None => Err(format!("part `{id}`'s `when` reads part `{target}`, which the ask does not have")),
        })?;
    }
    Ok(())
}

/// Every shape a `when` takes, with examples, for `reply_formats`.
pub fn ask_when_format() -> Value {
    json!({
        "how": "A part may carry `when`: it is asked only while that holds of the answers to other parts of the same ask (by their `id`). A part that is not asked reads as unanswered. No cycles; at least one part is asked before anything is answered. A private value never matches `equals` or `any_of`. To ask a question only until another is answered, use `not` with `answered`; never so on a part that acts (an approval or a draft), whose answer a later one would take back.",
        "leaves": {
            "selected": { "shape": { "selected": { "part": "p1", "option": "other" } }, "holds": "the part chose that option" },
            "equals": { "shape": { "equals": { "part": "p1", "value": "yes" } }, "holds": "the answer is `yes`, `no`, `always`, the words (trimmed), or the one option chosen" },
            "any_of": { "shape": { "any_of": { "part": "p1", "values": ["a", "b"] } }, "holds": "the answer is one of them; of several options chosen, any is" },
            "answered": { "shape": { "answered": { "part": "p1" } }, "holds": "the part is answered" },
            "non_empty": { "shape": { "non_empty": { "part": "p1" } }, "holds": "answered with something: words not blank, an option, a yes or a no" },
        },
        "joins": {
            "all": { "shape": { "all": [{ "answered": { "part": "p1" } }, { "equals": { "part": "p2", "value": "no" } }] } },
            "any": { "shape": { "any": [{ "selected": { "part": "p1", "option": "a" } }, { "selected": { "part": "p1", "option": "b" } }] } },
            "not": { "shape": { "not": { "answered": { "part": "p1" } } } },
        },
        "example": [
            { "id": "p1", "kind": "choice", "question": "Which venue?", "options": [{ "id": "hall", "label": "The hall", "consequence": "Seats 200." }, { "id": "other", "label": "Somewhere else", "consequence": "You name it." }] },
            { "id": "p2", "kind": "text", "question": "Where, then?", "when": { "selected": { "part": "p1", "option": "other" } } },
        ],
        "most": { "depth": WHEN_DEPTH_MOST, "conditions": WHEN_NODES_MOST, "joined": WHEN_CHILDREN_MOST },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(v: Value) -> When {
        serde_json::from_value(v).unwrap()
    }

    fn chosen(o: &[&str]) -> AnswerValue {
        AnswerValue::Chosen { options: o.iter().map(|s| (*s).to_owned()).collect() }
    }

    fn text(t: &str) -> AnswerValue {
        AnswerValue::Text { text: t.into() }
    }

    fn holds_with(when: &When, answers: &[(&str, AnswerValue)]) -> bool {
        let look = |p: &str| answers.iter().find(|(id, _)| *id == p).map(|(_, v)| v);
        when.holds(&look)
    }

    #[test]
    fn each_leaf_reads_its_part_and_a_private_value_never_matches() {
        let sel = w(json!({ "selected": { "part": "p1", "option": "b" } }));
        assert!(holds_with(&sel, &[("p1", chosen(&["a", "b"]))]));
        assert!(!holds_with(&sel, &[("p1", chosen(&["a"]))]));
        assert!(!holds_with(&sel, &[]));
        let eq = w(json!({ "equals": { "part": "p1", "value": "yes" } }));
        assert!(holds_with(&eq, &[("p1", AnswerValue::Yes)]));
        assert!(!holds_with(&eq, &[("p1", AnswerValue::No)]));
        assert!(holds_with(&w(json!({ "equals": { "part": "p1", "value": "always" } })), &[("p1", AnswerValue::Always { limits: Default::default() })]));
        assert!(holds_with(&w(json!({ "equals": { "part": "p1", "value": "Paris" } })), &[("p1", text("  Paris "))]));
        assert!(holds_with(&w(json!({ "equals": { "part": "p1", "value": "a" } })), &[("p1", chosen(&["a"]))]));
        assert!(!holds_with(&w(json!({ "equals": { "part": "p1", "value": "a" } })), &[("p1", chosen(&["a", "b"]))]), "several chosen equal no one value");
        let any = w(json!({ "any_of": { "part": "p1", "values": ["b", "c"] } }));
        assert!(holds_with(&any, &[("p1", chosen(&["a", "c"]))]));
        assert!(holds_with(&any, &[("p1", text("b"))]));
        assert!(!holds_with(&any, &[("p1", chosen(&["a"]))]));
        // A private value: never read.
        for secret in [w(json!({ "equals": { "part": "p1", "value": "" } })), w(json!({ "any_of": { "part": "p1", "values": ["", "x"] } }))] {
            assert!(!holds_with(&secret, &[("p1", AnswerValue::GIVEN)]), "{secret:?}");
        }
        assert!(holds_with(&w(json!({ "answered": { "part": "p1" } })), &[("p1", AnswerValue::GIVEN)]));
        assert!(holds_with(&w(json!({ "non_empty": { "part": "p1" } })), &[("p1", AnswerValue::GIVEN)]));
        let non = w(json!({ "non_empty": { "part": "p1" } }));
        assert!(!holds_with(&non, &[("p1", text("  "))]));
        assert!(!holds_with(&non, &[("p1", chosen(&[]))]));
        assert!(holds_with(&non, &[("p1", AnswerValue::No)]));
        assert!(!holds_with(&non, &[]));
    }

    #[test]
    fn joins_combine_and_read_back_as_written() {
        let all = w(json!({ "all": [{ "answered": { "part": "p1" } }, { "not": { "equals": { "part": "p2", "value": "no" } } }] }));
        assert!(holds_with(&all, &[("p1", AnswerValue::Yes)]));
        assert!(!holds_with(&all, &[("p1", AnswerValue::Yes), ("p2", AnswerValue::No)]));
        let any = w(json!({ "any": [{ "selected": { "part": "p1", "option": "a" } }, { "answered": { "part": "p2" } }] }));
        assert!(holds_with(&any, &[("p2", text("x"))]));
        assert!(!holds_with(&any, &[]));
        assert_eq!(all.parts(), vec!["p1", "p2"]);
        let back: When = serde_json::from_value(serde_json::to_value(&all).unwrap()).unwrap();
        assert_eq!(back, all);
        assert_eq!(serde_json::to_value(w(json!({ "any_of": { "part": "p", "values": ["x"] } }))).unwrap(), json!({ "any_of": { "part": "p", "values": ["x"] } }));
    }

    #[test]
    fn a_part_not_asked_reads_as_unanswered_down_the_line() {
        let p2 = w(json!({ "selected": { "part": "p1", "option": "other" } }));
        let p3 = w(json!({ "answered": { "part": "p2" } }));
        let yes = AnswerValue::Yes;
        let other = chosen(&["other"]);
        let hall = chosen(&["hall"]);
        let words = text("The roof");
        assert_eq!(active_parts(&[("p1", None, Some(&other)), ("p2", Some(&p2), Some(&words)), ("p3", Some(&p3), None)]), vec![true, true, true]);
        // p1 changed: p2 is not asked, so p3, which reads p2's answer, is not either.
        assert_eq!(active_parts(&[("p1", None, Some(&hall)), ("p2", Some(&p2), Some(&words)), ("p3", Some(&p3), Some(&yes))]), vec![true, false, false]);
        // Order does not matter.
        assert_eq!(active_parts(&[("p3", Some(&p3), None), ("p2", Some(&p2), Some(&words)), ("p1", None, Some(&other))]), vec![true, true, true]);
    }

    #[test]
    fn the_graph_is_checked_for_bounds_names_cycles_and_a_first_part() {
        let a = w(json!({ "answered": { "part": "p1" } }));
        assert!(check_when_graph(&[("p1", None), ("p2", Some(&a))]).is_ok());
        let me = w(json!({ "answered": { "part": "p2" } }));
        assert!(check_when_graph(&[("p1", None), ("p2", Some(&me))]).unwrap_err().contains("reads its own answer"));
        let gone = w(json!({ "answered": { "part": "p9" } }));
        let why = check_when_graph(&[("p1", None), ("p2", Some(&gone))]).unwrap_err();
        assert!(why.contains("`p2`") && why.contains("`p9`"), "{why}");
        let to2 = w(json!({ "answered": { "part": "p2" } }));
        let to3 = w(json!({ "answered": { "part": "p3" } }));
        let to1 = w(json!({ "answered": { "part": "p1" } }));
        let why = check_when_graph(&[("p0", None), ("p1", Some(&to2)), ("p2", Some(&to3)), ("p3", Some(&to1))]).unwrap_err();
        assert!(why.contains("cycle") && why.contains("`p1` reads `p2` reads `p3` reads `p1`"), "{why}");
        // Every part with a `when` reads another: with no cycle, some part has none and is asked first; with
        // one, the ask is refused before that is reached.
        let why = check_when_graph(&[("p1", Some(&w(json!({ "not": { "answered": { "part": "p2" } } })))), ("p2", Some(&w(json!({ "answered": { "part": "p1" } }))))]).unwrap_err();
        assert!(why.contains("cycle"), "{why}");
        // Bounds.
        let mut deep = json!({ "answered": { "part": "p1" } });
        for _ in 0..8 {
            deep = json!({ "not": deep });
        }
        assert!(w(deep).check().unwrap_err().contains("8 deep"));
        let wide = w(json!({ "all": (0..17).map(|_| json!({ "answered": { "part": "p1" } })).collect::<Vec<_>>() }));
        assert!(wide.check().unwrap_err().contains("1 to 16"));
        let many = w(json!({ "all": (0..3).map(|_| json!({ "any": (0..12).map(|_| json!({ "answered": { "part": "p1" } })).collect::<Vec<_>>() })).collect::<Vec<_>>() }));
        assert!(many.check().unwrap_err().contains("at most 32"));
        assert!(w(json!({ "all": [] })).check().is_err());
        assert!(w(json!({ "any_of": { "part": "p1", "values": [] } })).check().is_err());
        assert!(w(json!({ "selected": { "part": "p1", "option": " " } })).check().is_err());
        assert!(w(json!({ "answered": { "part": "" } })).check().is_err());
    }

    fn spec(v: Value) -> PartSpec {
        serde_json::from_value(v).unwrap()
    }

    /// What `when`, on an approval, is refused with beside a choice
    /// (`venue`), a pick (`days`), a text (`words`) and an approval (`go`).
    fn checked(when: &When) -> Result<(), String> {
        let venue = spec(json!({ "kind": "choice", "question": "Which venue?", "options": [{ "id": "hall", "label": "The hall" }, { "id": "other", "label": "Somewhere else" }] }));
        let days = spec(json!({ "kind": "pick", "question": "Which days?", "from": ["Monday", "Friday"] }));
        let words = spec(json!({ "kind": "text", "question": "Say?" }));
        let go = spec(json!({ "kind": "approve", "action": "Book it", "does": "Books it.", "where": "Its site", "undo": "Cancel it." }));
        check_when_parts(&[("venue", &venue, None), ("days", &days, None), ("words", &words, None), ("go", &go, None), ("then", &go, Some(when))])
    }

    /// `leaf` alone, and inside each join, beside a condition that is sound.
    fn everywhere(leaf: Value) -> Vec<When> {
        let sound = json!({ "answered": { "part": "words" } });
        vec![
            w(leaf.clone()),
            w(json!({ "all": [sound, leaf] })),
            w(json!({ "any": [sound, leaf] })),
            w(json!({ "not": leaf })),
            w(json!({ "all": [sound, { "any": [sound, { "not": leaf }] }] })),
        ]
    }

    #[test]
    fn selected_names_an_option_its_choice_or_pick_has() {
        for (part, option) in [("venue", "hall"), ("venue", "other"), ("days", "Monday"), ("days", "Friday")] {
            for when in everywhere(json!({ "selected": { "part": part, "option": option } })) {
                assert_eq!(checked(&when), Ok(()), "{when:?}");
            }
        }
        // An id is read exactly: never a label, another case or another part's option.
        for (part, option) in [("venue", "ship"), ("venue", "The hall"), ("venue", "Hall"), ("venue", "Monday"), ("days", "Sunday"), ("days", "monday"), ("days", "hall")] {
            for when in everywhere(json!({ "selected": { "part": part, "option": option } })) {
                let why = checked(&when).unwrap_err();
                assert!([part, option, "then"].iter().all(|named| why.contains(&format!("`{named}`"))), "{when:?}: {why}");
            }
        }
    }

    #[test]
    fn selected_reads_only_a_choice_or_a_pick() {
        for (part, kind) in [("words", "text"), ("go", "approve")] {
            for when in everywhere(json!({ "selected": { "part": part, "option": "yes" } })) {
                let why = checked(&when).unwrap_err();
                assert!([part, kind, "then"].iter().all(|named| why.contains(&format!("`{named}`"))), "{when:?}: {why}");
                assert!(why.contains("only reads a `choice` or `pick` part"), "{when:?}: {why}");
            }
        }
        // Every other kind too: none is ever answered with an option chosen.
        for kind in crate::ask::PartKind::ALL {
            let mut one = kind.example();
            one["id"] = json!("p1");
            let read: crate::ask::NewPart = serde_json::from_value(one).unwrap();
            let when = w(json!({ "selected": { "part": "p1", "option": "no such option" } }));
            let words = spec(json!({ "kind": "text", "question": "Say?" }));
            let why = check_when_parts(&[("p1", &read.spec, None), ("p2", &words, Some(&when))]).unwrap_err();
            let chosen_of = matches!(kind, crate::ask::PartKind::Choice | crate::ask::PartKind::Pick);
            assert_eq!(why.contains("only reads"), !chosen_of, "{}: {why}", kind.as_str());
        }
    }

    /// Any part may be answered in words, so `equals` and `any_of` name any
    /// value; and the graph is checked first, as on its own.
    #[test]
    fn other_leaves_name_any_value_and_the_graph_is_still_checked() {
        for leaf in [
            json!({ "equals": { "part": "venue", "value": "the roof" } }),
            json!({ "any_of": { "part": "days", "values": ["Sunday", "whenever"] } }),
            json!({ "equals": { "part": "go", "value": "yes" } }),
            json!({ "answered": { "part": "words" } }),
            json!({ "non_empty": { "part": "venue" } }),
        ] {
            for when in everywhere(leaf) {
                assert_eq!(checked(&when), Ok(()), "{when:?}");
            }
        }
        let why = checked(&w(json!({ "selected": { "part": "gone", "option": "hall" } }))).unwrap_err();
        assert!(why.contains("`gone`, which the ask does not have"), "{why}");
        assert!(checked(&w(json!({ "selected": { "part": "then", "option": "hall" } }))).unwrap_err().contains("reads its own answer"));
        assert!(checked(&w(json!({ "all": [] }))).is_err());
    }

    #[test]
    fn its_tool_schema_is_small_and_points_at_reply_formats() {
        let schema = serde_json::to_string(&schemars::schema_for!(When)).unwrap();
        assert!(schema.len() < 300 && schema.contains("ask_when"), "{schema}");
        assert!(ask_when_format()["leaves"].as_object().unwrap().len() == 5);
        // `ask_update` names `ask_raise`'s parts and brief rather than repeating them.
        let update = serde_json::to_string(&schemars::schema_for!(crate::command::AskUpdate)).unwrap();
        assert!(update.len() < 2000 && !update.contains("consequence"), "{} bytes: {update}", update.len());
    }

    #[test]
    fn uploaded_files_are_answered_and_non_empty_but_never_equal_words() {
        use crate::ids::TypedId;
        let id = crate::AttachmentId::from_ulid(ulid::Ulid::new());
        let files = AnswerValue::Files { files: vec![id.clone()], stored: Vec::new() };
        let none = AnswerValue::Files { files: Vec::new(), stored: Vec::new() };
        let p = |v: Value| w(v);
        assert!(holds_with(&p(json!({ "answered": { "part": "p1" } })), &[("p1", files.clone())]));
        assert!(holds_with(&p(json!({ "non_empty": { "part": "p1" } })), &[("p1", files.clone())]));
        assert!(!holds_with(&p(json!({ "non_empty": { "part": "p1" } })), &[("p1", none)]));
        for leaf in [
            json!({ "equals": { "part": "p1", "value": id.as_str() } }),
            json!({ "any_of": { "part": "p1", "values": [id.as_str(), "yes"] } }),
            json!({ "selected": { "part": "p1", "option": id.as_str() } }),
        ] {
            assert!(!holds_with(&p(leaf.clone()), &[("p1", files.clone())]), "{leaf}");
        }
    }

    /// A model picked reads as its name (trimmed) for `equals` and
    /// `any_of`, "Use default" as `default`; both are answered, and only a
    /// model picked is non-empty. `client/sync/src/when.ts` reads them the
    /// same (`test/ask-answer.test.ts`).
    #[test]
    fn a_model_answer_reads_as_its_name_or_default() {
        let picked = AnswerValue::Model {
            model: Some(crate::command::RoleModel { model: "  claude-opus-5-5 ".into(), harness: Some("claude-code".into()), effort: Some("high".into()), speed: None, source: None }),
        };
        let default = AnswerValue::Model { model: None };
        let blank = AnswerValue::Model { model: Some(crate::command::RoleModel { model: "  ".into(), harness: None, effort: None, speed: None, source: None }) };
        let p = |v: Value| w(v);
        assert!(holds_with(&p(json!({ "equals": { "part": "p1", "value": "claude-opus-5-5" } })), &[("p1", picked.clone())]));
        assert!(holds_with(&p(json!({ "any_of": { "part": "p1", "values": ["gpt", "claude-opus-5-5"] } })), &[("p1", picked.clone())]));
        assert!(holds_with(&p(json!({ "equals": { "part": "p1", "value": "default" } })), &[("p1", default.clone())]));
        assert!(!holds_with(&p(json!({ "equals": { "part": "p1", "value": "default" } })), &[("p1", picked.clone())]));
        assert!(!holds_with(&p(json!({ "selected": { "part": "p1", "option": "claude-opus-5-5" } })), &[("p1", picked.clone())]));
        for value in [&picked, &default, &blank] {
            assert!(holds_with(&p(json!({ "answered": { "part": "p1" } })), &[("p1", value.clone())]));
        }
        assert!(holds_with(&p(json!({ "non_empty": { "part": "p1" } })), &[("p1", picked)]));
        assert!(!holds_with(&p(json!({ "non_empty": { "part": "p1" } })), &[("p1", default)]));
        assert!(!holds_with(&p(json!({ "non_empty": { "part": "p1" } })), &[("p1", blank)]));
    }
}
