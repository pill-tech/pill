//! Outward actions: what a thread did outside the workspace that may come
//! back to it (a charge, a payment, an email, a booking, a ticket, an
//! order, a deploy, a message), kept as one small row with the correlation
//! ids an answer may carry. Recorded the moment it is done, so whoever
//! reads the record next (the owner's assistant, Memory, a routine) can
//! tie a follow-up to the work that started it, with no lag behind any
//! transcript index.
//!
//! Nothing here names a kind of action, a vendor or a person: `kind` is a
//! free lowercase word, `counterparty` and `references` are what the
//! thread says they are.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{ItemId, Millis, OutwardActionId, ProjectId, ThreadId};
use crate::rows::Revision;

/// The longest `kind`, in characters.
pub const OUTWARD_KIND_MOST: usize = 64;
/// The longest `counterparty`, in characters.
pub const OUTWARD_COUNTERPARTY_MOST: usize = 160;
/// The most `references` one action keeps.
pub const OUTWARD_REFERENCES_MOST: usize = 16;
/// The most `references` one call may give, before any is looked at.
pub const OUTWARD_REFERENCES_GIVEN_MOST: usize = 64;
/// The longest reference, in characters.
pub const OUTWARD_REFERENCE_MOST: usize = 120;
/// The longest `summary`, in characters.
pub const OUTWARD_SUMMARY_MOST: usize = 300;
/// How many actions `outward.list` gives when it is not told.
pub const OUTWARD_LIST_DEFAULT: u32 = 25;
/// The most `outward.list` gives.
pub const OUTWARD_LIST_MOST: u32 = 100;

/// Where an outward action stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutwardActionStatus {
    /// Done, and something may still come back of it.
    #[default]
    Open,
    /// Settled: nothing more is expected.
    Resolved,
    /// Called off.
    Cancelled,
}

impl OutwardActionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            OutwardActionStatus::Open => "open",
            OutwardActionStatus::Resolved => "resolved",
            OutwardActionStatus::Cancelled => "cancelled",
        }
    }
}

/// Whose an action outside projects is, as it was recorded: the owner's
/// (the member, his assistant thread, a run of a routine of his, a helper
/// of one outside projects) or work's (any other thread). Work outside
/// projects reads and changes work's alone, never the owner's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutwardRecorder {
    /// The owner's own: held from work. A row that does not say is held.
    #[default]
    Owner,
    Work,
}

impl OutwardRecorder {
    pub fn as_str(self) -> &'static str {
        match self {
            OutwardRecorder::Owner => "owner",
            OutwardRecorder::Work => "work",
        }
    }
}

/// One outward action a thread (or the member) recorded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutwardAction {
    pub id: OutwardActionId,
    /// The project whose work it is; none for work outside projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// The thread that recorded it, when a thread did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Whose it is, set once when it is recorded.
    #[serde(default)]
    pub recorder: OutwardRecorder,
    /// A lowercase word for what it was: `payment`, `email`, `booking`.
    pub kind: String,
    /// Who it went to.
    pub counterparty: String,
    /// The ids an answer may carry: order, invoice or ticket numbers, a
    /// confirmation code, a card's last digits, a domain, an amount.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    /// What was done, in one line.
    pub summary: String,
    #[serde(default)]
    pub status: OutwardActionStatus,
    /// The item it was done for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl OutwardAction {
    /// The words it may be found by, lowercase: its kind, counterparty,
    /// references and summary. Its id is found only by a word that names
    /// it ([`OutwardAction::finds`]).
    pub fn haystack(&self) -> Vec<String> {
        let mut said = vec![self.kind.to_lowercase(), self.counterparty.to_lowercase(), self.summary.to_lowercase()];
        said.extend(self.references.iter().map(|r| r.to_lowercase()));
        said
    }

    /// Whether one lowercase word of a query finds it in `fields` (its
    /// [`OutwardAction::haystack`] and its project's name): a word starting
    /// `oac_` only its own id (whole, or at least 8 characters after
    /// `oac_`, [`OUTWARD_ID_PREFIX_LEAST`]); any other only where it says
    /// something ([`outward_word_counts`]). A word of letters alone is
    /// found at the start of a word (`pay` in `payment`, never `day` in
    /// `tuesday`); one of digits alone as a whole run of digits (`901` in
    /// `INV-901`, never `424` in `4242`); any other anywhere (`inv-901` in
    /// `inv-9012`).
    pub fn finds(&self, word: &str, fields: &[String]) -> bool {
        if let Some(after) = word.strip_prefix("oac_") {
            let id = self.id.as_str().to_lowercase();
            return id == word || (after.chars().count() >= OUTWARD_ID_PREFIX_LEAST && id.starts_with(word));
        }
        if !outward_word_counts(word) {
            return false;
        }
        if word.chars().all(char::is_alphabetic) {
            return fields.iter().any(|field| field.split(|c: char| !c.is_alphanumeric()).any(|said| said.starts_with(word)));
        }
        if word.chars().all(|c| c.is_ascii_digit()) {
            return fields.iter().any(|field| field.split(|c: char| !c.is_ascii_digit()).any(|run| run == word));
        }
        fields.iter().any(|field| field.contains(word))
    }

    /// Whether `query` finds it, in one of its fields or in `also` (its
    /// project's name), any case: every word of it that says something
    /// ([`outward_query_words`]). An empty query matches; one whose every
    /// word says nothing on its own (`1`, `2 days`) never does.
    pub fn matches(&self, query: &str, also: &[&str]) -> bool {
        let mut fields = self.haystack();
        fields.extend(also.iter().map(|s| s.to_lowercase()));
        outward_query_words(query).iter().all(|word| self.finds(word, &fields))
    }
}

