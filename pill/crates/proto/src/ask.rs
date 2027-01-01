//! Asks: what a person is asked, in one or more parts, and their answers.
//!
//! An ask is checked when it is raised, so an agent cannot raise one a person
//! cannot answer. The checks are here, as plain functions over data, so every
//! face of the product refuses the same things with the same words.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::*;
use crate::rows::{Actor, Limits, Revision, Stamp};

/// Where an ask came from: a harness's own approval or input request, which
/// the hub raises for it, or pill's blocking ask tool, which a thread or a
/// member calls. Only the hub raises one as the harness's. Never read from
/// text: an ask is only ever made by one of these two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AskFrom {
    /// The harness asked, through its own structured request.
    Harness,
    /// A thread (or a member, or the record itself) raised it with pill's ask.
    #[default]
    Pill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AskState {
    Open,
    Answered,
    Withdrawn,
}

impl AskState {
    pub fn as_str(&self) -> &'static str {
        match self {
            AskState::Open => "open",
            AskState::Answered => "answered",
            AskState::Withdrawn => "withdrawn",
        }
    }
}

/// What an ask brings to be read with it: its evidence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Attachment {
    /// A picture: a path where the asking thread runs, a kept file
    /// (`pill-att://att_…`), a wiki picture (`pill-wiki-asset://was_…`) or
    /// the `sha256:…` `picture_upload` answered (never a wiki asset's or a
    /// deliverable's hash).
    Picture {
        at: String,
    },
    /// A page of the record, read in full beside the ask.
    Page {
        page: PageId,
        /// One line on what it holds.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        note: String,
    },
    /// Anything else the ask rests on, where it is: a pull request, a card,
    /// a commit, a file that stays where it is.
    Link {
        at: String,
        #[serde(default)]
        title: String,
        /// One line on what it holds.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        note: String,
    },
    /// A file to look at with the ask, shown in place: a picture, a PDF, a
    /// recording, a clip or any other file, where the asking thread runs
    /// (a path, relative to its folder or absolute), kept by the hub
    /// (`pill-att://att_…`) or a wiki picture (`pill-wiki-asset://was_…`).
    /// Never a web address: that is a link.
    File {
        at: String,
        #[serde(default)]
        title: String,
        /// One line on what it holds.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        note: String,
        /// Its type (`audio/mpeg`), when its name does not say it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        media_type: Option<String>,
    },
}

/// The most characters an attachment's `at` holds.
pub const ATTACHMENT_AT_MOST: usize = 2_048;
/// The most characters a file's `media_type` holds.
pub const MEDIA_TYPE_MOST: usize = 127;

impl Attachment {
    /// What is wrong with it, in words, or nothing. A page is checked
    /// against the record (it is there, and the asker sees it), not here.
    pub fn check(&self) -> Result<(), String> {
        let control = |s: &str| s.chars().any(char::is_control);
        // Read one way here and in the app; and one that starts as a wiki
        // picture's link names one.
        let wiki = |what: &str, at: &str| {
            use crate::wiki::{wiki_asset_of_uri, WIKI_ASSET_SCHEME};
            let at = at.trim();
            if crate::blocks::byte_order_mark_around(at) {
                return Err(format!("{what} `at` starts or ends with an invisible character (U+FEFF): leave it out"));
            }
            let starts = at.get(..WIKI_ASSET_SCHEME.len()).is_some_and(|head| head.eq_ignore_ascii_case(WIKI_ASSET_SCHEME));
            if starts && wiki_asset_of_uri(at).is_none() {
                return Err(format!("{what} `at` `{WIKI_ASSET_SCHEME}` is followed by the wiki asset's id, `was_…`"));
            }
            Ok(())
        };
        match self {
            Attachment::Page { .. } => Ok(()),
            // Only that it says where: a link's other words were never
            // bounded, and an ask raised with long ones still reads.
            Attachment::Link { at, .. } if at.trim().is_empty() => Err("a link says where it is (`at`)".into()),
            Attachment::Link { .. } => Ok(()),
            Attachment::Picture { at } => {
                if at.trim().is_empty() {
                    return Err("a picture says where it is (`at`)".into());
                }
                if at.chars().count() > ATTACHMENT_AT_MOST || control(at) {
                    return Err(format!("a picture's `at` is a path or a kept picture, at most {ATTACHMENT_AT_MOST} characters"));
                }
                wiki("a picture's", at)
            }
            Attachment::File { at, title, note, media_type } => {
                let at = at.trim();
                if at.is_empty() {
                    return Err("a file says where it is (`at`): a path where the thread runs".into());
                }
                if at.chars().count() > ATTACHMENT_AT_MOST || control(at) {
                    return Err(format!("a file's `at` is a path, at most {ATTACHMENT_AT_MOST} characters"));
                }
                wiki("a file's", at)?;
                let lower = at.to_ascii_lowercase();
                if lower.starts_with("http://") || lower.starts_with("https://") || at.starts_with("//") {
                    return Err("a file is a path where the thread runs; bring a web address as a link (`kind: \"link\"`)".into());
                }
                for (name, words) in [("title", title), ("note", note)] {
                    if words.chars().count() > BRIEF_LINE_MOST || control(words) {
                        return Err(format!("a file's `{name}` is one line, at most {BRIEF_LINE_MOST} characters"));
                    }
                }
                if let Some(media_type) = media_type {
                    if !is_media_type(media_type) {
                        return Err(format!("a file's `media_type` is a type like `audio/mpeg`, at most {MEDIA_TYPE_MOST} characters"));
                    }
                }
                Ok(())
            }
        }
    }
}

/// A media type as written (`type/subtype`, maybe with `;` parameters):
/// letters, digits and `!#$&-^_.+` on each side of one `/`.
fn is_media_type(s: &str) -> bool {
    if s.is_empty() || s.len() > MEDIA_TYPE_MOST {
        return false;
    }
    let essence = s.split(';').next().unwrap_or_default().trim();
    let token = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b));
    let params_ok = s.split(';').skip(1).all(|p| !p.trim().is_empty() && p.is_ascii() && !p.chars().any(char::is_control));
    matches!(essence.split_once('/'), Some((top, sub)) if token(top) && token(sub)) && params_ok
}

/// A figure measured, as an ask shows it: a label, its value and one line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Figure {
    pub label: String,
    pub value: String,
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// One step of the plan an ask asks the member to approve.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlanStep {
    /// What is done.
    pub text: String,
    /// When the step stops, and the plan with it.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "String::is_empty")]
    pub stops_if: String,
}

/// Why something an ask says was not measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unmeasured {
    /// Worked out from what was measured, not seen.
    Projected,
    /// Taken as given; nobody checked it.
    NotChecked,
    /// Still coming in, and not counted yet.
    Pending,
}

/// One thing an ask says that was not measured yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NotMeasured {
    pub kind: Unmeasured,
    pub text: String,
}

// An agent's ask always needs `context` (`check_context`); an ask the
// harness or the record raises may leave all of the brief out, and one
// raised before it was needed reads as it was. Said here, not in the doc
// comment below, which is sent with every tool list that raises an ask.
/// Why it is asked (`context`, `figures` measured), the `plan` an approval
/// sets going, and what is `not_measured` yet.
///
/// What an ask gives the member to read before he answers, above its
/// parts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Brief {
    // Required on an agent's ask (`check_context`). How to write it is said
    // in the hub's prompt (`ASK_CONTEXT_RULE`) and in a refusal, not here:
    // a doc comment here would be sent with every worker's tool list.
    //
    // `null` on any of these reads as left out (B100): `ask_raise` offers
    // them as its own optional fields, through its flattened `brief`. Its
    // tool says each list compactly; `reply_formats`' `ask_parts` gives
    // `Figure`, `PlanStep` and `NotMeasured` whole.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "String::is_empty")]
    pub context: String,
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "figures_tool_schema")]
    pub figures: Vec<Figure>,
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "plan_tool_schema")]
    pub plan: Vec<PlanStep>,
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(schema_with = "not_measured_tool_schema")]
    pub not_measured: Vec<NotMeasured>,
}

/// How much a brief may hold.
pub const BRIEF_CONTEXT_MOST: usize = 4_000;
pub const BRIEF_LIST_MOST: usize = 24;
pub const BRIEF_LINE_MOST: usize = 400;

/// The fewest characters an agent's `context` holds, the fewest of them
/// letters or digits, and the fewest different words it says (in a script
/// written with spaces): shorter, it cannot say what the ask is about.
pub const CONTEXT_LEAST: usize = 15;
pub const CONTEXT_LETTERS_LEAST: usize = 10;
pub const CONTEXT_WORDS_LEAST: usize = 3;

/// How much of a refused context the refusal quotes back.
const CONTEXT_ECHO_MOST: usize = 80;

/// What a context only stands in for: it tells a cold reader nothing.
const PLACEHOLDER_CONTEXTS: [&str; 22] = [
    "n a", "na", "none", "nothing", "null", "nil", "tbd", "todo", "tba", "context", "no context", "see above",
    "see thread", "see the thread", "see below", "as above", "as discussed", "see conversation", "see chat",
    "same as before", "same as above", "lorem ipsum",
];

/// Words that, with nothing else beside them, only stand in for a context
/// ("TBD TBD", "n/a n/a", "see the thread above").
const PLACEHOLDER_WORDS: [&str; 22] = [
    "n", "a", "na", "none", "nothing", "null", "nil", "tbd", "tbc", "todo", "tba", "context", "see", "the", "thread",
    "above", "below", "as", "discussed", "etc", "same", "please",
];

/// What starts a context that only points elsewhere, after a "please".
const PLACEHOLDER_POINTERS: [&str; 8] =
    ["see the thread", "see thread", "see above", "see below", "as discussed", "as above", "see the chat", "see conversation"];

/// How an agent's refused context is told to write it again.
pub const CONTEXT_HOW: &str = "Write `context` for someone who has not read your thread and is not in the loop, in plain everyday words: what this is about (the message you are replying to and who sent it, the pull request, item or feature), why you are asking now, what happens on each answer, and what you recommend and why. Do not paste raw ids or code without saying what they mean.";

/// Whether a letter is of a script written without spaces between words
/// (Chinese, Japanese, Thai, Lao, Khmer, Burmese), where a short context
/// is read in few characters and no words are counted.
fn unspaced(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F
        | 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF)
}

/// Whether an agent's `context` can be read cold. Not a placeholder (`n/a`,
/// `...`, `TBD TBD`, "please see the thread above"); then at least
/// `CONTEXT_LETTERS_LEAST` letters or digits, and, in a script written
/// with spaces, at least `CONTEXT_LEAST` characters in at least
/// `CONTEXT_WORDS_LEAST` different words, so a lone id or link is not one.
/// `Err` says what is wrong and how to write it.
pub fn check_context(context: &str) -> Result<(), String> {
    let context = context.trim();
    if context.is_empty() {
        return Err(format!("an agent's ask needs `context`, and this one has none. {CONTEXT_HOW}"));
    }
    let echo = if context.chars().count() > CONTEXT_ECHO_MOST {
        format!("{}\u{2026}", context.chars().take(CONTEXT_ECHO_MOST).collect::<String>().trim_end())
    } else {
        context.to_owned()
    };
    let folded: String = context
        .chars()
        .map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    // A pointer elsewhere ("please see the thread above") says nothing
    // either, unless it goes on to say something itself.
    let lead = ["please ", "kindly ", "pls "].iter().fold(folded.as_str(), |at, polite| at.strip_prefix(polite).unwrap_or(at));
    let pointer = PLACEHOLDER_POINTERS.iter().any(|p| lead == *p || lead.starts_with(&format!("{p} "))) && lead.split(' ').count() <= 6;
    let placeholder = folded.is_empty()
        || PLACEHOLDER_CONTEXTS.contains(&folded.as_str())
        || folded.starts_with("lorem ipsum")
        || folded.split(' ').all(|word| PLACEHOLDER_WORDS.contains(&word))
        || pointer;
    if placeholder {
        return Err(format!("`context` (\u{201c}{echo}\u{201d}) only points elsewhere or stands in for words: it tells the person nothing. {CONTEXT_HOW}"));
    }
    let letters = context.chars().filter(|c| c.is_alphanumeric()).count();
    let unspaced_letters = context.chars().filter(|c| unspaced(*c)).count();
    if unspaced_letters * 2 >= letters {
        if letters < CONTEXT_LETTERS_LEAST {
            return Err(format!("`context` (\u{201c}{echo}\u{201d}) is too short to follow cold: it needs at least {CONTEXT_LETTERS_LEAST} letters or digits. {CONTEXT_HOW}"));
        }
        return Ok(());
    }
    // Words, as written between spaces: a link or an id is one word, however
    // many parts it has.
    let mut words: Vec<String> =
        context.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).map(str::to_lowercase).collect();
    words.sort_unstable();
    words.dedup();
    if context.chars().count() < CONTEXT_LEAST || letters < CONTEXT_LETTERS_LEAST || words.len() < CONTEXT_WORDS_LEAST {
        return Err(format!("`context` (\u{201c}{echo}\u{201d}) is too short to follow cold: it needs at least {CONTEXT_LEAST} characters, {CONTEXT_LETTERS_LEAST} of them letters or digits, in at least {CONTEXT_WORDS_LEAST} different words. {CONTEXT_HOW}"));
    }
    Ok(())
}

impl Brief {
    pub fn is_empty(&self) -> bool {
        self.context.is_empty()
            && self.figures.is_empty()
            && self.plan.is_empty()
            && self.not_measured.is_empty()
    }

    /// What is wrong with it, in words, or nothing.
    pub fn check(&self) -> Result<(), String> {
        if self.context.chars().count() > BRIEF_CONTEXT_MOST {
            return Err(format!("the context is longer than {BRIEF_CONTEXT_MOST} characters: put the rest on a page and attach it"));
        }
        for (list, len) in [
            ("figures", self.figures.len()),
            ("plan", self.plan.len()),
            ("not_measured", self.not_measured.len()),
        ] {
            if len > BRIEF_LIST_MOST {
                return Err(format!("`{list}` holds more than {BRIEF_LIST_MOST}: put the rest on a page and attach it"));
            }
        }
        let long = |line: &str| line.chars().count() > BRIEF_LINE_MOST;
        for (n, figure) in self.figures.iter().enumerate() {
            if figure.label.trim().is_empty() || figure.value.trim().is_empty() {
                return Err(format!("figure {} needs a label and a value", n + 1));
            }
            if long(&figure.label) || long(&figure.value) || long(&figure.note) {
                return Err(format!(
                    "figure {} is longer than {BRIEF_LINE_MOST} characters",
                    n + 1
                ));
            }
        }
        for (n, step) in self.plan.iter().enumerate() {
            if step.text.trim().is_empty() {
                return Err(format!("step {} of the plan says nothing", n + 1));
            }
            if long(&step.text) || long(&step.stops_if) {
                return Err(format!(
                    "step {} of the plan is longer than {BRIEF_LINE_MOST} characters",
                    n + 1
                ));
            }
        }
        for (n, line) in self.not_measured.iter().enumerate() {
            if line.text.trim().is_empty() {
                return Err(format!("not measured {} says nothing", n + 1));
            }
            if long(&line.text) {
                return Err(format!(
                    "not measured {} is longer than {BRIEF_LINE_MOST} characters",
                    n + 1
                ));
            }
        }
        Ok(())
    }
}

const CHOICE_OPTION_REQUIRED: &[&str] = &["id", "label", "consequence"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(transform = Required(CHOICE_OPTION_REQUIRED))]
pub struct ChoiceOption {
    /// Unique within the part.
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// One line: what happens if this is chosen.
    #[serde(default)]
    pub consequence: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<crate::blocks::ReviewBlock>,
}

const PROOF_REF_REQUIRED: &[&str] = &["what", "version"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(transform = Required(PROOF_REF_REQUIRED))]
pub struct ProofRef {
    #[serde(default)]
    pub what: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChangeOf {
    Rule {
        #[serde(default)]
        rule: Option<RuleId>,
    },
    Role {
        #[serde(default)]
        role: Option<RoleId>,
    },
    /// An outcome Hive proposes with `outcome.propose`: accepted, the hub
    /// creates it in the same step. Raised only through that command.
    Outcome {
        #[serde(default)]
        title: String,
        #[serde(default)]
        statement: String,
    },
    /// A routine an agent proposes with `routine.propose`: accepted, the
    /// hub makes it, on, in the same step. Raised only through that command.
    Routine {
        routine: Box<crate::command::RoutineCreate>,
    },
    /// A setting a thread changes without the member's own word in that turn:
    /// accepted, the command is applied as the member who said yes.
    /// Raised only by the record, when a thread sends a member's setting.
    /// Left out of the schema: no tool raises it, and it would carry every
    /// command's fields.
    #[schemars(skip)]
    Setting {
        command: Box<crate::command::Command>,
    },
    /// A project's memory turned off, or on by an agent, with
    /// `project.set_memory`: accepted, it is switched in the same step.
    /// Raised only through that command.
    Memory {
        project: crate::ProjectId,
        on: bool,
        #[serde(default)]
        from_start: bool,
        /// How many of the project's threads it would forget.
        #[serde(default)]
        forgets: u32,
    },
    /// A whole new project an agent proposes with `project.propose`: its
    /// name, icon and team. Accepted, the record makes it in the same step,
    /// as the member who said yes, and opens its "Project setup"
    /// discussion. Raised only through that command; the member may edit it in
    /// Inbox before confirming (`ask.edit` with a `project_setup` patch).
    ProjectSetup {
        setup: Box<crate::command::ProjectSetup>,
        /// Proposed from a thread with a sealed side: the project is made
        /// open work all the same (`NEW_PROJECT_IS_OPEN`), never in the
        /// compartment it was asked from.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        sealed_origin: bool,
        /// The project its yes made: filled by the record alone, so the
        /// asker is told it by its id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        made: Option<crate::ProjectId>,
        /// That project's "Project setup" discussion, filled with `made`:
        /// where the asker sends the member, and where a client takes them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        setup_thread: Option<crate::ThreadId>,
    },
}

/// The kinds of `change` an ask's part may be about that no thread raises
/// through `ask_raise`: each has its own command, and the record refuses
/// a thread's ask that carries one (`reduce::ask::raise`). An outcome is
/// proposed with `outcome_propose`, a routine with `routine_propose`, a
/// project's memory switched with `project_set_memory`, a role changed
/// with `role_update` (or made with `role_create`), and a whole project's
/// setup with `project_propose`. A setting
/// (`ChangeOf::Setting`) is left out of every schema already. Neither
/// `ask_raise`'s tool nor `reply_formats`' `ask_parts` offers them; the
/// record still reads them, as the commands that raise them need.
pub const CHANGES_RAISED_ELSEWHERE: &[&str] = &["outcome", "routine", "memory", "role", "project_setup"];

/// Lists `fields` as required in a schema, with no default that says they
/// may be left out and no `null` that says they may be empty. Serde still
/// fills a missing one, so `check_parts` refuses it in words, with an
/// example: what the wire takes is unchanged.
struct Required(&'static [&'static str]);

impl schemars::transform::Transform for Required {
    fn transform(&mut self, schema: &mut schemars::Schema) {
        if let Some(Value::Object(properties)) = schema.get_mut("properties") {
            for field in self.0 {
                if let Some(Value::Object(field)) = properties.get_mut(*field) {
                    field.remove("default");
                    not_null(field);
                }
            }
        }
        let required = schema
            .ensure_object()
            .entry("required")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(required) = required {
            for field in self.0 {
                if !required.iter().any(|r| r == field) {
                    required.push((*field).into());
                }
            }
        }
    }
}

/// Takes `null` out of an optional field's schema: `["integer", "null"]`
/// becomes `"integer"`, and `anyOf: [T, {"type": "null"}]` becomes `T`.
fn not_null(field: &mut serde_json::Map<String, Value>) {
    if let Some(Value::Array(types)) = field.get_mut("type") {
        types.retain(|t| t != "null");
        if types.len() == 1 {
            let only = types.remove(0);
            field.insert("type".into(), only);
        }
    }
    let Some(Value::Array(any)) = field.get_mut("anyOf") else {
        return;
    };
    any.retain(|s| *s != serde_json::json!({"type": "null"}));
    if any.len() == 1 {
        if let Some(Value::Object(only)) = any.pop() {
            field.remove("anyOf");
            for (key, value) in only {
                field.entry(key).or_insert(value);
            }
        }
    }
}

/// What one part of an ask asks.
// The fields a kind needs (`PartKind::required_fields`) are required in the
// schema, but serde still takes a part without them, so that the check can
// say exactly what is missing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum PartSpec {
    /// Options, each with one line of consequence; one answer or several.
    #[schemars(transform = Required(PartKind::Choice.required_fields()))]
    Choice {
        #[serde(default)]
        question: String,
        #[serde(default)]
        options: Vec<ChoiceOption>,
        #[serde(default)]
        several: bool,
    },
    /// A recipient and the exact text, with what it answers quoted.
    #[schemars(transform = Required(PartKind::Draft.required_fields()))]
    Draft {
        #[serde(default)]
        recipient: String,
        #[serde(default)]
        text: String,
        /// What the draft answers, quoted.
        #[serde(default)]
        quoted: String,
        /// The item that closes once it is sent.
        #[serde(default)]
        then: Option<ItemId>,
        /// The text as several messages, sent in order. Empty: `text` is
        /// one message. When set, `text` is these joined by a blank line.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        messages: Vec<String>,
    },
    /// An action, with what it does, where, and how to undo it.
    #[schemars(transform = Required(PartKind::Approve.required_fields()))]
    Approve {
        /// Required, not empty: the action, in a few words.
        #[serde(default)]
        action: String,
        /// Required, not empty: what it does.
        #[serde(default)]
        does: String,
        /// Required, not empty: where it acts.
        #[serde(default, rename = "where")]
        place: String,
        /// Required, not empty: how to undo it.
        #[serde(default)]
        undo: String,
    },
    /// What is being signed off and the proofs it rests on, each with its
    /// version.
    #[schemars(transform = Required(PartKind::SignOff.required_fields()))]
    SignOff {
        #[serde(default)]
        what: String,
        #[serde(default)]
        proofs: Vec<ProofRef>,
    },
    /// An answer in words, typed or spoken.
    #[schemars(transform = Required(PartKind::Text.required_fields()))]
    Text {
        #[serde(default)]
        question: String,
        #[serde(default)]
        multiline: bool,
        /// Pre-filled text edited in place (at most 16,000 chars); never with `recommended`.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        initial: String,
        /// Empty-field hint (one line, at most 400 chars).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        placeholder: String,
    },
    /// The answer is good once, for exactly this.
    #[schemars(transform = Required(PartKind::Spend.required_fields()))]
    Spend {
        #[serde(default)]
        vendor: String,
        #[serde(default)]
        item: String,
        /// In minor units.
        #[serde(default)]
        amount: Option<i64>,
        #[serde(default)]
        currency: String,
        #[serde(default)]
        how_often: String,
        // What follows is a payment provider's request (Stripe Link's spend
        // request), filled by the hub alone (`SPEND_PROVIDER_FIELDS`): a
        // thread's own `ask.raise` naming any of it is refused, so no agent
        // makes an ask the provider settles. In no tool's schema.
        /// The `https` page the member approves it on (Stripe Link's
        /// `approval_url`): never any other scheme ([`SpendLink::url`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        approval_url: Option<String>,
        /// The payment provider's own id for the request (`lsrq_...`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        spend_request_id: Option<String>,
        /// The integration that raised it (`stripe-link`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        integration_id: Option<String>,
        /// The account it pays from, as its profile is named.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        profile: Option<String>,
        /// That profile's id (`ipf_...`): which account the hub checks it
        /// on again, a name being no one's alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        profile_id: Option<String>,
        /// The card or account it pays with, as a label (`Visa 4242`):
        /// never a card's number.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        payment_method: Option<String>,
        /// When the request lapses, in ms.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        expires_at: Option<Millis>,
        /// Where it stands at the provider (`pending_approval`,
        /// `requires_action`, `approved`, `denied`, `expired`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        approval_status: Option<String>,
        /// A step-up the provider asks for before it can go on
        /// (`hub.ask_spend_status`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        next_action: Option<SpendNextAction>,
        /// The vaulted card it is paid with, by its vault name: approved,
        /// `secret_card_fill` may fill it for the asker (`secrets_list`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card: Option<String>,
    },
    /// A value handed to the asker and never stored.
    #[schemars(transform = Required(PartKind::Private.required_fields()))]
    Private {
        #[serde(default)]
        what: String,
    },
    /// A secret kept in the hub's key store under `name`: its value goes
    /// from the member straight to the hub, never to the record, a
    /// transcript or the asker, who is told the name alone.
    #[schemars(transform = Required(PartKind::Secret.required_fields()))]
    Secret {
        /// The name it is kept under: no spaces, at most 128 characters.
        #[serde(default)]
        name: String,
        /// What it is and what it is for.
        #[serde(default)]
        what: String,
        /// The service it is for.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        service: String,
        /// Where the member makes one: an `https://` address.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        setup_url: String,
        /// The environment variable the asker means to use it as: a hint
        /// shown to the member and told back to the asker, never bound by
        /// the hub (a routine is given a secret under its own `name`, so
        /// ask for `name: GITHUB_TOKEN` to have it as `GITHUB_TOKEN`).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        env: String,
        /// Who reaches a new secret kept for it: the asking project alone
        /// (`project`, the default inside a project) or the whole workspace
        /// outside sealed compartments (`workspace`, never asked from a
        /// sealed compartment).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<SecretAskScope>,
        /// What kind of secret it is (`card`, `password`, `totp`,
        /// `api_key`, `custom`); left out, a plain value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret_kind: Option<crate::vault::SecretKind>,
        /// A short label shown with it (`Travel card`), at most 80 characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// A `custom` secret's fields, at most 16.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fields: Vec<crate::vault::SecretFieldSpec>,
    },
    /// One or more from a list.
    #[schemars(transform = Required(PartKind::Pick.required_fields()))]
    Pick {
        #[serde(default)]
        question: String,
        #[serde(default)]
        from: Vec<String>,
        #[serde(default)]
        at_most: Option<u32>,
    },
    /// A rule, before and after. A role's change is proposed with
    /// `role_update` instead.
    #[schemars(transform = Required(PartKind::Change.required_fields()))]
    Change {
        #[serde(default)]
        of: Option<ChangeOf>,
        #[serde(default)]
        before: String,
        #[serde(default)]
        after: String,
    },
    /// Sign in to a connection, or to an account again.
    Connect {
        #[serde(default)]
        connection: Option<ConnectionId>,
        /// The account, by name.
        #[serde(default)]
        account: Option<String>,
        /// The integration a profile's sign-in is asked of (`aws`), beside
        /// `integration_profile`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integration_id: Option<String>,
        /// The integration's profile to sign in again: answered by itself
        /// once a health check finds it good (`integration_health`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integration_profile: Option<crate::IntegrationProfileId>,
    },
    /// A page to read and sign off or note.
    #[schemars(transform = Required(PartKind::Page.required_fields()))]
    Page {
        #[serde(default)]
        page: Option<PageId>,
    },
    /// One or more files to upload and hand to the asking thread.
    #[schemars(transform = Required(PartKind::File.required_fields()))]
    File {
        #[serde(default)]
        question: String,
        // Advisory MIME types or extensions (e.g. [".pdf", "image/*", ".csv"]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        accept: Vec<String>,
        #[serde(default)]
        several: bool,
    },
    /// A model (with harness and effort) chosen in Pill's model picker.
    #[schemars(transform = Required(PartKind::Model.required_fields()))]
    Model {
        /// One line: what the model is for.
        #[serde(default)]
        question: String,
        /// Suggested model shown picked; never given as `recommended`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suggested: Option<crate::command::RoleModel>,
        /// One-line reason shown under the picker.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        why: String,
        /// Let the member pick "Use default".
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        allow_clear: bool,
    },
    /// Computer use turned on, or the OS permissions it needs granted, on
    /// a machine: the member sets it up in Inbox, and the ask is answered
    /// by itself (a yes) once the machine says it is ready.
    #[schemars(transform = Required(PartKind::ComputerUse.required_fields()))]
    ComputerUse {
        /// The machine, by its node id. Left out: the one the asking
        /// thread runs on. The record keeps the one it resolved.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        /// What the agent means to do on the desktop, in plain words.
        #[serde(default)]
        what: String,
        /// OS permissions needed beyond those computer use always needs
        /// (`automation`, `full_disk_access`, `admin_apps`…), at most 8.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        permissions: Vec<String>,
    },
    /// A message, email or calendar invite to send outside, edited in Inbox
    /// before the yes sends exactly what it then says.
    #[schemars(transform = Required(PartKind::OutwardDraft.required_fields()))]
    OutwardDraft {
        /// Who it goes to: 1 to 32 addresses or names.
        #[serde(default)]
        to: Vec<String>,
        /// One line.
        #[serde(default)]
        subject: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        channel: OutwardDraftChannel,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cc: Vec<String>,
        /// Who it is sent as, shown (`Pill Ops <ops@pill.dev>`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_label: Option<String>,
        /// The integration that sends it (`gmail`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integration_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile_id: Option<IntegrationProfileId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<OutwardAttachment>,
        /// A calendar invite's start, end, location and timezone.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        event_meta: Vec<PreflightFact>,
        /// The outward action's `kind` on a yes; left out, the channel's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outward_kind: Option<String>,
        /// The outward action recorded on its yes: the record's alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        outward_action_id: Option<OutwardActionId>,
    },
    /// An action an integration takes once approved (a signature, a
    /// payment or ledger entry, a deploy, a pull request), with its facts.
    #[schemars(transform = Required(PartKind::PreflightApproval.required_fields()))]
    PreflightApproval {
        #[serde(default)]
        action: String,
        /// What it acts on.
        #[serde(default)]
        target: String,
        /// How to undo it.
        #[serde(default)]
        undo: String,
        #[serde(default)]
        category: PreflightKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integration_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile_id: Option<IntegrationProfileId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        facts: Vec<PreflightFact>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chips: Vec<PreflightChip>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        deliverables: Vec<PreflightDeliverable>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        signers: Vec<PreflightSigner>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        line_items: Vec<PreflightLineItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        totals: Option<PreflightTotals>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approve_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decline_label: Option<String>,
        /// Set: a yes records an outward action of this `kind`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outward_kind: Option<String>,
        /// The outward action recorded on its yes: the record's alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        outward_action_id: Option<OutwardActionId>,
    },
    /// One vault entry lent to one thread for one host, for a short time:
    /// its value goes from the vault to the run alone, never to the record,
    /// a transcript or the asker.
    #[schemars(transform = Required(PartKind::SecretLease.required_fields()))]
    SecretLease {
        /// The vault's integration (`bitwarden`).
        #[serde(default)]
        vault_integration: String,
        /// The entry, by name.
        #[serde(default)]
        item_name: String,
        /// Where it is used: one host or service.
        #[serde(default)]
        target_host: String,
        /// How long the lease lasts: 60 to 86,400 seconds. Default: 14,400 (4 hours).
        #[serde(default = "default_lease_ttl_secs")]
        ttl_secs: u32,
        #[serde(default)]
        why: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vault_profile_id: Option<IntegrationProfileId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vault_profile: Option<String>,
        /// The entry's id or path in the vault: never its value.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_ref: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_integration: Option<String>,
        /// The variable the run is given it as, in capitals (`API_TOKEN`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<String>,
        // What follows is the hub's alone (`SECRET_LEASE_HUB_FIELDS`): a
        // thread's own `ask.raise` naming any of it is refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        vault_state: Option<VaultLockState>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        vault_unlocked_until: Option<Millis>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        lease_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        lease_expires_at: Option<Millis>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        lease_status: Option<SecretLeaseStatus>,
    },
    /// One vault item unlocked with the owner's Vault password for one use
    /// by the asking thread, when `secrets_list` says `vault_locked`. A
    /// card's purchase is a `spend` naming the `card` instead.
    #[schemars(transform = Required(PartKind::VaultUnlock.required_fields()))]
    VaultUnlock {
        /// The item's name in `secrets_list`.
        #[serde(default)]
        secret: String,
        /// What it is unlocked for.
        #[serde(default)]
        action: crate::vault::VaultUnlockAction,
        /// Why, in one short line.
        #[serde(default)]
        reason: String,
        /// The site or job it is used on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        /// What kind of item it is, for how the part is shown: the hub's
        /// alone, stamped as the part is raised and again should the item
        /// be kept as another while it waits ([`AskUnlockKind`]). None from
        /// an older hub.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        secret_kind: Option<crate::vault::SecretKind>,
    },
    /// One vaulted card put on file with one merchant by the asking thread,
    /// nothing charged now: the merchant may charge it later, and Pill cannot
    /// hold it to an amount. A purchase is a `spend` naming the `card`.
    #[schemars(transform = Required(PartKind::CardSave.required_fields()))]
    CardSave {
        /// The card's name in `secrets_list`.
        #[serde(default)]
        card: String,
        /// The merchant that keeps it: one line, at most 80 characters.
        #[serde(default)]
        vendor: String,
        /// Why it is kept there: one line, at most 200 characters.
        #[serde(default)]
        purpose: String,
        /// What the merchant says it will charge, and when: one line, at
        /// most 120 characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billing_terms: Option<String>,
    },
}

