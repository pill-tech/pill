//! Memory's curated tier (schema 5): one search index over what the owner
//! and a project keep curated, apart from the raw archive of what was said.
//!
//! - `curated_doc`: one row a curated row (`doc_id` = `<kind>:<row id>`),
//!   with what decides who may read it, held in columns so a search filters
//!   on them in SQL before anything is read whole: its kind (`rule`, `ask`,
//!   `wiki`, `outcome`, `role`, `board`), project, the project's
//!   compartment, thread, contact, role, `audience` and, for a board post,
//!   its channel's path; when it was said (`at`), a one-line `title`, and
//!   `superseded_by`: the newer document of its own scope that replaces it
//!   (a soft edge written by its enrichment, [`apply_enrichment`]; cleared
//!   when that one goes), or a superseded decision's successor
//!   (`decision:<id>`, its row's own edge). A superseded document is still
//!   found: the hub demotes it for a question about now and keeps it for
//!   one about then.
//! - `curated_fts`: its words in four columns (`title`, `heading`, `body`,
//!   `alias`), ranked by BM25 with the title, headings and aliases above
//!   the body ([`RANK`]). Every word is secret-redacted first
//!   (`crate::redact`); the rows themselves never are. Its `alias` holds
//!   the row's own words for it, then the titles and slugs it went by
//!   before (kept across an edit or a rename), then the phrases its
//!   enrichment wrote (kept while its words do not change).
//!
//! Kept in step inside the transaction of every command that writes one of
//! those rows (`Ctx::put` and `Ctx::remove` call [`on_put`] and
//! [`on_remove`]): a rule in force, an answered ask (one dated question and
//! answer; open, withdrawn or taken back, it leaves the index), a wiki page
//! that is not archived, an outcome, a role with words of its own, and a
//! board post that is not deleted or a notice. Schema step 5 backfills it
//! from every live row ([`create`]).
//!
//! A few documents are also made from a row besides their own, and follow
//! that one in its own transaction too: a rule for one role is found by the
//! role's name ([`follow_role`]), an ask's or a decision's audience is whose
//! its thread is ([`follow_owners`]), and every document of a project is in
//! the project's compartment ([`set_project_compartment`]). So a record
//! this build left is in step as it is opened, and `curated_state` says so
//! ([`in_step`]): the pass over every row ([`reconcile`]) is only made
//! where that does not hold.
//!
//! `audience` says who may ever be given a document, before any project
//! rule: `workspace` (a workspace rule or role: every caller that reads
//! project internals), `project` (a project's: those that read its
//! internals), `member` (work outside any project: the member, the hub and
//! the owner's own assistant), `owner` (the owner's own assistant work: the
//! same callers, only where the search takes in the assistant's
//! conversations), and `contact` (a contact's conversation, or a thread the
//! record never had: never recalled from here). A removed thread is judged
//! by its row as it was left (removal keeps it), so a removed thread of
//! work's documents stay its project's or the member's, and a removed
//! contact's conversation stays `contact`.
//!
//! An answered ask says who answered (`answered_by`): `owner` where a
//! member answered any part of it, `hive` where only a Hive thread did (an
//! agent's claim, not the owner's ruling). The owner's assistant answers
//! for the member, with his say over his asks, so its answer is `owner`;
//! its words name it (`answered by the owner's assistant, for the owner`)
//! so a reader can tell it from one he gave himself. A part that hands over a secret
//! or a sign-in (`private`, `connect`) is never indexed by its value.
//!
//! A decision (Wave HM-5) says who stated it in the same column
//! (`answered_by`): `owner` (the member, or the hub capturing a member's
//! own message) or `agent` (a thread's claim). Active and superseded ones
//! are indexed, a superseded one with `superseded_by` naming what took its
//! place; a retracted one leaves the index. Its audience is its thread's
//! (`audience_of_thread`): a contact's conversation's is never recalled.

use std::collections::{BTreeMap, HashSet};

use pill_proto::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::ctx::{self, R};

/// The tables of the curated tier.
///
/// Its shape is checked each time a record is opened
/// ([`crate::schema::ensure_curated`]): where the tables a record holds
/// were made by other words than these (a column added or taken away, the
/// FTS tokenizer changed, the index changed), the tier is made again from
/// the live rows ([`create`]), letting go of what enrichments wrote, rather
/// than brought in step ([`reconcile`]) over a shape this build does not
/// write. So a change here needs no schema step of its own to be taken up,
/// but costs every record its enrichment once: say so where it lands, and
/// give it a step of its own where that enrichment must be kept.
pub(crate) const CURATED: &str = "\
CREATE TABLE IF NOT EXISTS curated_doc (\
  fts INTEGER PRIMARY KEY, doc_id TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, row_id TEXT NOT NULL, \
  project_id TEXT, compartment_id TEXT, thread_id TEXT, contact_id TEXT, role_id TEXT, \
  audience TEXT NOT NULL, path TEXT, at INTEGER NOT NULL, title TEXT NOT NULL, superseded_by TEXT, \
  answered_by TEXT);
CREATE INDEX IF NOT EXISTS curated_doc_scope ON curated_doc(audience, project_id, kind, at);
CREATE VIRTUAL TABLE IF NOT EXISTS curated_fts USING fts5 (\
  title, heading, body, alias, \
  tokenize = 'unicode61 remove_diacritics 2');
";

/// The objects [`CURATED`] makes, whose shape a record's must match, but
/// where the tier is out of use ([`out_of_use`]).
pub(crate) const CURATED_OBJECTS: &[&str] = &["curated_doc", "curated_doc_scope", "curated_fts"];

/// The SQL each of [`CURATED_OBJECTS`] is kept as, by name, as SQLite
/// keeps it (its words as given, normalized) in `sqlite_master`.
fn shape_of(conn: &Connection) -> rusqlite::Result<Vec<(String, Option<String>)>> {
    let mut out = Vec::new();
    let mut stmt = conn.prepare("SELECT sql FROM sqlite_master WHERE name = ?1")?;
    for name in CURATED_OBJECTS {
        let sql: Option<Option<String>> = stmt.query_row([name], |row| row.get(0)).optional()?;
        out.push(((*name).to_owned(), sql.flatten()));
    }
    Ok(out)
}

/// Whether the curated tier's tables in `conn` are the shape this build
/// makes ([`CURATED`]): their stored SQL, column for column and with the
/// same tokenizer, as [`CURATED`] leaves it on an empty database.
pub(crate) fn shaped_as_built(conn: &Connection) -> rusqlite::Result<bool> {
    static BUILT: std::sync::OnceLock<Vec<(String, Option<String>)>> = std::sync::OnceLock::new();
    let built = match BUILT.get() {
        Some(built) => built,
        None => {
            let empty = Connection::open_in_memory()?;
            empty.execute_batch(CURATED)?;
            let shape = shape_of(&empty)?;
            BUILT.get_or_init(|| shape)
        }
    };
    Ok(shape_of(conn)? == *built)
}

/// Which build's reading of the rows the index was last brought in step by,
/// and up to where: one row (`id` = 1), beside [`CURATED`] and no part of
/// its shape, so a record from before it keeps what enrichments wrote.
///
/// - `stamp`: what derived its documents ([`stamp`]);
/// - `schema_version`: the record's, as it was brought in step;
/// - `last_rev`, `last_seq`: the newest event it is in step with
///   ([`advanced`]). A build that knows nothing of this table leaves them
///   behind with the first event it writes;
/// - `doc_count`: how many documents [`write`] left there;
/// - `dirty`: something could not be followed ([`mark_dirty`]), or a read
///   or a write of the index found it damaged ([`note_damage`]).
///
/// A `stamp` of [`OUT`] says the tier is out of use ([`put_out`]).
///
/// Kept in the transaction of every change to what it tells of. Where it
/// is missing, or any of it is not as the record is, nothing is known of
/// the index and the next open checks it whole.
const STATE: &str = "\
CREATE TABLE IF NOT EXISTS curated_state (\
  id INTEGER PRIMARY KEY CHECK (id = 1), stamp TEXT NOT NULL, schema_version INTEGER NOT NULL, \
  last_rev INTEGER NOT NULL, last_seq INTEGER NOT NULL, doc_count INTEGER NOT NULL, \
  dirty INTEGER NOT NULL DEFAULT 0) WITHOUT ROWID;";

/// The version of what a row's document is made of. **Raise it with any
/// change to what [`doc_of`], [`write`] or [`indexed_as`] derive from the
/// same rows**, wherever the change is: in this file, in what they call
/// (`reduce::ask::answer_line` and `noted_items`, `Owners::whose`, how
/// `pill_proto` reads a row kept by an older build), or in what a schema
/// step or the hub writes to those rows other than through `Ctx::put`. A
/// build with another version than the index was brought in step by checks
/// every document once as it opens the record, keeping what enrichments
/// wrote; one that changes them and not this leaves the documents it did
/// not write itself as the build before it made them.
/// [`KINDS`] and [`BACKFILL_ROWS`] are part of the [`stamp`] as they are,
/// and so are the words what is redacted is told by
/// ([`crate::redact::fingerprint`]), which has a version of its own for
/// the rest ([`crate::redact::RULES_VERSION`]).
///
/// Version 2: an ask is found by every gate it is for, and a shared
/// assistant note says who wrote it (`answered_by`).
const DERIVATION_VERSION: u32 = 2;

/// What this build derives documents by, as `curated_state` keeps it.
fn stamp() -> String {
    let rows: Vec<String> = BACKFILL_ROWS.iter().map(|(kind, cond)| format!("{}({cond})", kind.as_str())).collect();
    format!("derived={DERIVATION_VERSION};redacted={}-{:016x};kinds={};rows={}", crate::redact::RULES_VERSION, crate::redact::fingerprint(), KINDS.join(","), rows.join(","))
}

/// The tables of the curated tier, dropped: step 5 makes them again from
/// nothing, whatever a build before it left.
const DROP_CURATED: &str = "DROP TABLE IF EXISTS curated_fts; DROP TABLE IF EXISTS curated_doc;";

/// The tables FTS5 keeps `curated_fts` in beside its words
/// (`curated_fts_content`), empty as it makes them, where any is gone or
/// has lost its first rows. FTS5 takes up no index without them, not even to
/// make it again or drop it. Only where `curated_fts` is there.
const FTS_TABLES: &str = "\
CREATE TABLE IF NOT EXISTS curated_fts_data (id INTEGER PRIMARY KEY, block BLOB);\
CREATE TABLE IF NOT EXISTS curated_fts_idx (segid, term, pgno, PRIMARY KEY (segid, term)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS curated_fts_docsize (id INTEGER PRIMARY KEY, sz BLOB);\
CREATE TABLE IF NOT EXISTS curated_fts_config (k PRIMARY KEY, v) WITHOUT ROWID;\
INSERT OR IGNORE INTO curated_fts_data (id, block) VALUES (1, x''), (10, x'00000000000000');\
INSERT OR IGNORE INTO curated_fts_config (k, v) VALUES ('version', 4);";

/// The table of its words, empty, for an index about to be dropped: none
/// that is to be kept is given one, or it would pass for one of no words.
const FTS_WORDS: &str = "CREATE TABLE IF NOT EXISTS curated_fts_content (id INTEGER PRIMARY KEY, c0, c1, c2, c3);";

/// [`FTS_TABLES`], where `curated_fts` is there, and [`FTS_WORDS`] where it
/// is `to_drop`.
fn empty_tables(conn: &Connection, to_drop: bool) -> rusqlite::Result<()> {
    let there: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'curated_fts')", [], |row| row.get(0))?;
    if there {
        conn.execute_batch(FTS_TABLES)?;
        if to_drop {
            conn.execute_batch(FTS_WORDS)?;
        }
    }
    Ok(())
}

/// The tables of [`FTS_TABLES`]: what a search finds documents by, all of it
/// made again from their words ([`mend`]).
const FTS_INDEX: &[&str] = &["curated_fts_data", "curated_fts_idx", "curated_fts_docsize", "curated_fts_config"];

/// Every table the tier is kept in, by its own name, but `curated_fts`
/// itself, which is no table of the file: FTS5 keeps it in these.
const KEPT_IN: &[&str] = &["curated_fts_content", "curated_fts_data", "curated_fts_idx", "curated_fts_docsize", "curated_fts_config", "curated_doc", "curated_state"];

/// Those of [`KEPT_IN`] that go where the tier is made again
/// ([`DROP_CURATED`]).
const REMADE: &[&str] = &["curated_fts_content", "curated_fts_data", "curated_fts_idx", "curated_fts_docsize", "curated_fts_config", "curated_doc"];

/// What a table set aside ([`set_aside`]) is named by: this, a number and
/// `_`, then the name it had. No name FTS5 takes for one of its own.
const ASIDE: &str = "curated_aside_";
/// The most times tables are set aside in one record: each may leave a
/// damaged one in the file for good, so there is an end to it.
const ASIDE_MOST: u32 = 8;

/// The `stamp` of a tier that is out of use ([`put_out`]): none a build
/// derives documents by, so the next open, of any build, does not take it as
/// in step.
const OUT: &str = "out of use";

/// BM25 over `curated_fts`: a title, a heading or an alias says what a
/// document is about more than a word in passing in its body.
pub const RANK: &str = "bm25(curated_fts, 6.0, 4.0, 1.0, 5.0)";

/// The kinds of row the curated tier holds, as its documents name them.
pub const KINDS: &[&str] = &["rule", "ask", "wiki", "outcome", "role", "board", "decision", "assistant_note"];

/// The most characters of a document's `title`.
const TITLE_MOST: usize = 160;

/// The curated kind of a row kind, if it is one.
pub(crate) fn kind_of(kind: RowKind) -> Option<&'static str> {
    Some(match kind {
        RowKind::Rule => "rule",
        RowKind::Ask => "ask",
        RowKind::WikiPage => "wiki",
        RowKind::Outcome => "outcome",
        RowKind::Role => "role",
        RowKind::BoardPost => "board",
        RowKind::Decision => "decision",
        RowKind::AssistantNote => "assistant_note",
        _ => return None,
    })
}

/// One document as it is indexed.
#[derive(Debug, Default)]
struct Doc {
    project: Option<String>,
    thread: Option<String>,
    contact: Option<String>,
    role: Option<String>,
    audience: &'static str,
    path: Option<String>,
    /// An answered ask's: `owner` or `hive`; a decision's: `owner` or
    /// `agent`; a shared assistant note's writer: `owner` or a contact's id.
    answered_by: Option<String>,
    /// A superseded decision's successor.
    superseded_by: Option<String>,
    /// When it was said; none: when it was written, or as it was when its
    /// words did not change.
    at: Option<Millis>,
    title: String,
    heading: String,
    body: String,
    alias: String,
    /// A standing ruling no enrichment may mark superseded: the Rules page
    /// or a pinned wiki page ([`standing_page`]).
    standing: bool,
}

/// One line, cut to `most` characters.
fn line_of(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line,
    }
}

/// The first sentence of a text, one line, as its title.
fn first_sentence(text: &str) -> String {
    let text = text.trim();
    let end = text.find(['\n', '.', ';']).map(|n| n + 1).unwrap_or(text.len());
    line_of(text[..end].trim_end_matches(['.', ';']), TITLE_MOST)
}

/// A Markdown text's headings, one a line (`# A`, `## B` → `A`, `B`),
/// outside fenced code.
pub fn headings(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            let text = trimmed[hashes..].trim().trim_end_matches('#').trim();
            if !text.is_empty() {
                out.push(text.to_owned());
            }
        }
    }
    out
}

/// Whose a thread's work is, for who may be given what it raised or kept:
/// `(audience, contact)`. A contact's conversation is never recalled here;
/// the owner's own assistant work is `owner`; any other work outside a
/// project the member's. A removed thread is judged by its row as it was
/// left, its parents read removed or not (as `Held::holds` judges one), so
/// whose it was is the same before and after its removal, and after a
/// rebuild. A thread the record never had tells nothing of whose it was:
/// `contact`, never given (fail closed).
fn audience_of_thread<'c>(owners: &mut Option<crate::reduce::assistant::Owners<'c>>, conn: &'c Connection, thread: Option<&ThreadId>, project: Option<&ProjectId>) -> R<(&'static str, Option<String>)> {
    if let Some(thread) = thread {
        let Some(row) = crate::reduce::registry::any_thread(conn, thread.as_str())? else {
            return Ok(("contact", None));
        };
        if owners.is_none() {
            *owners = Some(crate::reduce::assistant::Owners::through_removed(conn)?);
        }
        let Some(owners) = owners.as_mut() else { return Ok(("contact", None)) };
        match owners.whose(&row)? {
            crate::reduce::assistant::Whose::Tagged(tag) if tag.contact_tier != Tier::Owner => return Ok(("contact", Some(tag.contact_id.to_string()))),
            crate::reduce::assistant::Whose::Contact { id, .. } => return Ok(("contact", Some(id.to_string()))),
            whose if whose.owners() => return Ok(("owner", None)),
            _ => {}
        }
    }
    Ok((if project.is_some() { "project" } else { "member" }, None))
}

/// Whether a part hands over a secret or a sign-in: its answer, even in
/// words, is never indexed by its value.
fn sealed_part(part: &Part) -> bool {
    matches!(part.spec, PartSpec::Private { .. } | PartSpec::Connect { .. } | PartSpec::Secret { .. })
}

/// An answered ask's words: each answered part's question and answer, a
/// line each, saying who answered (the owner, or a Hive thread), with the
/// note given with it; a part that hands over a secret or a sign-in only
/// says that it was answered, never what with. Also whether any part was
/// answered by a member.
fn ask_lines(ask: &Ask) -> (String, String, bool) {
    let mut asked = Vec::new();
    let mut lines = Vec::new();
    let mut by_owner = false;
    for part in &ask.parts {
        let Some(given) = &part.answer else { continue };
        by_owner |= given.by.is_some();
        // The owner's assistant answers with the owner's own say over his
        // asks (`by` is the member's): weighed as his, but named as what
        // answered, never passing for the owner in the app.
        let who = match (&given.by, given.through.as_str()) {
            (Some(_), "assistant") => "answered by the owner's assistant, for the owner",
            (Some(_), _) => "answered by the owner",
            (None, _) => "answered by Hive",
        };
        // The answer alone: its note and what was attached to it are said
        // on lines of their own below, never in the taken-back words
        // `answer_line` gives a note when the answer is not to be acted on.
        let mut plain = given.clone();
        plain.note = String::new();
        plain.note_files.clear();
        plain.note_stored.clear();
        plain.note_refs.clear();
        let line = crate::reduce::ask::answer_line(part, &plain, false, false);
        let question = line.split_once(": ").map(|(q, _)| q.to_owned()).unwrap_or_else(|| format!("Part {}", part.id));
        asked.push(question.clone());
        if sealed_part(part) {
            let said = match (&given.value, &part.spec) {
                (AnswerValue::Text { .. }, _) => "answered in words (withheld)",
                (AnswerValue::No, PartSpec::Connect { .. }) => "dismissed (not now)",
                (_, PartSpec::Connect { .. }) => "signed in",
                _ => "handed over",
            };
            lines.push(format!("{question}: {said} ({who})"));
            continue;
        }
        lines.push(format!("{line} ({who})"));
        if !given.note.trim().is_empty() {
            lines.push(format!("Note with the answer: {}", given.note.trim()));
        }
        let attached = crate::reduce::ask::noted_items(given, false);
        if !attached.is_empty() {
            lines.push(format!("Attached to the note: {}", attached.join("; ")));
        }
    }
    (asked.join("\n"), lines.join("\n"), by_owner)
}

/// The rows many documents' words and scope are made from besides their
/// own, read once each for as long as this is held: whose each thread is,
/// and the compartment each project is in. Held for one write, or for one
/// pass over every row ([`reconcile`], [`create`], [`refresh_after`]), which
/// writes none of them: nearly every document of a pass is one of a few
/// projects', whose whole row was read and parsed again for each.
struct Around<'c> {
    conn: &'c Connection,
    owners: Option<crate::reduce::assistant::Owners<'c>>,
    compartments: std::collections::HashMap<String, Option<String>>,
}

