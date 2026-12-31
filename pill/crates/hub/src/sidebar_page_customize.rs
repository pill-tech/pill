//! A View's settings: the block in its page that says which it has, and
//! what a value chosen for one is held to (`sidebar_page.customize`).
//!
//! A View declares its settings in one JSON block of its own bundle,
//! [`BLOCK_OPEN`], put before its first script:
//!
//! ```html
//! <script type="application/json" id="pill-customize">
//! {"v":1,"live":true,"controls":[
//!  {"id":"start","at":"show","type":"choice","label":"Opens on","options":[["all","All"],["proof","Needs proof"]],"default":"all"}
//! ]}
//! </script>
//! ```
//!
//! Read in three places, all by [`parse`]: the lint rule `customize` refuses
//! a block that is not well formed ([`crate::sidebar_page_lint::check`]), a change is held to the live
//! version's ([`Block::settle`]), and `sidebar_page.read` answers its
//! controls with what is chosen ([`Block::chosen`]). What is chosen is the
//! record's to keep (`SidebarPage::custom`), never the bundle's.
//!
//! The app's own reading is `client/app/src/sidebar-pages/customize.ts`: the
//! same rules in the same order and the same words, held alike by the
//! `customize` cases of `client/app/test/fixtures/sidebar-pages-lint.json`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

/// The `id` of the block's element.
pub const BLOCK_ID: &str = "pill-customize";
/// The block's opening tag, to the letter: what the app looks for to put the
/// chosen values in, so no other spelling of it is taken.
pub const BLOCK_OPEN: &str = "<script type=\"application/json\" id=\"pill-customize\">";
/// What closes it, to the letter. Nothing between holds a `<`.
pub const BLOCK_CLOSE: &str = "</script>";
/// The most a block holds between its tags, in bytes.
pub const BLOCK_MOST: usize = 16 * 1024;
/// The most settings a View has.
pub const CONTROLS_MOST: usize = 12;
/// The longest label of a setting, and the longest unit, in characters.
pub const LABEL_MOST: usize = 40;
/// The most options a setting writes out.
pub const OPTIONS_MOST: usize = 24;
/// The longest value or label of an option, in characters.
pub const OPTION_MOST: usize = 80;
/// The most a `set` read from data (`from`) holds.
pub const FROM_MOST: usize = 100;

/// Every key a setting may have.
const CONTROL_KEYS: &[&str] = &["at", "default", "from", "id", "label", "max", "min", "options", "order", "type", "unit", "was"];
/// The panel's groups, in its order.
const PLACES: &[&str] = &["show", "layout", "badge"];

/// A View's settings, as its block declares them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    controls: Vec<Control>,
}

/// One setting.
#[derive(Clone, Debug, PartialEq)]
struct Control {
    id: String,
    /// Its earlier ids, so a rename keeps what was chosen.
    was: Vec<String>,
    takes: Takes,
    /// As the block has it.
    said: Value,
}

/// What a setting's value is.
#[derive(Clone, Debug, PartialEq)]
enum Takes {
    /// One of its options.
    Choice(Options),
    /// Any of its options, each once, in the order chosen.
    Set(Options),
    Toggle,
    Number { min: Option<f64>, max: Option<f64> },
    Text,
}

/// Where a `choice` or a `set` has its options from.
#[derive(Clone, Debug, PartialEq)]
enum Options {
    /// Written out in the block: their values.
    Written(Vec<String>),
    /// Read from the View's data as it runs, which nothing here sees.
    Data,
}

impl Options {
    /// Whether `value` may be one: of those written out, or any short text.
    fn has(&self, value: &str) -> bool {
        match self {
            Options::Written(values) => values.iter().any(|one| one == value),
            Options::Data => value.chars().count() <= OPTION_MOST,
        }
    }
}