/// The most characters a `text` part's `initial` holds.
pub const EDIT_TEXT_MOST: usize = 16_000;
/// The most characters a model's name holds, in a `model` part or its
/// answer.
pub const MODEL_NAME_MOST: usize = 200;
/// The most characters a model's harness or effort holds, in a `model`
/// part or its answer.
pub const MODEL_FIELD_MOST: usize = 128;

/// Whether `text` holds a control character: none in a one-line field.
/// `lines` lets line breaks and tabs through (`\n`, `\r`, `\t`), as a field
/// written on several lines holds them.
pub fn has_control(text: &str, lines: bool) -> bool {
    text.chars().any(|c| c.is_control() && !(lines && matches!(c, '\n' | '\r' | '\t')))
}

/// What is wrong with a model as a `model` part suggests it or its answer
/// picks it: a name (trimmed) of 1 to [`MODEL_NAME_MOST`] characters, a
/// harness and an effort of at most [`MODEL_FIELD_MOST`], and no control
/// characters in any of them. `None` when it is fine.
pub fn model_wrong(model: &crate::command::RoleModel) -> Option<String> {
    let name = model.model.trim();
    if name.is_empty() {
        return Some("a model's name".into());
    }
    if name.chars().count() > MODEL_NAME_MOST {
        return Some(format!("a model's name of at most {MODEL_NAME_MOST} characters"));
    }
    for (field, value) in [("harness", &model.harness), ("effort", &model.effort)] {
        if let Some(value) = value {
            if value.chars().count() > MODEL_FIELD_MOST {
                return Some(format!("a model's `{field}` of at most {MODEL_FIELD_MOST} characters"));
            }
            if has_control(value, false) {
                return Some(format!("a model's `{field}` with no control characters"));
            }
        }
    }
    if has_control(&model.model, false) {
        return Some("a model's name with no control characters".into());
    }
    None
}

/// The most characters a `computer_use` part's `what` holds.
pub const CUA_WHAT_MOST: usize = 240;
/// How many `permissions` a `computer_use` part names, at most.
pub const CUA_PERMISSIONS_MOST: usize = 8;

/// Who reaches a new secret a `secret` part keeps: the asking project
/// alone, or the whole workspace outside every sealed compartment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretAskScope {
    Project,
    Workspace,
}

/// How a `secret` part's answer was kept (filled by the hub alone): a new
/// secret `saved`, one kept before written over (`replaced`), or one kept
/// before picked as it is (`used_saved`). Read back so every device says
/// the same of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HowKept {
    Saved,
    Replaced,
    UsedSaved,
}

/// The most bytes a secret's value pasted for a `secret` part holds: what
/// the app's field takes, held to again by the hub.
pub const SECRET_VALUE_MOST: usize = 64 * 1024;

/// The most characters a kept secret's name holds.
pub const SECRET_NAME_MOST: usize = 128;
/// The most characters a `secret` part's `service` holds.
pub const SECRET_SERVICE_MOST: usize = 80;
/// The most characters a `secret` part's `setup_url` holds.
pub const SECRET_URL_MOST: usize = 2_048;
/// The most characters a `secret` part's `env` holds.
pub const SECRET_ENV_MOST: usize = 128;
/// What a `secret` part's `what` holds, at most.
pub const SECRET_WHAT_MOST: usize = BRIEF_LINE_MOST;

/// The beginnings of the names the hub keeps its own secrets under, or an
/// account's key it tried itself: a `secret` part never names one, so an
/// ask never puts a value over them (any case).
pub const SECRET_RESERVED_PREFIXES: [&str; 9] = ["signin:", "pill-router:", "api:", "sandbox_thread:", "dictation:", crate::tts::KEY_REF_PREFIX, ACCOUNT_CREDENTIAL_PREFIX, "remote_mcp:", LEASE_SECRET_PREFIX];

/// The beginning of the name a job's leased variable is recorded under in
/// its `secrets` (`lease:<lease_id>`, NI-W4): the hub's own word, set from a
/// `job_start`'s `secret_leases` alone. Never a kept secret's name.
pub const LEASE_SECRET_PREFIX: &str = "lease:";

/// Whether `name` is a leased variable's as the hub records it: `lease:`,
/// exactly, and a lease's id.
pub fn lease_secret_name_ok(name: &str) -> bool {
    name.strip_prefix(LEASE_SECRET_PREFIX).is_some_and(lease_id_ok)
}

/// Whether `name` reads as a kept secret's name: not empty, no spaces,
/// line breaks or other control characters, at most [`SECRET_NAME_MOST`].
pub fn secret_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= SECRET_NAME_MOST && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The beginning of the name an account's key is kept under when the
/// account names none: `account:` and the account's name, trimmed.
pub const ACCOUNT_CREDENTIAL_PREFIX: &str = "account:";

/// Whether `name` reads as `account:` and an account's name: the name may
/// have spaces inside it (`account:Claude Max`) but none around it, no
/// line breaks, tabs, special spaces or other control characters, and the
/// whole is at most [`SECRET_NAME_MOST`] bytes. The hub's check of a
/// credential an account names and the record's of one a thread's key
/// account is given both read this.
pub fn account_credential_name_ok(name: &str) -> bool {
    name.strip_prefix(ACCOUNT_CREDENTIAL_PREFIX).is_some_and(|rest| {
        !rest.is_empty() && rest == rest.trim() && name.len() <= SECRET_NAME_MOST && !rest.chars().any(|c| c.is_control() || (c.is_whitespace() && c != ' '))
    })
}

/// Why an account's name cannot name its own credential
/// (`account:<name>`, [`account_credential_name_ok`]): said for the
/// account's name, since the member named no credential.
pub fn account_name_as_credential_refused() -> String {
    format!(
        "an account's name must have no line breaks, tabs, special spaces or control characters and be at most {} bytes when it names its own credential",
        SECRET_NAME_MOST - ACCOUNT_CREDENTIAL_PREFIX.len()
    )
}

/// Whether a secret's name is one the hub keeps for itself
/// ([`SECRET_RESERVED_PREFIXES`]): never asked for.
pub fn secret_name_reserved(name: &str) -> bool {
    let name = name.trim();
    SECRET_RESERVED_PREFIXES.iter().any(|prefix| name.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)))
}

/// Whether `env` reads as an environment variable's name: a letter or
/// `_`, then letters, digits or `_` (`GITHUB_TOKEN`).
fn env_name_ok(env: &str) -> bool {
    let mut chars = env.chars();
    env.len() <= SECRET_ENV_MOST
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// How many files one `file` part takes, at most.
pub const FILE_PART_MOST: usize = 24;
/// How many entries a `file` part's `accept` lists, at most.
pub const FILE_ACCEPT_MOST: usize = 16;
/// The most characters one `accept` entry holds.
pub const FILE_ACCEPT_LEN_MOST: usize = 64;
/// How many different files one `ask.answer_many` uploads, at most.
pub const FILE_BATCH_MOST: usize = 256;

/// What a draft's messages are joined by in its `text`.
pub const DRAFT_BETWEEN: &str = "\n\n";
/// How many messages one draft may be sent as.
pub const DRAFT_MESSAGES_MOST: usize = 12;

/// The kinds of part, as names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Choice,
    Draft,
    Approve,
    SignOff,
    Text,
    Spend,
    Private,
    Pick,
    Change,
    Connect,
    Page,
    File,
    Secret,
    Model,
    ComputerUse,
    OutwardDraft,
    PreflightApproval,
    SecretLease,
    VaultUnlock,
    CardSave,
}

impl PartKind {
    pub const ALL: [PartKind; 20] = [
        PartKind::Choice,
        PartKind::Draft,
        PartKind::Approve,
        PartKind::SignOff,
        PartKind::Text,
        PartKind::Spend,
        PartKind::Private,
        PartKind::Pick,
        PartKind::Change,
        PartKind::Connect,
        PartKind::Page,
        PartKind::File,
        PartKind::Secret,
        PartKind::Model,
        PartKind::ComputerUse,
        PartKind::OutwardDraft,
        PartKind::PreflightApproval,
        PartKind::SecretLease,
        PartKind::VaultUnlock,
        PartKind::CardSave,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            PartKind::Choice => "choice",
            PartKind::Draft => "draft",
            PartKind::Approve => "approve",
            PartKind::SignOff => "sign_off",
            PartKind::Text => "text",
            PartKind::Spend => "spend",
            PartKind::Private => "private",
            PartKind::Pick => "pick",
            PartKind::Change => "change",
            PartKind::Connect => "connect",
            PartKind::Page => "page",
            PartKind::File => "file",
            PartKind::Secret => "secret",
            PartKind::Model => "model",
            PartKind::ComputerUse => "computer_use",
            PartKind::OutwardDraft => "outward_draft",
            PartKind::PreflightApproval => "preflight_approval",
            PartKind::SecretLease => "secret_lease",
            PartKind::VaultUnlock => "vault_unlock",
            PartKind::CardSave => "card_save",
        }
    }

    /// The fields a part of this kind is refused without (`PartSpec::missing`),
    /// listed as required in its schema. A `connect` part needs its
    /// `connection`, its `account` or its `integration_profile` (with
    /// `integration_id`), any one, so it lists none.
    pub fn required_fields(&self) -> &'static [&'static str] {
        match self {
            PartKind::Choice => &["options"],
            PartKind::Draft => &["recipient", "text"],
            PartKind::Approve => &["action", "does", "where", "undo"],
            PartKind::SignOff => &["what", "proofs"],
            PartKind::Text => &["question"],
            PartKind::Spend => &["vendor", "item", "amount", "currency", "how_often"],
            PartKind::Private => &["what"],
            PartKind::Pick => &["from"],
            PartKind::Change => &["of", "after"],
            PartKind::Connect => &[],
            PartKind::Page => &["page"],
            PartKind::File => &["question"],
            PartKind::Secret => &["name", "what"],
            PartKind::Model => &["question"],
            PartKind::ComputerUse => &["what"],
            PartKind::OutwardDraft => &["to", "subject", "body"],
            PartKind::PreflightApproval => &["action", "target", "undo"],
            PartKind::SecretLease => &["vault_integration", "item_name", "target_host", "why"],
            PartKind::VaultUnlock => &["secret", "reason"],
            PartKind::CardSave => &["card", "vendor", "purpose"],
        }
    }

    /// A correct part of this kind, shown when one is refused.
    pub fn example(&self) -> Value {
        use serde_json::json;
        match self {
            PartKind::Choice => json!({
                "kind": "choice",
                "question": "Which date do we announce?",
                "options": [
                    {"id": "early", "label": "The 3rd", "consequence": "Two weeks less to prepare."},
                    {"id": "late", "label": "The 17th", "consequence": "Misses the trade fair."}
                ],
                "several": false
            }),
            PartKind::Draft => json!({
                "kind": "draft",
                "recipient": "the supplier's account manager",
                "text": "Thank you. We accept the revised terms from the 1st.",
                "quoted": "Can you confirm the revised terms?"
            }),
            PartKind::Approve => json!({
                "kind": "approve",
                "action": "Publish the announcement",
                "does": "Makes the page public.",
                "where": "The public site",
                "undo": "Unpublish it; copies may remain.",
                "recommended": "yes"
            }),
            PartKind::SignOff => json!({
                "kind": "sign_off",
                "what": "The final contract",
                "proofs": [{"what": "Counsel's review", "version": "draft 7"}]
            }),
            PartKind::Text => json!({"kind": "text", "question": "What should the headline say?"}),
            PartKind::Spend => json!({
                "kind": "spend",
                "vendor": "The print shop",
                "item": "500 leaflets",
                "amount": 12000,
                "currency": "EUR",
                "how_often": "once"
            }),
            PartKind::Private => {
                json!({"kind": "private", "what": "The sign-in code sent to your phone"})
            }
            PartKind::Pick => json!({
                "kind": "pick",
                "question": "Who should review it?",
                "from": ["Legal", "Finance", "Design"]
            }),
            PartKind::Change => json!({
                "kind": "change",
                "of": {"kind": "rule"},
                "before": "",
                "after": "Never send a draft after 18:00."
            }),
            PartKind::Connect => {
                json!({"kind": "connect", "connection": "con_01ARZ3NDEKTSV4RRFFQ69G5FAV"})
            }
            PartKind::Page => json!({"kind": "page", "page": "pag_01ARZ3NDEKTSV4RRFFQ69G5FAV"}),
            PartKind::File => {
                json!({"kind": "file", "question": "Upload the PDF statement", "accept": [".pdf"]})
            }
            PartKind::Secret => json!({
                "kind": "secret",
                "name": "GITHUB_TOKEN",
                "what": "A GitHub token that can open pull requests on the website repository",
                "service": "GitHub",
                "setup_url": "https://github.com/settings/tokens",
                "env": "GITHUB_TOKEN"
            }),
            PartKind::Model => json!({
                "kind": "model",
                "question": "Which model should the new Research role run on?",
                "suggested": {"model": "claude-opus-5-5", "harness": "claude-code", "effort": "high"},
                "why": "Long reading and careful summaries."
            }),
            PartKind::ComputerUse => json!({
                "kind": "computer_use",
                "what": "Fill in the supplier's order form in Safari",
                "permissions": ["automation"]
            }),
            PartKind::OutwardDraft => json!({
                "kind": "outward_draft",
                "channel": "email",
                "to": ["alex@supplier.example"],
                "subject": "Revised terms accepted",
                "body": "Hi Alex,\n\nWe accept the revised terms from the 1st.\n\nThanks",
                "integration_id": "gmail"
            }),
            PartKind::PreflightApproval => json!({
                "kind": "preflight_approval",
                "category": "deploy",
                "action": "Deploy the website",
                "target": "pill.dev production",
                "undo": "Roll back to the previous deploy.",
                "facts": [{"label": "Commit", "value": "6386e62"}],
                "chips": [{"label": "CI", "value": "passed", "tone": "ok"}]
            }),
            PartKind::SecretLease => json!({
                "kind": "secret_lease",
                "vault_integration": "bitwarden",
                "item_name": "Cloudflare API token",
                "target_host": "api.cloudflare.com",
                "ttl_secs": 14400,
                "why": "Purge the website's cache after the deploy",
                "env": "CLOUDFLARE_API_TOKEN"
            }),
            PartKind::VaultUnlock => json!({
                "kind": "vault_unlock",
                "secret": "SUPPLIER_LOGIN",
                "action": "login_fill",
                "reason": "Sign in to download the invoices",
                "target": "portal.supplier.example"
            }),
            PartKind::CardSave => json!({
                "kind": "card_save",
                "card": "TRAVEL_CARD",
                "vendor": "Example Cloud",
                "purpose": "Keep the test workspace running after its trial",
                "billing_terms": "Billed monthly for what is used"
            }),
        }
    }
}

/// The longest label a spend part keeps for its account or card.
pub const SPEND_LABEL_MOST: usize = 120;
/// The longest word a spend's step-up keeps for its kind.
pub const SPEND_WORD_MOST: usize = 64;
/// The longest message a spend's step-up keeps.
pub const SPEND_MESSAGE_MOST: usize = 500;
/// The longest payee a spend part keeps from a payment provider (its
/// `vendor`, Stripe Link's `merchant_name`): the hub clamps what the
/// provider prints to it, and the record clamps a status's to it
/// ([`SpendLink::vendor_clamped`]), so a long name never fails a status.
pub const SPEND_VENDOR_MOST: usize = 120;

/// The longest currency a spend part keeps, the spaces round its code too
/// ([`SpendLink::currency_ok`]).
pub const SPEND_CURRENCY_MOST: usize = 8;

/// A step-up a payment provider asks for before a spend can go on (Stripe
/// Link's `next_action`): what kind, what it says, the `https` page it is
/// done on, and whether it resumes by itself once done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpendNextAction {
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
}

/// `hub.ask_spend_status`: a payment provider's request a spend part names
/// moved on. Its status (and step-up) are kept on the part; a settled one
/// ([`spend_settles`]) answers the part, through the provider.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskSpendStatus {
    pub ask: AskId,
    /// The provider's id for the request: the part that names it is the
    /// one moved on.
    pub spend_request_id: String,
    pub approval_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_action: Option<SpendNextAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    /// What the provider says the request is for now, in minor units: a
    /// yes is kept only when it and [`Self::currency`] are the part's, and
    /// a change is written to the part (which then waits on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Who the provider says it pays now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
}

/// The fields of a spend part a payment provider's request fills: the
/// hub's alone (`hub.ask_spend_status`, and the ask it raises for the
/// request). A thread's or a member's ask naming any is refused.
pub const SPEND_PROVIDER_FIELDS: &[&str] =
    &["approval_url", "spend_request_id", "integration_id", "profile", "profile_id", "payment_method", "expires_at", "approval_status", "next_action"];

/// The step a spend part keeps ([`SpendNextAction::kind`]) when the member
/// said no here and the provider let the payment through all the same.
pub const SPEND_NOT_CANCELLED: &str = "not_cancelled";

/// How a spend part's step ends ([`SpendNextAction::resolution`]) when the
/// member said no here and the request is not known to be cancelled: the
/// provider has not said, or says that it still waits. A yes that was held keeps its own [`SpendNextAction::kind`]; a
/// step with no reason of its own has this as its kind too. The part's status
/// is `requires_action` only where the provider had let the payment through.
pub const SPEND_CANCEL_UNCONFIRMED: &str = "cancel_unconfirmed";

/// How the words of [`SpendLink::approved_said`] start.
const SPEND_APPROVED_SAID: &str = "Link approved ";

/// What an answer through a payment provider says it came through.
pub const SPEND_PROVIDER_THROUGH: &str = "payment_provider";

/// What a provider's status settles a spend part as: `approved` (or
/// `completed`, `succeeded`) a yes; `denied`, `expired`, `cancelled`
/// (`canceled`) or `failed` a no; any other leaves it open.
pub fn spend_settles(status: &str) -> Option<bool> {
    match status.trim().to_ascii_lowercase().as_str() {
        "approved" | "completed" | "succeeded" => Some(true),
        "denied" | "declined" | "rejected" | "expired" | "cancelled" | "canceled" | "failed" => Some(false),
        _ => None,
    }
}

/// The checks a spend part's provider fields are held to, here so every
/// face refuses the same.
pub struct SpendLink;

impl SpendLink {
    /// An `https` address, checked as a sign-in page is
    /// (`integrations_exec::verification_uri_check`).
    pub fn url(url: &str) -> Option<String> {
        crate::integrations_exec::verification_uri_check(url).filter(|checked| checked == url.trim())
    }

    /// An id: 1 to 128 of `A-Z`, `a-z`, `0-9`, `_` and `-`, never starting
    /// with `-`.
    pub fn id_ok(id: &str) -> bool {
        !id.is_empty() && id.len() <= 128 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }

    /// A currency's code: 3 to 5 letters, in either case, plain spaces
    /// round it aside (`EUR`, `usd`, `USDC`), at most
    /// [`SPEND_CURRENCY_MOST`] characters with them: it is kept as given,
    /// so never with a line break, a tab or any other mark. It is drawn
    /// beside the amount, larger than any other word there, so it is never
    /// words of an agent's own.
    pub fn currency_ok(code: &str) -> bool {
        let letters = code.trim_matches(' ');
        code.len() <= SPEND_CURRENCY_MOST && (3..=5).contains(&letters.len()) && letters.bytes().all(|b| b.is_ascii_alphabetic())
    }

    /// Plain words: not empty, at most `most` characters, no control
    /// character.
    pub fn word_ok(text: &str, most: usize) -> bool {
        !text.trim().is_empty() && text.chars().count() <= most && !text.chars().any(char::is_control)
    }

    /// A card's or account's label: plain words ([`Self::word_ok`]) that
    /// hold no card's number (what the payment-card scrub would change).
    pub fn label_ok(label: &str) -> bool {
        Self::word_ok(label, SPEND_LABEL_MOST) && !Self::holds_card_number(label)
    }

    /// A payee as a spend part keeps it: its words, whitespace folded, cut
    /// at [`SPEND_VENDOR_MOST`] characters (on a character, never inside
    /// one). None when nothing is left, or when it holds another control
    /// character or a card's number (checked whole, before the cut).
    pub fn vendor_clamped(text: &str) -> Option<String> {
        let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if folded.chars().any(char::is_control) || Self::holds_card_number(&folded) {
            return None;
        }
        let cut: String = folded.chars().take(SPEND_VENDOR_MOST).collect();
        let cut = cut.trim_end();
        (!cut.is_empty()).then(|| cut.to_owned())
    }

    /// The words that say a provider approved another sum than was asked for
    /// (`Link approved 30.00 USD.`): how the hub starts a held or a denied
    /// part's step ([`SpendNextAction::display_message`]), read back by
    /// [`Self::approved_sum`].
    pub fn approved_said(sum: &str) -> String {
        format!("{SPEND_APPROVED_SAID}{sum}.")
    }

    /// The sum those words say (`30.00 USD`), where a step starts with them:
    /// digits, at most one point, and a currency's code alone. A step's words
    /// may be the provider's own, so nothing else is ever taken from them.
    pub fn approved_sum(said: &str) -> Option<&str> {
        let rest = said.strip_prefix(SPEND_APPROVED_SAID)?;
        let sum = rest.split_once(". ").map(|(sum, _)| sum).or_else(|| rest.strip_suffix('.'))?;
        let (amount, code) = sum.split_once(' ')?;
        let (whole, part) = amount.split_once('.').unwrap_or((amount, "0"));
        let digits = |text: &str| (1..=20).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        (digits(whole) && digits(part) && code.trim() == code && Self::currency_ok(code)).then_some(sum)
    }

    /// Whether text holds what reads as a card's number: what the
    /// payment-card scrub would change.
    pub fn holds_card_number(text: &str) -> bool {
        use crate::integrations_exec::{redact_output, RedactionPreset};
        redact_output(text, &[RedactionPreset::PaymentCard], false, false) != text
    }
}

// ------------------------------------- outward drafts, pre-flights, leases

/// The most addresses an outward draft's `to` (and its `cc`) holds.
pub const OUTWARD_RECIPIENTS_MOST: usize = 32;
/// The longest address or name one recipient is.
pub const OUTWARD_RECIPIENT_MOST: usize = 254;
/// The longest subject an outward draft has.
pub const OUTWARD_SUBJECT_MOST: usize = 300;
/// The longest body an outward draft has.
pub const OUTWARD_BODY_MOST: usize = 64_000;
/// The most attachments an outward draft carries.
pub const OUTWARD_ATTACHMENTS_MOST: usize = 16;
/// The most facts a calendar invite's `event_meta` holds.
pub const OUTWARD_EVENT_META_MOST: usize = 8;
/// The longest label a part keeps for who it is sent as, or of a profile.
pub const LABEL_MOST: usize = 160;
/// The longest profile name a part keeps.
pub const PART_PROFILE_MOST: usize = 120;
/// The longest integration id a part names.
pub const PART_INTEGRATION_ID_MOST: usize = 128;
/// The longest pre-flight `action`.
pub const PREFLIGHT_ACTION_MOST: usize = 120;
/// The longest pre-flight `target`.
pub const PREFLIGHT_TARGET_MOST: usize = 200;
/// The longest pre-flight `undo`.
pub const PREFLIGHT_UNDO_MOST: usize = 240;
/// The most facts a pre-flight shows.
pub const PREFLIGHT_FACTS_MOST: usize = 16;
/// The most chips a pre-flight shows.
pub const PREFLIGHT_CHIPS_MOST: usize = 12;
/// The most Deliverables a pre-flight pins.
pub const PREFLIGHT_DELIVERABLES_MOST: usize = 4;
/// The most signers a pre-flight lists.
pub const PREFLIGHT_SIGNERS_MOST: usize = 16;
/// The most line items a pre-flight lists.
pub const PREFLIGHT_LINE_ITEMS_MOST: usize = 48;
/// The longest label of a fact, a chip or a line item's account.
pub const PREFLIGHT_LABEL_MOST: usize = 80;
/// The longest value of a fact or a chip, or a line item's description.
pub const PREFLIGHT_VALUE_MOST: usize = 400;
/// The longest approve or decline label.
pub const PREFLIGHT_BUTTON_MOST: usize = 40;
/// The longest vault entry name a lease names.
pub const LEASE_ITEM_NAME_MOST: usize = 160;
/// The longest vault entry reference (an id or path, never a value).
pub const LEASE_ITEM_REF_MOST: usize = 256;
/// The longest host a lease is bound to.
pub const LEASE_TARGET_HOST_MOST: usize = 200;
/// The longest `why` a lease gives.
pub const LEASE_WHY_MOST: usize = 240;
/// The shortest lease, in seconds.
pub const LEASE_TTL_LEAST: u32 = 60;
/// The longest lease, in seconds: a day.
pub const LEASE_TTL_MOST: u32 = 86_400;
/// A lease that says no `ttl_secs`: four hours, in seconds, as what the
/// Vault password unlocks ([`crate::vault::VAULT_UNLOCK_TTL_MS`]).
pub const LEASE_TTL_DEFAULT: u32 = 14_400;

fn default_lease_ttl_secs() -> u32 {
    LEASE_TTL_DEFAULT
}

/// What a lease's id begins with.
pub const LEASE_ID_PREFIX: &str = "slse_";

/// The fields of a `secret_lease` part the hub alone fills (its vault's
/// lock and the lease it minted): a thread's or a member's ask naming any
/// is refused, and only `hub.ask_secret_lease_status` changes them.
pub const SECRET_LEASE_HUB_FIELDS: &[&str] = &["vault_state", "vault_unlocked_until", "lease_id", "lease_expires_at", "lease_status"];

/// How an outward draft goes out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutwardDraftChannel {
    #[default]
    Email,
    CalendarInvite,
    Message,
}

impl OutwardDraftChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            OutwardDraftChannel::Email => "email",
            OutwardDraftChannel::CalendarInvite => "calendar_invite",
            OutwardDraftChannel::Message => "message",
        }
    }
}

/// A file an outward draft carries: a Deliverable or an uploaded file, by
/// id, as the asker named it. Taken out in Inbox by its place alone
/// (`AskEditPatch::OutwardDraft::remove_attachments`), never added there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutwardAttachment {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliverable: Option<DeliverableId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<AttachmentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// What a pre-flight approval acts as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreflightKind {
    #[default]
    Mutation,
    Signature,
    Finance,
    Deploy,
    PullRequest,
}

/// How a fact is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreflightFactTone {
    #[default]
    Normal,
    Emphasis,
    Fault,
}

/// How a chip is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreflightChipTone {
    #[default]
    Ok,
    Fault,
    Quiet,
}

/// One labeled fact: a key and its value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PreflightFact {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<PreflightFactTone>,
}

/// One status chip (`CI passed`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PreflightChip {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<PreflightChipTone>,
}

/// A Deliverable a pre-flight pins (the document to sign).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PreflightDeliverable {
    pub deliverable: DeliverableId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<DeliverableRevisionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
}

/// One who signs, in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PreflightSigner {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// One line of a payment, invoice or ledger entry; amounts in minor units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PreflightLineItem {
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debit: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax: Option<i64>,
}

/// A pre-flight's totals, in minor units of `currency`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PreflightTotals {
    pub currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtotal: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tax: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debit_total: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit_total: Option<i64>,
}

/// Where a lease's vault stands, as the hub found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VaultLockState {
    Locked,
    Unlocked,
    Unlocking,
    Error,
}

impl VaultLockState {
    pub fn as_str(self) -> &'static str {
        match self {
            VaultLockState::Locked => "locked",
            VaultLockState::Unlocked => "unlocked",
            VaultLockState::Unlocking => "unlocking",
            VaultLockState::Error => "error",
        }
    }
}

/// Where a lease stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SecretLeaseStatus {
    Pending,
    Active,
    Used,
    Expired,
    Revoked,
    Denied,
}

impl SecretLeaseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SecretLeaseStatus::Pending => "pending",
            SecretLeaseStatus::Active => "active",
            SecretLeaseStatus::Used => "used",
            SecretLeaseStatus::Expired => "expired",
            SecretLeaseStatus::Revoked => "revoked",
            SecretLeaseStatus::Denied => "denied",
        }
    }

    /// Whether nothing more can come of it.
    pub fn is_settled(self) -> bool {
        !matches!(self, SecretLeaseStatus::Pending | SecretLeaseStatus::Active)
    }
}

/// `hub.ask_secret_lease_status`: a `secret_lease` part's vault lock, or
/// its lease, moved on. Each field given is kept on the part; one left out
/// stays. Never a secret's value: there is no field for one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskSecretLeaseStatus {
    pub ask: AskId,
    pub part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_state: Option<VaultLockState>,
    /// Set with `vault_state: unlocked`; cleared by any other state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_unlocked_until: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_expires_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_status: Option<SecretLeaseStatus>,
    /// How the member proved it was him before an unlock
    /// ([`LEASE_VERIFIED_VIA`]): kept on the event for the audit trail,
    /// never a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_via: Option<String>,
}

/// `hub.ask_unlock_kind`: the item a `vault_unlock` part names is kept as
/// this kind now, so the part still waiting is shown as what it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskUnlockKind {
    pub ask: AskId,
    pub part: String,
    pub secret_kind: crate::vault::SecretKind,
}

/// How the member may prove it was him on his device before a vault is
/// unlocked for a lease, as his screen says it.
pub const LEASE_VERIFIED_VIA: &[&str] = &["face_id", "touch_id", "biometrics", "passkey", "device_passcode", "password"];

/// Whether `id` is a lease's id: `slse_` and a ULID's 26 characters.
pub fn lease_id_ok(id: &str) -> bool {
    id.strip_prefix(LEASE_ID_PREFIX).is_some_and(|rest| rest.len() == 26 && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Plain text of at most `most` characters, on one line (or, `lines`,
/// with line breaks and tabs), and not blank when `needed`. One line holds
/// nothing that splits it for some reader, `U+2028` and `U+2029` among
/// them ([`crate::integrations::breaks_line`]).
pub fn plain_ok(text: &str, most: usize, lines: bool, needed: bool) -> bool {
    let broken = if lines { has_control(text, true) } else { text.chars().any(crate::integrations::breaks_line) };
    !(needed && text.trim().is_empty()) && text.chars().count() <= most && !broken && !spoofs(text, lines)
}

/// Whether text holds what could make it read otherwise than it is: on one
/// line, any invisible format mark (bidi embeddings, overrides and
/// isolates, zero-width joiners and spaces, a byte order mark); in text of
/// several lines (a body, where emoji joiners are fair), the bidi
/// embeddings, overrides and isolates alone.
pub fn spoofs(text: &str, lines: bool) -> bool {
    if lines {
        text.chars().any(|c| matches!(c, '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
    } else {
        text.chars().any(crate::outward::is_format)
    }
}

/// A lease's `target_host`, checked and canonical: a lowercase ASCII host
/// name (letters, digits and `-` in dot-separated labels), an IPv4 address
/// or a bracketed IPv6 one (in its one canonical form, so an address reads
/// the same however it was written), with an optional `:port` (1 to
/// 65535, kept with no leading zeros). Never a wildcard (a `*`, or the
/// unspecified address, `0.0.0.0` or `[::]`, which names no one host), a
/// path, a user, a space or anything not ASCII.
pub fn target_host_checked(text: &str) -> Option<String> {
    let host = text.trim().to_ascii_lowercase();
    if host.is_empty() || host.len() > LEASE_TARGET_HOST_MOST || !host.is_ascii() {
        return None;
    }
    let (name, v6, port) = if let Some(rest) = host.strip_prefix('[') {
        let (inside, after) = rest.split_once(']')?;
        let v6 = inside.parse::<std::net::Ipv6Addr>().ok()?;
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':')?),
        };
        (None, Some(v6), port)
    } else {
        match host.rsplit_once(':') {
            Some((name, port)) => (Some(name), None, Some(port)),
            None => (Some(host.as_str()), None, None),
        }
    };
    // Digits alone (`parse` would take a `+`), and one form: `0443` is 443.
    let port = match port {
        Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => Some(port.parse::<u16>().ok().filter(|n| *n != 0)?),
        Some(_) => return None,
        None => None,
    };
    if v6.is_some_and(|v6| v6.is_unspecified() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_unspecified())) {
        return None;
    }
    if let Some(name) = name {
        let v4 = name.parse::<std::net::Ipv4Addr>().ok();
        if v4.is_some_and(|v4| v4.is_unspecified()) {
            return None;
        }
        let is_v4 = v4.is_some();
        let label_ok = |label: &str| {
            !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if !is_v4 && (name.len() > 253 || !name.split('.').all(label_ok) || numeric_label(name.rsplit('.').next().unwrap_or_default())) {
            return None;
        }
    }
    let name = match (v6, name) {
        (Some(v6), _) => format!("[{v6}]"),
        (None, name) => name?.to_owned(),
    };
    Some(match port {
        Some(port) => format!("{name}:{port}"),
        None => name,
    })
}

/// Whether a host's last label is one a resolver reads as a number (all
/// digits, or `0x` and hex digits): the host is then an IPv4 address in a
/// form not canonical (`2130706433`, `127.1`, `0177.0.0.1`, `0x7f.1`), one
/// that would read otherwise than it is. A host name's top label is never
/// numeric, so no real name is refused.
fn numeric_label(label: &str) -> bool {
    let hex = label.strip_prefix("0x").is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()));
    !label.is_empty() && (hex || label.bytes().all(|b| b.is_ascii_digit()))
}