impl<'c> Around<'c> {
    fn new(conn: &'c Connection) -> Around<'c> {
        Around { conn, owners: None, compartments: std::collections::HashMap::new() }
    }

    /// Whom a thread's document is for ([`audience_of_thread`]).
    fn audience(&mut self, thread: Option<&ThreadId>, project: Option<&ProjectId>) -> R<(&'static str, Option<String>)> {
        audience_of_thread(&mut self.owners, self.conn, thread, project)
    }

    /// The compartment a project is in, if any. A project that does not
    /// read is never kept: it fails each time it is asked.
    fn compartment(&mut self, project: Option<&str>) -> R<Option<String>> {
        let Some(project) = project else { return Ok(None) };
        if let Some(known) = self.compartments.get(project) {
            return Ok(known.clone());
        }
        let compartment = ctx::get::<Project>(self.conn, project)?.and_then(|p| p.compartment).map(|c| c.to_string());
        self.compartments.insert(project.to_owned(), compartment.clone());
        Ok(compartment)
    }
}

/// The document a row is indexed as, or none when it is not searched
/// (a removed rule, an open ask, an archived page, a deleted post).
fn doc_of(around: &mut Around<'_>, kind: RowKind, body: &str) -> R<Option<Doc>> {
    let conn = around.conn;
    Ok(match kind {
        RowKind::Rule => {
            let Ok(rule) = serde_json::from_str::<Rule>(body) else { return Ok(None) };
            if rule.state != RuleState::Active || rule.removed.is_some() || rule.replaced_by.is_some() || rule.text.trim().is_empty() {
                return Ok(None);
            }
            let project = match &rule.scope {
                Scope::Workspace => None,
                Scope::Project { project } => Some(project.to_string()),
            };
            let role_name = match &rule.role {
                Some(role) => ctx::get::<Role>(conn, role.as_str())?.map(|r| r.name).unwrap_or_default(),
                None => String::new(),
            };
            Some(Doc {
                audience: if project.is_some() { "project" } else { "workspace" },
                project,
                role: rule.role.as_ref().map(|r| r.to_string()),
                at: Some(rule.origin.at),
                title: first_sentence(&rule.text),
                body: rule.text.trim().to_owned(),
                alias: role_name,
                ..Doc::default()
            })
        }
        RowKind::Role => {
            let Ok(role) = serde_json::from_str::<Role>(body) else { return Ok(None) };
            if role.built_in.is_some() || role.text.trim().is_empty() {
                return Ok(None);
            }
            let project = match &role.scope {
                Scope::Workspace => None,
                Scope::Project { project } => Some(project.to_string()),
            };
            Some(Doc {
                audience: if project.is_some() { "project" } else { "workspace" },
                project,
                title: line_of(&role.name, TITLE_MOST),
                body: role.text.trim().to_owned(),
                ..Doc::default()
            })
        }
        RowKind::Ask => {
            let Ok(ask) = serde_json::from_str::<Ask>(body) else { return Ok(None) };
            if ask.state != AskState::Answered {
                return Ok(None);
            }
            let answered_at = ask.parts.iter().filter_map(|p| p.answer.as_ref().map(|a| a.at)).max();
            let Some(answered_at) = answered_at else { return Ok(None) };
            let (audience, contact) = around.audience(ask.thread.as_ref(), ask.project.as_ref())?;
            let (asked, answered, by_owner) = ask_lines(&ask);
            let mut text = String::new();
            if !ask.brief.context.trim().is_empty() {
                text.push_str(ask.brief.context.trim());
                text.push('\n');
            }
            text.push_str(&answered);
            Some(Doc {
                project: ask.project.as_ref().map(|p| p.to_string()),
                thread: ask.thread.as_ref().map(|t| t.to_string()),
                contact,
                audience,
                at: Some(answered_at),
                title: line_of(&ask.title, TITLE_MOST),
                heading: asked,
                body: text,
                alias: ask.all_gates().join(", "),
                answered_by: Some(if by_owner { "owner" } else { "hive" }.to_owned()),
                ..Doc::default()
            })
        }
        RowKind::WikiPage => {
            let Ok(page) = serde_json::from_str::<WikiPage>(body) else { return Ok(None) };
            if page.archived {
                return Ok(None);
            }
            // A contact's page is the owner's alone: never a project's,
            // Home's or another contact's conversation's to recall.
            let (project, audience, contact) = match (&page.project, &page.contact) {
                (Some(project), _) => (Some(project.to_string()), "project", None),
                (None, Some(contact)) => (None, "owner", Some(contact.to_string())),
                (None, None) => return Ok(None),
            };
            Some(Doc {
                project,
                audience,
                contact,
                at: Some(page.updated_at),
                title: line_of(&page.title, TITLE_MOST),
                heading: headings(&page.body).join("\n"),
                body: page.body.clone(),
                alias: format!("{} {}", page.slug, page.summary),
                path: Some(page.slug.clone()),
                standing: page.pinned || wiki_is_rules(&page.slug),
                ..Doc::default()
            })
        }
        RowKind::Outcome => {
            let Ok(outcome) = serde_json::from_str::<Outcome>(body) else { return Ok(None) };
            let state = match outcome.state {
                OutcomeState::Open => "open",
                OutcomeState::Later => "later",
                OutcomeState::Done => "done",
            };
            Some(Doc {
                project: Some(outcome.project.to_string()),
                audience: "project",
                at: outcome.statement.as_ref().map(|s| s.at),
                title: line_of(&outcome.title, TITLE_MOST),
                body: outcome.statement.as_ref().map(|s| s.text.trim().to_owned()).unwrap_or_default(),
                alias: format!("outcome {state}"),
                ..Doc::default()
            })
        }
        RowKind::BoardPost => {
            let Ok(post) = serde_json::from_str::<BoardPost>(body) else { return Ok(None) };
            if post.deleted || post.kind == BoardPostKind::Notice || post.body.trim().is_empty() {
                return Ok(None);
            }
            let labels = post.labels.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
            Some(Doc {
                project: Some(post.project.to_string()),
                audience: "project",
                path: Some(post.path.clone()),
                at: Some(post.at),
                title: line_of(post.body.lines().next().unwrap_or_default(), TITLE_MOST),
                heading: post.path.clone(),
                body: post.body.clone(),
                alias: labels,
                ..Doc::default()
            })
        }
        RowKind::Decision => {
            let Ok(decision) = serde_json::from_str::<DecisionRow>(body) else { return Ok(None) };
            if decision.status == DecisionStatus::Retracted {
                return Ok(None);
            }
            let (audience, contact) = around.audience(decision.thread.as_ref(), Some(&decision.project))?;
            let who = match decision.decided_by {
                DecisionAuthor::Owner => "decided by the owner",
                DecisionAuthor::Agent => "decided by an agent",
            };
            let mut text = format!("{} ({who})", decision.statement.trim());
            if let Some(rationale) = decision.rationale.as_deref().filter(|r| !r.trim().is_empty()) {
                text.push_str(&format!("\nWhy: {}", rationale.trim()));
            }
            if let Some(next) = &decision.superseded_by {
                text.push_str(&format!("\nSuperseded by {next}"));
            }
            Some(Doc {
                project: Some(decision.project.to_string()),
                thread: decision.thread.as_ref().map(|t| t.to_string()),
                contact,
                audience,
                at: Some(decision.at),
                title: line_of(&decision.title, TITLE_MOST),
                body: text,
                alias: format!("decision {} {}", decision.status.as_str(), decision.decided_by.as_str()),
                answered_by: Some(decision.decided_by.as_str().to_owned()),
                // The successor's document, as M5's edges name one (`<kind>:<row id>`).
                superseded_by: decision.superseded_by.as_ref().map(|d| format!("decision:{d}")),
                ..Doc::default()
            })
        }
        RowKind::AssistantNote => {
            let Ok(note) = serde_json::from_str::<AssistantNoteRow>(body) else { return Ok(None) };
            // Owner-only recall, whatever its scope (`owner`: the owner's
            // own assistant work); its scope is kept in `path`, so a
            // contact's scoped reach (Assistant Hive Mind S2) filters on it
            // in SQL. The contact it is kept with, or about, or whose
            // conversation wrote it, in `contact`.
            let mut text = note.body.trim().to_owned();
            if let Some(next) = &note.superseded_by {
                text.push_str(&format!("\nSuperseded by {next}"));
            }
            Some(Doc {
                thread: note.author_thread.as_ref().map(|t| t.to_string()),
                contact: note.contact_id.as_ref().or(note.author_contact_id.as_ref()).map(|c| c.to_string()),
                audience: "owner",
                path: Some(note.scope.as_str().to_owned()),
                at: Some(note.at),
                title: line_of(&note.title, TITLE_MOST),
                body: text,
                alias: format!("assistant note {} {}", note.scope.as_str().replace('_', " "), note.status.as_str()),
                superseded_by: note.superseded_by.as_ref().map(|n| format!("assistant_note:{n}")),
                // Who wrote it, held in SQL apart from whom it is about
                // (`reach_cond` `?13`, S2 Review 1 P1-2): `owner` for the
                // owner's side, else the writing contact's id.
                answered_by: Some(note.author_contact_id.as_ref().map_or_else(|| "owner".to_owned(), ToString::to_string)),
                ..Doc::default()
            })
        }
        _ => None,
    })
}

/// Where the deterministic words of a document's `alias` end and the names
/// it went by before begin: a control character, which the tokenizer
/// takes as a space and no indexed text ever holds ([`clean_marks`]).
const PRIOR_MARK: char = '\u{1D}';
/// Where the names it went by before end and the aliases written by its
/// enrichment ([`apply_enrichment`]) begin.
const ENRICHED_MARK: char = '\u{1F}';
/// The most characters of the names a document went by before, the oldest
/// let go first.
const PRIOR_MOST: usize = 480;
/// The most characters of the aliases its enrichment wrote.
const ENRICHED_MOST: usize = 600;
/// The most alias phrases one enrichment adds, and the most characters of
/// each.
const ENRICHED_PHRASES_MOST: usize = 16;
const ENRICHED_PHRASE_MOST: usize = 80;

/// A text with neither alias mark in it.
fn clean_marks(text: &str) -> String {
    text.replace([PRIOR_MARK, ENRICHED_MARK], " ")
}

/// A stored `alias`'s three parts: its deterministic words, the names it
/// went by before, and the aliases its enrichment wrote.
fn split_alias(alias: &str) -> (&str, &str, &str) {
    let (left, enriched) = alias.split_once(ENRICHED_MARK).unwrap_or((alias, ""));
    let (det, prior) = left.split_once(PRIOR_MARK).unwrap_or((left, ""));
    (det, prior, enriched)
}

/// A stored `alias` from its three parts: the deterministic words alone
/// where it has nothing else.
fn join_alias(det: &str, prior: &str, enriched: &str) -> String {
    if prior.is_empty() && enriched.is_empty() {
        return det.to_owned();
    }
    format!("{det}{PRIOR_MARK}{prior}{ENRICHED_MARK}{enriched}")
}

/// Names or phrases kept one a line (an alias's earlier names, its
/// enrichment's phrases), each redacted as every word indexed is.
fn redact_lines(text: &str) -> String {
    text.lines().map(|line| clean_marks(&crate::redact::secrets(line))).collect::<Vec<_>>().join("\n")
}

/// An alias as it is given: its marks as spaces.
fn alias_plain(alias: &str) -> String {
    alias.replace([PRIOR_MARK, ENRICHED_MARK], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The names a document went by before, with `name` kept besides (a title
/// or a slug it had until this write), one a line, the newest last and
/// the oldest let go past [`PRIOR_MOST`]; never its name now.
fn with_prior(prior: &str, name: &str, now_names: &[&str]) -> String {
    let mut names: Vec<String> = prior.lines().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect();
    let name = line_of(&clean_marks(name), TITLE_MOST);
    if !name.is_empty() && !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
        names.push(name);
    }
    names.retain(|n| !now_names.iter().any(|now| now.trim().eq_ignore_ascii_case(n)));
    while names.iter().map(|n| n.len() + 1).sum::<usize>() > PRIOR_MOST && !names.is_empty() {
        names.remove(0);
    }
    names.join("\n")
}

/// A stable stamp of a document's words and time: what an enrichment
/// scheduled from it was made of, so one that lands after it changed is
/// refused ([`apply_enrichment`]). FNV-1a, 64 bits, as hex.
fn stamp_of(title: &str, body: &str, at: Millis) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in title.bytes().chain([0u8]).chain(body.bytes()).chain([0u8]).chain(at.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// What the index held of a document before this write.
struct Had {
    fts: i64,
    at: Millis,
    title: String,
    path: Option<String>,
    superseded_by: Option<String>,
    body: String,
    alias: String,
}

/// Runs `sql` over `curated_state`, where the record has it: a table made
/// by hand (a test's), or a step on a record from before it, has none, and
/// is checked whole when it is next opened.
fn state_write(conn: &Connection, sql: &str, params: impl rusqlite::Params) -> rusqlite::Result<()> {
    match conn.prepare_cached(sql) {
        Ok(mut stmt) => stmt.execute(params).map(|_| ()),
        Err(err) => {
            let made: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'curated_state')", [], |row| row.get(0))?;
            if made {
                Err(err)
            } else {
                Ok(())
            }
        }
    }
}

/// Events were written at `rev`, numbered `first` to `last`, with every
/// document they changed already written: the index is in step up to them.
/// Only from the revision and the event right before them, so where another
/// build wrote in between, what it wrote is never taken as followed.
pub(crate) fn advanced(conn: &Connection, rev: Revision, first: u64, last: u64) -> R<()> {
    let (rev, first, last) = (rev.0 as i64, first as i64, last as i64);
    Ok(state_write(
        conn,
        "UPDATE curated_state SET last_rev = ?1, last_seq = ?2 WHERE id = 1 AND last_rev = ?1 - 1 AND last_seq = ?3 - 1",
        params![rev, last, first],
    )?)
}

/// Something the index follows could not be read: the next open checks
/// every document.
fn mark_dirty(conn: &Connection) -> R<()> {
    Ok(state_write(conn, "UPDATE curated_state SET dirty = 1 WHERE id = 1", [])?)
}

/// Whether an error says the index may be damaged, so it would fail the
/// same way until it is put right: SQLite finds a table of it malformed (a
/// row of its words gone: `fts5: missing row`), one of the tables FTS5
/// keeps it in is not there, or FTS5 fails with no word of why. Never what
/// says something of this moment alone (busy, locked, a full disk, a read
/// cut short), nor a refusal, which is no error of SQLite's. A malformed
/// table is not named, so from a change it may be any of the record's.
pub(crate) fn damaged(err: &rusqlite::Error) -> bool {
    use rusqlite::ffi::{SQLITE_CORRUPT, SQLITE_ERROR};
    match err.sqlite_error().map(|e| e.extended_code & 0xff) {
        Some(SQLITE_CORRUPT) => true,
        Some(SQLITE_ERROR) => {
            let said = err.to_string();
            said.contains("curated_") || said.contains("SQL logic error")
        }
        _ => false,
    }
}

/// A read or a write of the index failed with `err`, and what it did is
/// rolled back: where that says the index may be damaged ([`damaged`]), the
/// next open is told to put it right ([`mend`]). Nothing else would: the
/// change that failed left no trace, and an open looks at no document
/// between the first and the last ([`in_step`]). Best effort, in a write of
/// its own: where it cannot be said now, the next failure says it.
///
/// A `reader`'s connection may not write, and may be inside a read of an
/// older state, so it is said on one opened for it, which waits a second at
/// most for the writer and never folds the log back. So it is where the
/// connection that writes is inside a transaction of its caller's, which is
/// never made to write for this.
pub(crate) fn note_damage(conn: &Connection, reader: bool, err: &rusqlite::Error) {
    if !damaged(err) {
        return;
    }
    const MARK: &str = "UPDATE curated_state SET dirty = 1 WHERE id = 1 AND dirty = 0";
    let on_its_own = || -> rusqlite::Result<usize> {
        use rusqlite::{config::DbConfig, OpenFlags};
        let known: bool = conn.query_row("SELECT dirty != 0 FROM curated_state WHERE id = 1", [], |row| row.get(0))?;
        let Some(path) = conn.path().filter(|path| !known && !path.is_empty()) else { return Ok(0) };
        let writer = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        writer.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        writer.execute_batch("PRAGMA busy_timeout = 1000; PRAGMA wal_autocheckpoint = 0;")?;
        writer.execute(MARK, [])
    };
    let marked = if reader || !conn.is_autocommit() { on_its_own() } else { conn.execute(MARK, []) };
    if marked.is_ok_and(|rows| rows > 0) {
        eprintln!("pill-record: warning: SQLite found damage in the record ({err}): Memory's curated index is checked, and made again where it can be, the next time the record is opened");
    }
}

/// Fails, for damage, unless every page of `tables` and of their indexes
/// (and of an index named among them) is theirs alone ([`shared`]), so to
/// drop or clear them frees nothing of another's. Nothing to prove where none
/// is there.
///
/// Whatever cannot be read, or says something else, is no proof. Reads the
/// whole file, so only before something is let go of, which is never on an
/// open that finds the tier as it was left. `quick_check` fails while
/// `curated_fts` lacks a table of its own: [`empty_tables`] first.
fn theirs_alone(conn: &Connection, tables: &[&str]) -> rusqlite::Result<()> {
    proven_alone(conn, tables, None, &mut Checked::default())
}

/// [`theirs_alone`], where tables of the round `fresh` ([`set_aside`]) are
/// told apart, with what was `checked` already of the file as it is.
fn proven_alone(conn: &Connection, tables: &[&str], fresh: Option<&str>, checked: &mut Checked) -> rusqlite::Result<()> {
    let past_inert = !tables.iter().any(|table| table.starts_with(ASIDE));
    let inert = |table: &str| past_inert && table.starts_with(ASIDE) && !fresh.is_some_and(|round| table.starts_with(round));
    let unproven = |why: &str| malformed(&format!("nothing of {} is dropped, since its pages may be another's: {why}", tables.join(", ")));
    match shared(conn, tables, inert, checked) {
        Ok(None) => Ok(()),
        Ok(Some(why)) => Err(unproven(&why)),
        // What says something of this moment alone is that; all else is no
        // proof.
        Err(err) if damaged(&err) || crate::schema::transient(&err) => Err(err),
        Err(err) => Err(unproven(&err.to_string())),
    }
}

/// Why the pages of `tables` and of their indexes may be another's, if they
/// may.
///
/// A page older than the rest of the file (a write the disk lost) reads as
/// well as any, and names pages let go of since: the history's by now, or
/// free ones. SQLite drops such a table without a word. The pages of the
/// first kind would be written over, and those of the second given out twice.
///
/// - By `dbstat`, which walks a table as a drop does: every page of it reads,
///   and none is under the name of anything else. Every page of what is not
///   the tier's has to read too, or what is under it is not known; and what
///   it names has to be told ([`Unfollowed`]). One of the tier's own need
///   not: no table with such a page is ever let go of.
/// - By `quick_check`, which counts the uses of each page, the free ones
///   first: SQLite gives no list of those. How many there are would not do:
///   the pages an old one no longer names are nobody's, and make up for
///   those it wrongly does ([`used_twice`]).
///
/// One other may name them: one that is `inert`, as a table set aside is
/// ([`set_aside`]). It is never read or written again, and never dropped unless proven alone itself, so
/// whichever of the two a page was first given to, to let go of it here frees
/// it once and changes nothing anyone reads. Its name on a page the index was
/// given since says nothing against the index, which would else be out of use
/// for good. But `quick_check` then finds pages used twice that are not free,
/// so what it says is read link by link ([`first_reached`]), none of which
/// may be another's, and the tables have to be sound by themselves. Which are
/// inert is the caller's to say. To let go of `tables` ([`proven_alone`]),
/// those set aside are, but not:
///
/// - where one of `tables` is itself set aside: what it shares it may only
///   seem to own;
/// - for one of the round `fresh`, set aside from beside `tables` a moment
///   ago ([`mend_aside`]): `tables` are kept there, words and all, and one
///   that names pages of what it stood beside may hold what was never its
///   own. [`set_tier_aside`] names no such round: the index it lets go of is
///   kept no more than the tables it stood beside, so what it holds does not
///   matter, and a page it shares with them is freed once, by it. Theirs is
///   then a free one, or another's, so [`drop_aside`] never lets go of them.
///
/// SQLite's own list of tables is proven as any other where `tables` names
/// it (`sqlite_schema`).
fn shared(conn: &Connection, tables: &[&str], inert_table: impl Fn(&str) -> bool, checked: &mut Checked) -> rusqlite::Result<Option<String>> {
    let mut objects = conn.prepare("SELECT name, tbl_name, rootpage FROM sqlite_master WHERE rootpage > 0")?;
    let (mut names, mut roots, mut tiers, mut inert, mut whole) = (HashSet::new(), HashSet::new(), HashSet::new(), HashSet::new(), HashSet::new());
    // Which does not list itself.
    if tables.contains(&LISTED_IN) {
        names.insert(LISTED_IN.to_owned());
        roots.insert(1);
        whole.insert(LISTED_IN.to_owned());
    }
    let mut rows = objects.query([])?;
    while let Some(row) = rows.next()? {
        let (name, table, root): (String, String, i64) = (row.get(0)?, row.get(1)?, row.get(2)?);
        if KEPT_IN.contains(&table.as_str()) || table.starts_with(ASIDE) {
            tiers.insert(name.clone());
        }
        if tables.contains(&table.as_str()) || tables.contains(&name.as_str()) {
            names.insert(name);
            roots.insert(root);
            whole.insert(table);
        } else if inert_table(&table) {
            inert.insert(name);
        }
    }
    if names.is_empty() {
        return Ok(None);
    }
    let (mut pages, mut links, mut unfollowed) = (HashSet::new(), PageLinks::default(), Unfollowed::default());
    let mut of = conn.prepare("SELECT pageno, pagetype, path FROM dbstat WHERE name = ?1")?;
    for name in &names {
        let mut rows = of.query([name])?;
        while let Some(row) = rows.next()? {
            let page = row.get::<_, i64>(0)?;
            if row.get_ref(1)?.as_str()? == "corrupted" {
                return Ok(Some(format!("a page of {name} does not read")));
            }
            if !pages.insert(page) {
                return Ok(Some(format!("page {page} is named twice, once by {name}")));
            }
            unfollowed.saw(name, row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?);
            if !inert.is_empty() {
                links.add(row.get_ref(2)?.as_str()?, page);
            }
        }
    }
    if !roots.is_subset(&pages) {
        return Ok(Some("SQLite does not say which they are".into()));
    }
    let mut with_inert = false;
    let mut all = conn.prepare("SELECT name, pageno, pagetype, path FROM dbstat")?;
    let mut rows = all.query([])?;
    while let Some(row) = rows.next()? {
        let (name, page) = (row.get_ref(0)?.as_str()?, row.get::<_, i64>(1)?);
        if names.contains(name) {
            continue;
        }
        let set_aside = inert.contains(name);
        if pages.contains(&page) {
            if !set_aside {
                return Ok(Some(format!("page {page} is one of {name}")));
            }
            with_inert = true;
        }
        if row.get_ref(2)?.as_str()? == "corrupted" && !tiers.contains(name) {
            return Ok(Some(format!("a page of {name} does not read")));
        }
        if !tiers.contains(name) {
            unfollowed.saw(name, row.get_ref(2)?.as_str()?, row.get_ref(3)?.as_str()?);
        }
        if set_aside {
            links.add(row.get_ref(3)?.as_str()?, page);
        }
    }
    if let Some((name, _)) = unfollowed.0.iter().next() {
        return Ok(Some(format!("a page of {name} names others that are not told")));
    }
    if !with_inert {
        return Ok(used_twice(checked.said(conn)?, &pages, &roots).map(str::to_owned));
    }
    // By themselves: neither the free pages nor any other table is looked at.
    // All that is wrong with their pages is in the first row, headed so, and
    // not each line of it says of which tree. Without that, the first is of
    // their rows: an index short of one says nothing of whose its pages are.
    for table in &whole {
        let said: String = conn.query_row(&format!("PRAGMA quick_check('{}')", table.replace('\'', "''")), [], |row| row.get(0))?;
        if said.starts_with(HEADED) {
            return Ok(Some(format!("{table} is not sound: {}", first_problem(&said))));
        }
    }
    let said = checked.said(conn)?;
    if let Some(line) = said.lines().find(|line| line.contains("reelist")) {
        return Ok(Some(line.to_owned()));
    }
    let Some(told) = Told::of(said) else { return Ok(Some("what SQLite says of the file's pages is not understood".into())) };
    // What `dbstat` does not tell of, SQLite may: a table that is not among
    // these, one of the tier's own whose page does not read as well. It says
    // so of the page where that one joins them, which may be one over theirs
    // in a table that is `inert`: it goes no further there.
    let named: HashSet<(i64, i64)> = links.0.iter().map(|link| (link.from, link.to)).collect();
    let reaches = links.over(&pages);
    if let Some((from, page)) = told.twice.iter().find(|link| reaches.contains(&link.1) && !named.contains(link)) {
        return Ok(Some(format!("page {page} is named by page {from}, of another table")));
    }
    let first = first_reached(&links.0, &told);
    if let Some(page) = pages.iter().find(|page| !first.contains(page)) {
        return Ok(Some(format!("page {page}, which a table set aside names too, may be free")));
    }
    // Nor did another table go on to theirs from one over them, which it came
    // to first: it is of the page they are named by that SQLite says so. One
    // it did not go on from, free by now, says nothing against them.
    let went_on = told.twice.iter().filter(|(from, to)| *from != PageLink::FIRST && reaches.contains(to)).map(|(from, _)| from).chain(told.broken.iter());
    Ok(went_on.into_iter().find(|page| reaches.contains(page) && !first.contains(page)).map(|page| format!("page {page}, by which a table set aside names one of them, may be another's")))
}

/// SQLite's own list of tables, as `dbstat` and `quick_check` name it.
const LISTED_IN: &str = "sqlite_schema";

/// How what `quick_check` and `integrity_check` say of pages begins.
const HEADED: &str = "*** in database ";

/// The first line of what either `said` that is of something wrong.
fn first_problem(said: &str) -> &str {
    said.lines().find(|line| !line.starts_with(HEADED)).unwrap_or(said)
}

/// Pages of trees that name others, by their table and their path, none of
/// which `dbstat` has listed yet. It lists none where the last of them reads
/// as page 0, and says nothing of it, though SQLite goes on to the rest: what
/// is under such a page may be any page there is.
#[derive(Default)]
struct Unfollowed(HashSet<(String, String)>);

impl Unfollowed {
    /// A page as `dbstat` lists it, after the one that names it.
    fn saw(&mut self, name: &str, kind: &str, path: &str) {
        if kind == "overflow" {
            return;
        }
        if let Some((over, _)) = path.trim_end_matches('/').rsplit_once('/') {
            self.0.remove(&(name.to_owned(), format!("{over}/")));
        }
        if kind == "internal" {
            self.0.insert((name.to_owned(), path.to_owned()));
        }
    }
}

/// What `quick_check` said of the whole file, kept while the file is as it
/// was: it reads all of it. Whoever keeps one says when it writes anything
/// ([`Checked::changed`]); what another connection wrote is seen here.
#[derive(Default)]
struct Checked(Option<(i64, String)>);

impl Checked {
    /// Its first row alone, which says all there is of pages, however many
    /// the rest would say. As many as there may be, or it stops short.
    fn said(&mut self, conn: &Connection) -> rusqlite::Result<&str> {
        let version: i64 = conn.query_row("PRAGMA data_version", [], |row| row.get(0))?;
        let kept = match self.0.take() {
            Some(kept) if kept.0 == version => kept,
            _ => {
                #[cfg(test)]
                tests::CHECKS.with(|checks| checks.set(checks.get() + 1));
                (version, conn.query_row("PRAGMA quick_check(2147483647)", [], |row| row.get(0))?)
            }
        };
        Ok(&self.0.insert(kept).1)
    }

    /// The file is about to change, or may have.
    fn changed(&mut self) {
        self.0 = None;
    }
}

/// How the pages of trees are reached, link by link, as `dbstat` lists them:
/// a tree's first page, then what each page names, before what comes after.
#[derive(Default)]
struct PageLinks(Vec<PageLink>, Vec<i64>);

struct PageLink {
    /// The page that names it; none names a tree's first ([`PageLink::FIRST`]).
    from: i64,
    to: i64,
    /// It leads to a page a row goes on in, from which nothing else is named.
    over: bool,
    /// The link to the page before it, in a row too long for its own page.
    after: Option<usize>,
}

impl PageLink {
    const FIRST: i64 = 0;
}

impl PageLinks {
    /// The page at `path`: `/` for a tree's first, `/1c2/` for one it names,
    /// `/1c2/000+000001` for the second of those a row of that goes on in.
    fn add(&mut self, path: &str, page: i64) {
        let PageLinks(links, over) = self;
        let depth = path.matches('/').count();
        let link = match path.rsplit_once('+') {
            // One that names no page `dbstat` listed is reached from none.
            Some((_, nth)) => PageLink { from: over.get(depth.wrapping_sub(1)).copied().unwrap_or(-1), to: page, over: true, after: nth.contains(|c| c != '0').then(|| links.len().wrapping_sub(1)) },
            None => {
                over.truncate(depth.saturating_sub(1));
                let from = if depth == 1 { PageLink::FIRST } else { over.get(depth.wrapping_sub(2)).copied().unwrap_or(-1) };
                over.push(page);
                PageLink { from, to: page, over: false, after: None }
            }
        };
        links.push(link);
    }

    /// `pages`, and every page they are reached by: those of a row that goes
    /// on in one, before it, as well.
    fn over(&self, pages: &HashSet<i64>) -> HashSet<i64> {
        let mut over = pages.clone();
        loop {
            let before = over.len();
            for link in &self.0 {
                if over.contains(&link.to) {
                    if link.from != PageLink::FIRST {
                        over.insert(link.from);
                    }
                    if let Some(after) = link.after.and_then(|n| self.0.get(n)) {
                        over.insert(after.to);
                    }
                }
            }
            if over.len() == before {
                return over;
            }
        }
    }
}

/// What `quick_check` said of the pages of trees.
#[derive(Default)]
struct Told {
    /// The links that led to a page come to before: the page each is from
    /// ([`PageLink::FIRST`] for a tree's first), and the page it names.
    twice: HashSet<(i64, i64)>,
    /// The pages it may have stopped at.
    broken: HashSet<i64>,
}

impl Told {
    /// None where a line of it is not one known to say this, or to say
    /// nothing of what was come to: another SQLite may word them otherwise.
    fn of(said: &str) -> Option<Told> {
        const TWICE: &str = "2nd reference to page ";
        let mut told = Told::default();
        for line in said.lines() {
            if let Some(page) = line.strip_prefix(TWICE) {
                told.twice.insert((PageLink::FIRST, page.parse().ok()?));
            } else if let Some(rest) = line.strip_prefix("Tree ") {
                // `Tree 5 page 7 cell 3: ` or `Tree 5 page 7: `, then what of it.
                let (at, what) = rest.split_once(" page ")?.1.split_once(": ")?;
                let from = at.split(' ').next()?.parse().ok()?;
                if let Some(page) = what.strip_prefix(TWICE) {
                    told.twice.insert((from, page.parse().ok()?));
                } else if what != "Child page depth differs" && !(what.starts_with("Rowid ") && what.ends_with(" out of order")) {
                    told.broken.insert(from);
                }
            } else {
                // Of a page nothing names, or of the room on one, looked at
                // once all it names was.
                let harmless = line == "ok" || line.starts_with(HEADED) || line.starts_with("Page ") && line.ends_with(": never used") || line.starts_with("Multiple uses for byte ") || line.starts_with("Fragmentation of ");
                if !harmless {
                    return None;
                }
            }
        }
        Some(told)
    }
}

/// The pages `links` name that `quick_check`, going by what it `told`, came
/// to for the first time by one of them: none of those is free.
///
/// It marks the free pages first, then walks every tree from its first page.
/// It goes on from a page only the first time it comes to it, and each other
/// time says so (`2nd reference`), naming the page it came from. So a link
/// was followed, and led to a page not marked before, where the page it is
/// from was itself come to first, reads, and nothing is said of the link.
/// That no line names a page is not enough: it may never have been come to,
/// under one that was reached by two tables. Nor that the page over it was
/// come to first: where that was as one a row goes on in, `quick_check` did
/// not look for what else it names, though it is a page of a tree as well.
fn first_reached(links: &[PageLink], Told { twice, broken }: &Told) -> HashSet<i64> {
    let (mut first, mut walked) = (HashSet::new(), HashSet::new());
    let mut followed = vec![false; links.len()];
    loop {
        let mut more = false;
        for (n, link) in links.iter().enumerate() {
            let come_to = link.from == PageLink::FIRST || walked.contains(&link.from) && !broken.contains(&link.from);
            if !followed[n] && come_to && link.after.is_none_or(|after| followed.get(after) == Some(&true)) && !twice.contains(&(link.from, link.to)) {
                followed[n] = true;
                first.insert(link.to);
                if !link.over {
                    walked.insert(link.to);
                }
                more = true;
            }
        }
        if !more {
            return first;
        }
    }
}

/// The line of what `quick_check` `said` that tells one of `pages` is used
/// twice, that something is wrong with a table whose first page is one of
/// `roots`, or that the list of free pages is not to be relied on.
fn used_twice<'a>(said: &'a str, pages: &HashSet<i64>, roots: &HashSet<i64>) -> Option<&'a str> {
    let number = |text: &str| text.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<i64>().ok());
    said.lines().find(|line| {
        let tree = line.strip_prefix("Tree ").is_some_and(|rest| number(rest).is_none_or(|root| roots.contains(&root)));
        let twice = line.split_once("2nd reference to page ").is_some_and(|(_, page)| number(page).is_none_or(|page| pages.contains(&page)));
        tree || twice || line.contains("reelist")
    })
}

/// `curated_state` made where the record has none, or one of another
/// shape: before the index is filled or checked whole, so no document
/// written has to look for it. One of another shape is dropped only where
/// its pages are its own ([`theirs_alone`]).
pub(crate) fn make_state(conn: &Connection) -> rusqlite::Result<()> {
    if state_shaped(conn)? {
        return Ok(());
    }
    theirs_alone(conn, &["curated_state"])?;
    conn.execute_batch(&format!("DROP TABLE IF EXISTS curated_state; {STATE}"))
}

/// The index was just made, or checked whole ([`create`], [`reconcile`]):
/// `curated_state` ([`make_state`]) says so, in the same transaction. Still
/// `dirty` where what a search finds documents by was in doubt and is not
/// `mended`: the next open tries again.
pub(crate) fn mark_in_step(conn: &Connection, mended: bool) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO curated_state (id, stamp, schema_version, last_rev, last_seq, doc_count, dirty) \
         VALUES (1, ?1, ?2, (SELECT COALESCE(MAX(rev), 0) FROM events), (SELECT COALESCE(MAX(seq), 0) FROM events), (SELECT count(*) FROM curated_doc), ?3)",
        params![stamp(), crate::migrate::CURRENT_SCHEMA_VERSION, !mended],
    )?;
    Ok(())
}

/// Sets `tables` aside, those of them there are, in the caller's
/// transaction: renamed, never read, cleared or dropped. SQLite can do none
/// of those to a table with a damaged page, and FTS5 can neither drop nor
/// rename an index whose settings or whose first rows do not read. To
/// rename one of the tables it is kept in touches the record's schema alone.
/// What takes their place is the caller's to make; [`drop_aside`] then lets
/// go of those that can be. Answers what the names of all of them begin with.
fn set_aside(conn: &Connection, tables: &[&str]) -> rusqlite::Result<String> {
    let named = |name: &str| -> rusqlite::Result<bool> { conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name GLOB ?1)", [name], |row| row.get(0)) };
    let mut free = None;
    for n in 1..=ASIDE_MOST {
        if !named(&format!("{ASIDE}{n}_*"))? {
            free = Some(n);
            break;
        }
    }
    let Some(n) = free else { return Err(malformed(&format!("tables were set aside {ASIDE_MOST} times already"))) };
    for table in tables {
        if named(table)? {
            conn.execute_batch(&format!("ALTER TABLE {table} RENAME TO {ASIDE}{n}_{table}"))?;
        }
    }
    Ok(format!("{ASIDE}{n}_"))
}

/// The whole tier set aside ([`set_aside`]), for [`create`] to make it again
/// from the live rows in the same transaction. Its index over the documents
/// goes with their table but keeps its name, so it has to be dropped: where
/// that one is damaged, or its pages are not its own ([`theirs_alone`]),
/// this fails.
pub(crate) fn set_tier_aside(conn: &Connection) -> rusqlite::Result<()> {
    set_aside(conn, KEPT_IN)?;
    empty_tables(conn, true)?;
    theirs_alone(conn, &["curated_doc_scope"])?;
    conn.execute_batch("DROP INDEX IF EXISTS curated_doc_scope")
}

/// Lets go of what was set aside ([`set_aside`]), once what took its place
/// is kept: the tables set aside together in one transaction, all of them or
/// none, as where the tier is dropped to be made again ([`create`]). Best
/// effort, and never in a caller's transaction: what is left is read by
/// nothing, and tried again the next time any is set aside.
///
/// Never a table whose pages are not proven its own ([`theirs_alone`]): one
/// with a page older than the rest of the file may name the history's. Nor
/// one alone: that another of its round cannot be dropped says it is not to
/// be trusted either. Nor is one that stays ever written to, not to erase
/// the words it holds either, though no purge reaches them.
///
/// The file is checked again only after a round that may have changed it.
pub(crate) fn drop_aside(conn: &Connection) {
    if !conn.is_autocommit() {
        return;
    }
    let rounds = match aside_rounds(conn) {
        Ok(rounds) => rounds,
        Err(err) => return eprintln!("pill-record: warning: what was set aside of Memory's curated index was not let go: {err}"),
    };
    let mut checked = Checked::default();
    for tables in rounds {
        let mut dropped = || -> rusqlite::Result<()> {
            // Rolled back where it is let go of before it is committed.
            let round = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
            proven_alone(&round, &tables.iter().map(String::as_str).collect::<Vec<_>>(), None, &mut checked)?;
            checked.changed();
            for table in &tables {
                round.execute_batch(&format!("DROP TABLE \"{}\"", table.replace('"', "\"\"")))?;
            }
            round.commit()
        };
        if let Err(err) = dropped() {
            eprintln!("pill-record: warning: tables of Memory's curated index set aside for damage could not all be dropped ({err}), so all of them are left in the record as they are, with the words they hold, read by nothing: {}", tables.join(", "));
        }
    }
}

/// The tables set aside, those of one [`set_aside`] together: by the number
/// they were given. One of another name, which nothing here gives, is by
/// itself.
fn aside_rounds(conn: &Connection) -> rusqlite::Result<Vec<Vec<String>>> {
    let mut rounds: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut named = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name GLOB ?1 ORDER BY name")?;
    for name in named.query_map([format!("{ASIDE}*")], |row| row.get::<_, String>(0))? {
        let name = name?;
        let number = name[ASIDE.len()..].split_once('_').map(|(n, _)| n).filter(|n| n.parse::<u32>().is_ok());
        let round = number.map_or_else(|| name.clone(), |n| format!("{ASIDE}{n}_"));
        rounds.entry(round).or_default().push(name);
    }
    Ok(rounds.into_values().collect())
}

/// The tier could be neither brought in step with the live rows nor made
/// again from them: it is put out of use until an open can. Who may be
/// given a document was not checked, so none is: every read of it finds
/// nothing. No change is held up for it: every write of it is left out.
///
/// So what it holds is never brought in step again ([`reconcile`]), only
/// made again from the live rows (`crate::schema::ensure_curated`): a
/// document whose words were purged meanwhile ([`on_remove`]) is one it
/// still has, and would be known by the title it had. Until then those words
/// stay in the file, given to nobody.
///
/// Said in `curated_state`, so on every connection; set aside and made again
/// itself where it is what is damaged (`again`).
pub(crate) fn put_out(conn: &Connection, again: bool) -> rusqlite::Result<()> {
    if again {
        set_aside(conn, &["curated_state"])?;
    }
    make_state(conn)?;
    conn.execute("INSERT OR REPLACE INTO curated_state (id, stamp, schema_version, last_rev, last_seq, doc_count, dirty) VALUES (1, ?1, ?2, 0, 0, 0, 1)", params![OUT, crate::migrate::CURRENT_SCHEMA_VERSION])?;
    Ok(())
}

/// Whether the tier is out of use ([`put_out`]). Not where the record has no
/// `curated_state` (a table made by hand, a step on a record from before
/// it); an error where it does not read, so nothing is given unchecked.
pub(crate) fn out_of_use(conn: &Connection) -> rusqlite::Result<bool> {
    // Prepared once and kept, it finds the table gone only when it runs.
    let said = conn.prepare_cached("SELECT stamp = ?1 FROM curated_state WHERE id = 1").and_then(|mut stmt| stmt.query_row([OUT], |row| row.get(0)).optional());
    said.map(|out| out.unwrap_or(false)).or_else(|err| {
        let made: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'curated_state')", [], |row| row.get(0))?;
        if made {
            Err(err)
        } else {
            Ok(false)
        }
    })
}

/// Whether Memory's curated tier can be used, for whoever keeps the hub up
/// ([`health`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CuratedState {
    /// It is read and followed.
    InUse,
    /// Damaged, and could not be made again: Memory finds nothing in it, and
    /// every open tries again ([`put_out`]).
    OutOfUse,
    /// What says so does not read, or not now.
    Unknown,
}

/// What is known of the curated tier's own state, never of what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CuratedHealth {
    pub state: CuratedState,
    /// It is checked whole at the next open: damage was met, or something
    /// could not be followed. None where that does not read.
    pub in_doubt: Option<bool>,
    /// How many tables damage left in the record, read by nothing
    /// ([`set_aside`]), and at how many times. None where that does not read.
    pub set_aside_tables: Option<usize>,
    pub set_aside_rounds: Option<usize>,
}

/// How the curated tier is, from its one row and the names of the record's
/// tables. Never an error: what does not read is said as not known.
pub(crate) fn health(conn: &Connection) -> CuratedHealth {
    let rounds = aside_rounds(conn).ok();
    CuratedHealth {
        state: match out_of_use(conn) {
            Ok(false) => CuratedState::InUse,
            Ok(true) => CuratedState::OutOfUse,
            Err(_) => CuratedState::Unknown,
        },
        in_doubt: conn.query_row("SELECT dirty != 0 FROM curated_state WHERE id = 1", [], |row| row.get(0)).ok(),
        set_aside_tables: rounds.as_ref().map(|rounds| rounds.iter().map(Vec::len).sum()),
        set_aside_rounds: rounds.map(|rounds| rounds.len()),
    }
}

/// Copies the database `conn` has open into one file at `to`, where nothing
/// may be yet: by `VACUUM INTO`, or, a record that fails on for damage to
/// Memory's curated index alone, as it is ([`copy_past_damage`]). Why it was
/// not copied, where it was not.
pub fn copy_database(conn: &Connection, to: &std::path::Path) -> Result<(), String> {
    // SQLite says a file there is damaged as it says the record is, so which
    // of them it was could not be told after, nor whose the file is.
    match std::fs::symlink_metadata(to) {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
        Err(why) => return Err(format!("{}: {why}", to.display())),
        Ok(_) => return Err(format!("{} is there already", to.display())),
    }
    match conn.execute("VACUUM INTO ?1", [to.to_string_lossy().as_ref()]) {
        Ok(_) => Ok(()),
        Err(err) => copy_past_damage(conn, to, &err),
    }
}