impl Takes {
    /// Refused, saying what it takes, when `value` is none of its values.
    fn check(&self, value: &Value) -> Result<(), String> {
        let fine = match self {
            Takes::Choice(options) => value.as_str().is_some_and(|value| options.has(value)),
            Takes::Set(options) => value.as_array().is_some_and(|items| {
                let mut seen = BTreeSet::new();
                items.len() <= FROM_MOST && items.iter().all(|item| item.as_str().is_some_and(|item| !item.is_empty() && options.has(item) && seen.insert(item)))
            }),
            Takes::Toggle => value.is_boolean(),
            Takes::Number { min, max } => value.as_f64().is_some_and(|n| min.is_none_or(|min| n >= min) && max.is_none_or(|max| n <= max)),
            Takes::Text => value.is_string(),
        };
        if fine {
            return Ok(());
        }
        Err(match self {
            Takes::Choice(Options::Written(values)) => format!("one of {}", listed(values)),
            Takes::Choice(Options::Data) => format!("one text of at most {OPTION_MOST} characters"),
            Takes::Set(Options::Written(values)) => format!("a list of any of {}, each once", listed(values)),
            Takes::Set(Options::Data) => format!("a list of at most {FROM_MOST} texts of 1 to {OPTION_MOST} characters, each once"),
            Takes::Toggle => "true or false".to_owned(),
            Takes::Number { min: Some(min), max: Some(max) } => format!("a number from {min} to {max}"),
            Takes::Number { min: Some(min), max: None } => format!("a number of at least {min}"),
            Takes::Number { min: None, max: Some(max) } => format!("a number of at most {max}"),
            Takes::Number { min: None, max: None } => "a number".to_owned(),
            Takes::Text => "text".to_owned(),
        })
    }
}

/// Words as a refusal lists them.
fn listed(words: &[String]) -> String {
    words.iter().map(|word| format!("`{word}`")).collect::<Vec<_>>().join(", ")
}

impl Block {
    /// Its settings as it declares them, in its order: what
    /// `sidebar_page.read` answers.
    pub fn controls(&self) -> Vec<&Value> {
        self.controls.iter().map(|control| &control.said).collect()
    }

    /// The setting a name is for: its id, or one it had before.
    fn named(&self, name: &str) -> Option<&Control> {
        self.controls.iter().find(|control| control.id == name).or_else(|| self.controls.iter().find(|control| control.was.iter().any(|was| was == name)))
    }