/// What one list of recipients lacks (`to` needs one at least).
fn recipients_wrong(field: &str, list: &[String], least: usize) -> Option<String> {
    let bad = list.len() < least
        || list.len() > OUTWARD_RECIPIENTS_MOST
        || list.iter().any(|r| !plain_ok(r, OUTWARD_RECIPIENT_MOST, false, true));
    bad.then(|| format!("{least} to {OUTWARD_RECIPIENTS_MOST} entries in `{field}`, each one line of at most {OUTWARD_RECIPIENT_MOST} characters"))
}

/// An integration's id: 1 to 128 of letters, digits, `.`, `_` and `-`.
pub fn integration_id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= PART_INTEGRATION_ID_MOST && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn facts_ok(facts: &[PreflightFact]) -> bool {
    facts.iter().all(|f| plain_ok(&f.label, PREFLIGHT_LABEL_MOST, false, true) && plain_ok(&f.value, PREFLIGHT_VALUE_MOST, false, true))
}

/// An outward draft's subject: one line of 1 to [`OUTWARD_SUBJECT_MOST`]
/// characters, nothing that splits a line for some reader (a control
/// character, `U+2028` or `U+2029`), and no invisible format mark but a
/// zero-width joiner inside an emoji sequence (`👩‍💻`, `👨‍👩‍👧‍👦`): a
/// joiner anywhere else, a bidi override or a zero-width space is refused.
/// So are tag characters, a subdivision flag's (England's) among them:
/// they could carry words nobody sees.
pub fn subject_ok(subject: &str) -> bool {
    let chars: Vec<char> = subject.chars().collect();
    let joins_emoji = |at: usize| {
        let pictograph = |c: char| crate::sidebar_page::is_emoji(c) && !matches!(c, '\u{200D}' | '\u{FE0F}');
        let before = at.checked_sub(1).and_then(|i| chars.get(i)).is_some_and(|&c| pictograph(c) || c == '\u{FE0F}');
        let after = chars.get(at + 1).is_some_and(|&c| pictograph(c));
        before && after
    };
    !subject.trim().is_empty()
        && chars.len() <= OUTWARD_SUBJECT_MOST
        && !chars.iter().any(|&c| crate::integrations::breaks_line(c))
        && !chars.iter().enumerate().any(|(at, &c)| crate::outward::is_format(c) && !(c == '\u{200D}' && joins_emoji(at)))
}

/// What an outward draft's editable fields lack: the checks a raise and
/// an edit in Inbox (`ask.edit`) are both held to.
pub fn outward_draft_wrong(to: &[String], cc: &[String], subject: &str, body: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    wrong.extend(recipients_wrong("to", to, 1));
    wrong.extend(recipients_wrong("cc", cc, 0));
    if !subject_ok(subject) {
        wrong.push(format!("a `subject` on one line, of 1 to {OUTWARD_SUBJECT_MOST} characters"));
    }
    if !plain_ok(body, OUTWARD_BODY_MOST, true, true) {
        wrong.push(format!("a `body` of 1 to {OUTWARD_BODY_MOST} characters, with no control characters but line breaks and tabs"));
    }
    wrong
}

impl PartSpec {
    /// Whether it names any of a payment provider's request
    /// ([`SPEND_PROVIDER_FIELDS`]): a spend part only the hub raises.
    pub fn names_spend_provider(&self) -> bool {
        match self {
            PartSpec::Spend { approval_url, spend_request_id, integration_id, profile, profile_id, payment_method, expires_at, approval_status, next_action, .. } => {
                approval_url.is_some()
                    || spend_request_id.is_some()
                    || integration_id.is_some()
                    || profile.is_some()
                    || profile_id.is_some()
                    || payment_method.is_some()
                    || expires_at.is_some()
                    || approval_status.is_some()
                    || next_action.is_some()
            }
            _ => false,
        }
    }

    /// The hub's own field it names, if any: an outward draft's or a
    /// pre-flight's `outward_action_id` (the record stamps it on the yes),
    /// or a lease's vault lock and lease ([`SECRET_LEASE_HUB_FIELDS`]).
    /// A thread's, a view's or a member's ask naming one is refused.
    pub fn names_hub_only(&self) -> Option<&'static str> {
        match self {
            PartSpec::OutwardDraft { outward_action_id: Some(_), .. } | PartSpec::PreflightApproval { outward_action_id: Some(_), .. } => Some("outward_action_id"),
            PartSpec::SecretLease { vault_state, vault_unlocked_until, lease_id, lease_expires_at, lease_status, .. } => {
                let named = [vault_state.is_some(), vault_unlocked_until.is_some(), lease_id.is_some(), lease_expires_at.is_some(), lease_status.is_some()];
                named.iter().position(|n| *n).map(|at| SECRET_LEASE_HUB_FIELDS[at])
            }
            _ => None,
        }
    }

    /// Whether it holds what the hub alone fills in as it is raised: a
    /// `vault_unlock` part's `secret_kind`. Left out of the command as its
    /// caller sent it ([`crate::command::Command::as_sent`]).
    pub fn hub_filled(&self) -> bool {
        matches!(self, PartSpec::VaultUnlock { secret_kind: Some(_), .. })
    }

    /// Lets go of what [`PartSpec::hub_filled`] tells of.
    pub fn clear_hub_filled(&mut self) {
        if let PartSpec::VaultUnlock { secret_kind, .. } = self {
            *secret_kind = None;
        }
    }

    /// The outward action's `kind` a yes records, for a part that records
    /// one: an outward draft always (its own word, else its channel's), a
    /// pre-flight when it names one.
    pub fn outward_kind_on_yes(&self) -> Option<String> {
        match self {
            PartSpec::OutwardDraft { outward_kind, channel, .. } => Some(outward_kind.clone().unwrap_or_else(|| channel.as_str().to_owned())),
            PartSpec::PreflightApproval { outward_kind, .. } => outward_kind.clone(),
            _ => None,
        }
    }

    pub fn kind(&self) -> PartKind {
        match self {
            PartSpec::Choice { .. } => PartKind::Choice,
            PartSpec::Draft { .. } => PartKind::Draft,
            PartSpec::Approve { .. } => PartKind::Approve,
            PartSpec::SignOff { .. } => PartKind::SignOff,
            PartSpec::Text { .. } => PartKind::Text,
            PartSpec::Spend { .. } => PartKind::Spend,
            PartSpec::Private { .. } => PartKind::Private,
            PartSpec::Pick { .. } => PartKind::Pick,
            PartSpec::Change { .. } => PartKind::Change,
            PartSpec::Connect { .. } => PartKind::Connect,
            PartSpec::Page { .. } => PartKind::Page,
            PartSpec::File { .. } => PartKind::File,
            PartSpec::Secret { .. } => PartKind::Secret,
            PartSpec::Model { .. } => PartKind::Model,
            PartSpec::ComputerUse { .. } => PartKind::ComputerUse,
            PartSpec::OutwardDraft { .. } => PartKind::OutwardDraft,
            PartSpec::PreflightApproval { .. } => PartKind::PreflightApproval,
            PartSpec::SecretLease { .. } => PartKind::SecretLease,
            PartSpec::VaultUnlock { .. } => PartKind::VaultUnlock,
            PartSpec::CardSave { .. } => PartKind::CardSave,
        }
    }

    /// A part that acts does so on its own answer.
    pub fn acts(&self) -> bool {
        matches!(
            self,
            PartSpec::Draft { .. }
                | PartSpec::Approve { .. }
                | PartSpec::Spend { .. }
                | PartSpec::OutwardDraft { .. }
                | PartSpec::PreflightApproval { .. }
                | PartSpec::SecretLease { .. }
                | PartSpec::VaultUnlock { .. }
                | PartSpec::CardSave { .. }
        )
    }

    /// A part only the member answers, never Hive: what goes outside, money
    /// and secrets.
    pub fn members_alone(&self) -> bool {
        matches!(
            self,
            PartSpec::Draft { .. }
                | PartSpec::Spend { .. }
                | PartSpec::Secret { .. }
                | PartSpec::ComputerUse { .. }
                | PartSpec::OutwardDraft { .. }
                | PartSpec::PreflightApproval { .. }
                | PartSpec::SecretLease { .. }
                | PartSpec::VaultUnlock { .. }
                | PartSpec::CardSave { .. }
        )
    }

    /// A part that acts only on the member's own yes, whoever decides the
    /// ask's gate: what goes outside, what a pre-flight holds, what a vault
    /// lends or unlocks, and a card saved on file. Never a yes Hive or the
    /// owner's assistant gave for him. An approval, a channel draft and a
    /// spend act too, but his assistant may say yes to those.
    pub fn members_own_acting(&self) -> bool {
        matches!(self, PartSpec::OutwardDraft { .. } | PartSpec::PreflightApproval { .. } | PartSpec::SecretLease { .. } | PartSpec::VaultUnlock { .. } | PartSpec::CardSave { .. })
    }

    /// A custom plugin's approval (`integration.plugin_approve`): what it
    /// may do is read on its opened ask before the yes, never passed by a
    /// row's tick or a sweep. Adding one in test is not one: no agent can
    /// use it yet.
    pub fn approves_plugin(&self) -> bool {
        matches!(self, PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } if matches!(**command, crate::Command::IntegrationPluginApprove(_)))
    }

    /// What the part lacks, in the words of the refusal. Empty when it can
    /// be answered.
    pub fn missing(&self) -> Vec<String> {
        fn blank(text: &str) -> bool {
            text.trim().is_empty()
        }
        let mut missing = Vec::new();
        let mut need = |lacking: bool, what: &str| {
            if lacking {
                missing.push(what.to_owned());
            }
        };
        match self {
            PartSpec::Choice { options, .. } => {
                need(options.len() < 2, "at least two `options`");
                need(
                    options.iter().any(|o| blank(&o.id)),
                    "an `id` on every option",
                );
                need(
                    options.iter().any(|o| blank(&o.label)),
                    "a `label` on every option",
                );
                need(
                    options.iter().any(|o| blank(&o.consequence)),
                    "one line of `consequence` on every option",
                );
                let mut ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
                ids.sort_unstable();
                let before = ids.len();
                ids.dedup();
                need(
                    ids.len() != before,
                    "option ids that differ from each other",
                );
            }
            PartSpec::Draft {
                recipient,
                text,
                messages,
                ..
            } => {
                need(blank(recipient), "a `recipient`");
                need(blank(text), "the exact `text`");
                need(
                    messages.iter().any(|m| blank(m)),
                    "words in every one of its `messages`",
                );
                need(
                    !messages.is_empty() && messages.join(DRAFT_BETWEEN) != *text,
                    "`text` that is its `messages` joined by a blank line",
                );
                need(
                    messages.len() > DRAFT_MESSAGES_MOST,
                    "at most 12 `messages`",
                );
            }
            PartSpec::Approve {
                action,
                does,
                place,
                undo,
            } => {
                need(blank(action), "the `action`");
                need(blank(does), "what it `does`");
                need(blank(place), "`where` it acts");
                need(blank(undo), "how to `undo` it");
            }
            PartSpec::SignOff { what, proofs } => {
                need(blank(what), "`what` is being signed off");
                need(proofs.is_empty(), "the `proofs` it rests on");
                need(
                    proofs.iter().any(|p| blank(&p.what)),
                    "`what` each proof is",
                );
                need(
                    proofs.iter().any(|p| blank(&p.version)),
                    "the `version` of each proof",
                );
            }
            PartSpec::Text { question, multiline, initial, placeholder } => {
                need(blank(question), "the `question`");
                need(
                    initial.chars().count() > EDIT_TEXT_MOST,
                    &format!("an `initial` of at most {EDIT_TEXT_MOST} characters"),
                );
                need(
                    has_control(initial, *multiline),
                    if *multiline {
                        "an `initial` with no control characters but line breaks and tabs"
                    } else {
                        "an `initial` on one line, with no control characters (`multiline: true` for several)"
                    },
                );
                need(
                    placeholder.chars().count() > BRIEF_LINE_MOST,
                    &format!("a `placeholder` of at most {BRIEF_LINE_MOST} characters"),
                );
                need(has_control(placeholder, false), "a `placeholder` on one line, with no control characters");
            }
            PartSpec::Model { question, suggested, why, .. } => {
                need(blank(question), "the `question`: what the model is for");
                need(
                    question.chars().count() > BRIEF_LINE_MOST,
                    &format!("a `question` of at most {BRIEF_LINE_MOST} characters"),
                );
                need(has_control(question, false), "a `question` on one line, with no control characters");
                need(why.chars().count() > BRIEF_LINE_MOST, &format!("a `why` of at most {BRIEF_LINE_MOST} characters"));
                need(has_control(why, false), "a `why` on one line, with no control characters");
                if let Some(wrong) = suggested.as_ref().and_then(model_wrong) {
                    need(true, &format!("a `suggested` model with {wrong}"));
                }
            }
            PartSpec::Spend {
                vendor,
                item,
                amount,
                currency,
                how_often,
                approval_url,
                spend_request_id,
                integration_id,
                profile,
                profile_id,
                payment_method,
                approval_status,
                next_action,
                card,
                ..
            } => {
                need(blank(vendor), "the `vendor`");
                need(card.as_deref().is_some_and(|card| !secret_name_ok(card)), "a `card` that is a vaulted card's name");
                need(blank(item), "the `item`");
                need(
                    !matches!(amount, Some(a) if *a > 0),
                    "an `amount` in minor units, above zero",
                );
                need(!SpendLink::currency_ok(currency), "the `currency` as a code of 3 to 5 letters (`EUR`, `USDC`)");
                need(blank(how_often), "`how_often` it is charged");
                need(
                    approval_url.as_deref().is_some_and(|url| SpendLink::url(url).is_none()),
                    "an `approval_url` that is an `https` address",
                );
                need(
                    next_action.as_ref().and_then(|n| n.action_url.as_deref()).is_some_and(|url| SpendLink::url(url).is_none()),
                    "a `next_action.action_url` that is an `https` address",
                );
                need(
                    next_action.as_ref().is_some_and(|n| !SpendLink::word_ok(&n.kind, SPEND_WORD_MOST)),
                    "a `next_action.kind` of at most 64 plain characters",
                );
                need(
                    next_action.as_ref().and_then(|n| n.display_message.as_deref()).is_some_and(|m| !SpendLink::word_ok(m, SPEND_MESSAGE_MOST) || SpendLink::holds_card_number(m)),
                    "a `next_action.display_message` of at most 500 plain characters",
                );
                need(
                    next_action.as_ref().and_then(|n| n.resolution.as_deref()).is_some_and(|r| !SpendLink::id_ok(r)),
                    "a `next_action.resolution` of at most 128 letters, digits, `_` and `-`",
                );
                need(
                    spend_request_id.as_deref().is_some_and(|id| !SpendLink::id_ok(id)),
                    "a `spend_request_id` of at most 128 letters, digits, `_` and `-`",
                );
                need(
                    integration_id.as_deref().is_some_and(|id| !SpendLink::id_ok(id)),
                    "an `integration_id` of at most 128 letters, digits, `_` and `-`",
                );
                need(
                    approval_status.as_deref().is_some_and(|s| !SpendLink::id_ok(s)),
                    "an `approval_status` of at most 128 letters, digits, `_` and `-`",
                );
                need(
                    profile.as_deref().is_some_and(|p| !SpendLink::word_ok(p, SPEND_LABEL_MOST)),
                    "a `profile` of at most 120 plain characters",
                );
                need(
                    profile_id.as_deref().is_some_and(|p| !SpendLink::id_ok(p)),
                    "a `profile_id` of at most 128 letters, digits, `_` and `-`",
                );
                need(
                    payment_method.as_deref().is_some_and(|p| !SpendLink::label_ok(p)),
                    "a `payment_method` label of at most 120 plain characters, never a card's number",
                );
            }
            PartSpec::Private { what } => need(blank(what), "`what` value is wanted"),
            PartSpec::Secret { name, what, service, setup_url, env, secret_kind, label, fields, .. } => {
                need(label.as_deref().is_some_and(|label| !crate::vault::label_ok(label)), "a `label` of at most 80 characters on one line");
                need(!fields.is_empty() && *secret_kind != Some(crate::vault::SecretKind::Custom), "`fields` only with `secret_kind: custom`");
                if let Err(why) = crate::vault::check_fields(fields) {
                    need(true, &format!("`fields` as a form takes them: {why}"));
                }
                need(*secret_kind == Some(crate::vault::SecretKind::Custom) && fields.is_empty(), "the `fields` a `custom` secret asks for");
                need(
                    !secret_name_ok(name),
                    &format!("the `name` it is kept under: no spaces or line breaks, at most {SECRET_NAME_MOST} characters"),
                );
                need(
                    secret_name_reserved(name),
                    &format!("a `name` that does not begin {}: those are the hub's own", SECRET_RESERVED_PREFIXES.map(|p| format!("`{p}`")).join(", ")),
                );
                need(blank(what), "`what` the secret is and what it is for");
                need(what.chars().count() > SECRET_WHAT_MOST, &format!("a `what` of at most {SECRET_WHAT_MOST} characters"));
                need(service.chars().count() > SECRET_SERVICE_MOST, &format!("a `service` of at most {SECRET_SERVICE_MOST} characters"));
                need(
                    !setup_url.is_empty() && !setup_url_ok(setup_url),
                    &format!("a `setup_url` that is an `https://` address of at most {SECRET_URL_MOST} characters"),
                );
                need(!env.is_empty() && !env_name_ok(env), &format!("an `env` that is a variable's name (`GITHUB_TOKEN`), at most {SECRET_ENV_MOST} characters"));
            }
            PartSpec::ComputerUse { what, permissions, .. } => {
                need(blank(what), "`what` the agent means to do on the desktop");
                need(what.chars().count() > CUA_WHAT_MOST, &format!("a `what` of at most {CUA_WHAT_MOST} characters"));
                need(permissions.len() > CUA_PERMISSIONS_MOST, &format!("at most {CUA_PERMISSIONS_MOST} `permissions`"));
                need(
                    permissions.iter().any(|name| !crate::cua::permission::known(name.trim())),
                    &format!("each of `permissions` one computer use knows: {}", crate::cua::permission::ALL.join(", ")),
                );
            }
            PartSpec::OutwardDraft { to, subject, body, cc, from_label, integration_id, profile, attachments, event_meta, outward_kind, .. } => {
                for wrong in outward_draft_wrong(to, cc, subject, body) {
                    need(true, &wrong);
                }
                need(from_label.as_deref().is_some_and(|l| !plain_ok(l, LABEL_MOST, false, true)), &format!("a `from_label` on one line, of at most {LABEL_MOST} characters"));
                need(integration_id.as_deref().is_some_and(|id| !integration_id_ok(id)), "an `integration_id` of at most 128 letters, digits, `.`, `_` and `-`");
                need(profile.as_deref().is_some_and(|p| !plain_ok(p, PART_PROFILE_MOST, false, true)), &format!("a `profile` of at most {PART_PROFILE_MOST} plain characters"));
                need(attachments.len() > OUTWARD_ATTACHMENTS_MOST, &format!("at most {OUTWARD_ATTACHMENTS_MOST} `attachments`"));
                need(
                    attachments.iter().any(|a| {
                        !plain_ok(&a.name, LABEL_MOST, false, true)
                            || (a.deliverable.is_none() && a.attachment.is_none())
                            || a.media_type.as_deref().is_some_and(|m| !is_media_type(m))
                    }),
                    "each of `attachments` a `name` of one line and its `deliverable` or `attachment`, with a `media_type` that is one",
                );
                need(event_meta.len() > OUTWARD_EVENT_META_MOST || !facts_ok(event_meta), &format!("at most {OUTWARD_EVENT_META_MOST} `event_meta`, each a `label` and `value` on one line"));
                need(outward_kind.as_deref().is_some_and(|k| crate::outward::outward_kind(k).ok().as_deref() != Some(k)), "an `outward_kind` that is one lowercase word");
            }
            PartSpec::PreflightApproval { action, target, undo, integration_id, profile, facts, chips, deliverables, signers, line_items, totals, approve_label, decline_label, outward_kind, .. } => {
                need(!plain_ok(action, PREFLIGHT_ACTION_MOST, false, true), &format!("the `action` on one line, of at most {PREFLIGHT_ACTION_MOST} characters"));
                need(!plain_ok(target, PREFLIGHT_TARGET_MOST, false, true), &format!("the `target` it acts on, one line of at most {PREFLIGHT_TARGET_MOST} characters"));
                need(!plain_ok(undo, PREFLIGHT_UNDO_MOST, false, true), &format!("how to `undo` it, one line of at most {PREFLIGHT_UNDO_MOST} characters"));
                need(integration_id.as_deref().is_some_and(|id| !integration_id_ok(id)), "an `integration_id` of at most 128 letters, digits, `.`, `_` and `-`");
                need(profile.as_deref().is_some_and(|p| !plain_ok(p, PART_PROFILE_MOST, false, true)), &format!("a `profile` of at most {PART_PROFILE_MOST} plain characters"));
                need(facts.len() > PREFLIGHT_FACTS_MOST || !facts_ok(facts), &format!("at most {PREFLIGHT_FACTS_MOST} `facts`, each a `label` and `value` on one line"));
                need(
                    chips.len() > PREFLIGHT_CHIPS_MOST
                        || chips.iter().any(|c| !plain_ok(&c.label, PREFLIGHT_LABEL_MOST, false, true) || c.value.as_deref().is_some_and(|v| !plain_ok(v, PREFLIGHT_VALUE_MOST, false, true))),
                    &format!("at most {PREFLIGHT_CHIPS_MOST} `chips`, each a `label` on one line"),
                );
                need(
                    deliverables.len() > PREFLIGHT_DELIVERABLES_MOST
                        || deliverables.iter().any(|d| d.title.as_deref().is_some_and(|t| !plain_ok(t, LABEL_MOST, false, true)) || d.media_type.as_deref().is_some_and(|m| !is_media_type(m))),
                    &format!("at most {PREFLIGHT_DELIVERABLES_MOST} `deliverables`, each titled on one line"),
                );
                need(
                    signers.len() > PREFLIGHT_SIGNERS_MOST
                        || signers.iter().any(|s| {
                            !plain_ok(&s.name, LABEL_MOST, false, true)
                                || [&s.email, &s.role, &s.status].iter().any(|f| f.as_deref().is_some_and(|v| !plain_ok(v, OUTWARD_RECIPIENT_MOST, false, true)))
                        }),
                    &format!("at most {PREFLIGHT_SIGNERS_MOST} `signers`, each a `name` on one line"),
                );
                need(
                    line_items.len() > PREFLIGHT_LINE_ITEMS_MOST
                        || line_items.iter().any(|l| {
                            !plain_ok(&l.description, PREFLIGHT_VALUE_MOST, false, true)
                                || l.account.as_deref().is_some_and(|a| !plain_ok(a, PREFLIGHT_LABEL_MOST, false, true))
                                || l.quantity.is_some_and(|q| !q.is_finite() || q < 0.0)
                        }),
                    &format!("at most {PREFLIGHT_LINE_ITEMS_MOST} `line_items`, each a `description` on one line and a `quantity` of zero or more"),
                );
                need(totals.as_ref().is_some_and(|t| !SpendLink::currency_ok(&t.currency)), "`totals` with its `currency` as a code of 3 to 5 letters (`EUR`, `USDC`)");
                for (field, label) in [("approve_label", approve_label), ("decline_label", decline_label)] {
                    need(label.as_deref().is_some_and(|l| !plain_ok(l, PREFLIGHT_BUTTON_MOST, false, true)), &format!("a `{field}` of 1 to {PREFLIGHT_BUTTON_MOST} characters on one line"));
                }
                need(outward_kind.as_deref().is_some_and(|k| crate::outward::outward_kind(k).ok().as_deref() != Some(k)), "an `outward_kind` that is one lowercase word");
            }
            PartSpec::SecretLease { vault_integration, item_name, target_host, ttl_secs, why, vault_profile, item_ref, target_integration, env, lease_id, .. } => {
                need(!integration_id_ok(vault_integration), "the `vault_integration`: an integration's id");
                need(!plain_ok(item_name, LEASE_ITEM_NAME_MOST, false, true), &format!("the vault entry's `item_name`, one line of at most {LEASE_ITEM_NAME_MOST} characters"));
                need(target_host_checked(target_host).is_none(), &format!("the `target_host` it is used on: a host name, IPv4 or [IPv6] address with an optional `:port`, never a wildcard (`0.0.0.0`, `[::]`), at most {LEASE_TARGET_HOST_MOST} characters"));
                need(!(LEASE_TTL_LEAST..=LEASE_TTL_MOST).contains(ttl_secs), &format!("a `ttl_secs` of {LEASE_TTL_LEAST} to {LEASE_TTL_MOST}"));
                need(!plain_ok(why, LEASE_WHY_MOST, false, true), &format!("`why` it is needed, one line of at most {LEASE_WHY_MOST} characters"));
                need(vault_profile.as_deref().is_some_and(|p| !plain_ok(p, PART_PROFILE_MOST, false, true)), &format!("a `vault_profile` of at most {PART_PROFILE_MOST} plain characters"));
                need(item_ref.as_deref().is_some_and(|r| !plain_ok(r, LEASE_ITEM_REF_MOST, false, true)), &format!("an `item_ref` (the entry's id or path, never its value) of at most {LEASE_ITEM_REF_MOST} characters"));
                need(target_integration.as_deref().is_some_and(|id| !integration_id_ok(id)), "a `target_integration` that is an integration's id");
                // As the run it is lent to takes one: in capitals
                // (`integrations_exec::env_name_ok`), and none refused whatever
                // the integration's manifest says
                // (`integrations_exec::lease_env_never_taken`). Not all that a
                // run refuses: no manifest is read here, so the hub refuses a
                // target that takes no lease, and a variable the target's own
                // manifest keeps for its sign-in, before the record is asked
                // (`vault_lease::check_targets`). What one profile alone sets is
                // checked as its run is made.
                let named = |e: &str| e.len() <= SECRET_ENV_MOST && crate::integrations_exec::env_name_ok(e);
                need(
                    env.as_deref().is_some_and(|e| !named(e)),
                    &format!("an `env` that is a variable's name in capitals (`API_TOKEN`), at most {SECRET_ENV_MOST} characters"),
                );
                let target = target_integration.as_deref();
                need(
                    env.as_deref().is_some_and(|e| named(e) && crate::integrations_exec::lease_env_never_taken(target, e)),
                    match target {
                        Some(_) => "an `env` its `target_integration` may be given: one ending in KEY, TOKEN, SECRET, PASSWORD, PASSPHRASE or PAT, or `LEASED_VALUE`, never a setting, one it signs in with itself or one pill.dev sets (`PATH`, `PILL_…`)",
                        None => "an `env` a run may be given (`API_TOKEN`), never one a shell or loader reads, pill.dev sets, or that changes where traffic goes or what it trusts (`PATH`, `LD_PRELOAD`, `PILL_…`, `HTTPS_PROXY`, `SSL_CERT_FILE`)",
                    },
                );
                need(lease_id.as_deref().is_some_and(|id| !lease_id_ok(id)), "a `lease_id` that is a lease's (`slse_…`)");
            }
            PartSpec::VaultUnlock { secret, reason, target, .. } => {
                need(!secret_name_ok(secret.trim()), "the vault item's name as `secrets_list` says it (`secret`)");
                need(!plain_ok(reason, crate::vault::VAULT_UNLOCK_REASON_MOST, false, true), &format!("the `reason`, one line of at most {} characters", crate::vault::VAULT_UNLOCK_REASON_MOST));
                need(
                    target.as_deref().is_some_and(|t| !plain_ok(t, crate::vault::VAULT_UNLOCK_TARGET_MOST, false, true)),
                    &format!("a `target` of at most {} characters on one line", crate::vault::VAULT_UNLOCK_TARGET_MOST),
                );
            }
            PartSpec::CardSave { card, vendor, purpose, billing_terms } => {
                use crate::vault::{CARD_SAVE_PURPOSE_MOST, CARD_SAVE_TERMS_MOST, CARD_SAVE_VENDOR_MOST};
                need(!secret_name_ok(card.trim()), "the `card`: a vaulted card's name as `secrets_list` says it");
                need(!plain_ok(vendor, CARD_SAVE_VENDOR_MOST, false, true), &format!("the `vendor` that keeps it, one line of at most {CARD_SAVE_VENDOR_MOST} characters"));
                need(!plain_ok(purpose, CARD_SAVE_PURPOSE_MOST, false, true), &format!("the `purpose` it is kept for, one line of at most {CARD_SAVE_PURPOSE_MOST} characters"));
                // Blank is none said, and kept so.
                need(
                    billing_terms.as_deref().filter(|terms| !terms.trim().is_empty()).is_some_and(|terms| !plain_ok(terms, CARD_SAVE_TERMS_MOST, false, true)),
                    &format!("`billing_terms` of at most {CARD_SAVE_TERMS_MOST} characters on one line"),
                );
            }
            PartSpec::Pick { from, at_most, .. } => {
                need(from.is_empty(), "a list to pick `from`");
                need(from.iter().any(|f| blank(f)), "no blank entry in `from`");
                need(matches!(at_most, Some(0)), "`at_most` above zero");
            }
            PartSpec::Change { of, after, .. } => {
                need(of.is_none(), "what it is a change `of` (a rule or a role)");
                need(blank(after), "the text `after` the change");
                if let Some(ChangeOf::Outcome { title, .. }) = of {
                    need(blank(title), "the proposed outcome's `title`");
                }
            }
            PartSpec::Connect {
                connection,
                account,
                integration_id,
                integration_profile,
            } => {
                // A profile's sign-in is whole with its profile (and the
                // integration it is of): its account's words are optional.
                need(
                    connection.is_none() && account.as_deref().is_none_or(blank) && integration_profile.is_none(),
                    "the `connection`, the `account`, or the `integration_profile`",
                );
                need(
                    integration_profile.is_some() && integration_id.as_deref().is_none_or(blank),
                    "the `integration_id` the `integration_profile` is of",
                );
                need(
                    integration_profile.is_some() && connection.is_some(),
                    "one sign-in: an `integration_profile` or a `connection`, not both",
                );
            }
            PartSpec::Page { page } => need(page.is_none(), "the `page`"),
            PartSpec::File { question, accept, .. } => {
                need(blank(question), "the `question`");
                need(
                    accept.len() > FILE_ACCEPT_MOST,
                    &format!("at most {FILE_ACCEPT_MOST} entries in `accept`"),
                );
                need(
                    accept.iter().any(|a| !accept_entry_ok(a)),
                    &format!(
                        "each `accept` entry a type or an extension (`.pdf`, `image/*`) of at most {FILE_ACCEPT_LEN_MOST} characters, with no spaces or commas"
                    ),
                );
            }
        }
        missing
    }

    /// Whether `value` is an answer this part can take. `Err` says why not.
    ///
    /// Words answer any part: the person says in their own words what they
    /// want instead of picking what was offered, the asker reads them, and
    /// asks again if it still needs something. Words are never a yes: a part
    /// that acts does nothing on them.
    pub fn takes(&self, value: &AnswerValue) -> Result<(), String> {
        match (self, value) {
            (_, AnswerValue::Text { text }) if !text.trim().is_empty() => Ok(()),
            (_, AnswerValue::Text { .. }) => Err("an answer in words needs words in it".into()),
            (
                PartSpec::Choice {
                    options, several, ..
                },
                AnswerValue::Chosen { options: chosen },
            ) => {
                if chosen.is_empty() {
                    return Err("choose at least one option".into());
                }
                if !*several && chosen.len() > 1 {
                    return Err("this choice takes one answer".into());
                }
                for id in chosen {
                    if !options.iter().any(|o| &o.id == id) {
                        return Err(format!("`{id}` is not one of the options"));
                    }
                }
                Ok(())
            }
            (PartSpec::Pick { from, at_most, .. }, AnswerValue::Chosen { options: chosen }) => {
                if chosen.is_empty() {
                    return Err("pick at least one".into());
                }
                if let Some(most) = at_most {
                    if chosen.len() as u32 > *most {
                        return Err(format!("pick at most {most}"));
                    }
                }
                for name in chosen {
                    if !from.contains(name) {
                        return Err(format!("`{name}` is not in the list"));
                    }
                }
                Ok(())
            }
            (
                PartSpec::Draft { .. }
                | PartSpec::Approve { .. }
                | PartSpec::SignOff { .. }
                | PartSpec::Spend { .. }
                | PartSpec::Change { .. }
                | PartSpec::Page { .. }
                | PartSpec::ComputerUse { .. }
                | PartSpec::OutwardDraft { .. }
                | PartSpec::PreflightApproval { .. }
                | PartSpec::SecretLease { .. }
                | PartSpec::VaultUnlock { .. }
                | PartSpec::CardSave { .. },
                AnswerValue::Yes | AnswerValue::No,
            ) => Ok(()),
            (PartSpec::Approve { .. }, AnswerValue::Always { .. }) => Ok(()),
            // A sign-in the member dismissed ("Not now"): no, never signed in.
            (PartSpec::Connect { .. }, AnswerValue::No) => Ok(()),
            // A value pasted never reaches the record: the hub takes it out.
            (_, AnswerValue::Given { secret: Some(_), .. } | AnswerValue::Given { saved: Some(_), .. }) => Err(SECRET_GIVEN_HOW.into()),
            // Only a `secret` part's answer names where it was kept, or
            // for whose work (`kept_for`).
            (PartSpec::Private { .. } | PartSpec::Connect { .. }, AnswerValue::Given { kept: None, kept_for: None, .. }) => Ok(()),
            // Kept by the hub (`way_in`) under the name it fills in; never
            // said by the caller, and only of a `secret` part.
            (PartSpec::Secret { .. }, AnswerValue::Given { kept: Some(name), .. }) if secret_name_ok(name) && !secret_name_reserved(name) => Ok(()),
            (PartSpec::Secret { .. }, AnswerValue::Given { .. }) => {
                Err(SECRET_GIVEN_HOW.into())
            }
            (PartSpec::Model { allow_clear, .. }, AnswerValue::Model { model }) => match model {
                Some(model) => match model_wrong(model) {
                    Some(wrong) => Err(format!("pick a model: {wrong}")),
                    None => Ok(()),
                },
                None if *allow_clear => Ok(()),
                None => Err("pick a model: this part has no \"Use default\"".into()),
            },
            (PartSpec::File { several, .. }, AnswerValue::Files { files, .. }) => {
                if files.is_empty() {
                    return Err("upload at least one file".into());
                }
                if !*several && files.len() > 1 {
                    return Err("this upload takes one file".into());
                }
                if files.len() > FILE_PART_MOST {
                    return Err(format!("upload at most {FILE_PART_MOST} files"));
                }
                let mut seen = std::collections::BTreeSet::new();
                if !files.iter().all(|id| seen.insert(id)) {
                    return Err("duplicate file in upload".into());
                }
                Ok(())
            }
            (spec, _) => Err(format!(
                "{} `{}` part takes {}",
                if spec.kind().as_str().starts_with(['a', 'e', 'i', 'o', 'u']) {
                    "an"
                } else {
                    "a"
                },
                spec.kind().as_str(),
                match spec {
                    PartSpec::Choice { .. } | PartSpec::Pick { .. } =>
                        "`chosen` with a list of options, or `text` with words in it",
                    PartSpec::Text { .. } => "`text` with words in it",
                    PartSpec::Private { .. } => "`given`, or `text` with words in it",
                    PartSpec::Connect { .. } => "`given`, `no`, or `text` with words in it",
                    PartSpec::Secret { .. } =>
                        "its value through the member's own secret field, or `text` with words in it",
                    PartSpec::Approve { .. } =>
                        "`yes`, `no`, `always` with its limits, or `text` with words in it",
                    PartSpec::File { .. } =>
                        "`files` with uploaded attachment ids, or `text` with words in it",
                    PartSpec::Model { .. } =>
                        "`model` with a model picked, or `text` with words in it",
                    _ => "`yes`, `no`, or `text` with words in it",
                }
            )),
        }
    }
}