/// The fewest characters after `oac_` that name an action's id: 8, so a
/// prefix spans seconds of ULIDs, never days.
pub const OUTWARD_ID_PREFIX_LEAST: usize = 8;

/// Words of letters that say how a query is put, never what it is about
/// (`payment to Example Store`, `order no 7`).
const OUTWARD_STOPWORDS: &[&str] = &[
    "a", "an", "the", "to", "of", "for", "on", "in", "at", "by", "and", "or", "with", "from", "via", "per", "is", "was", "it", "its", "my",
    "me", "our", "us", "we", "your", "you", "his", "her", "their", "this", "that", "about", "re", "fw", "fwd", "no", "nr", "num",
];

/// Whether a lowercase query word can find anything: three characters or
/// more, or two letters. A digit or two (`2 days`, `3 invoices`) never
/// does: it is in nearly every action.
pub fn outward_word_counts(word: &str) -> bool {
    let n = word.chars().count();
    n >= 3 || (n == 2 && word.chars().all(char::is_alphabetic))
}

/// Whether a lowercase query word says something of an action: it counts
/// ([`outward_word_counts`]) and is not letters that only say how a query
/// is put (`to`, `the`, `for`).
pub fn outward_word_says(word: &str) -> bool {
    outward_word_counts(word) && !(word.chars().all(char::is_alphabetic) && OUTWARD_STOPWORDS.contains(&word))
}

/// The words of an `outward.list` query an action must hold: each
/// whitespace-separated word, lowercase, its edges' punctuation trimmed as
/// Memory trims a search's (`(INV-901),` is `inv-901`), what makes it an
/// id kept inside. Those that say something ([`outward_word_says`]), so
/// `order 7`, `INV 42` or `payment to Example Store` are never vetoed by a
/// short or common word; only when none does, every one, so `7` alone
/// still finds nothing.
pub fn outward_query_words(query: &str) -> Vec<String> {
    let words: Vec<String> = query.split_whitespace().map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|word| !word.is_empty()).collect();
    let saying: Vec<String> = words.iter().filter(|word| outward_word_says(word)).cloned().collect();
    if saying.is_empty() {
        words
    } else {
        saying
    }
}

/// Whether a query word reads as an id a reply may carry (`INV-901`,
/// `4242`, `shop.example`, `me@shop`): three characters or more, holding a
/// digit or one of `.`, `@`, `_`, `#`. A hyphen, slash or colon alone never
/// makes one (`follow-up`, `e-mail`, `re:`). One that finds an action finds
/// it on its own.
pub fn outward_id_like(word: &str) -> bool {
    word.chars().count() >= 3 && word.chars().any(|c| c.is_ascii_digit() || matches!(c, '.' | '@' | '_' | '#'))
}

/// `outward.record`: record an outward action, or change one (`id`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutwardRecord {
    /// One recorded already, to change; left out, a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<OutwardActionId>,
    /// Left out by a project's thread: its own project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// A lowercase word: `payment`, `email`, `booking`, `ticket`, `order`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Who it went to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counterparty: Option<String>,
    /// Ids a reply may carry (order, invoice, ticket, last 4, domain).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub references: Option<Vec<String>>,
    /// One line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<OutwardActionStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    /// A thread may say how an approved email or invite went: on a hub that
    /// sends none itself (`outward_email_cal_drafts` not offered), where the
    /// thread that asked does. The hub sets it on every one, whatever the
    /// caller sent; left out, only the hub and the member say so.
    /// Never offered to a caller (`schemars(skip)`): the hub decides it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub thread_settles_draft: bool,
}