/// Copies the record `conn` has open to `to`, where `VACUUM INTO` could not
/// (`err`): it reads every table, and one of the curated tier's that is
/// damaged, set aside for good ([`set_aside`]) or out of use, does not read.
/// What is at `to` is what that left, and is made again. Why it was not
/// copied, where it was not: nothing is left at `to` then, but for an error
/// that is not of damage, which leaves what is there.
///
/// The copy is page for page (SQLite's online backup), so what is damaged is
/// in it, as it is here: a hub started on it does as this one. SQLite has no
/// way to leave a table out that it cannot drop. So only what nothing reads
/// or writes again goes unread: every other table, SQLite's own list of them
/// among them, is proven whole first, in the same read of the record that is
/// copied, its pages under no other name and not free ([`shared`]), its rows
/// and its indexes agreeing. `VACUUM INTO` would have failed on damage to one
/// of those, and so does this.
///
/// Nothing reads or writes a table set aside, nor, while the tier is out of
/// use ([`out_of_use`]), any of its own but `curated_state`: those may name
/// pages of the history, which is why most are. While it is in use all of
/// them are proven too: the copy would write to them.
fn copy_past_damage(conn: &Connection, to: &std::path::Path, err: &rusqlite::Error) -> Result<(), String> {
    use rusqlite::backup::{Backup, StepResult};
    // A table with an old page may fail for what it holds as well: one row
    // twice where there may be one.
    if !matches!(err.sqlite_error_code(), Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::ConstraintViolation)) {
        return Err(err.to_string());
    }
    // What `VACUUM INTO` left when it failed, whatever comes of this; and
    // nothing of another copy, which SQLite would take for this one's.
    let beside = || ["-wal", "-shm", "-journal"].map(|with| {
        let mut name = to.as_os_str().to_owned();
        name.push(with);
        std::path::PathBuf::from(name)
    });
    let clear_beside = || beside().iter().for_each(|file| drop(std::fs::remove_file(file)));
    match std::fs::remove_file(to) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {why}", to.display())),
        _ => clear_beside(),
    }
    // Rolled back at the end: it only reads.
    let read = Transaction::new_unchecked(conn, TransactionBehavior::Deferred).map_err(|e| e.to_string())?;
    let named = || read.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND rootpage > 0")?.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<Vec<String>>>();
    let tables = named().map_err(|why| if crate::schema::transient(&why) { why.to_string() } else { err.to_string() })?;
    // Another of the hub's databases.
    if !tables.iter().any(|name| KEPT_IN.contains(&name.as_str()) || name.starts_with(ASIDE)) {
        return Err(err.to_string());
    }
    // Why the record is not whole but for the tables set aside and those of
    // the tier's that are `inert`.
    let looked = |inert: &[&str]| -> rusqlite::Result<Option<String>> {
        let inert = |name: &str| name.starts_with(ASIDE) || inert.contains(&name);
        let mut rest: Vec<&str> = tables.iter().map(String::as_str).filter(|name| !inert(name)).collect();
        rest.push(LISTED_IN);
        if let Some(why) = shared(&read, &rest, inert, &mut Checked::default())? {
            return Ok(Some(why));
        }
        for table in &rest {
            let said: String = read.query_row(&format!("PRAGMA integrity_check('{}')", table.replace('\'', "''")), [], |row| row.get(0))?;
            if said != "ok" {
                return Ok(Some(format!("{table}: {}", first_problem(&said))));
            }
        }
        Ok(None)
    };
    let (out, reads) = match out_of_use(&read) {
        Ok(out) => (out, true),
        Err(why) if crate::schema::transient(&why) => return Err(why.to_string()),
        // It says nothing then, so the tier is taken to be in use.
        Err(_) => (false, false),
    };
    // Where it is in use, what is damaged may be the index alone, all that is
    // made again being that. `curated_state` is not: it is written to here.
    let but_the_tier = || looked(KEPT_IN);
    let refused = if out { not_copied(err, looked(REMADE), None, &but_the_tier) } else { not_copied(err, looked(&[]), Some(&|| looked(REMADE)), &but_the_tier) };
    match refused {
        Ok(()) => {}
        Err(NotCopied::Said(why)) => return Err(why),
        // Nothing is written then: it would be to what is damaged.
        Err(NotCopied::ForTheState(why)) => return Err(for_the_state(err, &why, reads)),
        Err(NotCopied::ForTheIndex(why)) => {
            drop(read);
            // The next open would not look for it otherwise. What the record
            // says after is what counts, whoever wrote it.
            note_damage(conn, true, &malformed("the record could not be copied for it"));
            let noted = conn.query_row("SELECT dirty != 0 FROM curated_state WHERE id = 1", [], |row| row.get(0)).unwrap_or(false);
            return Err(for_the_index(err, &why, noted));
        }
    }

    let copied = || -> Result<(), String> {
        let mut copy = Connection::open(to).map_err(|why| why.to_string())?;
        match Backup::new(&read, &mut copy).and_then(|backup| backup.step(-1)).map_err(|why| why.to_string())? {
            StepResult::Done => {}
            step => return Err(format!("the copy did not end: {step:?}")),
        }
        // One file, as `VACUUM INTO` leaves it, whatever log this one has.
        let mode: String = copy.query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0)).map_err(|why| why.to_string())?;
        if !mode.eq_ignore_ascii_case("delete") {
            return Err(format!("the copy was left with a log of its own ({mode})"));
        }
        copy.close().map_err(|(_, why)| why.to_string())
    };
    if let Err(why) = copied() {
        let _ = std::fs::remove_file(to);
        clear_beside();
        return Err(why);
    }
    eprintln!("pill-record: warning: the record was copied page for page, with damaged tables of Memory's curated index in it, read by nothing: every other table of it was found whole ({err})");
    Ok(())
}

/// Why a record was not copied as it is ([`copy_past_damage`]).
#[derive(Debug, PartialEq)]
enum NotCopied {
    /// As it is said, with what to do.
    Said(String),
    /// Damage to what is made again of the tier alone, all else being whole.
    ForTheIndex(String),
    /// Damage to `curated_state`, all that is not of the tier being whole.
    ForTheState(String),
}

/// Looks at the record for why it is not whole, if it is not.
type Look<'a> = &'a dyn Fn() -> rusqlite::Result<Option<String>>;

/// Why a record that `VACUUM INTO` failed on (`err`) is not to be copied as
/// it is, going by what was `looked` at, if it is not. Where the index is in
/// use, `but_the_index` looks at all but what is made again of it; and
/// `but_the_tier` at all but that and `curated_state`.
fn not_copied(err: &rusqlite::Error, looked: rusqlite::Result<Option<String>>, but_the_index: Option<Look<'_>>, but_the_tier: Look<'_>) -> Result<(), NotCopied> {
    let why = match looked {
        Ok(None) => return Ok(()),
        // It says something of this moment alone.
        Err(why) if crate::schema::transient(&why) => return Err(NotCopied::Said(why.to_string())),
        Ok(Some(why)) => why,
        Err(why) => why.to_string(),
    };
    let why = match but_the_index.map(|look| look()) {
        Some(Ok(None)) => return Err(NotCopied::ForTheIndex(why)),
        Some(Err(why)) if crate::schema::transient(&why) => return Err(NotCopied::Said(why.to_string())),
        // What is damaged besides the index, whatever of it is.
        Some(Ok(Some(besides))) => besides,
        Some(Err(_)) | None => why,
    };
    match but_the_tier() {
        Ok(None) => return Err(NotCopied::ForTheState(why)),
        Err(why) if crate::schema::transient(&why) => return Err(NotCopied::Said(why.to_string())),
        Ok(Some(_)) | Err(_) => {}
    }
    Err(NotCopied::Said(format!("{err}; nor can it be copied as it is, since the damage may be outside Memory's search index ({why}): put back a copy of the record from before it was damaged, or repair this one, then try again")))
}

/// What to do where the index alone is damaged ([`NotCopied::ForTheIndex`]).
/// Never to put back an older copy: that would lose history for an index
/// that is made again from it. An open makes it again only where that is
/// `noted` in the record.
fn for_the_index(err: &rusqlite::Error, why: &str, noted: bool) -> String {
    let then = if noted {
        "start the hub on this record again, which makes the index again or puts it out of use, then try again"
    } else {
        "that could not be noted in the record, so starting the hub again would not make the index again: try again once the record can be written to"
    };
    format!("{err}; nor can it be copied as it is, since Memory's search index is damaged ({why}), though all else is whole: {then}")
}

/// What to do where `curated_state` is damaged, and nothing that is not of the
/// index ([`NotCopied::ForTheState`]). An older copy would lose history that is
/// whole, so it comes last. An open sets the table aside and makes another only
/// where it does not read: one that `reads` it writes to, whosever page it is.
fn for_the_state(err: &rusqlite::Error, why: &str, reads: bool) -> String {
    let then = if reads { "repair that table, then try again" } else { "start the hub on this record again, which may repair that table, then try again" };
    format!("{err}; nor can it be copied as it is, since curated_state, the table that says how Memory's search index is, is damaged ({why}). It is the only damaged table outside that index, and the history is whole: {then}. Only as a last resort put back an older copy of the record, which loses what was written since")
}

/// An error that says the index is damaged as SQLite and FTS5 say it
/// ([`damaged`]).
fn malformed(why: &str) -> rusqlite::Error {
    use rusqlite::ffi;
    rusqlite::Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_CORRUPT_VTAB), Some(format!("curated_fts: {why}")))
}

/// Whether `curated_state` is there as this build makes it.
fn state_shaped(conn: &Connection) -> rusqlite::Result<bool> {
    let sql: Option<Option<String>> = conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'curated_state'", [], |row| row.get(0)).optional()?;
    // SQLite keeps a table's words as given, but for `IF NOT EXISTS`.
    let made = STATE.replacen("IF NOT EXISTS ", "", 1);
    Ok(sql.flatten().is_some_and(|sql| sql == made.trim_end_matches(';')))
}

/// Whether the index is in step with every row already, so opening the
/// record need not check it: this build (or one that derives the same)
/// brought it in step, it has followed every event since, and it holds as
/// many documents as were left there. Read in one statement, so of one
/// state of the record, and from the ends of indexes and one count, never
/// a row. A trigger on its tables, which nothing here makes, means its
/// writes may not have done what they say.
///
/// Then the words of its first and last documents are read
/// ([`ends_held`]): a table of `curated_fts` gone or emptied is told by
/// that, as an error or as nothing there. A document damaged between them
/// is told by whatever next reads it ([`note_damage`]).
///
/// Its tables are the caller's to have checked ([`shaped_as_built`]).
pub(crate) fn in_step(conn: &Connection) -> rusqlite::Result<bool> {
    if !state_shaped(conn)? {
        return Ok(false);
    }
    let holds: Option<bool> = conn
        .query_row(
            "SELECT stamp = ?1 AND schema_version = ?2 AND dirty = 0 \
               AND last_rev = (SELECT COALESCE(MAX(rev), 0) FROM events) \
               AND last_seq = (SELECT COALESCE(MAX(seq), 0) FROM events) \
               AND doc_count = (SELECT count(*) FROM curated_doc) \
               AND NOT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND tbl_name IN ('curated_doc', 'curated_fts')) \
             FROM curated_state WHERE id = 1",
            params![stamp(), crate::migrate::CURRENT_SCHEMA_VERSION],
            |row| row.get(0),
        )
        .optional()?;
    Ok(holds.unwrap_or(false) && ends_held(conn)?)
}

