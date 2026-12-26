//! What the composer keeps on the hub for every screen of the member's:
//! prompt snippets (C12) and drafts not sent yet (C13).
//!
//! A snippet is words saved once and put in again from the composer's `/`
//! list: Home's (the workspace's) or one project's. The member and the
//! agents of its place read and change it (`snippet.save`,
//! `snippet.remove`, `record.rows`).
//!
//! A draft is the member's own unfinished words in one composer, with what
//! waits beside them. Only the member's screens write or read one
//! (`composer_draft.*` is in `settings::HUMAN_ONLY_COMMANDS`): it is in no
//! tool, no search and no Memory.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{MemberId, Millis, ProjectId, SnippetId, ThreadId};
use crate::rows::{Actor, Revision};

/// The product feature snippets on the hub are offered with
/// (`crate::features`).
pub const SYNCED_SNIPPETS_FEATURE: &str = "synced_snippets";
/// The product feature drafts on the hub are offered with.
pub const SYNCED_DRAFTS_FEATURE: &str = "synced_drafts";

// --------------------------------------------------------------- snippets

/// The longest `title`, in characters (`TITLE_MOST` in the app's
/// `thread/slash/snippets.ts`).
pub const SNIPPET_TITLE_MOST: usize = 80;
/// The longest `slug`, in characters (`SLUG_MOST` there).
pub const SNIPPET_SLUG_MOST: usize = 32;
/// The longest `body`, in bytes.
pub const SNIPPET_BODY_MOST: usize = 16_384;
/// The most live snippets of one place: Home, or one project.
pub const SNIPPETS_PER_SCOPE_MOST: i64 = 500;
/// The most live snippets of the whole workspace.
pub const SNIPPETS_MOST: i64 = 2_000;
/// The slugs the composer's own `/` commands answer to (`RESERVED_SLUGS` in
/// the app's `thread/slash/registry.ts`): no snippet takes one.
pub const SNIPPET_SLUGS_RESERVED: &[&str] = &["model", "handoff", "brief", "pin", "settle", "snippet"];

/// A prompt snippet, Home's or a project's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SnippetRow {
    pub id: SnippetId,
    /// The project it is kept for; none: Home's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    pub title: String,
    /// What `/` reaches it by; empty: found by its title only.
    #[serde(default)]
    pub slug: String,
    pub body: String,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// Who last wrote it.
    pub updated_by: Actor,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// `snippet.save`: keep a new snippet, or with `id` change one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SnippetSave {
    /// The snippet to change; left out: a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<SnippetId>,
    /// Left out by a project's thread: its own project; by any other: Home.
    /// A snippet never moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// At most 80 characters.
    pub title: String,
    /// What `/` reaches it by: `a-z`, `0-9`, `-`, at most 32. Left out of a
    /// change: as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// The prompt, at most 16 KiB.
    pub body: String,
    // The hub's alone (`RetentionSource`), as on `DecisionRecord`: kept out
    // of the tool's schema, and replaced whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// `snippet.remove`: let a snippet go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SnippetRemove {
    pub id: SnippetId,
}

/// A snippet's `title`, checked: one line, 1 to 80 characters, with no
/// control character or invisible format mark.
pub fn snippet_title(text: &str) -> Result<String, String> {
    let shown: String = text.chars().filter(|c| !crate::outward::is_format(*c)).collect();
    let line = shown.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err("say the snippet's `title`".into());
    }
    if line.chars().count() > SNIPPET_TITLE_MOST {
        return Err(format!("a snippet's `title` holds at most {SNIPPET_TITLE_MOST} characters"));
    }
    Ok(line)
}