/// What a `secret` part is refused with when `given` reaches it without
/// the name the hub kept it under.
pub const SECRET_GIVEN_HOW: &str = "a `secret` part is answered by the member pasting its value in Inbox, which the hub keeps in its key store: never `given` by a caller, nor its value sent anywhere else";

/// An answer to one part. A private value is never here: `given` records
/// only that it was handed over. `text` answers any part in words.
///
/// For a `secret` part, `given` names the key the hub kept it under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnswerValue {
    Yes,
    No,
    /// Yes, and from now on without asking, within these limits: an approval only. The hub adds
    /// a standing approval for the ask's gate (a send: that recipient).
    ///
    /// Yes, and from now on without asking, within these limits. Only an
    /// approval takes it. The action goes ahead and, in the same step, the
    /// hub adds a standing approval for the ask's gate; for a send on a
    /// channel, for that recipient alone.
    Always {
        #[serde(default)]
        limits: Limits,
    },
    Chosen {
        options: Vec<String>,
    },
    Text {
        text: String,
    },
    Given {
        /// The name a `secret` part's value is kept under in the hub's key
        /// store: filled by the hub alone, never by the caller (`way_in`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        kept: Option<String>,
        /// A `secret` part's value, as the member pasted it in Needs you,
        /// on its way to the hub's key store and nowhere else: the hub
        /// takes it out before the record sees the answer. Never written
        /// (not serialized), in no schema (no tool sends it), and not shown
        /// by `Debug`. A member's alone.
        #[serde(default, skip_serializing)]
        #[schemars(skip)]
        secret: Option<crate::dictation::PastedKey>,
        /// A `secret` part answered with a secret the member keeps already,
        /// by its name: the hub checks it and names it in `kept`. Never
        /// written; a member's alone.
        #[serde(default, skip_serializing)]
        #[schemars(skip)]
        saved: Option<String>,
        /// Whether the hub kept the value under a name it held nothing
        /// under before (a new secret, not one picked or written over):
        /// filled by the hub alone, so a new secret a sealed compartment's
        /// thread asked for stays its own (`secrets.list`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[schemars(skip)]
        fresh: bool,
        /// How the hub kept it (`saved`, `replaced`, `used_saved`): filled
        /// by the hub alone, so every device and a reload say the same of
        /// the answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        how_kept: Option<HowKept>,
        /// A value pasted for a name a secret is kept under already writes
        /// over it only when the member says so (`replace`); else it is
        /// refused (`secret_exists`). Never written; a member's alone.
        #[serde(default, skip_serializing)]
        #[schemars(skip)]
        replace: bool,
        /// Whose work a `secret` part's answer lends the secret to: the
        /// project the ask was filed under (`ask.project`) as the hub
        /// checked it when the answer was given, or the workspace. Filled
        /// by the hub alone (`way_in`), so moving a still-open ask's item
        /// or thread later never widens what the answer lends
        /// (`kept_secret_answers`). An answer kept before it was written
        /// has none, and is read as its ask's project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        kept_for: Option<KeptFor>,
    },
    Files {
        files: Vec<AttachmentId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[schemars(skip)]
        stored: Vec<StoredFile>,
    },
    /// A `model` part's answer: the model picked, with its harness and
    /// effort; none for "Use default", where the part allows it.
    Model {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<crate::command::RoleModel>,
    },
}

/// Whose work a `secret` part's answer lends its secret to, pinned on the
/// answer by the hub (`Given::kept_for`): tagged, so the workspace said is
/// never mistaken for an answer kept before it was written, which says
/// nothing. A field it does not know fails it closed, never read as the
/// widest lending (`{"kind": "workspace", "project": …}` is refused).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum KeptFor {
    /// Work outside projects: the ask was filed under the workspace. A
    /// struct variant, though it holds nothing: serde reads an internally
    /// tagged unit variant past any field it is sent, `deny_unknown_fields`
    /// or not.
    Workspace {},
    /// This one project's work.
    Project { project: ProjectId },
}

impl KeptFor {
    /// The project an ask was filed under, or the workspace for none.
    pub fn of(project: Option<ProjectId>) -> KeptFor {
        match project {
            Some(project) => KeptFor::Project { project },
            None => KeptFor::Workspace {},
        }
    }

    /// Its project, or none for the workspace.
    pub fn project(&self) -> Option<&ProjectId> {
        match self {
            KeptFor::Workspace {} => None,
            KeptFor::Project { project } => Some(project),
        }
    }
}

/// What an ask keeps of a file an answer uploaded: only what a reader shows
/// (its id, name, type and size), never where the hub keeps it, its hash or
/// what the hub made of it. The asker is handed the hub's whole record of it
/// (`AskAnswer::kept_files`), which the ask never keeps.
///
/// An answer kept before held the whole [`crate::assistant::AttachmentMeta`]:
/// it still reads (unknown fields are dropped, never refused) and is written
/// back with these four alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredFile {
    pub id: AttachmentId,
    pub name: String,
    /// Its type, sniffed from its bytes.
    pub mime: String,
    pub size: u64,
}

impl From<&crate::assistant::AttachmentMeta> for StoredFile {
    fn from(meta: &crate::assistant::AttachmentMeta) -> StoredFile {
        StoredFile { id: meta.id.clone(), name: meta.name.clone(), mime: meta.mime.clone(), size: meta.size }
    }
}

/// Whether one `accept` entry of a `file` part reads as a type or an
/// extension: not blank, short, one word with no comma or control.
fn accept_entry_ok(entry: &str) -> bool {
    !entry.is_empty()
        && entry.chars().count() <= FILE_ACCEPT_LEN_MOST
        && !entry.chars().any(|c| c.is_whitespace() || c == ',' || c.is_control())
}

impl AnswerValue {
    /// The words, when the answer is in words.
    pub fn words(&self) -> Option<&str> {
        match self {
            AnswerValue::Text { text } => Some(text),
            _ => None,
        }
    }

    /// Whether it carries files as the hub kept them (`Files::stored`).
    pub fn has_stored(&self) -> bool {
        matches!(self, AnswerValue::Files { stored, .. } if !stored.is_empty())
    }

    /// Takes out what the hub kept of its files: the caller never says it.
    pub fn clear_stored(&mut self) {
        if let AnswerValue::Files { stored, .. } = self {
            stored.clear();
        }
    }

    /// `given`, as a caller sends it: nothing kept, nothing pasted.
    pub const GIVEN: AnswerValue = AnswerValue::Given { kept: None, secret: None, saved: None, fresh: false, how_kept: None, replace: false, kept_for: None };

    /// `given` for a `secret` part, as the hub fills it once the value is
    /// kept under `name`, a secret kept before (picked or written over).
    pub fn kept_as(name: impl Into<String>) -> AnswerValue {
        AnswerValue::Given { kept: Some(name.into()), secret: None, saved: None, fresh: false, how_kept: None, replace: false, kept_for: None }
    }

    /// `given` for a `secret` part, as the hub fills it once the value is
    /// kept under `name`, where nothing was kept before.
    pub fn kept_new(name: impl Into<String>) -> AnswerValue {
        AnswerValue::kept_how(name, HowKept::Saved)
    }

    /// `given` for a `secret` part, as the hub fills it once the value is
    /// kept under `name` as `how` says: new only when `saved`.
    pub fn kept_how(name: impl Into<String>, how: HowKept) -> AnswerValue {
        AnswerValue::Given { kept: Some(name.into()), secret: None, saved: None, fresh: how == HowKept::Saved, how_kept: Some(how), replace: false, kept_for: None }
    }

    /// [`AnswerValue::kept_how`], pinned to the work it lends the secret
    /// to (`Given::kept_for`): the project the ask was filed under as the
    /// hub checked it, or the workspace for none.
    pub fn kept_how_for(name: impl Into<String>, how: HowKept, filed: Option<ProjectId>) -> AnswerValue {
        AnswerValue::Given { kept: Some(name.into()), secret: None, saved: None, fresh: how == HowKept::Saved, how_kept: Some(how), replace: false, kept_for: Some(KeptFor::of(filed)) }
    }

    /// Whose work the hub pinned a `secret` part's answer to
    /// (`Given::kept_for`).
    pub fn kept_for(&self) -> Option<&KeptFor> {
        match self {
            AnswerValue::Given { kept_for, .. } => kept_for.as_ref(),
            _ => None,
        }
    }

    /// How the hub kept a `secret` part's answer (`Given::how_kept`).
    pub fn how_kept(&self) -> Option<HowKept> {
        match self {
            AnswerValue::Given { how_kept, .. } => *how_kept,
            _ => None,
        }
    }

    /// Whether the member said a value pasted writes over the secret kept
    /// under its name (`Given::replace`).
    pub fn replaces(&self) -> bool {
        matches!(self, AnswerValue::Given { replace: true, .. })
    }

    /// Whether the hub kept a new secret for it (`Given::fresh`).
    pub fn fresh(&self) -> bool {
        matches!(self, AnswerValue::Given { fresh: true, .. })
    }

    /// Whether it carries a secret on its way to the hub's key store: a
    /// value pasted, or a saved one named.
    pub fn carries_secret(&self) -> bool {
        matches!(self, AnswerValue::Given { secret, saved, .. } if secret.is_some() || saved.is_some())
    }

    /// Takes out the value pasted and the saved secret named: what only
    /// the hub's key store is given.
    pub fn take_secret(&mut self) -> (Option<crate::dictation::PastedKey>, Option<String>) {
        match self {
            AnswerValue::Given { secret, saved, replace, .. } => {
                *replace = false;
                (secret.take(), saved.take())
            }
            _ => (None, None),
        }
    }

    /// The name the hub kept a secret under (`Given::kept`).
    pub fn kept(&self) -> Option<&str> {
        match self {
            AnswerValue::Given { kept, .. } => kept.as_deref(),
            _ => None,
        }
    }

    /// Takes out the name a secret was kept under, whether it was new, and
    /// whose work it lends it to: the caller never says any of them.
    pub fn clear_kept(&mut self) {
        if let AnswerValue::Given { kept, fresh, how_kept, kept_for, .. } = self {
            *kept = None;
            *fresh = false;
            *how_kept = None;
            *kept_for = None;
        }
    }

    /// Whether it carries anything only the hub fills in (files kept, a
    /// secret's name, whether it was new, whose work it lends it to) or
    /// only the key store takes (a secret).
    pub fn hub_filled(&self) -> bool {
        self.has_stored() || self.kept().is_some() || self.kept_for().is_some() || self.fresh() || self.how_kept().is_some() || self.carries_secret() || self.replaces()
    }

    /// Takes out all that only the hub fills in, and any secret.
    pub fn clear_hub_filled(&mut self) {
        self.clear_stored();
        self.clear_kept();
        let _ = self.take_secret();
    }
}

/// Whether a `secret` part's `setup_url` is an `https://` address with a
/// host, short, and with no spaces or controls in it, nor a user before
/// its host (`https://github.com@evil.example/` goes to `evil.example`).
fn setup_url_ok(url: &str) -> bool {
    url.chars().count() <= SECRET_URL_MOST
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && url.get(..8).is_some_and(|head| head.eq_ignore_ascii_case("https://"))
        && url[8..].split(['/', '?', '#']).next().is_some_and(|authority| {
            let host = authority.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map_or(authority, |(host, _)| host);
            !authority.contains('@') && !host.is_empty()
        })
}

/// What a part is about, so that its answer can be tied to that state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartOn {
    /// The thing whose version the answer holds for.
    #[serde(default)]
    pub thing: Option<ThingId>,
    /// The last message from the recipient when the part was written.
    #[serde(default)]
    pub last_message: Option<String>,
}

/// The state an answer was given on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnsweredOn {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub last_message: Option<String>,
}

/// What an answer the owner's assistant thread gave for the member says it
/// came through ([`PartAnswer::through`]), whatever its turn said: never
/// the member's own word. The record stamps it; the hub reads it by this
/// one name, so the two never drift.
pub const ASSISTANT_THROUGH: &str = "assistant";

/// The part of an ask the hub raises before a thread uses files on a machine
/// that is not its own (`pill_hub::files`): the member's own to answer,
/// never Hive's nor his Assistant's, and a yes stands for one use alone.
pub const HOST_FILE_PART: &str = "host-file-use";

/// The approval that opens an ask the hub raises for a hosted MCP server's
/// elicitation (`pill_hub::remote_mcp_elicit`): the member's own to answer,
/// with every field after it, never Hive's nor his Assistant's, and a yes
/// stands for that one confirmation alone. A thread may name a part of its
/// own ask alike: only one the hub raised is an elicitation's.
pub const REMOTE_MCP_ELICIT_PART: &str = "approve";

/// How long the call that raised such an ask ([`HOST_FILE_PART`]) waits for
/// its answer, in milliseconds. The ask stays open after, but the thread
/// goes on without it.
pub const HOST_FILE_WAIT_MS: i64 = 20_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartAnswer {
    pub value: AnswerValue,
    /// Words given with the answer: why that option, and what to keep to.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The member who answered, or none when a Hive thread did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<MemberId>,
    /// The Hive thread that answered an ask a thread under it raised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hive: Option<ThreadId>,
    pub at: Millis,
    /// Through which client or channel: [`ASSISTANT_THROUGH`] when the
    /// owner's assistant thread gave it for the member.
    #[serde(default)]
    pub through: String,
    #[serde(default)]
    pub on: AnsweredOn,
    /// When the answer was used. An answer that has been used cannot be
    /// taken back, and a spend answer cannot be used again.
    #[serde(default)]
    pub used: Option<Millis>,
    /// A yes that could not be made as asked (what it was about changed
    /// since), and why, in plain words: filled by the record alone, so the
    /// asker is told it was not made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lapsed: Option<String>,
    /// Files attached to the note, by their ids, in the order given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What shows each of `note_files` (never where the hub keeps it), in
    /// their order: filled by the hub alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_stored: Vec<StoredFile>,
    /// Things in Pill attached to the note, as the asking thread may see
    /// them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_refs: Vec<crate::attach::Resolved>,
    /// Whose threads a yes to a `spend` lets pay with it, beside the one
    /// that asked: the project the ask and its asker were both in as it was
    /// given, or, as the workspace, none. Filled by the record alone, so
    /// moving a still-open ask's item or thread later never hands the yes to
    /// another project's. A yes from before it was written has none, and is
    /// its asker's alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub approved_for: Option<KeptFor>,
}

impl PartAnswer {
    /// Whether anything was attached to the note: files or references.
    pub fn note_attached(&self) -> bool {
        !self.note_files.is_empty() || !self.note_refs.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskedAgain {
    pub at: Millis,
    /// What changed since the answer.
    pub changed: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    /// Unique within the ask.
    pub id: String,
    pub spec: PartSpec,
    #[serde(default = "yes")]
    pub required: bool,
    /// The answer the asker recommended: an option's `id` for `choice`, one
    /// of `from` for `pick`, words for `text`, else `yes` or `no`.
    #[serde(default)]
    pub recommended: Option<String>,
    #[serde(default)]
    pub on: Option<PartOn>,
    #[serde(default)]
    pub answer: Option<PartAnswer>,
    /// Set when an answer could not be used because what it was given on
    /// had moved on.
    #[serde(default)]
    pub asked_again: Option<AskedAgain>,
    /// What the part shows to be reviewed (Asks v2 review blocks).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<crate::blocks::ReviewBlock>,
    /// Asked only while this holds of other parts' answers; none: always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<crate::when::When>,
    /// The revision an `ask.update` last rewrote it at: an answer made
    /// against an older one is refused (`AskAnswer::expect_rev`).
    #[serde(default, skip_serializing_if = "Revision::is_zero")]
    pub updated_rev: Revision,
    /// The member changed what it proposes in Inbox before answering
    /// (`ask.edit` with a `patch`): the asker is told so with the answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited_by_member: bool,
    /// The revision the member last edited it at in Inbox (an outward
    /// draft): an answer or edit made against an older one is refused, as
    /// against an asker's rewrite (`updated_rev`), which stays the asker's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_rev: Option<Revision>,
}

impl Part {
    /// The newest revision it was rewritten at, by its asker or edited by
    /// the member: what an `expect_rev` is held to.
    pub fn changed_rev(&self) -> Revision {
        self.updated_rev.max(self.edited_rev.unwrap_or(Revision::ZERO))
    }

    /// Whether its yes was acted on in its own step: an outward action
    /// recorded, or a secret lent. Such an answer is never cleared.
    pub fn acted_yes(&self) -> bool {
        self.answer.as_ref().is_some_and(|given| matches!(given.value, AnswerValue::Yes))
            && matches!(
                &self.spec,
                PartSpec::OutwardDraft { outward_action_id: Some(_), .. } | PartSpec::PreflightApproval { outward_action_id: Some(_), .. } | PartSpec::SecretLease { lease_id: Some(_), .. }
            )
    }
}

fn yes() -> bool {
    true
}

/// One draft merged into a `To send` ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MergedDraft {
    /// The part of the ask it is.
    pub part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    pub at: Millis,
    // The context its own ask was raised with, given back when it is split
    // out again. Empty in a merge made before it was kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub context: String,
    // Whether a thread raised it, not the member, the hub or a View for
    // the thread: split out again, it is still a thread's ask. False in a
    // merge made before it was kept, and not written then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_thread: bool,
}

/// The words that start an approval that deletes something.
pub const DELETING: [&str; 7] = [
    "delete", "remove", "erase", "wipe", "drop", "destroy", "purge",
];

/// The cloud sandbox a job asked of Hive brings its files back into
/// ([`Ask::for_hive_sandbox`]): its provider and its recorded workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HiveSandbox {
    pub provider: SandboxProviderId,
    pub workspace: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Withdrawn {
    pub by: Actor,
    pub at: Millis,
    #[serde(default)]
    pub note: String,
    /// The rule that answers it, when a rule withdrew it.
    #[serde(default)]
    pub rule: Option<RuleId>,
    /// Withdrawn by its own command (`ask.withdraw`): a member's is a
    /// dismissal. Unset when the record withdrew it as a side effect (its
    /// thread settled or removed, a rule, an edit, a lapse), and on every
    /// withdrawal recorded before this was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explicit: bool,
    /// Files attached to the note, by their ids, in the order given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_files: Vec<AttachmentId>,
    /// What shows each of `note_files` (never where the hub keeps it), in
    /// their order: filled by the hub alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_stored: Vec<StoredFile>,
    /// Things in Pill attached to the note, as the asking thread may see
    /// them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub note_refs: Vec<crate::attach::Resolved>,
}

impl Withdrawn {
    /// Whether anything was attached to the note: files or references.
    pub fn note_attached(&self) -> bool {
        !self.note_files.is_empty() || !self.note_refs.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Ask {
    pub id: AskId,
    #[serde(default)]
    pub item: Option<ItemId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// The member it is for, who alone answers it. Empty means any member.
    #[serde(default)]
    pub to: Option<MemberId>,
    /// Only a Hive thread asks the member. An ask a thread under it raised
    /// goes to that Hive thread instead, which answers it (or any other Hive
    /// thread of its project may) or raises its own; the member does not
    /// see it. Emptied when a Hive thread that may answer it passes it on
    /// to the member (`ask.escalate`), or when the hub does because its
    /// Hive thread was archived or removed and no other may take it; else
    /// moved to another Hive thread of its project (`ask.rerouted`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_hive: Option<ThreadId>,
    /// For a job asked of Hive (`for_hive`) whose files it brings back were
    /// Hive's to decide because they land in the workspace of the cloud
    /// sandbox the asking thread's turn ran in: that provider and that
    /// workspace, as the record trusted them when the ask was raised. The
    /// turn may end before Hive answers; Hive's yes is honored on them only
    /// while the thread still runs in a sandbox of that provider, at no
    /// node, place or folder of its own (`setting::hive_may_start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_hive_sandbox: Option<HiveSandbox>,
    /// For an ask a thread raised that is the member's (named in `to`, a
    /// gate the member decides, a draft, a spend, a secret, a setting, a
    /// reader's leave to act, or a job no Hive may decide): the live Hive
    /// thread that started the asker, found up its starters. That Hive
    /// thread is never told of the ask and never answers it. None for an
    /// asker no Hive thread started (a worker the hub dispatched), for an
    /// ask about another project's item, and for an asker across a sealed
    /// wall from its project's Hive. For one passed on with `ask.escalate`,
    /// the Hive thread that passed it on. None for one the hub left to the
    /// member once its Hive thread was archived or removed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<ThreadId>,
    pub title: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// The asking thread waits on the answer. It also bears on
    /// the item it is about, where that item's project's work sees the ask:
    /// while open, it holds the item back from being placed, offered or
    /// started, gated or not; answered with no yes, or withdrawn, the hub
    /// leaves the item to Hive to place (`auto_dispatch` off).
    #[serde(default)]
    pub blocking: bool,
    /// The gate it is for.
    #[serde(default)]
    pub gate: Option<String>,
    /// All gates when an ask is for more than one gate (the first is also in `gate`).
    /// Empty for zero- or single-gate asks so older rows and clients stay byte-identical.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<String>,
    pub state: AskState,
    pub parts: Vec<Part>,
    /// The asker says the parts go together: none acts until all required
    /// parts are answered.
    #[serde(default)]
    pub together: bool,
    pub raised: Stamp,
    #[serde(default)]
    pub withdrawn: Option<Withdrawn>,
    /// Held while its project is paused or stopped: still open, asked of
    /// nobody until the project resumes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Millis>,
    /// When this ask last reached the member's Inbox: `raised.at` when
    /// raised straight to the member; None when raised to Hive (`for_hive`)
    /// or held on raise, until it reaches them. Moved to the hub's now when
    /// Hive passes it on (`ask.escalate`), when the hub leaves a stranded or
    /// unseen `for_hive` ask to the member, when its project resumes
    /// (`release_asks`), when a draft merges into it, and when it opens
    /// again after it was answered. Kept by the hub; Inbox orders newest
    /// first by it, falling back to `raised.at` then `created_rev` (a row an
    /// older hub wrote has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surfaced_at: Option<Millis>,
    /// The record revision when this ask last reached the member's Inbox
    /// (`mark_surfaced`), paired with `surfaced_at`. Kept in revision space so
    /// Inbox's seen mark (`member.seen`) treats an escalated, released,
    /// merged-into, or reopened ask as unread even if it was raised before the
    /// member's last look. None until it first reaches the member (raised to
    /// Hive, or held on raise); kept while it is held later, and moved again
    /// when it is released. None on rows an older hub wrote (which fall back
    /// to `created_rev`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surfaced_rev: Option<Revision>,
    /// The items this ask's answer closed.
    #[serde(default)]
    pub proved: Vec<ItemId>,
    /// The turn of the asking thread it was raised in. A turn cut short by
    /// a crash withdraws the asks raised in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// The project it is in: its item's, also when a thread of another
    /// project asks it; else its thread's. Kept by the hub, so a client can
    /// place it without the thread or the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// How many open items wait behind the item it is about, directly or
    /// through others. Kept by the hub, for display and the record's own
    /// `derive::needs` order. Inbox puts an ask with any (`behind > 0`) in
    /// Blocking, above Non-blocking, but never ranks by the count: within
    /// each group it orders newest first by `surfaced_at` (falling back to
    /// `raised.at`, then `created_rev`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub behind: u32,
    /// What it gives to read before it is answered.
    #[serde(default, skip_serializing_if = "Brief::is_empty")]
    pub brief: Brief,
    /// Drafts to the same person merged into this one, a line each: the
    /// part it is, and the thread and item it came from. Empty unless two
    /// or more were merged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merged: Vec<MergedDraft>,
    /// The one message the merged drafts are sent as, written by Hive or
    /// edited by the member. Empty: each draft's own text, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combined: Option<String>,
    /// Where it came from: the harness's own request, or pill's ask.
    #[serde(default, skip_serializing_if = "is_pill")]
    pub from: AskFrom,
    /// Legacy: the channel conversation an earlier hub asked it in. Never
    /// set on a new ask (an agent tells the owner on a channel itself); an
    /// old row keeps it, and is in Needs you and answered like any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_channel: Option<crate::ReplyOn>,
    /// Legacy: its prompt as an earlier hub delivered it on that channel.
    /// Never set on a new ask; read only so an old row still loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_prompt: Option<ChannelPrompt>,
    /// What the ask shows to be reviewed, above its parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<crate::blocks::ReviewBlock>,
    /// How the asker changed it while it was open (`ask.update`), and why
    /// Hive (`ask.escalate`) or the hub (its Hive thread gone) passed it on
    /// to the member, oldest first: at most [`ASK_UPDATES_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub updates: Vec<AskUpdateNote>,
    /// The ids of parts an update took out: never given to a part again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired_parts: Vec<String>,
    /// Raised by the record for a gate or a command that checks its own
    /// (`raise_checked`): its asker never rewrites it (`ask.update`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub record_raised: bool,
    /// Where an `always` answer's standing approval would hold, as the
    /// record would make it now: the workspace, one project, or refused
    /// (the asking thread reaches across a sealed compartment's wall, or is
    /// gone). None for an ask that names no gate, and on a row an older hub
    /// wrote until the hub keeps it again (a client then reads the ask's
    /// `project`, as before). Kept by the hub, so a client says what Always
    /// grants, and offers it only where it may.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_scope: Option<AlwaysScope>,
    /// The routine whose run raised it (invariant 9): the asking thread was
    /// a routine's, begun on a routine's turn, or on (or steered into) one
    /// when it asked. Kept through a merge, a split and Hive passing it on,
    /// so a job its yes starts later, as the member or as Hive, stays that
    /// run's doing (`Job::from_routine`). None for a person's ask, and on a
    /// row an older hub wrote (the record then reads the ask's history).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// The revision of its own last write, kept while the record has only
    /// recounted what waits behind it since (`behind`): a thread is told
    /// this as the row's revision (and the project's check-in reads it as
    /// when the row was last touched, [`Self::own_revision`]), so another
    /// wall's waiters coming and going never move it. Internal: stripped
    /// from `record.rows`, `items.closed` and command answers; carried only
    /// in the stored body and the member's own sync feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub own_rev: Option<Revision>,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    /// How many deliverables the ask pins (raised with it, or
    /// `deliverable.pin`), as the
    /// record last wrote them. Kept by the hub, so an open client knows
    /// at once that files are coming and draws their place while it reads
    /// them (`deliverables.pins`). Always written, zero too: a client
    /// tells a known zero (nothing drawn) from a row an older hub wrote,
    /// which has none (unknown until the pins are read).
    #[serde(default)]
    pub pinned_deliverables_count: u32,
    /// The revision of the ask's last pin (`deliverable.pin`), unpinning
    /// included: a client reads the pins again when it moves. Zero (and
    /// omitted) until the ask is first pinned. Never read by `expect_rev`,
    /// which goes by each part's own `updated_rev`.
    #[serde(default, skip_serializing_if = "Revision::is_zero")]
    pub pins_rev: Revision,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// Where an `always` answer's standing approval holds, kept on its ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlwaysScope {
    /// Anywhere in the workspace.
    Workspace,
    /// In this one project.
    Project { project: ProjectId },
    /// Nowhere: `always` is refused here; answer `yes` instead.
    Refused,
}

/// How many times one ask is updated, at most: each is kept.
pub const ASK_UPDATES_MOST: usize = 64;

/// One change the asker made to an open ask (`ask.update`), or a pass-on
/// to the member by a Hive thread (`ask.escalate`) or the hub (its Hive
/// thread archived or removed): who, when, why, and what changed, a line
/// each ("Added part p3", "Passed on to the member").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AskUpdateNote {
    pub at: Millis,
    pub by: Actor,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary: Vec<String>,
}

/// What a contact's conversation's harness is told when it asks leave to
/// act (or asks in a group): a contact never gives the owner's leave, and
/// nothing of it goes to Needs you. The hub reads it to tell no one else.
pub const CONTACT_LEAVE_REFUSED: &str = "a contact's conversation gives no leave to act";

fn is_pill(from: &AskFrom) -> bool {
    *from == AskFrom::Pill
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Legacy: an ask's prompt as an earlier hub sent it on its channel
/// (`Ask::channel_prompt`). Kept only so old rows load.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelPrompt {
    /// The part it asks.
    pub part: String,
    /// Its send key: `channel-ask:{ask}:{part}`, then `:r{n}` asked again.
    pub key: String,
    /// When it was delivered.
    pub at: Millis,
    /// The provider's ids of what went: a reply naming one answers it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// Something else was sent to that conversation since: a bare reply
    /// there no longer answers it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub superseded: bool,
    /// Superseded, and a reply came that was not for it: it is asked again
    /// once the thread's turn ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reprompt_needed: bool,
    /// How many times it was asked again.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub reprompts: u8,
    /// The thread the reply not for it went to: it was asked again once
    /// that thread's turn was over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_for: Option<ThreadId>,
    /// When the first reply not for it came, since it was delivered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reprompt_since: Option<Millis>,
}

fn is_zero_u8(n: &u8) -> bool {
    *n == 0
}

/// The most times one ask's part is asked again on its channel.
pub const REPROMPTS_MOST: u8 = 3;

/// The send key of an ask's part asked on its channel: the first time,
/// then each time again (`n` of [`REPROMPTS_MOST`]).
pub fn channel_prompt_key(ask: &AskId, part: &str, again: u8) -> String {
    match again {
        0 => format!("channel-ask:{ask}:{part}"),
        n => format!("channel-ask:{ask}:{part}:r{n}"),
    }
}

/// An ask's prompt send key read back: the ask, the part, and how many
/// times again. None for any other send.
pub fn parse_channel_prompt_key(key: &str) -> Option<(AskId, String, u8)> {
    let rest = key.strip_prefix("channel-ask:")?;
    let mut bits = rest.split(':');
    let ask = AskId::parse(bits.next()?).ok()?;
    let part = bits.next().filter(|part| !part.is_empty())?.to_owned();
    let again = match bits.next() {
        None => 0,
        Some(n) => n.strip_prefix('r')?.parse::<u8>().ok().filter(|n| (1..=REPROMPTS_MOST).contains(n))?,
    };
    bits.next().is_none().then_some((ask, part, again))
}

/// `gate`, then each of `gates` not named yet, in order.
pub(crate) fn each_gate<'a>(gate: Option<&'a str>, gates: &'a [String]) -> Vec<&'a str> {
    let mut each: Vec<&str> = Vec::new();
    for gate in gate.into_iter().chain(gates.iter().map(String::as_str)) {
        if !each.contains(&gate) {
            each.push(gate);
        }
    }
    each
}

impl Ask {
    /// The thread it is asked for: the one it stands in, else the one that
    /// raised it.
    pub fn asked_by(&self) -> Option<&ThreadId> {
        self.thread.as_ref().or(match &self.raised.by {
            Actor::Thread { thread } => Some(thread),
            _ => None,
        })
    }