    /// What of `kept` (`SidebarPage::custom`'s values) holds for this
    /// version, by its settings' ids now. One kept under several of a
    /// setting's ids, chosen on versions that called it otherwise, is as it
    /// was chosen last (`revs`, `SidebarPageCustom::revs`); of two as old, its
    /// own id's, then its earlier ones as listed. Put back last, it is at its
    /// default, whatever older is kept. One not here is at its default:
    /// nothing was chosen, or what was is no value of it any more. A `set`
    /// that lost some of its options keeps the others. Nothing kept is
    /// changed: a value this version has no use for is there for one that
    /// does.
    pub fn chosen(&self, kept: &BTreeMap<String, Value>, revs: &BTreeMap<String, u64>) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        for control in &self.controls {
            let said = std::iter::once(&control.id).chain(&control.was).filter(|name| kept.contains_key(*name) || revs.contains_key(*name));
            let last = said.map(|name| (revs.get(name).copied().unwrap_or(0), kept.get(name))).reduce(|last, next| {
                let later = next.0 > last.0 || (next.0 == last.0 && last.1.is_none());
                if later { next } else { last }
            });
            let Some((_, Some(value))) = last else { continue };
            if control.takes.check(value).is_ok() {
                out.insert(control.id.clone(), value.clone());
                continue;
            }
            if let (Takes::Set(Options::Written(values)), Some(items)) = (&control.takes, value.as_array()) {
                let left: Vec<Value> = items.iter().filter(|item| item.as_str().is_some_and(|item| values.iter().any(|one| one == item))).cloned().collect();
                let left = Value::Array(left);
                if left != Value::Array(Vec::new()) && control.takes.check(&left).is_ok() {
                    out.insert(control.id.clone(), left);
                }
            }
        }
        out
    }

    /// A change (`sidebar_page.customize`'s `set`) held to these settings,
    /// each name put as the setting's id now, or why it is refused. What was
    /// chosen under a setting's earlier ids goes with any change of it: put
    /// back, that would hold again, and given a value, it would be kept twice.
    /// One this version has no setting for may only be let go of.
    ///
    /// Never told what is chosen now, which the change itself alters: the
    /// same command sent again, its answer lost, settles to the same change,
    /// as the record holds a command's id to. Letting go of what nothing is
    /// kept for changes nothing there.
    pub fn settle(&self, set: BTreeMap<String, Value>) -> Result<BTreeMap<String, Value>, String> {
        let mut out = BTreeMap::new();
        let mut named = BTreeSet::new();
        for (name, value) in set {
            let Some(control) = self.named(&name) else {
                if value.is_null() && is_id(&name) {
                    out.insert(name, value);
                    continue;
                }
                let name = pill_proto::sidebar_page_cut(&name, OPTION_MOST);
                if self.controls.is_empty() {
                    return Err(format!("this View has no settings, so no `{name}`"));
                }
                let ids: Vec<String> = self.controls.iter().map(|control| control.id.clone()).collect();
                return Err(format!("this View has no setting `{name}`: it has {}", listed(&ids)));
            };
            if !named.insert(control.id.as_str()) {
                return Err(format!("the setting `{}` is named twice: by its id and one it had before", control.id));
            }
            if !value.is_null() {
                control.takes.check(&value).map_err(|takes| format!("the setting `{}` takes {takes}", control.id))?;
            }
            out.extend(control.was.iter().map(|was| (was.clone(), Value::Null)));
            out.insert(control.id.clone(), value);
        }
        Ok(out)
    }
}

/// The block whose opening tag is at `at` in a page: what is between its
/// tags, or why it is no block.
pub fn text_at(html: &str, at: usize) -> Result<&str, String> {
    let Some(rest) = html[at..].strip_prefix(BLOCK_OPEN) else {
        return Err("not the block's own tag".to_owned());
    };
    // The first `<` after it closes it: anything else is in the block.
    match rest.find('<') {
        Some(end) if rest[end..].starts_with(BLOCK_CLOSE) => Ok(&rest[..end]),
        Some(_) => Err("`<` inside the block".to_owned()),
        None => Err("the block is not closed".to_owned()),
    }
}

/// A block's text read whole, or its problems: one of the block's own, else
/// the first of each setting that has any, in their order. Each is said in
/// 60 characters or fewer, but for a name it repeats.
pub fn parse(text: &str) -> Result<Block, Vec<String>> {
    let one = |why: String| Err(vec![why]);
    if text.len() > BLOCK_MOST {
        return one(format!("{} bytes, over {BLOCK_MOST}", text.len()));
    }
    let Ok(read) = serde_json::from_str::<Value>(text) else { return one("not JSON".to_owned()) };
    let Value::Object(block) = read else { return one("not an object".to_owned()) };
    if let Some(key) = block.keys().filter(|key| !["controls", "live", "v"].contains(&key.as_str())).min() {
        return one(format!("no key `{key}` in a block"));
    }
    if block.get("v").and_then(Value::as_f64) != Some(1.0) {
        return one("`v` is 1".to_owned());
    }
    if block.get("live").is_some_and(|live| !live.is_boolean()) {
        return one("`live` is true or false".to_owned());
    }
    let Some(Value::Array(said)) = block.get("controls") else { return one("`controls` is a list".to_owned()) };
    if said.len() > CONTROLS_MOST {
        return one(format!("{} controls, over {CONTROLS_MOST}", said.len()));
    }
    let mut taken = BTreeSet::new();
    let (mut controls, mut problems) = (Vec::new(), Vec::new());
    for (n, said) in said.iter().enumerate() {
        match control(said, n + 1, &mut taken) {
            Ok(control) => controls.push(control),
            Err(why) => problems.push(why),
        }
    }
    if problems.is_empty() {
        Ok(Block { controls })
    } else {
        Err(problems)
    }
}