/// Whether `curated_fts` holds the words of the first and the last
/// document there are: two rows read by their number, whatever the size of
/// the index.
fn ends_held(conn: &Connection) -> rusqlite::Result<bool> {
    let ends: [Option<i64>; 2] = conn.query_row("SELECT (SELECT min(fts) FROM curated_doc), (SELECT max(fts) FROM curated_doc)", [], |row| Ok([row.get(0)?, row.get(1)?]))?;
    let mut words = conn.prepare("SELECT length(body) FROM curated_fts WHERE rowid = ?1")?;
    for fts in ends.into_iter().flatten() {
        let held: Option<Option<i64>> = words.query_row([fts], |row| row.get(0)).optional()?;
        if held.flatten().is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether what a search finds documents by is in doubt: the index is said
/// to be `dirty`, or an end of it is not there. An error of a lasting kind
/// says so as well.
pub(crate) fn doubted(conn: &Connection) -> rusqlite::Result<bool> {
    let dirty: Option<bool> = if state_shaped(conn)? { conn.query_row("SELECT dirty != 0 FROM curated_state WHERE id = 1", [], |row| row.get(0)).optional()? } else { None };
    Ok(dirty == Some(true) || !ends_held(conn)?)
}

/// Fails where a page of `curated_doc` or of one of its indexes is damaged,
/// or they do not agree. [`reconcile`] reads each document by its id alone,
/// so it would pass one over and every change of a document would fail after.
/// Reads all of it: only where the tier is in doubt ([`doubted`]).
pub(crate) fn docs_sound(conn: &Connection) -> rusqlite::Result<()> {
    let said: String = conn.query_row("PRAGMA integrity_check('curated_doc')", [], |row| row.get(0))?;
    if said == "ok" {
        Ok(())
    } else {
        Err(malformed(&format!("curated_doc is damaged: {said}")))
    }
}

/// What a search finds documents by made again from the words `curated_fts`
/// keeps, where it is in doubt ([`doubted`]). Before [`reconcile`], which
/// compares words alone: an index whose words all read, and whose own index
/// of them is damaged, would pass it and fail every search after. No word,
/// name or enrichment is lost by it. In a transaction of its own, rolled
/// back whole where it fails (`crate::schema::ensure_curated`).
///
/// It clears those tables, and [`reconcile`] then writes the words and the
/// documents: only where the pages of all of them are their own
/// ([`theirs_alone`]).
pub(crate) fn mend(conn: &Connection) -> rusqlite::Result<()> {
    mend_beside(conn, None)
}

/// [`mend`], beside those of its tables just set aside, if any were.
fn mend_beside(conn: &Connection, fresh: Option<&str>) -> rusqlite::Result<()> {
    empty_tables(conn, false)?;
    proven_alone(conn, REMADE, fresh, &mut Checked::default())?;
    conn.execute("INSERT INTO curated_fts (curated_fts) VALUES ('rebuild')", [])?;
    Ok(())
}

/// [`mend`] where a page of what a search finds documents by is damaged, so
/// SQLite can neither clear it nor write it: those tables set aside
/// ([`set_aside`]) and made again from the words, which stay where they are
/// with all an enrichment wrote. Fails where the words are damaged too.
pub(crate) fn mend_aside(conn: &Connection) -> rusqlite::Result<()> {
    let round = set_aside(conn, FTS_INDEX)?;
    mend_beside(conn, Some(&round))
}

/// Writes (or takes out) one row's document, in the caller's transaction,
/// with the count `curated_state` keeps of them.
/// A document whose words did not change keeps when it was said where its
/// row has no time of its own (a role, an outcome without a statement),
/// and what its enrichment gave it: its aliases and the newer document
/// that supersedes it. One whose words changed keeps the title and the
/// slug it had as names it went by before, so a search by an old name still
/// finds it. One taken out is superseded by nothing any more: every
/// document it superseded is as it was.
fn write(around: &mut Around<'_>, kind: &'static str, row_id: &str, doc: Option<Doc>, now: Millis) -> R<()> {
    let conn = around.conn;
    let doc_id = format!("{kind}:{row_id}");
    let had: Option<Had> = conn
        .prepare_cached(
            "SELECT d.fts, d.at, d.title, d.path, d.superseded_by, f.body, f.alias \
             FROM curated_doc d LEFT JOIN curated_fts f ON f.rowid = d.fts WHERE d.doc_id = ?1",
        )?
        .query_row([&doc_id], |row| {
            Ok(Had {
                fts: row.get(0)?,
                at: row.get(1)?,
                title: row.get(2)?,
                path: row.get(3)?,
                superseded_by: row.get(4)?,
                body: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
                alias: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
            })
        })
        .optional()?;
    let redact = |text: &str| clean_marks(&crate::redact::secrets(text));
    let doc = doc.map(|mut doc| {
        doc.title = redact(&doc.title);
        doc.heading = redact(&doc.heading);
        doc.body = redact(&doc.body);
        doc.alias = redact(&doc.alias);
        doc
    });
    // Read before anything is taken out: a project that does not read
    // stops the write with the document and the edges into it as they were.
    let compartment = match doc.as_ref() {
        Some(doc) => around.compartment(doc.project.as_deref())?,
        None => None,
    };
    let mut kept_at: Option<Millis> = None;
    let (mut prior, mut enriched, mut superseded_by) = (String::new(), String::new(), None);
    if let Some(had) = &had {
        let (_, had_prior, had_enriched) = split_alias(&had.alias);
        // What the index held, redacted again: a rule added since catches
        // what an older build let through, in the names it carries too.
        prior = redact_lines(had_prior);
        let (had_title, had_body) = (redact(&had.title), redact(&had.body));
        if let Some(doc) = doc.as_ref() {
            // Renamed or moved (`wiki.move` keeps its words): the name it
            // had is one it went by before.
            let now_names = [doc.title.as_str(), doc.path.as_deref().unwrap_or_default()];
            if had_title != doc.title {
                prior = with_prior(&prior, &had_title, &now_names);
            }
            if let Some(path) = had.path.as_deref().filter(|p| Some(*p) != doc.path.as_deref()) {
                // Redacted as every word indexed is: a slug may hold one.
                prior = with_prior(&prior, &redact(path), &now_names);
            }
            if had_title == doc.title && had_body == doc.body {
                if doc.at.is_none() {
                    kept_at = Some(had.at);
                }
                enriched = redact_lines(had_enriched);
                // A standing page (pinned since, say) is superseded by
                // nothing: only its own edit changes it.
                if !doc.standing {
                    superseded_by = had.superseded_by.clone();
                }
            }
        }
        conn.prepare_cached("DELETE FROM curated_fts WHERE rowid = ?1")?.execute([had.fts])?;
        conn.prepare_cached("DELETE FROM curated_doc WHERE fts = ?1")?.execute([had.fts])?;
    }
    let Some(doc) = doc else {
        // Gone, or no longer searched: nothing is superseded by it now.
        if had.is_some() {
            conn.prepare_cached("UPDATE curated_doc SET superseded_by = NULL WHERE superseded_by = ?1")?.execute([&doc_id])?;
            state_write(conn, "UPDATE curated_state SET doc_count = doc_count - 1 WHERE id = 1", [])?;
        }
        return Ok(());
    };
    // A row's own supersession (a superseded decision's successor) first,
    // else the edge its enrichment wrote, kept while its words are.
    let superseded_by = doc.superseded_by.clone().or(superseded_by);
    let at = doc.at.or(kept_at).unwrap_or(now);
    conn.prepare_cached(
        "INSERT INTO curated_doc (doc_id, kind, row_id, project_id, compartment_id, thread_id, contact_id, role_id, audience, path, at, title, answered_by, superseded_by) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
    )?
    .execute(params![doc_id, kind, row_id, doc.project, compartment, doc.thread, doc.contact, doc.role, doc.audience, doc.path, at, doc.title, doc.answered_by, superseded_by])?;
    let fts = conn.last_insert_rowid();
    let alias = join_alias(&doc.alias, &prior, &enriched);
    conn.prepare_cached("INSERT INTO curated_fts (rowid, title, heading, body, alias) VALUES (?1, ?2, ?3, ?4, ?5)")?
        .execute(params![fts, if kind == "rule" { String::new() } else { doc.title.clone() }, doc.heading, doc.body, alias])?;
    if had.is_none() {
        state_write(conn, "UPDATE curated_state SET doc_count = doc_count + 1 WHERE id = 1", [])?;
    }
    Ok(())
}

/// A row was written: its document follows it.
pub(crate) fn on_put(conn: &Connection, kind: RowKind, row_id: &str, body: &str, now: Millis) -> R<()> {
    let Some(name) = kind_of(kind) else { return Ok(()) };
    if out_of_use(conn)? {
        return Ok(());
    }
    let around = &mut Around::new(conn);
    let doc = doc_of(around, kind, body)?;
    write(around, name, row_id, doc, now)?;
    if kind == RowKind::Role {
        follow_role(conn, row_id)?;
    }
    Ok(())
}

/// A row was removed: its document goes.
pub(crate) fn on_remove(conn: &Connection, kind: RowKind, row_id: &str) -> R<()> {
    let Some(name) = kind_of(kind) else { return Ok(()) };
    if out_of_use(conn)? {
        return Ok(());
    }
    write(&mut Around::new(conn), name, row_id, None, 0)?;
    if kind == RowKind::Role {
        follow_role(conn, row_id)?;
    }
    Ok(())
}

/// A role was written or removed: each rule in force for it alone is found
/// by its name now (none, once it is removed). One indexed whose row is no
/// longer in force, or does not read, is taken out, as a check of the whole
/// index would.
fn follow_role(conn: &Connection, role: &str) -> R<()> {
    let rules: Vec<String> = conn
        .prepare_cached("SELECT row_id FROM curated_doc WHERE doc_id > 'rule:' AND doc_id < 'rule;' AND role_id = ?1")?
        .query_map([role], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let around = &mut Around::new(conn);
    for id in rules {
        let row: Option<(i64, String)> = conn
            .prepare_cached("SELECT rev, body FROM r_rule WHERE id = ?1 AND gone = 0")?
            .query_row([&id], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let brought = match row {
            Some((rev, body)) => bring(around, RowKind::Rule, "rule", &id, rev, &body),
            None => Ok(false),
        };
        match brought {
            Ok(true) => {}
            Ok(false) => write(around, "rule", &id, None, 0)?,
            Err(crate::ctx::Stop::Sql(err)) => return Err(err.into()),
            // The role's own row does not read: never a reason to refuse
            // the change that wrote it.
            Err(_) => mark_dirty(conn)?,
        }
    }
    Ok(())
}

/// What tells whose a thread is changed ([`crate::reduce::assistant::told_otherwise`]):
/// the row of one of `threads`, a routine's, or which thread is the owner's
/// assistant's. Each answered ask and decision of those threads, and of
/// every thread outside any project (the only ones told by a parent, a
/// routine or anything else than their own row), is for whom it is now.
/// Only that is written: its words, its enrichment and the edges into it
/// stay, as a check of the whole index would leave them.
pub(crate) fn follow_owners(conn: &Connection, threads: &[String]) -> R<()> {
    type Told = (String, String, Option<String>, String, Option<String>);
    if out_of_use(conn)? {
        return Ok(());
    }
    let mut docs: Vec<Told> = Vec::new();
    // By the ends of the document ids of a kind: the posts of a board,
    // most of the index, are never read.
    for (from, to) in [("ask:", "ask;"), ("decision:", "decision;")] {
        let rows = conn
            .prepare_cached(
                "SELECT doc_id, thread_id, project_id, audience, contact_id FROM curated_doc \
                 WHERE doc_id > ?1 AND doc_id < ?2 AND (thread_id IN (SELECT id FROM r_thread WHERE project IS NULL) OR thread_id IN (SELECT value FROM json_each(?3)))",
            )?
            .query_map(params![from, to, serde_json::to_string(threads)?], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
            .collect::<Result<Vec<Told>, _>>()?;
        docs.extend(rows);
    }
    let around = &mut Around::new(conn);
    for (doc_id, thread, project, audience, contact) in docs {
        let (Ok(thread), Ok(project)) = (ThreadId::parse(&thread), project.as_deref().map(ProjectId::parse).transpose()) else { continue };
        match around.audience(Some(&thread), project.as_ref()) {
            Ok((now, who)) if now == audience && who == contact => {}
            Ok((now, who)) => {
                conn.prepare_cached("UPDATE curated_doc SET audience = ?2, contact_id = ?3 WHERE doc_id = ?1")?.execute(params![doc_id, now, who])?;
            }
            Err(crate::ctx::Stop::Sql(err)) => return Err(err.into()),
            // A row on the way up does not read, so whose it is cannot be
            // told: out of the index, as a check of it whole leaves one,
            // and looked at again at the next open. Never a reason to
            // refuse the change in hand.
            Err(_) => {
                if let Some((kind, id)) = doc_id.split_once(':') {
                    if let Some(kind) = KINDS.iter().copied().find(|k| *k == kind) {
                        write(around, kind, id, None, 0)?;
                    }
                }
                mark_dirty(conn)?;
            }
        }
    }
    Ok(())
}

/// A project moved to `compartment` (none: to none): so did every document
/// of it. Only that is written: no word, name it went by, enrichment or
/// edge of any.
pub(crate) fn set_project_compartment(conn: &Connection, project: &ProjectId, compartment: Option<&CompartmentId>) -> R<()> {
    if out_of_use(conn)? {
        return Ok(());
    }
    conn.prepare_cached("UPDATE curated_doc SET compartment_id = ?2 WHERE project_id = ?1 AND compartment_id IS NOT ?2")?
        .execute(params![project.as_str(), compartment.map(|c| c.as_str())])?;
    Ok(())
}

/// When a row was last changed, where the record still has the event: for
/// a document whose row keeps no time of its own, as it is backfilled.
fn changed_at(conn: &Connection, rev: i64) -> rusqlite::Result<Option<Millis>> {
    conn.prepare_cached("SELECT at FROM events WHERE rev = ?1 ORDER BY seq LIMIT 1")?.query_row([rev], |row| row.get(0)).optional()
}

/// Schema step 5: the curated tier's tables, filled from every live row
/// there is. A row that does not read as its kind (written by a build
/// whose shape this one no longer reads) is left out, never the step.
pub(crate) fn create(conn: &Connection) -> rusqlite::Result<()> {
    // Made again from nothing, inside the step's transaction: never a
    // half-filled or older shape trusted as done. Dropped only where that
    // frees nothing of another's.
    empty_tables(conn, true)?;
    theirs_alone(conn, REMADE)?;
    conn.execute_batch(DROP_CURATED)?;
    conn.execute_batch(CURATED)?;
    let around = &mut Around::new(conn);
    for (row_kind, cond) in BACKFILL_ROWS {
        let Some(kind) = kind_of(*row_kind) else { continue };
        let name = crate::schema::table(*row_kind);
        // A kind whose table a later step makes (decisions, step 13) has
        // nothing to backfill yet when step 5 runs on an older record.
        let made: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)", [name], |row| row.get(0))?;
        if !made {
            continue;
        }
        let rows: Vec<(String, i64, String)> = conn
            .prepare(&format!("SELECT id, rev, body FROM {name} WHERE gone = 0 AND ({cond})"))?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<_, _>>()?;
        for (id, rev, body) in rows {
            let at = changed_at(conn, rev)?.unwrap_or(0);
            let done = doc_of(around, *row_kind, &body).and_then(|doc| write(around, kind, &id, doc, at));
            // A failure of SQLite fails the step; a row that does not read
            // is left out.
            if let Err(crate::ctx::Stop::Sql(err)) = done {
                return Err(err);
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ reads

/// What a caller may be given from the curated tier, worked out by the hub
/// from what it reads (its reach, its scope, memory switched on, each
/// board's read gate): every document outside it is left out in SQL,
/// before any is read whole.
#[derive(Clone, Debug, Default)]
pub struct CuratedReach {
    /// The workspace's rules and roles.
    pub workspace: bool,
    /// Work outside every project (`member` documents): the member, the
    /// hub and the owner's own assistant, where the scope takes in what is
    /// outside every project.
    pub member: bool,
    /// The owner's own assistant work (`owner` documents): the same
    /// callers, only where the search takes in the assistant's
    /// conversations (never held to `project` context, a line, another
    /// contact, or with the owner's contact left out).
    pub owner: bool,
    /// The thread asking, where a thread asks: a page of another thread is
    /// given only where it sees that thread (`page.read`'s rule), never one
    /// of a thread the record no longer has.
    pub viewer_thread: Option<ThreadId>,
    /// The projects whose curated internals it reads, each from when its
    /// memory came on.
    pub projects: Vec<(ProjectId, Millis)>,
    /// The projects whose board it reads, each from when its memory came
    /// on, with what of it may be read.
    pub boards: Vec<(ProjectId, Millis, crate::board::ReadGate)>,
    /// A thread's role: a rule for one role is given to that role's
    /// threads alone. None: the member or the hub, given every one.
    pub thread_role: Option<Option<RoleId>>,
    /// A contact's conversation that shares the assistant hive mind
    /// (Assistant Hive Mind S2): the contact wikis and shared assistant
    /// notes its circle lets it read, never any other `owner` document.
    pub circle: Option<CircleReach>,
    /// Contacts kept for a project in a sealed compartment, where the
    /// owner's own thread asks (S1 review M5): the wiki of each, and the
    /// shared notes about or by one, are left out of its `owner` reach as
    /// `assistant_note::sees_contact` leaves them out. None for the member
    /// and the hub.
    pub walled_contacts: Vec<ContactId>,
}

/// What a contact's conversation that shares the assistant hive mind
/// reaches of the owner's documents ([`CuratedReach::circle`]): each held
/// in SQL by the contact it is of.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CircleReach {
    /// Its own contact: the `with_owner` notes kept with it (none: a
    /// search held to other contacts reads none of them).
    pub me: Option<ContactId>,
    /// The contacts whose wikis it reads (`wiki::contact_wikis_read`).
    pub wikis: Vec<ContactId>,
    /// Whether it reads `trusted_circle` notes: its hive mind is the
    /// Trusted circle.
    pub circle_notes: bool,
    /// The contacts a `trusted_circle` note it reads may be about or by:
    /// its own, the owner's, and its circle's (`assistant::circle_of`).
    pub circle: Vec<ContactId>,
}

impl CuratedReach {
    /// Whether it reaches nothing at all.
    pub fn is_empty(&self) -> bool {
        !self.workspace && !self.member && !self.owner && self.projects.is_empty() && self.boards.is_empty() && self.circle.is_none()
    }
}

/// One document the curated tier found.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct CuratedHit {
    /// `rule`, `ask`, `wiki`, `outcome`, `role`, `board` or `decision`: from the table
    /// it was indexed from, never from what it says.
    pub kind: String,
    pub row_id: String,
    pub project: Option<ProjectId>,
    pub thread: Option<ThreadId>,
    pub role: Option<RoleId>,
    /// A board post's channel, a wiki page's slug.
    pub path: Option<String>,
    /// `owner`, `member`, `workspace` or `project`.
    pub audience: String,
    /// An answered ask's: `owner` (a member answered it) or `hive` (only a
    /// Hive thread did: an agent's claim, not the owner's ruling); a
    /// decision's: `owner` or `agent`.
    pub answered_by: Option<String>,
    pub at: Millis,
    /// Its one-line title (a rule's first sentence).
    pub title: String,
    /// Its headings (a wiki page), its questions (an ask), its channel.
    pub heading: String,
    /// Its words, secret-redacted.
    pub body: String,
    /// Its aliases: its deterministic words, the names it went by before
    /// and those its enrichment wrote, as plain words.
    pub alias: String,
    /// BM25, lower is better.
    pub rank: f64,
    /// The newer document that supersedes it (`<kind>:<row id>`), where
    /// the caller reaches that one too: else none, and nothing of it is
    /// told. Never left out for it: a question about now demotes it, one
    /// about another time keeps it in its place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    /// That newer document's title and when it was said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by_at: Option<Millis>,
}

/// A search's words as `curated_fts` takes them: each split as its
/// tokenizer splits text (`unicode61`: at anything but a letter or a digit,
/// so `job_start` is `job` and `start`, `registry.rs` is `registry` and
/// `rs`, and `42.` at a sentence's end is `42`), quoted, a word
/// [`crate::wiki::long_enough`] that is not a number matched as the start
/// of a word (a shorter one or a number whole), any of them (`OR`): BM25
/// puts the documents that hold more of them first.
pub fn match_query(terms: &[String]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for term in terms {
        for word in term.split(|c: char| !crate::wiki::in_word(c)).filter(|w| !w.is_empty()) {
            let word = word.to_lowercase();
            // Never a prefix of a short word or a number: `"2"*` or `"b"*`
            // would match nearly everything.
            let prefix = crate::wiki::long_enough(&word) && !word.chars().all(|c| c.is_ascii_digit());
            let word = if prefix { format!("\"{word}\"*") } else { format!("\"{word}\"") };
            if !parts.contains(&word) {
                parts.push(word);
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join(" OR "))
}

/// Whether the curated document `t` (an alias of `curated_doc` in a
/// statement) is one a caller may be given, held in SQL: never a
/// contact's; the workspace's, the member's or the owner's own as `reach`
/// says (`?5`, `?6`, `?12`), the owner's own never of a contact walled off
/// from his thread (`?14`, M5); of the owner's, a contact's conversation
/// that shares the hive mind its circle's contact wikis and shared notes
/// alone (`?13`, S2); a project's where it reads the project's
/// internals from when its memory came on (`?7`), a board post where it
/// reads the board and the post's channel is one its gate lets through
/// (`?8`); a rule of one role to that role's threads alone (`?9`, `?10`).
/// Every statement that reads documents for a caller holds them to it,
/// with its parameters as [`ReachParams`] gives them.
fn reach_cond(t: &str) -> String {
    format!(
        "({t}.audience != 'contact' \
          AND (({t}.audience = 'workspace' AND ?5 = 1) \
            OR ({t}.audience = 'member' AND ?6 = 1) \
            OR ({t}.audience = 'owner' AND ?12 = 1 AND ({t}.contact_id IS NULL OR {t}.contact_id NOT IN (SELECT value FROM json_each(?14)))) \
            OR ({t}.audience = 'owner' AND json_type(?13) = 'object' AND ( \
                  ({t}.kind = 'wiki' AND {t}.contact_id IN (SELECT value FROM json_each(?13, '$.wikis'))) \
               OR ({t}.kind = 'assistant_note' \
                  AND ({t}.answered_by IS NULL OR {t}.answered_by = 'owner' OR {t}.answered_by IN (SELECT value FROM json_each(?13, '$.circle'))) AND ( \
                     ({t}.path = 'with_owner' AND {t}.contact_id = json_extract(?13, '$.me')) \
                  OR ({t}.path = 'trusted_circle' AND json_extract(?13, '$.circle_notes') = 1 \
                        AND ({t}.contact_id IS NULL OR {t}.contact_id IN (SELECT value FROM json_each(?13, '$.circle')))))))) \
            OR ({t}.audience = 'project' AND {t}.kind != 'board' AND EXISTS (SELECT 1 FROM json_each(?7) j \
                  WHERE json_extract(j.value, '$[0]') = {t}.project_id AND {t}.at >= json_extract(j.value, '$[1]'))) \
            OR ({t}.audience = 'project' AND {t}.kind = 'board' AND EXISTS (SELECT 1 FROM json_each(?8) j \
                  WHERE json_extract(j.value, '$[0]') = {t}.project_id AND {t}.at >= json_extract(j.value, '$[1]') \
                    AND (json_type(j.value, '$[2]') = 'null' OR {t}.path IN (SELECT value FROM json_each(j.value, '$[2]')))))) \
          AND (?9 = 1 OR {t}.role_id IS NULL OR {t}.role_id = ?10))"
    )
}

/// The parameters [`reach_cond`] reads: `?5` to `?10`, `?12` to `?14`.
struct ReachParams {
    workspace: i64,
    member: i64,
    owner: i64,
    /// `?13`: the circle's reach as JSON, else NULL.
    circle: Option<String>,
    /// `?14`: the contacts walled off from the owner's thread, as JSON.
    walled: String,
    projects: String,
    boards: String,
    any_role: i64,
    role: Option<String>,
}

impl ReachParams {
    fn of(conn: &Connection, reach: &CuratedReach, boards_asked: bool) -> R<ReachParams> {
        // Each board's channels are listed only where board posts are asked for.
        let boards = if boards_asked { board_reach(conn, reach)? } else { Vec::new() };
        let projects: Vec<Value> = reach.projects.iter().map(|(p, since)| serde_json::json!([p.as_str(), since])).collect();
        let (any_role, role) = match &reach.thread_role {
            None => (1, None),
            Some(role) => (0, role.as_ref().map(|r| r.to_string())),
        };
        Ok(ReachParams {
            workspace: reach.workspace as i64,
            member: reach.member as i64,
            owner: reach.owner as i64,
            circle: reach.circle.as_ref().map(serde_json::to_string).transpose()?,
            walled: serde_json::to_string(&reach.walled_contacts)?,
            projects: serde_json::to_string(&projects)?,
            boards: serde_json::to_string(&boards)?,
            any_role,
            role,
        })
    }
}

/// Whether a board post's channel is one its board's gate lets through,
/// told once more in Rust (SQL already kept to the channels it named);
/// anything else is let through.
fn gate_allows(reach: &CuratedReach, kind: &str, project: Option<&ProjectId>, path: Option<&str>) -> bool {
    if kind != "board" {
        return true;
    }
    let gate = reach.boards.iter().find(|(p, _, _)| Some(p) == project).map(|(_, _, gate)| gate);
    gate.is_some_and(|gate| gate.allows(path.unwrap_or_default()))
}

/// Whether a shared assistant note found for a thread is one it reads,
/// told once more by the note's own rule (`assistant_note::may_read`:
/// its subject and its writer each, where SQL held it by one contact
/// alone): the member and the hub read every one; a thread that may keep
/// no note reads none. Anything that is not a note is let through.
/// `caller` is read once, as first needed.
fn note_seen(conn: &Connection, reach: &CuratedReach, caller: &mut Option<Option<crate::assistant_note::Caller>>, kind: &str, row_id: &str) -> R<bool> {
    if kind != "assistant_note" {
        return Ok(true);
    }
    let Some(viewer) = &reach.viewer_thread else { return Ok(true) };
    if caller.is_none() {
        *caller = Some(crate::assistant_note::caller_of(conn, &Actor::Thread { thread: viewer.clone() }).ok());
    }
    let Some(Some(caller)) = caller.as_ref() else { return Ok(false) };
    match ctx::get::<AssistantNoteRow>(conn, row_id)? {
        Some(note) => crate::assistant_note::may_read(conn, caller, &note),
        None => Ok(false),
    }
}

/// The columns a [`CuratedHit`] is read from, `d` the document and `r`
/// the one that supersedes it where the caller reaches that one too.
fn hit_columns(rank: &str) -> String {
    format!(
        "d.kind, d.row_id, d.project_id, d.thread_id, d.role_id, d.path, d.at, d.title, f.heading, f.body, f.alias, {rank} AS rank, \
         d.audience, d.answered_by, r.doc_id, r.title, r.at"
    )
}

/// A [`CuratedHit`] from a row of [`hit_columns`].
fn hit_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<CuratedHit> {
    Ok(CuratedHit {
        kind: row.get(0)?,
        row_id: row.get(1)?,
        project: row.get::<_, Option<String>>(2)?.and_then(|p| ProjectId::parse(&p).ok()),
        thread: row.get::<_, Option<String>>(3)?.and_then(|t| ThreadId::parse(&t).ok()),
        role: row.get::<_, Option<String>>(4)?.and_then(|r| RoleId::parse(&r).ok()),
        path: row.get(5)?,
        at: row.get(6)?,
        title: row.get(7)?,
        heading: row.get(8)?,
        body: row.get(9)?,
        alias: alias_plain(&row.get::<_, String>(10)?),
        rank: row.get(11)?,
        audience: row.get(12)?,
        answered_by: row.get(13)?,
        superseded_by: row.get(14)?,
        superseded_by_title: row.get(15)?,
        superseded_by_at: row.get(16)?,
    })
}

/// Whether a row has none of a document's words, its heading, body and alias
/// in the three columns from `first`: gone from the index, which writes all
/// three with every document, if only empty.
fn wordless(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<bool> {
    for column in first..first + 3 {
        if row.get_ref(column)? != rusqlite::types::ValueRef::Null {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What says a document's words are gone ([`wordless`]), as FTS5 says it of
/// a row it matched ([`damaged`]).
fn words_gone() -> rusqlite::Error {
    malformed("a document found has none of its words")
}

/// [`hit_of`] a document its words found, or its id; none where its words
/// are gone ([`wordless`]), never one with empty words.
fn hit_with_words(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<CuratedHit>> {
    // As `hit_columns` gives them.
    Ok(if wordless(row, 8)? { None } else { Some(hit_of(row)?) })
}

/// What [`search`] or [`get_by_ids`] found: the documents whose words are
/// there, and, where one's are not, what says so. That one is left out, the
/// others given all the same, and the caller has it put right
/// ([`note_damage`]): never left out unsaid.
#[derive(Default)]
pub(crate) struct Found {
    pub hits: Vec<CuratedHit>,
    pub damage: Option<rusqlite::Error>,
}

/// One page of a read of the curated tier in its order: what it gives, and
/// where the next begins.
#[derive(Clone, Debug, PartialEq)]
pub struct CuratedPage<T> {
    pub found: Vec<T>,
    /// How many documents the read has gone through with this page, given or
    /// left out: where the next page begins. None where there are no more,
    /// however few this one gave.
    pub next: Option<u32>,
}

/// The most documents one read of the curated tier goes through to give as
/// many as it was asked for, however many it leaves out: what holds the
/// time a reader of the record is kept by it.
pub const READ_MOST: u32 = 10_000;
/// The most documents of one page of a read that goes on: what holds how
/// many are kept at once with their words. Each page matches the words
/// again, so a small one makes a deep read slow: [`READ_MOST`] documents, a
/// few asked for, are gone through in six pages of this, thirteen of 1,000.
const PAGE_MOST: u32 = 4_000;
/// How many times as many each page of a read that goes on asks for as the
/// one before: each page matches the words again.
const READ_ON: u32 = 4;

/// The first `limit` that `hold` leaves of what `page` gives, a page at a
/// time (told how many documents to pass and the most to give), each
/// document read once: on past those left out until there are as many as
/// were asked for, there are no more, or `read_most` were gone through
/// (`limit` at least), whatever is left by then given, and said in the log.
/// Every page is to be of one state of the record
/// ([`crate::SqliteStore::snapshot`]).
pub fn filled<T, E>(limit: u32, read_most: u32, page: impl FnMut(u32, u32) -> Result<CuratedPage<T>, E>, hold: impl FnMut(Vec<T>) -> Result<Vec<T>, E>) -> Result<Vec<T>, E> {
    let (left, stopped) = filled_or_stopped(limit, read_most, page, hold)?;
    if let Some(past) = stopped {
        // Numbers alone: never the words asked for, nor what was left out.
        eprintln!("pill-record: a read of the curated tier stopped at its ceiling: {past} documents gone through for {} of the {limit} asked for, and there may be more", left.len());
    }
    Ok(left)
}

/// [`filled`], and how many documents it had gone through where it stopped
/// at `read_most` with fewer than `limit` and maybe more to read. Pages grow
/// by [`READ_ON`], to [`PAGE_MOST`] at most; what is left to go through is
/// read at once as soon as it fits in one.
fn filled_or_stopped<T, E>(limit: u32, read_most: u32, mut page: impl FnMut(u32, u32) -> Result<CuratedPage<T>, E>, mut hold: impl FnMut(Vec<T>) -> Result<Vec<T>, E>) -> Result<(Vec<T>, Option<u32>), E> {
    let read_most = read_most.max(limit);
    let mut left: Vec<T> = Vec::new();
    let (mut past, mut most) = (0, limit);
    let mut stopped = None;
    while left.len() < limit as usize {
        if past >= read_most {
            stopped = Some(past);
            break;
        }
        let rest = read_most - past;
        if past > 0 && rest <= PAGE_MOST {
            most = rest;
        }
        let CuratedPage { found, next } = page(past, most.min(rest))?;
        left.extend(hold(found)?);
        let Some(on) = next else { break };
        past = on;
        most = most.saturating_mul(READ_ON).min(PAGE_MOST);
    }
    left.truncate(limit as usize);
    Ok((left, stopped))
}

/// The documents a search's words find, best first, as `hits(fts, score)`:
/// those of the kinds in `?2`, said within `[?3, ?4)`, that the caller may
/// be given ([`reach_cond`]), at most `?11` past the first `?15`. Two that
/// score the same are in the order they were indexed. A statement reads the
/// rest of a document, and what supersedes it, for these alone, never for
/// all that match. `CROSS JOIN` keeps the words matched once, and each
/// match's row read by its key (`alike_sql` says what SQLite does unasked).
fn hits_sql() -> String {
    format!(
        "hits(fts, score) AS MATERIALIZED (\
           SELECT f.rowid, {RANK} AS score FROM curated_fts f CROSS JOIN curated_doc d ON d.fts = f.rowid \
           WHERE curated_fts MATCH ?1 AND d.kind IN (SELECT value FROM json_each(?2)) AND d.at >= ?3 AND d.at < ?4 AND {reach_d} \
           ORDER BY score, f.rowid LIMIT ?11 OFFSET ?15)",
        reach_d = reach_cond("d"),
    )
}

/// What [`search`] reads. A document found whose words are gone is still a
/// row, with none ([`hit_with_words`]): FTS5 says a row it matched is
/// missing, but of one asked for by its rowid only that there is none.
fn search_sql() -> String {
    format!(
        "WITH {hits} SELECT {columns} \
         FROM hits h CROSS JOIN curated_doc d ON d.fts = h.fts LEFT JOIN curated_fts f ON f.rowid = h.fts \
         LEFT JOIN curated_doc r ON r.doc_id = d.superseded_by AND {reach_r} \
         ORDER BY h.score, h.fts",
        hits = hits_sql(),
        columns = hit_columns("h.score"),
        reach_r = reach_cond("r"),
    )
}

/// The curated documents of `kinds` that hold any of `terms`, that
/// `reach` lets in (all in SQL: audience, project and its memory's start,
/// role, and each board post's channel among those its board's gate lets
/// through), said within `[after, before)`, best first, at most `limit`.
/// A superseded document is found as any other, with the newer one that
/// supersedes it where the caller reaches that one too
/// ([`CuratedHit::superseded_by`]): how it ranks is the hub's to say, by
/// the time a question asks about. One whose words are gone is left out and
/// said ([`Found::damage`]), and takes no other's place: the search reads on
/// past it, [`READ_MOST`] documents at most.
pub(crate) fn search(conn: &Connection, reach: &CuratedReach, terms: &[String], kinds: &[&str], after: Option<Millis>, before: Option<Millis>, limit: u32) -> R<Found> {
    let mut damage = None;
    let page = |past, most| {
        let (page, gone) = search_page(conn, reach, terms, kinds, after, before, past, most)?;
        damage = damage.take().or(gone);
        Ok::<_, crate::ctx::Stop>(page)
    };
    let hits = filled(limit, READ_MOST, page, Ok)?;
    Ok(Found { hits, damage })
}

/// One page of [`search`]: at most `most` of the documents its words find,
/// past the best `past`; and what says the words of one of them are gone.
#[allow(clippy::too_many_arguments)]
pub(crate) fn search_page(conn: &Connection, reach: &CuratedReach, terms: &[String], kinds: &[&str], after: Option<Millis>, before: Option<Millis>, past: u32, most: u32) -> R<(CuratedPage<CuratedHit>, Option<rusqlite::Error>)> {
    let nothing = || (CuratedPage { found: Vec::new(), next: None }, None);
    let Some(query) = match_query(terms) else { return Ok(nothing()) };
    if most == 0 || reach.is_empty() || kinds.is_empty() || out_of_use(conn)? {
        return Ok(nothing());
    }
    let p = &ReachParams::of(conn, reach, kinds.contains(&"board"))?;
    // The gate is held in SQL, so a post it keeps out never takes a place;
    // a little more is read only for the check after, which never differs.
    let fetch = most.saturating_add(8);
    let mut stmt = conn.prepare_cached(&search_sql())?;
    let rows = stmt.query_map(
        params![query, serde_json::to_string(kinds)?, after.unwrap_or(i64::MIN), before.unwrap_or(i64::MAX), p.workspace, p.member, p.projects, p.boards, p.any_role, p.role, fetch, p.owner, p.circle, p.walled, past],
        hit_with_words,
    )?;
    let (mut found, mut damage) = (Vec::new(), None);
    let mut caller = None;
    let mut read = 0;
    for hit in rows {
        read += 1;
        let Some(hit) = hit? else {
            damage.get_or_insert_with(words_gone);
            continue;
        };
        if !gate_allows(reach, &hit.kind, hit.project.as_ref(), hit.path.as_deref()) || !note_seen(conn, reach, &mut caller, &hit.kind, &hit.row_id)? {
            continue;
        }
        found.push(hit);
        if found.len() >= most as usize {
            break;
        }
    }
    // As many as were wanted, or as could be read: there may be more.
    let next = (found.len() >= most as usize || read >= fetch).then(|| past.saturating_add(read));
    Ok((CuratedPage { found, next }, damage))
}

/// The most documents [`get_by_ids`] reads at once: a planner names three
/// at most.
pub const BY_IDS_MOST: usize = 3;

/// Whether a text reads as a document's id, `<kind>:<row id>`: a curated
/// kind, then letters, digits, `_` or `-`.
pub fn is_doc_id(id: &str) -> bool {
    let Some((kind, row)) = id.split_once(':') else { return false };
    KINDS.contains(&kind) && !row.is_empty() && row.len() <= 64 && row.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The documents named by `ids` (`<kind>:<row id>`, [`BY_IDS_MOST`] at
/// most, the rest never read) of `kinds`, said within `[after, before)`,
/// each only where `reach` lets it in: held in SQL exactly as [`search`]
/// holds what it finds, so an id named by anything outside the record (a
/// model's answer) never reads a document the caller could not have found.
/// In the order named; one not there, or out of reach, left out unsaid; one
/// there whose words are gone, left out and said ([`Found::damage`]).
pub(crate) fn get_by_ids(conn: &Connection, reach: &CuratedReach, ids: &[String], kinds: &[&str], after: Option<Millis>, before: Option<Millis>) -> R<Found> {
    let mut wanted: Vec<&str> = Vec::new();
    for id in ids.iter().map(|id| id.trim()).filter(|id| is_doc_id(id)) {
        if !wanted.contains(&id) {
            wanted.push(id);
        }
        if wanted.len() >= BY_IDS_MOST {
            break;
        }
    }
    if wanted.is_empty() || reach.is_empty() || kinds.is_empty() || out_of_use(conn)? {
        return Ok(Found::default());
    }
    let reach_params = ReachParams::of(conn, reach, kinds.contains(&"board"))?;
    let sql = format!(
        "SELECT {columns}, d.doc_id \
         FROM curated_doc d LEFT JOIN curated_fts f ON f.rowid = d.fts \
         LEFT JOIN curated_doc r ON r.doc_id = d.superseded_by AND {reach_r} \
         WHERE d.doc_id IN (SELECT value FROM json_each(?1)) \
           AND d.kind IN (SELECT value FROM json_each(?2)) \
           AND d.at >= ?3 AND d.at < ?4 \
           AND {reach_d} \
         LIMIT ?11",
        columns = hit_columns("0.0"),
        reach_r = reach_cond("r"),
        reach_d = reach_cond("d"),
    );
    let p = &reach_params;
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(
        params![
            serde_json::to_string(&wanted)?,
            serde_json::to_string(kinds)?,
            after.unwrap_or(i64::MIN),
            before.unwrap_or(i64::MAX),
            p.workspace,
            p.member,
            p.projects,
            p.boards,
            p.any_role,
            p.role,
            BY_IDS_MOST as i64,
            p.owner, p.circle, p.walled
        ],
        |row| Ok((row.get::<_, String>(17)?, hit_with_words(row)?)),
    )?;
    let mut found: Vec<(String, CuratedHit)> = Vec::new();
    let mut damage = None;
    let mut caller = None;
    for row in rows {
        let (id, hit) = row?;
        let Some(hit) = hit else {
            damage.get_or_insert_with(words_gone);
            continue;
        };
        if gate_allows(reach, &hit.kind, hit.project.as_ref(), hit.path.as_deref()) && note_seen(conn, reach, &mut caller, &hit.kind, &hit.row_id)? {
            found.push((id, hit));
        }
    }
    let hits = wanted.iter().filter_map(|id| found.iter().position(|(f, _)| f.as_str() == *id).map(|n| found.swap_remove(n).1)).collect();
    Ok(Found { hits, damage })
}

/// One curated document as a planner is shown it: its id, kind, title,
/// when it was said, and the newer one that supersedes it, where the
/// caller reaches that one too. Never its words.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct CatalogueEntry {
    /// `<kind>:<row id>`.
    pub doc_id: String,
    pub kind: String,
    pub row_id: String,
    pub title: String,
    pub at: Millis,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    #[serde(skip)]
    pub project: Option<ProjectId>,
    #[serde(skip)]
    pub thread: Option<ThreadId>,
}

/// The columns a [`CatalogueEntry`] is read from, and its path.
const CATALOGUE_COLUMNS: &str = "d.doc_id, d.kind, d.row_id, d.title, d.at, r.doc_id, d.project_id, d.thread_id, d.path";

/// What [`catalogue`] reads of the documents its words find.
fn catalogue_matched_sql() -> String {
    format!(
        "WITH {hits} SELECT {CATALOGUE_COLUMNS} FROM hits h CROSS JOIN curated_doc d ON d.fts = h.fts \
         LEFT JOIN curated_doc r ON r.doc_id = d.superseded_by AND {reach_r} \
         ORDER BY h.score, h.fts",
        hits = hits_sql(),
        reach_r = reach_cond("r"),
    )
}

/// Which documents of a catalogue a page is of ([`catalogue_page`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogueOf {
    /// The newest first, of every kind asked for but board posts.
    Newest,
    /// Those that hold the most of the words first, of every kind asked for.
    Matched,
}

/// What [`catalogue_page`] reads of the newest documents: two said at once
/// in the order they were indexed, so a page never gives one of another's.
fn catalogue_newest_sql() -> String {
    format!(
        "SELECT {CATALOGUE_COLUMNS} FROM curated_doc d \
         LEFT JOIN curated_doc r ON r.doc_id = d.superseded_by AND {reach_r} \
         WHERE d.kind IN (SELECT value FROM json_each(?2)) AND {reach_d} \
         ORDER BY d.at DESC, d.fts LIMIT ?11 OFFSET ?15",
        reach_r = reach_cond("r"),
        reach_d = reach_cond("d"),
    )
}

/// The catalogue a planner chooses from, of what `reach` lets in (held in
/// SQL as [`search`] holds it): the newest `newest` documents of `kinds`
/// other than board posts, then the `matched` that hold the most of
/// `terms` of every one of `kinds` (a board post only so), each once.
pub(crate) fn catalogue(conn: &Connection, reach: &CuratedReach, terms: &[String], kinds: &[&str], newest: u32, matched: u32) -> R<Vec<CatalogueEntry>> {
    let mut out = catalogue_page(conn, reach, terms, kinds, CatalogueOf::Newest, 0, newest)?.found;
    if matched > 0 {
        let before = out.len();
        // A few more, for those among the newest already.
        for one in catalogue_page(conn, reach, terms, kinds, CatalogueOf::Matched, 0, matched.saturating_add(8))?.found {
            if !out.iter().any(|o| o.doc_id == one.doc_id) {
                out.push(one);
            }
        }
        out.truncate(before + matched as usize);
    }
    Ok(out)
}

/// One page of a [`catalogue`]'s documents `of` one order: those of the
/// `most` past the first `past` that `reach` lets in.
#[allow(clippy::too_many_arguments)]
pub(crate) fn catalogue_page(conn: &Connection, reach: &CuratedReach, terms: &[String], kinds: &[&str], of: CatalogueOf, past: u32, most: u32) -> R<CuratedPage<CatalogueEntry>> {
    let nothing = || CuratedPage { found: Vec::new(), next: None };
    let kinds: Vec<&str> = kinds.iter().copied().filter(|kind| of == CatalogueOf::Matched || *kind != "board").collect();
    if most == 0 || reach.is_empty() || kinds.is_empty() || out_of_use(conn)? {
        return Ok(nothing());
    }
    let (sql, query) = match of {
        CatalogueOf::Newest => (catalogue_newest_sql(), None),
        CatalogueOf::Matched => match match_query(terms) {
            Some(query) => (catalogue_matched_sql(), Some(query)),
            None => return Ok(nothing()),
        },
    };
    let p = &ReachParams::of(conn, reach, kinds.contains(&"board"))?;
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(
        params![query, serde_json::to_string(&kinds)?, i64::MIN, i64::MAX, p.workspace, p.member, p.projects, p.boards, p.any_role, p.role, most, p.owner, p.circle, p.walled, past],
        |row| {
            let entry = CatalogueEntry {
                doc_id: row.get(0)?,
                kind: row.get(1)?,
                row_id: row.get(2)?,
                title: row.get(3)?,
                at: row.get(4)?,
                superseded_by: row.get(5)?,
                project: row.get::<_, Option<String>>(6)?.and_then(|p| ProjectId::parse(&p).ok()),
                thread: row.get::<_, Option<String>>(7)?.and_then(|t| ThreadId::parse(&t).ok()),
            };
            Ok((entry, row.get::<_, Option<String>>(8)?))
        },
    )?;
    let mut found = Vec::new();
    let mut caller = None;
    let mut read = 0;
    for row in rows {
        let (one, path) = row?;
        read += 1;
        if gate_allows(reach, &one.kind, one.project.as_ref(), path.as_deref()) && note_seen(conn, reach, &mut caller, &one.kind, &one.row_id)? {
            found.push(one);
        }
    }
    Ok(CuratedPage { found, next: (read >= most).then(|| past.saturating_add(read)) })
}

/// One superseded document the caller reaches, with the newer one that
/// supersedes it (which it reaches too): what the hub annotates and ranks
/// by, whichever store found the document.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Superseded {
    pub doc_id: String,
    pub kind: String,
    pub row_id: String,
    pub project: Option<ProjectId>,
    /// A wiki page's slug, a board post's channel.
    pub path: Option<String>,
    /// The newer document, its title and when it was said.
    pub by: String,
    pub by_title: String,
    pub by_at: Millis,
}

/// Every superseded document of `kinds` `reach` lets in whose newer
/// document it lets in too, at most `limit`, newest first.
pub(crate) fn superseded(conn: &Connection, reach: &CuratedReach, kinds: &[&str], limit: u32) -> R<Vec<Superseded>> {
    if reach.is_empty() || kinds.is_empty() || limit == 0 || out_of_use(conn)? {
        return Ok(Vec::new());
    }
    let reach_params = ReachParams::of(conn, reach, kinds.contains(&"board"))?;
    let p = &reach_params;
    let sql = format!(
        "SELECT d.doc_id, d.kind, d.row_id, d.project_id, d.path, r.doc_id, r.title, r.at \
         FROM curated_doc d JOIN curated_doc r ON r.doc_id = d.superseded_by \
         WHERE d.superseded_by IS NOT NULL AND d.kind IN (SELECT value FROM json_each(?2)) \
           AND {reach_d} AND {reach_r} \
         ORDER BY d.at DESC LIMIT ?11",
        reach_r = reach_cond("r"),
        reach_d = reach_cond("d"),
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(params![rusqlite::types::Null, serde_json::to_string(kinds)?, 0, 0, p.workspace, p.member, p.projects, p.boards, p.any_role, p.role, limit as i64, p.owner, p.circle, p.walled], |row| {
        Ok(Superseded {
            doc_id: row.get(0)?,
            kind: row.get(1)?,
            row_id: row.get(2)?,
            project: row.get::<_, Option<String>>(3)?.and_then(|p| ProjectId::parse(&p).ok()),
            path: row.get(4)?,
            by: row.get(5)?,
            by_title: row.get(6)?,
            by_at: row.get(7)?,
        })
    })?;
    let mut out = Vec::new();
    for one in rows {
        let one = one?;
        if gate_allows(reach, &one.kind, one.project.as_ref(), one.path.as_deref()) {
            out.push(one);
        }
    }
    Ok(out)
}

/// One document on a chain of supersession, as [`superseded_for`] reads
/// it: columns 0 to 4 of its row.
struct Link {
    doc_id: String,
    kind: String,
    row_id: String,
    project: Option<ProjectId>,
    path: Option<String>,
}

impl Link {
    fn of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Link> {
        Ok(Link {
            doc_id: row.get(0)?,
            kind: row.get(1)?,
            row_id: row.get(2)?,
            project: row.get::<_, Option<String>>(3)?.and_then(|p| ProjectId::parse(&p).ok()),
            path: row.get(4)?,
        })
    }
}

/// Of the documents a caller found (`doc_ids`, `<kind>:<row id>`; `pages`,
/// a wiki page by its project and slug), those of [`SUPERSEDABLE_KINDS`]
/// that are superseded, each with the furthest newer document along its
/// chain (`A -> B -> C`: `C`) that `reach` lets in: followed one hop at a
/// time, each hop held to `reach` in SQL, at most [`CHAIN_MOST`] hops and
/// never round a cycle. One whose newer document the caller does not reach
/// is left out (to it, nothing supersedes it); one whose chain leaves its
/// reach part way stops at the last it reaches, as it does at one `sees`
/// (asked each newer document's id) says the caller does not see. Only the
/// documents named are read: no cap on how many are superseded in all.
pub(crate) fn superseded_for(conn: &Connection, reach: &CuratedReach, doc_ids: &[String], pages: &[(ProjectId, String)], sees: &mut dyn FnMut(&str) -> R<bool>) -> R<Vec<Superseded>> {
    let doc_ids: Vec<&str> = doc_ids.iter().map(|id| id.trim()).filter(|id| is_doc_id(id)).collect();
    if reach.is_empty() || (doc_ids.is_empty() && pages.is_empty()) || out_of_use(conn)? {
        return Ok(Vec::new());
    }
    let reach_params = ReachParams::of(conn, reach, false)?;
    let p = &reach_params;
    let pages: Vec<Value> = pages.iter().map(|(project, slug)| serde_json::json!([project.as_str(), slug])).collect();
    let sql = format!(
        "SELECT d.doc_id, d.kind, d.row_id, d.project_id, d.path, d.superseded_by \
         FROM curated_doc d \
         WHERE d.superseded_by IS NOT NULL AND d.kind IN (SELECT value FROM json_each(?2)) \
           AND (d.doc_id IN (SELECT value FROM json_each(?1)) \
             OR (d.kind = 'wiki' AND EXISTS (SELECT 1 FROM json_each(?3) j \
                   WHERE json_extract(j.value, '$[0]') = d.project_id AND json_extract(j.value, '$[1]') = d.path))) \
           AND {reach_d}",
        reach_d = reach_cond("d"),
    );
    let found: Vec<(Link, String)> = conn
        .prepare_cached(&sql)?
        .query_map(
            params![
                serde_json::to_string(&doc_ids)?,
                serde_json::to_string(SUPERSEDABLE_KINDS)?,
                serde_json::to_string(&pages)?,
                0,
                p.workspace,
                p.member,
                p.projects,
                p.boards,
                p.any_role,
                p.role,
                rusqlite::types::Null,
                p.owner, p.circle, p.walled
            ],
            |row| Ok((Link::of(row)?, row.get(5)?)),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    // One hop: the newer document, where the caller reaches it.
    let hop_sql = format!(
        "SELECT r.doc_id, r.kind, r.row_id, r.project_id, r.path, r.title, r.at, r.superseded_by FROM curated_doc r WHERE r.doc_id = ?1 AND {reach_r}",
        reach_r = reach_cond("r"),
    );
    let mut out = Vec::new();
    for (Link { doc_id, kind, row_id, project, path }, first) in found {
        if !gate_allows(reach, &kind, project.as_ref(), path.as_deref()) {
            continue;
        }
        let mut seen: Vec<String> = vec![doc_id.clone()];
        let mut head: Option<(String, String, Millis)> = None;
        let mut next = Some(first);
        for _ in 0..CHAIN_MOST {
            let Some(at) = next.take() else { break };
            if seen.contains(&at) {
                break;
            }
            let hop: Option<(Link, String, Millis, Option<String>)> = conn
                .prepare_cached(&hop_sql)?
                .query_row(params![at, rusqlite::types::Null, 0, 0, p.workspace, p.member, p.projects, p.boards, p.any_role, p.role, rusqlite::types::Null, p.owner, p.circle, p.walled], |row| {
                    Ok((Link::of(row)?, row.get(5)?, row.get(6)?, row.get(7)?))
                })
                .optional()?;
            let Some((newer, title, when, by)) = hop else { break };
            if !gate_allows(reach, &newer.kind, newer.project.as_ref(), newer.path.as_deref()) || !sees(&newer.doc_id)? {
                break;
            }
            seen.push(newer.doc_id.clone());
            head = Some((newer.doc_id, title, when));
            next = by;
        }
        if let Some((by, by_title, by_at)) = head {
            out.push(Superseded { doc_id, kind, row_id, project, path, by, by_title, by_at });
        }
    }
    Ok(out)
}

// ------------------------------------------------------------ enrichment

/// The kinds a document's enrichment is written for: what the owner and a
/// project keep (rules, answered asks, wiki pages, outcomes); never a
/// board post or a role.
pub const ENRICH_KINDS: &[&str] = &["rule", "ask", "wiki", "outcome"];
/// The kinds an enrichment may mark superseded: never a standing rule (a
/// rule in force is the owner's, replaced only by his own `replaces`), a
/// board post or a role; and of wiki pages, never a standing one
/// ([`standing_page`]).
pub const SUPERSEDABLE_KINDS: &[&str] = &["ask", "wiki", "outcome"];

/// Whether the curated document `{t}` (an alias of `curated_doc`) is a
/// standing page: the project's Rules page, or a wiki page the member
/// pinned (`WikiPage.pinned`, an agreed decision or constraint an agent's
/// write to is asked of him). Read from the page's own row, so pinning or
/// unpinning counts at once. No enrichment ever marks one superseded,
/// whoever's the newer document: a standing page changes only by its own
/// edit, never by a model's reading of another.
fn standing_page(t: &str) -> String {
    let pages = crate::schema::table(RowKind::WikiPage);
    format!(
        "({t}.kind = 'wiki' AND (({t}.path IS '{WIKI_RULES_SLUG}' AND {t}.project_id IS NOT NULL) OR EXISTS (SELECT 1 FROM {pages} w \
         WHERE w.id = {t}.row_id AND w.gone = 0 AND json_extract(w.body, '$.pinned') = 1)))"
    )
}
/// Each time the hub starts: a soft supersession edge an earlier build
/// (before standing pages were guarded) wrote onto the Rules page or a
/// pinned page is dropped, so the page stands again. Only the index
/// changes, and only on a row that has an edge: run again, it finds
/// nothing. Returns how many were dropped.
pub(crate) fn clear_standing_edges(conn: &Connection) -> R<usize> {
    if out_of_use(conn)? {
        return Ok(0);
    }
    let standing = standing_page("curated_doc");
    Ok(conn.execute(&format!("UPDATE curated_doc SET superseded_by = NULL WHERE superseded_by IS NOT NULL AND {standing}"), [])?)
}
/// The words a subwiki entry's slug may end in that name a version or a
/// stage of the same entry, never a different one: `film-draft`,
/// `film-v2` and `film-v2.1` are all `film`. A bare number is not one
/// (`series-1` and `series-2` are two series, not two drafts of one).
const ENTRY_STAGE_WORDS: &[&str] = &["draft", "old", "new", "final", "interim", "wip", "legacy", "deprecated", "archived", "prev", "previous", "current", "latest", "next", "superseded"];

/// What a subwiki entry's last slug part names, its stage words and
/// versions taken off its end ([`ENTRY_STAGE_WORDS`], `v2`, `v2.1`).
fn entry_stem(leaf: &str) -> &str {
    let mut stem = leaf;
    while let Some((head, last)) = stem.rsplit_once('-') {
        let version = last.strip_prefix('v').is_some_and(|n| !n.is_empty() && n.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())));
        if head.is_empty() || !(version || ENTRY_STAGE_WORDS.contains(&last)) {
            break;
        }
        stem = head;
    }
    stem
}

/// Whether the wiki page at `newer` may soft-supersede the page at `older`
/// (`None`: the newer document is not a wiki page). A top-level page
/// (`deploy-v1`, `plover-hosting-2`) gives way to whatever an enrichment
/// judges replaces it, as before. A page in a subwiki
/// (`marketing/films/you-say-yes`) is one entry of a catalogue of peers:
/// it gives way only to another stage or version of the same entry in the
/// same subwiki (`marketing/films/you-say-yes-v3`), never to a sibling
/// entry (`marketing/films/usecase-marketing`), the subwiki's own pages
/// (`marketing/films/production-playbook`, `marketing/index`), a page
/// elsewhere or a document that is no page. Sibling entries share words
/// (film, series, v2), which a model's reading took for a replacement.
pub(crate) fn wiki_may_supersede(newer: Option<&str>, older: &str) -> bool {
    let Some((older_parent, older_leaf)) = older.rsplit_once('/') else { return true };
    let Some((newer_parent, newer_leaf)) = newer.and_then(|n| n.rsplit_once('/')) else { return false };
    newer_parent == older_parent && newer_leaf != older_leaf && entry_stem(newer_leaf) == entry_stem(older_leaf)
}

/// Each time the hub starts: a soft supersession edge an earlier build
/// (before subwiki entries were guarded, [`wiki_may_supersede`]) wrote
/// onto a subwiki page by anything but a stage of the same entry, dropped,
/// so the page stands again. Only the index changes: run again, it finds
/// nothing. Returns how many were dropped.
pub(crate) fn clear_cross_entry_edges(conn: &Connection) -> R<usize> {
    if out_of_use(conn)? {
        return Ok(0);
    }
    let edges: Vec<(String, String, Option<String>, Option<String>)> = conn
        .prepare(
            "SELECT d.doc_id, d.path, r.kind, r.path FROM curated_doc d JOIN curated_doc r ON r.doc_id = d.superseded_by \
             WHERE d.kind = 'wiki' AND d.superseded_by IS NOT NULL AND instr(d.path, '/') > 0",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
        .collect::<Result<_, _>>()?;
    let mut dropped = 0;
    for (doc_id, path, by_kind, by_path) in edges {
        let newer = if by_kind.as_deref() == Some("wiki") { by_path.as_deref() } else { None };
        if !wiki_may_supersede(newer, &path) {
            dropped += conn.prepare_cached("UPDATE curated_doc SET superseded_by = NULL WHERE doc_id = ?1")?.execute([&doc_id])?;
        }
    }
    Ok(dropped)
}

/// The most of a document's words its enrichment is shown.
const ENRICH_BODY_MOST: usize = 3_000;
/// The most documents one enrichment may say a new one supersedes.
pub const REPLACES_MOST: usize = 3;
/// The longest chain of supersession walked to refuse a cycle.
const CHAIN_MOST: usize = 64;

/// A curated document as its enrichment is shown it, with the older
/// documents of its own scope it may supersede: whose it is (its project,
/// thread and audience: what decides which model may read it), its words
/// cut, and the stamp an enrichment made from it must still match to land.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct EnrichSource {
    pub doc_id: String,
    pub kind: String,
    pub project: Option<ProjectId>,
    pub thread: Option<ThreadId>,
    pub audience: String,
    pub title: String,
    pub heading: String,
    pub body: String,
    pub at: Millis,
    pub stamp: String,
    /// It holds aliases an enrichment wrote already: kept only while its
    /// words are unchanged ([`write`] clears them on any change), so one
    /// written again as it was (after a hub restart too) is not asked of a
    /// model again.
    pub already_enriched: bool,
    /// Older documents of the same audience, project, compartment and
    /// role ([`SUPERSEDABLE_KINDS`], not superseded yet), most alike first.
    /// An ask the owner answered is one only where this document is his
    /// own ruling too; a subwiki entry only where this document is a stage
    /// of the same entry ([`wiki_may_supersede`]).
    pub candidates: Vec<CatalogueEntry>,
}

/// One document's row as an enrichment checks it.
struct Scoped {
    fts: i64,
    kind: String,
    row_id: String,
    /// An answered ask's: `owner` or `hive`.
    answered_by: Option<String>,
    project: Option<String>,
    compartment: Option<String>,
    thread: Option<String>,
    /// A contact wiki page's contact (`audience = owner`).
    contact: Option<String>,
    role: Option<String>,
    audience: String,
    at: Millis,
    title: String,
    superseded_by: Option<String>,
    heading: String,
    body: String,
    alias: String,
    /// The Rules page or a pinned page ([`standing_page`]).
    standing: bool,
    /// A wiki page's slug.
    path: Option<String>,
}

/// The document `doc_id` as an enrichment checks it: none where there is no
/// such document, an error where there is and its words are gone
/// ([`words_gone`]). What was to be read from it or written to it waits
/// until the next open has put it right.
fn scoped(conn: &Connection, doc_id: &str) -> R<Option<Scoped>> {
    if out_of_use(conn)? {
        return Ok(None);
    }
    let standing = standing_page("d");
    Ok(conn
        .prepare_cached(&format!(
            "SELECT d.fts, d.kind, d.project_id, d.compartment_id, d.thread_id, d.role_id, d.audience, d.at, d.title, d.superseded_by, f.heading, f.body, f.alias, d.row_id, d.answered_by, {standing}, d.contact_id, d.path \
             FROM curated_doc d LEFT JOIN curated_fts f ON f.rowid = d.fts WHERE d.doc_id = ?1",
        ))?
        .query_row([doc_id], |row| {
            if wordless(row, 10)? {
                return Err(words_gone());
            }
            Ok(Scoped {
                fts: row.get(0)?,
                kind: row.get(1)?,
                row_id: row.get(13)?,
                answered_by: row.get(14)?,
                project: row.get(2)?,
                compartment: row.get(3)?,
                thread: row.get(4)?,
                role: row.get(5)?,
                audience: row.get(6)?,
                at: row.get(7)?,
                title: row.get(8)?,
                superseded_by: row.get(9)?,
                heading: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                body: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                alias: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
                standing: row.get(15)?,
                contact: row.get(16)?,
                path: row.get(17)?,
            })
        })
        .optional()?)
}

/// The stamp of a document's words as the index holds them.
fn stamp_of_scoped(doc: &Scoped) -> String {
    stamp_of(&doc.title, &doc.body, doc.at)
}

/// Whether a document is the owner's own ruling: an ask a member answered
/// (`answered_by = 'owner'`), or a standing rule a member set (no thread
/// wrote it down on its own). Only one of these may supersede an ask the
/// owner answered: an agent's page, an outcome, a Hive answer or a rule a
/// thread learned is a claim, never above his word.
fn is_owner_ruling(conn: &Connection, doc: &Scoped) -> R<bool> {
    Ok(match doc.kind.as_str() {
        "ask" => doc.answered_by.as_deref() == Some("owner"),
        "rule" => ctx::get::<Rule>(conn, &doc.row_id)?.is_some_and(|rule| rule.origin.thread.is_none()),
        _ => false,
    })
}

/// Whether a document is an ask the owner answered: superseded only by
/// another of his rulings ([`is_owner_ruling`]).
fn is_owner_answer(doc: &Scoped) -> bool {
    doc.kind == "ask" && doc.answered_by.as_deref() == Some("owner")
}

/// The columns an enrichment's candidate is read from.
const CANDIDATE_COLUMNS: &str = "d.doc_id, d.kind, d.row_id, d.title, d.at, d.superseded_by, d.project_id, d.thread_id, d.path";

/// Which documents `d` may be a candidate of an enrichment, held in SQL:
/// the same audience, project, compartment and role, no newer, not
/// superseded yet. An ask the owner answered is one only for another of
/// his rulings (`owner_ruling`, [`is_owner_ruling`]); the Rules page and a
/// pinned page never are, whoever's the document is ([`standing_page`]).
fn candidate_scope(owner_ruling: bool) -> String {
    let owners = if owner_ruling { "" } else { " AND NOT (d.kind = 'ask' AND d.answered_by IS 'owner')" };
    let standing = standing_page("d");
    format!(
        "d.doc_id != ?1 AND d.kind IN (SELECT value FROM json_each(?2)) AND d.audience = ?3 AND d.audience != 'contact' \
         AND d.project_id IS ?4 AND d.compartment_id IS ?5 AND d.role_id IS ?6 AND d.contact_id IS ?10 AND d.at <= ?7 AND d.superseded_by IS NULL{owners} \
         AND NOT {standing}"
    )
}

/// The candidates most alike a document, best first. `CROSS JOIN` is what
/// keeps SQLite from turning the join round: it has no statistics here, and
/// takes `curated_doc_scope` for the shorter way in, then runs the whole
/// `MATCH` again for each document of the project. On a large record that
/// is one read of many seconds, whose snapshot keeps the log from being
/// emptied. The words are matched once, and each match's row read by key.
fn alike_sql(owner_ruling: bool) -> String {
    format!(
        "SELECT {CANDIDATE_COLUMNS} FROM curated_fts f CROSS JOIN curated_doc d ON d.fts = f.rowid \
         WHERE curated_fts MATCH ?8 AND {} ORDER BY {RANK} LIMIT ?9",
        candidate_scope(owner_ruling)
    )
}

/// What an enrichment of `doc_id` is made from ([`EnrichSource`]): none
/// for a document that is not there, not of [`ENRICH_KINDS`], or a
/// contact's. Its candidates never leave its own scope: the same
/// audience, project, compartment and role, in SQL.
pub(crate) fn enrich_source(conn: &Connection, doc_id: &str, candidates_most: u32) -> R<Option<EnrichSource>> {
    let Some(doc) = scoped(conn, doc_id)? else { return Ok(None) };
    if !ENRICH_KINDS.contains(&doc.kind.as_str()) || doc.audience == "contact" {
        return Ok(None);
    }
    let kinds = serde_json::to_string(SUPERSEDABLE_KINDS)?;
    let owner_ruling = is_owner_ruling(conn, &doc)?;
    // A subwiki entry is a candidate only for a stage of the same entry
    // ([`wiki_may_supersede`]): read in Rust, so the fallback below reads
    // past those it leaves out.
    let newer_path = if doc.kind == "wiki" { doc.path.as_deref() } else { None };
    let entry = |row: &rusqlite::Row<'_>| -> rusqlite::Result<Option<CatalogueEntry>> {
        let path: Option<String> = row.get(8)?;
        let kind: String = row.get(1)?;
        if kind == "wiki" && path.as_deref().is_some_and(|older| !wiki_may_supersede(newer_path, older)) {
            return Ok(None);
        }
        Ok(Some(CatalogueEntry {
            doc_id: row.get(0)?,
            kind,
            row_id: row.get(2)?,
            title: row.get(3)?,
            at: row.get(4)?,
            superseded_by: row.get(5)?,
            project: row.get::<_, Option<String>>(6)?.and_then(|p| ProjectId::parse(&p).ok()),
            thread: row.get::<_, Option<String>>(7)?.and_then(|t| ThreadId::parse(&t).ok()),
        }))
    };
    // Read past what the guard leaves out, never without bound.
    let read_most = (candidates_most as i64).saturating_mul(4);
    let mut candidates: Vec<CatalogueEntry> = Vec::new();
    // Most alike first: those that hold the most of its title's words.
    let words: Vec<String> = doc.title.split_whitespace().filter(|w| w.chars().filter(|c| c.is_alphanumeric()).count() >= 4).map(str::to_owned).collect();
    if let Some(query) = match_query(&words) {
        let found = conn
            .prepare_cached(&alike_sql(owner_ruling))?
            .query_map(params![doc_id, kinds, doc.audience, doc.project, doc.compartment, doc.role, doc.at, query, read_most, doc.contact], entry)?
            .collect::<Result<Vec<_>, _>>()?;
        candidates.extend(found.into_iter().flatten().take(candidates_most as usize));
    }
    if candidates.len() < candidates_most as usize {
        let sql = format!("SELECT {CANDIDATE_COLUMNS} FROM curated_doc d WHERE {} AND ?8 IS NULL ORDER BY d.at DESC LIMIT ?9", candidate_scope(owner_ruling));
        let found = conn
            .prepare_cached(&sql)?
            .query_map(params![doc_id, kinds, doc.audience, doc.project, doc.compartment, doc.role, doc.at, rusqlite::types::Null, read_most, doc.contact], entry)?
            .collect::<Result<Vec<_>, _>>()?;
        for one in found.into_iter().flatten() {
            if candidates.len() >= candidates_most as usize {
                break;
            }
            if !candidates.iter().any(|c| c.doc_id == one.doc_id) {
                candidates.push(one);
            }
        }
    }
    let cut = |text: &str, most: usize| -> String {
        match text.char_indices().nth(most) {
            Some((at, _)) => format!("{}…", &text[..at]),
            None => text.to_owned(),
        }
    };
    let (_, _, enriched) = split_alias(&doc.alias);
    let already_enriched = !enriched.trim().is_empty();
    Ok(Some(EnrichSource {
        doc_id: doc_id.to_owned(),
        stamp: stamp_of_scoped(&doc),
        already_enriched,
        project: doc.project.as_deref().and_then(|p| ProjectId::parse(p).ok()),
        thread: doc.thread.as_deref().and_then(|t| ThreadId::parse(t).ok()),
        kind: doc.kind,
        audience: doc.audience,
        title: doc.title,
        heading: cut(&doc.heading, 600),
        body: cut(&doc.body, ENRICH_BODY_MOST),
        at: doc.at,
        candidates,
    }))
}

/// What one enrichment changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Enriched {
    /// Its document changed (or went) since it was made: nothing written.
    pub stale: bool,
    /// Alias phrases added.
    pub aliases: usize,
    /// Older documents now superseded by it.
    pub superseded: usize,
    /// Older documents it named that it may not supersede: another scope,
    /// not older, a contact's, a standing rule, the Rules page or a pinned
    /// page, a subwiki entry other than a stage of this one, itself, one
    /// superseded already by another, or a cycle.
    pub refused: usize,
}

/// An alias phrase as it is kept: secrets redacted, one line, no marks,
/// at most [`ENRICHED_PHRASE_MOST`] characters; none if nothing is left.
fn alias_phrase(phrase: &str) -> Option<String> {
    let redacted = crate::redact::secrets(phrase);
    let plain: String = redacted.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = line_of(&plain, ENRICHED_PHRASE_MOST);
    (line.chars().any(char::is_alphanumeric)).then_some(line)
}

/// Writes what an enrichment of `doc_id` gave, in the caller's
/// transaction, only where the document is still as it was when the
/// enrichment was made from it (`stamp`, [`EnrichSource::stamp`]): its
/// alias phrases (secret-redacted, deduplicated, capped) beside the ones
/// it has, and, for each older document it `replaces`, that one marked
/// superseded by it, only where that one is of [`SUPERSEDABLE_KINDS`] and
/// not a standing page ([`standing_page`]) nor a subwiki entry other than
/// a stage of this one ([`wiki_may_supersede`]), of the
/// same audience (never a contact's), project, compartment and role, no
/// newer than it, not superseded by another already, and where marking it
/// makes no cycle. An index-only write: no row changes, no event.
pub(crate) fn apply_enrichment(conn: &Connection, doc_id: &str, stamp: &str, aliases: &[String], replaces: &[String]) -> R<Enriched> {
    let Some(doc) = scoped(conn, doc_id)? else { return Ok(Enriched { stale: true, ..Enriched::default() }) };
    if stamp_of_scoped(&doc) != stamp {
        return Ok(Enriched { stale: true, ..Enriched::default() });
    }
    let mut done = Enriched::default();
    if doc.audience == "contact" || !ENRICH_KINDS.contains(&doc.kind.as_str()) {
        done.refused = replaces.len().min(REPLACES_MOST);
        return Ok(done);
    }
    let (det, prior, had) = split_alias(&doc.alias);
    let mut phrases: Vec<String> = had.lines().map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned).collect();
    let mut size: usize = phrases.iter().map(|p| p.len() + 1).sum();
    for phrase in aliases.iter().take(ENRICHED_PHRASES_MOST).filter_map(|p| alias_phrase(p)) {
        if phrases.iter().any(|p| p.eq_ignore_ascii_case(&phrase)) || phrase.eq_ignore_ascii_case(&doc.title) {
            continue;
        }
        if size + phrase.len() + 1 > ENRICHED_MOST {
            break;
        }
        size += phrase.len() + 1;
        phrases.push(phrase);
        done.aliases += 1;
    }
    if done.aliases > 0 {
        let alias = join_alias(det, prior, &phrases.join("\n"));
        conn.prepare_cached("UPDATE curated_fts SET alias = ?2 WHERE rowid = ?1")?.execute(params![doc.fts, alias])?;
    }
    let owner_ruling = is_owner_ruling(conn, &doc)?;
    let mut named: Vec<&str> = Vec::new();
    for id in replaces.iter().map(|id| id.trim()) {
        if named.len() >= REPLACES_MOST {
            break;
        }
        if !named.contains(&id) {
            named.push(id);
        }
    }
    for target_id in named {
        let target = if is_doc_id(target_id) && target_id != doc_id { scoped(conn, target_id)? } else { None };
        let Some(target) = target else {
            done.refused += 1;
            continue;
        };
        let same_scope = SUPERSEDABLE_KINDS.contains(&target.kind.as_str())
            && target.audience == doc.audience
            && target.audience != "contact"
            && target.project == doc.project
            && target.compartment == doc.compartment
            && target.contact == doc.contact
            && target.role == doc.role
            && target.at <= doc.at;
        let free = target.superseded_by.as_deref().is_none_or(|by| by == doc_id);
        // The owner's answer gives way to his own ruling alone; the Rules
        // page and a pinned page to nothing but their own edit; a subwiki
        // entry to a stage of the same entry alone.
        let newer_path = if doc.kind == "wiki" { doc.path.as_deref() } else { None };
        let other_entry = target.kind == "wiki" && target.path.as_deref().is_some_and(|older| !wiki_may_supersede(newer_path, older));
        let outranked = (is_owner_answer(&target) && !owner_ruling) || target.standing || other_entry;
        if !same_scope || !free || outranked || reaches(conn, doc_id, target_id)? {
            done.refused += 1;
            continue;
        }
        if target.superseded_by.is_none() {
            conn.prepare_cached("UPDATE curated_doc SET superseded_by = ?2 WHERE doc_id = ?1 AND superseded_by IS NULL")?.execute(params![target_id, doc_id])?;
            done.superseded += 1;
        }
    }
    Ok(done)
}

/// Whether following what supersedes `from`, and what supersedes that, and
/// on, reaches `to` (or goes round): marking `to` superseded by `from`
/// would then make a cycle.
fn reaches(conn: &Connection, from: &str, to: &str) -> R<bool> {
    let mut at = from.to_owned();
    let mut seen: Vec<String> = vec![at.clone()];
    for _ in 0..CHAIN_MOST {
        let next: Option<String> = conn
            .prepare_cached("SELECT superseded_by FROM curated_doc WHERE doc_id = ?1")?
            .query_row([&at], |row| row.get(0))
            .optional()?
            .flatten();
        let Some(next) = next else { return Ok(false) };
        if next == to || seen.contains(&next) {
            return Ok(true);
        }
        seen.push(next.clone());
        at = next;
    }
    // A chain longer than any the record should hold: refused.
    Ok(true)
}

/// Each board `reach` reads, as `search` holds board posts to it in SQL:
/// `[project, since, channels]`, `channels` the paths of the project's
/// channels its gate lets through, or null where the gate lets every one
/// through (the member and the hub). A channel's path never changes, so a
/// post's is its channel's.
fn board_reach(conn: &Connection, reach: &CuratedReach) -> R<Vec<Value>> {
    let mut out = Vec::with_capacity(reach.boards.len());
    for (project, since, gate) in &reach.boards {
        let channels = if gate.reads_everything() {
            Value::Null
        } else {
            let all: Vec<BoardChannel> = ctx::list(conn, "project = ?", &[rusqlite::types::Value::Text(project.to_string())])?;
            Value::from(all.into_iter().filter(|c| gate.allows(&c.path)).map(|c| c.path).collect::<Vec<String>>())
        };
        out.push(serde_json::json!([project.as_str(), since, channels]));
    }
    Ok(out)
}

/// A page Memory may search, as the record knows it: where its newest
/// version's words are kept (`blob`, read by the hub), and whose it is.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct PageMeta {
    pub id: PageId,
    pub title: String,
    pub kind: String,
    pub project: Option<ProjectId>,
    pub thread: Option<ThreadId>,
    /// Its newest version's blob, and when that version was written.
    pub blob: String,
    pub at: Millis,
    /// The owner's own assistant work (no project, its thread the owner's
    /// assistant's): attributed to the assistant's conversations.
    pub owner: bool,
}

/// The pages `reach` lets in, newest first, at most `limit`: a project's
/// page where its project's internals are read and its memory was on when
/// the version was written; a page outside every project as its thread's
/// work is (`member` or `owner`, never a contact's conversation or a thread
/// the record never had). A thread asking is held to `page.read`'s own
/// rule besides (`reduce::page::sees_page_on`): never a page of a thread it
/// does not see, nor of one that is gone, but for a hidden check-in the hub
/// has swept (`reduce::swept::sees_swept_hidden_worker`). Pages of projects it does not
/// reach are left out in SQL, before any is read.
pub(crate) fn pages(conn: &Connection, reach: &CuratedReach, after: Option<Millis>, before: Option<Millis>, limit: u32) -> R<Vec<PageMeta>> {
    if limit == 0 || reach.is_empty() {
        return Ok(Vec::new());
    }
    let projects: Vec<Value> = reach.projects.iter().map(|(p, since)| serde_json::json!([p.as_str(), since])).collect();
    let cond = "json_extract(body, '$.project') IN (SELECT json_extract(value, '$[0]') FROM json_each(?)) \
                OR (json_extract(body, '$.project') IS NULL AND ? = 1)";
    let projectless = reach.member || reach.owner;
    let found = ctx::list::<Page>(conn, cond, &[rusqlite::types::Value::Text(serde_json::to_string(&projects)?), rusqlite::types::Value::Integer(projectless as i64)])?;
    let mut owners = None;
    let mut out: Vec<PageMeta> = Vec::new();
    for page in found {
        let Some(newest) = page.versions.iter().max_by_key(|v| v.number) else { continue };
        if after.is_some_and(|a| newest.at < a) || before.is_some_and(|b| newest.at >= b) {
            continue;
        }
        let mut owner = false;
        let allowed = match &page.project {
            Some(project) => reach.projects.iter().any(|(p, since)| p == project && newest.at >= *since),
            None => match audience_of_thread(&mut owners, conn, page.thread.as_ref(), None)?.0 {
                "member" => reach.member,
                "owner" => {
                    owner = true;
                    reach.owner
                }
                _ => false,
            },
        };
        if !allowed {
            continue;
        }
        if let Some(viewer) = &reach.viewer_thread {
            if !crate::reduce::page::sees_page_on(conn, viewer, &page)? {
                continue;
            }
        }
        out.push(PageMeta { id: page.id.clone(), title: page.title.clone(), kind: page.kind.clone(), project: page.project.clone(), thread: page.thread.clone(), blob: newest.blob.clone(), at: newest.at, owner });
    }
    out.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.as_str().cmp(b.id.as_str())));
    out.truncate(limit as usize);
    Ok(out)
}

// ---------------------------------------------------------------- backfill

/// The live rows each curated kind is made from, as schema step 5 reads
/// them ([`create`]): the order a backfill walks them in.
const BACKFILL_ROWS: &[(RowKind, &str)] = &[
    (RowKind::Rule, "state = 'active'"),
    (RowKind::Role, "1"),
    (RowKind::Ask, "state = 'answered'"),
    (RowKind::WikiPage, "archived = 0"),
    (RowKind::Outcome, "1"),
    (RowKind::BoardPost, "1"),
    // A decision a conversation settled (Wave HM-5), retracted ones left
    // out; its table is schema step 13's.
    (RowKind::Decision, "status != 'retracted'"),
    // A shared assistant note (Assistant Hive Mind S1), active or settled;
    // its table is schema step 16's.
    (RowKind::AssistantNote, "1"),
];

/// Where a backfill's walk over the curated tier stands: the kind (as
/// [`KINDS`] names it) and the last row id of it done. None: from the
/// start.
pub type BackfillAt = Option<(String, String)>;

/// The next documents of `kinds` after `at`, at most `limit`, in a stable
/// order (each kind's rows by id, kinds in [`BACKFILL_ROWS`]'s order), as
/// `<kind>:<row id>`, with where the walk stands after them (none: done).
/// Only documents the curated tier holds now are named.
pub(crate) fn doc_ids_after(conn: &Connection, kinds: &[&str], at: &BackfillAt, limit: u32) -> R<(Vec<String>, BackfillAt)> {
    if out_of_use(conn)? {
        return Ok((Vec::new(), None));
    }
    let mut out: Vec<String> = Vec::new();
    let mut started = at.is_none();
    for (row_kind, _) in BACKFILL_ROWS {
        let Some(kind) = kind_of(*row_kind) else { continue };
        let after = match at {
            Some((at_kind, id)) if at_kind == kind => {
                started = true;
                id.clone()
            }
            _ if started => String::new(),
            _ => continue,
        };
        if !kinds.contains(&kind) {
            continue;
        }
        let left = (limit as usize).saturating_sub(out.len());
        if left == 0 {
            break;
        }
        let rows: Vec<String> = conn
            .prepare_cached("SELECT row_id FROM curated_doc WHERE kind = ?1 AND row_id > ?2 ORDER BY row_id LIMIT ?3")?
            .query_map(params![kind, after, left as i64], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        out.extend(rows.into_iter().map(|row| format!("{kind}:{row}")));
    }
    let next = if out.len() < limit as usize { None } else { out.last().and_then(|d| d.split_once(':')).map(|(k, r)| (k.to_owned(), r.to_owned())) };
    Ok((out, next))
}

/// Each curated document of `kinds` after `at` (at most `limit`) made
/// again from its row as it is now, as a write makes it: what a build
/// derives on write without a model (names it went by, its slug's and
/// headings' words) for documents written before that build, while what
/// an enrichment gave a document whose words did not change is kept. How
/// many were made again, and where the walk stands after them (none:
/// done). A row that does not read as its kind is left as it is.
pub(crate) fn refresh_after(conn: &Connection, kinds: &[&str], at: &BackfillAt, limit: u32) -> R<(usize, BackfillAt)> {
    let (docs, next) = doc_ids_after(conn, kinds, at, limit)?;
    let mut done = 0;
    let around = &mut Around::new(conn);
    for doc in &docs {
        let Some((kind, row_id)) = doc.split_once(':') else { continue };
        let Some((row_kind, cond)) = BACKFILL_ROWS.iter().find(|(k, _)| kind_of(*k) == Some(kind)) else { continue };
        let Some(kind) = kind_of(*row_kind) else { continue };
        let name = crate::schema::table(*row_kind);
        let row: Option<(i64, String)> =
            conn.prepare_cached(&format!("SELECT rev, body FROM {name} WHERE id = ?1 AND gone = 0 AND ({cond})"))?.query_row([row_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((rev, body)) = row else { continue };
        let at = changed_at(conn, rev)?.unwrap_or(0);
        match doc_of(around, *row_kind, &body).and_then(|made| write(around, kind, row_id, made, at)) {
            Ok(()) => done += 1,
            Err(crate::ctx::Stop::Sql(err)) => return Err(crate::ctx::Stop::Sql(err)),
            Err(_) => {}
        }
    }
    Ok((done, next))
}

/// The curated tier brought in step with the live rows when a record is
/// opened, as schema step 5 fills it ([`create`]) but never made again
/// from nothing: each live row's document written where it differs from
/// what the index holds (as a write of it would be: what its enrichment
/// gave and the names it went by kept where its words did not change),
/// and each document whose row is gone or no longer in force taken out
/// (so nothing is superseded by it any more). What an enrichment wrote
/// has no row to be made again from: a record opened keeps it.
pub(crate) fn reconcile(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(CURATED)?;
    let mut kept: std::collections::HashSet<String> = std::collections::HashSet::new();
    let around = &mut Around::new(conn);
    for (row_kind, cond) in BACKFILL_ROWS {
        let Some(kind) = kind_of(*row_kind) else { continue };
        let name = crate::schema::table(*row_kind);
        // A kind whose table a later step makes (decisions, step 13) has
        // no rows to bring in step on a record from before it.
        let made: bool = conn.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)", [name], |row| row.get(0))?;
        if !made {
            continue;
        }
        let rows: Vec<(String, i64, String)> =
            conn.prepare(&format!("SELECT id, rev, body FROM {name} WHERE gone = 0 AND ({cond})"))?.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
        for (id, rev, body) in rows {
            match bring(around, *row_kind, kind, &id, rev, &body) {
                Ok(true) => {
                    kept.insert(format!("{kind}:{id}"));
                }
                // Not a document (or a row that does not read as its
                // kind): left out, as step 5 leaves it.
                Ok(false) => {}
                Err(crate::ctx::Stop::Sql(err)) => return Err(err),
                Err(_) => {}
            }
        }
    }
    let indexed: Vec<(String, String, String)> = conn.prepare("SELECT doc_id, kind, row_id FROM curated_doc")?.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<Result<_, _>>()?;
    for (doc_id, kind, row_id) in indexed {
        if kept.contains(&doc_id) {
            continue;
        }
        let Some(kind) = KINDS.iter().copied().find(|k| *k == kind) else { continue };
        if let Err(crate::ctx::Stop::Sql(err)) = write(around, kind, &row_id, None, 0) {
            return Err(err);
        }
    }
    Ok(())
}

/// One live row's document written where it differs from what the index
/// holds, as a write of the row would leave it: whether the row is one the
/// index holds. A document that cannot be written for a row besides its own
/// that does not read (its project's) stays as it was, and the next open is
/// told to look again (a check of the whole index, which has looked, says
/// after that it is in step).
fn bring(around: &mut Around<'_>, row_kind: RowKind, kind: &'static str, id: &str, rev: i64, body: &str) -> R<bool> {
    let Some(doc) = doc_of(around, row_kind, body)? else { return Ok(false) };
    let put = match indexed_as(around, &format!("{kind}:{id}"), &doc) {
        Ok(true) => return Ok(true),
        Err(crate::ctx::Stop::Sql(err)) => return Err(err.into()),
        Ok(false) | Err(_) => {
            let at = changed_at(around.conn, rev)?.unwrap_or(0);
            write(around, kind, id, Some(doc), at)
        }
    };
    match put {
        Ok(()) => {}
        Err(crate::ctx::Stop::Sql(err)) => return Err(err.into()),
        Err(_) => mark_dirty(around.conn)?,
    }
    Ok(true)
}

/// Whether the index holds `doc` already as a write of it would leave it
/// (its words, derived words, scope and time): then [`reconcile`] leaves
/// it as it is.
fn indexed_as(around: &mut Around<'_>, doc_id: &str, doc: &Doc) -> R<bool> {
    let conn = around.conn;
    type Held = (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, String, Option<String>, Option<String>, String, Millis, String, String, String);
    let held: Option<Held> = conn
        .prepare_cached(
            "SELECT d.project_id, d.compartment_id, d.thread_id, d.contact_id, d.role_id, d.audience, d.path, d.answered_by, d.title, d.at, \
             f.heading, f.body, f.alias FROM curated_doc d JOIN curated_fts f ON f.rowid = d.fts WHERE d.doc_id = ?1",
        )?
        .query_row([doc_id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                row.get::<_, Option<String>>(12)?.unwrap_or_default(),
            ))
        })
        .optional()?;
    let Some((project, compartment, thread, contact, role, audience, path, answered_by, title, at, heading, body, alias)) = held else { return Ok(false) };
    let redact = |text: &str| clean_marks(&crate::redact::secrets(text));
    let (derived, prior, enriched) = split_alias(&alias);
    Ok(project == doc.project
        && compartment == around.compartment(doc.project.as_deref())?
        && thread == doc.thread
        && contact == doc.contact
        && role == doc.role
        && audience == doc.audience
        && path == doc.path
        && answered_by == doc.answered_by
        && doc.at.is_none_or(|said| said == at)
        && title == redact(&doc.title)
        && heading == redact(&doc.heading)
        && body == redact(&doc.body)
        && derived == redact(&doc.alias)
        // The names and phrases it carries, as the rules now redact them.
        && prior == redact_lines(prior)
        && enriched == redact_lines(enriched))
}

/// How much of the curated tier is enriched: per kind, its documents,
/// those with an enrichment's aliases, and those superseded.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CuratedStats {
    pub kinds: Vec<CuratedKindStats>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CuratedKindStats {
    pub kind: String,
    pub docs: u64,
    pub enriched: u64,
    pub superseded: u64,
}

/// How many documents the tier holds: one count, never a read of them.
pub(crate) fn doc_count(conn: &Connection) -> R<u64> {
    if out_of_use(conn)? {
        return Ok(0);
    }
    let count: i64 = conn.prepare_cached("SELECT count(*) FROM curated_doc")?.query_row([], |row| row.get(0))?;
    Ok(count.max(0) as u64)
}

/// [`CuratedStats`] as the tier is now.
pub(crate) fn stats(conn: &Connection) -> R<CuratedStats> {
    if out_of_use(conn)? {
        return Ok(CuratedStats::default());
    }
    let enriched = format!("instr(f.alias, char({})) > 0 AND trim(substr(f.alias, instr(f.alias, char({})) + 1)) != ''", ENRICHED_MARK as u32, ENRICHED_MARK as u32);
    let sql = format!(
        "SELECT d.kind, count(*), sum(CASE WHEN {enriched} THEN 1 ELSE 0 END), sum(CASE WHEN d.superseded_by IS NOT NULL THEN 1 ELSE 0 END) \
         FROM curated_doc d LEFT JOIN curated_fts f ON f.rowid = d.fts GROUP BY d.kind ORDER BY d.kind"
    );
    let kinds = conn
        .prepare(&sql)?
        .query_map([], |row| Ok(CuratedKindStats { kind: row.get(0)?, docs: row.get::<_, i64>(1)? as u64, enriched: row.get::<_, Option<i64>>(2)?.unwrap_or(0) as u64, superseded: row.get::<_, Option<i64>>(3)?.unwrap_or(0) as u64 }))?
        .collect::<Result<_, _>>()?;
    Ok(CuratedStats { kinds })
}

/// The one statement [`search`] and [`catalogue`] read before
/// [`hits_sql`], every match's row, text and successor in place: for the
/// tests to hold what they give now against.
#[cfg(test)]
fn in_place_sql(columns: &str) -> String {
    format!(
        "SELECT {columns} FROM curated_fts f JOIN curated_doc d ON d.fts = f.rowid \
         LEFT JOIN curated_doc r ON r.doc_id = d.superseded_by AND {reach_r} \
         WHERE curated_fts MATCH ?1 AND d.kind IN (SELECT value FROM json_each(?2)) AND d.at >= ?3 AND d.at < ?4 AND {reach_d} \
         ORDER BY {RANK} LIMIT ?11 OFFSET ?15",
        reach_r = reach_cond("r"),
        reach_d = reach_cond("d"),
    )
}

/// How many documents a [`search`] by [`in_place_sql`] reads, for a
/// measurement beside it.
#[cfg(test)]
pub(crate) fn found_in_place(conn: &Connection, reach: &CuratedReach, terms: &[String], kinds: &[&str], after: Option<Millis>, before: Option<Millis>, limit: u32) -> usize {
    let p = ReachParams::of(conn, reach, kinds.contains(&"board")).unwrap();
    let mut stmt = conn.prepare_cached(&in_place_sql(&hit_columns(RANK))).unwrap();
    let kinds = serde_json::to_string(kinds).unwrap();
    let (after, before, fetch) = (after.unwrap_or(i64::MIN), before.unwrap_or(i64::MAX), limit as i64 + 8);
    let rows = stmt.query_map(params![match_query(terms), kinds, after, before, p.workspace, p.member, p.projects, p.boards, p.any_role, p.role, fetch, p.owner, p.circle, p.walled, 0], hit_of).unwrap();
    rows.map(Result::unwrap).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a caller leaves out is read past: as many as were asked for are
    /// given, in their order, while there are that many, each read once and
    /// in pages of no more than [`PAGE_MOST`].
    #[test]
    fn what_is_left_out_is_read_past_a_page_at_a_time_and_each_once() {
        let filled_of = |limit: u32, read_most: u32, all: u32, least: u32| {
            let mut read = Vec::new();
            let page = |past: u32, most: u32| {
                assert!(most > 0 && most <= PAGE_MOST.max(limit), "a page of {most}");
                let found: Vec<u32> = (past..all.min(past + most)).collect();
                read.extend(found.iter().copied());
                let next = (found.len() == most as usize).then_some(past + most);
                Ok::<_, ()>(CuratedPage { found, next })
            };
            let left = filled(limit, read_most, page, |found| Ok(found.into_iter().filter(|n| *n >= least).collect())).unwrap();
            assert!(read.iter().copied().eq(0..read.len() as u32), "each once, in order");
            (left, read.len() as u32)
        };
        assert_eq!(filled_of(3, READ_MOST, 10, 0), (vec![0, 1, 2], 3));
        let (left, read) = filled_of(3, READ_MOST, 5_000, 4_000);
        assert_eq!(left, [4_000, 4_001, 4_002]);
        assert!(read <= 4_003 + PAGE_MOST, "no more than a page past the last: {read}");
        assert_eq!(filled_of(3, READ_MOST, 4_001, 4_000), (vec![4_000], 4_001));
        assert_eq!(filled_of(3, READ_MOST, 12, 12), (vec![], 12));
        assert_eq!(filled_of(0, READ_MOST, 12, 1), (vec![], 0));
        // No more than it may go through, whatever is left by then given.
        assert_eq!(filled_of(3, 100, 5_000, 4_000), (vec![], 100));
        assert_eq!(filled_of(3, 100, 5_000, 99), (vec![99], 100));
        // But as many as were asked for, always.
        assert_eq!(filled_of(200, 100, 5_000, 0), ((0..200).collect(), 200));
    }

    /// The pages of a read that keeps nothing: a turn's few hundred
    /// documents in two, the most any read goes through in six. Each matches
    /// the words again.
    #[test]
    fn a_read_goes_on_in_as_few_pages_as_hold_its_words() {
        let pages_of = |limit: u32, read_most: u32| {
            let mut pages = Vec::new();
            let page = |past: u32, most: u32| {
                pages.push((past, most));
                Ok::<_, ()>(CuratedPage { found: vec![(); most as usize], next: Some(past + most) })
            };
            let (left, stopped) = filled_or_stopped(limit, read_most, page, |_| Ok(Vec::new())).unwrap();
            assert_eq!((left.len(), stopped), (0, Some(read_most)));
            pages
        };
        assert_eq!(pages_of(16, 500), [(0, 16), (16, 484)]);
        assert_eq!(pages_of(30, READ_MOST), [(0, 30), (30, 120), (150, 480), (630, 1_920), (2_550, 4_000), (6_550, 3_450)]);
    }

    /// A read is said to have stopped at its ceiling only where it gives
    /// fewer than were asked for and there may be more.
    #[test]
    fn a_read_that_stops_at_its_ceiling_says_so() {
        let stopped_of = |limit: u32, read_most: u32, all: u32, least: u32| {
            let page = |past: u32, most: u32| {
                let found: Vec<u32> = (past..all.min(past + most)).collect();
                let next = (found.len() == most as usize).then_some(past + most);
                Ok::<_, ()>(CuratedPage { found, next })
            };
            filled_or_stopped(limit, read_most, page, |found| Ok(found.into_iter().filter(|n| *n >= least).collect())).unwrap().1
        };
        assert_eq!(stopped_of(3, 100, 5_000, 4_000), Some(100), "none by then");
        assert_eq!(stopped_of(3, 100, 5_000, 99), Some(100), "one by then");
        assert_eq!(stopped_of(3, 100, 5_000, 97), None, "as many as were asked for, at the ceiling");
        assert_eq!(stopped_of(3, 100, 90, 89), None, "no more to read");
        assert_eq!(stopped_of(0, 100, 5_000, 0), None, "none asked for");
    }

    /// A page that gives fewer than were asked for says whether there are
    /// more: what it left out is never taken for the end.
    #[test]
    fn a_short_page_is_told_apart_from_the_last() {
        let page = |found: Vec<u32>, next| Ok::<_, ()>(CuratedPage { found, next });
        let pages = |past: u32, _: u32| match past {
            0 => page(vec![], Some(11)),
            11 => page(vec![1], Some(23)),
            23 => page(vec![2], None),
            _ => panic!("read past the end: {past}"),
        };
        assert_eq!(filled(5, READ_MOST, pages, Ok), Ok(vec![1, 2]));
    }

    /// Tables set aside together are dropped together or not at all, each
    /// round by itself, and never in a caller's transaction.
    #[test]
    fn tables_set_aside_together_are_let_go_of_together() {
        let conn = Connection::open_in_memory().unwrap();
        // A row held to by another table, which SQLite refuses to drop.
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; \
             CREATE TABLE curated_aside_1_a (id INTEGER PRIMARY KEY); CREATE TABLE curated_aside_1_c (id INTEGER PRIMARY KEY); \
             CREATE TABLE curated_aside_2_a (id INTEGER PRIMARY KEY); INSERT INTO curated_aside_2_a VALUES (7); \
             CREATE TABLE curated_aside_2_b (id INTEGER PRIMARY KEY); INSERT INTO curated_aside_2_b VALUES (1); \
             CREATE TABLE curated_aside_2_c (id INTEGER PRIMARY KEY); \
             CREATE TABLE curated_aside_21_a (id INTEGER PRIMARY KEY); \
             CREATE TABLE \"curated_aside_by \"\"hand\"\"\" (id INTEGER PRIMARY KEY); CREATE TABLE curated_aside_x_y (id INTEGER PRIMARY KEY); \
             CREATE TABLE holds (id INTEGER REFERENCES curated_aside_2_b (id)); INSERT INTO holds VALUES (1);",
        )
        .unwrap();
        conn.execute_batch("BEGIN").unwrap();
        drop_aside(&conn);
        assert_eq!(aside_rounds(&conn).unwrap().concat().len(), 8, "never in a caller's transaction");
        conn.execute_batch("COMMIT").unwrap();

        drop_aside(&conn);
        assert!(conn.is_autocommit(), "nothing left open");
        assert_eq!(aside_rounds(&conn).unwrap(), [["curated_aside_2_a", "curated_aside_2_b", "curated_aside_2_c"]]);
        let row: i64 = conn.query_row("SELECT id FROM curated_aside_2_a", [], |row| row.get(0)).unwrap();
        assert_eq!(row, 7, "as it was");

        conn.execute_batch("DELETE FROM holds").unwrap();
        drop_aside(&conn);
        assert!(aside_rounds(&conn).unwrap().is_empty(), "tried again");
    }

    /// Tables are let go of only where no page of them is another's or free,
    /// which a page older than the rest of the file makes it, however well
    /// all of them read; nor where that cannot be told.
    #[test]
    fn only_tables_whose_pages_are_their_own_are_let_go_of() {
        const TABLE: &str = "curated_fts_docsize";
        const BESIDE: &str = "curated_fts_data";
        const ROWS: &str = "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 3000) INSERT INTO";
        // What became of the pages it had, a page lost besides, and why not.
        let cases = [
            ("as it was left", None, None, None),
            ("the history's", Some("INSERT INTO events SELECT v, d FROM kept UNION ALL SELECT v + 3000, d FROM kept;"), None, Some("is one of events")),
            ("free", Some(""), None, Some("2nd reference to page")),
            ("free, a table of the tier lost", Some(""), Some(BESIDE), Some("2nd reference to page")),
            ("as it was left, a table of the tier lost", None, Some(BESIDE), None),
            ("as it was left, its own page lost", None, Some(TABLE), Some("does not read")),
            ("as it was left, the history's page lost", None, Some("events"), Some("a page of events does not read")),
        ];
        for (n, (what, since, lost, why)) in cases.into_iter().enumerate() {
            let path = std::env::temp_dir().join(format!("pill-curated-alone-{}-{n}.db", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let conn = Connection::open(&path).unwrap();
            let number = |conn: &Connection, sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
            let size = number(&conn, "PRAGMA page_size") as usize;
            let root = |conn: &Connection, table: &str| (number(conn, &format!("SELECT rootpage FROM sqlite_master WHERE name = '{table}'")) - 1) as usize * size;
            conn.query_row("PRAGMA secure_delete = OFF", [], |_| Ok(())).unwrap();
            conn.execute_batch(&format!(
                "CREATE TABLE spare (v); CREATE TABLE events (v INTEGER PRIMARY KEY, d); CREATE TABLE {TABLE} (v INTEGER PRIMARY KEY, d); CREATE TABLE {BESIDE} (v INTEGER PRIMARY KEY, d); \
                 {ROWS} {TABLE} SELECT v, printf('%.200c', 'a') FROM n; {ROWS} {BESIDE} SELECT v, printf('%.200c', 'b') FROM n;"
            ))
            .unwrap();
            if since.is_none() {
                conn.execute_batch(&format!("{ROWS} events SELECT v, printf('%.200c', 'e') FROM n;")).unwrap();
            }
            let old = std::fs::read(&path).unwrap()[root(&conn, TABLE)..][..size].to_vec();
            if let Some(since) = since {
                // Written again in as many new pages, which are nobody's once
                // the old one is back: they make up for those counted twice.
                conn.execute_batch(&format!(
                    "BEGIN; CREATE TABLE held (v INTEGER PRIMARY KEY, d); DELETE FROM {TABLE}; {ROWS} held SELECT v, printf('%.200c', 'h') FROM n; \
                     {ROWS} {TABLE} SELECT v, printf('%.200c', 'a') FROM n; COMMIT;"
                ))
                .unwrap();
                // The first page let go of lists the others, so it reads as
                // none of a table: not one of those the old page names.
                conn.execute_batch(&format!("CREATE TEMP TABLE kept AS SELECT * FROM held; DROP TABLE spare; DROP TABLE held; {since}")).unwrap();
            }
            let (at, lost) = (root(&conn, TABLE), lost.map(|table| root(&conn, table)));
            drop(conn);
            let mut bytes = std::fs::read(&path).unwrap();
            if since.is_some() {
                assert_ne!(bytes[at..at + size], old, "{what}: the premise");
                bytes[at..at + size].copy_from_slice(&old);
            }
            if let Some(lost) = lost {
                bytes[lost..lost + size].fill(0);
            }
            std::fs::write(&path, bytes).unwrap();

            let conn = Connection::open(&path).unwrap();
            if since.is_some() && lost.is_none() {
                let counted = number(&conn, "SELECT count(DISTINCT pageno) FROM dbstat") + number(&conn, "PRAGMA freelist_count");
                assert!(counted <= number(&conn, "PRAGMA page_count"), "{what}: the premise, how many there are says nothing");
            }
            match (theirs_alone(&conn, &[TABLE]), why) {
                (Ok(()), None) => {}
                (Err(err), Some(why)) => {
                    assert!(damaged(&err), "{what}: {err}");
                    assert!(err.to_string().contains(why), "{what}: {err}");
                }
                (done, _) => panic!("{what}: {done:?}"),
            }
            theirs_alone(&conn, &["curated_doc"]).unwrap_or_else(|err| panic!("{what}: nothing to prove of one not there: {err}"));
            drop(conn);
            let _ = std::fs::remove_file(&path);
        }
    }

    thread_local! {
        /// How often the whole file was checked, by this test's thread.
        pub(super) static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// The pages of `path` that are free, as the file itself lists them: what
    /// SQLite tells nobody. None where the list does not read.
    fn free_pages(path: &std::path::Path) -> Option<HashSet<i64>> {
        let bytes = std::fs::read(path).unwrap();
        let number = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let size = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
        let (mut free, mut trunk) = (HashSet::new(), number(32));
        while trunk != 0 {
            let at = (trunk - 1) * size;
            if at >= bytes.len() || number(at + 4) > size / 4 - 2 || !free.insert(trunk as i64) {
                return None;
            }
            free.extend((0..number(at + 4)).map(|n| number(at + 8 + n * 4) as i64));
            trunk = number(at);
        }
        Some(free)
    }

    fn pages_of(conn: &Connection, table: &str) -> HashSet<i64> {
        conn.prepare("SELECT pageno FROM dbstat WHERE name = ?1").unwrap().query_map([table], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn scratch_record(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("pill-curated-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// A page the index shares with a table set aside is let go of only where
    /// it is not free as well: one free under a page both name is told of once
    /// alone, as one that is not free is.
    #[test]
    fn a_page_named_by_a_table_set_aside_too_is_let_go_of_only_where_it_is_not_free() {
        const TABLE: &str = "curated_fts_docsize";
        const ASIDE_TABLE: &str = "curated_aside_1_curated_fts_docsize";
        for free in [false, true] {
            let path = scratch_record(&format!("under-both-{free}"));
            let conn = Connection::open(&path).unwrap();
            conn.query_row("PRAGMA secure_delete = OFF", [], |_| Ok(())).unwrap();
            // Pages small enough that there are some between the first and
            // those with the rows. What was `gone` had the first of the same
            // rows, in pages of its own.
            const ROWS: &str = "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v <";
            conn.execute_batch(&format!(
                "PRAGMA page_size = 512; CREATE TABLE events (v INTEGER PRIMARY KEY, d); CREATE TABLE {TABLE} (v INTEGER PRIMARY KEY, d); CREATE TABLE {ASIDE_TABLE} (v INTEGER PRIMARY KEY, d); \
                 CREATE TABLE spare (v); CREATE TABLE gone (v INTEGER PRIMARY KEY, d); INSERT INTO {ASIDE_TABLE} VALUES (1, 'x'); INSERT INTO events VALUES (1, 'e'); \
                 {ROWS} 2000) INSERT INTO {TABLE} SELECT v, printf('%.100c', 'a') FROM n; {ROWS} 100) INSERT INTO gone SELECT v, printf('%.100c', 'a') FROM n;"
            ))
            .unwrap();
            let at = |page: i64| (page - 1) as usize * 512;
            let page_at = |table: &str, path: &str| -> i64 { conn.query_row("SELECT pageno FROM dbstat WHERE name = ?1 AND path = ?2", [table, path], |row| row.get(0)).unwrap() };
            let (between, under, of_gone) = (page_at(TABLE, "/000/"), page_at(TABLE, "/000/001/"), page_at("gone", "/001/"));
            // The first page let go of lists the others, so it reads as none
            // of a table: not one of those with the rows.
            conn.execute_batch("DROP TABLE spare; DROP TABLE gone;").unwrap();
            let root = |table: &str| -> i64 { conn.query_row("SELECT rootpage FROM sqlite_master WHERE name = ?1", [table], |row| row.get(0)).unwrap() };
            let (own, other) = (root(TABLE), root(ASIDE_TABLE));
            assert!(pages_of(&conn, TABLE).contains(&between), "the premise, still its own");
            drop(conn);
            let mut bytes = std::fs::read(&path).unwrap();
            if free {
                // The page between names one that is free, with the same rows.
                let cell = at(between) + usize::from(u16::from_be_bytes([bytes[at(between) + 14], bytes[at(between) + 15]]));
                assert_eq!(bytes[cell..cell + 4], (under as u32).to_be_bytes(), "the premise");
                bytes[cell..cell + 4].copy_from_slice(&(of_gone as u32).to_be_bytes());
            }
            bytes.copy_within(at(own)..at(own) + 512, at(other));
            std::fs::write(&path, bytes).unwrap();

            let conn = Connection::open(&path).unwrap();
            let (pages, unowned) = (pages_of(&conn, TABLE), free_pages(&path).unwrap());
            assert_eq!(pages.intersection(&pages_of(&conn, ASIDE_TABLE)).count(), pages.len() - 1, "the premise, all but its first are both's");
            let lost: Vec<i64> = pages.intersection(&unowned).copied().collect();
            assert_eq!(lost.is_empty(), !free, "the premise");
            let said: String = conn.query_row("PRAGMA quick_check(2147483647)", [], |row| row.get(0)).unwrap();
            for page in &lost {
                assert_eq!(said.lines().filter(|line| line.ends_with(&format!("2nd reference to page {page}"))).count(), 1, "the premise, no more than of one that is not free");
            }
            let done = theirs_alone(&conn, &[TABLE]);
            if free {
                let why = done.unwrap_err().to_string();
                assert!(why.contains("may be free"), "{why}");
            } else {
                done.unwrap();
            }
            assert!(theirs_alone(&conn, &[ASIDE_TABLE]).unwrap_err().to_string().contains(&format!("is one of {TABLE}")), "never the one set aside");
            assert!(proven_alone(&conn, &[TABLE], Some("curated_aside_1_"), &mut Checked::default()).is_err(), "nor beside one just set aside");
            // Both set aside, in rounds of their own: neither is let go of,
            // though what they share is no other table's.
            conn.execute_batch(&format!("ALTER TABLE {TABLE} RENAME TO curated_aside_2_curated_fts_docsize")).unwrap();
            for (table, other) in [(ASIDE_TABLE, "curated_aside_2_curated_fts_docsize"), ("curated_aside_2_curated_fts_docsize", ASIDE_TABLE)] {
                let why = theirs_alone(&conn, &[table]).unwrap_err().to_string();
                assert!(why.contains(&format!("is one of {other}")), "{why}");
            }
            drop_aside(&conn);
            assert_eq!(aside_rounds(&conn).unwrap().concat(), [ASIDE_TABLE, "curated_aside_2_curated_fts_docsize"], "both are left");
            assert_eq!(conn.query_row("PRAGMA integrity_check('events')", [], |row| row.get::<_, String>(0)).unwrap(), "ok");
            drop(conn);
            let _ = std::fs::remove_file(&path);
        }
    }

    /// What was come to first is told link by link: nothing under a page come
    /// to twice, or that does not read, or that a row went on in when it was
    /// come to, though a tree names it as well.
    #[test]
    fn a_page_is_come_to_first_only_under_one_that_was_walked() {
        let links = |trees: &[&[(&str, i64)]]| {
            let mut links = PageLinks::default();
            trees.iter().for_each(|tree| tree.iter().for_each(|(path, page)| links.add(path, *page)));
            links.0
        };
        let first = |links: &[PageLink], said: &str| {
            let mut first: Vec<i64> = Told::of(said).map(|told| first_reached(links, &told)).unwrap_or_default().into_iter().collect();
            first.sort_unstable();
            first
        };
        const HEAD: &str = "*** in database main ***";
        let two = links(&[&[("/", 2), ("/000/", 3), ("/000/000+000000", 4), ("/000/000+000001", 5), ("/001/", 6)], &[("/", 7), ("/000/", 3), ("/000/000+000000", 4), ("/000/000+000001", 5), ("/001/", 8)]]);
        assert_eq!(first(&two, "ok"), [2, 3, 4, 5, 6, 7, 8]);
        // By the second alone, or by neither: free, and all under it untold.
        assert_eq!(first(&two, &format!("{HEAD}\nTree 7 page 7 cell 0: 2nd reference to page 3")), [2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(first(&two, &format!("{HEAD}\nTree 2 page 2 cell 0: 2nd reference to page 3\nTree 7 page 7 cell 0: 2nd reference to page 3")), [2, 6, 7, 8]);
        // A row that goes on: what comes after a free page is not looked at.
        assert_eq!(first(&two, &format!("{HEAD}\nTree 2 page 3 cell 0: 2nd reference to page 4\nTree 7 page 7 cell 0: 2nd reference to page 3")), [2, 3, 6, 7, 8]);
        // A tree's first page, one that does not read, and what is not known.
        assert_eq!(first(&two, &format!("{HEAD}\n2nd reference to page 7")), [2, 3, 4, 5, 6]);
        assert_eq!(first(&two, &format!("{HEAD}\nTree 2 page 2: btreeInitPage() returns error code 11\nTree 7 page 7 cell 0: Child page depth differs")), [2, 3, 4, 5, 7, 8]);
        // Of a page nothing names, and of the room on one, as nothing at all.
        for harmless in ["Page 9: never used", "Multiple uses for byte 31 of page 3", "Fragmentation of 0 bytes reported as 9 on page 3"] {
            assert_eq!(first(&two, &format!("{HEAD}\n{harmless}")), [2, 3, 4, 5, 6, 7, 8], "{harmless}");
        }
        for unknown in ["Tree what", "Tree 2 page x: 2nd reference to page 3", "2nd reference to page 3 from page 2", "B-tree 2 page 2 cell 0: 2nd reference to page 3", "Page 3: pointer map referenced", "wrong # of entries in index i", "Freelist: 2nd reference to page 3"] {
            assert_eq!(first(&two, &format!("{HEAD}\nTree 7 page 7 cell 0: 2nd reference to page 3\n{unknown}")), Vec::<i64>::new(), "{unknown}");
        }
        // Page 3 is one a row of the first goes on in, and names 9 in the
        // second, which nothing looked at: it may be free.
        let over = links(&[&[("/", 2), ("/000+000000", 3)], &[("/", 7), ("/000/", 3), ("/000/000/", 9), ("/001/", 8)]]);
        assert_eq!(first(&over, &format!("{HEAD}\nTree 7 page 7 cell 0: 2nd reference to page 3")), [2, 3, 7, 8]);
        assert_eq!(first(&over, &format!("{HEAD}\nTree 2 page 2 cell 0: 2nd reference to page 3")), [2, 3, 7, 8, 9]);
    }

    /// `dbstat` lists nothing under a page whose last link reads as none, and
    /// says nothing of it. A page the index shares with a table set aside is
    /// not let go of where one under such a page is another's, whichever of
    /// them SQLite comes to first: neither where that one names it, nor where
    /// what is between is a page of the table set aside.
    #[test]
    fn a_page_under_one_that_does_not_tell_all_it_names_is_not_let_go_of() {
        const TABLE: &str = "curated_fts_docsize";
        const ASIDE_TABLE: &str = "curated_aside_1_curated_fts_docsize";
        const DOCS: &str = "curated_doc";
        const ROWS: &str = "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 2000) INSERT INTO";
        // Who names it, or what names it, of whom; not telling all; and
        // whether a table set aside names it too.
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Over {
            Nobody,
            Directly(&'static str),
            PastAside(&'static str),
        }
        let path = scratch_record("untold");
        // The index's own other table is walked last where it is made first, and
        // then nothing but the page it names from tells of it.
        for order in [[0, 1, 2, 3], [0, 2, 1, 3], [1, 0, 2, 3], [1, 2, 0, 3], [2, 0, 1, 3], [2, 1, 0, 3], [3, 0, 1, 2], [3, 2, 1, 0], [1, 3, 2, 0], [2, 3, 1, 0]] {
            let _ = std::fs::remove_file(&path);
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA page_size = 512; PRAGMA synchronous = OFF; CREATE TABLE rest (v INTEGER PRIMARY KEY, d); CREATE TABLE spare (v); INSERT INTO spare VALUES (zeroblob(9000));").unwrap();
            // In the order SQLite walks them, or the other way about.
            for table in order.map(|n| ["events", TABLE, ASIDE_TABLE, DOCS][n]) {
                conn.execute_batch(&format!("CREATE TABLE {table} (v INTEGER PRIMARY KEY, d); {ROWS} {table} SELECT v, printf('%.100c', 'a') FROM n;")).unwrap();
            }
            conn.execute_batch("DROP TABLE spare;").unwrap();
            let page_at = |table: &str, path: &str| -> i64 { conn.query_row("SELECT pageno FROM dbstat WHERE name = ?1 AND path = ?2", [table, path], |row| row.get(0)).unwrap() };
            let shared = page_at(TABLE, "/001/001/");
            let between = |table: &str| page_at(table, "/001/");
            let (aside, events, docs, own) = (between(ASIDE_TABLE), between("events"), between(DOCS), page_at(TABLE, "/001/002/"));
            drop(conn);
            let sound = std::fs::read(&path).unwrap();
            let at = |page: i64| (page - 1) as usize * 512;
            // The page the second of what `page` names is.
            let names = |bytes: &mut [u8], page: i64, other: i64| {
                let cell = at(page) + usize::from(u16::from_be_bytes([bytes[at(page) + 14], bytes[at(page) + 15]]));
                bytes[cell..cell + 4].copy_from_slice(&(other as u32).to_be_bytes());
            };
            let cases = [
                (Over::Nobody, false, true, None),
                (Over::Directly("events"), false, false, Some("is one of events")),
                (Over::Directly("events"), false, true, Some("is one of events")),
                (Over::Directly("events"), true, false, Some("a page of events names others that are not told")),
                (Over::Directly("events"), true, true, Some("a page of events names others that are not told")),
                (Over::Directly(DOCS), false, true, Some("is one of curated_doc")),
                (Over::Directly(DOCS), true, false, Some("2nd reference to page")),
                (Over::Directly(DOCS), true, true, None),
                (Over::PastAside("events"), true, true, Some("a page of events names others that are not told")),
                (Over::PastAside(DOCS), false, true, Some("is one of curated_doc")),
                (Over::PastAside(DOCS), true, true, None),
            ];
            for (over, untold, with_aside, why) in cases {
                let what = format!("{order:?}: {over:?}, untold: {untold}, a table set aside: {with_aside}");
                let mut bytes = sound.clone();
                if with_aside {
                    names(&mut bytes, aside, shared);
                }
                let from = match over {
                    Over::Nobody => None,
                    Over::Directly(DOCS) => Some((docs, shared)),
                    Over::Directly(_) => Some((events, shared)),
                    Over::PastAside(DOCS) => Some((docs, aside)),
                    Over::PastAside(_) => Some((events, aside)),
                };
                if let Some((from, to)) = from {
                    names(&mut bytes, from, to);
                    if untold {
                        bytes[at(from) + 8..at(from) + 12].fill(0);
                    }
                }
                std::fs::write(&path, &bytes).unwrap();
                let conn = Connection::open(&path).unwrap();
                assert_eq!(pages_of(&conn, ASIDE_TABLE).contains(&shared), with_aside, "{what}: the premise");
                assert_eq!(pages_of(&conn, "events").contains(&shared), !untold && matches!(over, Over::Directly("events")), "{what}: the premise");
                let done = theirs_alone(&conn, &[TABLE]);
                if over == Over::Nobody {
                    done.unwrap_or_else(|why| panic!("{what}: {why}"));
                    continue;
                }
                let said = done.expect_err(&what).to_string();
                match why {
                    Some(why) => assert!(said.contains(why), "{what}: {said}"),
                    // By which it was come to first is SQLite's to say.
                    None => assert!([", of another table", "may be free", "may be another's"].iter().any(|why| said.contains(why)), "{what}: {said}"),
                }
                // What of the history can be read is as it was, however much
                // is written after.
                let read = || (1..=2000).filter_map(|v| conn.query_row("SELECT d FROM events WHERE v = ?1", [v], |row| row.get::<_, String>(0)).ok()).collect::<Vec<_>>();
                let was = read();
                drop_aside(&conn);
                conn.execute_batch(&format!("{ROWS} rest SELECT v, printf('%.100c', 'r') FROM n;")).unwrap();
                assert!(!was.is_empty() && read() == was, "{what}: the history is as it was");
            }

            // The page between is free by now: nobody goes on from it, and it
            // says nothing against what it names.
            let mut bytes = sound.clone();
            names(&mut bytes, aside, shared);
            list_free(&mut bytes, aside);
            std::fs::write(&path, &bytes).unwrap();
            let conn = Connection::open(&path).unwrap();
            assert!(pages_of(&conn, ASIDE_TABLE).contains(&shared) && free_pages(&path).unwrap().contains(&aside), "{order:?}: the premise");
            theirs_alone(&conn, &[TABLE]).unwrap_or_else(|why| panic!("{order:?}: the page between is free: {why}"));
            drop(conn);

            // A page of its own with room on it that is not accounted for.
            let mut bytes = sound.clone();
            names(&mut bytes, aside, shared);
            bytes[at(own) + 7] += 1;
            std::fs::write(&path, &bytes).unwrap();
            let conn = Connection::open(&path).unwrap();
            let said = theirs_alone(&conn, &[TABLE]).expect_err("not sound").to_string();
            assert!(said.contains("is not sound: Fragmentation of"), "{order:?}: {said}");
        }
        let _ = std::fs::remove_file(&path);
    }

    /// Puts `page` of a file of 512-byte pages on its list of free ones too.
    fn list_free(bytes: &mut [u8], page: i64) {
        let number = |bytes: &[u8], at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        // The first page of the list names the others: how many, then each.
        let list = (number(bytes, 32) as usize - 1) * 512;
        let (many, all) = (number(bytes, list + 4), number(bytes, 36));
        assert!(all > 0 && many < 100, "the premise, there is a list with room on it");
        for (at, number) in [(list + 8 + many as usize * 4, page as u32), (list + 4, many + 1), (36, all + 1)] {
            bytes[at..at + 4].copy_from_slice(&number.to_be_bytes());
        }
    }

    /// So it is where a row of the table set aside goes on in the page it
    /// shares with the index: another table that joins the row at a page
    /// before that one names it as well, whichever of them SQLite comes to
    /// first. One of those pages being free by now says nothing against it.
    #[test]
    fn a_page_a_row_set_aside_goes_on_in_is_not_let_go_of_where_another_joins_the_row() {
        const TABLE: &str = "curated_fts_docsize";
        const ASIDE_TABLE: &str = "curated_aside_1_curated_fts_docsize";
        const DOCS: &str = "curated_doc";
        let path = scratch_record("joined");
        for order in [[TABLE, ASIDE_TABLE, DOCS], [TABLE, DOCS, ASIDE_TABLE], [ASIDE_TABLE, TABLE, DOCS], [ASIDE_TABLE, DOCS, TABLE], [DOCS, TABLE, ASIDE_TABLE], [DOCS, ASIDE_TABLE, TABLE]] {
            let _ = std::fs::remove_file(&path);
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("PRAGMA page_size = 512; PRAGMA synchronous = OFF; CREATE TABLE events (v INTEGER PRIMARY KEY, d); CREATE TABLE spare (v); INSERT INTO spare VALUES (zeroblob(9000));").unwrap();
            // Each row goes on in three pages.
            for table in order {
                conn.execute_batch(&format!("CREATE TABLE {table} (v INTEGER PRIMARY KEY, d); WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 30) INSERT INTO {table} SELECT v, printf('%.1800c', 'a') FROM n;")).unwrap();
            }
            conn.execute_batch("DROP TABLE spare;").unwrap();
            let page_at = |table: &str, path: &str| -> i64 { conn.query_row("SELECT pageno FROM dbstat WHERE name = ?1 AND path = ?2", [table, path], |row| row.get(0)).unwrap() };
            let row = |table: &str| [0, 1, 2].map(|n| page_at(table, &format!("/001/000+{n:06x}")));
            let ([.., shared], [first, second, _], [joins, ..]) = (row(TABLE), row(ASIDE_TABLE), row(DOCS));
            let (leaf, docs) = (page_at(ASIDE_TABLE, "/001/"), page_at(DOCS, "/"));
            drop(conn);
            let sound = std::fs::read(&path).unwrap();
            let at = |page: i64| (page - 1) as usize * 512;
            // Where another joins the row, and what is free; none: let go of.
            let cases = [
                (None, None, false),
                (None, Some(first), false),
                (None, Some(second), false),
                (None, Some(leaf), false),
                (None, Some(shared), true),
                (Some(second), None, true),
                (Some(first), None, true),
                (Some(leaf), None, true),
                (Some(shared), None, true),
                (Some(second), Some(first), true),
                (Some(first), Some(leaf), true),
            ];
            for (joined, free, refused) in cases {
                let what = format!("{order:?}: joined at {joined:?}, free: {free:?} (the row: {leaf}, {first}, {second}, {shared})");
                let mut bytes = sound.clone();
                bytes[at(second)..at(second) + 4].copy_from_slice(&(shared as u32).to_be_bytes());
                if let Some(joined) = joined {
                    // Told by nobody but SQLite's own check.
                    bytes[at(docs) + 8..at(docs) + 12].fill(0);
                    if joined == leaf {
                        let cell = at(docs) + usize::from(u16::from_be_bytes([bytes[at(docs) + 14], bytes[at(docs) + 15]]));
                        bytes[cell..cell + 4].copy_from_slice(&(leaf as u32).to_be_bytes());
                    } else {
                        bytes[at(joins)..at(joins) + 4].copy_from_slice(&(joined as u32).to_be_bytes());
                    }
                }
                if let Some(free) = free {
                    list_free(&mut bytes, free);
                }
                std::fs::write(&path, &bytes).unwrap();
                let conn = Connection::open(&path).unwrap();
                assert!(pages_of(&conn, TABLE).contains(&shared) && pages_of(&conn, ASIDE_TABLE).contains(&shared), "{what}: the premise");
                assert_eq!(pages_of(&conn, DOCS).len() == 1, joined.is_some(), "{what}: the premise");
                match theirs_alone(&conn, &[TABLE]) {
                    Ok(()) => assert!(!refused, "{what}: let go of"),
                    Err(why) => assert!(refused && [", of another table", "may be free", "may be another's"].iter().any(|said| why.to_string().contains(said)), "{what}: {why}"),
                }
            }
        }
        let _ = std::fs::remove_file(&path);
    }

    /// What stopped a look at the record for the moment is said as that, never
    /// as damage; and an older copy is asked for only where something besides
    /// the index may be damaged.
    #[test]
    fn a_record_is_said_to_need_an_older_copy_only_where_it_may() {
        let failed = |code| rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        let corrupt = failed(rusqlite::ffi::SQLITE_CORRUPT);
        let whole = || Ok(None);
        let not = || Ok(Some("events: short of a row".to_owned()));
        let unasked = || -> rusqlite::Result<Option<String>> { panic!("not asked") };
        assert_eq!(not_copied(&corrupt, whole(), Some(&unasked), &unasked), Ok(()));
        for code in [rusqlite::ffi::SQLITE_BUSY, rusqlite::ffi::SQLITE_LOCKED, rusqlite::ffi::SQLITE_IOERR, rusqlite::ffi::SQLITE_FULL, rusqlite::ffi::SQLITE_NOMEM] {
            let said = || Err(NotCopied::Said(failed(code).to_string()));
            assert_eq!(not_copied(&corrupt, Err(failed(code)), Some(&unasked), &unasked), said());
            assert_eq!(not_copied(&corrupt, not(), Some(&|| Err(failed(code))), &unasked), said());
            assert_eq!(not_copied(&corrupt, not(), Some(&not), &|| Err(failed(code))), said());
        }
        let does_not_read = || Err(failed(rusqlite::ffi::SQLITE_CORRUPT));
        for but_the_index in [None, Some(&not as Look<'_>), Some(&does_not_read)] {
            for looked in [not(), does_not_read()] {
                for but_the_tier in [&not as Look<'_>, &does_not_read] {
                    let looked = looked.as_ref().map(Clone::clone).map_err(|_| failed(rusqlite::ffi::SQLITE_CORRUPT));
                    let Err(NotCopied::Said(why)) = not_copied(&corrupt, looked, but_the_index, but_the_tier) else { panic!("something else may be damaged") };
                    assert!(why.contains("put back a copy") && !why.contains("start the hub"), "{why}");
                }
                assert!(matches!(not_copied(&corrupt, looked, but_the_index, &whole), Err(NotCopied::ForTheState(_))), "all else is whole");
            }
        }
        assert_eq!(not_copied(&corrupt, not(), Some(&whole), &unasked), Err(NotCopied::ForTheIndex("events: short of a row".into())));
        for reads in [true, false] {
            let why = for_the_state(&corrupt, "curated_state: short of a row", reads);
            assert!(why.contains("curated_state: short of a row") && why.contains("Only as a last resort put back an older copy") && why.contains("start the hub on this record again") != reads, "{why}");
        }
        for noted in [true, false] {
            let why = for_the_index(&corrupt, "curated_doc: short of a row", noted);
            assert!(why.contains("curated_doc: short of a row") && !why.contains("put back") && why.contains("start the hub on this record again") == noted, "{why}");
        }
    }

    /// A copy that fails once SQLite has begun it leaves nothing of itself.
    #[test]
    fn a_copy_that_was_begun_and_fails_leaves_nothing() {
        let (path, to) = (scratch_record("begun"), scratch_record("begun-copy"));
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE events (v INTEGER PRIMARY KEY); CREATE TABLE curated_aside_1_curated_doc (v INTEGER PRIMARY KEY);").unwrap();
        let corrupt = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT), None);
        copy_past_damage(&conn, &to, &corrupt).unwrap();
        assert!(to.exists(), "the premise");
        // SQLite cannot make its journal where a folder has the name.
        let journal = std::path::PathBuf::from(format!("{}-journal", to.display()));
        let _ = std::fs::remove_dir(&journal);
        std::fs::create_dir(&journal).unwrap();
        copy_past_damage(&conn, &to, &corrupt).unwrap_err();
        assert!(!to.exists());
        std::fs::remove_dir(&journal).unwrap();
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }

    /// Records with rows written and taken out at random, then pages of the
    /// index and of a table set aside put back as they were at some time
    /// before, or lost. Chance alone seldom has both name one page, so in two
    /// of three the index is given those the other had, and in one of these
    /// lets go of them again. Whatever is proven is so by the file's own list
    /// of free pages, and once it is dropped the history is whole however much
    /// is written after, and what was set aside is not let go of in turn.
    #[test]
    fn nothing_proven_alone_is_free_or_anothers_whatever_old_pages_come_back() {
        const TABLE: &str = "curated_fts_docsize";
        const ASIDE_TABLE: &str = "curated_aside_1_curated_fts_docsize";
        let seeds: u64 = std::env::var("PILL_TEST_SEEDS").ok().and_then(|n| n.parse().ok()).unwrap_or(300);
        let (mut past_both, mut refused_free, mut refused, mut harmed) = (0, 0, 0, 0);
        let path = scratch_record("seeds");
        for seed in 0..seeds {
            let mut state = (seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut pick = |most: u64| -> u64 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state % most
            };
            let _ = std::fs::remove_file(&path);
            let conn = Connection::open(&path).unwrap();
            conn.query_row("PRAGMA secure_delete = OFF", [], |_| Ok(())).unwrap();
            // All there will be, `rest` and `spare` too: a table made later may
            // have SQLite's own list of them go on in a page let go of, and an
            // old page put back there leaves a file nothing can be read of.
            conn.execute_batch(&format!("PRAGMA page_size = 512; PRAGMA synchronous = OFF; CREATE TABLE events (v INTEGER PRIMARY KEY, d); CREATE TABLE {ASIDE_TABLE} (v INTEGER PRIMARY KEY, d); CREATE TABLE {TABLE} (v INTEGER PRIMARY KEY, d); CREATE TABLE rest (v INTEGER PRIMARY KEY, d); CREATE TABLE spare (v);")).unwrap();
            let mut before = Vec::new();
            for _ in 0..6 + pick(8) {
                let table = [TABLE, TABLE, ASIDE_TABLE, ASIDE_TABLE, "events"][pick(5) as usize];
                let (from, many) = (pick(600), 1 + pick(500));
                // The history is only ever added to. Some rows go on in
                // pages of their own.
                let long = if pick(4) == 0 { 1300 } else { 90 };
                conn.execute_batch(&if table == "events" {
                    format!("WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < {}) INSERT INTO events (d) SELECT printf('%.90c', 'e') || v FROM n;", 1 + many / 3)
                } else if pick(2) == 0 {
                    format!("DELETE FROM {table} WHERE v BETWEEN {from} AND {};", from + many)
                } else {
                    format!("WITH RECURSIVE n(v) AS (SELECT {from} UNION ALL SELECT v + 1 FROM n WHERE v < {}) INSERT OR REPLACE INTO {table} SELECT v, printf('%.{long}c', 'a') FROM n;", from + many / if long > 90 { 10 } else { 1 })
                })
                .unwrap();
                let pages = |table| pages_of(&conn, table).into_iter().collect::<Vec<_>>();
                before.push((std::fs::read(&path).unwrap(), pages(TABLE), pages(ASIDE_TABLE)));
            }
            // The first pages that name what was let go of, to be put back.
            let mut firsts: Vec<(i64, Vec<u8>)> = Vec::new();
            let course = pick(3);
            if course > 0 {
                let mut keep = |table: &str| {
                    let root: i64 = conn.query_row("SELECT rootpage FROM sqlite_master WHERE name = ?1", [table], |row| row.get(0)).unwrap();
                    firsts.push((root, std::fs::read(&path).unwrap()[(root - 1) as usize * 512..][..512].to_vec()));
                };
                let fill = |table: &str, most: u64| conn.execute_batch(&format!("WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < {most}) INSERT OR REPLACE INTO {table} SELECT v, printf('%.90c', 'a') FROM n;")).unwrap();
                fill(ASIDE_TABLE, 100 + pick(300));
                keep(ASIDE_TABLE);
                conn.execute_batch(&format!("DELETE FROM {ASIDE_TABLE};")).unwrap();
                // All of its rows, or the last of them: those that stay are
                // moved about, which alone refuses most of what names them as
                // they were.
                let whole = course == 2 && pick(2) == 0;
                let most = if whole { 200 + pick(250) } else { 700 + pick(400) };
                fill(TABLE, most);
                if course == 2 {
                    keep(TABLE);
                    // The first page let go of lists the others, as many as
                    // it has room for, so it reads as none of a table, which
                    // alone would refuse it: that is `spare`'s, once none is
                    // free.
                    while conn.query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0)).unwrap() > 0 {
                        conn.execute_batch("INSERT INTO rest (d) VALUES (printf('%.400c', 'r'));").unwrap();
                    }
                    let gone = if whole { String::new() } else { format!(" WHERE v > {}", most - 300 - pick(200)) };
                    conn.execute_batch(&format!("DROP TABLE spare; DELETE FROM {TABLE}{gone};")).unwrap();
                }
            }
            drop(conn);
            let mut bytes = std::fs::read(&path).unwrap();
            for (root, was) in &firsts {
                bytes[(root - 1) as usize * 512..][..512].copy_from_slice(was);
            }
            let others = if course == 0 { 1 + pick(3) } else { pick(2) };
            for _ in 0..others {
                let (was, own, other) = &before[pick(before.len() as u64) as usize];
                let of = if pick(3) == 0 { own } else { other };
                let mut of = of.clone();
                of.sort_unstable();
                // The first of a table more often than any other.
                let page = if pick(2) == 0 { of[0] } else { of[pick(of.len() as u64) as usize] };
                let at = (page - 1) as usize * 512;
                bytes[at..at + 512].copy_from_slice(&was[at..at + 512]);
            }
            if pick(3) == 0 {
                let other = &before.last().unwrap().2;
                let at = (other[pick(other.len() as u64) as usize] - 1) as usize * 512;
                bytes[at..at + 512].fill(0);
            }
            std::fs::write(&path, &bytes).unwrap();

            let conn = Connection::open(&path).unwrap();
            conn.query_row("PRAGMA secure_delete = OFF", [], |_| Ok(())).unwrap();
            let listed = |table: &str| -> Option<HashSet<i64>> { conn.prepare("SELECT pageno FROM dbstat WHERE name = ?1").unwrap().query_map([table], |row| row.get(0)).unwrap().collect::<Result<_, _>>().ok() };
            let (own, other, free) = (listed(TABLE), listed(ASIDE_TABLE), free_pages(&path));
            let both = own.as_ref().zip(other.as_ref()).is_some_and(|(own, other)| !own.is_disjoint(other));
            if let Err(why) = theirs_alone(&conn, &[TABLE]) {
                refused += 1;
                // By that proof alone: all that is looked at before it held.
                refused_free += usize::from(why.to_string().contains("may be free") && both && own.zip(free).is_some_and(|(own, free)| !own.is_disjoint(&free)));
                continue;
            }
            let free = free.unwrap_or_else(|| panic!("seed {seed}: nothing is proven where the list of free pages does not read"));
            past_both += usize::from(both);
            let own = own.unwrap();
            assert!(own.is_disjoint(&free), "seed {seed}: none is free");
            // An old page may have come back over one of the history's too: what
            // is left of it is then to be as it was, whatever reads of it.
            let history = || conn.prepare("SELECT v || d FROM events ORDER BY v").unwrap().query_map([], |row| row.get(0)).unwrap().map(|row| row.map_err(|err| err.to_string())).collect::<Vec<Result<String, String>>>();
            let checked = || -> String { conn.query_row("PRAGMA integrity_check('events')", [], |row| row.get(0)).unwrap() };
            let (was, said) = (history(), checked());
            assert!(listed("events").map_or(said != "ok", |events| own.is_disjoint(&events)), "seed {seed}: none is the history's");
            conn.execute_batch(&format!("DROP TABLE {TABLE};")).unwrap_or_else(|err| panic!("seed {seed}: {err}"));
            assert!(history() == was && checked() == said, "seed {seed}: the history is as it was");
            if said != "ok" {
                harmed += 1;
                continue;
            }
            conn.execute_batch("WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 1500) INSERT INTO events (d) SELECT printf('%.90c', 'f') || v FROM n;").unwrap_or_else(|err| panic!("seed {seed}: {err}"));
            let now = history();
            assert!(now.starts_with(&was) && now.len() == was.len() + 1500 && now.iter().all(Result::is_ok), "seed {seed}: all of it is kept");
            assert_eq!(checked(), "ok", "seed {seed}");
            if both {
                assert!(theirs_alone(&conn, &[ASIDE_TABLE]).is_err(), "seed {seed}: its pages are the history's by now, or free");
            }
        }
        let _ = std::fs::remove_file(&path);
        println!("{seeds} seeds: {past_both} let go of past a table set aside, {refused} refused, {refused_free} of them only since a page both name is free, {harmed} with a history harmed already");
        assert!(past_both as u64 > seeds / 20 && refused_free as u64 > seeds / 60, "the premise: {past_both} past both, {refused_free} refused only for a free page, {refused} in all");
    }

    /// The whole file is checked once for as many rounds as are left, and
    /// again only after one is let go of.
    #[test]
    fn rounds_that_are_left_are_told_by_one_check_of_the_file() {
        let conn = Connection::open_in_memory().unwrap();
        // Held to by another table, which SQLite refuses to drop.
        conn.execute_batch("PRAGMA foreign_keys = ON; CREATE TABLE holds (id INTEGER REFERENCES curated_aside_3_a (id));").unwrap();
        conn.execute_batch(&(1..=5).map(|n| format!("CREATE TABLE curated_aside_{n}_a (id INTEGER PRIMARY KEY);")).collect::<String>()).unwrap();
        conn.execute_batch("INSERT INTO curated_aside_3_a VALUES (1); INSERT INTO holds VALUES (1);").unwrap();
        let checks = |conn: &Connection| {
            let before = CHECKS.with(std::cell::Cell::get);
            drop_aside(conn);
            CHECKS.with(std::cell::Cell::get) - before
        };
        assert_eq!(checks(&conn), 5, "each may have changed it");
        assert_eq!(aside_rounds(&conn).unwrap(), [["curated_aside_3_a"]]);

        // Rounds whose pages are free ones, so none is let go of.
        let path = scratch_record("rounds");
        let conn = Connection::open(&path).unwrap();
        conn.query_row("PRAGMA secure_delete = OFF", [], |_| Ok(())).unwrap();
        const ROWS: &str = "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 200) INSERT INTO";
        conn.execute_batch(&(1..=4).map(|n| format!("CREATE TABLE curated_aside_{n}_a (id INTEGER PRIMARY KEY, d); {ROWS} curated_aside_{n}_a SELECT v, printf('%.200c', 'a') FROM n;")).collect::<String>()).unwrap();
        let was = std::fs::read(&path).unwrap();
        let roots: Vec<usize> = (1..=4).map(|n| conn.query_row(&format!("SELECT rootpage FROM sqlite_master WHERE name = 'curated_aside_{n}_a'"), [], |row| row.get::<_, i64>(0)).unwrap() as usize).collect();
        conn.execute_batch("CREATE TABLE kept (id); DELETE FROM curated_aside_1_a; DELETE FROM curated_aside_2_a; DELETE FROM curated_aside_4_a;").unwrap();
        drop(conn);
        let mut bytes = std::fs::read(&path).unwrap();
        for n in [0, 1, 3] {
            let at = (roots[n] - 1) * 4096;
            bytes[at..at + 4096].copy_from_slice(&was[at..at + 4096]);
        }
        std::fs::write(&path, bytes).unwrap();
        let conn = Connection::open(&path).unwrap();
        assert_eq!(checks(&conn), 2, "once for the first three, and once after the third is let go of");
        assert_eq!(aside_rounds(&conn).unwrap().concat(), ["curated_aside_1_a", "curated_aside_2_a", "curated_aside_4_a"]);
        assert_eq!(checks(&conn), 1);

        // Another connection's writes are seen between them.
        let mut checked = Checked::default();
        assert_eq!(checked.said(&conn).unwrap().lines().filter(|line| line.contains("never used")).count(), 0);
        let before = CHECKS.with(std::cell::Cell::get);
        checked.said(&conn).unwrap();
        assert_eq!(CHECKS.with(std::cell::Cell::get), before);
        Connection::open(&path).unwrap().execute_batch("INSERT INTO kept VALUES (1)").unwrap();
        checked.said(&conn).unwrap();
        assert_eq!(CHECKS.with(std::cell::Cell::get), before + 1);
        drop(conn);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_tier_counts_its_documents() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CURATED).unwrap();
        assert_eq!(doc_count(&conn).unwrap(), 0);
        for n in 0..3 {
            conn.execute(
                "INSERT INTO curated_doc (doc_id, kind, row_id, audience, at, title) VALUES (?1, 'rule', ?2, 'workspace', 0, 'A rule')",
                params![format!("rule:rul_{n}"), format!("rul_{n}")],
            )
            .unwrap();
        }
        assert_eq!(doc_count(&conn).unwrap(), 3);
    }

    /// A pass over every row reads each project's row once, however many
    /// documents are that project's: a hub's start checks them all, and a
    /// long-lived project's row is large.
    #[test]
    fn a_pass_reads_each_projects_row_once() {
        const POSTS: usize = 40;
        let conn = &Connection::open_in_memory().unwrap();
        crate::schema::create(conn).unwrap();
        let projects = ["prj_01M9KZ0000000000000000000P", "prj_01M9KZ0000000000000000000Q"];
        for n in 0..POSTS {
            let (id, project) = (format!("bpo_01MA{n:022}"), projects[n % 2]);
            let post = serde_json::json!({
                "id": id, "seq": n, "channel": "bch_01M97JDN156SG6Y6BCW7BDJDYG", "project": project, "path": "dev/hub",
                "by": { "kind": "hub" }, "body": format!("Plover tally {n}"), "at": 1, "rev": 1, "created_rev": 1,
            });
            conn.execute("INSERT INTO r_board_post (id, rev, created_rev, gone, body, project) VALUES (?1, 1, 1, 0, ?2, ?3)", params![id, post.to_string(), project]).unwrap();
        }
        let reads = |conn: &Connection| conn.prepare_cached(&crate::schema::sql(RowKind::Project).get).unwrap().reset_status(rusqlite::StatementStatus::Run);
        reads(conn);
        // Written, then only checked.
        for pass in ["filled", "checked"] {
            reconcile(conn).unwrap();
            assert_eq!(doc_count(conn).unwrap(), POSTS as u64, "{pass}");
            assert_eq!(reads(conn), projects.len() as i32, "{pass}: one read a project, not one a document");
        }
    }

    /// What a row of each kind is indexed as, word for word, at the version
    /// that says so: a record's documents are only made again from its rows
    /// where that moves. Where this fails, a change reads the rows
    /// otherwise: raise [`DERIVATION_VERSION`] (or, where what is redacted
    /// changed, [`crate::redact::RULES_VERSION`]) with it, then put here
    /// what it makes now.
    #[test]
    fn what_a_row_is_indexed_as_changes_only_with_its_version() {
        const MADE_AT: (u32, u32) = (2, 3);
        const MADE: &[&str] = &[
            "rule|project|-|-|Count at dawn|at=5|by=-||Count at dawn. Never at dusk.|",
            "role|workspace|-|-|Ruff counter|at=9|by=-||Hand every tally here.|",
            "ask|member|-|-|Which hide?|at=7|by=owner|Which hide, north or south?|About the hide.\\nWhich hide, north or south?: “The north one” (answered by the owner)\\nNote with the answer: Mind the gate|hide.pick, hide.paint",
            "wiki|project|-|plover/roost|Plover roost|at=6|by=-|Plover\\nCounting|# Plover\\n## Counting\\npassword: [redacted], key [redacted token], card ****1111\\nlogin: root / [redacted]|plover/roost The roost count",
            "outcome|project|-|-|Survey published|at=4|by=-||Every hide counted.|outcome open",
            "board|project|-|surveys/plover|Moved to Thursday|at=3|by=-|surveys/plover|Moved to Thursday\\nBring a scope.|kind=note",
            "decision|project|decision:dec_01M9KZ0000000000000000000B|-|Hide|at=2|by=agent||Count from the north hide (decided by an agent)\\nWhy: The wind\\nSuperseded by dec_01M9KZ0000000000000000000B|decision superseded agent",
            "assistant_note|owner|-|trusted_circle|Walk Sunday|at=1|by=ctc_01M9KZ0000000000000000000C||Walk at the hide.|assistant note trusted circle active",
        ];
        let project = "prj_01M9KZ0000000000000000000P";
        let member = "mem_01M9KZ0000000000000000000M";
        let revs = |mut row: serde_json::Value| {
            row["rev"] = 1.into();
            row["created_rev"] = 1.into();
            row.to_string()
        };
        let rows = [
            (RowKind::Rule, revs(serde_json::json!({ "id": "rul_01M9KZ0000000000000000000A", "scope": { "kind": "project", "project": project }, "text": "Count at dawn. Never at dusk.", "origin": { "member": member, "words": "x", "at": 5 }, "state": "active", "kind": { "kind": "way" } }))),
            (RowKind::Role, revs(serde_json::json!({ "id": "rol_01M9KZ0000000000000000000A", "scope": { "kind": "workspace" }, "name": "Ruff counter", "text": "Hand every tally here." }))),
            (RowKind::Ask, revs(serde_json::json!({
                "id": "ask_01M9KZ0000000000000000000A", "title": "Which hide?", "state": "answered", "gate": "hide.pick", "gates": ["hide.pick", "hide.paint"], "raised": { "by": { "kind": "hub" }, "at": 1 }, "brief": { "context": "About the hide." },
                "parts": [{ "id": "p1", "spec": { "kind": "text", "question": "Which hide, north or south?" }, "answer": { "value": { "kind": "text", "text": "The north one" }, "note": "Mind the gate", "by": member, "at": 7, "through": "web" } }],
            }))),
            (RowKind::WikiPage, revs(serde_json::json!({
                "id": "wk_01M9KZ0000000000000000000A", "project": project, "slug": "plover/roost", "title": "Plover roost", "summary": "The roost count", "version": 1, "created_at": 1, "updated_at": 6, "verified_at": 1, "updated_by": { "kind": "hub" },
                "body": "# Plover\n## Counting\npassword: hunter22, key sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv, card 4111 1111 1111 1111\nlogin: root / Kestrel77!",
            }))),
            (RowKind::Outcome, revs(serde_json::json!({ "id": "out_01M9KZ0000000000000000000A", "project": project, "title": "Survey published", "rank": "000001", "state": "open", "statement": { "text": "Every hide counted.", "by": { "kind": "hub" }, "at": 4 } }))),
            (RowKind::BoardPost, revs(serde_json::json!({ "id": "bpo_01M9KZ0000000000000000000A", "seq": 1, "channel": "bch_01M97JDN156SG6Y6BCW7BDJDYG", "project": project, "path": "surveys/plover", "by": { "kind": "hub" }, "body": "Moved to Thursday\nBring a scope.", "labels": { "kind": "note" }, "at": 3 }))),
            (RowKind::Decision, revs(serde_json::json!({ "id": "dec_01M9KZ0000000000000000000A", "project": project, "title": "Hide", "statement": "Count from the north hide", "rationale": "The wind", "status": "superseded", "superseded_by": "dec_01M9KZ0000000000000000000B", "decided_by": "agent", "at": 2, "updated_at": 2 }))),
            (RowKind::AssistantNote, revs(serde_json::json!({ "id": "ano_01M9KZ0000000000000000000A", "scope": "trusted_circle", "author_contact_id": "ctc_01M9KZ0000000000000000000C", "title": "Walk Sunday", "body": "Walk at the hide.", "status": "active", "at": 1, "updated_at": 1 }))),
        ];
        let conn = &Connection::open_in_memory().unwrap();
        crate::schema::create(conn).unwrap();
        let mut made = Vec::new();
        for (kind, body) in &rows {
            let name = kind_of(*kind).unwrap();
            assert!(doc_of(&mut Around::new(conn), *kind, body).unwrap().is_some(), "the {name} reads, and is indexed: {body}");
            on_put(conn, *kind, name, body, 9).unwrap();
            let line: String = conn
                .query_row(
                    "SELECT concat_ws('|', d.kind, d.audience, COALESCE(d.superseded_by, '-'), COALESCE(d.path, '-'), d.title, 'at=' || d.at, 'by=' || COALESCE(d.answered_by, '-'), f.heading, f.body, f.alias) \
                     FROM curated_doc d JOIN curated_fts f ON f.rowid = d.fts WHERE d.doc_id = ?1",
                    [format!("{name}:{name}")],
                    |row| row.get(0),
                )
                .unwrap();
            made.push(line.replace('\n', "\\n"));
        }
        assert_eq!(rows.iter().map(|(kind, _)| kind_of(*kind).unwrap()).collect::<std::collections::BTreeSet<_>>(), KINDS.iter().copied().collect(), "a row of every kind");
        assert_eq!((made.iter().map(String::as_str).collect::<Vec<_>>(), (DERIVATION_VERSION, crate::redact::RULES_VERSION)), (MADE.to_vec(), MADE_AT), "raise the version with what it makes");
    }

    /// Only an error that says the index itself is damaged is kept for the
    /// next open: never one of the moment, nor another table's.
    #[test]
    fn an_error_of_the_moment_never_says_the_index_is_damaged() {
        use rusqlite::ffi;
        let error = |code: i32, said: &str| rusqlite::Error::SqliteFailure(ffi::Error::new(code), Some(said.to_owned()));
        for (code, said) in [
            (ffi::SQLITE_CORRUPT_VTAB, "fts5: missing row 2 from content table 'main'.'curated_fts_content'"),
            (ffi::SQLITE_CORRUPT, "database disk image is malformed"),
            (ffi::SQLITE_ERROR, "no such table: main.curated_fts_content"),
            (ffi::SQLITE_ERROR, "vtable constructor failed: curated_fts"),
            (ffi::SQLITE_ERROR, "SQL logic error"),
        ] {
            assert!(damaged(&error(code, said)), "{said}");
        }
        for (code, said) in [
            (ffi::SQLITE_BUSY, "database is locked"),
            (ffi::SQLITE_LOCKED, "database table is locked: curated_doc"),
            (ffi::SQLITE_FULL, "database or disk is full"),
            (ffi::SQLITE_IOERR, "disk I/O error"),
            (ffi::SQLITE_INTERRUPT, "interrupted"),
            (ffi::SQLITE_NOMEM, "out of memory"),
            (ffi::SQLITE_READONLY, "attempt to write a readonly database"),
            (ffi::SQLITE_CONSTRAINT, "UNIQUE constraint failed: curated_doc.doc_id"),
            (ffi::SQLITE_ERROR, "no such column: gone_by"),
        ] {
            assert!(!damaged(&error(code, said)), "{said}");
        }
        assert!(!damaged(&rusqlite::Error::QueryReturnedNoRows));
    }

    /// A role renamed where a rule for it cannot be followed: one whose
    /// project's row does not read stays as it was and the next open is told
    /// to look again; one that is in force no more is taken out.
    #[test]
    fn a_rule_that_cannot_follow_its_role_is_looked_at_again() {
        const PROJECT: &str = "prj_01M9KZ0000000000000000000P";
        const ROLE: &str = "rol_01M9KZ0000000000000000000A";
        const RULE: &str = "rul_01M9KZ0000000000000000000A";
        let role = |name: &str| serde_json::json!({ "id": ROLE, "scope": { "kind": "workspace" }, "name": name, "text": "Hand every tally here.", "rev": 1, "created_rev": 1 }).to_string();
        let rule = |state: &str| {
            serde_json::json!({ "id": RULE, "scope": { "kind": "project", "project": PROJECT }, "role": ROLE, "text": "Count at dawn", "origin": { "member": "mem_01M9KZ0000000000000000000M", "words": "x", "at": 5 }, "state": state, "kind": { "kind": "way" }, "rev": 1, "created_rev": 1 }).to_string()
        };
        let left = |project: Option<&str>, state: &str| -> (Option<String>, i64) {
            let conn = &Connection::open_in_memory().unwrap();
            crate::schema::create(conn).unwrap();
            let put = |sql: &str, id: &str, body: &str| conn.execute(sql, params![id, body]).unwrap();
            put("INSERT INTO r_role (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, ?2)", ROLE, &role("Ruff counter"));
            put("INSERT INTO r_rule (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, ?2)", RULE, &rule("active"));
            on_put(conn, RowKind::Rule, RULE, &rule("active"), 1).unwrap();
            let state_of = |conn: &Connection| conn.query_row("SELECT dirty FROM curated_state", [], |row| row.get::<_, i64>(0)).unwrap();
            assert_eq!(state_of(conn), 0, "the premise");
            if let Some(body) = project {
                put("INSERT INTO r_project (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, ?2)", PROJECT, body);
            }
            put("UPDATE r_rule SET body = ?2 WHERE id = ?1", RULE, &rule(state));
            put("UPDATE r_role SET body = ?2 WHERE id = ?1", ROLE, &role("Reeve keeper"));
            on_put(conn, RowKind::Role, ROLE, &role("Reeve keeper"), 2).unwrap();
            let alias = conn.query_row("SELECT f.alias FROM curated_doc d JOIN curated_fts f ON f.rowid = d.fts WHERE d.doc_id = ?1", [format!("rule:{RULE}")], |row| row.get(0)).optional().unwrap();
            (alias, state_of(conn))
        };
        let (followed, dirty) = left(None, "active");
        assert!(followed.is_some_and(|alias| alias.starts_with("Reeve keeper")) && dirty == 0);
        let (kept, dirty) = left(Some("{}"), "active");
        assert!(kept.is_some_and(|alias| alias.starts_with("Ruff counter")) && dirty == 1, "as it was, and looked at again");
        assert_eq!(left(None, "removed"), (None, 0), "in force no more");
    }

    /// `curated_state` follows events only from the ones right before
    /// them, so what another build wrote in between is never covered up;
    /// and a record without it is written to all the same.
    #[test]
    fn the_state_never_passes_over_an_event_it_did_not_follow() {
        let conn = &Connection::open_in_memory().unwrap();
        conn.execute_batch(CURATED).unwrap();
        // None there: a document and an event are written, and nothing is
        // said of either.
        let rule = "{\"id\":\"rul_01M9KZ0000000000000000000A\",\"scope\":{\"kind\":\"workspace\"},\"text\":\"Count at dawn\",\"origin\":{\"member\":\"mem_01M9KZ0000000000000000000M\",\"words\":\"x\",\"at\":5},\"state\":\"active\",\"kind\":{\"kind\":\"way\"},\"rev\":1,\"created_rev\":1}";
        on_put(conn, RowKind::Rule, "a", rule, 1).unwrap();
        advanced(conn, Revision(1), 1, 2).unwrap();
        mark_dirty(conn).unwrap();
        assert_eq!(doc_count(conn).unwrap(), 1);
        assert!(!in_step(conn).is_ok_and(|yes| yes));

        crate::schema::create(conn).unwrap();
        let said = || conn.query_row("SELECT last_rev, last_seq, doc_count FROM curated_state", [], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))).unwrap();
        assert_eq!(said(), (0, 0, 0), "the rule has no row: taken out as the record is made");
        assert!(in_step(conn).unwrap());
        advanced(conn, Revision(1), 1, 3).unwrap();
        assert_eq!(said(), (1, 3, 0));
        advanced(conn, Revision(3), 4, 4).unwrap();
        assert_eq!(said(), (1, 3, 0), "a revision was missed");
        advanced(conn, Revision(2), 5, 5).unwrap();
        assert_eq!(said(), (1, 3, 0), "an event was missed");
        advanced(conn, Revision(2), 4, 4).unwrap();
        assert_eq!(said(), (2, 4, 0));
        assert!(!in_step(conn).unwrap(), "the record has no such events");
        // One written, written again and taken out: counted once.
        for (body, count) in [(Some(rule), 1), (Some(rule), 1), (None, 0), (None, 0)] {
            match body {
                Some(body) => on_put(conn, RowKind::Rule, "a", body, 1).unwrap(),
                None => on_remove(conn, RowKind::Rule, "a").unwrap(),
            }
            assert_eq!(said().2, count);
        }
    }

    /// A search gives as many as it is asked for, however many that is: a
    /// caller that leaves some out reads on for more by asking for more.
    #[test]
    fn a_search_gives_as_many_as_it_is_asked_for() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CURATED).unwrap();
        for n in 1..=700i64 {
            conn.execute("INSERT INTO curated_doc (fts, doc_id, kind, row_id, audience, at, title) VALUES (?1, 'rule:' || ?1, 'rule', ?1, 'workspace', ?1, 'Plover')", [n]).unwrap();
            conn.execute("INSERT INTO curated_fts (rowid, title, heading, body, alias) VALUES (?1, 'Plover', '', 'plover', '')", [n]).unwrap();
        }
        let reach = CuratedReach { workspace: true, ..CuratedReach::default() };
        let found = |limit: u32| search(&conn, &reach, &["plover".to_owned()], &["rule"], None, None, limit).unwrap().hits.len();
        assert_eq!([found(5), found(650), found(5_000), found(u32::MAX)], [5, 650, 700, 700]);
    }

    #[test]
    fn a_chain_stops_at_the_last_document_its_reader_reaches_and_never_goes_round() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CURATED).unwrap();
        let (p, q) = ("prj_01M9KZ0000000000000000000P", "prj_01M9KZ0000000000000000000Q");
        let put = |doc: &str, project: &str, at: i64, by: Option<&str>| {
            let (kind, row) = doc.split_once(':').unwrap();
            conn.execute(
                "INSERT INTO curated_doc (doc_id, kind, row_id, project_id, audience, path, at, title, superseded_by) VALUES (?1, ?2, ?3, ?4, 'project', ?3, ?5, ?6, ?7)",
                params![doc, kind, row, project, at, format!("Title {row}"), by],
            )
            .unwrap();
        };
        // h -> i -> j, j in another project: h's head is i.
        put("wiki:h", p, 1, Some("wiki:i"));
        put("wiki:i", p, 2, Some("wiki:j"));
        put("wiki:j", q, 3, None);
        // d -> e, e in another project: to its reader, nothing supersedes d.
        put("wiki:d", p, 1, Some("wiki:e"));
        put("wiki:e", q, 2, None);
        // f -> g -> f: round, never followed past where it began.
        put("wiki:f", p, 1, Some("wiki:g"));
        put("wiki:g", p, 2, Some("wiki:f"));
        let (p, q) = (ProjectId::parse(p).unwrap(), ProjectId::parse(q).unwrap());
        let only_p = CuratedReach { projects: vec![(p.clone(), 0)], thread_role: Some(None), ..CuratedReach::default() };
        let heads = |reach: &CuratedReach, ids: &[&str]| -> Vec<(String, String)> {
            let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
            let mut got: Vec<(String, String)> = superseded_for(&conn, reach, &ids, &[], &mut |_| Ok(true)).unwrap().into_iter().map(|s| (s.doc_id, s.by)).collect();
            got.sort();
            got
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(heads(&only_p, &["wiki:h", "wiki:d", "wiki:f"]), [pair("wiki:f", "wiki:g"), pair("wiki:h", "wiki:i")]);
        // Reaching both projects: the whole chain, to its head.
        let both = CuratedReach { projects: vec![(p.clone(), 0), (q, 0)], thread_role: Some(None), ..CuratedReach::default() };
        assert_eq!(heads(&both, &["wiki:h", "wiki:d"]), [pair("wiki:d", "wiki:e"), pair("wiki:h", "wiki:j")]);
        // By its page: the same.
        let by_page = superseded_for(&conn, &only_p, &[], &[(p, "h".into())], &mut |_| Ok(true)).unwrap();
        assert_eq!(by_page.iter().map(|s| s.by.as_str()).collect::<Vec<_>>(), ["wiki:i"]);
        // One its reader does not see ends the chain before it, though what
        // comes after is in reach.
        let but = |unseen: &'static str| -> Vec<String> { superseded_for(&conn, &both, &["wiki:h".into()], &[], &mut |id| Ok(id != unseen)).unwrap().into_iter().map(|s| s.by).collect() };
        assert_eq!(but("wiki:j"), ["wiki:i"]);
        assert!(but("wiki:i").is_empty());
    }

    #[test]
    fn edges_an_earlier_build_left_on_standing_pages_are_dropped_at_start() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CURATED).unwrap();
        let pages = crate::schema::table(RowKind::WikiPage);
        conn.execute_batch(&format!("CREATE TABLE {pages} (id TEXT PRIMARY KEY, gone INTEGER NOT NULL DEFAULT 0, body TEXT NOT NULL)")).unwrap();
        let p = "prj_01M9KZ0000000000000000000P";
        let page = |id: &str, slug: &str, pinned: Option<bool>, by: Option<&str>| {
            let body = match pinned {
                Some(pinned) => serde_json::json!({ "slug": slug, "pinned": pinned }),
                None => serde_json::json!({ "slug": slug }),
            };
            conn.execute(&format!("INSERT INTO {pages} (id, body) VALUES (?1, ?2)"), params![id, body.to_string()]).unwrap();
            conn.execute(
                "INSERT INTO curated_doc (doc_id, kind, row_id, project_id, audience, path, at, title, superseded_by) VALUES (?1, 'wiki', ?2, ?3, 'project', ?4, 1, ?4, ?5)",
                params![format!("wiki:{id}"), id, p, slug, by],
            )
            .unwrap();
        };
        page("rules", WIKI_RULES_SLUG, None, Some("wiki:new"));
        page("pinned", "deploys", Some(true), Some("wiki:new"));
        page("unpinned", "notes", Some(false), Some("wiki:new"));
        page("plain", "drafts", None, Some("wiki:new"));
        page("new", "fresh", None, None);
        // A rule with an edge is not a page: left as it is.
        conn.execute(
            "INSERT INTO curated_doc (doc_id, kind, row_id, project_id, audience, path, at, title, superseded_by) VALUES ('rule:r', 'rule', 'r', ?1, 'project', NULL, 1, 'r', 'rule:s')",
            [p],
        )
        .unwrap();
        let edges = || -> Vec<(String, Option<String>)> {
            conn.prepare("SELECT doc_id, superseded_by FROM curated_doc ORDER BY doc_id").unwrap().query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(clear_standing_edges(&conn).unwrap(), 2);
        let by = |s: &str| Some(s.to_owned());
        let kept = vec![
            ("rule:r".to_owned(), by("rule:s")),
            ("wiki:new".to_owned(), None),
            ("wiki:pinned".to_owned(), None),
            ("wiki:plain".to_owned(), by("wiki:new")),
            ("wiki:rules".to_owned(), None),
            ("wiki:unpinned".to_owned(), by("wiki:new")),
        ];
        assert_eq!(edges(), kept);
        // Run again: nothing left to drop, nothing else changed.
        assert_eq!(clear_standing_edges(&conn).unwrap(), 0);
        assert_eq!(edges(), kept);
        // A page pinned once it was gone stands for nothing.
        conn.execute(&format!("UPDATE {pages} SET gone = 1, body = json_set(body, '$.pinned', 1) WHERE id = 'unpinned'"), []).unwrap();
        assert_eq!(clear_standing_edges(&conn).unwrap(), 0);
    }

    #[test]
    fn a_subwiki_entry_gives_way_only_to_a_stage_of_itself() {
        let films = |leaf: &str| format!("marketing/films/{leaf}");
        // Sibling entries, the subwiki's own pages and pages elsewhere: never.
        for (newer, older) in [
            (films("usecase-marketing"), films("you-say-yes")),
            (films("you-say-yes"), films("usecase-marketing")),
            (films("nobody-told-marketing"), films("you-say-yes")),
            (films("you-say-yes"), films("production-playbook")),
            (films("you-say-yes"), "marketing/index".to_owned()),
            (films("you-say-yes"), films("you-say-yes/picture-lock")),
            (films("you-say-yes/picture-lock"), films("you-say-yes")),
            (films("series-2"), films("series-1")),
            (films("usecase-accountant"), films("usecase-social-app")),
            ("you-say-yes-v3".to_owned(), films("you-say-yes")),
            ("ads/films/you-say-yes-v3".to_owned(), films("you-say-yes")),
            (films("you-say-yes"), films("you-say-yes")),
        ] {
            assert!(!wiki_may_supersede(Some(&newer), &older), "{newer} must never supersede {older}");
        }
        // A document that is no page never supersedes a subwiki entry.
        assert!(!wiki_may_supersede(None, &films("you-say-yes")));
        // A stage or a version of the same entry, in the same subwiki: yes.
        for (newer, older) in [
            (films("you-say-yes"), films("you-say-yes-draft")),
            (films("you-say-yes-v3"), films("you-say-yes")),
            (films("you-say-yes-v2.1"), films("you-say-yes-v2")),
            (films("you-say-yes-final"), films("you-say-yes-old-v1")),
            ("product/spec/api-v2".to_owned(), "product/spec/api".to_owned()),
        ] {
            assert!(wiki_may_supersede(Some(&newer), &older), "{newer} may supersede {older}");
        }
        // A top-level page is the enrichment's to judge, as before.
        assert!(wiki_may_supersede(Some("stonechat-interim"), "wheatear-draft"));
        assert!(wiki_may_supersede(Some("ops/deploys"), "deploy-plan"));
        assert!(wiki_may_supersede(None, "deploy-plan"));
        // Stems keep at least one word and never strip a bare number.
        assert_eq!(entry_stem("draft"), "draft");
        assert_eq!(entry_stem("v2"), "v2");
        assert_eq!(entry_stem("series-2"), "series-2");
        assert_eq!(entry_stem("film-v2.1-draft"), "film");
        assert_eq!(entry_stem("film-v"), "film-v");
        assert_eq!(entry_stem("film-v2."), "film-v2.");
    }

    #[test]
    fn edges_an_earlier_build_left_between_subwiki_entries_are_dropped_at_start() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CURATED).unwrap();
        let p = "prj_01M9KZ0000000000000000000P";
        let doc = |id: &str, kind: &str, path: Option<&str>, by: Option<&str>| {
            conn.execute(
                "INSERT INTO curated_doc (doc_id, kind, row_id, project_id, audience, path, at, title, superseded_by) VALUES (?1, ?2, ?3, ?4, 'project', ?5, 1, ?3, ?6)",
                params![format!("{kind}:{id}"), kind, id, p, path, by],
            )
            .unwrap();
        };
        doc("yes", "wiki", Some("marketing/films/you-say-yes"), Some("wiki:marketing"));
        doc("marketing", "wiki", Some("marketing/films/usecase-marketing"), None);
        doc("playbook", "wiki", Some("marketing/films/production-playbook"), Some("wiki:yes"));
        doc("index", "wiki", Some("marketing/index"), Some("wiki:yes"));
        doc("draft", "wiki", Some("marketing/films/launch-draft"), Some("wiki:launch"));
        doc("launch", "wiki", Some("marketing/films/launch"), None);
        doc("flat", "wiki", Some("deploy-v1"), Some("wiki:yes"));
        doc("spec", "wiki", Some("product/spec/api"), Some("outcome:o"));
        doc("o", "outcome", None, None);
        doc("a", "ask", None, Some("ask:b"));
        doc("b", "ask", None, None);
        let edges = || -> Vec<(String, Option<String>)> {
            conn.prepare("SELECT doc_id, superseded_by FROM curated_doc ORDER BY doc_id").unwrap().query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
        };
        assert_eq!(clear_cross_entry_edges(&conn).unwrap(), 4);
        let by = |s: &str| Some(s.to_owned());
        let kept = vec![
            ("ask:a".to_owned(), by("ask:b")),
            ("ask:b".to_owned(), None),
            ("outcome:o".to_owned(), None),
            ("wiki:draft".to_owned(), by("wiki:launch")),
            ("wiki:flat".to_owned(), by("wiki:yes")),
            ("wiki:index".to_owned(), None),
            ("wiki:launch".to_owned(), None),
            ("wiki:marketing".to_owned(), None),
            ("wiki:playbook".to_owned(), None),
            ("wiki:spec".to_owned(), None),
            ("wiki:yes".to_owned(), None),
        ];
        assert_eq!(edges(), kept);
        // Run again: nothing left to drop, nothing else changed.
        assert_eq!(clear_cross_entry_edges(&conn).unwrap(), 0);
        assert_eq!(edges(), kept);
    }

    #[test]
    fn headings_skip_fenced_code_and_need_a_space() {
        let body = "# Top\ntext\n## Second ##\n```\n# not a heading\n```\n#hashtag\n### Third";
        assert_eq!(headings(body), ["Top", "Second", "Third"]);
    }

    #[test]
    fn a_query_splits_as_the_tokenizer_does_and_prefixes_every_word() {
        assert_eq!(match_query(&["kestrel".into(), "q3".into(), "2026".into()]).unwrap(), "\"kestrel\"* OR \"q3\" OR \"2026\"");
        assert_eq!(match_query(&["job_start".into(), "registry.rs".into(), "42.".into()]).unwrap(), "\"job\"* OR \"start\"* OR \"registry\"* OR \"rs\" OR \"42\"");
        assert_eq!(match_query(&["\"x\" OR y".into()]).unwrap(), "\"x\" OR \"or\" OR \"y\"");
        assert_eq!(match_query(&["2".into(), "b".into(), "M4".into(), "deploy".into()]).unwrap(), "\"2\" OR \"b\" OR \"m4\" OR \"deploy\"*");
        assert_eq!(match_query(&["部署".into(), "部".into(), "11Ⓐ".into()]).unwrap(), "\"部署\"* OR \"部\" OR \"11\"");
        assert!(match_query(&["--".into()]).is_none());
    }

    /// Every way a document is kept from a caller, drawn over many documents
    /// and callers: [`search_sql`] and [`catalogue_matched_sql`] give row
    /// for row (score, order and what supersedes each) what the one
    /// statement that read everything in place gave.
    #[test]
    fn a_search_gives_what_reading_every_match_in_place_gave() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(CURATED).unwrap();
        let mut seed = 20_261_228u64;
        let mut draw = move |most: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % most
        };
        const DOCS: usize = 900;
        let words = ["read", "only", "reader", "audit", "handoff", "discipline", "left", "1", "edge", "api", "plover", "heron", "ibis"];
        for n in 0..DOCS {
            let kind = KINDS[draw(KINDS.len())];
            let audience = if kind == "board" { ["project", "project", "contact"][draw(3)] } else { ["workspace", "member", "owner", "owner", "project", "project", "contact"][draw(7)] };
            // Some rows no command writes (a project's with none named): kept out all the same.
            let project = if audience == "project" { [Some("prj_a"), Some("prj_b"), Some("prj_c"), None][draw(4)] } else { [None, Some("prj_a")][draw(2)] };
            let contact = [None, Some("ctc_a"), Some("ctc_b"), Some("ctc_c")][draw(4)];
            let role = [None, None, None, Some("rol_a"), Some("rol_b")][draw(5)];
            let path = match kind {
                "board" => Some(["dev/hub", "ops/keys"][draw(2)]),
                "assistant_note" => Some(["with_owner", "trusted_circle", "private"][draw(3)]),
                _ => None,
            };
            let answered = [None, Some("owner"), Some("ctc_a"), Some("ctc_c")][draw(4)];
            let by = (draw(3) == 0).then(|| format!("d:{}", draw(DOCS)));
            conn.execute(
                "INSERT INTO curated_doc (fts, doc_id, kind, row_id, project_id, contact_id, role_id, audience, path, at, title, superseded_by, answered_by) \
                 VALUES (?1, 'd:' || ?1, ?2, ?1, ?3, ?4, ?5, ?6, ?7, ?8, 'Title ' || ?1, ?9, ?10)",
                params![n as i64, kind, project, contact, role, audience, path, draw(100) as i64, by, answered],
            )
            .unwrap();
            // Few words of few: many documents score the same.
            let said = |draw: &mut dyn FnMut(usize) -> usize| (0..1 + draw(5)).map(|_| words[draw(words.len())]).collect::<Vec<_>>().join(" ");
            let (title, body) = (said(&mut draw), said(&mut draw));
            conn.execute("INSERT INTO curated_fts (rowid, title, heading, body, alias) VALUES (?1, ?2, '', ?3, '')", params![n as i64, title, body]).unwrap();
        }
        let circle = serde_json::json!({ "me": "ctc_a", "wikis": ["ctc_a", "ctc_b"], "circle_notes": true, "circle": ["ctc_a", "ctc_b"] }).to_string();
        let own_only = serde_json::json!({ "me": "ctc_a", "wikis": ["ctc_a"], "circle_notes": false, "circle": [] }).to_string();
        let (mut given, mut told, mut untold) = (0, 0, 0);
        for round in 0..600 {
            let boards = round % 2 == 0;
            let mut kinds: Vec<&str> = KINDS.iter().copied().filter(|k| *k != "board" && draw(2) == 0).collect();
            if boards {
                kinds.push("board");
            }
            let p = ReachParams {
                workspace: draw(2) as i64,
                member: draw(2) as i64,
                owner: draw(2) as i64,
                circle: [None, Some(circle.clone()), Some(own_only.clone())][draw(3)].clone(),
                walled: [r#"[]"#, r#"["ctc_b"]"#][draw(2)].into(),
                projects: [r#"[]"#, r#"[["prj_a",0]]"#, r#"[["prj_a",40],["prj_b",0]]"#][draw(3)].into(),
                boards: if boards { [r#"[]"#, r#"[["prj_a",0,null]]"#, r#"[["prj_a",20,["dev/hub"]],["prj_c",0,[]]]"#][draw(3)].into() } else { "[]".into() },
                any_role: draw(2) as i64,
                role: [None, Some("rol_a".to_owned())][draw(2)].clone(),
            };
            let query = match_query(&["read-only audit handoff discipline", "1 left edge-api", "plover"][draw(3)].split(' ').map(str::to_owned).collect::<Vec<_>>()).unwrap();
            let (after, before) = [(i64::MIN, i64::MAX), (30, i64::MAX), (i64::MIN, 70), (30, 70)][draw(4)];
            let (most, past) = [(3, 0), (18, 0), (600, 0), (18, 5)][draw(4)];
            let kinds = serde_json::to_string(&kinds).unwrap();
            let rows = |sql: &str| -> Vec<Vec<rusqlite::types::Value>> {
                let mut stmt = conn.prepare_cached(sql).unwrap();
                let wide = stmt.column_count();
                stmt.query_map(params![query, kinds, after, before, p.workspace, p.member, p.projects, p.boards, p.any_role, p.role, most, p.owner, p.circle, p.walled, past], |row| (0..wide).map(|n| row.get(n)).collect())
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap()
            };
            let now = rows(&search_sql());
            assert_eq!(now, rows(&in_place_sql(&hit_columns(RANK))), "round {round}: {kinds} {query} {after}..{before}");
            assert_eq!(rows(&catalogue_matched_sql()), rows(&in_place_sql(CATALOGUE_COLUMNS)), "round {round}: the catalogue's");
            given += now.len();
            for row in &now {
                let superseded: Option<String> = conn.query_row("SELECT superseded_by FROM curated_doc WHERE kind = ?1 AND row_id = ?2", params![row[0], row[1]], |r| r.get(0)).unwrap();
                match (superseded, &row[14]) {
                    (Some(_), rusqlite::types::Value::Null) => untold += 1,
                    (Some(_), _) => told += 1,
                    _ => {}
                }
            }
        }
        assert!(given > 5_000 && told > 500 && untold > 500, "the draw reaches every case: {given} given, {told} told what supersedes them, {untold} not");
    }

    /// The words of a search are matched once, and a document's text and
    /// what supersedes it are read only for those given: before statistics
    /// (as every live record is) and after `ANALYZE`.
    #[test]
    fn a_searchs_words_are_matched_once_and_only_what_it_gives_is_read_whole() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schema::create(&conn).unwrap();
        for n in 0..300 {
            conn.execute("INSERT INTO curated_fts (rowid, title, heading, body, alias) VALUES (?1, 'deploy plan', '', 'we deploy from main', '')", [n]).unwrap();
            conn.execute(
                "INSERT INTO curated_doc (fts, doc_id, kind, row_id, project_id, audience, at, title) VALUES (?1, 'board:' || ?1, 'board', ?1, 'prj_1', 'project', ?1, 'deploy plan')",
                [n],
            )
            .unwrap();
        }
        let the_plans = |when: &str| {
            for (sql, texts) in [(search_sql(), 1), (catalogue_matched_sql(), 0)] {
                let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
                let nulls = vec![rusqlite::types::Null; stmt.parameter_count()];
                let steps: Vec<String> = stmt.query_map(rusqlite::params_from_iter(nulls), |row| row.get(3)).unwrap().collect::<Result<_, _>>().unwrap();
                let at = |what: &str| steps.iter().position(|step| step.starts_with(what)).unwrap_or_else(|| panic!("{when}: no {what}: {steps:?}"));
                let count = |what: &str| steps.iter().filter(|step| step.contains(what)).count();
                assert_eq!(count("SCAN f VIRTUAL TABLE INDEX 0:M"), 1, "{when}: matched once: {steps:?}");
                // A text by its rowid (`0:=`), never a match by one (`0:=M`).
                assert_eq!((count("INDEX 0:="), count("INDEX 0:=M")), (texts, 0), "{when}: {steps:?}");
                let (matched, given, newer) = (at("SCAN f VIRTUAL TABLE INDEX 0:M"), at("SCAN h"), at("SEARCH r USING INDEX"));
                assert!(matched < given && given < newer, "{when}: what supersedes a document is read for those given: {steps:?}");
                assert_eq!((count("SCAN d"), count("SEARCH d USING INTEGER PRIMARY KEY")), (0, 2), "{when}: each document by its key: {steps:?}");
            }
        };
        the_plans("before ANALYZE");
        conn.execute_batch("ANALYZE").unwrap();
        the_plans("after ANALYZE");
    }

    /// An enrichment's candidates are matched once, then each read by its
    /// key: never the whole `MATCH` again for each document of the scope
    /// (`0:=`, a match held to one rowid, inside a walk of `curated_doc`),
    /// which held one snapshot for tens of seconds on a large record.
    /// Before statistics (as every live record is) and after `ANALYZE`.
    #[test]
    fn an_enrichments_candidates_are_matched_once_never_once_a_document() {
        let conn = Connection::open_in_memory().unwrap();
        crate::schema::create(&conn).unwrap();
        for n in 0..300 {
            conn.execute("INSERT INTO curated_fts (rowid, title, heading, body, alias) VALUES (?1, 'deploy plan', '', 'we deploy from main', '')", [n]).unwrap();
            conn.execute(
                "INSERT INTO curated_doc (fts, doc_id, kind, row_id, project_id, audience, at, title) VALUES (?1, 'outcome:' || ?1, 'outcome', ?1, 'prj_1', 'project', ?1, 'deploy plan')",
                [n],
            )
            .unwrap();
        }
        let the_plans = |when: &str| {
            for owner_ruling in [false, true] {
                let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {}", alike_sql(owner_ruling))).unwrap();
                let none = rusqlite::types::Null;
                let steps: Vec<String> = stmt
                    .query_map(params!["outcome:299", r#"["ask","wiki","outcome"]"#, "project", "prj_1", none, none, 299, r#""deploy"*"#, 48, none], |row| row.get(3))
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap();
                assert!(steps[0].starts_with("SCAN f VIRTUAL TABLE"), "{when}: the words first: {steps:?}");
                assert!(steps[1].starts_with("SEARCH d USING INTEGER PRIMARY KEY"), "{when}: then each row by its key: {steps:?}");
                assert!(!steps.iter().any(|step| step.contains("VIRTUAL TABLE INDEX 0:=")), "{when}: never a match a document: {steps:?}");
            }
        };
        the_plans("before ANALYZE");
        conn.execute_batch("ANALYZE").unwrap();
        the_plans("after ANALYZE");
    }

    #[test]
    fn a_rule_title_is_its_first_sentence() {
        assert_eq!(first_sentence("Never ship on a Friday. Ask first."), "Never ship on a Friday");
        assert_eq!(first_sentence("one line\nsecond"), "one line");
    }

    #[test]
    fn an_alias_keeps_its_three_parts_apart() {
        assert_eq!(join_alias("slug summary", "", ""), "slug summary");
        let joined = join_alias("slug", "Old title", "rollout cadence\nship days");
        assert_eq!(split_alias(&joined), ("slug", "Old title", "rollout cadence\nship days"));
        assert_eq!(split_alias("plain"), ("plain", "", ""));
        assert_eq!(alias_plain(&joined), "slug Old title rollout cadence ship days");
        assert_eq!(clean_marks("a\u{1D}b\u{1F}c"), "a b c");
    }

    #[test]
    fn the_names_a_document_went_by_drop_the_oldest_and_never_its_own() {
        let prior = with_prior("", "Heron gate", &["Kestrel guide"]);
        let prior = with_prior(&prior, "heron-gate", &["Kestrel guide"]);
        assert_eq!(prior, "Heron gate\nheron-gate");
        // Renamed back: its name now is no name it went by before.
        assert_eq!(with_prior(&prior, "Kestrel guide", &["Heron gate"]), "heron-gate\nKestrel guide");
        let mut long = String::new();
        for n in 0..100 {
            long = with_prior(&long, &format!("Name number {n}"), &[]);
        }
        assert!(long.len() <= PRIOR_MOST && long.ends_with("Name number 99"), "{long}");
    }

    #[test]
    fn a_stamp_changes_with_any_word_or_time() {
        let base = stamp_of("t", "b", 1);
        assert_eq!(base, stamp_of("t", "b", 1));
        assert_ne!(base, stamp_of("t", "b2", 1));
        assert_ne!(base, stamp_of("tb", "", 1));
        assert_ne!(base, stamp_of("t", "b", 2));
    }

    #[test]
    fn only_a_curated_kind_and_a_plain_id_read_as_a_document() {
        assert!(is_doc_id("wiki:wkp_01ABC"));
        assert!(is_doc_id("ask:ask_01M9-x"));
        for not in ["wiki:", "nonsense", "thread:thr_1", "wiki:../../x", "wiki:a b", "wiki:a'--", &format!("wiki:{}", "a".repeat(65))] {
            assert!(!is_doc_id(not), "{not}");
        }
    }

    #[test]
    fn an_alias_phrase_is_one_redacted_line() {
        assert_eq!(alias_phrase("  deploy\n cadence \u{1F} "), Some("deploy cadence".into()));
        assert_eq!(alias_phrase(" -- "), None);
        assert!(alias_phrase("password: hunter22").is_some_and(|p| !p.contains("hunter22")));
        assert!(alias_phrase(&"x".repeat(200)).is_some_and(|p| p.chars().count() <= ENRICHED_PHRASE_MOST + 1));
    }
}