/// The arguments of `outward.list`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OutwardListArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<OutwardActionStatus>,
    /// Words or ids to match, any case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// 25 when left out, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Whether a character is an invisible format mark (Unicode category Cf):
/// a soft hyphen, the bidi embeddings, overrides and isolates, zero-width
/// joiners and spaces, a byte order mark, tags. Kept, they would hide or
/// reorder what a line says where it is shown.
pub fn is_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// Text held to one line and its most characters: trimmed, every control
/// character and run of whitespace one space, every format mark
/// ([`is_format`]) gone. Err naming `what` when empty or too long.
fn one_line(text: &str, what: &str, most: usize) -> Result<String, String> {
    let shown: String = text.chars().filter(|c| !is_format(*c)).collect();
    let line = shown.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err(format!("say the {what}"));
    }
    if line.chars().count() > most {
        return Err(format!("the {what} holds at most {most} characters"));
    }
    Ok(line)
}

/// An action's `kind`, checked: one word, lowercase, 1 to 64 characters.
pub fn outward_kind(text: &str) -> Result<String, String> {
    let kind = one_line(text, "action's `kind`", OUTWARD_KIND_MOST)?.to_lowercase();
    if kind.contains(' ') {
        return Err("an action's `kind` is one word, such as `payment` or `booking`".into());
    }
    Ok(kind)
}

/// An action's `counterparty`, checked: one line, 1 to 160 characters.
pub fn outward_counterparty(text: &str) -> Result<String, String> {
    one_line(text, "action's `counterparty`", OUTWARD_COUNTERPARTY_MOST)
}

/// An action's `summary`, checked: one line, 1 to 300 characters.
pub fn outward_summary(text: &str) -> Result<String, String> {
    one_line(text, "action's `summary`", OUTWARD_SUMMARY_MOST)
}