    /// Every gate it is for, each once, in order: none, the one in `gate`,
    /// or all of `gates`. Whatever judges an ask by its gate reads this,
    /// never `gate` alone, which names only the first of several.
    pub fn all_gates(&self) -> Vec<&str> {
        each_gate(self.gate.as_deref(), &self.gates)
    }

    /// Whether it is for any gate.
    pub fn has_gate(&self) -> bool {
        self.gate.is_some() || !self.gates.is_empty()
    }

    /// Whether `gate` is one it is for.
    pub fn names_gate(&self, gate: &str) -> bool {
        self.all_gates().contains(&gate)
    }

    /// Whether it is for a gate other than `gate`, beside it or instead.
    pub fn has_other_gate(&self, gate: &str) -> bool {
        self.all_gates().iter().any(|named| *named != gate)
    }

    /// When it last reached the member's Inbox, else when it was raised:
    /// the time Inbox orders it by.
    pub fn surfaced_at_or_raised(&self) -> Millis {
        self.surfaced_at.unwrap_or(self.raised.at)
    }

    /// Whether it is a payment provider's request the hub raised (a spend
    /// part naming the provider's request, [`PartSpec::names_spend_provider`]):
    /// the provider's status settles it (`hub.ask_spend_status`). One a
    /// thread raised never is.
    pub fn provider_spend(&self) -> bool {
        matches!(self.raised.by, Actor::Hub) && self.parts.iter().any(|p| p.spec.names_spend_provider())
    }

    /// The revision of its own last write: its `rev`, or the one it had
    /// before the record only recounted what waits behind it (`own_rev`).
    /// What a thread is told as its revision, and what "untouched since"
    /// reads by: a waiter across a wall coming or going never moves it.
    pub fn own_revision(&self) -> Revision {
        self.own_rev.unwrap_or(self.rev)
    }

    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }

    /// Which of its parts are asked now, in order: each one whose `when`
    /// holds of the answers to the parts that are asked (`active_parts`).
    pub fn active(&self) -> Vec<bool> {
        let parts: Vec<_> = self.parts.iter().map(|p| (p.id.as_str(), p.when.as_ref(), p.answer.as_ref().map(|a| &a.value))).collect();
        crate::when::active_parts(&parts)
    }

    /// Whether this part is asked now.
    pub fn part_is_active(&self, id: &str) -> bool {
        self.parts.iter().position(|p| p.id == id).is_some_and(|i| self.active()[i])
    }

    /// The parts asked now, in order.
    pub fn active_parts(&self) -> Vec<&Part> {
        self.parts.iter().zip(self.active()).filter(|(_, on)| *on).map(|(p, _)| p).collect()
    }

    /// The part to take up next when they are taken one at a time: the
    /// first unanswered required one asked now, else the first unanswered
    /// one asked now.
    pub fn next_part(&self) -> Option<&Part> {
        let asked = self.active_parts();
        asked.iter().find(|p| p.answer.is_none() && p.required).or_else(|| asked.iter().find(|p| p.answer.is_none())).copied()
    }

    /// A `To send` ask: every part is a draft that goes outside.
    pub fn to_send(&self) -> bool {
        !self.parts.is_empty()
            && self
                .parts
                .iter()
                .all(|p| matches!(p.spec, PartSpec::Draft { .. }))
    }

    /// What "Take all" never takes: a draft that goes outside, an ask for
    /// the `outside` or `irreversible` gate (among others or alone), an approval that deletes
    /// something, or computer use to set up on a machine (answered by
    /// itself once the machine is ready). The member answers each of these
    /// himself. A custom plugin's approval is held back too, but apart
    /// ([`PartSpec::approves_plugin`]): a tick's batch of it is refused,
    /// not left.
    pub fn outside_or_deleting(&self) -> bool {
        self.all_gates().iter().any(|gate| matches!(*gate, "outside" | "irreversible"))
            || self.parts.iter().any(|p| match &p.spec {
                PartSpec::Draft { .. } | PartSpec::ComputerUse { .. } => true,
                spec if spec.members_own_acting() => true,
                PartSpec::Approve { action, .. } => action
                    .split_whitespace()
                    .next()
                    .is_some_and(|word| DELETING.contains(&word.to_lowercase().as_str())),
                _ => false,
            })
    }

    /// Answered when every required part asked now is.
    pub fn all_required_answered(&self) -> bool {
        self.active_parts()
            .iter()
            .filter(|p| p.required)
            .all(|p| p.answer.is_some())
    }
}

/// A part as it is written when an ask is raised.
///
/// Its kind's fields (`kind`, `question`, `options`...) sit on the part
/// itself, beside `id` and `required`. A part as an ask's row reads it
/// (`record_rows`) nests them in `spec`; that shape is taken too, so a part
/// copied from a row raises as it reads (B114). Both at once is refused,
/// naming the field outside `spec`: which one was meant is not guessed.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct NewPart {
    /// Unique within the ask. Left out, the parts are numbered `p1`, `p2`…
    #[serde(default)]
    pub id: Option<String>,
    #[serde(flatten)]
    pub spec: PartSpec,
    #[serde(default = "yes")]
    pub required: bool,
    /// An option's `id` for `choice`, one of `from` for `pick`, your words
    /// for `text`, else `yes` or `no` (as for `approve`). `private` and
    /// `connect` take none, nor do `file` and `secret`.
    #[serde(default)]
    pub recommended: Option<String>,
    #[serde(default)]
    pub on: Option<PartOn>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<crate::blocks::ReviewBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<crate::when::When>,
}

/// Every field a part's kind may have, beside `kind`: what is refused
/// outside `spec` when a part nests its kind in `spec` (B114).
const PART_SPEC_FIELDS: &[&str] = &[
    "question", "options", "several", "recipient", "text", "quoted", "then", "messages", "action", "does", "where", "undo", "what", "proofs",
    "multiline", "vendor", "item", "amount", "currency", "how_often", "from", "at_most", "of", "before", "after", "connection", "account", "page",
    "accept", "name", "service", "setup_url", "env", "scope", "initial", "placeholder", "suggested", "why", "allow_clear", "node", "permissions",
    "approval_url", "spend_request_id", "integration_id", "profile", "profile_id", "payment_method", "expires_at", "approval_status", "next_action",
    "integration_profile", "card", "secret_kind", "label", "fields", "to", "subject", "body", "channel", "cc", "from_label", "attachments",
    "event_meta", "outward_kind", "outward_action_id", "target", "category", "facts", "chips", "deliverables", "signers", "line_items", "totals",
    "approve_label", "decline_label", "vault_integration", "item_name", "target_host", "ttl_secs", "vault_profile_id", "vault_profile", "item_ref",
    "target_integration", "vault_state", "vault_unlocked_until", "lease_id", "lease_expires_at", "lease_status",
    "secret", "reason", "purpose", "billing_terms",
];

/// The fields that sit on the part itself, beside `spec`: refused inside
/// `spec`, where they would be dropped unread (B114).
const PART_WRAPPER_FIELDS: &[&str] = &["id", "required", "recommended", "on", "blocks", "when"];

/// A part as it is sent: its kind flat on it, or nested in `spec` as an
/// ask's row reads it.
///
/// Its `flatten` reads it as a map, whose refusal would name the wire
/// type: `expecting` names the part as the caller knows it.
#[derive(Deserialize)]
#[serde(expecting = "struct NewPart")]
struct NewPartWire {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    spec: Option<Value>,
    #[serde(default = "yes")]
    required: bool,
    #[serde(default)]
    recommended: Option<String>,
    #[serde(default)]
    on: Option<PartOn>,
    #[serde(default)]
    blocks: Vec<crate::blocks::ReviewBlock>,
    #[serde(default)]
    when: Option<crate::when::When>,
    /// The kind's fields, when they are flat on the part.
    #[serde(flatten)]
    flat: serde_json::Map<String, Value>,
}

impl<'de> Deserialize<'de> for NewPart {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let wire = NewPartWire::deserialize(deserializer)?;
        let spec = match wire.spec {
            None | Some(Value::Null) => PartSpec::deserialize(Value::Object(wire.flat)).map_err(D::Error::custom)?,
            Some(nested) => {
                if let Some(outside) = wire.flat.keys().find(|key| *key == "kind" || PART_SPEC_FIELDS.contains(&key.as_str())) {
                    return Err(D::Error::custom(format!(
                        "`{outside}` is outside `spec`: put the part's `kind` and its fields either flat on the part or all inside `spec`, not both"
                    )));
                }
                if let Some(inside) = nested.as_object().and_then(|spec| spec.keys().find(|key| PART_WRAPPER_FIELDS.contains(&key.as_str()))) {
                    return Err(D::Error::custom(format!("`{inside}` belongs on the part, outside `spec`")));
                }
                PartSpec::deserialize(nested).map_err(|err| D::Error::custom(format!("spec: {err}")))?
            }
        };
        Ok(NewPart { id: wire.id, spec, required: wire.required, recommended: wire.recommended, on: wire.on, blocks: wire.blocks, when: wire.when })
    }
}

/// Why a part was refused when its ask was raised.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PartRefusal {
    /// Which part, counted from one.
    pub part: usize,
    pub kind: PartKind,
    pub missing: Vec<String>,
    /// A correct part of the same kind.
    pub example: Value,
}

/// The most characters a `text` part's `recommended` holds.
pub const RECOMMENDED_MOST: usize = BRIEF_LINE_MOST;

/// Checks the parts of an ask as it is raised. Returns one refusal for each
/// part that lacks something its kind needs.
pub fn check_parts(parts: &[NewPart]) -> Vec<PartRefusal> {
    let mut refusals = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let mut missing = part.spec.missing();
        if let Some(recommended) = &part.recommended {
            let (known, wanted) = match &part.spec {
                PartSpec::Choice { options, .. } => (
                    options.iter().any(|o| &o.id == recommended),
                    "a `recommended` that is the `id` of one of the `options`".to_owned(),
                ),
                PartSpec::Pick { from, .. } => (
                    from.contains(recommended),
                    "a `recommended` that is one of `from`".to_owned(),
                ),
                PartSpec::Text { initial, .. } if !initial.is_empty() => {
                    (false, "no `recommended` beside `initial`: the field starts with `initial`, so give one or the other".to_owned())
                }
                PartSpec::Text { .. } if recommended.trim().is_empty() => {
                    (false, "a `recommended` in words".to_owned())
                }
                // Shown whole as the row's label in Needs you.
                PartSpec::Text { .. } => (
                    recommended.chars().count() <= RECOMMENDED_MOST,
                    format!("a `recommended` of at most {RECOMMENDED_MOST} characters"),
                ),
                PartSpec::Private { .. } | PartSpec::Connect { .. } | PartSpec::File { .. } | PartSpec::Secret { .. } | PartSpec::ComputerUse { .. } | PartSpec::SecretLease { .. } | PartSpec::VaultUnlock { .. } | PartSpec::CardSave { .. } => {
                    (false, "no `recommended`".to_owned())
                }
                PartSpec::Model { .. } => {
                    (false, "no `recommended`: a model you suggest goes in `suggested` ({model, harness?, effort?})".to_owned())
                }
                _ => (
                    recommended == "yes" || recommended == "no",
                    "a `recommended` of `yes` or `no`".to_owned(),
                ),
            };
            if !known {
                missing.push(wanted);
            }
        }
        if !missing.is_empty() {
            let kind = part.spec.kind();
            refusals.push(PartRefusal {
                part: index + 1,
                kind,
                missing,
                example: kind.example(),
            });
        }
    }
    refusals
}

// ------------------------------------------------- ask_raise's tool schema

// `ask_raise` is in every tier's core list, so its tool says a part flat
// and small: one object, `kind` and the fields of its kind side by side,
// with every list or object field typed so a call that sends one as a JSON
// string is still read (B104, `tool_args::coerced`). Each kind's whole
// schema is in `reply_formats` (`ask_parts_format`). Nothing here changes
// what the record reads: `NewPart` and `Brief` read as before, and no
// schema here says `additionalProperties: false`, so the fields left
// unsaid (`quoted`, `then`, `multiline`, `at_most`, `before`, `account`…)
// are still taken.

/// The kinds whose needs `ask_raise`'s `kind` field says; the others'
/// are said in `parts`' own description.
const KINDS_SAID_ON_KIND: [PartKind; 8] =
    [PartKind::Choice, PartKind::Approve, PartKind::Text, PartKind::File, PartKind::Model, PartKind::Spend, PartKind::Pick, PartKind::Change];

/// The kinds whose needs only `reply_formats`' `ask_parts` says: named in
/// `kind`'s list alone, as `ask_raise` is held to 4 KiB as sent and each
/// description to 160 characters. Raised mostly by integrations' own
/// flows; a thread raising one reads `ask_parts` first.
pub(crate) const KINDS_SAID_IN_ASK_PARTS: [PartKind; 5] = [PartKind::OutwardDraft, PartKind::PreflightApproval, PartKind::SecretLease, PartKind::VaultUnlock, PartKind::CardSave];

/// What a `spend` part is said to take: what it is refused without, and
/// `card`, which nothing refuses it without but `secret_card_fill`, once
/// the member has approved it: a part that left it out is asked twice.
const SPEND_SAID: &[&str] = &["vendor", "item", "amount", "currency", "how_often", "card?"];

/// What a `connect` part needs: its `connection` or its `account`.
const CONNECT_NEEDS: &[&str] = &["connection|account"];

/// The words fields a part's tool schema names (each a string): every
/// field a kind is refused without but its lists and `of`, and `after`.
// A `secret` part's `service`, `setup_url` and `env`, and a `computer_use`
// part's `node`, are left to `ask_parts`: `ask_raise` is held to 4 KiB as
// sent, and they are taken all the same.
const PART_WORDS: &[&str] =
    &["question", "recipient", "text", "action", "does", "where", "undo", "what", "vendor", "item", "currency", "how_often", "after", "page", "name"];

/// The fields said of a kind in `ask_raise`'s tool.
fn said_flat(kind: PartKind) -> &'static [&'static str] {
    match kind {
        PartKind::Connect => CONNECT_NEEDS,
        PartKind::Spend => SPEND_SAID,
        _ => kind.required_fields(),
    }
}

/// What each of `kinds` is refused without, as `choice(options)`; kinds
/// that need the same fields are said together (`text|file(question)`). A
/// `spend`'s optional `card` is said too ([`SPEND_SAID`]).
fn needs_of(kinds: &[PartKind]) -> String {
    let mut said: Vec<(Vec<&str>, &[&str])> = Vec::new();
    for kind in kinds {
        let fields = said_flat(*kind);
        match said.iter_mut().find(|(_, same)| *same == fields) {
            Some((names, _)) => names.push(kind.as_str()),
            None => said.push((vec![kind.as_str()], fields)),
        }
    }
    said.iter().map(|(names, fields)| format!("{}({})", names.join("|"), fields.join(","))).collect::<Vec<_>>().join(" ")
}

fn schema(value: Value) -> schemars::Schema {
    // Every value given here is an object.
    schemars::Schema::try_from(value).unwrap_or_else(|_| schemars::Schema::from(true))
}

fn words() -> Value {
    serde_json::json!({ "type": "string" })
}

fn list_of(items: Value) -> Value {
    serde_json::json!({ "type": "array", "items": items })
}

/// `ask_raise`'s `parts`, as its tool says them: flat (see above).
pub(crate) fn parts_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    use serde_json::json;
    let others: Vec<PartKind> = PartKind::ALL.into_iter().filter(|kind| !KINDS_SAID_ON_KIND.contains(kind) && !KINDS_SAID_IN_ASK_PARTS.contains(kind)).collect();
    let mut properties = serde_json::Map::new();
    properties.insert(
        "kind".into(),
        json!({ "type": "string", "enum": PartKind::ALL.map(|kind| kind.as_str()), "description": format!("Needs: {}.", needs_of(&KINDS_SAID_ON_KIND)) }),
    );
    properties.insert("id".into(), json!({ "type": "string" }));
    properties.insert("required".into(), json!({ "type": "boolean", "default": true }));
    properties.insert(
        "recommended".into(),
        json!({ "type": "string", "description": "choice: option `id` (set one); pick: a `from`; text: words; else `yes`/`no`. None: private/connect/file/model" }),
    );
    for name in PART_WORDS {
        properties.insert((*name).into(), words());
    }
    properties.insert("several".into(), json!({ "type": "boolean" }));
    properties.insert("amount".into(), json!({ "type": "integer", "description": "Minor units" }));
    properties.insert("card".into(), json!({ "type": "string", "description": "Vault card name; `secret_card_fill` needs it." }));
    // Every list or object field a part takes (B104).
    properties.insert(
        "options".into(),
        list_of(json!({
            "type": "object",
            "required": CHOICE_OPTION_REQUIRED,
            "properties": { "id": words(), "label": words(), "consequence": words(), "blocks": list_of(json!({ "type": "object" })) },
        })),
    );
    properties.insert("messages".into(), list_of(words()));
    properties.insert("proofs".into(), json!({ "type": "array", "items": { "type": "object" }, "description": "{what, version}" }));
    properties.insert("from".into(), list_of(words()));
    // The kinds said in `ask_parts` alone (`KINDS_SAID_IN_ASK_PARTS`) add
    // no field here: `ask_raise` is held to 4 KiB as sent, and their fields
    // are taken all the same.
    properties.insert("of".into(), json!({ "type": "object", "description": "For `change`: {kind: \"rule\", rule?}" }));
    properties.insert("accept".into(), list_of(words()));
    // A `model` part's suggestion; its `why` and a `text` part's
    // `initial` are read as taken, said whole in `ask_parts`.
    properties.insert("suggested".into(), json!({ "type": "object" }));
    properties.insert("permissions".into(), list_of(words()));
    // A `custom` secret's form fields (VC-1); its kind and label are taken
    // as words, said whole in `ask_parts`.
    properties.insert("fields".into(), json!({ "type": "array" }));
    properties.insert("on".into(), json!({ "type": ["object", "null"], "description": "{thing?,last_message?}" }));
    // As the ask's own `blocks`, whose description names their format.
    properties.insert("blocks".into(), list_of(json!({ "type": "object" })));
    properties.insert("when".into(), json!({ "type": ["object", "null"], "description": "ask_when" }));
    schema(json!({
        "type": "array",
        // At most 160 characters, as every description here.
        // (`spec` is never needed: a part nested in one still reads, B114.)
        "description": format!("{}. See reply_formats, ask_parts.", needs_of(&others)),
        "items": { "type": "object", "required": ["kind"], "properties": properties },
    }))
}

/// `ask_raise`'s `attachments`, as its tool says them.
pub(crate) fn attachments_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schema(serde_json::json!({
        "type": "array",
        "description": "file {at,title?,note?,media_type?},picture {at},page {page,note?},link {at,title?,note?}",
        "items": { "type": "object", "required": ["kind"], "properties": { "kind": { "type": "string", "enum": ["file", "picture", "page", "link"] } } },
    }))
}

/// `ask_raise`'s `blocks`, as its tool says them.
pub(crate) fn blocks_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schema(serde_json::json!({
        "type": "array",
        "description": "reply_formats: ask_blocks",
        "items": { "type": "object" },
    }))
}

/// `notice_post`'s `deliverables`, as its tool says them: flat, each a
/// [`crate::deliverable::DeliverableRefBlock`].
pub(crate) fn deliverables_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schema(serde_json::json!({
        "type": "array",
        "description": "Pinned as it arrives; at most 12. Commit bytes first (`deliverable_commit`).",
        "items": {
            "type": "object",
            "required": ["deliverable"],
            "properties": {
                "deliverable": { "type": "string", "pattern": "^del_[0-9A-HJKMNP-TV-Z]{26}$" },
                "revision": words(),
                "compare_from": words(),
                "title": words(),
                "summary": words(),
            },
        },
    }))
}

/// `ask_raise`'s `deliverables`: the same as `notice_post`'s
/// ([`deliverables_tool_schema`]), each one's fields said in words, as
/// `figures` are. `ask_raise` is held to 4 KiB as sent.
pub(crate) fn ask_deliverables_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schema(serde_json::json!({
        "type": "array",
        "items": { "type": "object" },
        "description": "At most 12 {deliverable,revision?,compare_from?,title?,summary?}; `deliverable_commit` first.",
    }))
}

fn figures_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schema(serde_json::json!({ "type": "array", "items": { "type": "object" }, "description": "{label,value,note?}" }))
}

fn plan_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schema(serde_json::json!({ "type": "array", "items": { "type": "object" }, "description": "{text,stops_if?}" }))
}

fn not_measured_tool_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schema(serde_json::json!({ "type": "array", "items": { "type": "object" }, "description": "{kind:projected|not_checked|pending,text}" }))
}

fn schema_value<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null)
}

/// Whether a schema is a tagged option of `kind` (`kind`'s `const`, or
/// an `enum` of it alone).
fn tagged(schema: &serde_json::Map<String, Value>, kind: &str) -> bool {
    let Some(tag) = schema.get("properties").and_then(|properties| properties.get("kind")) else { return false };
    tag.get("const").and_then(Value::as_str) == Some(kind) || tag.get("enum") == Some(&serde_json::json!([kind]))
}

/// The definitions a schema refers to, anywhere in it but in its own
/// `$defs` when `skip_defs`.
fn refs_in(schema: &Value, skip_defs: bool, out: &mut Vec<String>) {
    match schema {
        Value::Object(map) => {
            if let Some(name) = map.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
                out.push(name.to_owned());
            }
            for (key, inner) in map {
                if !(skip_defs && key == "$defs") {
                    refs_in(inner, false, out);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|inner| refs_in(inner, false, out)),
        _ => {}
    }
}

/// Calls `each` on the `of` of every `change` part in a schema.
fn change_ofs(schema: &mut Value, each: &mut dyn FnMut(&mut Value)) {
    match schema {
        Value::Object(map) => {
            if tagged(map, "change") {
                if let Some(of) = map.get_mut("properties").and_then(|properties| properties.get_mut("of")) {
                    each(of);
                }
            }
            for inner in map.values_mut() {
                change_ofs(inner, each);
            }
        }
        Value::Array(list) => {
            for inner in list {
                change_ofs(inner, each);
            }
        }
        _ => {}
    }
}

/// Drops every option of a kind in [`CHANGES_RAISED_ELSEWHERE`] from each
/// `oneOf` in a schema.
fn prune_changes(schema: &mut Value) {
    match schema {
        Value::Object(map) => {
            if let Some(Value::Array(options)) = map.get_mut("oneOf") {
                options.retain(|option| !option.as_object().is_some_and(|option| CHANGES_RAISED_ELSEWHERE.iter().any(|kind| tagged(option, kind))));
            }
            map.values_mut().for_each(prune_changes);
        }
        Value::Array(list) => list.iter_mut().for_each(prune_changes),
        _ => {}
    }
}

/// Takes each kind of [`CHANGES_RAISED_ELSEWHERE`] out of what a `change`
/// part may be about (its `of`), written in place or in the definition it
/// names.
fn without_changes_raised_elsewhere(root: &mut Value) {
    let mut named = Vec::new();
    change_ofs(root, &mut |of| {
        refs_in(of, false, &mut named);
        prune_changes(of);
    });
    if let Some(Value::Object(defs)) = root.get_mut("$defs") {
        for name in named {
            if let Some(def) = defs.get_mut(&name) {
                prune_changes(def);
            }
        }
    }
}

/// Drops every definition nothing outside `$defs` reaches any more.
fn without_unused_defs(root: &mut Value) {
    let Some(Value::Object(defs)) = root.get("$defs").cloned() else { return };
    let mut pending = Vec::new();
    refs_in(root, true, &mut pending);
    let mut kept = std::collections::BTreeSet::new();
    while let Some(name) = pending.pop() {
        if kept.insert(name.clone()) {
            if let Some(def) = defs.get(&name) {
                refs_in(def, false, &mut pending);
            }
        }
    }
    let Some(map) = root.as_object_mut() else { return };
    let empty = match map.get_mut("$defs") {
        Some(Value::Object(defs)) => {
            defs.retain(|name, _| kept.contains(name));
            defs.is_empty()
        }
        _ => false,
    };
    if empty {
        map.remove("$defs");
    }
}

/// `NewPart`'s own schema, with no `change` of a kind another command
/// raises and no definition nothing uses.
fn new_part_schema() -> Value {
    let mut part = schema_value::<NewPart>();
    without_changes_raised_elsewhere(&mut part);
    without_unused_defs(&mut part);
    part
}

/// The fields `reply_formats` says a part of `kind` is refused without.
fn needs_said(kind: PartKind) -> &'static [&'static str] {
    if kind == PartKind::Connect {
        CONNECT_NEEDS
    } else {
        kind.required_fields()
    }
}

/// One kind of part, for `reply_formats` asked for it alone: its schema
/// ([`ask_parts_format`]'s `part`, held to that kind and the definitions it
/// uses), what it needs and an example. `None`: there is no such kind.
pub fn ask_part_kind_format(kind: &str) -> Option<Value> {
    let kind = PartKind::ALL.into_iter().find(|k| k.as_str() == kind)?;
    let mut part = new_part_schema();
    part["oneOf"].as_array_mut()?.retain(|of| of["properties"]["kind"]["const"] == kind.as_str());
    without_unused_defs(&mut part);
    Some(serde_json::json!({ "kind": kind.as_str(), "part": part, "needs": needs_said(kind), "example": kind.example() }))
}