/// A snippet's `slug`, checked: trimmed and lowercased, then empty or 1 to
/// 32 of `a-z`, `0-9` and single dashes, none at either end (as the app's
/// `normalizeSlug` in `thread/slash/snippets.ts` makes one), and none of
/// [`SNIPPET_SLUGS_RESERVED`].
pub fn snippet_slug(text: &str) -> Result<String, String> {
    let slug = text.trim().to_ascii_lowercase();
    if !slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err("a snippet's `slug` holds only `a-z`, `0-9` and `-`".into());
    }
    if slug.starts_with('-') || slug.ends_with('-') || slug.contains("--") {
        return Err("a snippet's `slug` has single dashes between its letters and digits, none at either end".into());
    }
    if slug.len() > SNIPPET_SLUG_MOST {
        return Err(format!("a snippet's `slug` holds at most {SNIPPET_SLUG_MOST} characters"));
    }
    if SNIPPET_SLUGS_RESERVED.contains(&slug.as_str()) {
        return Err(format!("`/{slug}` is one of the composer's own commands: choose another `slug`"));
    }
    Ok(slug)
}

/// A snippet's `body`, checked: something said, at most 16 KiB, kept as it
/// was written.
pub fn snippet_body(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("a snippet's `body` cannot be empty".into());
    }
    if text.len() > SNIPPET_BODY_MOST {
        return Err(format!("a snippet's `body` holds at most {SNIPPET_BODY_MOST} bytes"));
    }
    Ok(text.to_owned())
}

// ----------------------------------------------------------------- drafts

/// The longest `words` of a draft, in bytes.
pub const DRAFT_WORDS_MOST: usize = 65_536;
/// The most citations, notes, references or pastes of a draft, each.
pub const DRAFT_CHIPS_MOST: usize = 32;
/// The most text a draft's pastes hold together, in bytes.
pub const DRAFT_PASTES_MOST: usize = 262_144;
/// The most a draft's row holds as it is kept, in bytes of JSON.
/// Room for the most words and pastes together, with what waits beside them
/// and what JSON adds.
pub const DRAFT_ROW_MOST: usize = 384 * 1_024;
/// The most live drafts of one member.
pub const DRAFTS_PER_MEMBER_MOST: i64 = 200;
/// The longest `origin_device`, in characters.
pub const DRAFT_ORIGIN_MOST: usize = 64;
/// How far past the hub's clock a screen's `client_updated_at` is taken:
/// one said later counts as this, so a screen whose clock runs ahead holds
/// the member's others back for minutes, never for good.
pub const DRAFT_SKEW_MOST: Millis = 300_000;

/// A passage quoted in a draft (`Citation` in the app's
/// `dictation/cite.ts`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DraftCite {
    pub id: String,
    pub excerpt: String,
    #[serde(default)]
    pub comment: String,
}

/// A comment waiting on a draft, on a diff, a picture or a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DraftNote {
    pub id: String,
    pub note: crate::attach::Note,
    /// What its picture is called on screen, where its anchor's name is no
    /// words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A reference waiting on a draft. `kind` is kept as the screen says it: a
/// draft is never read by the hub, only given back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DraftRef {
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub title: String,
}

/// A long paste kept as a chip in a draft's words (`SmartPaste` in the
/// app's `thread/smartPaste.ts`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DraftPaste {
    pub id: String,
    pub text: String,
    /// When it was pasted.
    #[serde(default)]
    pub at: Millis,
}

/// A member's draft in one composer, not sent yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComposerDraftRow {
    /// `<member>:<target>` ([`composer_draft_key`]).
    pub id: String,
    pub member: MemberId,
    /// Which composer ([`DraftTarget`]).
    pub target: String,
    #[serde(default)]
    pub words: String,
    /// Its words were spoken.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dictated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cites: Vec<DraftCite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<DraftNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<DraftRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pastes: Vec<DraftPaste>,
    /// When the hub wrote it.
    pub updated_at: Millis,
    /// When the screen changed it, by that screen's clock, never more than
    /// [`DRAFT_SKEW_MOST`] past the hub's: a write older than this one is
    /// left out. Of a draft let go, when it was: a write no later than that
    /// never brings it back.
    pub client_updated_at: Millis,
    /// Which screen wrote it, as that screen names itself: it leaves its
    /// own echo out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_device: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl ComposerDraftRow {
    /// Takes out everything the member wrote, before the row is let go: a
    /// removed row's marker keeps its JSON.
    pub fn scrub(&mut self) {
        self.words.clear();
        self.dictated = false;
        self.cites.clear();
        self.notes.clear();
        self.refs.clear();
        self.pastes.clear();
    }
}