/// An action's `references`, checked: each one line of 1 to 120
/// characters, the same one (any case) kept once, at most 16. More than 64
/// given are refused before any is looked at, and the look stops at the
/// 17th kept, so a long list costs the record's writer nothing.
pub fn outward_references(given: &[String]) -> Result<Vec<String>, String> {
    let too_many = || format!("an action keeps at most {OUTWARD_REFERENCES_MOST} references");
    if given.len() > OUTWARD_REFERENCES_GIVEN_MOST {
        return Err(too_many());
    }
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut kept: Vec<String> = Vec::new();
    for one in given {
        let one = one_line(one, "reference", OUTWARD_REFERENCE_MOST)?;
        if seen.insert(one.to_lowercase()) {
            kept.push(one);
            if kept.len() > OUTWARD_REFERENCES_MOST {
                return Err(too_many());
            }
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_held_to_one_line_and_references_deduped() {
        assert_eq!(outward_kind("  Payment ").unwrap(), "payment");
        assert!(outward_kind("   ").is_err());
        assert!(outward_kind(&"x".repeat(65)).is_err());
        assert_eq!(outward_counterparty("a\nb\tc").unwrap(), "a b c");
        assert!(outward_summary(&"y".repeat(301)).is_err());
        let refs = outward_references(&["INV-901".into(), "inv-901".into(), " 4242 ".into()]).unwrap();
        assert_eq!(refs, vec!["INV-901".to_owned(), "4242".to_owned()]);
        assert!(outward_references(&["".into()]).is_err());
        let many: Vec<String> = (0..17).map(|n| format!("r{n}")).collect();
        assert!(outward_references(&many).is_err());
        // Sixteen kept, however many repeat them, up to 64 given.
        let repeated: Vec<String> = (0..64).map(|n| format!("R{}", n % 16)).collect();
        assert_eq!(outward_references(&repeated).unwrap().len(), 16);
        // More than 64 refused before any is looked at, even repeats.
        let flood: Vec<String> = (0..65).map(|_| "same".to_owned()).collect();
        assert!(outward_references(&flood).is_err());
        let huge: Vec<String> = (0..50_000).map(|n| format!("r{n}")).collect();
        assert!(outward_references(&huge).is_err());
        // A kind is one word.
        assert!(outward_kind("bank transfer").is_err());
        assert_eq!(outward_kind("bank_transfer").unwrap(), "bank_transfer");
        // Format marks never pass: bidi overrides, zero-width, a BOM.
        assert_eq!(outward_counterparty("Exa\u{202E}mple\u{200B} \u{FEFF}Store\u{2066}").unwrap(), "Example Store");
        assert_eq!(outward_summary("\u{200D}Paid\u{2069}").unwrap(), "Paid");
        assert!(outward_summary("\u{202E}\u{200B}").is_err(), "nothing left to say");
        assert_eq!(serde_json::to_value(OutwardRecorder::Work).unwrap(), "work");
    }

    #[test]
    fn every_word_of_a_query_is_found_in_some_field() {
        let action = OutwardAction {
            id: OutwardActionId::parse("oac_01JD0000000000000000000001").unwrap(),
            project: None,
            thread: None,
            recorder: OutwardRecorder::Work,
            kind: "payment".into(),
            counterparty: "Example Store".into(),
            references: vec!["INV-901".into(), "4242".into(), "shop.example".into()],
            summary: "Paid the yearly plan".into(),
            status: OutwardActionStatus::Open,
            item: None,
            created_at: 1,
            updated_at: 1,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        assert!(action.matches("4242", &[]));
        assert!(action.matches("inv-901 example", &[]));
        assert!(action.matches("SHOP.EXAMPLE", &[]));
        assert!(action.matches("launch", &["Launch site"]));
        assert!(action.matches("", &[]));
        assert!(!action.matches("4242 refund", &[]));
        // Letters at a word's start: `pay` finds a payment, `ear` no year.
        assert!(action.matches("pay", &[]) && action.matches("year", &[]));
        assert!(!action.matches("ear", &[]) && !action.matches("tore", &[]));
        // A digit or two never finds it, however many ids hold one.
        for never in ["1", "2", "0", "01", "2 days", "3 invoices"] {
            assert!(!action.matches(never, &[]), "{never}");
        }
        // Its id only by a word that names it: whole, or 8 characters
        // after `oac_` (4 would span days of ULIDs).
        assert!(action.matches("oac_01JD0000000000000000000001", &[]));
        assert!(action.matches("OAC_01JD0000", &[]));
        for short in ["oac_01", "oac_01jd", "OAC_01JD00", "oac_01jd000"] {
            assert!(!action.matches(short, &[]), "{short}");
        }
        assert!(action.matches("payment oac_01JD0000", &[]) && !action.matches("payment oac_01JD", &[]));
        assert!(!action.matches("01jd0000", &[]), "the id is no field");
        assert!(outward_id_like("inv-901") && outward_id_like("4242") && outward_id_like("shop.example"));
        assert!(outward_id_like("me@shop") && outward_id_like("ref_ab") && outward_id_like("a#b"));
        assert!(!outward_id_like("12") && !outward_id_like("a1") && !outward_id_like("invoice"));
        // A hyphen, slash or colon alone is prose, never an id.
        for prose in ["follow-up", "e-mail", "re:", "and/or", "x-ray"] {
            assert!(!outward_id_like(prose), "{prose}");
        }
        // Digits alone as a whole run: `901` in INV-901, never `424` in
        // 4242 nor `90` (too short besides).
        assert!(action.matches("901", &[]) && action.matches("4242", &[]));
        assert!(!action.matches("424", &[]) && !action.matches("242", &[]) && !action.matches("9010", &[]));
        // A word that says nothing never vetoes one that does.
        for found in ["payment 7 4242", "INV 42", "payment to Example Store", "the payment", "Paid for the plan", "payment no 4242"] {
            assert!(action.matches(found, &[]), "{found}");
        }
        assert!(!action.matches("refund to Example Store", &[]), "a word that says something still must be found");
        // Only when none says anything is each one looked for.
        assert!(!action.matches("7", &[]) && !action.matches("to", &[]));
        assert!(action.matches("the", &[]), "`the` is in its summary");
        // Edge punctuation trimmed, as Memory trims it; marks inside kept.
        for found in ["(INV-901),", "\"4242\"", "shop.example.", "#4242", "payment:"] {
            assert!(action.matches(found, &[]), "{found}");
        }
        assert!(action.matches("--", &[]), "nothing left to look for: as an empty query");
        assert_eq!(outward_query_words("Order #7 to (Example), INV-901."), vec!["order".to_owned(), "example".to_owned(), "inv-901".to_owned()]);
        // A row that does not say whose it is, is the owner's.
        let mut json = serde_json::to_value(&action).unwrap();
        json.as_object_mut().unwrap().remove("recorder");
        let read: OutwardAction = serde_json::from_value(json).unwrap();
        assert_eq!(read.recorder, OutwardRecorder::Owner);
        assert_eq!(serde_json::to_value(OutwardActionStatus::Cancelled).unwrap(), "cancelled");
    }
}