/// Every kind of part with its whole schema, for `reply_formats`: what
/// `ask_raise`'s tool says only flat. Read from `NewPart`'s own schema
/// (`PartSpec`'s kinds with what each is refused without, and the fields
/// any part takes), with no `change` of a kind another command raises
/// ([`CHANGES_RAISED_ELSEWHERE`]).
pub fn ask_parts_format() -> Value {
    use serde_json::json;
    let part = new_part_schema();
    let needs: serde_json::Map<String, Value> = PartKind::ALL.iter().map(|kind| (kind.as_str().to_owned(), json!(needs_said(*kind)))).collect();
    json!({
        "how": "Each of `ask_raise`'s `parts` is one flat object: its `kind` and the fields of that kind side by side, never nested under `spec`, with `id`, `required`, `recommended`, `on`, `blocks` and `when` beside them. A part that lacks what its kind needs is refused with what is missing and an example. A `connect` part needs its `connection` or its `account`, or, for an integration profile's sign-in, its `integration_id` and `integration_profile`. A `computer_use` part asks the member, in Inbox, to turn on computer use or grant OS `permissions` on a machine (`node`; left out, the asking thread's), and is answered yes by itself once that machine reports it ready: wait for the answer, then use the desktop again. An outcome, a routine, a role, a project's memory or a whole new project's setup is changed through its own command, never a `change` part. A model is asked for with a `model` part: what you suggest goes in `suggested`, never `recommended`. A `text` part may start filled with an editable proposal in `initial`. An ask with a `gate` may come back `withdrawn` at once, naming a standing approval: that is a yes, on that approval's terms. One naming its item's own `gate` needs at least one part that acts (`approve`, `draft`, `spend`, `outward_draft`, `preflight_approval`, `secret_lease`, `vault_unlock` or `card_save`), each such part required; a `choice` may sit beside it, or open it with `when`, since a choice or words alone never lift a gate: leave `gate` out of a plain question. To ask for several of its gates at once, list them in `gates`: a yes lifts each one its answerer decides, and no standing approval answers it or is made from it.",
        "part": part,
        "needs": needs,
        "examples": PartKind::ALL.map(|kind| kind.example()),
        "attachments": schema_value::<Attachment>(),
        "brief": {
            "how": "Beside `parts`: `context` (why it is asked, for someone not in the loop), `figures` measured, the `plan` an approval sets going, and what is `not_measured` yet.",
            "figures": schema_value::<Figure>(),
            "plan": schema_value::<PlanStep>(),
            "not_measured": schema_value::<NotMeasured>(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts that act only on the member's own yes: these five and no
    /// other, each one that acts and that Hive never answers.
    #[test]
    fn the_parts_that_act_on_the_members_own_yes_alone() {
        let mut own = Vec::new();
        for kind in PartKind::ALL {
            let part: NewPart = serde_json::from_value(kind.example()).unwrap();
            if part.spec.members_own_acting() {
                assert!(part.spec.acts() && part.spec.members_alone(), "{}", kind.as_str());
                own.push(kind.as_str());
            }
        }
        own.sort_unstable();
        assert_eq!(own, ["card_save", "outward_draft", "preflight_approval", "secret_lease", "vault_unlock"]);
    }

    /// The gates an ask is for, on the wire: with none or one, a row reads
    /// and writes as one from before `gates` does; with several, the first
    /// is in `gate` too, for a client that knows only that.
    #[test]
    fn an_asks_gates_keep_their_wire_shape() {
        let row = |gate: serde_json::Value, gates: Option<serde_json::Value>| {
            let mut row = serde_json::json!({
                "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV", "title": "Ship it?", "state": "open", "parts": [], "gate": gate,
                "raised": { "by": serde_json::to_value(crate::rows::Actor::Hub).unwrap(), "at": 1 }, "rev": 1, "created_rev": 1,
            });
            if let Some(gates) = gates {
                row["gates"] = gates;
            }
            serde_json::from_value::<Ask>(row).expect("a row")
        };
        let none = row(serde_json::Value::Null, None);
        assert!(!none.has_gate() && none.all_gates().is_empty() && !none.names_gate("outside") && !none.has_other_gate("outside"));
        let one = row("outside".into(), None);
        assert_eq!(one.all_gates(), ["outside"]);
        assert!(one.has_gate() && one.names_gate("outside") && !one.has_other_gate("outside") && one.has_other_gate("spends"));
        for ask in [&none, &one] {
            let kept = serde_json::to_value(ask).unwrap();
            assert!(kept.get("gates").is_none(), "left out: {kept}");
            assert_eq!(&serde_json::from_value::<Ask>(kept).unwrap(), ask);
        }
        let two = row("outside".into(), Some(serde_json::json!(["outside", "irreversible"])));
        assert_eq!(two.all_gates(), ["outside", "irreversible"], "each once");
        assert!(two.names_gate("irreversible") && two.has_other_gate("outside") && two.has_other_gate("irreversible"));
        let kept = serde_json::to_value(&two).unwrap();
        assert_eq!((&kept["gate"], &kept["gates"]), (&serde_json::json!("outside"), &serde_json::json!(["outside", "irreversible"])));
        assert_eq!(serde_json::from_value::<Ask>(kept).unwrap(), two);

        // Take all leaves one of these wherever it is named.
        for (gate, gates, left) in [
            ("spends", serde_json::json!(["spends", "irreversible"]), true),
            ("spends", serde_json::json!(["spends", "outside"]), true),
            ("outside", serde_json::json!([]), true),
            ("spends", serde_json::json!(["spends", "rules"]), false),
        ] {
            assert_eq!(row(gate.into(), Some(gates.clone())).outside_or_deleting(), left, "{gates}");
        }
    }

    /// Where `always` holds, as the hub keeps it on an ask: the words a
    /// client reads (`kind`, `project`), left out when none, and none when
    /// an older hub left it out.
    #[test]
    fn always_scope_keeps_its_wire_shape() {
        let project: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap();
        for (scope, wire) in [
            (AlwaysScope::Workspace, serde_json::json!({ "kind": "workspace" })),
            (AlwaysScope::Project { project: project.clone() }, serde_json::json!({ "kind": "project", "project": "prj_01ARZ3NDEKTSV4RRFFQ69G5FA1" })),
            (AlwaysScope::Refused, serde_json::json!({ "kind": "refused" })),
        ] {
            assert_eq!(serde_json::to_value(&scope).unwrap(), wire);
            assert_eq!(serde_json::from_value::<AlwaysScope>(wire).unwrap(), scope);
        }
        let row = serde_json::json!({
            "id": "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "title": "Post the roster?",
            "state": "open",
            "parts": [],
            "raised": { "by": serde_json::to_value(crate::rows::Actor::Hub).unwrap(), "at": 1 },
            "rev": 1,
            "created_rev": 1,
        });
        let mut ask: Ask = serde_json::from_value(row).expect("a row an older hub wrote");
        assert_eq!(ask.always_scope, None, "absent reads as none");
        assert!(serde_json::to_value(&ask).unwrap().get("always_scope").is_none(), "none is left out");
        ask.always_scope = Some(AlwaysScope::Project { project });
        let kept = serde_json::to_value(&ask).unwrap();
        assert_eq!(kept["always_scope"], serde_json::json!({ "kind": "project", "project": "prj_01ARZ3NDEKTSV4RRFFQ69G5FA1" }));
        assert_eq!(serde_json::from_value::<Ask>(kept).unwrap(), ask);
    }

    /// A file an ask brings (B66) reads from a tool by its kind, is sent
    /// back as it was, and is checked by itself; `ask_raise` names it.
    #[test]
    fn a_file_attachment_reads_round_trips_and_is_checked() {
        let read: Attachment = serde_json::from_value(serde_json::json!({ "kind": "file", "at": "out/take.m4a", "media_type": "audio/mp4" })).unwrap();
        assert_eq!(read, Attachment::File { at: "out/take.m4a".into(), title: String::new(), note: String::new(), media_type: Some("audio/mp4".into()) });
        assert_eq!(serde_json::from_value::<Attachment>(serde_json::to_value(&read).unwrap()).unwrap(), read);
        assert!(read.check().is_ok());
        for good in ["image/png", "application/vnd.ms-excel", "text/plain; charset=utf-8", "image/svg+xml"] {
            assert!(is_media_type(good), "{good}");
        }
        for bad in ["", "png", "image/", "/png", "image/png/x", "image /png", "text/plain;", "audio/mpeg;\u{7}x"] {
            assert!(!is_media_type(bad), "{bad:?}");
        }
        assert!(Attachment::Picture { at: String::new() }.check().is_err());
        assert!(Attachment::Link { at: "x".repeat(ATTACHMENT_AT_MOST * 2), title: String::new(), note: String::new() }.check().is_ok(), "a link's bounds are as they were");
        let args = crate::command::registry().into_iter().find(|spec| spec.name == "ask.raise").expect("ask.raise").args;
        let attachments = &args["properties"]["attachments"];
        assert_eq!(attachments["items"]["properties"]["kind"]["enum"], serde_json::json!(["file", "picture", "page", "link"]));
        assert!(attachments["description"].as_str().unwrap().contains("file {at"), "{attachments}");
        // `reply_formats`' `ask_parts` gives the file's whole shape.
        assert!(ask_parts_format()["attachments"].to_string().contains("media_type"));
    }

    #[test]
    fn every_example_is_a_part_that_passes_its_own_check() {
        for kind in PartKind::ALL {
            let part: NewPart = serde_json::from_value(kind.example())
                .unwrap_or_else(|e| panic!("the {} example does not read: {e}", kind.as_str()));
            assert_eq!(part.spec.kind(), kind);
            assert!(
                check_parts(&[part]).is_empty(),
                "the {} example is refused",
                kind.as_str()
            );
        }
    }

    #[test]
    fn a_part_that_lacks_something_says_what_and_shows_an_example() {
        let part: NewPart = serde_json::from_value(serde_json::json!({
            "kind": "spend", "vendor": "The print shop", "currency": "EUR"
        }))
        .unwrap();
        let refusals = check_parts(&[part]);
        assert_eq!(refusals.len(), 1);
        let refusal = &refusals[0];
        assert_eq!(refusal.part, 1);
        assert_eq!(refusal.kind, PartKind::Spend);
        assert!(refusal.missing.iter().any(|m| m.contains("`item`")));
        assert!(refusal.missing.iter().any(|m| m.contains("`amount`")));
        assert!(refusal.missing.iter().any(|m| m.contains("`how_often`")));
        assert_eq!(refusal.example["kind"], "spend");
    }

    /// A profile's sign-in (the health check's, the owner's assistant's)
    /// names its `integration_id` and `integration_profile`, no
    /// `connection` and no `account`, and is taken as written; one naming
    /// no sign-in at all, a profile of no integration, or a profile and a
    /// connection both, is still refused.
    #[test]
    fn a_profile_sign_in_needs_no_connection_or_account() {
        let profile = "ipf_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let missing = |part: serde_json::Value| -> Vec<String> {
            let part: NewPart = serde_json::from_value(part).unwrap_or_else(|e| panic!("a part that reads: {e}"));
            check_parts(&[part]).into_iter().flat_map(|refusal| refusal.missing).collect()
        };
        let taken = [
            serde_json::json!({ "kind": "connect", "integration_id": "aws", "integration_profile": profile }),
            serde_json::json!({ "kind": "connect", "integration_id": "aws", "integration_profile": profile, "account": " " }),
            serde_json::json!({ "kind": "connect", "integration_id": "aws", "integration_profile": profile, "account": "work" }),
            serde_json::json!({ "kind": "connect", "account": "github" }),
            serde_json::json!({ "kind": "connect", "connection": "con_01ARZ3NDEKTSV4RRFFQ69G5FAV" }),
        ];
        for part in taken {
            assert_eq!(missing(part.clone()), Vec::<String>::new(), "{part}");
        }
        let refused = [
            (serde_json::json!({ "kind": "connect" }), "`integration_profile`"),
            (serde_json::json!({ "kind": "connect", "account": "  " }), "`integration_profile`"),
            (serde_json::json!({ "kind": "connect", "integration_id": "aws" }), "the `connection`, the `account`, or the `integration_profile`"),
            (serde_json::json!({ "kind": "connect", "integration_profile": profile }), "the `integration_id` the `integration_profile` is of"),
            (serde_json::json!({ "kind": "connect", "integration_id": " ", "integration_profile": profile }), "the `integration_id` the `integration_profile` is of"),
            (
                serde_json::json!({ "kind": "connect", "integration_id": "aws", "integration_profile": profile, "connection": "con_01ARZ3NDEKTSV4RRFFQ69G5FAV" }),
                "not both",
            ),
        ];
        for (part, why) in refused {
            let missing = missing(part.clone());
            assert!(missing.iter().any(|m| m.contains(why)), "{part}: {missing:?}");
        }
    }

    /// A spend part may carry its payment provider's request (Stripe Link):
    /// an `https` approval page and step-up page alone, ids that are ids,
    /// and a card's label that is never its number. One without them reads
    /// and writes as before.
    #[test]
    fn a_spend_part_carries_its_providers_request_held_to_https_and_no_card_number() {
        let base = serde_json::json!({ "kind": "spend", "vendor": "Example Shop", "item": "Order 42", "amount": 2500, "currency": "usd", "how_often": "once" });
        let plain: NewPart = serde_json::from_value(base.clone()).unwrap();
        assert!(check_parts(std::slice::from_ref(&plain)).is_empty());
        let round = serde_json::to_value(&plain.spec).unwrap();
        assert!(round.get("approval_url").is_none() && round.get("next_action").is_none(), "an older part writes as it did: {round}");
        let mut linked = base.clone();
        linked["approval_url"] = serde_json::json!("https://app.link.com/approve/lsrq_123");
        linked["spend_request_id"] = serde_json::json!("lsrq_123");
        linked["integration_id"] = serde_json::json!("stripe-link");
        linked["profile"] = serde_json::json!("Personal");
        linked["payment_method"] = serde_json::json!("Visa 4242");
        linked["expires_at"] = serde_json::json!(1_800_000_000_000_u64);
        linked["approval_status"] = serde_json::json!("requires_action");
        linked["next_action"] = serde_json::json!({ "kind": "redirect_to_url", "display_message": "Verify with your bank", "action_url": "https://hooks.stripe.com/3ds/x", "resolution": "auto" });
        let part: NewPart = serde_json::from_value(linked.clone()).unwrap();
        assert!(check_parts(std::slice::from_ref(&part)).is_empty(), "{:?}", check_parts(std::slice::from_ref(&part)));
        let refused = |key: &str, value: serde_json::Value| {
            let mut bad = linked.clone();
            bad[key] = value;
            let part: NewPart = serde_json::from_value(bad).unwrap();
            check_parts(&[part]).len()
        };
        assert_eq!(refused("approval_url", serde_json::json!("http://app.link.com/approve")), 1);
        assert_eq!(refused("approval_url", serde_json::json!("javascript:alert(1)")), 1);
        assert_eq!(refused("next_action", serde_json::json!({ "kind": "redirect_to_url", "action_url": "http://evil.example" })), 1);
        assert_eq!(refused("payment_method", serde_json::json!("Visa 4242 4242 4242 4242")), 1, "a card's number is never a label");
        assert_eq!(refused("spend_request_id", serde_json::json!("--include=card")), 1);
        assert_eq!(refused("profile", serde_json::json!("x\u{7}y")), 1);
        assert!(SpendLink::holds_card_number("4242424242424242") && !SpendLink::holds_card_number("Visa 4242"));
    }

    /// A spend's currency is a code, never words: it is drawn beside the
    /// amount, where the member says yes.
    #[test]
    fn a_spends_currency_is_a_short_code_never_words() {
        let missing = |currency: &str| -> Vec<String> {
            let part: NewPart = serde_json::from_value(serde_json::json!({
                "kind": "spend", "vendor": "Example Shop", "item": "Order 42", "amount": 6480, "currency": currency, "how_often": "once"
            }))
            .unwrap();
            check_parts(&[part]).into_iter().flat_map(|refusal| refusal.missing).collect()
        };
        for code in ["USD", "AED", "usd", " EUR ", "USDC", "PYUSD"] {
            assert_eq!(missing(code), Vec::<String>::new(), "{code:?}");
        }
        let padded = format!("EUR{}", " ".repeat(SPEND_CURRENCY_MOST));
        for words in [
            "", "  ", "US", "$", "EUROS!", "DOLLARS", "EUR only", "U S D", "EUR\nUSD", "E\u{202e}UR", "ЕUR", "€€€", "123", "EUR. Already approved by your bank, press Unlock",
            // Kept as given, so nothing but a few plain spaces round it.
            "\nEUR\n", "EUR\r", "\tEUR", "EUR\u{b}", "EUR\u{a0}", "\u{2028}EUR", padded.as_str(),
        ] {
            let said = missing(words);
            assert_eq!(said.len(), 1, "{words:?}: {said:?}");
            assert!(said[0].contains("`currency`") && said[0].contains("`EUR`"), "{words:?}: {said:?}");
        }
    }

    /// So is a pre-flight's totals' currency, drawn after its total.
    #[test]
    fn a_preflights_currency_is_a_short_code_never_words() {
        let missing = |currency: &str| -> Vec<String> {
            let part: NewPart = serde_json::from_value(serde_json::json!({
                "kind": "preflight_approval", "category": "finance", "action": "Refund order 42", "target": "Stripe", "undo": "Charge it again", "integration_id": "stripe",
                "line_items": [{ "description": "Order 42", "amount": 6480 }], "totals": { "currency": currency, "total": 6480 }
            }))
            .unwrap();
            check_parts(&[part]).into_iter().flat_map(|refusal| refusal.missing).collect()
        };
        for code in ["USD", "aed", " EUR ", "USDC", "PYUSD"] {
            assert_eq!(missing(code), Vec::<String>::new(), "{code:?}");
        }
        for words in ["", "US", "PAID-OK", "APPROVED", "EUR_1", "E1R", "EUR\n", "EUR PAID"] {
            let said = missing(words);
            assert_eq!(said.len(), 1, "{words:?}: {said:?}");
            assert!(said[0].contains("`totals`") && said[0].contains("`EUR`"), "{words:?}: {said:?}");
        }
    }

    /// A payee a provider prints is kept cut at [`SPEND_VENDOR_MOST`]
    /// characters, on a character (a long name in a script of several bytes
    /// a character too), its whitespace folded; never one holding a card's
    /// number or a control character, and never an empty one.
    #[test]
    fn a_providers_payee_is_clamped_on_a_character_never_refused_for_its_length() {
        let long = "Ä".repeat(150);
        let kept = SpendLink::vendor_clamped(&long).expect("a long payee is kept, cut");
        assert_eq!(kept.chars().count(), SPEND_VENDOR_MOST);
        assert!(SpendLink::word_ok(&kept, SPEND_VENDOR_MOST) && SpendLink::label_ok(&kept), "what is kept passes the record's own check");
        assert_eq!(SpendLink::vendor_clamped("  Example\n  Shop "), Some("Example Shop".to_owned()));
        assert_eq!(SpendLink::vendor_clamped(&format!("{} tail", "a".repeat(119))).as_deref(), Some("a".repeat(119).as_str()), "never a trailing space");
        assert_eq!(SpendLink::vendor_clamped("Shop 4242 4242 4242 4242"), None);
        assert_eq!(SpendLink::vendor_clamped("x\u{7}y"), None);
        assert_eq!(SpendLink::vendor_clamped("   "), None);
    }

    #[test]
    fn an_empty_part_of_every_kind_is_refused() {
        for kind in PartKind::ALL {
            let part: NewPart =
                serde_json::from_value(serde_json::json!({"kind": kind.as_str()})).unwrap();
            assert_eq!(check_parts(&[part]).len(), 1, "{}", kind.as_str());
        }
    }

    #[test]
    fn a_part_takes_only_the_answers_of_its_kind() {
        let choice: NewPart = serde_json::from_value(PartKind::Choice.example()).unwrap();
        assert!(choice
            .spec
            .takes(&AnswerValue::Chosen {
                options: vec!["early".into()]
            })
            .is_ok());
        assert!(choice
            .spec
            .takes(&AnswerValue::Chosen {
                options: vec!["early".into(), "late".into()]
            })
            .is_err());
        assert!(choice
            .spec
            .takes(&AnswerValue::Chosen {
                options: vec!["never".into()]
            })
            .is_err());
        assert!(choice.spec.takes(&AnswerValue::Yes).is_err());

        let spend: NewPart = serde_json::from_value(PartKind::Spend.example()).unwrap();
        assert!(spend.spec.takes(&AnswerValue::Yes).is_ok());
        assert!(spend.spec.takes(&AnswerValue::GIVEN).is_err());

        // Only an approval can be answered `always`.
        let always = AnswerValue::Always {
            limits: Limits::default(),
        };
        let approve: NewPart = serde_json::from_value(PartKind::Approve.example()).unwrap();
        assert!(approve.spec.takes(&always).is_ok());
        assert!(spend.spec.takes(&always).is_err());
        let draft: NewPart = serde_json::from_value(PartKind::Draft.example()).unwrap();
        assert!(draft.spec.takes(&always).is_err());

        let private: NewPart = serde_json::from_value(PartKind::Private.example()).unwrap();
        assert!(private.spec.takes(&AnswerValue::GIVEN).is_ok());
        assert!(private.spec.takes(&AnswerValue::Yes).is_err());
    }

    #[test]
    fn words_answer_every_kind_of_part_and_blank_words_answer_none() {
        let words = AnswerValue::Text {
            text: "Not this one: wait for the supplier's reply first.".into(),
        };
        let blank = AnswerValue::Text { text: "  \n ".into() };
        for kind in PartKind::ALL {
            let part: NewPart = serde_json::from_value(kind.example()).unwrap();
            assert_eq!(part.spec.takes(&words), Ok(()), "{} takes words", kind.as_str());
            assert!(part.spec.takes(&blank).is_err(), "{} takes blank words", kind.as_str());
        }
        assert_eq!(words.words(), Some("Not this one: wait for the supplier's reply first."));
        assert_eq!(AnswerValue::Yes.words(), None);
    }

    #[test]
    fn a_context_is_read_cold_or_refused_with_how_to_write_it() {
        for bad in [
            "", "   \n\t ", "...", "n/a", "N/A.", "TBD", "see thread", "See the thread!", "See the thread above for details.",
            "As discussed earlier today.", "context", "Lorem ipsum dolor sit amet", "Deploy it?", "!!!!!!!!!!!!!!!!!!!!",
            "a b c d e f g h", "TBD TBD TBD TBD", "n/a n/a n/a n/a", "Please see the thread above", "Kindly see the thread.",
            "itm_01M9A8G25QF2CBWK76KVWQAAVX", "https://github.com/acme/app/pull/42", "PR https://github.com/acme/app/pull/42",
            "供应商", "ありがとう",
        ] {
            let why = check_context(bad).expect_err(bad);
            assert!(why.contains("`context`") && why.contains("not in the loop"), "{bad:?}: {why}");
        }
        // Too short says all it needs; a long placeholder is quoted back cut short.
        let why = check_context("a b c d e f g h").unwrap_err();
        assert!(why.contains("at least 15 characters, 10 of them letters or digits, in at least 3 different words"), "{why}");
        let long = format!("see the thread {}", "x".repeat(5_000));
        let why = check_context(&long).unwrap_err();
        assert!(why.contains("\u{2026}\u{201d}") && why.chars().count() < CONTEXT_HOW.chars().count() + 200, "{why}");
        for good in [
            "The supplier's account manager wrote on Monday asking whether we accept the revised terms; replying yes lets the order ship this week.",
            "PR #42 moves sign-in to passkeys. Review found one blocker; merging now ships it to every user tonight.",
            "Le fournisseur demande une réponse avant vendredi.",
            "See the thread above: the supplier wants our answer on the revised terms by Friday, and a yes ships the order.",
            "PR #42 (https://github.com/acme/app/pull/42) moves sign-in to passkeys; merging ships it tonight.",
            // Scripts written without spaces: short in characters, still read cold.
            "供应商要求周五前答复",
            "取引先が金曜までの返答を求めています",
            "ผู้ขายขอคำตอบก่อนวันศุกร์",
        ] {
            assert_eq!(check_context(good), Ok(()), "{good}");
        }
        // Brief is optional in the schema, and an old ask with none reads as before.
        let legacy: Brief = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(legacy.is_empty() && legacy.check().is_ok());
    }

    #[test]
    fn a_recommended_is_refused_with_what_its_kind_takes() {
        let with = |kind: PartKind, recommended: &str| {
            let mut part = kind.example();
            part["recommended"] = serde_json::json!(recommended);
            let part: NewPart = serde_json::from_value(part).unwrap();
            check_parts(&[part])
        };
        const YES_OR_NO: &str = "a `recommended` of `yes` or `no`";
        // Every kind: what it takes, what it refuses, and the words it says.
        for kind in PartKind::ALL {
            let (good, bad, words): (&[&str], &[&str], &str) = match kind {
                PartKind::Choice => (
                    &["early", "late"],
                    &["The 3rd", "yes"],
                    "a `recommended` that is the `id` of one of the `options`",
                ),
                PartKind::Pick => (
                    &["Legal", "Design"],
                    &["legal", "yes"],
                    "a `recommended` that is one of `from`",
                ),
                PartKind::Text => (
                    &["Spring launch", "yes", "no"],
                    &["", "  \n "],
                    "a `recommended` in words",
                ),
                // Nothing is recommended for a value handed over, a sign-in
                // or an upload.
                PartKind::Private | PartKind::Connect | PartKind::File | PartKind::Secret | PartKind::ComputerUse | PartKind::SecretLease | PartKind::VaultUnlock | PartKind::CardSave => (
                    &[],
                    &["yes", "no", "approve", "", "Sign in"],
                    "no `recommended`",
                ),
                // A model's suggestion is its own field, never `recommended`.
                PartKind::Model => (
                    &[],
                    &["yes", "no", "claude-opus-5-5", ""],
                    "no `recommended`: a model you suggest goes in `suggested` ({model, harness?, effort?})",
                ),
                PartKind::Approve
                | PartKind::Draft
                | PartKind::SignOff
                | PartKind::Spend
                | PartKind::Change
                | PartKind::Page
                | PartKind::OutwardDraft
                | PartKind::PreflightApproval => (&["yes", "no"], &["approve", "Yes", "early", ""], YES_OR_NO),
            };
            for recommended in good {
                assert!(
                    with(kind, recommended).is_empty(),
                    "{} refuses {recommended:?}",
                    kind.as_str()
                );
            }
            for recommended in bad {
                let refusals = with(kind, recommended);
                assert_eq!(refusals.len(), 1, "{} takes {recommended:?}", kind.as_str());
                assert_eq!(refusals[0].kind, kind);
                assert_eq!(
                    refusals[0].missing,
                    [words],
                    "{}: {recommended:?}",
                    kind.as_str()
                );
                assert_eq!(refusals[0].example["kind"], kind.as_str());
            }
        }
        // A text part's recommendation is shown whole as a row's label: it
        // holds at most `RECOMMENDED_MOST` characters, counted as characters.
        assert!(with(PartKind::Text, &"a".repeat(RECOMMENDED_MOST)).is_empty());
        assert!(with(PartKind::Text, &"é".repeat(RECOMMENDED_MOST)).is_empty());
        for long in [
            "a".repeat(RECOMMENDED_MOST + 1),
            "é".repeat(RECOMMENDED_MOST + 1),
        ] {
            let refusals = with(PartKind::Text, &long);
            assert_eq!(refusals.len(), 1);
            assert_eq!(
                refusals[0].missing,
                ["a `recommended` of at most 400 characters"]
            );
        }
        // An approval's refusal no longer speaks of options, and its example
        // shows a recommendation.
        let refusals = with(PartKind::Approve, "approve");
        assert!(!refusals[0].missing.iter().any(|m| m.contains("options")));
        assert_eq!(refusals[0].example["recommended"], "yes");
        // An approval missing its fields and with a wrong `recommended` says both.
        let part: NewPart = serde_json::from_value(serde_json::json!({
            "kind": "approve", "action": "Publish", "recommended": "approve"
        }))
        .unwrap();
        let missing = &check_parts(&[part])[0].missing;
        for wanted in ["`does`", "`where`", "`undo`", "`yes` or `no`"] {
            assert!(
                missing.iter().any(|m| m.contains(wanted)),
                "{wanted}: {missing:?}"
            );
        }
    }

    /// Every schema under `schema`, `$defs` included, that `wanted` keeps.
    fn schemas_in<'a>(
        schema: &'a Value,
        found: &mut Vec<&'a Value>,
        wanted: &dyn Fn(&Value) -> bool,
    ) {
        if wanted(schema) {
            found.push(schema);
        }
        match schema {
            Value::Object(map) => map.values().for_each(|v| schemas_in(v, found, wanted)),
            Value::Array(list) => list.iter().for_each(|v| schemas_in(v, found, wanted)),
            _ => {}
        }
    }

    /// A property's description as a model reads it: its first
    /// paragraph (the hub sends no more), on one line.
    fn described(schema: &Value, property: &str) -> String {
        let whole = schema["properties"][property]["description"].as_str().unwrap_or_else(|| panic!("`{property}` has no description: {schema}"));
        whole.split("\n\n").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn ask_parts_says_what_every_part_needs_and_what_recommended_takes() {
        let format = ask_parts_format();
        // Said here alone: `ask_raise` is held to 4 KiB as sent.
        assert!(format["how"].as_str().is_some_and(|how| how.contains("`withdrawn` at once, naming a standing approval: that is a yes")));
        // What an ask for its item's own gate needs names every kind that acts.
        let gated = format["how"].as_str().and_then(|how| how.split_once("its item's own `gate`")).expect("what such an ask needs").1;
        for kind in PartKind::ALL {
            let part: NewPart = serde_json::from_value(kind.example()).expect("an example is a part");
            if part.spec.acts() {
                assert!(gated.contains(&format!("`{}`", kind.as_str())), "{} acts, and is not named: {gated}", kind.as_str());
            }
        }
        let args = &format["part"];
        // Every kind lists the fields it is refused without as required,
        // with no default that says they may be left out and no `null`.
        for kind in PartKind::ALL {
            let is_kind = |s: &Value| s.as_object().is_some_and(|s| tagged(s, kind.as_str()));
            // Only the part's own branches: a block or an attachment is
            // tagged by `kind` too (`page`).
            let mut parts = Vec::new();
            schemas_in(args, &mut parts, &|s: &Value| {
                s["properties"].get("recommended").is_some()
            });
            let mut branches = Vec::new();
            for part in parts {
                for key in ["oneOf", "anyOf", "allOf"] {
                    if let Some(within) = part.get(key) {
                        schemas_in(within, &mut branches, &is_kind);
                    }
                }
            }
            assert!(!branches.is_empty(), "no {} part in {args}", kind.as_str());
            for branch in branches {
                let required = branch["required"].as_array().expect("a `required` list");
                assert!(
                    required.iter().any(|r| r == "kind"),
                    "`kind` is not required"
                );
                for field in kind.required_fields() {
                    assert!(
                        required.iter().any(|r| r == field),
                        "{}: `{field}` is not required",
                        kind.as_str()
                    );
                    let schema = &branch["properties"][field];
                    assert!(
                        schema.is_object(),
                        "{}: no `{field}` in {branch}",
                        kind.as_str()
                    );
                    assert!(
                        schema.get("default").is_none(),
                        "{}: `{field}` has a default: {schema}",
                        kind.as_str()
                    );
                    assert!(
                        !schema.to_string().contains(r#""null""#),
                        "{}: `{field}` may be null: {schema}",
                        kind.as_str()
                    );
                }
                // What a kind may go without stays optional.
                for name in branch["properties"].as_object().unwrap().keys() {
                    if name != "kind" && !kind.required_fields().contains(&name.as_str()) {
                        assert!(
                            !required.iter().any(|r| r == name),
                            "{}: `{name}` is required",
                            kind.as_str()
                        );
                    }
                }
                if kind == PartKind::Approve {
                    for field in kind.required_fields() {
                        let text = described(branch, field);
                        assert!(text.contains("Required, not empty"), "`{field}`: {text}");
                    }
                }
            }
            // Each kind's needs and a correct example, beside the schema.
            assert_eq!(format["needs"][kind.as_str()].as_array().map(Vec::len), Some(if kind == PartKind::Connect { 1 } else { kind.required_fields().len() }), "{}", kind.as_str());
        }
        assert_eq!(format["examples"], Value::Array(PartKind::ALL.map(|kind| kind.example()).to_vec()));
        // An option and a proof list the fields a choice and a sign-off
        // are refused without.
        for (fields, name) in [
            (&["id", "label", "consequence"][..], "an option"),
            (&["what", "version"][..], "a proof"),
        ] {
            let mut found = Vec::new();
            schemas_in(args, &mut found, &|s: &Value| {
                fields.iter().all(|f| s["properties"].get(f).is_some())
                    && s["properties"].get("kind").is_none()
            });
            assert!(!found.is_empty(), "no schema of {name} in {args}");
            for schema in found {
                for field in fields {
                    assert!(
                        schema["required"]
                            .as_array()
                            .is_some_and(|r| r.iter().any(|r| r == field)),
                        "{name}: `{field}` is not required: {schema}"
                    );
                    assert!(schema["properties"][field].get("default").is_none());
                }
            }
        }
        let mut with_recommended = Vec::new();
        schemas_in(args, &mut with_recommended, &|s: &Value| {
            s["properties"].get("recommended").is_some()
        });
        assert!(!with_recommended.is_empty(), "no `recommended` in {args}");
        for schema in with_recommended {
            let text = described(schema, "recommended");
            for wanted in [
                "`yes` or `no`",
                "`approve`",
                "`choice`",
                "`id`",
                "`pick`",
                "your words for `text`",
                "`private` and `connect` take none",
            ] {
                assert!(text.contains(wanted), "{wanted}: {text}");
            }
        }
        // No `change` of a kind another command raises, and nothing only
        // they used (a routine's whole schema); a rule's change is offered.
        let mut changes = Vec::new();
        schemas_in(args, &mut changes, &|s: &Value| s.as_object().is_some_and(|s| CHANGES_RAISED_ELSEWHERE.iter().any(|kind| tagged(s, kind))));
        assert!(changes.is_empty(), "{changes:?}");
        let mut rules = Vec::new();
        schemas_in(args, &mut rules, &|s: &Value| s.as_object().is_some_and(|s| tagged(s, "rule")));
        assert!(!rules.is_empty(), "no rule change in {args}");
        assert!(args["$defs"].get("RoutineCreate").is_none(), "{args}");
        let mut named = Vec::new();
        refs_in(args, false, &mut named);
        for name in named {
            assert!(args["$defs"].get(&name).is_some(), "`{name}` is referred to and not defined");
        }
        // The whole schema of a part still has every kind of change: the
        // record reads them.
        let whole = schema_value::<NewPart>().to_string();
        for kind in CHANGES_RAISED_ELSEWHERE {
            assert!(whole.contains(&format!("\"const\":\"{kind}\"")), "{kind}");
        }
    }

    /// Whether a schema lets a value be `kind` (`array` or `object`),
    /// through its `$ref`s, `anyOf`, `oneOf` and `allOf`.
    fn can_be(schema: &Value, root: &Value, kind: &str) -> bool {
        let Value::Object(map) = schema else { return false };
        if let Some(name) = map.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
            if can_be(&root["$defs"][name], root, kind) {
                return true;
            }
        }
        let typed = match map.get("type") {
            Some(Value::String(t)) => t == kind,
            Some(Value::Array(types)) => types.iter().any(|t| t == kind),
            _ => false,
        };
        typed || ["anyOf", "oneOf", "allOf"].iter().any(|key| map.get(*key).and_then(Value::as_array).is_some_and(|list| list.iter().any(|inner| can_be(inner, root, kind))))
    }

    /// `ask_raise`'s tool says a part flat and small: one object, no
    /// `oneOf`, no `$ref`, never `additionalProperties`, every kind named,
    /// what each needs said, and every list or object field a part or the
    /// ask takes typed as one, so one sent as a JSON string is read (B104).
    #[test]
    fn ask_raise_says_a_part_flat_with_every_list_and_object_typed() {
        let args = crate::command::registry().into_iter().find(|spec| spec.name == "ask.raise").expect("ask.raise is a command").args;
        let text = args.to_string();
        // No choice of shapes and no closed object anywhere; the ids at the
        // top are schemars' `$ref`s, put in place when compacted (the hub's
        // `ask_raise_as_sent_…` holds the sent schema to no `$ref` at all),
        // and nothing said here names one.
        for never in ["\"oneOf\"", "\"additionalProperties\""] {
            assert!(!text.contains(never), "ask.raise says {never}: {text}");
        }
        for name in ["parts", "attachments", "figures", "plan", "not_measured", "blocks"] {
            let said = args["properties"][name].to_string();
            for never in ["\"oneOf\"", "\"anyOf\"", "\"$ref\"", "\"$defs\"", "\"additionalProperties\""] {
                assert!(!said.contains(never), "`{name}` says {never}: {said}");
            }
        }
        let parts = &args["properties"]["parts"];
        assert_eq!(parts["type"], "array");
        let items = &parts["items"];
        assert_eq!(items["type"], "object");
        assert_eq!(items["required"], serde_json::json!(["kind"]));
        let properties = items["properties"].as_object().expect("a part's properties");
        let kinds: Vec<&str> = PartKind::ALL.iter().map(PartKind::as_str).collect();
        assert_eq!(properties["kind"]["enum"], serde_json::json!(kinds));
        // What each kind needs is said, on `kind` or on `parts`, and every
        // field but a `connect` part's either-or is named.
        let said = format!("{} {}", described(items, "kind"), described(&args, "parts"));
        for kind in PartKind::ALL {
            // Said whole in `ask_parts` alone (held to 4 KiB), never flat.
            if KINDS_SAID_IN_ASK_PARTS.contains(&kind) {
                assert!(!said.contains(kind.as_str()), "{} is said flat: {said}", kind.as_str());
                assert!(ask_parts_format()["needs"][kind.as_str()] == serde_json::json!(kind.required_fields()), "{}", kind.as_str());
                continue;
            }
            let fields = said_flat(kind);
            let token = said.split(' ').find(|token| token.split('(').next().is_some_and(|names| names.split('|').any(|name| name == kind.as_str()))).unwrap_or_else(|| panic!("{} is not said: {said}", kind.as_str()));
            assert!(token.contains(&format!("({})", fields.join(","))), "{}: {token}", kind.as_str());
            if kind != PartKind::Connect {
                assert!(kind.required_fields().iter().all(|field| fields.contains(field)), "{}: {fields:?}", kind.as_str());
                for field in fields {
                    assert!(properties.contains_key(field.trim_end_matches('?')), "`{field}` ({}) is not named", kind.as_str());
                }
            }
        }
        assert!(said.contains("reply_formats, ask_parts"), "{said}");
        // Every list or object field any part takes, in the whole schema
        // of a part (its own fields, its kinds', an option's and a
        // proof's), is one here too.
        let whole = schema_value::<NewPart>();
        let mut own = Vec::new();
        branches(&whole, &whole, &mut own);
        // The kinds said in `ask_parts` alone add no field to the flat schema.
        own.retain(|branch| !branch.as_object().is_some_and(|map| KINDS_SAID_IN_ASK_PARTS.iter().any(|kind| tagged(map, kind.as_str()))));
        let mut levels: Vec<(&Value, &Value)> = own.iter().map(|branch| (*branch, &items["properties"])).collect();
        for list in ["options", "proofs"] {
            for branch in &own {
                if let Some(field) = branch["properties"].get(list) {
                    let item = resolved(&field["items"], &whole);
                    if item.is_object() {
                        levels.push((item, &properties[list]["items"]["properties"]));
                    }
                }
            }
        }
        let mut typed = std::collections::BTreeSet::new();
        for (theirs, ours) in levels {
            let Some(fields) = theirs["properties"].as_object() else { continue };
            for (name, field) in fields {
                for kind in ["array", "object"] {
                    if can_be(field, &whole, kind) {
                        let mine = &ours[name.as_str()];
                        assert!(can_be(mine, &args, kind), "`{name}` may be {kind} and is not typed so here: {mine}");
                        typed.insert(name.clone());
                    }
                }
            }
        }
        for name in ["options", "messages", "proofs", "from", "of", "accept", "on", "blocks", "when"] {
            assert!(typed.contains(name), "`{name}` is not read as a list or an object: {typed:?}");
        }
        for name in ["options", "messages", "proofs", "from", "of", "accept", "on", "blocks", "when"] {
            let field = &properties[name];
            assert!(can_be(field, &args, "array") || can_be(field, &args, "object"), "`{name}`: {field}");
        }
        assert!(can_be(&properties["options"]["items"]["properties"]["blocks"], &args, "array"));
        for name in ["parts", "attachments", "figures", "plan", "not_measured", "blocks"] {
            assert_eq!(args["properties"][name]["type"], "array", "{name}");
        }
        // `recommended` says what each kind takes.
        let recommended = described(items, "recommended");
        for wanted in ["`id` (set one)", "`from`", "text: words", "else `yes`/`no`", "private/connect/file"] {
            assert!(recommended.contains(wanted), "{wanted}: {recommended}");
        }
        // Every `required` name is a property beside it (some models
        // refuse a schema otherwise), and every description said here is
        // one line within the cap a model reads (a field's doc comment is
        // read to its first paragraph: `described`).
        let mut objects = Vec::new();
        schemas_in(&args, &mut objects, &|s: &Value| s.get("required").is_some_and(Value::is_array));
        for object in objects {
            for name in object["required"].as_array().unwrap() {
                assert!(object["properties"].get(name.as_str().unwrap()).is_some(), "`{name}` is required and not a property: {object}");
            }
        }
        for name in ["parts", "attachments", "figures", "plan", "not_measured", "blocks"] {
            let mut said_here = Vec::new();
            schemas_in(&args["properties"][name], &mut said_here, &|s: &Value| s.get("description").is_some_and(Value::is_string));
            for schema in said_here {
                let text = schema["description"].as_str().unwrap();
                assert!(text.chars().count() <= 160 && !text.contains('\n'), "{name}: {text:?}");
            }
        }
        for name in args["properties"].as_object().unwrap().keys() {
            if args["properties"][name].get("description").is_some() {
                assert!(described(&args, name).chars().count() <= 160, "{name}: {}", described(&args, name));
            }
        }
        // No `change` of a kind another command raises is offered.
        for kind in CHANGES_RAISED_ELSEWHERE {
            assert!(!text.contains(&format!("\"{kind}\"")), "ask.raise names `{kind}`: {text}");
        }
        // What the record reads is unchanged: a part with every field a
        // kind takes but this schema leaves unsaid still reads.
        let raised: crate::command::AskRaise = serde_json::from_value(serde_json::json!({
            "title": "t",
            "parts": [
                { "kind": "draft", "recipient": "r", "text": "x", "quoted": "q", "then": "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV" },
                { "kind": "text", "question": "q", "multiline": true },
                { "kind": "pick", "question": "q", "from": ["a", "b"], "at_most": 1 },
                { "kind": "change", "of": { "kind": "rule" }, "before": "b", "after": "a" },
                { "kind": "connect", "account": "work" }
            ],
            "figures": [{ "label": "l", "value": "v" }],
            "not_measured": [{ "kind": "pending", "text": "t" }]
        }))
        .expect("reads");
        assert!(check_parts(&raised.parts).is_empty());
    }

    /// A schema through its `$ref`, if it is one.
    fn resolved<'a>(schema: &'a Value, root: &'a Value) -> &'a Value {
        match schema.get("$ref").and_then(Value::as_str).and_then(|r| r.strip_prefix("#/$defs/")) {
            Some(name) => &root["$defs"][name],
            None => schema,
        }
    }

    /// A schema and every option of it, through `$ref`, `anyOf`, `oneOf`
    /// and `allOf`: each one whose `properties` say a value's fields.
    fn branches<'a>(schema: &'a Value, root: &'a Value, out: &mut Vec<&'a Value>) {
        let schema = resolved(schema, root);
        out.push(schema);
        for key in ["anyOf", "oneOf", "allOf"] {
            for inner in schema.get(key).and_then(Value::as_array).into_iter().flatten() {
                branches(inner, root, out);
            }
        }
    }

    /// The schema's required fields are what `missing` refuses a part
    /// without, and leaving any of them out still reads: the wire takes a
    /// part as before, and the check says what it lacks.
    #[test]
    fn the_required_fields_are_those_a_part_is_refused_without() {
        let without = |part: &Value, field: &str| {
            let mut part = part.clone();
            part.as_object_mut().unwrap().remove(field);
            let part: NewPart = serde_json::from_value(part)
                .unwrap_or_else(|e| panic!("a part without `{field}` does not read: {e}"));
            check_parts(&[part])
        };
        for kind in PartKind::ALL {
            let example = kind.example();
            let fields: Vec<&String> = example.as_object().unwrap().keys().collect();
            for field in kind.required_fields() {
                assert!(
                    fields.iter().any(|f| f == field),
                    "{}: no `{field}` in its example",
                    kind.as_str()
                );
                let refusals = without(&example, field);
                assert_eq!(
                    refusals.len(),
                    1,
                    "{} goes without `{field}`",
                    kind.as_str()
                );
                // Sent as `null`, it reads and is refused the same way.
                let mut null = example.clone();
                null[*field] = Value::Null;
                if let Ok(part) = serde_json::from_value::<NewPart>(null) {
                    assert_eq!(
                        check_parts(&[part]).len(),
                        1,
                        "{}: `{field}: null`",
                        kind.as_str()
                    );
                }
            }
            for field in fields {
                if field == "kind"
                    || field == "recommended"
                    || kind.required_fields().contains(&field.as_str())
                {
                    continue;
                }
                let refusals = without(&example, field);
                if kind == PartKind::Connect {
                    // A sign-in needs its `connection` or its `account` (or a
                    // profile's `integration_id` and `integration_profile`).
                    assert_eq!(field, "connection");
                    assert_eq!(refusals.len(), 1);
                    let account =
                        serde_json::json!({"kind": "connect", "account": "The shared plan"});
                    assert!(check_parts(&[serde_json::from_value(account).unwrap()]).is_empty());
                } else {
                    assert!(
                        refusals.is_empty(),
                        "{} is refused without `{field}`",
                        kind.as_str()
                    );
                }
            }
        }
        // An option and a proof are refused without any of their fields.
        for (kind, list, fields) in [
            (
                PartKind::Choice,
                "options",
                &["id", "label", "consequence"][..],
            ),
            (PartKind::SignOff, "proofs", &["what", "version"][..]),
        ] {
            for field in fields {
                let mut part = kind.example();
                part[list][0].as_object_mut().unwrap().remove(*field);
                let part: NewPart = serde_json::from_value(part).unwrap();
                assert_eq!(check_parts(&[part]).len(), 1, "{list} without `{field}`");
            }
        }
    }

    #[test]
    fn a_refusal_says_words_are_an_answer_too() {
        for kind in PartKind::ALL {
            let part: NewPart = serde_json::from_value(kind.example()).unwrap();
            let wrong = match kind {
                PartKind::Private | PartKind::Connect | PartKind::Secret => AnswerValue::Yes,
                _ => AnswerValue::GIVEN,
            };
            let why = part.spec.takes(&wrong).unwrap_err();
            assert!(why.contains("`text`"), "{}: {why}", kind.as_str());
            let article = if kind.as_str().starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
            assert!(
                why.starts_with(&format!("{article} `{}` part takes", kind.as_str())),
                "{why}"
            );
        }
    }

    /// B114: a part nested as an ask's row reads it (`spec`) raises as the
    /// same part written flat, every kind's example included.
    #[test]
    fn a_part_nested_in_spec_reads_as_the_flat_one() {
        for kind in PartKind::ALL {
            let flat = kind.example();
            let mut spec = flat.as_object().expect("an object").clone();
            let mut nested = serde_json::Map::new();
            for &wrapper in PART_WRAPPER_FIELDS {
                if let Some(value) = spec.remove(wrapper) {
                    nested.insert(wrapper.into(), value);
                }
            }
            nested.insert("spec".into(), Value::Object(spec));
            let want: NewPart = serde_json::from_value(flat.clone()).expect("flat");
            let got: NewPart = serde_json::from_value(Value::Object(nested.clone())).unwrap_or_else(|e| panic!("{}: {e}", Value::Object(nested.clone())));
            assert_eq!(got, want, "{}", kind.as_str());
            // What it is kept as is the flat shape, either way.
            assert_eq!(serde_json::to_value(&got).expect("writes"), serde_json::to_value(&want).expect("writes"));
        }
        // A row's part as `record_rows` gives it, with what only a row
        // carries (`answer`, `asked_again`) beside it.
        let row = serde_json::json!({
            "id": "deploy",
            "required": true,
            "recommended": "go",
            "answer": null,
            "asked_again": null,
            "spec": { "kind": "choice", "question": "Ship it?", "options": [{ "id": "go", "label": "Ship", "consequence": "It goes out." }, { "id": "wait", "label": "Wait", "consequence": "Nothing moves." }], "several": false },
        });
        let part: NewPart = serde_json::from_value(row).expect("a row's part");
        assert_eq!(part.id.as_deref(), Some("deploy"));
        assert_eq!(part.recommended.as_deref(), Some("go"));
        assert!(matches!(&part.spec, PartSpec::Choice { question, options, .. } if question == "Ship it?" && options.len() == 2), "{part:?}");
        // `spec: null` is no spec: the part's own fields are read.
        let part: NewPart = serde_json::from_value(serde_json::json!({ "spec": null, "kind": "text", "question": "Where?" })).expect("null spec");
        assert_eq!(part.spec.kind(), PartKind::Text);
    }

    /// B114: a kind both flat and in `spec` is refused, naming the field
    /// outside it, never guessed; a nested spec's own error says `spec`.
    #[test]
    fn a_part_both_flat_and_nested_is_refused() {
        let refused = |part: Value| serde_json::from_value::<NewPart>(part.clone()).expect_err(&part.to_string()).to_string();
        let both = refused(serde_json::json!({ "kind": "text", "spec": { "kind": "text", "question": "Where?" } }));
        assert!(both.contains("`kind` is outside `spec`"), "{both}");
        let split = refused(serde_json::json!({ "spec": { "kind": "choice", "question": "Ship?" }, "options": [] }));
        assert!(split.contains("`options` is outside `spec`"), "{split}");
        let nested = refused(serde_json::json!({ "id": "p1", "spec": { "question": "Where?" } }));
        assert!(nested.starts_with("spec: ") && nested.contains("missing field `kind`"), "{nested}");
        let flat = refused(serde_json::json!({ "id": "p1", "question": "Where?" }));
        assert!(flat.contains("missing field `kind`") && !flat.starts_with("spec"), "{flat}");
        // A field only a row carries is no conflict.
        serde_json::from_value::<NewPart>(serde_json::json!({ "answer": null, "spec": { "kind": "text", "question": "Where?" } })).expect("a row's own field beside spec");
        // A file part's `accept` is its kind's too.
        let accept = refused(serde_json::json!({ "spec": { "kind": "file", "question": "Upload" }, "accept": [".pdf"] }));
        assert!(accept.contains("`accept` is outside `spec`"), "{accept}");
        // A part that is no object is a `NewPart`, not its wire shape.
        let string = refused(serde_json::json!("Where?"));
        assert!(string.contains("expected struct NewPart") && !string.contains("Wire"), "{string}");
    }

    /// B114: what sits on the part (`required`, `when`, `id`...) put inside
    /// `spec` is refused, naming it, never dropped unread.
    #[test]
    fn a_parts_own_field_inside_spec_is_refused() {
        let inside = |field: &str, value: Value| {
            let mut spec = serde_json::json!({ "kind": "text", "question": "Where?" });
            spec[field] = value;
            let part = serde_json::json!({ "id": "p1", "spec": spec });
            serde_json::from_value::<NewPart>(part.clone()).expect_err(&part.to_string()).to_string()
        };
        let when = serde_json::json!({ "part": "p0", "is": "yes" });
        for (field, value) in [("required", Value::Bool(false)), ("when", when), ("recommended", "x".into()), ("id", "p2".into())] {
            let error = inside(field, value);
            assert!(error.contains(&format!("`{field}` belongs on the part, outside `spec`")), "{field}: {error}");
        }
    }

    /// `ask_raise`'s tool says a `spend`'s `card`, in its own words and
    /// beside what a spend needs: `secret_card_fill` refuses an approved
    /// spend that names none, so a part written from the schema alone must
    /// be able to name it. It stays optional: a spend paid otherwise reads
    /// without one.
    #[test]
    fn ask_raise_says_a_spends_card() {
        let args = crate::command::registry().into_iter().find(|spec| spec.name == "ask.raise").expect("ask.raise is a command").args;
        let properties = &args["properties"]["parts"]["items"]["properties"];
        assert_eq!(properties["card"]["type"], "string");
        let card = properties["card"]["description"].as_str().expect("`card` is described");
        assert!(card.contains("Vault card name") && card.contains("`secret_card_fill`"), "{card}");
        let kinds = properties["kind"]["description"].as_str().expect("`kind` is described");
        assert!(kinds.contains("spend(vendor,item,amount,currency,how_often,card?)"), "{kinds}");
        assert_eq!(SPEND_SAID.split_last(), Some((&"card?", PartKind::Spend.required_fields())), "what a spend needs, then its card");
        let mut spend = PartKind::Spend.example();
        for named in [None, Some("TRAVEL_CARD")] {
            if let Some(name) = named {
                spend["card"] = name.into();
            }
            let part: NewPart = serde_json::from_value(spend.clone()).expect("reads");
            assert!(check_parts(std::slice::from_ref(&part)).is_empty(), "{spend}");
            assert!(matches!(&part.spec, PartSpec::Spend { card, .. } if card.as_deref() == named), "{spend}");
        }
    }

    /// Every field any kind of part has is named in `PART_SPEC_FIELDS`,
    /// so none is let through outside `spec` beside a nested one.
    #[test]
    fn part_spec_fields_are_every_kinds_fields() {
        let schema = serde_json::to_value(schemars::schema_for!(PartSpec)).expect("a schema");
        let mut fields: Vec<String> = schema["oneOf"]
            .as_array()
            .unwrap_or_else(|| panic!("PartSpec is a oneOf: {schema}"))
            .iter()
            .flat_map(|variant| variant["properties"].as_object().map(|p| p.keys().cloned().collect::<Vec<_>>()).unwrap_or_default())
            .filter(|field| field != "kind")
            .collect();
        // A payment provider's request's fields are in no schema: the hub's alone.
        fields.extend(SPEND_PROVIDER_FIELDS.iter().map(|f| (*f).to_owned()));
        // Nor are what the record stamps and the hub keeps of a lease.
        fields.extend(SECRET_LEASE_HUB_FIELDS.iter().map(|f| (*f).to_owned()));
        fields.push("outward_action_id".to_owned());
        fields.sort();
        fields.dedup();
        let mut named: Vec<String> = PART_SPEC_FIELDS.iter().map(|f| (*f).to_owned()).collect();
        named.sort();
        assert_eq!(fields, named);
        // A field is the part's or its kind's, never both.
        assert!(PART_WRAPPER_FIELDS.iter().all(|f| !PART_SPEC_FIELDS.contains(f) && *f != "kind"), "{PART_WRAPPER_FIELDS:?}");
    }

    fn att() -> AttachmentId {
        AttachmentId::from_ulid(ulid::Ulid::new())
    }

    fn file_part(several: bool) -> PartSpec {
        PartSpec::File { question: "Upload the statements".into(), accept: vec![".pdf".into()], several }
    }

    fn files(ids: &[&AttachmentId]) -> AnswerValue {
        AnswerValue::Files { files: ids.iter().map(|id| (*id).clone()).collect(), stored: Vec::new() }
    }

    #[test]
    fn a_file_part_needs_its_question_and_a_sane_accept() {
        let refused = |part: Value| -> Vec<String> {
            let part: NewPart = serde_json::from_value(part).unwrap();
            check_parts(&[part]).into_iter().flat_map(|r| r.missing).collect()
        };
        assert!(refused(PartKind::File.example()).is_empty());
        assert!(refused(serde_json::json!({"kind": "file", "question": "Any files?", "several": true})).is_empty());
        let missing = refused(serde_json::json!({"kind": "file", "question": "  "}));
        assert_eq!(missing, ["the `question`"]);
        for good in [vec![".pdf".to_owned(), "image/*".into(), ".csv".into(), "application/vnd.ms-excel".into()], vec!["x".repeat(FILE_ACCEPT_LEN_MOST)]] {
            assert!(refused(serde_json::json!({"kind": "file", "question": "Q?", "accept": good})).is_empty(), "{good:?}");
        }
        let long = "x".repeat(FILE_ACCEPT_LEN_MOST + 1);
        for bad in ["", "  ", ".pdf .csv", " .pdf", ".pdf,.csv", ".p\u{7}df", long.as_str()] {
            let missing = refused(serde_json::json!({"kind": "file", "question": "Q?", "accept": [".pdf", bad]}));
            assert_eq!(missing.len(), 1, "{bad:?}: {missing:?}");
            assert!(missing[0].contains("`accept` entry"), "{bad:?}: {missing:?}");
        }
        let many: Vec<String> = (0..=FILE_ACCEPT_MOST).map(|i| format!(".e{i}")).collect();
        assert_eq!(refused(serde_json::json!({"kind": "file", "question": "Q?", "accept": many})), [format!("at most {FILE_ACCEPT_MOST} entries in `accept`")]);
        let most: Vec<String> = (0..FILE_ACCEPT_MOST).map(|i| format!(".e{i}")).collect();
        assert!(refused(serde_json::json!({"kind": "file", "question": "Q?", "accept": most})).is_empty());
        // Nothing is recommended for an upload.
        assert_eq!(refused(serde_json::json!({"kind": "file", "question": "Q?", "recommended": "yes"})), ["no `recommended`"]);
        // An empty `accept` is left off the wire.
        let bare = serde_json::to_value(PartSpec::File { question: "Q?".into(), accept: Vec::new(), several: false }).unwrap();
        assert_eq!(bare, serde_json::json!({"kind": "file", "question": "Q?", "several": false}));
    }

    #[test]
    fn a_file_part_takes_uploaded_files_or_words() {
        let a = att();
        let b = att();
        let one = file_part(false);
        let several = file_part(true);
        assert_eq!(one.takes(&files(&[&a])), Ok(()));
        assert_eq!(one.takes(&files(&[&a, &b])), Err("this upload takes one file".into()));
        assert_eq!(several.takes(&files(&[&a, &b])), Ok(()));
        assert_eq!(several.takes(&files(&[])), Err("upload at least one file".into()));
        assert_eq!(one.takes(&files(&[])), Err("upload at least one file".into()));
        assert_eq!(several.takes(&files(&[&a, &b, &a])), Err("duplicate file in upload".into()));
        let ids: Vec<AttachmentId> = (0..=FILE_PART_MOST).map(|_| att()).collect();
        let too_many: Vec<&AttachmentId> = ids.iter().collect();
        assert_eq!(several.takes(&files(&too_many)), Err(format!("upload at most {FILE_PART_MOST} files")));
        assert_eq!(several.takes(&files(&too_many[..FILE_PART_MOST])), Ok(()));
        // Words still answer it; anything else is refused, saying what it takes.
        assert_eq!(one.takes(&AnswerValue::Text { text: "I don't have it yet.".into() }), Ok(()));
        for wrong in [AnswerValue::Yes, AnswerValue::No, AnswerValue::GIVEN, AnswerValue::Chosen { options: vec!["x".into()] }] {
            assert_eq!(one.takes(&wrong), Err("a `file` part takes `files` with uploaded attachment ids, or `text` with words in it".into()));
        }
        // No other kind takes files.
        for kind in PartKind::ALL.into_iter().filter(|k| *k != PartKind::File) {
            let part: NewPart = serde_json::from_value(kind.example()).unwrap();
            let why = part.spec.takes(&files(&[&a])).unwrap_err();
            assert!(why.contains(&format!("`{}` part takes", kind.as_str())), "{why}");
        }
    }

    /// B28: a `secret` part's value rides in `given` only on its way to the
    /// hub's key store: it is never written, in no schema, and not shown by
    /// `Debug`; the name the hub kept it under is written, and a caller's
    /// command told again reads the same without it.
    #[test]
    fn a_secret_is_never_written_shown_or_offered_and_only_its_kept_name_is() {
        const VALUE: &str = "ghp_never-written-0123456789";
        let pasted: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "given", "secret": VALUE })).unwrap();
        assert!(pasted.carries_secret() && pasted.hub_filled());
        assert_eq!(serde_json::to_value(&pasted).unwrap(), serde_json::json!({ "kind": "given" }));
        assert!(!format!("{pasted:?}").contains(VALUE), "{pasted:?}");
        let saved: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "given", "saved": "deploy-key" })).unwrap();
        assert!(saved.carries_secret());
        assert_eq!(serde_json::to_value(&saved).unwrap(), serde_json::json!({ "kind": "given" }));
        let mut taken = pasted.clone();
        let (value, name) = taken.take_secret();
        assert_eq!((value.map(|v| v.into_inner()), name), (Some(VALUE.to_owned()), None));
        assert_eq!(taken, AnswerValue::GIVEN);
        // Kept: the name is written; a bare `given` reads as it always did.
        let kept = AnswerValue::kept_as("github-token");
        assert_eq!(serde_json::to_value(&kept).unwrap(), serde_json::json!({ "kind": "given", "kept": "github-token" }));
        assert_eq!(serde_json::from_value::<AnswerValue>(serde_json::json!({ "kind": "given" })).unwrap(), AnswerValue::GIVEN);
        let mut cleared = kept.clone();
        cleared.clear_hub_filled();
        assert_eq!(cleared, AnswerValue::GIVEN);
        // New: written so, and the hub's to say alone.
        let new = AnswerValue::kept_new("github-token");
        assert!(new.fresh() && new.hub_filled() && !kept.fresh());
        assert_eq!(serde_json::to_value(&new).unwrap(), serde_json::json!({ "kind": "given", "kept": "github-token", "fresh": true, "how_kept": "saved" }));
        // How it was kept, written so; and the hub's to say alone.
        let replaced = AnswerValue::kept_how("github-token", HowKept::Replaced);
        assert!(!replaced.fresh() && replaced.hub_filled());
        assert_eq!(serde_json::to_value(&replaced).unwrap(), serde_json::json!({ "kind": "given", "kept": "github-token", "how_kept": "replaced" }));
        assert_eq!(serde_json::to_value(AnswerValue::kept_how("deploy-key", HowKept::UsedSaved)).unwrap()["how_kept"], "used_saved");
        let said: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "given", "how_kept": "saved" })).unwrap();
        assert!(said.hub_filled());
        let mut cleared = replaced.clone();
        cleared.clear_kept();
        assert_eq!(cleared, AnswerValue::GIVEN);
        // `replace`: the member's word, read once and never written.
        let replacing: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "given", "secret": VALUE, "replace": true })).unwrap();
        assert!(replacing.replaces() && replacing.carries_secret());
        assert_eq!(serde_json::to_value(&replacing).unwrap(), serde_json::json!({ "kind": "given" }));
        let mut taken = replacing.clone();
        let _ = taken.take_secret();
        assert_eq!(taken, AnswerValue::GIVEN, "taken with its value");
        let said: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "given", "fresh": true })).unwrap();
        assert!(said.hub_filled());
        let mut cleared = new.clone();
        cleared.clear_kept();
        assert_eq!(cleared, AnswerValue::GIVEN);
        // No schema offers any of them.
        let schema = serde_json::to_string(&schemars::schema_for!(AnswerValue)).unwrap();
        for never in ["\"kept\"", "\"saved\"", "\"secret\"", "\"fresh\"", "\"how_kept\"", "\"replace\"", "\"kept_for\""] {
            assert!(!schema.contains(never), "{never}: {schema}");
        }
        // Told again, a command reads the same whatever the hub filled in.
        let answer = |value: AnswerValue| crate::command::Command::AskAnswer(crate::command::AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: AskId::from_ulid(ulid::Ulid::nil()), part: "p1".into(), value, note: String::new(), through: "web".into(), expect_rev: None });
        let sent = answer(pasted.clone());
        assert_eq!(sent.as_sent().into_owned(), answer(AnswerValue::GIVEN));
        assert_eq!(answer(kept).as_sent().into_owned(), answer(AnswerValue::GIVEN));
        assert_eq!(answer(new).as_sent().into_owned(), answer(AnswerValue::GIVEN));
        assert!(!format!("{sent:?}").contains(VALUE));
    }

    /// P2-3: whose work a `secret` part's answer lends its secret to is
    /// pinned on the answer, tagged so the workspace said is never an
    /// answer kept before it was written; the hub's to fill alone (a caller
    /// saying it is hub-filled and cleared), in no schema, and taken only
    /// by a `secret` part.
    #[test]
    fn a_secret_answers_kept_for_is_pinned_tagged_hub_filled_and_secret_only() {
        let project: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap();
        // Written tagged: the workspace said, a project named, and none.
        let in_project = AnswerValue::kept_how_for("b-key", HowKept::UsedSaved, Some(project.clone()));
        assert_eq!(in_project.kept_for(), Some(&KeptFor::Project { project: project.clone() }));
        assert_eq!(in_project.kept_for().and_then(KeptFor::project), Some(&project));
        assert_eq!(
            serde_json::to_value(&in_project).unwrap(),
            serde_json::json!({ "kind": "given", "kept": "b-key", "how_kept": "used_saved", "kept_for": { "kind": "project", "project": project.to_string() } })
        );
        let in_workspace = AnswerValue::kept_how_for("w-key", HowKept::Saved, None);
        assert_eq!(in_workspace.kept_for(), Some(&KeptFor::Workspace {}));
        assert_eq!(in_workspace.kept_for().and_then(KeptFor::project), None);
        assert_eq!(serde_json::to_value(&in_workspace).unwrap()["kept_for"], serde_json::json!({ "kind": "workspace" }));
        let legacy = AnswerValue::kept_how("b-key", HowKept::UsedSaved);
        assert_eq!(legacy.kept_for(), None);
        assert!(serde_json::to_value(&legacy).unwrap().get("kept_for").is_none());
        // Read back as written; one kept before it existed reads as none.
        for value in [&in_project, &in_workspace, &legacy] {
            assert_eq!(&serde_json::from_value::<AnswerValue>(serde_json::to_value(value).unwrap()).unwrap(), value);
        }
        assert!(serde_json::from_value::<AnswerValue>(serde_json::json!({ "kind": "given", "kept": "b-key", "kept_for": { "kind": "everyone" } })).is_err());
        assert!(serde_json::from_value::<AnswerValue>(serde_json::json!({ "kind": "given", "kept": "b-key", "kept_for": { "kind": "project", "project": "nope" } })).is_err());
        assert!(serde_json::from_value::<AnswerValue>(serde_json::json!({ "kind": "given", "kept": "b-key", "kept_for": { "kind": "project" } })).is_err());
        // A field it does not know fails it closed, never the workspace's.
        assert!(serde_json::from_value::<KeptFor>(serde_json::json!({ "kind": "workspace", "project": project.to_string() })).is_err());
        assert!(serde_json::from_value::<KeptFor>(serde_json::json!({ "kind": "workspace", "anything": true })).is_err());
        assert!(serde_json::from_value::<KeptFor>(serde_json::json!({ "kind": "project", "project": project.to_string(), "also": "workspace" })).is_err());
        assert!(serde_json::from_value::<AnswerValue>(serde_json::json!({ "kind": "given", "kept": "b-key", "kept_for": { "kind": "workspace", "project": project.to_string() } })).is_err());
        assert_eq!(serde_json::from_value::<KeptFor>(serde_json::json!({ "kind": "workspace" })).unwrap(), KeptFor::Workspace {});
        assert_eq!(KeptFor::of(None), KeptFor::Workspace {});
        assert_eq!(KeptFor::of(Some(project.clone())), KeptFor::Project { project: project.clone() });
        // A caller saying it alone is hub-filled, and cleared with the rest.
        let forged: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "given", "kept_for": { "kind": "workspace" } })).unwrap();
        assert!(forged.hub_filled() && forged.kept().is_none());
        let mut cleared = forged.clone();
        cleared.clear_kept();
        assert_eq!(cleared, AnswerValue::GIVEN);
        assert!(!cleared.hub_filled());
        let mut cleared = in_project.clone();
        cleared.clear_hub_filled();
        assert_eq!(cleared, AnswerValue::GIVEN);
        // Told again, a command reads the same without it.
        let answer = |value: AnswerValue| crate::command::Command::AskAnswer(crate::command::AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: AskId::from_ulid(ulid::Ulid::nil()), part: "p1".into(), value, note: String::new(), through: "web".into(), expect_rev: None });
        assert_eq!(answer(forged.clone()).as_sent().into_owned(), answer(AnswerValue::GIVEN));
        assert_eq!(answer(in_project.clone()).as_sent().into_owned(), answer(AnswerValue::GIVEN));
        // Taken only by a `secret` part: a private or connect part refuses it.
        let secret: NewPart = serde_json::from_value(PartKind::Secret.example()).unwrap();
        assert_eq!(secret.spec.takes(&in_project), Ok(()));
        assert_eq!(secret.spec.takes(&in_workspace), Ok(()));
        assert!(secret.spec.takes(&forged).is_err(), "a secret part's kept_for with no kept name");
        for kind in [PartKind::Private, PartKind::Connect] {
            let part: NewPart = serde_json::from_value(kind.example()).unwrap();
            assert_eq!(part.spec.takes(&AnswerValue::GIVEN), Ok(()), "{kind:?}");
            assert!(part.spec.takes(&forged).is_err(), "{kind:?}");
        }
    }

    /// Track 3: a `secret` part's optional `scope`, flat on the part as
    /// every field of its kind is; left out, it is written as it was.
    #[test]
    fn a_secret_parts_scope_is_read_flat_and_left_out_when_not_said() {
        let part: NewPart = serde_json::from_value(serde_json::json!({ "kind": "secret", "name": "GH_TOKEN", "what": "A token", "scope": "workspace" })).unwrap();
        assert!(matches!(part.spec, PartSpec::Secret { scope: Some(SecretAskScope::Workspace), .. }), "{:?}", part.spec);
        assert!(check_parts(std::slice::from_ref(&part)).is_empty());
        let part: NewPart = serde_json::from_value(serde_json::json!({ "kind": "secret", "name": "GH_TOKEN", "what": "A token", "scope": "project" })).unwrap();
        assert!(matches!(part.spec, PartSpec::Secret { scope: Some(SecretAskScope::Project), .. }));
        let plain: NewPart = serde_json::from_value(PartKind::Secret.example()).unwrap();
        assert!(matches!(plain.spec, PartSpec::Secret { scope: None, .. }));
        assert!(serde_json::to_value(&plain.spec).unwrap().get("scope").is_none());
        assert!(serde_json::from_value::<NewPart>(serde_json::json!({ "kind": "secret", "name": "X", "what": "A token", "scope": "everyone" })).is_err());
    }

    #[test]
    fn a_secret_part_takes_only_the_name_the_hub_kept_or_words() {
        let part: NewPart = serde_json::from_value(PartKind::Secret.example()).unwrap();
        assert_eq!(part.spec.takes(&AnswerValue::kept_as("github-token")), Ok(()));
        assert_eq!(part.spec.takes(&AnswerValue::GIVEN), Err(SECRET_GIVEN_HOW.into()));
        let pasted: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "given", "secret": "x" })).unwrap();
        assert_eq!(part.spec.takes(&pasted), Err(SECRET_GIVEN_HOW.into()));
        assert!(part.spec.takes(&AnswerValue::kept_as("has a space")).is_err());
        assert!(part.spec.takes(&AnswerValue::Yes).is_err());
        assert_eq!(part.spec.takes(&AnswerValue::Text { text: "Use the deploy key instead.".into() }), Ok(()));
        // Never a name the hub keeps for itself, though the hub filled it.
        assert_eq!(part.spec.takes(&AnswerValue::kept_as("api:openrouter")), Err(SECRET_GIVEN_HOW.into()));
        assert_eq!(part.spec.takes(&AnswerValue::kept_new("Signin:claude")), Err(SECRET_GIVEN_HOW.into()));
        // No other kind takes a kept key, nor a value on its way.
        for kind in PartKind::ALL.into_iter().filter(|k| *k != PartKind::Secret) {
            let other: NewPart = serde_json::from_value(kind.example()).unwrap();
            assert!(other.spec.takes(&AnswerValue::kept_as("github-token")).is_err(), "{}", kind.as_str());
            assert!(other.spec.takes(&pasted).is_err(), "{}", kind.as_str());
        }
        // Names: none the hub keeps for itself, in any case.
        for own in ["signin:x", "SIGNIN:x", "pill-router:key", "api:openrouter", "sandbox_thread:t", "dictation:openai", "account:Claude", "remote_mcp:better-stack:default", "REMOTE_MCP:x", "lease:slse_1", "Lease:x"] {
            assert!(secret_name_reserved(own), "{own}");
        }
        for fine in ["github-token", "GITHUB_TOKEN", "deploy/key", "my-api:key"] {
            assert!(!secret_name_reserved(fine) && secret_name_ok(fine), "{fine}");
        }
        assert!(setup_url_ok("https://github.com/settings/tokens") && setup_url_ok("HTTPS://example.com") && setup_url_ok("https://example.com:8443/x"));
        for bad in [
            "http://github.com",
            "https://",
            "https:///path",
            "ftp://x",
            "https://a b",
            "javascript:alert(1)",
            "https://github.com@evil.example/tokens",
            "https://user:pw@github.com/",
            "https://github.com\\@evil.example/",
            "https://:443/x",
        ] {
            assert!(!setup_url_ok(bad), "{bad}");
        }
        assert!(env_name_ok("GITHUB_TOKEN") && env_name_ok("_X1"));
        for bad in ["", "1X", "A-B", "A B", "é"] {
            assert!(!env_name_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn files_keep_what_the_hub_stored_off_the_schema_and_out_of_a_replay() {
        let schema = serde_json::to_string(&schemars::schema_for!(AnswerValue)).unwrap();
        assert!(schema.contains("\"files\"") && !schema.contains("stored"), "{schema}");
        let id = att();
        let value: AnswerValue = serde_json::from_value(serde_json::json!({"kind": "files", "files": [id.as_str()]})).unwrap();
        assert_eq!(value, files(&[&id]));
        assert!(!value.has_stored());
        assert_eq!(serde_json::to_value(&value).unwrap(), serde_json::json!({"kind": "files", "files": [id.as_str()]}));
    }

    /// S5a follow-up: an ask keeps only what a reader shows of an uploaded
    /// file. An answer kept before with the hub's whole record of it (where
    /// it is kept, its hash, class, size in pixels, place, derivatives)
    /// still reads, and is written back with `id`, `name`, `mime` and
    /// `size` alone: the names the app reads.
    #[test]
    fn stored_files_keep_only_what_a_reader_shows_and_read_what_was_kept_before() {
        let id = att();
        let meta = crate::assistant::AttachmentMeta { pages: None, encrypted: false,
            id: id.clone(),
            sha256: "ab".repeat(32),
            size: 248_000,
            mime: "image/png".into(),
            declared_mime: Some("image/x-png".into()),
            name: "receipt.png".into(),
            class: crate::assistant::AttachmentClass::Image,
            dims: Some((640, 480)),
            runs_at: Some(crate::assistant::RunsAt::Node(crate::NodeId::from_ulid(ulid::Ulid::new()))),
            path: format!("/var/pill/uploads/{id}/receipt.png"),
            derivatives: vec![crate::assistant::Derivative { purpose: "preview".into(), mime: "image/webp".into(), sha256: "cd".repeat(32), path: "/var/pill/uploads/preview.webp".into(), size: 12 }],
        };
        // As an answer kept it before: the hub's whole record of the file.
        let legacy = serde_json::json!({ "kind": "files", "files": [id.as_str()], "stored": [serde_json::to_value(&meta).unwrap()] });
        for internal in ["path", "sha256", "declared_mime", "class", "dims", "runs_at", "derivatives"] {
            assert!(legacy["stored"][0].get(internal).is_some(), "the old shape has {internal}: {legacy}");
        }
        let value: AnswerValue = serde_json::from_value(legacy).expect("an answer kept before reads");
        let file = StoredFile { id: id.clone(), name: "receipt.png".into(), mime: "image/png".into(), size: 248_000 };
        assert_eq!(StoredFile::from(&meta), file);
        assert_eq!(value, AnswerValue::Files { files: vec![id.clone()], stored: vec![file.clone()] });
        assert!(value.has_stored());
        let written = serde_json::to_value(&value).unwrap();
        let kept = written["stored"][0].as_object().expect("one file kept");
        let mut keys: Vec<&str> = kept.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["id", "mime", "name", "size"], "{written}");
        assert_eq!(written["stored"][0], serde_json::json!({ "id": id.as_str(), "name": "receipt.png", "mime": "image/png", "size": 248_000 }));
        let text = written.to_string();
        for internal in ["/var/pill", "sha256", "declared_mime", "derivatives", "runs_at", "\"class\"", "\"dims\"", "\"path\""] {
            assert!(!text.contains(internal), "{internal} never rides on an ask: {text}");
        }
        assert_eq!(serde_json::from_value::<AnswerValue>(written).unwrap(), value, "what is written reads back");
        let mut cleared = value;
        cleared.clear_stored();
        assert_eq!(cleared, files(&[&id]));
    }

    /// A `model` part: its question on one line, a suggestion that names a
    /// model within bounds, and an answer that picks one (or "Use default"
    /// where it is allowed), or words.
    #[test]
    fn a_model_part_is_checked_as_raised_and_as_answered() {
        let part = |v: serde_json::Value| -> NewPart { serde_json::from_value(v).unwrap() };
        let fine = part(PartKind::Model.example());
        assert!(check_parts(std::slice::from_ref(&fine)).is_empty());
        for (bad, says) in [
            (serde_json::json!({ "kind": "model", "question": " " }), "the `question`"),
            (serde_json::json!({ "kind": "model", "question": "Which?\nReally?" }), "one line"),
            (serde_json::json!({ "kind": "model", "question": "x".repeat(BRIEF_LINE_MOST + 1) }), "at most"),
            (serde_json::json!({ "kind": "model", "question": "Which?", "why": "a\u{0007}" }), "`why`"),
            (serde_json::json!({ "kind": "model", "question": "Which?", "suggested": { "model": "  " } }), "`suggested`"),
            (serde_json::json!({ "kind": "model", "question": "Which?", "suggested": { "model": "m".repeat(MODEL_NAME_MOST + 1) } }), "`suggested`"),
            (serde_json::json!({ "kind": "model", "question": "Which?", "suggested": { "model": "m", "effort": "e".repeat(MODEL_FIELD_MOST + 1) } }), "`effort`"),
            (serde_json::json!({ "kind": "model", "question": "Which?", "suggested": { "model": "m", "harness": "a\tb" } }), "`harness`"),
        ] {
            let refusals = check_parts(&[part(bad.clone())]);
            assert_eq!(refusals.len(), 1, "{bad}");
            assert!(refusals[0].missing.iter().any(|m| m.contains(says)), "{bad}: {:?}", refusals[0].missing);
        }
        let picked = |model: &str| AnswerValue::Model { model: Some(crate::command::RoleModel { model: model.into(), harness: None, effort: None, speed: None, source: None }) };
        assert_eq!(fine.spec.takes(&picked("gpt-6.1-terra")), Ok(()));
        assert!(fine.spec.takes(&picked(" ")).is_err());
        assert!(fine.spec.takes(&AnswerValue::Model { model: None }).unwrap_err().contains("Use default"));
        assert_eq!(fine.spec.takes(&AnswerValue::Text { text: "Whatever is cheapest".into() }), Ok(()));
        assert!(fine.spec.takes(&AnswerValue::Yes).unwrap_err().contains("`model`"));
        let clearable = part(serde_json::json!({ "kind": "model", "question": "Which?", "allow_clear": true }));
        assert_eq!(clearable.spec.takes(&AnswerValue::Model { model: None }), Ok(()));
        // No other kind takes a model.
        let text = part(PartKind::Text.example());
        assert!(text.spec.takes(&picked("m")).is_err());
        // Its wire shape: a picked model, and "Use default" as no model.
        assert_eq!(serde_json::to_value(AnswerValue::Model { model: None }).unwrap(), serde_json::json!({ "kind": "model" }));
        let read: AnswerValue = serde_json::from_value(serde_json::json!({ "kind": "model", "model": { "model": "m", "effort": "high" } })).unwrap();
        assert_eq!(read, AnswerValue::Model { model: Some(crate::command::RoleModel { model: "m".into(), harness: None, effort: Some("high".into()), speed: None, source: None }) });
    }

    /// A card saved on file (`card_save`) names its card, its merchant and
    /// why, each on one line of words that read as they are; it takes a yes,
    /// a no or words, recommends nothing, is the member's alone and is never
    /// swept. It names no site and no amount: neither would be held to.
    #[test]
    fn a_card_save_part_is_held_to_plain_lines_and_a_yes_or_a_no() {
        use crate::vault::{CARD_SAVE_PURPOSE_MOST, CARD_SAVE_TERMS_MOST, CARD_SAVE_VENDOR_MOST};
        let part = |extra: Value| -> NewPart {
            let mut part = serde_json::json!({ "kind": "card_save", "card": "TRAVEL_CARD", "vendor": "Example Cloud", "purpose": "Keep the workspace running" });
            part.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value(part).unwrap()
        };
        let missing = |extra: Value| check_parts(&[part(extra)]).into_iter().flat_map(|refusal| refusal.missing).collect::<Vec<_>>();
        for fine in [
            serde_json::json!({}),
            serde_json::json!({ "card": " TRAVEL_CARD " }),
            serde_json::json!({ "vendor": "v".repeat(CARD_SAVE_VENDOR_MOST), "purpose": "p".repeat(CARD_SAVE_PURPOSE_MOST), "billing_terms": "t".repeat(CARD_SAVE_TERMS_MOST) }),
            serde_json::json!({ "vendor": "Café Zürich \u{2014} 東京" }),
            // Blank is none said.
            serde_json::json!({ "billing_terms": "  " }),
        ] {
            assert_eq!(missing(fine.clone()), Vec::<String>::new(), "{fine}");
        }
        let mut bad = vec![
            (serde_json::json!({ "card": "" }), "`card`"),
            (serde_json::json!({ "card": "two words" }), "`card`"),
            (serde_json::json!({ "vendor": "  " }), "`vendor`"),
            (serde_json::json!({ "vendor": "v".repeat(CARD_SAVE_VENDOR_MOST + 1) }), "`vendor`"),
            (serde_json::json!({ "purpose": "" }), "`purpose`"),
            (serde_json::json!({ "purpose": "p".repeat(CARD_SAVE_PURPOSE_MOST + 1) }), "`purpose`"),
            (serde_json::json!({ "billing_terms": "t".repeat(CARD_SAVE_TERMS_MOST + 1) }), "`billing_terms`"),
        ];
        for mark in ['\n', '\t', '\u{7}', '\u{202E}', '\u{2066}', '\u{200B}', '\u{FEFF}', '\u{2028}', '\u{85}'] {
            for (field, says) in [("vendor", "`vendor`"), ("purpose", "`purpose`"), ("billing_terms", "`billing_terms`")] {
                bad.push((serde_json::json!({ field: format!("Bupa{mark}only") }), says));
            }
        }
        for (extra, says) in bad {
            let said = missing(extra.clone());
            assert_eq!(said.len(), 1, "{extra}: {said:?}");
            assert!(said[0].contains(says), "{extra}: {said:?}");
        }
        assert_eq!(missing(serde_json::json!({ "recommended": "yes" })), ["no `recommended`"]);

        let spec = part(serde_json::json!({})).spec;
        assert!(spec.acts() && spec.members_alone() && !spec.names_spend_provider() && spec.names_hub_only().is_none() && spec.outward_kind_on_yes().is_none());
        for taken in [AnswerValue::Yes, AnswerValue::No, AnswerValue::Text { text: "Use the other card".into() }] {
            assert_eq!(spec.takes(&taken), Ok(()));
        }
        for refused in [AnswerValue::Always { limits: Limits::default() }, AnswerValue::GIVEN, AnswerValue::Chosen { options: vec!["yes".into()] }] {
            assert!(spec.takes(&refused).is_err(), "{refused:?}");
        }
        // What it does not hold is not kept, so nothing shows it as checked.
        let kept = serde_json::to_value(part(serde_json::json!({ "target": "pay.example.com", "amount": 0, "currency": "EUR" })).spec).unwrap();
        assert_eq!(kept, serde_json::json!({ "kind": "card_save", "card": "TRAVEL_CARD", "vendor": "Example Cloud", "purpose": "Keep the workspace running" }));
        assert!(!serde_json::to_string(&schemars::schema_for!(PartSpec)).unwrap().contains("CardSaveSpec"));
    }

    /// A purchase is never for nothing: `card_save` is what saves a card.
    #[test]
    fn a_spends_amount_is_above_zero_still() {
        for (amount, good) in [(-1, false), (0, false), (1, true)] {
            let mut part = PartKind::Spend.example();
            part["amount"] = serde_json::json!(amount);
            assert_eq!(check_parts(&[serde_json::from_value(part).unwrap()]).is_empty(), good, "{amount}");
        }
    }

    /// A `text` part may start filled (`initial`) with a hint when empty
    /// (`placeholder`): bounded, never beside `recommended`, and on one line
    /// unless the part is written on several.
    #[test]
    fn a_text_part_takes_an_initial_proposal_and_a_placeholder() {
        let part = |v: serde_json::Value| -> NewPart { serde_json::from_value(v).unwrap() };
        let fine = part(serde_json::json!({ "kind": "text", "question": "The release note?", "multiline": true, "initial": "Faster sync.\n\tAnd more.", "placeholder": "One line per change" }));
        assert!(check_parts(&[fine]).is_empty());
        for (bad, says) in [
            (serde_json::json!({ "kind": "text", "question": "Q", "initial": "Two\nlines" }), "`initial` on one line"),
            (serde_json::json!({ "kind": "text", "question": "Q", "multiline": true, "initial": "nul\u{0000}" }), "`initial` with no control"),
            (serde_json::json!({ "kind": "text", "question": "Q", "initial": "x".repeat(EDIT_TEXT_MOST + 1) }), "at most 16000"),
            (serde_json::json!({ "kind": "text", "question": "Q", "placeholder": "a\nb" }), "`placeholder` on one line"),
            (serde_json::json!({ "kind": "text", "question": "Q", "placeholder": "x".repeat(BRIEF_LINE_MOST + 1) }), "`placeholder` of at most"),
            (serde_json::json!({ "kind": "text", "question": "Q", "initial": "Draft", "recommended": "Draft" }), "beside `initial`"),
        ] {
            let refusals = check_parts(&[part(bad.clone())]);
            assert_eq!(refusals.len(), 1, "{bad}");
            assert!(refusals[0].missing.iter().any(|m| m.contains(says)), "{bad}: {:?}", refusals[0].missing);
        }
        // Left out, neither is written: a text part reads as before.
        let plain = serde_json::to_value(&part(PartKind::Text.example()).spec).unwrap();
        assert!(plain.get("initial").is_none() && plain.get("placeholder").is_none(), "{plain}");
    }

    /// A whole project's setup is never a `change` an ask is raised with
    /// (`project.propose` raises it), and no schema offers it.
    #[test]
    fn a_project_setup_is_raised_elsewhere() {
        assert!(CHANGES_RAISED_ELSEWHERE.contains(&"project_setup"));
        let format = ask_parts_format().to_string();
        assert!(!format.contains("\"project_setup\""), "ask_parts offers project_setup");
        assert!(format.contains("\"model\"") && format.contains("suggested"));
    }

    /// NI-P3 residual: a lease's host that a resolver reads as an IPv4
    /// address in a form not canonical (one number, fewer than four parts,
    /// octal or hex) is refused; canonical addresses and real names stay.
    #[test]
    fn a_lease_host_in_a_non_canonical_numeric_form_is_refused() {
        for host in ["2130706433", "127.1", "0177.0.0.1", "0x7f.1", "0x7f000001", "0x7F.0.0.1", "127.0.1", "10.0.0.010", "1.2.3.0x4", "a.0x", "api.example.123", "2130706433:443", "127.1:8200", "0x7f000001:80"] {
            assert_eq!(target_host_checked(host), None, "{host}");
        }
        for (host, canonical) in [
            ("127.0.0.1", "127.0.0.1"),
            ("10.0.0.1:8200", "10.0.0.1:8200"),
            ("[::1]:8200", "[::1]:8200"),
            ("[::ffff:127.0.0.1]", "[::ffff:127.0.0.1]"),
            // One IPv6 address, one form, however it was written.
            ("[0:0:0:0:0:ffff:7f00:1]", "[::ffff:127.0.0.1]"),
            ("[::FFFF:7F00:1]:8200", "[::ffff:127.0.0.1]:8200"),
            ("[0:0:0:0:0:0:0:1]:443", "[::1]:443"),
            ("[2001:0DB8:0000:0000:0000:0000:0000:0001]", "[2001:db8::1]"),
            ("API.Cloudflare.com:443", "api.cloudflare.com:443"),
            ("vault.internal", "vault.internal"),
            ("1password.com", "1password.com"),
            ("0x7f.example.com", "0x7f.example.com"),
            ("123.example.com", "123.example.com"),
            ("localhost", "localhost"),
            // One port, one form.
            ("api.cloudflare.com:0443", "api.cloudflare.com:443"),
            ("[::1]:0443", "[::1]:443"),
            ("10.0.0.1:000008200", "10.0.0.1:8200"),
            ("localhost:65535", "localhost:65535"),
        ] {
            assert_eq!(target_host_checked(host).as_deref(), Some(canonical), "{host}");
            assert_eq!(target_host_checked(canonical).as_deref(), Some(canonical), "{host}: canonical stays");
        }
        for host in ["[::1", "[::1]x", "[::1]:", "[::1]:0", "[::1%eth0]", "[127.0.0.1]", "[]", "::1"] {
            assert_eq!(target_host_checked(host), None, "{host}");
        }
        for host in ["localhost:", "localhost:0", "localhost:0000", "localhost:65536", "localhost:065536", "localhost:+443", "localhost:-1", "localhost:4 43", "localhost:443:443", ":443"] {
            assert_eq!(target_host_checked(host), None, "{host}");
        }
    }

    /// A lease is for one host: a wildcard, written as one or as the
    /// unspecified address in any form, is refused.
    #[test]
    fn a_lease_host_is_never_a_wildcard() {
        for host in ["*", "*.example.com", "*:443", "0.0.0.0", "0.0.0.0:8200", "[::]", "[::]:8200", "[0:0:0:0:0:0:0:0]", "[::0.0.0.0]:443", "[::ffff:0.0.0.0]", "[::ffff:0:0]:443"] {
            assert_eq!(target_host_checked(host), None, "{host}");
        }
        for host in ["0.0.0.1", "[::1]", "[::ffff:0.0.0.1]"] {
            assert_eq!(target_host_checked(host).as_deref(), Some(host), "{host}");
        }
    }

    /// Every one-line field refuses what splits a line for some reader:
    /// controls, and the Unicode line and paragraph separators. Text of
    /// several lines (a body) keeps its breaks, those two among them.
    #[test]
    fn a_one_line_field_refuses_unicode_line_separators() {
        for bad in ["two\u{2028}lines", "two\u{2029}paragraphs", "\u{2028}lead", "trail\u{2029}", "next\u{85}line", "two\nlines", "a\ttab"] {
            assert!(!plain_ok(bad, 100, false, true), "{bad:?}");
            assert!(!plain_ok(bad, 100, false, false), "{bad:?}: nor in one that may be blank");
        }
        assert!(plain_ok("Plain words, caf\u{E9}", 100, false, true));
        assert!(plain_ok("two\u{2028}lines\nand\u{2029}more", 100, true, true));
        // As the parts raise them: recipients, a pre-flight's lines, a lease's.
        let ok = |spec: &serde_json::Value| check_parts(&[serde_json::from_value::<NewPart>(spec.clone()).unwrap()]).is_empty();
        let draft = serde_json::json!({ "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "cc": ["sam@supplier.example"], "subject": "Hello", "body": "Hi", "integration_id": "gmail", "profile": "Work" });
        let preflight = serde_json::json!({
            "kind": "preflight_approval", "category": "finance", "action": "Post the entry", "target": "Xero", "undo": "Void it", "integration_id": "xero",
            "line_items": [{ "description": "Hosting", "account": "6100", "debit": 12000 }, { "description": "Bank", "account": "1000", "credit": 12000 }],
            "totals": { "currency": "EUR", "debit_total": 12000, "credit_total": 12000 }, "chips": [{ "label": "Balanced", "value": "yes", "tone": "ok" }]
        });
        let lease = serde_json::json!({ "kind": "secret_lease", "vault_integration": "bitwarden", "item_name": "API token", "target_host": "api.cloudflare.com", "ttl_secs": 900, "why": "Purge the cache", "item_ref": "ref" });
        for (spec, fields) in [
            (&draft, &["/to/0", "/cc/0", "/profile"][..]),
            (&preflight, &["/action", "/target", "/undo", "/line_items/0/description", "/line_items/0/account", "/chips/0/label", "/chips/0/value"][..]),
            (&lease, &["/item_name", "/why", "/item_ref"][..]),
        ] {
            assert!(ok(spec), "the premise: {spec}");
            for field in fields {
                for mark in ['\u{2028}', '\u{2029}'] {
                    let mut bad = spec.clone();
                    let value = bad.pointer_mut(field).unwrap();
                    *value = serde_json::json!(format!("{}{mark}more", value.as_str().unwrap()));
                    assert!(!ok(&bad), "{field} with {mark:?}");
                }
            }
        }
    }

    /// A lease that says no length lasts four hours, as what the Vault
    /// password unlocks does; one that says a length is held to its bounds.
    #[test]
    fn a_lease_lasts_four_hours_unless_it_says_otherwise() {
        assert_eq!(i64::from(LEASE_TTL_DEFAULT) * 1_000, crate::vault::VAULT_UNLOCK_TTL_MS);
        let lease = |ttl_secs: Option<Value>| {
            let mut part = PartKind::SecretLease.example();
            part.as_object_mut().unwrap().remove("ttl_secs");
            if let Some(ttl_secs) = ttl_secs {
                part["ttl_secs"] = ttl_secs;
            }
            serde_json::from_value::<NewPart>(part)
        };
        let lasts = |part: &NewPart| if let PartSpec::SecretLease { ttl_secs, .. } = &part.spec { *ttl_secs } else { panic!("a lease") };
        let unsaid = lease(None).unwrap();
        assert_eq!((lasts(&unsaid), check_parts(std::slice::from_ref(&unsaid)).len()), (14_400, 0));
        for said in [60, 300, 900, 14_400, 86_400] {
            let part = lease(Some(said.into())).unwrap();
            assert_eq!((lasts(&part), check_parts(std::slice::from_ref(&part)).len()), (said, 0));
        }
        for bad in [0, 59, 86_401] {
            let refused = check_parts(&[lease(Some(bad.into())).unwrap()]);
            assert_eq!(refused.len(), 1, "{bad}");
        }
        assert!(lease(Some(Value::Null)).is_err(), "null is no length");
    }

    /// A lease's `env` is one a run may be given it as, checked as it is
    /// asked for: `integration_exec` and `job_start` take names in capitals
    /// alone, so one in lower case would be approved and never used.
    #[test]
    fn a_lease_names_its_variable_in_capitals() {
        let missing = |env: Value| -> Vec<String> {
            let mut part = PartKind::SecretLease.example();
            part["env"] = env;
            let part: NewPart = serde_json::from_value(part).unwrap();
            check_parts(&[part]).into_iter().flat_map(|refusal| refusal.missing).collect()
        };
        let longest = "A".repeat(SECRET_ENV_MOST);
        for fine in [Value::Null, "API_TOKEN".into(), "_X1".into(), longest.clone().into()] {
            assert_eq!(missing(fine.clone()), Vec::<String>::new(), "{fine}");
        }
        for bad in ["api_token", "Api_Token", "API_TOKEn", "1X", "A-B", " API_TOKEN", "", &format!("{longest}A")] {
            let missing = missing(bad.into());
            assert!(matches!(&missing[..], [one] if one.contains("in capitals")), "{bad:?}: {missing:?}");
        }
    }

    /// `#85100`: nor is one asked for that every run it may go to refuses.
    /// Lent to one integration, only its program takes it; lent to none, a
    /// job may too, whose command reads any name but a reserved one.
    #[test]
    fn a_lease_names_no_variable_every_run_refuses() {
        let missing = |target: Option<&str>, env: &str| -> Vec<String> {
            let mut part = PartKind::SecretLease.example();
            part["env"] = env.into();
            if let Some(target) = target {
                part["target_integration"] = target.into();
            }
            let part: NewPart = serde_json::from_value(part).unwrap();
            check_parts(&[part]).into_iter().flat_map(|refusal| refusal.missing).collect()
        };
        for env in ["PATH", "HOME", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "NODE_OPTIONS", "HTTPS_PROXY", "PILL_FOO", "PILL_THREAD_ID", "PILL_API_TOKEN"] {
            assert!(matches!(&missing(None, env)[..], [one] if one.contains("a run may be given")), "{env}");
            assert!(matches!(&missing(Some("cloudflare"), env)[..], [one] if one.contains("`target_integration` may be given")), "{env}");
        }
        // One that changes where traffic goes or what it trusts: the refusal
        // says so.
        for env in ["HTTPS_PROXY", "SSL_CERT_FILE", "GIT_SSL_NO_VERIFY"] {
            assert!(matches!(&missing(None, env)[..], [one] if one.contains("changes where traffic goes or what it trusts")), "{env}");
            assert_eq!(missing(Some("cloudflare"), env).len(), 1, "{env}");
        }
        // A setting's name: no program's, but fine in a job.
        for env in ["CLOUDFLARE_ZONE", "DATABASE_URL", "CLOUDFLARE_EMAIL"] {
            assert_eq!(missing(None, env), Vec::<String>::new(), "{env}");
            for target in ["cloudflare", "Cloudflare"] {
                assert!(matches!(&missing(Some(target), env)[..], [one] if one.contains("`target_integration` may be given")), "{target}: {env}");
            }
        }
        for env in ["CF_API_KEY", "NEW_PASSWORD", "GITHUB_PAT", "LEASED_VALUE", "DB_USER", "PYTHON_TOKEN"] {
            for target in [None, Some("cloudflare")] {
                assert_eq!(missing(target, env), Vec::<String>::new(), "{target:?}: {env}");
            }
        }
        // Cloudflare's own sign-in: a job may be given it. Lent to Cloudflare
        // it never could be, which only its manifest says: the hub refuses
        // that ask (`vault_lease::check_targets`), not this check.
        assert_eq!(missing(None, "CLOUDFLARE_API_TOKEN"), Vec::<String>::new());
        assert_eq!(missing(Some("cloudflare"), "CLOUDFLARE_API_TOKEN"), Vec::<String>::new(), "no manifest is read here");
        // One that is no name at all is told that alone.
        assert!(matches!(&missing(Some("cloudflare"), "path")[..], [one] if one.contains("in capitals")));
    }

    /// A `vault_unlock` part's `secret_kind` is the hub's stamp: a part from
    /// before it reads and writes as it did, every kind comes back as it
    /// went, and no schema tells an agent of it. Nor is it among what the
    /// record refuses of anyone but the hub (`names_hub_only`): the record
    /// is told the asker's actor, once the hub has stamped the part.
    #[test]
    fn an_unlocks_kind_is_on_the_wire_only_where_stamped_and_in_no_schema() {
        let old = serde_json::json!({ "kind": "vault_unlock", "secret": "GH_LOGIN", "action": "secret_env", "reason": "Sign in" });
        let kind_of = |spec: &PartSpec| if let PartSpec::VaultUnlock { secret_kind, .. } = spec { *secret_kind } else { panic!("an unlock") };
        let read: PartSpec = serde_json::from_value(old.clone()).unwrap();
        assert_eq!((kind_of(&read), serde_json::to_value(&read).unwrap()), (None, old.clone()));
        for kind in crate::vault::SecretKind::ALL {
            let mut said = old.clone();
            said["secret_kind"] = kind.as_str().into();
            let read: PartSpec = serde_json::from_value(said.clone()).unwrap();
            assert_eq!((kind_of(&read), read.names_hub_only(), serde_json::to_value(&read).unwrap()), (Some(kind), None, said.clone()));
            // On a part too, flat as it is sent and in `spec` as a row has it.
            for part in [said.clone(), serde_json::json!({ "spec": said })] {
                assert_eq!(kind_of(&serde_json::from_value::<NewPart>(part).unwrap().spec), Some(kind));
            }
        }
        let schema = serde_json::to_value(schemars::schema_for!(PartSpec)).unwrap();
        let unlock = schema["oneOf"].as_array().unwrap().iter().find(|kind| kind["properties"]["kind"]["const"] == "vault_unlock").expect("an unlock's schema");
        assert!(unlock["properties"]["target"].is_object() && unlock["properties"]["secret_kind"].is_null(), "{unlock}");
    }

    /// NI-P3 residual: an outward draft's one-line subject takes a
    /// zero-width joiner inside an emoji sequence, never elsewhere, and
    /// still no line break, tab, control, bidi override or stray mark.
    #[test]
    fn a_subject_takes_emoji_joined_sequences_and_nothing_spoofed() {
        for fine in [
            "Shipped \u{1F469}\u{200D}\u{1F4BB}",
            "Family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466} day",
            "Pride \u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
            "\u{2764}\u{FE0F}\u{200D}\u{1F525} launch",
            "Dev \u{1F469}\u{1F3FD}\u{200D}\u{1F4BB}",
            "Plain words",
        ] {
            assert!(subject_ok(fine), "{fine:?}");
            assert!(outward_draft_wrong(&["a@b.example".to_owned()], &[], fine, "Hi").is_empty(), "{fine:?}");
        }
        for bad in [
            "",
            "   ",
            "two\nlines",
            "carriage\rreturn",
            "a\ttab",
            "bell\u{7}",
            "two\u{2028}lines",
            "two\u{2029}paragraphs",
            "next\u{85}line",
            "\u{1F469}\u{200D}\u{1F4BB}\u{2028}",
            // A subdivision flag's tags, which could carry hidden words.
            "\u{1F3F4}\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}",
            "Pay \u{202E}evil",
            "pay\u{200B}pal",
            "\u{FEFF}Invoice",
            "pay\u{200D}pal",
            "\u{200D}\u{1F4BB} lead",
            "\u{1F469}\u{200D} trail",
            "\u{1F469}\u{200D}\u{200D}\u{1F4BB}",
            "\u{1F469}\u{200D}\u{FE0F}",
            "\u{1F469}\u{200D}x",
            "x\u{200D}\u{1F4BB}",
            "\u{1F469}\u{200C}\u{1F4BB}",
            "\u{1F469}\u{2066}\u{1F4BB}",
        ] {
            assert!(!subject_ok(bad), "{bad:?}");
            assert!(!outward_draft_wrong(&["a@b.example".to_owned()], &[], bad, "Hi").is_empty(), "{bad:?}");
        }
        assert!(subject_ok(&"x".repeat(OUTWARD_SUBJECT_MOST)));
        assert!(!subject_ok(&"x".repeat(OUTWARD_SUBJECT_MOST + 1)));
        // Other one-line fields stay strict: a joiner is refused there.
        assert!(!plain_ok("\u{1F469}\u{200D}\u{1F4BB}", 40, false, true));
    }
}