/// Text of 1 to `most` characters on one line, not all spaces.
fn line(value: Option<&Value>, most: usize) -> Option<&str> {
    let text = value?.as_str()?;
    let fine = !text.bytes().all(|b| b.is_ascii_whitespace()) && text.chars().count() <= most && !text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'));
    fine.then_some(text)
}

/// Whether text is a setting's id.
fn is_id(text: &str) -> bool {
    pill_proto::sidebar_page_custom_id(text).is_ok()
}

/// The `n`th setting of a block, or its first problem. `taken`: every id and
/// earlier id of the settings before it.
fn control(said: &Value, n: usize, taken: &mut BTreeSet<String>) -> Result<Control, String> {
    let Value::Object(of) = said else { return Err(format!("control {n}: not an object")) };
    let Some(id) = of.get("id").and_then(Value::as_str).filter(|id| is_id(id)) else { return Err(format!("control {n}: `id` is not [a-z][a-z0-9_]{{0,31}}")) };
    let why = |why: &str| format!("{id}: {why}");
    if !taken.insert(id.to_owned()) {
        return Err(why("an `id` twice"));
    }
    if let Some(key) = of.keys().filter(|key| !CONTROL_KEYS.contains(&key.as_str())).min() {
        return Err(why(&format!("no key `{key}`")));
    }
    let mut was = Vec::new();
    match of.get("was") {
        None => {}
        Some(Value::Array(names)) => {
            for name in names {
                let Some(name) = name.as_str().filter(|name| is_id(name)) else { return Err(why("`was` lists earlier ids")) };
                if !taken.insert(name.to_owned()) {
                    return Err(why(&format!("`was` names `{name}`, an id taken")));
                }
                was.push(name.to_owned());
            }
        }
        Some(_) => return Err(why("`was` lists earlier ids")),
    }
    if !of.get("at").and_then(Value::as_str).is_some_and(|at| PLACES.contains(&at)) {
        return Err(why("`at` is show, layout or badge"));
    }
    if line(of.get("label"), LABEL_MOST).is_none() {
        return Err(why(&format!("`label` is 1 to {LABEL_MOST} characters")));
    }
    let kind = of.get("type").and_then(Value::as_str).unwrap_or_default();
    let takes = match kind {
        "choice" => Takes::Choice(options(of).map_err(|said| why(&said))?),
        "set" => Takes::Set(options(of).map_err(|said| why(&said))?),
        "toggle" => Takes::Toggle,
        "number" => {
            let bound = |key: &str| match of.get(key) {
                None => Ok(None),
                Some(Value::Number(n)) => Ok(n.as_f64()),
                Some(_) => Err(why(&format!("`{key}` is a number"))),
            };
            let (min, max) = (bound("min")?, bound("max")?);
            if min.zip(max).is_some_and(|(min, max)| min > max) {
                return Err(why("`min` is over `max`"));
            }
            if of.contains_key("unit") && line(of.get("unit"), LABEL_MOST).is_none() {
                return Err(why(&format!("`unit` is 1 to {LABEL_MOST} characters")));
            }
            Takes::Number { min, max }
        }
        "text" => Takes::Text,
        _ => return Err(why("`type` is choice, set, toggle, number or text")),
    };
    // What only some types have.
    for (key, on) in [("options", &["choice", "set"][..]), ("from", &["choice", "set"]), ("order", &["set"]), ("min", &["number"]), ("max", &["number"]), ("unit", &["number"])] {
        if of.contains_key(key) && !on.contains(&kind) {
            return Err(why(&format!("no `{key}` on a {kind}")));
        }
    }
    if of.get("order").is_some_and(|order| !order.is_boolean()) {
        return Err(why("`order` is true or false"));
    }
    let Some(default) = of.get("default") else { return Err(why("no `default`")) };
    if takes.check(default).is_err() {
        return Err(why("`default` is no value of it"));
    }
    Ok(Control { id: id.to_owned(), was, takes, said: said.clone() })
}