/// `composer_draft.put`: what a composer holds now, whole. Nothing in it
/// lets the draft go.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComposerDraftPut {
    /// `thr_...`, `new:home` or `new:prj_...`.
    pub target: String,
    #[serde(default)]
    pub words: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dictated: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cites: Vec<DraftCite>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<DraftNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<DraftRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pastes: Vec<DraftPaste>,
    /// When the screen changed it, in UTC milliseconds.
    pub client_updated_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_device: Option<String>,
}

impl ComposerDraftPut {
    /// Whether it holds nothing a member would miss.
    pub fn is_empty(&self) -> bool {
        self.words.trim().is_empty() && self.cites.is_empty() && self.notes.is_empty() && self.refs.is_empty() && self.pastes.is_empty()
    }

    /// Whether it is within every limit, its target and row aside.
    pub fn check(&self) -> Result<(), String> {
        if self.words.len() > DRAFT_WORDS_MOST {
            return Err(format!("a draft's `words` hold at most {DRAFT_WORDS_MOST} bytes"));
        }
        for (what, count) in [("cites", self.cites.len()), ("notes", self.notes.len()), ("refs", self.refs.len()), ("pastes", self.pastes.len())] {
            if count > DRAFT_CHIPS_MOST {
                return Err(format!("a draft holds at most {DRAFT_CHIPS_MOST} `{what}`"));
            }
        }
        if self.pastes.iter().map(|paste| paste.text.len()).sum::<usize>() > DRAFT_PASTES_MOST {
            return Err(format!("a draft's `pastes` hold at most {DRAFT_PASTES_MOST} bytes together"));
        }
        draft_origin(self.origin_device.as_deref())?;
        // What no field of its own bounds (a passage quoted, a note, a
        // title): all of it counted as JSON, with none of it copied, and
        // counted no further than the most a row holds.
        if serde_json::to_writer(Within(DRAFT_ROW_MOST), self).is_err() {
            return Err(format!("a draft holds at most {DRAFT_ROW_MOST} bytes in all"));
        }
        Ok(())
    }
}

/// Counts what is written to it, keeps none of it, and fails past so many
/// bytes.
struct Within(usize);

impl std::io::Write for Within {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.checked_sub(bytes.len()).ok_or(std::io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A draft's `origin_device`, checked: at most 64 characters.
pub fn draft_origin(origin: Option<&str>) -> Result<(), String> {
    match origin {
        Some(origin) if origin.chars().count() > DRAFT_ORIGIN_MOST => Err(format!("`origin_device` holds at most {DRAFT_ORIGIN_MOST} characters")),
        _ => Ok(()),
    }
}

/// `composer_draft.clear`: the draft was sent or thrown away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComposerDraftClear {
    pub target: String,
    /// When it was cleared on its screen: a draft changed after that stays.
    /// Left out: cleared whatever it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_updated_at: Option<Millis>,
}

/// The draft a composer's own message was written in, sent with it
/// (`draft` of `thread.send`, `thread.steer` and `thread.send_attached`): a
/// thread's, or the new thread's its first message was typed in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClearComposerDraft {
    /// `thr_...`, `new:home` or `new:prj_...`.
    pub target: String,
    /// When it was sent on its screen: a draft changed after that stays.
    pub client_updated_at: Millis,
}