/// The options of a `choice` or a `set`: `options` written out, or `from`
/// data, one of the two.
fn options(of: &Map<String, Value>) -> Result<Options, String> {
    match (of.get("options"), of.get("from")) {
        (Some(_), Some(_)) | (None, None) => Err("`options` or `from`, one of them".to_owned()),
        (Some(said), None) => {
            let pairs = said.as_array().filter(|pairs| !pairs.is_empty() && pairs.len() <= OPTIONS_MOST).ok_or_else(|| format!("1 to {OPTIONS_MOST} `options`"))?;
            let mut values: Vec<String> = Vec::new();
            for pair in pairs {
                let value = match pair.as_array().map(Vec::as_slice) {
                    Some([value, label]) if line(Some(label), OPTION_MOST).is_some() => line(Some(value), OPTION_MOST),
                    _ => None,
                };
                let value = value.ok_or_else(|| "an option is [value, label], both text".to_owned())?;
                if values.iter().any(|had| had == value) {
                    return Err("an option's value twice".to_owned());
                }
                values.push(value.to_owned());
            }
            Ok(Options::Written(values))
        }
        (None, Some(from)) => {
            // `{slot, field}` or `{dataset, field}`, and nothing else.
            let fine = from.as_object().is_some_and(|from| {
                let source = match (from.get("slot"), from.get("dataset")) {
                    (Some(slot), None) => slot.as_str().is_some_and(|slot| pill_proto::sidebar_page_slot(slot).is_ok()),
                    (None, Some(name)) => name.as_str().is_some_and(|name| pill_proto::sidebar_page_name(name, "a dataset's name").is_ok_and(|kept| kept == name)),
                    _ => false,
                };
                from.len() == 2 && source && line(from.get("field"), OPTION_MOST).is_some()
            });
            if fine {
                Ok(Options::Data)
            } else {
                Err("`from` is {slot, field} or {dataset, field}".to_owned())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The deepest `serde_json` reads: the app's `DEPTH_MOST`.
    const DEPTH_MOST: usize = 127;

    fn block(controls: Value) -> Block {
        parse(&json!({ "v": 1, "controls": controls }).to_string()).unwrap_or_else(|why| panic!("{why:?}"))
    }

    fn values(of: Value) -> BTreeMap<String, Value> {
        serde_json::from_value(of).unwrap()
    }

    /// Kept from before the order they were chosen in was.
    fn unsaid() -> BTreeMap<String, u64> {
        BTreeMap::new()
    }

    /// The settings the tests here choose among.
    fn board() -> Block {
        block(json!([
            { "id": "start", "at": "show", "type": "choice", "label": "Opens on", "options": [["all", "All"], ["proof", "Needs proof"]], "default": "all", "was": ["tab", "first"] },
            { "id": "owners", "at": "show", "type": "set", "label": "Owners", "from": { "slot": "matrix", "field": "owner" }, "default": [] },
            { "id": "columns", "at": "layout", "type": "set", "order": true, "label": "Columns", "options": [["checks", "Checks"], ["rollback", "Rollback"], ["owner", "Owner"]], "default": ["checks", "rollback"] },
            { "id": "stale_days", "at": "show", "type": "number", "label": "Stale after", "unit": "days", "min": 1, "max": 90, "default": 14 },
            { "id": "compact", "at": "layout", "type": "toggle", "label": "Compact", "default": false },
            { "id": "note", "at": "badge", "type": "text", "label": "Note", "default": "" }
        ]))
    }

    #[test]
    fn a_change_is_held_to_what_each_setting_takes() {
        let board = board();
        let fine = values(json!({ "owners": ["Ana", "Ben"], "columns": ["owner", "checks"], "stale_days": 1.5, "compact": true, "note": "" }));
        assert_eq!(board.settle(fine.clone()), Ok(fine));
        assert_eq!(board.settle(values(json!({ "owners": [], "columns": [] }))), Ok(values(json!({ "owners": [], "columns": [] }))), "a set may be empty");
        for (set, why) in [
            (json!({ "start": "late" }), "the setting `start` takes one of `all`, `proof`"),
            (json!({ "start": ["all"] }), "the setting `start` takes one of `all`, `proof`"),
            (json!({ "owners": ["Ana", "Ana"] }), "the setting `owners` takes a list of at most 100 texts"),
            (json!({ "owners": ["a".repeat(81)] }), "of 1 to 80 characters"),
            (json!({ "owners": (0..101).map(|n| n.to_string()).collect::<Vec<_>>() }), "at most 100 texts"),
            (json!({ "columns": ["checks", "gone"] }), "the setting `columns` takes a list of any of `checks`, `rollback`, `owner`, each once"),
            (json!({ "columns": ["checks", "checks"] }), "each once"),
            (json!({ "stale_days": 0 }), "the setting `stale_days` takes a number from 1 to 90"),
            (json!({ "stale_days": 91 }), "a number from 1 to 90"),
            (json!({ "stale_days": "7" }), "a number from 1 to 90"),
            (json!({ "compact": 1 }), "the setting `compact` takes true or false"),
            (json!({ "note": false }), "the setting `note` takes text"),
            (json!({ "sort": "age" }), "this View has no setting `sort`: it has `start`, `owners`, `columns`, `stale_days`, `compact`, `note`"),
        ] {
            let told = board.settle(values(set.clone())).unwrap_err();
            assert!(told.contains(why), "{set}: {told}");
        }
        assert_eq!(Block::default().settle(values(json!({ "start": "all" }))).unwrap_err(), "this View has no settings, so no `start`");
    }

    /// A rename keeps what was chosen, whichever name a change uses; changed
    /// or put back, it is let go of under every name it had. Said the same
    /// whatever is kept, so a change sent twice is the same one.
    #[test]
    fn a_renamed_setting_keeps_its_value_and_is_put_back_whole() {
        let board = board();
        let kept = values(json!({ "tab": "proof" }));
        assert_eq!(board.chosen(&kept, &unsaid()), values(json!({ "start": "proof" })));
        for name in ["start", "tab", "first"] {
            assert_eq!(board.settle(values(json!({ name: "all" }))), Ok(values(json!({ "start": "all", "tab": null, "first": null }))), "{name}: kept by its own id alone");
            assert_eq!(board.settle(values(json!({ name: null }))), Ok(values(json!({ "start": null, "tab": null, "first": null }))), "{name}: put back whole");
        }
        let both = values(json!({ "tab": "proof", "start": "all" }));
        assert_eq!(board.chosen(&both, &unsaid()), values(json!({ "start": "all" })), "its own id's first");
        assert_eq!(board.chosen(&values(json!({ "tab": "all", "first": "proof" })), &unsaid()), values(json!({ "start": "all" })), "then its earlier ones, as listed");
        assert!(board.settle(both).unwrap_err().contains("named twice"));
        assert!(board.settle(values(json!({ "start": "all", "tab": null }))).unwrap_err().contains("named twice"));
    }

    /// Chosen under its id now, then under an earlier one on a version brought
    /// back: the later choice holds once updated again, and so does a later
    /// reset to its default.
    #[test]
    fn the_later_choice_of_a_renamed_setting_holds() {
        let board = board();
        let revs = |of: Value| -> BTreeMap<String, u64> { serde_json::from_value(of).unwrap() };
        let kept = values(json!({ "start": "all", "tab": "proof" }));
        for (at, holds) in [
            (json!({ "start": 1, "tab": 2 }), json!({ "start": "proof" })),
            (json!({ "start": 2, "tab": 1 }), json!({ "start": "all" })),
            (json!({ "tab": 1 }), json!({ "start": "proof" })),
            (json!({ "start": 1 }), json!({ "start": "all" })),
            (json!({ "start": 1, "tab": 1 }), json!({ "start": "all" })),
            // Put back since, under an id with no value now.
            (json!({ "start": 1, "tab": 2, "first": 3 }), json!({})),
            (json!({ "start": 3, "tab": 2, "first": 3 }), json!({ "start": "all" })),
        ] {
            assert_eq!(board.chosen(&kept, &revs(at.clone())), values(holds), "{at}");
        }
        assert_eq!(board.chosen(&BTreeMap::new(), &revs(json!({ "start": 1 }))), BTreeMap::new());
    }

    /// What an update drops is kept and does not hold: the setting's default
    /// does, and what was chosen is back once the option or the setting is.
    #[test]
    fn what_a_version_has_no_use_for_is_kept_and_does_not_hold() {
        let board = board();
        let kept = values(json!({ "start": "late", "columns": ["gone", "owner"], "stale_days": 400, "sort": "age", "compact": true }));
        let before = kept.clone();
        assert_eq!(board.chosen(&kept, &unsaid()), values(json!({ "columns": ["owner"], "compact": true })));
        assert_eq!(board.chosen(&values(json!({ "columns": ["gone"] })), &unsaid()), BTreeMap::new(), "none of them left: the default");
        assert_eq!(board.chosen(&values(json!({ "columns": [] })), &unsaid()), values(json!({ "columns": [] })), "none chosen is a choice");
        assert_eq!(kept, before);
        // One dropped may be let go of, and nothing else; a name no setting
        // could have is refused either way.
        assert_eq!(board.settle(values(json!({ "sort": null }))), Ok(values(json!({ "sort": null }))));
        assert_eq!(Block::default().settle(values(json!({ "sort": null }))), Ok(values(json!({ "sort": null }))));
        assert!(board.settle(values(json!({ "sort": "name" }))).unwrap_err().contains("no setting `sort`"));
        assert!(board.settle(values(json!({ "Sort by": null }))).unwrap_err().contains("no setting `Sort by`"));
    }

    /// What a read answers is what the page wrote.
    #[test]
    fn its_controls_are_answered_as_written() {
        let said = json!([{ "id": "live_only", "at": "badge", "type": "choice", "label": "Counts", "from": { "dataset": "prs", "field": "state" }, "default": "" }]);
        assert_eq!(json!(block(said.clone()).controls()), said);
        assert!(block(json!([])).controls().is_empty());
    }

    /// Nested past what is read, or a number no `f64` holds: no JSON, as the
    /// app says too.
    #[test]
    fn a_block_nested_too_deep_is_not_read() {
        let nested = |n: usize| format!("{{\"v\":1,\"controls\":[],\"x\":{}1{}}}", "[".repeat(n - 1), "]".repeat(n - 1));
        assert_eq!(parse(&nested(DEPTH_MOST)), Err(vec!["no key `x` in a block".to_owned()]));
        assert_eq!(parse(&nested(DEPTH_MOST + 1)), Err(vec!["not JSON".to_owned()]));
        assert_eq!(parse("{\"v\":1e999,\"controls\":[]}"), Err(vec!["not JSON".to_owned()]));
    }

    /// Every problem is told whole: the linter cuts what it found at 60.
    #[test]
    fn a_problem_is_told_in_sixty_characters() {
        let id = "a".repeat(9);
        let good = json!({ "id": id, "at": "show", "type": "choice", "label": "L", "options": [["a", "A"]], "default": "a" });
        for (key, value) in [("at", json!("top")), ("type", json!("radio")), ("label", json!("")), ("options", json!([])), ("options", json!([["a"]])), ("was", json!("b")), ("default", json!("b")), ("order", json!(true))] {
            let mut one = good.clone();
            one[key] = value;
            let told = parse(&json!({ "v": 1, "controls": [one] }).to_string()).unwrap_err();
            assert!(told.len() == 1 && told[0].chars().count() <= 60, "{told:?}");
        }
    }
}