/// `composer_draft.transfer`: a new thread's draft moved whole to another
/// place's composer that holds none (`new:home` and `new:prj_...` alone: a
/// thread's own draft stays its thread's).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ComposerDraftTransfer {
    /// `new:home` or `new:prj_...`.
    pub from: String,
    /// The same.
    pub to: String,
    pub client_updated_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_device: Option<String>,
}

/// Which composer a draft is in, as its `target` says it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DraftTarget {
    /// A thread's own: `thr_...`.
    Thread(ThreadId),
    /// A new thread's, at Home: `new:home`.
    NewHome,
    /// A new thread's, in a project: `new:prj_...`.
    NewProject(ProjectId),
}

impl DraftTarget {
    /// The composer `text` names, exactly as [`Self::to_string`] says it.
    pub fn parse(text: &str) -> Result<DraftTarget, String> {
        let found = match text.strip_prefix("new:") {
            Some("home") => Some(DraftTarget::NewHome),
            Some(project) => ProjectId::parse(project).ok().map(DraftTarget::NewProject),
            None => ThreadId::parse(text).ok().map(DraftTarget::Thread),
        };
        // One composer has one key: an id said another way names none.
        found
            .filter(|target| target.to_string() == text)
            .ok_or_else(|| "a draft's `target` is a thread (`thr_...`), `new:home` or `new:prj_...`".to_owned())
    }

    pub fn thread(&self) -> Option<&ThreadId> {
        match self {
            DraftTarget::Thread(thread) => Some(thread),
            _ => None,
        }
    }

    pub fn project(&self) -> Option<&ProjectId> {
        match self {
            DraftTarget::NewProject(project) => Some(project),
            _ => None,
        }
    }
}

impl std::fmt::Display for DraftTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DraftTarget::Thread(thread) => write!(f, "{thread}"),
            DraftTarget::NewHome => f.write_str("new:home"),
            DraftTarget::NewProject(project) => write!(f, "new:{project}"),
        }
    }
}

/// The key a member's draft in one composer is kept under.
pub fn composer_draft_key(member: &MemberId, target: &DraftTarget) -> String {
    format!("{member}:{target}")
}

/// Whose the draft kept under `key` ([`composer_draft_key`]) is, by the key
/// alone: so it may be asked of a draft that is gone, or before any is
/// looked for. None: the key names no composer of anyone's.
pub fn composer_draft_member(key: &str) -> Option<&str> {
    key.split_once(':').map(|(member, _)| member)
}

/// Whether the draft kept under `key` is `member`'s
/// ([`composer_draft_member`]).
pub fn composer_draft_is_of(key: &str, member: &MemberId) -> bool {
    composer_draft_member(key) == Some(member.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MEMBER: &str = "mem_01JD0000000000000000000011";
    const THREAD: &str = "thr_01JD0000000000000000000012";
    const PROJECT: &str = "prj_01JD0000000000000000000013";

    #[test]
    fn a_snippets_fields_are_held_to_their_limits() {
        assert_eq!(snippet_title("  Weekly\n report\u{200B} ").unwrap(), "Weekly report");
        assert!(snippet_title(" \u{200B}\n ").is_err());
        assert_eq!(snippet_title(&"é".repeat(80)).unwrap().chars().count(), 80, "characters, not bytes");
        assert!(snippet_title(&"x".repeat(81)).is_err());

        assert_eq!(snippet_slug("  Weekly-Report-2 ").unwrap(), "weekly-report-2");
        assert_eq!(snippet_slug("  ").unwrap(), "");
        assert_eq!(snippet_slug(&"a".repeat(32)).unwrap().len(), 32);
        assert_eq!(snippet_slug("a-b-2").unwrap(), "a-b-2");
        for bad in ["weekly report", "wéekly", "a_b", "/a", "a.b", "-", "---", "-foo", "foo-", "a--b"] {
            assert!(snippet_slug(bad).is_err(), "{bad}");
        }
        assert!(snippet_slug(&"a".repeat(33)).is_err());
        for reserved in SNIPPET_SLUGS_RESERVED {
            assert!(snippet_slug(reserved).is_err() && snippet_slug(&reserved.to_uppercase()).is_err(), "{reserved}");
        }

        assert_eq!(snippet_body("  Hello\n\n{{cursor}} ").unwrap(), "  Hello\n\n{{cursor}} ", "kept as written");
        assert!(snippet_body(" \n\t").is_err());
        assert_eq!(snippet_body(&"é".repeat(8_192)).unwrap().len(), SNIPPET_BODY_MOST);
        assert!(snippet_body(&"é".repeat(8_193)).is_err(), "bytes, not characters");
    }

    #[test]
    fn a_drafts_target_names_one_composer_one_way() {
        for text in [THREAD.to_owned(), "new:home".to_owned(), format!("new:{PROJECT}")] {
            assert_eq!(DraftTarget::parse(&text).unwrap().to_string(), text);
        }
        for bad in ["", "home", "new:", "new:Home", PROJECT, "new:thr_01JD0000000000000000000012", "thr_nope", " new:home", "itm_01JD0000000000000000000012"] {
            assert!(DraftTarget::parse(bad).is_err(), "{bad:?}");
        }
        assert!(DraftTarget::parse(&format!("thr_{}", THREAD[4..].to_lowercase())).is_err(), "one composer, one key");
        let member = MemberId::parse(MEMBER).unwrap();
        assert_eq!(composer_draft_key(&member, &DraftTarget::NewHome), format!("{MEMBER}:new:home"));
        assert_eq!(composer_draft_key(&member, &DraftTarget::parse(THREAD).unwrap()), format!("{MEMBER}:{THREAD}"));
        assert!(composer_draft_is_of(&composer_draft_key(&member, &DraftTarget::NewHome), &member));
        // Another's, or a key that names no member or only begins with one.
        for key in ["", MEMBER, ":new:home", "mem_01JD0000000000000000000014:new:home", &format!("{MEMBER}0:new:home"), &format!(" {MEMBER}:new:home")] {
            assert!(!composer_draft_is_of(key, &member), "{key:?}");
        }
    }

    #[test]
    fn a_draft_is_held_to_its_limits_and_told_when_it_is_empty() {
        let put = |change: &dyn Fn(&mut ComposerDraftPut)| {
            let mut put = ComposerDraftPut { target: "new:home".into(), client_updated_at: 1, ..Default::default() };
            change(&mut put);
            put
        };
        assert!(put(&|_| {}).is_empty() && put(&|p| p.words = " \n ".into()).is_empty());
        assert!(!put(&|p| p.words = "x".into()).is_empty());
        assert!(!put(&|p| p.refs = vec![DraftRef::default()]).is_empty());
        assert!(!put(&|p| p.cites = vec![DraftCite::default()]).is_empty());
        assert!(!put(&|p| p.pastes = vec![DraftPaste::default()]).is_empty());

        assert!(put(&|p| p.words = "x".repeat(DRAFT_WORDS_MOST)).check().is_ok());
        assert!(put(&|p| p.words = "x".repeat(DRAFT_WORDS_MOST + 1)).check().is_err());
        assert!(put(&|p| p.cites = vec![DraftCite::default(); 32]).check().is_ok());
        assert!(put(&|p| p.cites = vec![DraftCite::default(); 33]).check().is_err());
        assert!(put(&|p| p.refs = vec![DraftRef::default(); 33]).check().is_err());
        assert!(put(&|p| p.pastes = vec![DraftPaste::default(); 33]).check().is_err());
        let half = DraftPaste { text: "x".repeat(DRAFT_PASTES_MOST / 2), ..Default::default() };
        assert!(put(&|p| p.pastes = vec![half.clone(); 2]).check().is_ok());
        assert!(put(&|p| p.pastes = vec![half.clone(), half.clone(), DraftPaste { text: "x".into(), ..Default::default() }]).check().is_err(), "together");
        // The most words and the most pastes fit together, with chips.
        let full = |excerpt: usize| {
            put(&|p| {
                p.words = "x".repeat(DRAFT_WORDS_MOST);
                p.pastes = vec![half.clone(); 2];
                p.cites = vec![DraftCite { id: "c1".into(), excerpt: "x".repeat(excerpt), comment: "Why?".into() }; 32];
            })
        };
        assert!(full(1_000).check().is_ok());
        assert!(full(2_100).check().is_err(), "what has no limit of its own is held to the row's");
        assert!(put(&|p| p.notes = vec![DraftNote { id: "n".into(), note: serde_json::from_value(json!({ "anchor": { "on": "diff", "path": "a", "line": 1, "quote": "x".repeat(DRAFT_ROW_MOST) }, "text": "y" })).unwrap(), title: None }]).check().is_err());
        assert!(put(&|p| p.origin_device = Some("é".repeat(64))).check().is_ok());
        assert!(put(&|p| p.origin_device = Some("x".repeat(65))).check().is_err());
    }

    /// The draft a message was written in is the member's screens' to name:
    /// in no schema a thread is shown, and none where it was left out.
    #[test]
    fn a_messages_draft_is_in_no_tools_schema() {
        let text = json!({ "thread": THREAD, "text": "Sent", "draft": { "target": "new:home", "client_updated_at": 8 } });
        let sent: crate::command::ThreadText = serde_json::from_value(text.clone()).unwrap();
        assert_eq!(sent.draft, Some(ClearComposerDraft { target: "new:home".into(), client_updated_at: 8 }));
        assert_eq!(serde_json::to_value(&sent).unwrap(), text);
        let old: crate::attach::SendAttached = serde_json::from_value(json!({ "thread": THREAD, "text": "Sent" })).unwrap();
        assert!(old.draft.is_none() && serde_json::to_value(&old).unwrap().get("draft").is_none());
        for schema in [schemars::schema_for!(crate::command::ThreadText), schemars::schema_for!(crate::attach::SendAttached)] {
            let schema = serde_json::to_string(&schema).unwrap();
            assert!(!schema.contains("\"draft\"") && !schema.contains("ClearComposerDraft"), "{schema}");
        }
    }

    #[test]
    fn a_snippet_and_a_draft_read_back_as_they_were_kept() {
        let snippet = json!({
            "id": "snp_01JD0000000000000000000014", "project": PROJECT, "title": "Weekly", "slug": "weekly", "body": "Report: {{cursor}}",
            "created_at": 1, "updated_at": 2, "updated_by": { "kind": "member", "member": MEMBER }, "rev": 3, "created_rev": 1
        });
        let read: SnippetRow = serde_json::from_value(snippet.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), snippet);

        let draft = json!({
            "id": format!("{MEMBER}:{THREAD}"), "member": MEMBER, "target": THREAD, "words": "Half a tho", "dictated": true,
            "cites": [{ "id": "c1", "excerpt": "said", "comment": "why?" }],
            "notes": [{ "id": "n1", "note": { "anchor": { "on": "diff", "path": "src/a.rs", "line": 3, "side": "new" }, "text": "rename" }, "title": "a.rs" }],
            "refs": [{ "kind": "thread", "id": THREAD, "title": "Print run" }],
            "pastes": [{ "id": "p1", "text": "log", "at": 5 }],
            "updated_at": 9, "client_updated_at": 8, "origin_device": "tab-1", "rev": 4, "created_rev": 4
        });
        let mut read: ComposerDraftRow = serde_json::from_value(draft.clone()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), draft);
        read.scrub();
        let left = serde_json::to_string(&read).unwrap();
        for gone in ["Half", "said", "rename", "Print run", "log"] {
            assert!(!left.contains(gone), "{gone}: {left}");
        }
    }
}
