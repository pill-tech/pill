//! Past sessions: what nodes find in folders of sessions harnesses ran
//! before, kept for Memory only: found by search (`recall.search`) and
//! opened to be read (`recall.read`), never continued as a thread.
//!
//! A folder is a `source` row in the record, on one node. The hub tells
//! the node to read it; the node keeps its own index of the folder and sends
//! its rows as they change, each with the source's next version and the
//! session's entries. The hub keeps the rows and the entries in a store of
//! its own (`sessions.db`), one per node, source and session, the highest
//! version winning. A removed session stays as a row that says so. The
//! title, the first message and everything the session says are indexed for
//! search, so Memory and recall run on the hub, and a session is read from
//! the hub's store even when its node is away.
//!
//! A first message may hold a password, and the title is its first line. So
//! a row's title and first message, and every word indexed for search, are
//! kept with their secrets redacted ([`pill_record::redact::secrets`]): a
//! search neither shows one nor finds a session by it. What was kept before
//! is redacted in the background ([`Past::redact_batch`]). The entries
//! are the session as it was, and stay whole.
//!
//! Each welcome says the last version the hub holds whole of each source, so
//! a node sends only what changed since. A session whose entries are not all
//! in yet (cut off by a reconnect, or kept from before entries were sent)
//! holds the version back to just before it, so the node sends it again. A
//! session the hub does not hold whole is read in pages from its node, when
//! someone opens it.
//!
//! No thread is made from a past session now. One made from a copy of one
//! before still names it in its origin ([`origin_of`]): that link is only
//! read, to show the thread and its work history beside the session and to
//! place the session in the thread's project.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::wire::{HubFrame, PastEntry, ReadSession, SessionBody, SessionPage, SessionRow, SessionsFrame, SourceHave, SourceRetry};
use pill_proto::reads::TimeRange;
use pill_proto::NodeId;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use tokio::sync::oneshot;

use crate::outbox::Outbox;

/// How long someone opening a session waits for its node to read a page.
const PAGE_WAIT: Duration = Duration::from_secs(30);
// Within how long a node keeps a session's page waiting for its line
// ([`pill_proto::wire::BULK_TTL`]): one raised past it would wait for a
// page the node already let go.
const _: () = assert!(PAGE_WAIT.as_nanos() <= pill_proto::wire::BULK_TTL.as_nanos(), "PAGE_WAIT must not outlast BULK_TTL");
/// The most entries asked for in one page.
const PAGE_MOST: u32 = 500;
/// How many words around a match a search's snippet shows: enough for the
/// fact next to the word (an address, a branch's name, what was decided).
const SNIPPET_TOKENS: usize = 84;
/// How many words a snippet's second place shows: where words the first
/// place left out are said, far from it ([`snippet_of`]).
const SECOND_WINDOW_TOKENS: usize = 48;
/// The most relevant matches a search keeps ([`Past::scored_in`]): a word
/// in most sessions never has every one of them held or read whole.
const SCORED_REL_MOST: usize = 1_500;
/// The newest matches a search keeps besides the most relevant.
const SCORED_REC_MOST: usize = 300;
/// Sessions with every word of a search below which a search of three
/// words or more is relaxed ([`Past::scored_in`]): sessions with its
/// rarest word and any of a few others.
const SCORED_RELAX_BELOW: usize = 5;
/// Sessions a word of a search may be in and still be rare: a relaxed
/// search on so rare a word is tried without it too, as one that leaves
/// it out may be the one meant.
const RARE_ANCHOR_DF: u64 = 500;
/// Sessions a word may be in to be one of a relaxed search's alternatives
/// beside a rarer one: a word in more matches most sessions.
const OR_PEER_COMMON_DF: u64 = 60_000;
/// The most relaxed searches one search runs.
const RELAXED_QUERIES_MOST: usize = 3;
/// The fewest characters a word is matched as the start of a longer one
/// with: a shorter one (`1`, `go`, `s3`, `port`) as a whole word only (or
/// its plural), so a search never expands into every word of a large index
/// that starts with it (`"the"*` alone reads most of the index).
const PREFIX_FEWEST: usize = 5;
/// The weights of a session's title, first message and all it says in its
/// relevance, in the index from before [`WORDS_V2`]: a word in the title
/// says more than one deep in the body.
const RELEVANCE: &str = "bm25(session_words, 4.0, 2.0, 1.0)";
/// The weights of a session's title, first message, what was said in it
/// and what its tools did ([`WORDS_V2`]): what people and agents said
/// counts far above a tool's output that only mentions a word.
const RELEVANCE_V2: &str = "bm25(session_words_v2, 6.0, 3.0, 4.0, 0.35)";
/// Words of how a sentence is put, never what it is about: left out of a
/// search where any other word is there ([`fts_match_query`]).
const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "if", "of", "to", "in", "on", "at", "by", "for", "with", "from", "into", "onto", "about", "as",
    "is", "are", "was", "were", "be", "been", "being", "am", "do", "does", "did", "has", "have", "had", "it", "its", "this", "that",
    "these", "those", "there", "here", "what", "when", "where", "who", "whom", "which", "why", "how", "i", "me", "my", "we", "us", "our",
    "you", "your", "he", "him", "his", "she", "her", "they", "them", "their", "not", "no", "so", "than", "then", "too", "very", "can",
    "could", "would", "should", "will", "shall", "may", "might", "must", "just", "also", "any", "some", "all",
];

/// Whether session `s` went on in a range given as parameters `?after` and
/// `?before` (either null: open): it last changed at or after the one and
/// began (none known: last changed) before the other. Its start is read
/// from its row only where there is a `before`.
fn in_range(after: u8, before: u8) -> String {
    format!(
        "(?{after} IS NULL OR s.changed >= ?{after}) AND \
         (?{before} IS NULL OR COALESCE(json_extract(s.row, '$.began'), s.changed) < ?{before})"
    )
}

/// The most of what one session says that is indexed for search, in the
/// index from before [`WORDS_V2`].
const BODY_INDEXED: usize = 4 << 20;
/// The most of what was said in one session (its messages and notes)
/// that is indexed ([`words_of_v2`]).
const SAID_INDEXED: usize = 256 << 10;
/// The most of what a session's tools did that is indexed, in all.
const DETAIL_INDEXED: usize = 64 << 10;
/// The most of each tool's name, action, thinking, input or output that
/// is indexed: its head, where what it was about is said.
const DETAIL_FIELD_MOST: usize = 512;
/// How far past where a text is cut to be indexed a secret begun before is
/// looked for the end of.
const CUT_SEEN: usize = 4 << 10;
/// The most of a session's first message that is indexed.
const FIRST_INDEXED: usize = 2 << 10;
/// How many sessions the background migration to [`WORDS_V2`] indexes at
/// a time, and how long it waits between, so a node's frames are never
/// held up behind it for long.
const MIGRATE_BATCH: usize = 64;
const MIGRATE_PAUSE: Duration = Duration::from_millis(25);
/// How long one batch may hold the store's writer before it commits what
/// it moved (at least one session each time).
const MIGRATE_BUDGET: Duration = Duration::from_millis(120);
/// How long it waits after a batch failed before it tries again, doubled
/// for each failure after, up to [`MIGRATE_RETRY_MOST`].
const MIGRATE_RETRY: Duration = Duration::from_secs(5);
const MIGRATE_RETRY_MOST: Duration = Duration::from_secs(60);
/// The most sessions one step of [`Past::redact_batch`] looks at, in the
/// same time a batch of the move may hold the writer.
const REDACT_BATCH: usize = 64;
/// How long a session its node could not read whole waits before it is
/// asked for again: this, doubled for each try, up to `RETRY_MOST`.
const RETRY_FIRST_MS: i64 = 60_000;
const RETRY_MOST_MS: i64 = 6 * 60 * 60_000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS session (
    n INTEGER PRIMARY KEY,
    node TEXT NOT NULL,
    source TEXT NOT NULL,
    id TEXT NOT NULL,
    version INTEGER NOT NULL,
    removed INTEGER NOT NULL DEFAULT 0,
    row TEXT NOT NULL,
    changed INTEGER NOT NULL DEFAULT 0,
    UNIQUE (node, source, id)
);
CREATE INDEX IF NOT EXISTS session_changed ON session (changed DESC);
CREATE TABLE IF NOT EXISTS source_version (
    node TEXT NOT NULL,
    source TEXT NOT NULL,
    version INTEGER NOT NULL,
    PRIMARY KEY (node, source)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS entry (
    session INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    entry TEXT NOT NULL,
    PRIMARY KEY (session, seq)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS past_meta (
    k TEXT PRIMARY KEY,
    v TEXT NOT NULL
);
";

/// The indexes a node's hello reads its sessions by, one for each of its
/// queries and holding only the rows that query wants: the sessions sent
/// alone ([`ASK_BODIES_AGAIN`]), those not yet in whole ([`VERSIONS`], by
/// source and lowest version first) and those to try again ([`RETRIES`],
/// in the order they are said). Each is a seek to the node's few sessions
/// in question, never a pass over all it has, nor a sort; and kept small,
/// so the writer keeps little up to date beside the table. Made after the
/// body columns are (they index `body` and `body_error`), on every open.
/// A partial index is read only by a query whose `WHERE` says its own
/// `WHERE` word for word: `-1` is [`NO_BODY`], written out.
const NODE_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS session_node_unbodied ON session (node) WHERE body = -1;
CREATE INDEX IF NOT EXISTS session_node_pending ON session (node, source, version) WHERE removed = 0 AND body IS NULL;
CREATE INDEX IF NOT EXISTS session_node_retry ON session (node, source, id) WHERE removed = 0 AND body_error IS NOT NULL;
";

/// The sessions a node sent alone before ([`NO_BODY`], written out for
/// `session_node_unbodied`), asked for again whole.
const ASK_BODIES_AGAIN: &str = "UPDATE session SET body = NULL WHERE node = ?1 AND body = -1";
const _: () = assert!(NO_BODY == -1, "ASK_BODIES_AGAIN and session_node_unbodied say NO_BODY as -1");

/// The last version held whole of each of a node's sources ([`Past::versions`]).
const VERSIONS: &str = "SELECT v.source, CASE WHEN p.pending IS NULL THEN v.version ELSE min(v.version, p.pending - 1) END
             FROM source_version v LEFT JOIN (
               SELECT source, min(version) AS pending FROM session WHERE node = ?1 AND removed = 0 AND body IS NULL GROUP BY source
             ) p ON p.source = v.source
             WHERE v.node = ?1 ORDER BY v.source";

/// A node's sessions it could not read whole ([`Past::retries`]).
const RETRIES: &str = "SELECT source, id, body_tries, coalesce(body_tried_at, 0) FROM session
             WHERE node = ?1 AND removed = 0 AND body = version AND body_error IS NOT NULL ORDER BY source, id";

/// Added to `session` after it was first made, each when it is not there.
/// `body`: the version whose entries the hub holds whole; none, not yet;
/// `NO_BODY`, its node sent none. `entries_of` and `body_next`: the version
/// the entries kept are of, and how many of them there are (a newer version
/// goes on from them when only entries were added). `body_error`: why the
/// node could not read it whole; `body_tries` and `body_tried_at`, how often
/// that was and when last.
/// `indexed_v2`: its words are in [`WORDS_V2`] (written since, or moved
/// there by [`Past::migrate_v2_batch`]).
/// `redacted_of`: what of it is kept with its secrets redacted
/// ([`Past::redact_batch`]), as [`REDACTED`] says it.
const BODY_COLUMNS: [(&str, &str); 8] = [
    ("body", "ALTER TABLE session ADD COLUMN body INTEGER"),
    ("body_next", "ALTER TABLE session ADD COLUMN body_next INTEGER NOT NULL DEFAULT 0"),
    ("body_error", "ALTER TABLE session ADD COLUMN body_error TEXT"),
    ("entries_of", "ALTER TABLE session ADD COLUMN entries_of INTEGER"),
    ("body_tries", "ALTER TABLE session ADD COLUMN body_tries INTEGER NOT NULL DEFAULT 0"),
    ("body_tried_at", "ALTER TABLE session ADD COLUMN body_tried_at INTEGER"),
    ("indexed_v2", "ALTER TABLE session ADD COLUMN indexed_v2 INTEGER NOT NULL DEFAULT 0"),
    ("redacted_of", "ALTER TABLE session ADD COLUMN redacted_of INTEGER"),
];

/// What `redacted_of` says of a session whose title, first message and
/// words are all kept redacted: its version, once its entries are held whole
/// (or it is removed); until then `-version - 1`, whether they are awaited,
/// could not be read or were never sent. So whatever an older hub writes
/// since is told from it and redacted in its turn: a new version, and the
/// entries of this one, which it indexes as they are said.
macro_rules! redacted {
    () => {
        "CASE WHEN removed = 0 AND (body IS NOT version OR body_error IS NOT NULL) THEN -version - 1 ELSE version END"
    };
}
const REDACTED: &str = redacted!();
/// The sessions whose row and words may still hold a secret, newest first.
/// Made by the first step that redacts them, never while the store opens
/// (on a large store it reads every session), then kept, empty. Its `WHERE`
/// is [`UNREDACTED`]'s word for word: changed, the index takes a new name,
/// and the one before is dropped.
const UNREDACTED_INDEX: &str = concat!(
    "DROP INDEX IF EXISTS session_unredacted; CREATE INDEX IF NOT EXISTS session_unredacted_v2 ON session (changed DESC) WHERE redacted_of IS NOT (",
    redacted!(),
    ")"
);
/// The newest `?1` of them, by [`UNREDACTED_INDEX`].
const UNREDACTED: &str = concat!("SELECT n, row FROM session INDEXED BY session_unredacted_v2 WHERE redacted_of IS NOT (", redacted!(), ") ORDER BY changed DESC LIMIT ?1");
/// Set as a session's entries are all in, redacted as they were indexed: one
/// whose title and first message were too is redacted whole from now.
const REDACTED_WHOLE: &str = "redacted_of = CASE WHEN redacted_of IS -version - 1 THEN version ELSE redacted_of END";
/// `past_meta`'s key for the rules the store was redacted by: where they are
/// not [`pill_record::redact::rules`], every session is looked at again.
/// (Once a number kept here by hand, `'1'` then `'2'`.)
const REDACT_RULES: &str = "redact_rules";

/// A session from a node that sends no entries: it holds nothing back.
const NO_BODY: i64 = -1;

/// The words of every session as they were first indexed: its title, its
/// first message and all it says, tools' output and all, in one column.
/// Kept, and kept up to date, only until every session is in
/// [`WORDS_V2`]; then dropped.
#[cfg(test)]
const WORDS: &str = "CREATE VIRTUAL TABLE session_words USING fts5 (title, first, body, tokenize = 'unicode61 remove_diacritics 2')";

/// The words of every session: its title, its first message (harness
/// scaffolding left out, [`FIRST_INDEXED`] at most), what was said in it
/// (`said`: messages and notes, [`words_of_v2`]) and the heads of what its
/// tools did (`detail`), each weighed apart ([`RELEVANCE_V2`]).
const WORDS_V2: &str = "CREATE VIRTUAL TABLE IF NOT EXISTS session_words_v2 USING fts5 (title, first, said, detail, tokenize = 'unicode61 remove_diacritics 2')";

/// The sessions not yet in [`WORDS_V2`], newest first: each batch of the
/// migration is found without reading the sessions already moved. Made by
/// the migration's first batch, never while the store opens (on a large
/// store it reads every session); kept, empty, until the index from before
/// is gone ([`V2_READY`] `'2'`), so whether a session is still to be moved
/// is one look-up while the store opens ([`UNMOVED`]).
const UNMIGRATED_INDEX: &str = "CREATE INDEX IF NOT EXISTS session_unmigrated_v2 ON session (changed DESC) WHERE removed = 0 AND indexed_v2 = 0";
/// Whether any session is still to be moved, by [`UNMIGRATED_INDEX`].
const UNMOVED: &str = "SELECT 1 FROM session INDEXED BY session_unmigrated_v2 WHERE removed = 0 AND indexed_v2 = 0 LIMIT 1";

/// `past_meta`'s key saying every session is in [`WORDS_V2`] and searches
/// read it: `'1'`, the index from before is still to be dropped; `'2'`, it
/// is gone. A store at `'2'` that holds the index from before again was
/// written by an older hub since (a rollback): it is moved again
/// ([`V2_NEEDS_RESET`]).
const V2_READY: &str = "v2_ready";
/// The index from before while it is detached ([`detach_legacy`]): only
/// inside that one transaction.
const RETIRED: &str = "session_words_retired";
/// The tables of the index from before once detached from it: plain tables
/// of this name and its own tables' endings, which no search, integrity
/// check or older hub reads as an index, emptied a few rows at a time and
/// dropped ([`Past::retire_legacy`]).
const DRAIN: &str = "session_words_drain";
/// The index from before's own tables (FTS5's), in the order their rows
/// are deleted once detached, and how many a statement deletes: few of
/// what a session said (up to `BODY_INDEXED` each), more of the rest.
/// `_idx` has no `rowid`.
const DRAIN_TABLES: &[(&str, &str, i64)] = &[
    ("_content", "DELETE FROM \"{t}\" WHERE rowid IN (SELECT rowid FROM \"{t}\" LIMIT ?1)", 4),
    ("_docsize", "DELETE FROM \"{t}\" WHERE rowid IN (SELECT rowid FROM \"{t}\" LIMIT ?1)", 1024),
    // Pages of the index, about 4 KB each.
    ("_data", "DELETE FROM \"{t}\" WHERE id IN (SELECT id FROM \"{t}\" LIMIT ?1)", 256),
    ("_idx", "DELETE FROM \"{t}\" WHERE (segid, term) IN (SELECT segid, term FROM \"{t}\" LIMIT ?1)", 1024),
];
/// `past_meta`'s key saying the index from before was left whole by the
/// last batch of a move (the tables of another were still to empty,
/// [`DRAIN`]): it is this hub's own, to detach next, never one an older
/// hub made again.
const V2_LEGACY_KEPT: &str = "v2_legacy_kept";

/// `past_meta`'s key saying every session is to be indexed again from its
/// entries, by the next batch of the move: an older hub wrote sessions the
/// new index never saw.
const V2_NEEDS_RESET: &str = "v2_needs_reset";

/// One session as the hub holds it: where it is and what its node said of it.
#[derive(Clone, Debug, Serialize)]
pub struct Held {
    pub node: NodeId,
    pub source: String,
    #[serde(flatten)]
    pub row: SessionRow,
    /// The hub holds all it says, so it is read and searched here.
    pub ingested: bool,
    /// Where the words searched for are, for a search.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    /// How well it matches the words searched for, for a search: SQLite's
    /// BM25, lower is better. A session found by a relaxed search (not
    /// every word, [`Past::scored_in`]) is moved past every one with every
    /// word, so it may be zero or more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relevance: Option<f64>,
    /// The Pill thread that went on from it, with its work history: its
    /// titles and short descriptions over time (`crate::registry`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<pill_proto::reads::SessionThread>,
}

/// What a node's frame did to the store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Taken {
    /// New or newer rows, written.
    pub written: usize,
    /// Rows at or below a version the hub holds, dropped.
    pub older: usize,
    /// Sessions whose entries are now all in.
    pub ingested: usize,
    /// Sessions the node could not read whole.
    pub unreadable: usize,
}

pub struct Past {
    conn: Mutex<Connection>,
    /// A second connection that only reads, for searches: in WAL a search
    /// never waits behind a node's frame being written.
    reader: Mutex<Reader>,
    /// Every session is in [`WORDS_V2`] and searches read it (the index
    /// from before may still be there to drop: [`Past::legacy_left`]).
    /// Set by the writer under both locks ([`Past::migrate_v2_batch`]), so
    /// a search never reads a table that is no longer there.
    v2_ready: AtomicBool,
    /// Every session is in [`WORDS_V2`] but the index from before is not
    /// dropped yet ([`V2_READY`] `'1'`): emptied and dropped a step at a
    /// time by [`Past::migrate_v2_batch`] ([`Past::retire_legacy`]).
    legacy_left: AtomicBool,
    /// Sessions kept before may still hold a secret in their row or words
    /// ([`Past::redact_batch`]).
    unredacted: AtomicBool,
    /// Set when the store is let go: the background migration stops.
    stop: Arc<AtomicBool>,
    /// Nodes whose sessions sent alone before were asked for again since the
    /// hub started: not looked through again for each frame.
    sending_bodies: Mutex<std::collections::HashSet<NodeId>>,
    /// The reads waiting on a node's page, by the node asked and the
    /// order's id: one node's page never answers another node's read.
    pages: Mutex<HashMap<(NodeId, String), oneshot::Sender<SessionPage>>>,
    next: AtomicU64,
}

/// The connection searches read with, and which index it reads: its
/// `temp.session_words_vocab` is over that index.
struct Reader {
    conn: Connection,
    /// Searches read [`WORDS_V2`].
    v2: bool,
    /// Its `temp.session_words_vocab` is over [`WORDS_V2`]: made again at
    /// the next read until it is.
    vocab_v2: bool,
}

impl Reader {
    /// Reads [`WORDS_V2`] from now on, statements prepared over the old
    /// index let go, and its vocabulary made over it ([`Reader::vocab_on_v2`]).
    fn use_v2(&mut self) {
        self.v2 = true;
        self.conn.flush_prepared_statement_cache();
        self.vocab_on_v2();
    }

    /// The vocabulary made over [`WORDS_V2`] (a temporary table, made with
    /// the connection briefly writable); `vocab_v2` set only once it is
    /// there, so a failure is tried again at the next read.
    fn vocab_on_v2(&mut self) {
        let made = self.conn.execute_batch(
            "PRAGMA query_only = 0;
             DROP TABLE IF EXISTS temp.session_words_vocab;
             CREATE VIRTUAL TABLE temp.session_words_vocab USING fts5vocab(main, session_words_v2, row);",
        );
        let _ = self.conn.execute_batch("PRAGMA query_only = 1;");
        match made {
            Ok(()) => self.vocab_v2 = true,
            Err(err) => eprintln!("pill-hub: Memory's word counts cannot be read from the new index yet: {err}"),
        }
    }
}

/// How far the move of every session's words to [`WORDS_V2`] is: how many
/// a batch moved, how many are left, and whether it is done: every session
/// moved, searches on the new index and the index from before dropped
/// (searches read the new one before that: [`Past::v2_ready`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MigrateV2Progress {
    pub migrated: usize,
    pub remaining: usize,
    pub ready: bool,
}

impl Drop for Past {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn sql(err: rusqlite::Error) -> String {
    err.to_string()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|at| at.as_millis() as i64).unwrap_or(0)
}

/// At most `most` bytes of `text`, cut where a character starts.
fn head(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut cut = most;
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    &text[..cut]
}

/// `part` on a line of its own after what `out` holds, as much of it as
/// keeps `out` within `most` bytes ([`cut_head`]).
/// Whether there is room left after.
fn push_within(out: &mut String, part: &str, most: usize) -> bool {
    let part = part.trim();
    if part.is_empty() {
        return out.len() < most;
    }
    if out.len() >= most {
        return false;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let room = most.saturating_sub(out.len());
    out.push_str(&cut_head(part, room));
    out.len() < most
}

/// The blocks a harness puts around what was said (its skills, its tools'
/// servers, who it is, who the user is, its reminders): what every session
/// of it says, so never what one is about.
const SCAFFOLDING: &[&str] = &["skills", "available_skills", "mcp_servers", "identity", "user_information", "system-reminder"];

/// The most bytes an opening tag's attributes take: a `<tag` with no `>`
/// soon after it, on its line, is prose, not a tag.
const TAG_ATTRIBUTES_MOST: usize = 200;

/// Where the first opening tag of `tag` is in `text` (`<tag>` or `<tag
/// with="attributes">`, its `>` on the same line within
/// [`TAG_ATTRIBUTES_MOST`] bytes), and where it ends.
fn open_tag(text: &str, tag: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(at) = text[from..].find('<').map(|at| from + at) {
        let rest = &text[at + 1..];
        if let Some(after) = rest.strip_prefix(tag) {
            match after.chars().next() {
                Some('>') => return Some((at, at + 1 + tag.len() + 1)),
                Some(c) if c.is_ascii_whitespace() && c != '\n' => {
                    let near = head(after, TAG_ATTRIBUTES_MOST);
                    if let Some(end) = near.find(['>', '\n']).filter(|&end| near.as_bytes()[end] == b'>') {
                        return Some((at, at + 1 + tag.len() + end + 1));
                    }
                }
                _ => {}
            }
        }
        from = at + 1;
    }
    None
}

/// `text` without the harness's scaffolding ([`SCAFFOLDING`]): each block
/// from its opening tag to its closing one left out. A block never closed
/// loses only its opening tag: what follows may be what was said. Text with
/// none is not copied.
pub fn strip_harness_scaffolding(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('<') || !SCAFFOLDING.iter().any(|tag| open_tag(text, tag).is_some()) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let next = SCAFFOLDING.iter().filter_map(|tag| open_tag(rest, tag).map(|(at, end)| (at, end, *tag))).min_by_key(|(at, _, _)| *at);
        let Some((at, end, tag)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..at]);
        let close = format!("</{tag}>");
        rest = match rest[end..].find(&close) {
            Some(closed) => &rest[end + closed + close.len()..],
            None => &rest[end..],
        };
    }
    std::borrow::Cow::Owned(out)
}

/// A session's first message as [`WORDS_V2`] holds it: its secrets redacted
/// before it is cut, so none is cut in half.
fn first_indexed(first: &str) -> String {
    head(strip_harness_scaffolding(&safe(first)).trim(), FIRST_INDEXED).to_owned()
}

/// The head of `text` that is indexed, at most `most` bytes: where some is
/// cut off, its secrets are redacted before it is, so none is cut in half
/// and kept (`https://user:…` with no `@`). Only [`CUT_SEEN`] bytes past the
/// cut are read for it, never the whole of a tool's output.
fn cut_head(text: &str, most: usize) -> std::borrow::Cow<'_, str> {
    if text.len() <= most {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(head(&safe(head(text, most + CUT_SEEN)), most).to_owned())
}

/// What of an entry is searched, in the index from before [`WORDS_V2`]:
/// what was said, thought and done.
fn words_of(entry: &PastEntry, out: &mut String) {
    for part in [&entry.text, &entry.thinking, &entry.action, &entry.tool, &entry.input, &entry.output, &entry.note].into_iter().flatten() {
        if out.len() >= BODY_INDEXED {
            return;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        let room = BODY_INDEXED.saturating_sub(out.len());
        out.push_str(&cut_head(part, room));
    }
}

/// What of an entry is searched: what was said (its text and note, the
/// harness's scaffolding left out) in `said`, at most [`SAID_INDEXED`];
/// the head of what was done (the tool, the action, and the first
/// [`DETAIL_FIELD_MOST`] bytes of the thinking, the input and the output,
/// each once its scaffolding is left out) in `detail`, at most
/// [`DETAIL_INDEXED`].
pub fn words_of_v2(entry: &PastEntry, said: &mut String, detail: &mut String) {
    said_of_v2([entry.text.as_deref(), entry.note.as_deref()], said);
    for part in [&entry.tool, &entry.action, &entry.thinking, &entry.input, &entry.output].into_iter().flatten() {
        if detail.len() >= DETAIL_INDEXED {
            break;
        }
        push_within(detail, &cut_head(strip_harness_scaffolding(part).trim(), DETAIL_FIELD_MOST), DETAIL_INDEXED);
    }
}

/// An entry's text and note into `said` ([`words_of_v2`]).
fn said_of_v2(parts: [Option<&str>; 2], said: &mut String) {
    for part in parts.into_iter().flatten() {
        if said.len() >= SAID_INDEXED {
            break;
        }
        push_within(said, &strip_harness_scaffolding(part), SAID_INDEXED);
    }
}

/// Of an entry, only what was said: read once what its tools did is all
/// indexed, so their input and output are never copied.
#[derive(serde::Deserialize)]
struct SaidOnly {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// A session's words read from its entries: what [`WORDS_V2`] holds of it
/// (`said`, `detail`) and, where the index from before is kept, its
/// `body`. How many entries were read: none, no entries are held.
struct EntryWords {
    said: String,
    detail: String,
    body: Option<String>,
    entries: usize,
}

/// Reads session `n`'s entries once, in order, until every index's room is
/// full or [`BODY_INDEXED`] bytes of them are read (a session of megabytes
/// of tools' output is never read whole). Once what its tools did fills
/// `detail` (and no index from before is kept), only what was said is
/// taken from each entry.
fn entry_words(conn: &Connection, n: i64, legacy: bool) -> Result<EntryWords, String> {
    let mut out = EntryWords { said: String::new(), detail: String::new(), body: legacy.then(String::new), entries: 0 };
    let mut all = conn.prepare_cached("SELECT entry FROM entry WHERE session = ?1 ORDER BY seq").map_err(sql)?;
    let mut rows = all.query(params![n]).map_err(sql)?;
    let mut read = 0usize;
    while let Some(r) = rows.next().map_err(sql)? {
        out.entries += 1;
        let full = out.said.len() >= SAID_INDEXED && out.detail.len() >= DETAIL_INDEXED && out.body.as_ref().is_none_or(|body| body.len() >= BODY_INDEXED);
        if full || read >= BODY_INDEXED {
            break;
        }
        let raw = r.get_ref(0).map_err(sql)?.as_str().map_err(|err| err.to_string())?;
        read += raw.len();
        if out.body.is_none() && out.detail.len() >= DETAIL_INDEXED {
            if let Ok(entry) = serde_json::from_str::<SaidOnly>(raw) {
                said_of_v2([entry.text.as_deref(), entry.note.as_deref()], &mut out.said);
            }
        } else if let Ok(entry) = serde_json::from_str::<PastEntry>(raw) {
            words_of_v2(&entry, &mut out.said, &mut out.detail);
            if let Some(body) = &mut out.body {
                words_of(&entry, body);
            }
        }
    }
    Ok(out)
}

/// `text` with its secrets redacted, as the store keeps it.
fn safe(text: &str) -> std::borrow::Cow<'_, str> {
    pill_record::redact::secrets(text)
}

/// Session `n`'s words in [`WORDS_V2`], in place of any there, their
/// secrets redacted.
fn put_v2(conn: &Connection, n: i64, title: &str, first: &str, said: &str, detail: &str) -> Result<(), String> {
    put_v2_redacted(conn, n, [&safe(title), &safe(first), &safe(said), &safe(detail)])
}

/// [`put_v2`] of a title, first message, `said` and `detail` redacted
/// already.
fn put_v2_redacted(conn: &Connection, n: i64, [title, first, said, detail]: [&str; 4]) -> Result<(), String> {
    conn.prepare_cached("DELETE FROM session_words_v2 WHERE rowid = ?1").map_err(sql)?.execute(params![n]).map_err(sql)?;
    conn.prepare_cached("INSERT INTO session_words_v2 (rowid, title, first, said, detail) VALUES (?1, ?2, ?3, ?4, ?5)")
        .map_err(sql)?
        .execute(params![n, title, first, said, detail])
        .map_err(sql)?;
    Ok(())
}

/// What [`WORDS_V2`] holds of session `n` from what the store holds: its
/// entries, or with none, what the index from before says it said (its
/// harness's scaffolding left out), or nothing.
fn v2_words_held(conn: &Connection, n: i64, legacy_body: Option<&str>) -> Result<(String, String), String> {
    let read = entry_words(conn, n, false)?;
    if read.entries > 0 {
        return Ok((read.said, read.detail));
    }
    let said = legacy_body.map(|body| head(strip_harness_scaffolding(body).trim(), SAID_INDEXED).to_owned()).unwrap_or_default();
    Ok((said, String::new()))
}

/// Whether a table is in the store.
fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?.exists([name])
}

/// Whether the tables of a detached index from before are still there
/// ([`DRAIN`]).
fn has_drain(conn: &Connection) -> rusqlite::Result<bool> {
    for (suffix, _, _) in DRAIN_TABLES {
        if has_table(conn, &format!("{DRAIN}{suffix}"))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the store refuses writes to an index's own tables
/// (`SQLITE_DBCONFIG_DEFENSIVE`): then the index from before cannot be
/// detached, only dropped whole.
fn defensive(conn: &Connection) -> Result<bool, String> {
    conn.db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE).map_err(sql)
}

/// The index from before detached from its tables, in `tx`, at once
/// whatever its size: renamed ([`RETIRED`]; already so, it is that one),
/// its own tables renamed to plain ones ([`DRAIN`]) and made again empty,
/// with only the two records that say how it is laid out (rows 1 and 10
/// of `_data`), and the index, now empty, dropped. Every commit before and
/// after is a whole store (`PRAGMA integrity_check`): no index is ever left
/// half emptied. Where there is none, nothing. Never while the tables of
/// another are still there, nor where the store refuses writes to an
/// index's own tables ([`defensive`]).
fn detach_legacy(tx: &Transaction<'_>) -> Result<(), String> {
    if !has_table(tx, RETIRED).map_err(sql)? {
        if !has_table(tx, "session_words").map_err(sql)? {
            return Ok(());
        }
        tx.execute_batch(&format!("ALTER TABLE session_words RENAME TO {RETIRED};")).map_err(sql)?;
    }
    let data = format!("{RETIRED}_data");
    let layout: Vec<(i64, Vec<u8>)> = if has_table(tx, &data).map_err(sql)? {
        tx.prepare(&format!("SELECT id, block FROM \"{data}\" WHERE id <= 10"))
            .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>())
            .map_err(sql)?
    } else {
        Vec::new()
    };
    for (suffix, _, _) in DRAIN_TABLES {
        let (own, plain) = (format!("{RETIRED}{suffix}"), format!("{DRAIN}{suffix}"));
        let made: Option<String> = tx.query_row("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1", [&own], |r| r.get(0)).optional().map_err(sql)?;
        let Some(made) = made else { continue };
        if has_table(tx, &plain).map_err(sql)? {
            return Err(format!("{plain} is there already: the index from before is detached only once the one before is gone"));
        }
        tx.execute_batch(&format!("ALTER TABLE \"{own}\" RENAME TO \"{plain}\"; {made};")).map_err(sql)?;
    }
    if !layout.is_empty() {
        let mut put = tx.prepare(&format!("INSERT INTO \"{data}\" (id, block) VALUES (?1, ?2)")).map_err(sql)?;
        for (id, block) in &layout {
            put.execute(params![id, block]).map_err(sql)?;
        }
    }
    tx.execute_batch(&format!("DROP TABLE {RETIRED};")).map_err(sql)?;
    tx.execute("DELETE FROM past_meta WHERE k = ?1", [V2_LEGACY_KEPT]).map_err(sql)?;
    Ok(())
}

/// Deletes rows of a detached index's tables ([`DRAIN_TABLES`]), a few at
/// a time, each dropped once empty, until `budget` from `began` is spent
/// (one statement at least) or none is left: whether none is.
fn drain_detached(tx: &Transaction<'_>, began: std::time::Instant, budget: Duration) -> Result<bool, String> {
    for (suffix, delete, chunk) in DRAIN_TABLES {
        let table = format!("{DRAIN}{suffix}");
        if !has_table(tx, &table).map_err(sql)? {
            continue;
        }
        let emptied = {
            let mut delete = tx.prepare(&delete.replace("{t}", &table)).map_err(sql)?;
            loop {
                if delete.execute(params![chunk]).map_err(sql)? == 0 {
                    break true;
                }
                if began.elapsed() >= budget {
                    break false;
                }
            }
        };
        if !emptied {
            return Ok(false);
        }
        tx.execute_batch(&format!("DROP TABLE \"{table}\";")).map_err(sql)?;
        if began.elapsed() >= budget {
            return Ok(!has_drain(tx).map_err(sql)?);
        }
    }
    Ok(true)
}

/// The session's columns `take_body` reads.
struct HeldBody {
    n: i64,
    version: u64,
    removed: bool,
    whole: Option<i64>,
    failed: bool,
    entries_of: Option<u64>,
    next: u64,
}

impl Past {
    /// Opens the store, and where its sessions' words are still in the
    /// index from before, moves them to [`WORDS_V2`] in the background, a
    /// batch at a time ([`Past::migrate_v2_batch`]): it opens at once
    /// however many sessions it holds, and searches read the index from
    /// before until the move is done. Beside it, secrets kept before are
    /// redacted ([`Past::redact_batch`]).
    pub fn open(path: &Path) -> Result<Arc<Past>, String> {
        let past = Self::open_without_background_migration(path)?;
        if !past.v2_ready.load(Ordering::Acquire) || past.legacy_left.load(Ordering::Acquire) || past.unredacted.load(Ordering::Acquire) {
            Self::migrate_in_background(&past);
        }
        Ok(past)
    }

    /// [`Past::open`] with no migration running by itself: whoever opens it
    /// moves the sessions with [`Past::migrate_v2_batch`], and redacts them
    /// with [`Past::redact_batch`].
    pub fn open_without_background_migration(path: &Path) -> Result<Arc<Past>, String> {
        let at = |err: rusqlite::Error| format!("{}: {err}", path.display());
        let mut conn = Connection::open(path).map_err(at)?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000;").map_err(at)?;
        // All of it or none: a store left half changed is never opened.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(at)?;
        tx.execute_batch(SCHEMA).map_err(at)?;
        for (column, add) in BODY_COLUMNS {
            let there: bool = tx
                .prepare("SELECT 1 FROM pragma_table_info('session') WHERE name = ?1")
                .and_then(|mut q| q.exists([column]))
                .map_err(at)?;
            if !there {
                tx.execute_batch(add).map_err(at)?;
            }
        }
        tx.execute_batch(NODE_INDEXES).map_err(at)?;
        let legacy = has_table(&tx, "session_words").map_err(at)?;
        let said: Option<String> = tx.query_row("SELECT v FROM past_meta WHERE k = ?1", [V2_READY], |r| r.get(0)).optional().map_err(at)?;
        tx.execute_batch(WORDS_V2).map_err(at)?;
        let retired = has_table(&tx, RETIRED).map_err(at)?;
        let drain = has_drain(&tx).map_err(at)?;
        // Moved, an index from before still to drop (or its detached
        // tables to empty): by the background move, a step at a time,
        // never here (dropping one of many gigabytes holds the writer for
        // minutes).
        let mut legacy_left = retired || drain;
        let ready = if said.as_deref() == Some("1") && legacy {
            // The index from before is there whole: this hub's own, left
            // for the next step, unless an older hub made it again after
            // the last was detached (and this hub did not keep it), or
            // wrote a session no batch moved. Then read as it was, and
            // moved again from every session's entries.
            let kept: bool = tx.query_row("SELECT 1 FROM past_meta WHERE k = ?1", [V2_LEGACY_KEPT], |_| Ok(true)).optional().map_err(at)?.unwrap_or(false);
            let probe_indexed = tx.prepare("SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'session_unmigrated_v2'").and_then(|mut q| q.exists([])).map_err(at)?;
            // One look-up by the index kept through `'1'`; a store an
            // older hub left at `'1'` without it is read through once.
            let probe = if probe_indexed { UNMOVED } else { "SELECT 1 FROM session WHERE removed = 0 AND indexed_v2 = 0 LIMIT 1" };
            let unmoved = tx.prepare(probe).and_then(|mut q| q.exists([])).map_err(at)?;
            if unmoved || (drain && !kept) {
                tx.execute("DELETE FROM past_meta WHERE k IN (?1, ?2)", [V2_READY, V2_LEGACY_KEPT]).map_err(at)?;
                tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '1')", [V2_NEEDS_RESET]).map_err(at)?;
                legacy_left = false;
                false
            } else {
                legacy_left = true;
                true
            }
        } else if said.as_deref() == Some("1") {
            // The index from before dropped, the store not told yet.
            if !legacy_left {
                tx.execute_batch("DROP INDEX IF EXISTS session_unmigrated_v2;").map_err(at)?;
                tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '2')", [V2_READY]).map_err(at)?;
            }
            true
        } else if said.as_deref() == Some("2") && legacy {
            // Dropped once, and there again: an older hub ran on this store
            // since and wrote sessions only there. Read as it was, and
            // moved again from every session's entries by the next batch
            // (here, the store opens at once).
            tx.execute("DELETE FROM past_meta WHERE k IN (?1, ?2)", [V2_READY, V2_LEGACY_KEPT]).map_err(at)?;
            tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '1')", [V2_NEEDS_RESET]).map_err(at)?;
            legacy_left = false;
            false
        } else if said.as_deref() == Some("2") {
            // An older hub let go of the index from before (`'2'`) while
            // its detached tables were still to empty: emptied now.
            true
        } else if !legacy {
            // A new store, or one from before any session's words were
            // indexed whole (only their titles and first messages): each
            // indexed again from its row. Their entries are not in yet, so
            // their nodes send them.
            tx.execute_batch("DROP TABLE IF EXISTS session_text;").map_err(at)?;
            let rows: Vec<(i64, String, String)> = tx
                .prepare("SELECT n, coalesce(json_extract(row, '$.title'), ''), coalesce(json_extract(row, '$.first'), '') FROM session WHERE removed = 0")
                .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>())
                .map_err(at)?;
            for (n, title, first) in rows {
                put_v2(&tx, n, &title, &first_indexed(&first), "", "").map_err(|err| format!("{}: {err}", path.display()))?;
            }
            tx.execute_batch("UPDATE session SET indexed_v2 = 1 WHERE indexed_v2 = 0;").map_err(at)?;
            tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '2')", [V2_READY]).map_err(at)?;
            true
        } else if !tx.prepare("SELECT 1 FROM session LIMIT 1").and_then(|mut q| q.exists([])).map_err(at)? {
            // The index from before, of no session: nothing to move.
            tx.execute_batch("DROP TABLE session_words;").map_err(at)?;
            tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '2')", [V2_READY]).map_err(at)?;
            true
        } else {
            false
        };
        // Whether every session kept is redacted by the rules as they are:
        // one look-up, by the index the first step makes.
        let by_rules: Option<String> = tx.query_row("SELECT v FROM past_meta WHERE k = ?1", [REDACT_RULES], |r| r.get(0)).optional().map_err(at)?;
        let unredacted = by_rules != Some(pill_record::redact::rules()) || {
            tx.execute_batch(UNREDACTED_INDEX).map_err(at)?;
            tx.prepare(UNREDACTED).and_then(|mut q| q.exists([1])).map_err(at)?
        };
        tx.commit().map_err(at)?;
        // Reads keep more of the index in memory, and sort in memory.
        conn.execute_batch("PRAGMA cache_size = -65536; PRAGMA temp_store = MEMORY;").map_err(at)?;
        let reader = Connection::open(path).map_err(at)?;
        // How many sessions hold each word, for which words of a question
        // tell most ([`Past::doc_freqs`]), over the index searches read.
        // Made after `temp_store` is set (setting it drops every temporary
        // table) and before the connection is read-only (a read-only one
        // makes no table, temporary or not); made again over the new index
        // when the move is done ([`Reader::use_v2`]).
        let words = if ready { "session_words_v2" } else { "session_words" };
        reader
            .execute_batch(&format!(
                "PRAGMA busy_timeout = 5000; PRAGMA cache_size = -65536; PRAGMA temp_store = MEMORY;
                 CREATE VIRTUAL TABLE IF NOT EXISTS temp.session_words_vocab USING fts5vocab(main, {words}, row);
                 PRAGMA query_only = 1;"
            ))
            .map_err(at)?;
        Ok(Arc::new(Past {
            conn: Mutex::new(conn),
            reader: Mutex::new(Reader { conn: reader, v2: ready, vocab_v2: ready }),
            v2_ready: AtomicBool::new(ready),
            legacy_left: AtomicBool::new(ready && legacy_left),
            unredacted: AtomicBool::new(unredacted),
            stop: Arc::new(AtomicBool::new(false)),
            sending_bodies: Mutex::new(Default::default()),
            pages: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        }))
    }

    /// Redacts the sessions kept before ([`Past::redact_batch`]) and moves
    /// them to [`WORDS_V2`], a batch of each at a time, pausing between,
    /// until every one is done. Holds the store only weakly, so
    /// letting the store go stops it (as does its stop flag).
    fn migrate_in_background(past: &Arc<Past>) {
        let weak = Arc::downgrade(past);
        let stop = past.stop.clone();
        let spawned = std::thread::Builder::new().name("pill-past-v2".into()).spawn(move || {
            let mut retry = MIGRATE_RETRY;
            loop {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let Some(past) = weak.upgrade() else { return };
                // Each goes on whether or not the other fails.
                let redacted = past.redact_batch(REDACT_BATCH).map_err(|err| format!("redacting secrets in Memory's past sessions: {err}"));
                let moved = past.migrate_v2_batch(MIGRATE_BATCH).map(|progress| progress.ready).map_err(|err| format!("moving Memory's past sessions to the new index: {err}"));
                let pause = match (redacted, moved) {
                    (Ok(true), Ok(true)) => return,
                    (Ok(_), Ok(_)) => {
                        retry = MIGRATE_RETRY;
                        MIGRATE_PAUSE
                    }
                    (redacted, moved) => {
                        for err in [redacted.err(), moved.err()].into_iter().flatten() {
                            eprintln!("pill-hub: {err} (again in {} s)", retry.as_secs());
                        }
                        let pause = retry;
                        retry = (retry * 2).min(MIGRATE_RETRY_MOST);
                        pause
                    }
                };
                drop(past);
                std::thread::sleep(pause);
            }
        });
        if let Err(err) = spawned {
            eprintln!("pill-hub: Memory's past sessions cannot be redacted and moved to the new index in the background: {err}");
        }
    }

    /// Whether every session's words are in [`WORDS_V2`] and searches read
    /// it (the index from before may still be there: [`Past::legacy_left`]).
    pub fn v2_ready(&self) -> bool {
        self.v2_ready.load(Ordering::Acquire)
    }

    /// Whether the index from before is still to be dropped, every session
    /// moved: the background move goes on until it is gone.
    pub fn legacy_left(&self) -> bool {
        self.legacy_left.load(Ordering::Acquire)
    }

    /// Moves up to `batch` sessions not yet in [`WORDS_V2`] there, the
    /// newest first, in one transaction: each from its entries, or with
    /// none, from what the index from before says it said; as many as fit
    /// in [`MIGRATE_BUDGET`], one at least. When none is left, the store
    /// says so and searches read the new index (a short hold of the reader);
    /// the index from before is left for the batches after, which empty it
    /// a step at a time and drop it ([`Past::retire_legacy`]): neither
    /// searches nor a node's frames wait on the drop. A store an older hub
    /// wrote since the move ([`V2_NEEDS_RESET`]) is moved again from the
    /// start.
    pub fn migrate_v2_batch(&self, batch: usize) -> Result<MigrateV2Progress, String> {
        self.migrate_v2_within(batch, MIGRATE_BUDGET)
    }

    /// [`Past::migrate_v2_batch`], each batch or step held to `budget`.
    fn migrate_v2_within(&self, batch: usize, budget: Duration) -> Result<MigrateV2Progress, String> {
        if self.v2_ready.load(Ordering::Acquire) {
            let ready = !self.legacy_left.load(Ordering::Acquire) || self.retire_legacy(budget)?;
            return Ok(MigrateV2Progress { migrated: 0, remaining: 0, ready });
        }
        let mut conn = self.conn();
        if self.v2_ready.load(Ordering::Acquire) {
            return Ok(MigrateV2Progress { migrated: 0, remaining: 0, ready: !self.legacy_left.load(Ordering::Acquire) });
        }
        let began = std::time::Instant::now();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(sql)?;
        let reset: bool = tx.query_row("SELECT 1 FROM past_meta WHERE k = ?1 AND v = '1'", [V2_NEEDS_RESET], |_| Ok(true)).optional().map_err(sql)?.unwrap_or(false);
        if reset {
            // Sessions an older hub wrote or changed are not in the new
            // index as they are: every one is moved again.
            tx.execute_batch("UPDATE session SET indexed_v2 = 0 WHERE removed = 0 AND indexed_v2 = 1;").map_err(sql)?;
            tx.execute("DELETE FROM past_meta WHERE k = ?1", [V2_NEEDS_RESET]).map_err(sql)?;
        }
        tx.execute_batch(UNMIGRATED_INDEX).map_err(sql)?;
        let picked: Vec<(i64, String, String)> = tx
            .prepare_cached(
                "SELECT n, coalesce(json_extract(row, '$.title'), ''), coalesce(json_extract(row, '$.first'), '') FROM session
                 WHERE removed = 0 AND indexed_v2 = 0 ORDER BY changed DESC LIMIT ?1",
            )
            .and_then(|mut q| q.query_map(params![batch as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>())
            .map_err(sql)?;
        let mut migrated = 0usize;
        for (n, title, first) in &picked {
            if migrated > 0 && began.elapsed() >= budget {
                break;
            }
            let legacy_body: Option<String> =
                tx.prepare_cached("SELECT body FROM session_words WHERE rowid = ?1").map_err(sql)?.query_row(params![n], |r| r.get(0)).optional().map_err(sql)?;
            let (said, detail) = v2_words_held(&tx, *n, legacy_body.as_deref())?;
            put_v2(&tx, *n, title, &first_indexed(first), &said, &detail)?;
            tx.prepare_cached("UPDATE session SET indexed_v2 = 1 WHERE n = ?1").map_err(sql)?.execute(params![n]).map_err(sql)?;
            migrated += 1;
        }
        let remaining: i64 = tx.query_row("SELECT count(*) FROM session WHERE removed = 0 AND indexed_v2 = 0", [], |r| r.get(0)).map_err(sql)?;
        if remaining > 0 {
            tx.commit().map_err(sql)?;
            return Ok(MigrateV2Progress { migrated, remaining: remaining as usize, ready: false });
        }
        tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '1')", [V2_READY]).map_err(sql)?;
        // The index from before detached at once (the store is never left
        // at `'1'` with it whole, but where the tables of another are
        // still to empty: then said to be this hub's own, detached next).
        // `session_unmigrated_v2` stays, empty, until it is gone.
        if has_drain(&tx).map_err(sql)? {
            if has_table(&tx, "session_words").map_err(sql)? {
                tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '1')", [V2_LEGACY_KEPT]).map_err(sql)?;
            }
        } else if !defensive(&tx)? {
            detach_legacy(&tx)?;
        }
        {
            // No search runs while the reader moves to the new index: none
            // reads the old one after this.
            let mut reader = self.reader.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            tx.commit().map_err(sql)?;
            // Never `v2_ready` without `legacy_left` to anyone looking.
            self.legacy_left.store(true, Ordering::Release);
            self.v2_ready.store(true, Ordering::Release);
            conn.flush_prepared_statement_cache();
            reader.use_v2();
        }
        // The index from before, by the batches after: none of it here.
        Ok(MigrateV2Progress { migrated, remaining: 0, ready: false })
    }

    /// One step of dropping the index from before, every session moved and
    /// searches on the new index, under the writer alone (searches go on
    /// meanwhile), held to `budget` (one statement at least): the rows of
    /// its detached tables ([`DRAIN`]) deleted a few at a time, each table
    /// dropped once empty; then an index from before still whole (an
    /// older hub's since, or one kept by the last batch) detached
    /// ([`detach_legacy`]) and emptied so in turn; once nothing of it is
    /// left, `session_unmigrated_v2` dropped and the store told
    /// ([`V2_READY`] `'2'`). Whether it is gone.
    ///
    /// Where the store refuses writes to an index's own tables
    /// ([`defensive`]), an index from before still whole is dropped whole
    /// instead. Any other failure is said, and the step tried again later.
    fn retire_legacy(&self, budget: Duration) -> Result<bool, String> {
        let mut conn = self.conn();
        if !self.legacy_left.load(Ordering::Acquire) {
            return Ok(true);
        }
        let began = std::time::Instant::now();
        let defensive = defensive(&conn)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(sql)?;
        if !drain_detached(&tx, began, budget)? {
            tx.commit().map_err(sql)?;
            return Ok(false);
        }
        if has_table(&tx, RETIRED).map_err(sql)? || has_table(&tx, "session_words").map_err(sql)? {
            if !defensive {
                detach_legacy(&tx)?;
                tx.commit().map_err(sql)?;
                return Ok(false);
            }
            eprintln!("pill-hub: Memory's index from before is dropped whole: this store refuses writes to an index's own tables");
            tx.execute_batch(&format!("DROP TABLE IF EXISTS {RETIRED}; DROP TABLE IF EXISTS session_words;")).map_err(sql)?;
        }
        tx.execute_batch("DROP INDEX IF EXISTS session_unmigrated_v2;").map_err(sql)?;
        tx.execute("DELETE FROM past_meta WHERE k = ?1", [V2_LEGACY_KEPT]).map_err(sql)?;
        tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, '2')", [V2_READY]).map_err(sql)?;
        tx.commit().map_err(sql)?;
        self.legacy_left.store(false, Ordering::Release);
        Ok(true)
    }

    /// Redacts the secrets of up to `batch` sessions kept before the store
    /// redacted them as they came ([`Past::take`]), the newest first, in one
    /// transaction: in the row's title and first message, and in the words
    /// of whichever index holds them. As many as fit in [`MIGRATE_BUDGET`],
    /// one at least; whether none is left. One looked at already is not
    /// looked at again, by this hub or after a restart, unless an older hub
    /// wrote it since or the rules changed ([`REDACT_RULES`]).
    pub fn redact_batch(&self, batch: usize) -> Result<bool, String> {
        if !self.unredacted.load(Ordering::Acquire) {
            return Ok(true);
        }
        let mut conn = self.conn();
        let began = std::time::Instant::now();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(sql)?;
        let by_rules: Option<String> = tx.query_row("SELECT v FROM past_meta WHERE k = ?1", [REDACT_RULES], |r| r.get(0)).optional().map_err(sql)?;
        let rules = pill_record::redact::rules();
        if by_rules.as_deref() != Some(rules.as_str()) {
            tx.execute_batch("UPDATE session SET redacted_of = NULL WHERE redacted_of IS NOT NULL;").map_err(sql)?;
            tx.execute("INSERT OR REPLACE INTO past_meta (k, v) VALUES (?1, ?2)", [REDACT_RULES, rules.as_str()]).map_err(sql)?;
        }
        tx.execute_batch(UNREDACTED_INDEX).map_err(sql)?;
        let legacy = has_table(&tx, "session_words").map_err(sql)?;
        let picked: Vec<(i64, String)> = tx
            .prepare_cached(UNREDACTED)
            .and_then(|mut q| q.query_map(params![batch as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>())
            .map_err(sql)?;
        for (at, (n, row)) in picked.iter().enumerate() {
            if at > 0 && began.elapsed() >= MIGRATE_BUDGET {
                break;
            }
            Self::redact_one(&tx, *n, row, legacy)?;
        }
        let left = tx.prepare_cached(UNREDACTED).and_then(|mut q| q.exists([1])).map_err(sql)?;
        tx.commit().map_err(sql)?;
        // Under the writer's lock still: nothing unredacted comes after.
        self.unredacted.store(left, Ordering::Release);
        Ok(!left)
    }

    /// Redacts session `n`, whose row is `row`, and says so. Only what
    /// changes is written.
    fn redact_one(tx: &Transaction<'_>, n: i64, row: &str, legacy: bool) -> Result<(), String> {
        // As JSON, not as a `SessionRow`: what another version of the hub
        // keeps in it stays.
        if let Ok(mut fields) = serde_json::from_str::<serde_json::Value>(row) {
            let mut changed = false;
            for name in ["title", "first"] {
                if let Some(serde_json::Value::String(text)) = fields.get_mut(name) {
                    if let std::borrow::Cow::Owned(redacted) = safe(text) {
                        (*text, changed) = (redacted, true);
                    }
                }
            }
            if changed {
                tx.prepare_cached("UPDATE session SET row = ?2 WHERE n = ?1").map_err(sql)?.execute(params![n, fields.to_string()]).map_err(sql)?;
            }
        }
        // Each text looked through once: only what changed is written.
        let redacted = |query: &str| -> Result<Option<[String; 4]>, String> {
            let kept: Option<[Option<String>; 4]> =
                tx.prepare_cached(query).map_err(sql)?.query_row(params![n], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?])).optional().map_err(sql)?;
            let Some(kept) = kept else { return Ok(None) };
            let mut changed = false;
            let texts = kept.map(|text| {
                let text = text.unwrap_or_default();
                match safe(&text) {
                    std::borrow::Cow::Owned(redacted) => {
                        changed = true;
                        redacted
                    }
                    std::borrow::Cow::Borrowed(_) => text,
                }
            });
            Ok(changed.then_some(texts))
        };
        if let Some([title, first, said, detail]) = redacted("SELECT title, first, said, detail FROM session_words_v2 WHERE rowid = ?1")? {
            put_v2_redacted(tx, n, [&title, &first, &said, &detail])?;
        }
        if legacy {
            if let Some([title, first, body, _]) = redacted("SELECT title, first, body, NULL FROM session_words WHERE rowid = ?1")? {
                tx.prepare_cached("UPDATE session_words SET title = ?2, first = ?3, body = ?4 WHERE rowid = ?1")
                    .map_err(sql)?
                    .execute(params![n, title, first, body])
                    .map_err(sql)?;
            }
        }
        tx.prepare_cached(&format!("UPDATE session SET redacted_of = {REDACTED} WHERE n = ?1")).map_err(sql)?.execute(params![n]).map_err(sql)?;
        Ok(())
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The reader, over the index searches read now.
    fn reader(&self) -> std::sync::MutexGuard<'_, Reader> {
        let mut reader = self.reader.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !reader.v2 && self.v2_ready.load(Ordering::Acquire) {
            reader.use_v2();
        } else if reader.v2 && !reader.vocab_v2 {
            reader.vocab_on_v2();
        }
        reader
    }

    /// A node that sends entries now: the sessions it sent alone before are
    /// asked for again, whole.
    ///
    /// Once per node while the hub runs, as [`Past::take`] does it: a node
    /// asked already is not asked again on each hello it says, so a node
    /// dialling again and again takes neither the writer's lock nor a write.
    pub fn sends_bodies(&self, node: &NodeId) -> Result<usize, String> {
        if self.sending_bodies.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(node) {
            return Ok(0);
        }
        let asked = self.conn().execute(ASK_BODIES_AGAIN, params![node.as_str()]).map_err(sql)?;
        self.sending_bodies.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone());
        Ok(asked)
    }

    /// Takes a frame a node sent. A row is written only when its version is
    /// above the one the hub holds for that session; entries only when they
    /// are of the version the hub holds and go on from where the last left
    /// off, or from the entries of the version they name as their base. The
    /// source's version is the highest the hub has taken. A row's title and
    /// first message, and every word indexed, are kept with their secrets
    /// redacted.
    pub fn take(&self, node: &NodeId, frame: &SessionsFrame) -> Result<Taken, String> {
        let mut conn = self.conn();
        // Read under the writer's lock: the migration's last batch changes
        // it only under that lock too.
        let legacy = !self.v2_ready.load(Ordering::Acquire);
        let tx = conn.transaction().map_err(sql)?;
        let mut taken = Taken::default();
        let mut highest = 0u64;
        // A node from before sends no entries: its sessions hold nothing back.
        let body_of_new: Option<i64> = if frame.bodies.is_some() { None } else { Some(NO_BODY) };
        // It sends entries now: what it sent alone before is asked for
        // again, once, unless its hello said so already.
        if frame.bodies.is_some() && self.sending_bodies.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone()) {
            tx.execute(ASK_BODIES_AGAIN, params![node.as_str()]).map_err(sql)?;
        }
        {
            let mut held = tx
                .prepare_cached("SELECT n, version, body, removed FROM session WHERE node = ?1 AND source = ?2 AND id = ?3")
                .map_err(sql)?;
            let mut put = tx
                .prepare_cached(
                    "INSERT INTO session (node, source, id, version, removed, row, changed, body, body_error, indexed_v2, redacted_of)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, 1, CASE WHEN ?5 = 0 THEN -?4 - 1 ELSE ?4 END)
                     ON CONFLICT (node, source, id) DO UPDATE SET version = excluded.version, removed = excluded.removed,
                     row = excluded.row, changed = excluded.changed, body = excluded.body, body_error = NULL, indexed_v2 = 1, redacted_of = excluded.redacted_of RETURNING n",
                )
                .map_err(sql)?;
            let mut said_v2 = tx.prepare_cached("SELECT said, detail FROM session_words_v2 WHERE rowid = ?1").map_err(sql)?;
            let mut forget_entries =
                tx.prepare_cached("UPDATE session SET entries_of = NULL, body_next = 0, body_tries = 0 WHERE n = ?1").map_err(sql)?;
            let mut drop_entries = tx.prepare_cached("DELETE FROM entry WHERE session = ?1").map_err(sql)?;
            let mut no_body = tx.prepare_cached("UPDATE session SET body = ?2 WHERE n = ?1").map_err(sql)?;
            for row in &frame.rows {
                highest = highest.max(row.version);
                let before: Option<(i64, u64, Option<i64>, bool)> = held
                    .query_row(params![node.as_str(), frame.source, row.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .optional()
                    .map_err(sql)?;
                // What the version before said stays found until the new
                // one's entries are all in: its title and first message are
                // the new row's, what was said and done the old one's.
                let (mut body, mut said, mut detail) = (String::new(), String::new(), String::new());
                if let Some((n, version, whole, _)) = before {
                    if version >= row.version {
                        // Sent again by a node that sends no entries: it
                        // holds nothing back from now.
                        if version == row.version && whole.is_none() && body_of_new == Some(NO_BODY) {
                            no_body.execute(params![n, NO_BODY]).map_err(sql)?;
                        }
                        taken.older += 1;
                        continue;
                    }
                    if legacy {
                        body = tx
                            .prepare_cached("SELECT body FROM session_words WHERE rowid = ?1")
                            .map_err(sql)?
                            .query_row(params![n], |r| r.get::<_, String>(0))
                            .optional()
                            .map_err(sql)?
                            .unwrap_or_default();
                        tx.prepare_cached("DELETE FROM session_words WHERE rowid = ?1").map_err(sql)?.execute(params![n]).map_err(sql)?;
                    }
                    if !row.removed {
                        match said_v2.query_row(params![n], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional().map_err(sql)? {
                            Some(kept) => (said, detail) = kept,
                            // Not moved yet: what it said, from what the store holds.
                            None => (said, detail) = v2_words_held(&tx, n, legacy.then_some(body.as_str()))?,
                        }
                    }
                    tx.prepare_cached("DELETE FROM session_words_v2 WHERE rowid = ?1").map_err(sql)?.execute(params![n]).map_err(sql)?;
                    if row.removed {
                        drop_entries.execute(params![n]).map_err(sql)?;
                        forget_entries.execute(params![n]).map_err(sql)?;
                    }
                }
                let row = &SessionRow { title: safe(&row.title).into_owned(), first: safe(&row.first).into_owned(), ..row.clone() };
                let text = serde_json::to_string(row).map_err(|err| err.to_string())?;
                let whole = if row.removed { None } else { body_of_new };
                let n: i64 = put
                    .query_row(params![node.as_str(), frame.source, row.id, row.version, row.removed, text, row.changed, whole], |r| r.get(0))
                    .map_err(sql)?;
                if !row.removed {
                    put_v2(&tx, n, &row.title, &first_indexed(&row.first), &said, &detail)?;
                    if legacy {
                        tx.prepare_cached("INSERT INTO session_words (rowid, title, first, body) VALUES (?1, ?2, ?3, ?4)")
                            .map_err(sql)?
                            .execute(params![n, row.title, row.first, safe(&body)])
                            .map_err(sql)?;
                    }
                }
                taken.written += 1;
            }
        }
        for body in frame.bodies.iter().flatten() {
            match Self::take_body(&tx, node, &frame.source, body, legacy)? {
                Some(true) => taken.ingested += 1,
                Some(false) => taken.unreadable += 1,
                None => {}
            }
        }
        tx.execute(
            "INSERT INTO source_version (node, source, version) VALUES (?1, ?2, ?3)
             ON CONFLICT (node, source) DO UPDATE SET version = max(version, excluded.version)",
            params![node.as_str(), frame.source, highest],
        )
        .map_err(sql)?;
        tx.commit().map_err(sql)?;
        Ok(taken)
    }

    /// Takes a part of a session's entries: whether the session is now held
    /// whole (`Some(true)`), could not be read whole (`Some(false)`), or
    /// neither. `legacy`: the index from before is kept up to date too.
    fn take_body(tx: &Transaction<'_>, node: &NodeId, source: &str, body: &SessionBody, legacy: bool) -> Result<Option<bool>, String> {
        let held = tx
            .prepare_cached(
                "SELECT n, version, removed, body, body_error IS NOT NULL, entries_of, body_next FROM session WHERE node = ?1 AND source = ?2 AND id = ?3",
            )
            .map_err(sql)?
            .query_row(params![node.as_str(), source, body.id], |r| {
                Ok(HeldBody {
                    n: r.get(0)?,
                    version: r.get(1)?,
                    removed: r.get(2)?,
                    whole: r.get(3)?,
                    failed: r.get(4)?,
                    entries_of: r.get(5)?,
                    next: r.get(6)?,
                })
            })
            .optional()
            .map_err(sql)?;
        let Some(held) = held else {
            return Ok(None);
        };
        let n = held.n;
        // Of another version, of a removed session, or held whole already:
        // nothing to take. One its node could not read is taken again.
        if held.removed || held.version != body.version || (held.whole == Some(held.version as i64) && !held.failed) {
            return Ok(None);
        }
        if let Some(error) = &body.error {
            // Not readable whole: read from its node when opened, and asked
            // for again later.
            tx.prepare_cached("DELETE FROM entry WHERE session = ?1").map_err(sql)?.execute(params![n]).map_err(sql)?;
            tx.prepare_cached(
                "UPDATE session SET body = ?2, entries_of = NULL, body_next = 0, body_error = ?3, body_tries = body_tries + 1, body_tried_at = ?4 WHERE n = ?1",
            )
            .map_err(sql)?
            .execute(params![n, held.version as i64, error, now_ms()])
            .map_err(sql)?;
            return Ok(Some(false));
        }
        let goes_on = match body.base {
            // The first part of a version: from its start, or on from the
            // entries of the version it names.
            _ if body.from == 0 => true,
            Some(base) => held.entries_of == Some(base) && held.next >= body.from,
            // A later part: on from where the last left off.
            None => held.entries_of == Some(body.version) && held.next == body.from,
        };
        if !goes_on {
            // Out of its order, or on from entries the hub does not hold:
            // the session is sent again from its start after the next
            // reconnect.
            return Ok(None);
        }
        tx.prepare_cached("DELETE FROM entry WHERE session = ?1 AND seq >= ?2").map_err(sql)?.execute(params![n, body.from as i64]).map_err(sql)?;
        {
            let mut put = tx.prepare_cached("INSERT INTO entry (session, seq, entry) VALUES (?1, ?2, ?3)").map_err(sql)?;
            for (at, entry) in body.entries.iter().enumerate() {
                let text = serde_json::to_string(entry).map_err(|err| err.to_string())?;
                put.execute(params![n, body.from + at as u64, text]).map_err(sql)?;
            }
        }
        let next = body.from + body.entries.len() as u64;
        // Until it is whole the session is not held whole, even if the last
        // try failed.
        tx.prepare_cached("UPDATE session SET entries_of = ?2, body_next = ?3, body = NULL, body_error = NULL WHERE n = ?1")
            .map_err(sql)?
            .execute(params![n, body.version as i64, next])
            .map_err(sql)?;
        if !body.done {
            return Ok(None);
        }
        // All in: what it says is indexed with its title and first message.
        let words = entry_words(tx, n, legacy)?;
        let updated = tx
            .prepare_cached("UPDATE session_words_v2 SET said = ?2, detail = ?3 WHERE rowid = ?1")
            .map_err(sql)?
            .execute(params![n, safe(&words.said), safe(&words.detail)])
            .map_err(sql)?;
        if updated == 0 {
            // Its row came before the store kept the new index, and has not
            // been moved yet: indexed whole now, with its row's title.
            let (title, first): (String, String) = tx
                .query_row("SELECT coalesce(json_extract(row, '$.title'), ''), coalesce(json_extract(row, '$.first'), '') FROM session WHERE n = ?1", params![n], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .map_err(sql)?;
            put_v2(tx, n, &title, &first_indexed(&first), &words.said, &words.detail)?;
        }
        if let Some(body) = &words.body {
            tx.prepare_cached("UPDATE session_words SET body = ?2 WHERE rowid = ?1").map_err(sql)?.execute(params![n, safe(body)]).map_err(sql)?;
        }
        tx.prepare_cached(&format!("UPDATE session SET body = ?2, body_tries = 0, body_tried_at = NULL, indexed_v2 = 1, {REDACTED_WHOLE} WHERE n = ?1"))
            .map_err(sql)?
            .execute(params![n, held.version as i64])
            .map_err(sql)?;
        Ok(Some(true))
    }

    /// The last version the hub holds whole of each of a node's sources, for
    /// its welcome: up to just before the first session whose entries are
    /// not all in. One its node could not read holds nothing back: it is
    /// asked for by itself ([`Past::retries`]).
    pub fn versions(&self, node: &NodeId) -> Vec<SourceHave> {
        let conn = self.conn();
        let Ok(mut query) = conn.prepare_cached(VERSIONS) else {
            return Vec::new();
        };
        query
            .query_map(params![node.as_str()], |r| Ok(SourceHave { source: r.get(0)?, version: r.get::<_, i64>(1)?.max(0) as u64 }))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The sessions of a node it could not read whole and that are due to
    /// be tried again: after a minute, doubled for each try, up to six
    /// hours.
    pub fn retries(&self, node: &NodeId) -> Vec<SourceRetry> {
        self.retries_at(node, now_ms())
    }

    fn retries_at(&self, node: &NodeId, now: i64) -> Vec<SourceRetry> {
        let conn = self.conn();
        let Ok(mut query) = conn.prepare_cached(RETRIES) else {
            return Vec::new();
        };
        let due: Vec<(String, String)> = query
            .query_map(params![node.as_str()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))
            .map(|rows| {
                rows.filter_map(Result::ok)
                    .filter(|(_, _, tries, at)| {
                        let wait = RETRY_FIRST_MS.saturating_mul(1 << (tries.saturating_sub(1)).clamp(0, 20)).min(RETRY_MOST_MS);
                        at.saturating_add(wait) <= now
                    })
                    .map(|(source, id, _, _)| (source, id))
                    .collect()
            })
            .unwrap_or_default();
        let mut retries: Vec<SourceRetry> = Vec::new();
        for (source, id) in due {
            match retries.last_mut() {
                Some(last) if last.source == source => last.sessions.push(id),
                _ => retries.push(SourceRetry { source, sessions: vec![id] }),
            }
        }
        retries
    }

    /// How many sessions of a source the hub holds whole, and how many its
    /// node could not read whole.
    pub fn ingested(&self, node: &NodeId, source: &str) -> (u64, u64) {
        self.conn()
            .query_row(
                "SELECT coalesce(sum(body = version AND body_error IS NULL), 0), coalesce(sum(body = version AND body_error IS NOT NULL), 0)
                 FROM session WHERE node = ?1 AND source = ?2 AND removed = 0",
                params![node.as_str(), source],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0, 0))
    }

    /// A source is no longer read: the hub forgets its rows and entries.
    /// The sessions stay where they are.
    pub fn forget(&self, node: &NodeId, source: &str) -> Result<(), String> {
        let mut conn = self.conn();
        let legacy = !self.v2_ready.load(Ordering::Acquire);
        let tx = conn.transaction().map_err(sql)?;
        tx.execute(
            "DELETE FROM session_words_v2 WHERE rowid IN (SELECT n FROM session WHERE node = ?1 AND source = ?2)",
            params![node.as_str(), source],
        )
        .map_err(sql)?;
        if legacy {
            tx.execute(
                "DELETE FROM session_words WHERE rowid IN (SELECT n FROM session WHERE node = ?1 AND source = ?2)",
                params![node.as_str(), source],
            )
            .map_err(sql)?;
        }
        tx.execute(
            "DELETE FROM entry WHERE session IN (SELECT n FROM session WHERE node = ?1 AND source = ?2)",
            params![node.as_str(), source],
        )
        .map_err(sql)?;
        tx.execute("DELETE FROM session WHERE node = ?1 AND source = ?2", params![node.as_str(), source]).map_err(sql)?;
        tx.execute("DELETE FROM source_version WHERE node = ?1 AND source = ?2", params![node.as_str(), source]).map_err(sql)?;
        tx.commit().map_err(sql)
    }

    /// A session as it is given back: its title and first message redacted
    /// here too, for one [`Past::redact_batch`] has not come to yet.
    fn held(node: String, source: String, row: String, ingested: bool, snippet: Option<String>) -> Option<Held> {
        let mut row: SessionRow = serde_json::from_str(&row).ok()?;
        for text in [&mut row.title, &mut row.first] {
            if let std::borrow::Cow::Owned(redacted) = safe(text) {
                *text = redacted;
            }
        }
        Some(Held { node: NodeId::parse(&node).ok()?, source, row, ingested, snippet, relevance: None, thread: None })
    }

    /// One session, removed or not.
    pub fn row(&self, node: &NodeId, source: &str, id: &str) -> Option<Held> {
        let conn = self.conn();
        conn.query_row(
            "SELECT node, source, row, body = version AND body_error IS NULL FROM session WHERE node = ?1 AND source = ?2 AND id = ?3",
            params![node.as_str(), source, id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, Option<bool>>(3)?.unwrap_or(false))),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|(node, source, row, ingested)| Self::held(node, source, row, ingested, None))
    }

    /// Sessions that are there: with no words, all of them, newest first;
    /// with words, those whose title, first message or anything they say has
    /// every one of them, the most relevant first (BM25), with the newest few
    /// of them kept besides so a fresh one is never buried under older,
    /// longer ones ([`pick_hits`]). On one node or one source of it when
    /// given. The words are searched once ([`Past::scored`]); only those
    /// picked are read ([`Past::hydrate`]).
    pub fn find(&self, words: &str, node: Option<&NodeId>, source: Option<&str>, limit: u32) -> Result<Vec<Held>, String> {
        if words.split_whitespace().next().is_none() {
            let reader = self.reader();
            let conn = &reader.conn;
            let node = node.map(|node| node.to_string());
            let mut found = Vec::new();
            let mut query = conn
                .prepare_cached(
                    "SELECT node, source, row, body = version AND body_error IS NULL FROM session
                     WHERE removed = 0 AND (?1 IS NULL OR node = ?1) AND (?2 IS NULL OR source = ?2)
                     ORDER BY changed DESC LIMIT ?3",
                )
                .map_err(sql)?;
            let mut rows = query.query(params![node, source, limit]).map_err(sql)?;
            while let Some(r) = rows.next().map_err(sql)? {
                let ingested = r.get::<_, Option<bool>>(3).map_err(sql)?.unwrap_or(false);
                if let Some(held) = Self::held(r.get(0).map_err(sql)?, r.get(1).map_err(sql)?, r.get(2).map_err(sql)?, ingested, None) {
                    found.push(held);
                }
            }
            return Ok(found);
        }
        let hits = self.scored(words, node, source)?;
        Ok(self.hydrate(&pick_hits(hits, limit as usize), words)?.into_iter().map(|(_, held)| held).collect())
    }

    /// Sessions that have all of `words` (each as [`fts_match_query`]
    /// matches it, in its title, first message or anything it says), with
    /// their relevance and time: no row, text or snippet read, so a word in
    /// thousands of sessions stays cheap. At most the [`SCORED_REL_MOST`]
    /// most relevant and the [`SCORED_REC_MOST`] newest of them; where
    /// fewer than [`SCORED_RELAX_BELOW`] have every word of three or more,
    /// those of up to [`RELAXED_QUERIES_MOST`] relaxed searches besides,
    /// as many again each, ranked after them ([`Past::scored_in`]). In no
    /// order.
    pub fn scored(&self, words: &str, node: Option<&NodeId>, source: Option<&str>) -> Result<Vec<Scored>, String> {
        self.scored_in(words, node, source, &TimeRange::ALWAYS)
    }

    /// [`Self::scored`], held to the sessions that went on in `range`: from
    /// their start (none known: their last change) to their last change.
    pub fn scored_in(&self, words: &str, node: Option<&NodeId>, source: Option<&str>, range: &TimeRange) -> Result<Vec<Scored>, String> {
        let Some(matching) = fts_match_query(words) else {
            return Ok(Vec::new());
        };
        let node = node.map(|node| node.to_string());
        let reader = self.reader();
        let (table, relevance) = if reader.v2 { ("session_words_v2", RELEVANCE_V2) } else { ("session_words", RELEVANCE) };
        // One pass over the matches, in the index's own order: no sort in
        // SQLite, each kept or let go as it streams by.
        let mut query = reader
            .conn
            .prepare_cached(&format!(
                "SELECT s.n, {relevance}, s.changed
                 FROM {table} w JOIN session s ON s.n = w.rowid
                 WHERE {table} MATCH ?1 AND s.removed = 0 AND (?2 IS NULL OR s.node = ?2) AND (?3 IS NULL OR s.source = ?3) AND {}",
                in_range(4, 5)
            ))
            .map_err(sql)?;
        let mut matched = |matching: &str| -> Result<Vec<Scored>, String> {
            let mut rows = query.query(params![matching, node, source, range.after, range.before]).map_err(sql)?;
            let mut kept = Kept::new(SCORED_REL_MOST, SCORED_REC_MOST);
            while let Some(r) = rows.next().map_err(sql)? {
                kept.offer(Scored { n: r.get(0).map_err(sql)?, relevance: r.get::<_, Option<f64>>(1).map_err(sql)?.unwrap_or(0.0), changed: r.get(2).map_err(sql)? });
            }
            Ok(kept.into_hits())
        };
        let strict = matched(&matching)?;
        let clauses = match_clauses(words);
        if strict.len() >= SCORED_RELAX_BELOW || clauses.len() < 3 {
            return Ok(strict);
        }
        // Few sessions hold every word of a longer search (a question
        // asked in other words than were said): those holding its rarest
        // word and any of the next few, and the same without that word.
        // Where they cannot be (the word counts not made yet, say), the
        // sessions with every word are the answer, never a failure.
        let temporal = crate::calendar::temporal_words(words);
        let relax = || -> Result<Vec<Scored>, String> {
            let mut counted: Vec<(MatchClause, u64)> = Vec::with_capacity(clauses.len());
            for clause in clauses {
                let df = clause_df(&reader.conn, &clause)?;
                counted.push((clause, df));
            }
            // By number: ties come out in one order every time.
            let mut relaxed: std::collections::BTreeMap<i64, Scored> = std::collections::BTreeMap::new();
            let mut held: std::collections::HashSet<i64> = strict.iter().map(|hit| hit.n).collect();
            for (n, query) in relaxed_queries(counted, &temporal).iter().enumerate() {
                if n > 0 && !query.always && held.len() >= SCORED_RELAX_BELOW {
                    continue;
                }
                for hit in matched(&query.matching)? {
                    held.insert(hit.n);
                    relaxed.entry(hit.n).and_modify(|best| best.relevance = best.relevance.min(hit.relevance)).or_insert(hit);
                }
            }
            Ok(relaxed.into_values().collect())
        };
        match relax() {
            Ok(relaxed) => Ok(merged_relaxed(strict, relaxed)),
            Err(why) => {
                eprintln!("pill-hub: Memory's search for fewer of the words could not run, the sessions with all of them are kept: {why}");
                Ok(strict)
            }
        }
    }

    /// Where each of `hits` is, as much as a search must know to hold it
    /// to who may read it and to a project (its node, source, id and
    /// time; no row or text read), looked up by number. One gone since is
    /// left out.
    pub fn probes(&self, hits: &[Scored]) -> Result<Vec<(Scored, Held)>, String> {
        let reader = self.reader();
        let mut one = reader.conn.prepare_cached("SELECT node, source, id FROM session WHERE n = ?1 AND removed = 0").map_err(sql)?;
        let mut out = Vec::with_capacity(hits.len());
        for hit in hits {
            let found = one.query_row(params![hit.n], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).optional().map_err(sql)?;
            let Some((node, source, id)) = found else { continue };
            let Ok(node) = NodeId::parse(&node) else { continue };
            let row = SessionRow { id, changed: hit.changed, ..SessionRow::default() };
            out.push((*hit, Held { node, source, row, ingested: false, snippet: None, relevance: Some(hit.relevance), thread: None }));
        }
        Ok(out)
    }

    /// The sessions `picked` (`(n, relevance)`), in that order, each by its
    /// number with
    /// its row and a snippet of where it says `words` ([`snippet_of`]):
    /// read by number alone, with no second search. One gone since is
    /// left out.
    pub fn hydrate(&self, picked: &[(i64, f64)], words: &str) -> Result<Vec<(i64, Held)>, String> {
        let terms = query_terms(words);
        let reader = self.reader();
        let v2 = reader.v2;
        let mut one = reader
            .conn
            .prepare_cached(if v2 {
                "SELECT s.node, s.source, s.row, s.body = s.version AND s.body_error IS NULL, w.title, w.first, w.said, w.detail
                 FROM session s LEFT JOIN session_words_v2 w ON w.rowid = s.n WHERE s.n = ?1 AND s.removed = 0"
            } else {
                "SELECT s.node, s.source, s.row, s.body = s.version AND s.body_error IS NULL, w.title, w.first, w.body, NULL
                 FROM session s LEFT JOIN session_words w ON w.rowid = s.n WHERE s.n = ?1 AND s.removed = 0"
            })
            .map_err(sql)?;
        let mut found = Vec::with_capacity(picked.len());
        for &(n, relevance) in picked {
            let read = one
                .query_row(params![n], |r| {
                    let ingested = r.get::<_, Option<bool>>(3)?.unwrap_or(false);
                    let (title, first, said, detail) =
                        (r.get::<_, Option<String>>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?, r.get::<_, Option<String>>(7)?);
                    let snippet = if terms.is_empty() {
                        None
                    } else {
                        snippet_with_detail(&terms, [said.as_deref(), first.as_deref(), title.as_deref()], detail.as_deref())
                    };
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, ingested, snippet))
                })
                .optional()
                .map_err(sql)?;
            if let Some((node, source, row, ingested, snippet)) = read {
                if let Some(mut held) = Self::held(node, source, row, ingested, snippet) {
                    held.relevance = (!terms.is_empty()).then_some(relevance);
                    found.push((n, held));
                }
            }
        }
        Ok(found)
    }

    /// What a session said whole, as it is indexed (its title and its
    /// `said` words: messages and notes, the harness's scaffolding left
    /// out), for Memory to cut a passage from (`tiers::passage`): its first
    /// 512 Ki characters at most, never a whole multi-megabyte session.
    /// None for a session that is not there, removed, or holds no words
    /// yet.
    ///
    /// What is read from disk is bounded by what is kept, not by `substr`
    /// (SQLite reads a value whole before it cuts it): `said` is kept to
    /// [`SAID_INDEXED`] when it is indexed, and the index from before
    /// [`WORDS_V2`], read only until the migration ends, to
    /// [`BODY_INDEXED`].
    ///
    /// Both are redacted whole, so a passage cut from them never opens
    /// partway through a secret.
    pub fn said_text(&self, node: &NodeId, source: &str, id: &str) -> Result<Option<(String, String)>, String> {
        let reader = self.reader();
        let query = if reader.v2 {
            "SELECT w.title, substr(w.said, 1, 524288) FROM session s JOIN session_words_v2 w ON w.rowid = s.n WHERE s.node = ?1 AND s.source = ?2 AND s.id = ?3 AND s.removed = 0"
        } else {
            "SELECT w.title, substr(w.body, 1, 524288) FROM session s JOIN session_words w ON w.rowid = s.n WHERE s.node = ?1 AND s.source = ?2 AND s.id = ?3 AND s.removed = 0"
        };
        let found: Option<(Option<String>, Option<String>)> = reader
            .conn
            .prepare_cached(query)
            .map_err(sql)?
            .query_row(params![node.as_str(), source, id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(sql)?;
        // Redacted with the reader let go: no search waits on it.
        drop(reader);
        Ok(found.and_then(|(title, said)| {
            let said = said.filter(|s| !s.trim().is_empty())?;
            Some((safe(&title.unwrap_or_default()).into_owned(), safe(&said).into_owned()))
        }))
    }

    /// The newest `limit` sessions that are there, as a search with no
    /// words finds them: no relevance, newest first.
    pub fn newest(&self, limit: usize) -> Result<Vec<Scored>, String> {
        self.newest_in(limit, &TimeRange::ALWAYS)
    }

    /// [`Self::newest`] of the sessions that went on in `range`
    /// ([`Self::scored_in`]).
    pub fn newest_in(&self, limit: usize, range: &TimeRange) -> Result<Vec<Scored>, String> {
        let reader = self.reader();
        let mut query = reader
            .conn
            .prepare_cached(&format!("SELECT s.n, s.changed FROM session s WHERE s.removed = 0 AND {} ORDER BY s.changed DESC LIMIT ?1", in_range(2, 3)))
            .map_err(sql)?;
        let rows = query.query_map(params![limit as i64, range.after, range.before], |r| Ok(Scored { n: r.get(0)?, relevance: 0.0, changed: r.get(1)? })).map_err(sql)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(sql)
    }

    /// How many sessions hold each of `words` as a word (none: `0`), as the
    /// index counts them: a rarer word tells more of what a question is
    /// about. A word the index splits (`boat.dev`) counts as its rarest
    /// part. One look-up per word, no search.
    pub fn doc_freqs(&self, words: &[String]) -> Result<HashMap<String, u64>, String> {
        let reader = self.reader();
        let mut one = reader.conn.prepare_cached("SELECT doc FROM temp.session_words_vocab WHERE term = ?1").map_err(sql)?;
        let mut out = HashMap::new();
        let mut count = |term: &str| -> Result<u64, String> { Ok(one.query_row(params![term], |r| r.get::<_, i64>(0)).optional().map_err(sql)?.unwrap_or(0).max(0) as u64) };
        for word in words {
            let mut docs: Option<u64> = None;
            for (_, _, token) in tokens(word) {
                // A plural none holds as written is counted as its stem
                // (`webhooks` as `webhook`), as the search finds it.
                let term = folded(token);
                let mut held = count(&term)?;
                if held == 0 {
                    let stem = plural_stem(&term);
                    if stem.len() < term.len() {
                        held = count(stem)?;
                    }
                }
                docs = Some(docs.map_or(held, |least| least.min(held)));
            }
            out.insert(word.clone(), docs.unwrap_or(0));
        }
        Ok(out)
    }

    /// How many sessions the hub holds, and of them removed.
    pub fn count(&self) -> (u64, u64) {
        let conn = self.conn();
        conn.query_row("SELECT count(*), coalesce(sum(removed), 0) FROM session", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or((0, 0))
    }

    /// A page of a session from the hub's own store, when the hub holds it
    /// whole.
    pub fn kept_page(&self, node: &NodeId, source: &str, session: &str, from: u64, limit: Option<u32>) -> Option<SessionPage> {
        let conn = self.conn();
        let n: i64 = conn
            .query_row(
                "SELECT n FROM session WHERE node = ?1 AND source = ?2 AND id = ?3 AND removed = 0 AND body = version AND body_error IS NULL",
                params![node.as_str(), source, session],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        let limit = u64::from(limit.unwrap_or(100).clamp(1, PAGE_MOST));
        let mut query = conn.prepare_cached("SELECT entry FROM entry WHERE session = ?1 AND seq >= ?2 ORDER BY seq LIMIT ?3").ok()?;
        let texts: Vec<String> =
            query.query_map(params![n, from as i64, (limit + 1) as i64], |r| r.get(0)).ok()?.collect::<Result<_, _>>().ok()?;
        let more = texts.len() as u64 > limit;
        let entries = texts.iter().take(limit as usize).map(|text| serde_json::from_str(text)).collect::<Result<Vec<PastEntry>, _>>().ok()?;
        let next = more.then_some(from + limit);
        Some(SessionPage { id: String::new(), source: source.to_owned(), session: session.to_owned(), from, entries, next, error: None })
    }

    /// A page order's id: this process's nonce ([`crate::files::process_nonce`])
    /// and a count within it. Never the process id, which a container's hub
    /// repeats on every start (PID 1): a page a node held across a restart
    /// is then never taken for a newer hub's order of the same count.
    fn read_id(&self) -> String {
        format!("read:{}:{}", crate::files::process_nonce(), self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Reads one page of a session: from the hub's own store when it holds
    /// the session whole, or else from its node.
    pub async fn read(self: &Arc<Self>, outbox: &Outbox, node: &NodeId, source: &str, session: &str, from: u64, limit: Option<u32>) -> Result<SessionPage, String> {
        let kept = {
            let (past, node, source, session) = (self.clone(), node.clone(), source.to_owned(), session.to_owned());
            tokio::task::spawn_blocking(move || past.kept_page(&node, &source, &session, from, limit)).await.ok().flatten()
        };
        if let Some(page) = kept {
            return Ok(page);
        }
        let id = self.read_id();
        let key = (node.clone(), id.clone());
        let (done, wait) = oneshot::channel();
        self.pages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key.clone(), done);
        // However this wait ends (a page, a timeout, a failed send, or this
        // future dropped), its waiter goes with it.
        let _waiting = PageWaiting { pages: &self.pages, key };
        let order = ReadSession {
            id: id.clone(),
            source: source.to_owned(),
            session: session.to_owned(),
            from,
            limit: Some(limit.unwrap_or(100).clamp(1, PAGE_MOST)),
        };
        if !outbox.send(node, &HubFrame::ReadSession(order)) {
            return Err(format!("node {node} is not connected, and the hub does not hold this session whole yet: it cannot be read now"));
        }
        let page = tokio::time::timeout(PAGE_WAIT, wait).await;
        match page {
            Ok(Ok(page)) => match &page.error {
                Some(error) => Err(error.clone()),
                None => Ok(page),
            },
            _ => Err(format!("node {node} did not read the session in time")),
        }
    }

    /// A page `node` read: it answers only a read that asked that node.
    pub fn page(&self, node: &NodeId, page: SessionPage) {
        let key = (node.clone(), page.id.clone());
        if let Some(waiting) = self.pages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&key) {
            let _ = waiting.send(page);
        }
    }
}

/// One read's place among the page waiters ([`Past::read`]). However its
/// wait ends (a page, a timeout, a failed send, or its future dropped
/// mid-wait), its own waiter goes, and no other: each read's key is its
/// own order id.
struct PageWaiting<'a> {
    pages: &'a Mutex<HashMap<(NodeId, String), oneshot::Sender<SessionPage>>>,
    key: (NodeId, String),
}

impl Drop for PageWaiting<'_> {
    fn drop(&mut self) {
        self.pages.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.key);
    }
}

/// A search's matches as they stream by, two bounded heaps: the `rel_most`
/// most relevant (lowest BM25), and the `rec_most` newest.
struct Kept {
    /// Worst kept on top: the most relevant kept are the lowest scores.
    relevant: std::collections::BinaryHeap<ByRelevance>,
    /// Oldest kept on top.
    newest: std::collections::BinaryHeap<std::cmp::Reverse<ByNewest>>,
    rel_most: usize,
    rec_most: usize,
}

/// A match ordered by relevance: the greater, the less relevant (a higher
/// BM25), then the older, then the lower number.
struct ByRelevance(Scored);

impl Ord for ByRelevance {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.relevance.total_cmp(&other.0.relevance).then(other.0.changed.cmp(&self.0.changed)).then(other.0.n.cmp(&self.0.n))
    }
}
impl PartialOrd for ByRelevance {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for ByRelevance {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}
impl Eq for ByRelevance {}

/// A match ordered by when it changed, then its number: the greater, the
/// newer.
struct ByNewest(Scored);

impl Ord for ByNewest {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.changed.cmp(&other.0.changed).then(self.0.n.cmp(&other.0.n))
    }
}
impl PartialOrd for ByNewest {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for ByNewest {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}
impl Eq for ByNewest {}

impl Kept {
    fn new(rel_most: usize, rec_most: usize) -> Kept {
        Kept { relevant: std::collections::BinaryHeap::with_capacity(rel_most + 1), newest: std::collections::BinaryHeap::with_capacity(rec_most + 1), rel_most, rec_most }
    }

    /// One match: kept where it is among the most relevant or the newest.
    fn offer(&mut self, hit: Scored) {
        if self.rel_most > 0 {
            self.relevant.push(ByRelevance(hit));
            if self.relevant.len() > self.rel_most {
                self.relevant.pop();
            }
        }
        if self.rec_most > 0 {
            self.newest.push(std::cmp::Reverse(ByNewest(hit)));
            if self.newest.len() > self.rec_most {
                self.newest.pop();
            }
        }
    }

    /// Every match kept, each once, in no order.
    fn into_hits(self) -> Vec<Scored> {
        let mut seen = std::collections::HashSet::new();
        let relevant = self.relevant.into_iter().map(|ByRelevance(hit)| hit);
        let newest = self.newest.into_iter().map(|std::cmp::Reverse(ByNewest(hit))| hit);
        relevant.chain(newest).filter(|hit| seen.insert(hit.n)).collect()
    }
}

/// One word of a search as [`fts_match_query`] matches it: the clause,
/// and what its count of sessions is read from ([`clause_df`]).
#[derive(Clone, Debug, PartialEq)]
struct MatchClause {
    /// As FTS5 matches it (`"word"*`, `("sign" OR "signs" ...)`).
    text: String,
    /// The word as written, folded, for whether it only says when.
    word: String,
    /// Its parts as the index holds them, the last as matched.
    parts: Vec<String>,
    /// The last part matched as the start of longer words.
    prefix: bool,
    /// The last part's forms matched whole beside it ([`short_forms`]).
    forms: Vec<String>,
}

/// How many sessions a clause matches, as the index counts them (a lower
/// bound where it matches the start of words: the word as written, or
/// where none holds it, the most a word it starts holds), from `temp.session_words_vocab`: a phrase counts as its
/// rarest part. One look-up a part (a few for a word's start).
fn clause_df(conn: &Connection, clause: &MatchClause) -> Result<u64, String> {
    let mut exact = conn.prepare_cached("SELECT doc FROM temp.session_words_vocab WHERE term = ?1").map_err(sql)?;
    let mut count = |term: &str| -> Result<u64, String> { Ok(exact.query_row(params![term], |r| r.get::<_, i64>(0)).optional().map_err(sql)?.unwrap_or(0).max(0) as u64) };
    let mut least: Option<u64> = None;
    let last = clause.parts.len().saturating_sub(1);
    for (at, part) in clause.parts.iter().enumerate() {
        let held = if at == last && clause.prefix {
            // The word as written, else the most any word it starts holds
            // (a few looked at: each is read whole to be counted).
            match count(part)? {
                0 => {
                    let mut starts = conn
                        .prepare_cached("SELECT max(doc) FROM (SELECT doc FROM temp.session_words_vocab WHERE term >= ?1 AND term < ?2 LIMIT 16)")
                        .map_err(sql)?;
                    starts.query_row(params![part, format!("{part}\u{10FFFF}")], |r| r.get::<_, Option<i64>>(0)).map_err(sql)?.unwrap_or(0).max(0) as u64
                }
                held => held,
            }
        } else if at == last && !clause.forms.is_empty() {
            let mut most = count(part)?;
            for form in &clause.forms {
                most = most.max(count(form)?);
            }
            most
        } else {
            count(part)?
        };
        least = Some(least.map_or(held, |least| least.min(held)));
    }
    Ok(least.unwrap_or(0))
}

/// A relaxed search ([`relaxed_queries`]) and whether it runs however
/// many sessions were found before it.
#[derive(Debug, PartialEq)]
struct RelaxedQuery {
    matching: String,
    always: bool,
}

/// The relaxed searches of a search whose every word few sessions hold,
/// [`RELAXED_QUERIES_MOST`] at most, from its clauses and how many
/// sessions hold each: words that only say when left out where two others
/// are there (`February`, `2026`: sessions carry times, not names of
/// months), and words none holds; the rest rarest first (the longer first
/// among equals). Its rarest word with any of the next three; then the
/// second rarest with any of the next three (where the first found few,
/// or is so rare it may be a word the session meant never says), and the
/// third with any of the next three where the second is that rare too. A
/// word in most sessions is never one of the alternatives beside a rarer
/// one.
fn relaxed_queries(counted: Vec<(MatchClause, u64)>, temporal: &std::collections::HashSet<String>) -> Vec<RelaxedQuery> {
    let mut kept: Vec<(MatchClause, u64)> = counted.into_iter().filter(|(_, df)| *df > 0).collect();
    if kept.iter().filter(|(clause, _)| !temporal.contains(&clause.word)).count() >= 2 {
        kept.retain(|(clause, _)| !temporal.contains(&clause.word));
    }
    kept.sort_by_key(|(clause, df)| (*df, std::cmp::Reverse(clause.word.chars().count())));
    if kept.len() < 2 {
        return Vec::new();
    }
    let anchored = |at: usize| -> Option<String> {
        let peers: Vec<&str> = kept
            .iter()
            .skip(at + 1)
            .take(3)
            .enumerate()
            .filter(|(n, (_, df))| *n == 0 || *df <= OR_PEER_COMMON_DF)
            .map(|(_, (clause, _))| clause.text.as_str())
            .collect();
        (!peers.is_empty()).then(|| format!("{} AND ({})", kept[at].0.text, peers.join(" OR ")))
    };
    let mut out = Vec::new();
    out.extend(anchored(0).map(|matching| RelaxedQuery { matching, always: true }));
    if kept.len() >= 3 {
        let rare_first = kept[0].1 < RARE_ANCHOR_DF;
        out.extend(anchored(1).map(|matching| RelaxedQuery { matching, always: rare_first }));
        if kept[1].1 < RARE_ANCHOR_DF && kept.len() >= 4 {
            out.extend(anchored(2).map(|matching| RelaxedQuery { matching, always: rare_first }));
        }
    }
    out.truncate(RELAXED_QUERIES_MOST);
    out
}

/// A search's sessions with every word, then those a relaxed search found
/// besides, each once: a relaxed one ranks after every one with every word
/// (its relevance moved past the least relevant of them, the order among
/// the relaxed kept).
fn merged_relaxed(strict: Vec<Scored>, relaxed: Vec<Scored>) -> Vec<Scored> {
    let held: std::collections::HashSet<i64> = strict.iter().map(|hit| hit.n).collect();
    let relaxed: Vec<Scored> = relaxed.into_iter().filter(|hit| !held.contains(&hit.n)).collect();
    let worst_strict = strict.iter().map(|hit| hit.relevance).fold(f64::NEG_INFINITY, f64::max);
    let best_relaxed = relaxed.iter().map(|hit| hit.relevance).fold(f64::INFINITY, f64::min);
    let shift = if strict.is_empty() || relaxed.is_empty() { 0.0 } else { (worst_strict - best_relaxed).max(0.0) + 1e-6 };
    let mut out = strict;
    out.extend(relaxed.into_iter().map(|hit| Scored { relevance: hit.relevance + shift, ..hit }));
    out
}

/// One session a search found: its number, how well it matches (SQLite's
/// BM25, lower is better) and when it last changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scored {
    pub n: i64,
    pub relevance: f64,
    pub changed: i64,
}

/// How many of `limit` go to the newest matches rather than the most
/// relevant: a third, at least two where it is six or more.
pub fn recent_share(limit: usize) -> usize {
    if limit >= 6 {
        (limit / 3).max(2)
    } else {
        limit / 3
    }
}

/// Most relevant first, the newer first among equals.
pub fn by_relevance(a: &Scored, b: &Scored) -> std::cmp::Ordering {
    a.relevance.partial_cmp(&b.relevance).unwrap_or(std::cmp::Ordering::Equal).then(b.changed.cmp(&a.changed))
}

/// Newest first.
pub fn by_newest(a: &Scored, b: &Scored) -> std::cmp::Ordering {
    b.changed.cmp(&a.changed).then(b.n.cmp(&a.n))
}

/// Of a search's matches, at most `limit`: the most relevant, and the
/// newest few that are not among them ([`recent_share`]), most relevant
/// first, as `(n, relevance)`.
fn pick_hits(mut hits: Vec<Scored>, limit: usize) -> Vec<(i64, f64)> {
    if limit == 0 {
        return Vec::new();
    }
    hits.sort_by(by_relevance);
    if hits.len() > limit {
        let mut rest = hits.split_off(limit - recent_share(limit));
        rest.sort_by(by_newest);
        hits.extend(rest.into_iter().take(recent_share(limit)));
        hits.sort_by(by_relevance);
    }
    hits.into_iter().map(|hit| (hit.n, hit.relevance)).collect()
}

/// A character as the index compares it: lower case, its accent dropped
/// (`remove_diacritics 2`). A combining mark on its own is dropped too.
/// The accents dropped are exactly those `unicode61` drops ([`UNACCENTED`]):
/// Latin's, Vietnamese `ệ` and Romanian `ș` among them; a letter of its own
/// (`ł`, `ø`, `đ`) is kept as it is, as the index keeps it.
pub(crate) fn fold(c: char) -> Option<char> {
    let c = c.to_lowercase().next().unwrap_or(c);
    if ('\u{0300}'..='\u{036F}').contains(&c) {
        return None;
    }
    if c.is_ascii() {
        return Some(c);
    }
    Some(UNACCENTED.binary_search_by_key(&c, |(from, _)| *from).map_or(c, |at| UNACCENTED[at].1))
}

/// Each lower-case character `unicode61 remove_diacritics 2` folds to
/// another, and what it folds to, in order: read from SQLite's own
/// tokenizer (Latin-1, Latin Extended-A and -B, Latin Extended Additional,
/// and the Greek forms it folds: `ς` is `σ`). Its folds of case alone in
/// scripts newer than its tables (Cherokee, Georgian) are left out: both
/// sides of a comparison are folded here alike.
#[rustfmt::skip]
const UNACCENTED: &[(char, char)] = &[
    ('\u{B5}', '\u{3BC}'), ('\u{E0}', 'a'), ('\u{E1}', 'a'), ('\u{E2}', 'a'), ('\u{E3}', 'a'), ('\u{E4}', 'a'), ('\u{E5}', 'a'), ('\u{E7}', 'c'),
    ('\u{E8}', 'e'), ('\u{E9}', 'e'), ('\u{EA}', 'e'), ('\u{EB}', 'e'), ('\u{EC}', 'i'), ('\u{ED}', 'i'), ('\u{EE}', 'i'), ('\u{EF}', 'i'),
    ('\u{F1}', 'n'), ('\u{F2}', 'o'), ('\u{F3}', 'o'), ('\u{F4}', 'o'), ('\u{F5}', 'o'), ('\u{F6}', 'o'), ('\u{F9}', 'u'), ('\u{FA}', 'u'),
    ('\u{FB}', 'u'), ('\u{FC}', 'u'), ('\u{FD}', 'y'), ('\u{FF}', 'y'), ('\u{101}', 'a'), ('\u{103}', 'a'), ('\u{105}', 'a'), ('\u{107}', 'c'),
    ('\u{109}', 'c'), ('\u{10B}', 'c'), ('\u{10D}', 'c'), ('\u{10F}', 'd'), ('\u{113}', 'e'), ('\u{115}', 'e'), ('\u{117}', 'e'), ('\u{119}', 'e'),
    ('\u{11B}', 'e'), ('\u{11D}', 'g'), ('\u{11F}', 'g'), ('\u{121}', 'g'), ('\u{123}', 'g'), ('\u{125}', 'h'), ('\u{129}', 'i'), ('\u{12B}', 'i'),
    ('\u{12D}', 'i'), ('\u{12F}', 'i'), ('\u{135}', 'j'), ('\u{137}', 'k'), ('\u{13A}', 'l'), ('\u{13C}', 'l'), ('\u{13E}', 'l'), ('\u{144}', 'n'),
    ('\u{146}', 'n'), ('\u{148}', 'n'), ('\u{14D}', 'o'), ('\u{14F}', 'o'), ('\u{151}', 'o'), ('\u{155}', 'r'), ('\u{157}', 'r'), ('\u{159}', 'r'),
    ('\u{15B}', 's'), ('\u{15D}', 's'), ('\u{15F}', 's'), ('\u{161}', 's'), ('\u{163}', 't'), ('\u{165}', 't'), ('\u{169}', 'u'), ('\u{16B}', 'u'),
    ('\u{16D}', 'u'), ('\u{16F}', 'u'), ('\u{171}', 'u'), ('\u{173}', 'u'), ('\u{175}', 'w'), ('\u{177}', 'y'), ('\u{17A}', 'z'), ('\u{17C}', 'z'),
    ('\u{17E}', 'z'), ('\u{17F}', 's'), ('\u{1A1}', 'o'), ('\u{1B0}', 'u'), ('\u{1CE}', 'a'), ('\u{1D0}', 'i'), ('\u{1D2}', 'o'), ('\u{1D4}', 'u'),
    ('\u{1D6}', 'u'), ('\u{1D8}', 'u'), ('\u{1DA}', 'u'), ('\u{1DC}', 'u'), ('\u{1DF}', 'a'), ('\u{1E7}', 'g'), ('\u{1E9}', 'k'), ('\u{1EB}', 'o'),
    ('\u{1ED}', 'o'), ('\u{1F0}', 'j'), ('\u{1F5}', 'g'), ('\u{1F9}', 'n'), ('\u{1FB}', 'a'), ('\u{201}', 'a'), ('\u{203}', 'a'), ('\u{205}', 'e'),
    ('\u{207}', 'e'), ('\u{209}', 'i'), ('\u{20B}', 'i'), ('\u{20D}', 'o'), ('\u{20F}', 'o'), ('\u{211}', 'r'), ('\u{213}', 'r'), ('\u{215}', 'u'),
    ('\u{217}', 'u'), ('\u{219}', 's'), ('\u{21B}', 't'), ('\u{21F}', 'h'), ('\u{227}', 'a'), ('\u{229}', 'e'), ('\u{22B}', 'o'), ('\u{22D}', 'o'),
    ('\u{22F}', 'o'), ('\u{231}', 'o'), ('\u{233}', 'y'), ('\u{3C2}', '\u{3C3}'), ('\u{3D0}', '\u{3B2}'), ('\u{3D1}', '\u{3B8}'),
    ('\u{3D5}', '\u{3C6}'), ('\u{3D6}', '\u{3C0}'), ('\u{3F0}', '\u{3BA}'), ('\u{3F1}', '\u{3C1}'), ('\u{3F5}', '\u{3B5}'), ('\u{1E01}', 'a'),
    ('\u{1E03}', 'b'), ('\u{1E05}', 'b'), ('\u{1E07}', 'b'), ('\u{1E09}', 'c'), ('\u{1E0B}', 'd'), ('\u{1E0D}', 'd'), ('\u{1E0F}', 'd'),
    ('\u{1E11}', 'd'), ('\u{1E13}', 'd'), ('\u{1E15}', 'e'), ('\u{1E17}', 'e'), ('\u{1E19}', 'e'), ('\u{1E1B}', 'e'), ('\u{1E1D}', 'e'),
    ('\u{1E1F}', 'f'), ('\u{1E21}', 'g'), ('\u{1E23}', 'h'), ('\u{1E25}', 'h'), ('\u{1E27}', 'h'), ('\u{1E29}', 'h'), ('\u{1E2B}', 'h'),
    ('\u{1E2D}', 'i'), ('\u{1E2F}', 'i'), ('\u{1E31}', 'k'), ('\u{1E33}', 'k'), ('\u{1E35}', 'k'), ('\u{1E37}', 'l'), ('\u{1E39}', 'l'),
    ('\u{1E3B}', 'l'), ('\u{1E3D}', 'l'), ('\u{1E3F}', 'm'), ('\u{1E41}', 'm'), ('\u{1E43}', 'm'), ('\u{1E45}', 'n'), ('\u{1E47}', 'n'),
    ('\u{1E49}', 'n'), ('\u{1E4B}', 'n'), ('\u{1E4D}', 'o'), ('\u{1E4F}', 'o'), ('\u{1E51}', 'o'), ('\u{1E53}', 'o'), ('\u{1E55}', 'p'),
    ('\u{1E57}', 'p'), ('\u{1E59}', 'r'), ('\u{1E5B}', 'r'), ('\u{1E5D}', 'r'), ('\u{1E5F}', 'r'), ('\u{1E61}', 's'), ('\u{1E63}', 's'),
    ('\u{1E65}', 's'), ('\u{1E67}', 's'), ('\u{1E69}', 's'), ('\u{1E6B}', 't'), ('\u{1E6D}', 't'), ('\u{1E6F}', 't'), ('\u{1E71}', 't'),
    ('\u{1E73}', 'u'), ('\u{1E75}', 'u'), ('\u{1E77}', 'u'), ('\u{1E79}', 'u'), ('\u{1E7B}', 'u'), ('\u{1E7D}', 'v'), ('\u{1E7F}', 'v'),
    ('\u{1E81}', 'w'), ('\u{1E83}', 'w'), ('\u{1E85}', 'w'), ('\u{1E87}', 'w'), ('\u{1E89}', 'w'), ('\u{1E8B}', 'x'), ('\u{1E8D}', 'x'),
    ('\u{1E8F}', 'y'), ('\u{1E91}', 'z'), ('\u{1E93}', 'z'), ('\u{1E95}', 'z'), ('\u{1E96}', 'h'), ('\u{1E97}', 't'), ('\u{1E98}', 'w'),
    ('\u{1E99}', 'y'), ('\u{1E9B}', 's'), ('\u{1EA1}', 'a'), ('\u{1EA3}', 'a'), ('\u{1EA5}', 'a'), ('\u{1EA7}', 'a'), ('\u{1EA9}', 'a'),
    ('\u{1EAB}', 'a'), ('\u{1EAD}', 'a'), ('\u{1EAF}', 'a'), ('\u{1EB1}', 'a'), ('\u{1EB3}', 'a'), ('\u{1EB5}', 'a'), ('\u{1EB7}', 'a'),
    ('\u{1EB9}', 'e'), ('\u{1EBB}', 'e'), ('\u{1EBD}', 'e'), ('\u{1EBF}', 'e'), ('\u{1EC1}', 'e'), ('\u{1EC3}', 'e'), ('\u{1EC5}', 'e'),
    ('\u{1EC7}', 'e'), ('\u{1EC9}', 'i'), ('\u{1ECB}', 'i'), ('\u{1ECD}', 'o'), ('\u{1ECF}', 'o'), ('\u{1ED1}', 'o'), ('\u{1ED3}', 'o'),
    ('\u{1ED5}', 'o'), ('\u{1ED7}', 'o'), ('\u{1ED9}', 'o'), ('\u{1EDB}', 'o'), ('\u{1EDD}', 'o'), ('\u{1EDF}', 'o'), ('\u{1EE1}', 'o'),
    ('\u{1EE3}', 'o'), ('\u{1EE5}', 'u'), ('\u{1EE7}', 'u'), ('\u{1EE9}', 'u'), ('\u{1EEB}', 'u'), ('\u{1EED}', 'u'), ('\u{1EEF}', 'u'),
    ('\u{1EF1}', 'u'), ('\u{1EF3}', 'y'), ('\u{1EF5}', 'y'), ('\u{1EF7}', 'y'), ('\u{1EF9}', 'y'),
];

/// A word as the index holds it: [`fold`]ed.
pub(crate) fn folded(word: &str) -> String {
    word.chars().filter_map(fold).collect()
}

/// The words of a text as the index splits them (`unicode61`: letters and
/// numbers; anything else parts them, so `boat.dev` is `boat` and `dev`),
/// each with where it starts and ends. Read as it goes: nothing is copied.
pub(crate) fn tokens(text: &str) -> impl Iterator<Item = (usize, usize, &str)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = &text[at..];
        let start = at + rest.find(|c: char| c.is_alphanumeric())?;
        let len = text[start..].find(|c: char| !c.is_alphanumeric()).unwrap_or(text.len() - start);
        at = start + len;
        Some((start, at, &text[start..at]))
    })
}

/// The units a snippet is cut from: the words of `text` ([`tokens`]), and
/// a redaction's mark (`[redacted private key]`, `[redacted token]`,
/// `[redacted]`) whole, as one unit, never a word of it found or marked,
/// never cut in two. `(start, end, unit, whether it is a mark)`. Text with
/// no mark is its words alone, read as it goes, nothing copied.
fn snippet_units(text: &str) -> impl Iterator<Item = (usize, usize, &str, bool)> + '_ {
    use pill_record::redact::{PRIVATE_KEY, TOKEN, VALUE};
    let mut marks: Vec<(usize, usize)> = Vec::new();
    if text.contains("[redacted") {
        marks = [PRIVATE_KEY, TOKEN, VALUE].iter().flat_map(|mark| text.match_indices(mark).map(|(at, mark)| (at, at + mark.len()))).collect();
        marks.sort_unstable();
    }
    let mut marks = marks.into_iter().peekable();
    let mut words = tokens(text).peekable();
    // Everything before `at` is given.
    let mut at = 0usize;
    std::iter::from_fn(move || {
        // A mark overlapping one given, and the words inside a mark, go.
        while marks.next_if(|&(from, _)| from < at).is_some() {}
        while words.next_if(|&(start, _, _)| start < at).is_some() {}
        let unit = match (marks.peek().copied(), words.peek().copied()) {
            (Some((from, to)), word) if word.is_none_or(|(start, _, _)| from <= start) => {
                marks.next();
                (from, to, &text[from..to], true)
            }
            (_, Some((start, end, word))) => {
                words.next();
                (start, end, word, false)
            }
            _ => return None,
        };
        at = unit.1;
        Some(unit)
    })
}

/// A word with a plural's `s` let go (`webhooks` is `webhook`), as Memory
/// looks for it everywhere (`said::stem`): four characters or more, and
/// never `ss` (`class`).
fn plural_stem(word: &str) -> &str {
    if word.chars().count() >= 4 && word.ends_with('s') && !word.ends_with("ss") {
        &word[..word.len() - 1]
    } else {
        word
    }
}

/// Whether a word, as the index holds it, is one of [`STOPWORDS`].
fn stopword(word: &str) -> bool {
    STOPWORDS.contains(&word)
}

/// The forms of a short word matched whole beside it, where it is too
/// short to match as the start of longer ones: its plural and its `-ed`
/// and `-ing` (`sign`: `signs`, `signed`, `signing`; `save`: `saves`,
/// `saved`, `saving`; `stop`: `stopped`, `stopping` besides; `copy`:
/// `copies`, `copied`, `copying`; `box`: `boxes`, `boxed`, `boxing`). A
/// few exact words, never a prefix. A word ending in `ss`, or of three
/// letters ending in `s`, takes `-es`, `-ed`, `-ing` (`pass`: `passes`,
/// `passed`, `passing`; `gas`: `gases`); none for any other ending in `s`
/// (a plural's stem is asked for already) or a word with anything but
/// letters.
fn short_forms(word: &str) -> Vec<String> {
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return Vec::new();
    }
    if word.ends_with('s') && !word.ends_with("ss") && word.len() != 3 {
        return Vec::new();
    }
    let vowel = |c: u8| matches!(c, b'a' | b'e' | b'i' | b'o' | b'u');
    let b = word.as_bytes();
    let n = b.len();
    let mut forms: Vec<String> = Vec::new();
    if ["s", "x", "z", "ch", "sh"].iter().any(|end| word.ends_with(end)) {
        forms.extend([format!("{word}es"), format!("{word}ed"), format!("{word}ing")]);
    } else if b[n - 1] == b'y' && n >= 2 && !vowel(b[n - 2]) {
        let stem = &word[..n - 1];
        forms.extend([format!("{stem}ies"), format!("{stem}ied"), format!("{word}ing")]);
    } else if b[n - 1] == b'e' {
        let stem = &word[..n - 1];
        forms.extend([format!("{word}s"), format!("{word}d"), format!("{stem}ing")]);
    } else {
        forms.extend([format!("{word}s"), format!("{word}ed"), format!("{word}ing")]);
        // A consonant after one vowel is doubled (`stop`: `stopped`).
        if n >= 3 && !vowel(b[n - 1]) && !matches!(b[n - 1], b'w' | b'y') && vowel(b[n - 2]) && !vowel(b[n - 3]) {
            let last = b[n - 1] as char;
            forms.extend([format!("{word}{last}ed"), format!("{word}{last}ing")]);
        }
    }
    forms
}

/// A search's words as an FTS5 query over the index's words: each word
/// split as the index splits it (`acme.test`, `l_i`, `zephyr-relay` are
/// phrases of their parts), a plural's last part let go to its stem, and
/// matched as the start of a word only when that last part has at least
/// [`PREFIX_FEWEST`] characters and is not a number. A shorter one is
/// matched whole, with its plural, `-ed` and `-ing` whole too where it has
/// three letters or more ([`short_forms`]: `sign` finds `signed`), and a
/// number whole (`2026`), so
/// none expands into every word of a large index that starts with it.
/// Words of how a sentence is put ([`STOPWORDS`]) are left out where any
/// other word is there; where every word is one, they are matched whole.
/// Each clause once; none: no words.
pub fn fts_match_query(words: &str) -> Option<String> {
    let clauses = match_clauses(words);
    // Spelled out: FTS5 joins a group to what is beside it only so.
    (!clauses.is_empty()).then(|| clauses.iter().map(|clause| clause.text.as_str()).collect::<Vec<_>>().join(" AND "))
}

/// The clauses of [`fts_match_query`], each once, in the search's order.
fn match_clauses(words: &str) -> Vec<MatchClause> {
    let mut clauses: Vec<MatchClause> = Vec::new();
    let mut stops: Vec<MatchClause> = Vec::new();
    fn push(clause: MatchClause, to: &mut Vec<MatchClause>) {
        if !to.iter().any(|held| held.text == clause.text) {
            to.push(clause);
        }
    }
    for word in words.split_whitespace() {
        let mut parts: Vec<String> = tokens(word).map(|(_, _, token)| folded(token)).filter(|part| !part.is_empty()).collect();
        let written = parts.join(" ");
        let Some(last) = parts.pop() else { continue };
        if parts.is_empty() && stopword(&last) {
            push(MatchClause { text: format!("\"{last}\""), word: written, parts: vec![last], prefix: false, forms: Vec::new() }, &mut stops);
            continue;
        }
        let last = plural_stem(&last).to_owned();
        let count = last.chars().count();
        // A number is matched whole: `731` never finds `7311`, nor `2026`
        // every timestamp of the year.
        let number = last.chars().all(|c| c.is_ascii_digit());
        // A word not in Latin letters (`日本語`, one token to the index)
        // still matches as the start of longer ones from three characters.
        let prefix = (count >= PREFIX_FEWEST || (!last.is_ascii() && count >= 3)) && !number;
        // A word's own forms only: the last part of a compound
        // (`boat.dev`, `main.rs`) stays exactly as written.
        let forms = if parts.is_empty() && !prefix && !number && count >= 3 { short_forms(&last) } else { Vec::new() };
        let phrase = |last: &str| format!("\"{}\"", parts.iter().map(String::as_str).chain([last]).collect::<Vec<_>>().join(" "));
        let text = if forms.is_empty() {
            format!("{}{}", phrase(&last), if prefix { "*" } else { "" })
        } else {
            format!("({})", std::iter::once(phrase(&last)).chain(forms.iter().map(|form| phrase(form))).collect::<Vec<_>>().join(" OR "))
        };
        parts.push(last);
        push(MatchClause { text, word: written, parts, prefix, forms }, &mut clauses);
    }
    if clauses.is_empty() {
        clauses = stops;
    }
    clauses
}

/// The terms a search's words match, as the index holds them, each once,
/// a plural as its stem (`webhooks` marks `webhook` and `webhooks`); the
/// words [`fts_match_query`] leaves out left out too, so a snippet marks
/// what the search is about.
fn query_terms(words: &str) -> Vec<String> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for (_, _, token) in tokens(words) {
        let folded = folded(token);
        let stop = stopword(&folded);
        let term = if stop { folded } else { plural_stem(&folded).to_owned() };
        if !term.is_empty() && !out.iter().any(|(held, _)| *held == term) {
            out.push((term, stop));
        }
    }
    if out.iter().any(|(_, stop)| !stop) {
        out.retain(|(_, stop)| !stop);
    }
    out.into_iter().map(|(term, _)| term).collect()
}

/// Which of `terms` a word of the text is, as search finds it: the word
/// starts with it (`gateway` in `gateways`, never in `subgateway`); a term
/// the search matches whole ([`whole_only`]) only as itself or one of its
/// forms (`sign` in `signed`, never in `signal`; `port` never in `portal`).
fn term_of(token: &str, terms: &[String]) -> Option<usize> {
    terms.iter().position(|term| {
        if whole_only(term) {
            // As the search matches it: itself or one of its forms.
            if token.chars().filter_map(fold).next() != term.chars().next() {
                return false;
            }
            let said: String = token.chars().filter_map(fold).collect();
            return said == *term || short_forms(term).contains(&said);
        }
        let mut said = token.chars().filter_map(fold);
        term.chars().all(|want| said.next() == Some(want))
    })
}

/// Whether a search matches a term whole (with its own forms) rather than
/// as the start of a word ([`fts_match_query`]): a number, or a word of
/// Latin letters shorter than [`PREFIX_FEWEST`].
fn whole_only(term: &str) -> bool {
    term.chars().all(|c| c.is_ascii_digit()) || (term.is_ascii() && term.chars().count() < PREFIX_FEWEST)
}

/// Where a snippet of `size` words of a text is best: the window holding
/// the most of the terms `wanted` (then the most matches, then the
/// earliest), never overlapping words `outside` (a first window's, given
/// as its first word and its length), moved so its matches sit in its
/// middle. `(first word, words in all, matched)`: none matched, the start
/// of the text.
fn best_window_of(text: &str, terms: &[String], wanted: &[bool], size: usize, outside: Option<(usize, usize)>) -> (usize, usize, bool) {
    let mut window: std::collections::VecDeque<Option<usize>> = std::collections::VecDeque::with_capacity(size + 1);
    let mut counts = vec![0usize; terms.len()];
    // (distinct, hits, first word of the window)
    let mut best: (usize, usize, usize) = (0, 0, 0);
    let mut total = 0usize;
    let score = |counts: &[usize]| (counts.iter().filter(|&&c| c > 0).count(), counts.iter().sum::<usize>());
    let clear = |start: usize, len: usize| outside.is_none_or(|(from, taken)| start + len <= from || start >= from + taken);
    for (_, _, token, mark) in snippet_units(text) {
        let term = if mark { None } else { term_of(token, terms).filter(|&t| wanted[t]) };
        window.push_back(term);
        if let Some(t) = term {
            counts[t] += 1;
        }
        if window.len() > size {
            if let Some(Some(t)) = window.pop_front() {
                counts[t] -= 1;
            }
        }
        total += 1;
        let (distinct, hits) = score(&counts);
        let start = total - window.len();
        if (distinct, hits) > (best.0, best.1) && clear(start, window.len()) {
            best = (distinct, hits, start);
        }
    }
    if best.0 == 0 {
        return (0, total, false);
    }
    // The matches of the best window, and the window moved to centre them,
    // as far as it stays clear of the words outside it.
    let (start, end) = (best.2, (best.2 + size).min(total));
    let marks: Vec<usize> = snippet_units(text)
        .enumerate()
        .skip(start)
        .take(end - start)
        .filter(|(_, (_, _, t, mark))| !mark && term_of(t, terms).is_some_and(|t| wanted[t]))
        .map(|(i, _)| i)
        .collect();
    let (first, last) = (marks[0], marks[marks.len() - 1]);
    let spare = size.saturating_sub(last - first + 1);
    let mut centred = first.saturating_sub(spare / 2).min(total.saturating_sub(size)).min(first);
    if let Some((from, taken)) = outside {
        if first < from {
            // Before the first window: ends where it begins, at the latest
            // (cut there where the text before it is shorter).
            centred = centred.min(from.saturating_sub(size));
        } else {
            centred = centred.max(from + taken);
        }
    }
    (centred, total, true)
}

/// `count` words of `text` from word `from` ([`snippet_units`]), each one
/// of `terms` set in `[ ]`, a redaction's mark as it is, whole, with no
/// mark where it is cut.
fn window_text(text: &str, terms: &[String], from: usize, count: usize) -> String {
    let mut out = String::new();
    let mut last_end: Option<usize> = None;
    for (start, end, token, mark) in snippet_units(text).skip(from).take(count) {
        if let Some(last) = last_end {
            out.push_str(&text[last..start]);
        }
        if !mark && term_of(token, terms).is_some() {
            out.push('[');
            out.push_str(token);
            out.push(']');
        } else {
            out.push_str(token);
        }
        last_end = Some(end);
    }
    out
}

/// A snippet of `text`: `SNIPPET_TOKENS` words from word `from`, each one
/// of `terms` set in `[ ]`, `…` where it is cut.
fn snippet_from(text: &str, terms: &[String], from: usize, total: usize) -> String {
    let out = window_text(text, terms, from, SNIPPET_TOKENS);
    if out.is_empty() {
        return out;
    }
    let lead = if from > 0 { "…" } else { "" };
    let tail = if from + SNIPPET_TOKENS < total { "…" } else { "" };
    format!("{lead}{out}{tail}")
}

/// A snippet of `text` where it says `terms`: the best place
/// ([`best_window_of`]), and where words it left out are said elsewhere
/// in the text, a second place of [`SECOND_WINDOW_TOKENS`] words that
/// holds most of them, the two in the text's order, joined by ` … `.
fn snippet_said(text: &str, terms: &[String]) -> Option<String> {
    let every = vec![true; terms.len()];
    let (from, total, matched) = best_window_of(text, terms, &every, SNIPPET_TOKENS, None);
    if !matched {
        return None;
    }
    // The terms the first place holds, and those said only elsewhere.
    let mut inside = vec![false; terms.len()];
    let mut anywhere = vec![false; terms.len()];
    for (i, (_, _, token, _)) in snippet_units(text).enumerate().filter(|(_, (_, _, _, mark))| !mark) {
        if let Some(t) = term_of(token, terms) {
            anywhere[t] = true;
            if i >= from && i < from + SNIPPET_TOKENS {
                inside[t] = true;
            }
        }
    }
    let missed: Vec<bool> = anywhere.iter().zip(&inside).map(|(&any, &ins)| any && !ins).collect();
    let first = snippet_from(text, terms, from, total);
    if !missed.iter().any(|&m| m) || total <= SNIPPET_TOKENS {
        return Some(first);
    }
    let (second, _, found) = best_window_of(text, terms, &missed, SECOND_WINDOW_TOKENS, Some((from, SNIPPET_TOKENS)));
    if !found {
        return Some(first);
    }
    // Before the first place, never into it.
    let second_len = if second < from { (from - second).min(SECOND_WINDOW_TOKENS) } else { SECOND_WINDOW_TOKENS };
    let (one, two) = (window_text(text, terms, from, SNIPPET_TOKENS), window_text(text, terms, second, second_len));
    let ((a_from, a_len, a), (b_from, b_len, b)) =
        if second < from { ((second, second_len, two), (from, SNIPPET_TOKENS, one)) } else { ((from, SNIPPET_TOKENS, one), (second, second_len, two)) };
    let lead = if a_from > 0 { "…" } else { "" };
    let join = if a_from + a_len >= b_from { " " } else { " … " };
    let tail = if b_from + b_len < total { "…" } else { "" };
    Some(format!("{lead}{a}{join}{b}{tail}"))
}

/// Where a session says `terms`, for a search's hit: from what it says
/// where it says one of them, else its first message, else its title;
/// where none says any, the start of the first that says anything.
fn snippet_of(terms: &[String], said: [Option<&str>; 3]) -> Option<String> {
    let mut head: Option<&str> = None;
    for text in said.into_iter().flatten().filter(|text| !text.trim().is_empty()) {
        if let Some(snippet) = snippet_said(text, terms) {
            return Some(snippet).filter(|s| !s.is_empty());
        }
        head.get_or_insert(text);
    }
    head.map(|text| snippet_from(text, terms, 0, snippet_units(text).count())).filter(|s| !s.is_empty())
}

/// Which of `terms` a snippet marks.
fn marked_in(snippet: &str, terms: &[String]) -> Vec<bool> {
    let mut held = vec![false; terms.len()];
    for (_, _, token, _) in snippet_units(snippet).filter(|(_, _, _, mark)| !mark) {
        if let Some(t) = term_of(token, terms) {
            held[t] = true;
        }
    }
    held
}

/// Where a session says `terms` ([`snippet_of`] over what was said, its
/// first message and its title), with what its tools did (`detail`) only
/// where those say none of them; or, where they leave out more than half
/// of them and `detail` says some, its place that says most of those left
/// out, after, as long as the snippet has room for it.
///
/// Each text has its secrets redacted ([`pill_record::redact::secrets`])
/// before a window is cut from it: a window cut first could open partway
/// through a key, past its header, where nothing tells it is one. What its
/// tools did only where it is looked at, never on the common path.
fn snippet_with_detail(terms: &[String], said: [Option<&str>; 3], detail: Option<&str>) -> Option<String> {
    let safe = said.map(|text| text.map(pill_record::redact::secrets));
    let said: [Option<&str>; 3] = std::array::from_fn(|i| safe[i].as_deref());
    let detail = detail.filter(|text| !text.trim().is_empty());
    let found = said.into_iter().flatten().filter(|text| !text.trim().is_empty()).find_map(|text| snippet_said(text, terms)).filter(|s| !s.is_empty());
    let Some(found) = found else {
        return detail.and_then(|text| snippet_said(&pill_record::redact::secrets(text), terms)).filter(|s| !s.is_empty()).or_else(|| snippet_of(terms, said));
    };
    let Some(detail) = detail else { return Some(found) };
    let missed: Vec<bool> = marked_in(&found, terms).into_iter().map(|held| !held).collect();
    if missed.iter().filter(|&&m| m).count() * 2 <= terms.len() || snippet_units(&found).count() > SNIPPET_TOKENS {
        return Some(found);
    }
    let detail = pill_record::redact::secrets(detail);
    let detail = detail.as_ref();
    let (from, total, matched) = best_window_of(detail, terms, &missed, SECOND_WINDOW_TOKENS, None);
    if !matched {
        return Some(found);
    }
    let tail = if from + SECOND_WINDOW_TOKENS < total { "…" } else { "" };
    Some(format!("{} … {}{tail}", found.trim_end_matches('…'), window_text(detail, terms, from, SECOND_WINDOW_TOKENS)))
}

/// What a thread that goes on from a past session names in its origin:
/// the node, the session and the source.
pub fn origin_of(node: &NodeId, source: &str, session: &str) -> String {
    format!("past:{node}:{session}:{source}")
}

/// The node, source and session a thread's origin names, when it goes on
/// from a past session.
pub fn continued_from(from: &str) -> Option<(NodeId, String, String)> {
    let rest = from.strip_prefix("past:")?;
    let mut parts = rest.splitn(3, ':');
    let node = NodeId::parse(parts.next()?).ok()?;
    let session = parts.next()?.to_owned();
    let source = parts.next()?.to_owned();
    Some((node, source, session))
}

/// One session of a store from before [`WORDS_V2`], for tests: its
/// entries, and with none, what the index from before said it said.
#[cfg(test)]
pub(crate) struct LegacySession {
    pub id: String,
    pub title: String,
    pub entries: Vec<PastEntry>,
    pub body: Option<String>,
}

#[cfg(test)]
impl LegacySession {
    pub(crate) fn new(id: &str, title: &str, entries: Vec<PastEntry>) -> LegacySession {
        LegacySession { id: id.into(), title: title.into(), entries, body: None }
    }
}

/// A store as the hub kept it before [`WORDS_V2`], for tests: its sessions
/// held whole (those with entries) in source `s` of `node`, the oldest
/// first, and their words in the index from before.
#[cfg(test)]
pub(crate) fn legacy_store(path: &Path, node: &NodeId, sessions: &[LegacySession]) {
    let mut conn = Connection::open(path).unwrap();
    let tx = conn.transaction().unwrap();
    tx.execute_batch(&format!(
        "CREATE TABLE session (n INTEGER PRIMARY KEY, node TEXT NOT NULL, source TEXT NOT NULL, id TEXT NOT NULL, version INTEGER NOT NULL,
           removed INTEGER NOT NULL DEFAULT 0, row TEXT NOT NULL, changed INTEGER NOT NULL DEFAULT 0, body INTEGER, body_next INTEGER NOT NULL DEFAULT 0,
           body_error TEXT, entries_of INTEGER, body_tries INTEGER NOT NULL DEFAULT 0, body_tried_at INTEGER, UNIQUE (node, source, id));
         CREATE INDEX session_changed ON session (changed DESC);
         CREATE TABLE source_version (node TEXT NOT NULL, source TEXT NOT NULL, version INTEGER NOT NULL, PRIMARY KEY (node, source)) WITHOUT ROWID;
         CREATE TABLE entry (session INTEGER NOT NULL, seq INTEGER NOT NULL, entry TEXT NOT NULL, PRIMARY KEY (session, seq)) WITHOUT ROWID;
         {WORDS};"
    ))
    .unwrap();
    for (at, session) in sessions.iter().enumerate() {
        let changed = at as i64 + 1;
        let row = SessionRow { id: session.id.clone(), version: 1, title: session.title.clone(), first: session.title.clone(), changed, ..SessionRow::default() };
        let whole = (!session.entries.is_empty()).then_some(1i64);
        tx.execute(
            "INSERT INTO session (node, source, id, version, row, changed, body, entries_of, body_next) VALUES (?1, 's', ?2, 1, ?3, ?4, ?5, ?5, ?6)",
            params![node.as_str(), session.id, serde_json::to_string(&row).unwrap(), changed, whole, session.entries.len() as i64],
        )
        .unwrap();
        let n = tx.last_insert_rowid();
        let mut body = session.body.clone().unwrap_or_default();
        for (seq, entry) in session.entries.iter().enumerate() {
            tx.execute("INSERT INTO entry (session, seq, entry) VALUES (?1, ?2, ?3)", params![n, seq as i64, serde_json::to_string(entry).unwrap()]).unwrap();
            words_of(entry, &mut body);
        }
        tx.execute("INSERT INTO session_words (rowid, title, first, body) VALUES (?1, ?2, ?2, ?3)", params![n, session.title, body]).unwrap();
    }
    tx.execute("INSERT INTO source_version (node, source, version) VALUES (?1, 's', 1)", params![node.as_str()]).unwrap();
    tx.commit().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::IdGen;

    fn row(id: &str, version: u64, title: &str, first: &str, changed: i64) -> SessionRow {
        SessionRow { id: id.into(), version, title: title.into(), first: first.into(), changed, ..SessionRow::default() }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-past-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn said(text: &str) -> PastEntry {
        PastEntry { text: Some(text.into()), ..PastEntry::default() }
    }

    fn body(id: &str, version: u64, from: u64, texts: &[&str], done: bool) -> SessionBody {
        SessionBody { id: id.into(), version, from, base: None, entries: texts.iter().map(|text| said(text)).collect(), done, error: None }
    }

    fn frame(source: &str, rows: Vec<SessionRow>, bodies: Vec<SessionBody>) -> SessionsFrame {
        SessionsFrame { source: source.into(), rows, bodies: Some(bodies) }
    }

    fn texts(page: &SessionPage) -> Vec<&str> {
        page.entries.iter().map(|entry| entry.text.as_deref().unwrap_or_default()).collect()
    }

    /// A page order goes out with this process's nonce in its id, never
    /// the process id (PID 1 in every container start): a page a node held
    /// across a hub's restart, answering an earlier hub's order of the same
    /// count, satisfies nothing, and only the page for this order does.
    #[tokio::test]
    async fn a_page_order_carries_the_nonce_and_a_stale_page_satisfies_nothing() {
        let dir = scratch("read-id");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let page = |id: String, text: &str| SessionPage { id, source: "s".into(), session: "tides".into(), entries: vec![said(text)], ..SessionPage::default() };

        let asked = past.read(&outbox, &node, "s", "tides", 0, None);
        let answer = async {
            let order = loop {
                match sent.try_recv() {
                    Ok(crate::outbox::Out::Frame(text)) => break serde_json::from_str::<HubFrame>(&text).unwrap(),
                    _ => tokio::time::sleep(Duration::from_millis(5)).await,
                }
            };
            let HubFrame::ReadSession(order) = order else { panic!("not a page order") };
            assert!(order.id.starts_with(&format!("read:{}:", crate::files::process_nonce())), "{}", order.id);
            // What an earlier hub's first order (by PID) was answered, held
            // across the restart: nobody waits for it. Counts start at 1
            // (`Past::next`), so `:1` is that first order's very count.
            past.page(&node, page(format!("read:{}:1", std::process::id()), "stale"));
            assert_eq!(past.pages.lock().unwrap().len(), 1, "the read still waits");
            past.page(&node, page(order.id, "high water at noon"));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert_eq!(texts(&got.unwrap()), ["high water at noon"]);
        assert!(past.pages.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A read whose future is dropped mid-wait takes its waiter out at
    /// once, not at its timeout: a page that comes late then finds nobody.
    #[tokio::test]
    async fn a_read_dropped_mid_wait_takes_its_waiter_out_at_once() {
        let dir = scratch("read-dropped");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);

        let mut asked = Box::pin(past.read(&outbox, &node, "s", "tides", 0, None));
        let order = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                tokio::select! {
                    biased;
                    _ = &mut asked => panic!("the read ended before its page"),
                    _ = tokio::time::sleep(Duration::from_millis(5)) => {}
                }
                if let Ok(crate::outbox::Out::Frame(text)) = sent.try_recv() {
                    break serde_json::from_str::<HubFrame>(&text).unwrap();
                }
            }
        })
        .await
        .expect("the page order went out");
        let HubFrame::ReadSession(order) = order else { panic!("not a page order") };
        let waiting: Vec<_> = past.pages.lock().unwrap().keys().cloned().collect();
        assert_eq!(waiting, [(node.clone(), order.id.clone())]);

        drop(asked);
        assert!(past.pages.lock().unwrap().is_empty(), "the dropped read's waiter is gone at once");
        let late = SessionPage { id: order.id, source: "s".into(), session: "tides".into(), entries: vec![said("late tides")], ..SessionPage::default() };
        past.page(&node, late);
        assert!(past.pages.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A page answers only the read of the node it came from: another
    /// node's page under the same order id leaves the read waiting, and the
    /// asked node's page then answers it.
    #[tokio::test]
    async fn a_page_from_another_node_leaves_the_read_waiting() {
        let dir = scratch("read-other-node");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let mut ids = IdGen::new();
        let (node, other): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        assert_ne!(node, other);
        let outbox = Outbox::default();
        let (line, mut sent) = outbox.line();
        outbox.put(&node, 1, line);
        let page = |id: String, text: &str| SessionPage { id, source: "s".into(), session: "tides".into(), entries: vec![said(text)], ..SessionPage::default() };

        let asked = past.read(&outbox, &node, "s", "tides", 0, None);
        let answer = async {
            let order = loop {
                match sent.try_recv() {
                    Ok(crate::outbox::Out::Frame(text)) => break serde_json::from_str::<HubFrame>(&text).unwrap(),
                    _ => tokio::time::sleep(Duration::from_millis(5)).await,
                }
            };
            let HubFrame::ReadSession(order) = order else { panic!("not a page order") };
            past.page(&other, page(order.id.clone(), "another machine's tides"));
            assert_eq!(past.pages.lock().unwrap().len(), 1, "the read still waits");
            past.page(&node, page(order.id, "high water at noon"));
        };
        let (got, ()) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(asked, answer) }).await.expect("answered");
        assert_eq!(texts(&got.unwrap()), ["high water at noon"]);
        assert!(past.pages.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A range keeps the sessions that went on at some time in it, from
    /// their start to their last change, words or none.
    #[test]
    fn a_range_finds_the_sessions_that_went_on_in_it() {
        let dir = scratch("range");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let span = |id: &str, began: Option<i64>, changed: i64| SessionRow { began, ..row(id, 1, "Tide tables", "tides at dover", changed) };
        let sent = SessionsFrame {
            source: "s".into(),
            rows: vec![
                span("early", Some(100), 150),
                span("across", Some(150), 400),
                span("late", Some(300), 350),
                span("no-start", None, 220),
            ],
            bodies: None,
        };
        past.take(&node, &sent).unwrap();
        let ids = |mut hits: Vec<Scored>| {
            hits.sort_by(by_newest);
            hits.iter().map(|hit| past.probes(&[*hit]).unwrap()[0].1.row.id.clone()).collect::<Vec<_>>()
        };
        let range = TimeRange { after: Some(200), before: Some(300) };
        assert_eq!(ids(past.scored_in("tide", None, None, &range).unwrap()), ["across", "no-start"]);
        assert_eq!(ids(past.newest_in(10, &range).unwrap()), ["across", "no-start"]);
        // Open at one end.
        assert_eq!(ids(past.scored_in("tide", None, None, &TimeRange { after: Some(351), before: None }).unwrap()), ["across"]);
        assert_eq!(ids(past.newest_in(10, &TimeRange { after: None, before: Some(150) }).unwrap()), ["early"]);
        // None given: every one, as before.
        assert_eq!(past.scored("tide", None, None).unwrap().len(), 4);
        assert_eq!(past.newest(10).unwrap().len(), 4);
    }

    /// Rows from a node that sends no entries: kept and found by their title
    /// and first message, and they hold no version back.
    #[test]
    fn the_highest_version_wins_and_words_are_found_in_title_and_first_message() {
        let dir = scratch("rows");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let source = "~/.claude/projects";
        let sent = SessionsFrame {
            source: source.into(),
            rows: vec![
                row("a", 1, "Fix the parser", "the parser drops commas", 10),
                row("b", 2, "Write the report", "a quarterly report on tides", 20),
            ],
            bodies: None,
        };
        assert_eq!(past.take(&node, &sent).unwrap(), Taken { written: 2, older: 0, ingested: 0, unreadable: 0 });
        // Sent again after a reconnect: nothing changes.
        assert_eq!(past.take(&node, &sent).unwrap(), Taken { written: 0, older: 2, ingested: 0, unreadable: 0 });
        assert_eq!(past.versions(&node), vec![SourceHave { source: source.into(), version: 2 }]);
        let hits = past.find("tide", None, None, 10).unwrap();
        assert_eq!(hits.iter().map(|held| held.row.id.as_str()).collect::<Vec<_>>(), ["b"]);
        assert_eq!(past.find("PARSER comma", Some(&node), Some(source), 10).unwrap().len(), 1);
        // A newer version changes it; an older one does not.
        let newer = SessionsFrame { source: source.into(), rows: vec![row("a", 3, "Fix the lexer", "the lexer drops commas", 30)], bodies: None };
        assert_eq!(past.take(&node, &newer).unwrap().written, 1);
        assert!(past.find("parser", None, None, 10).unwrap().is_empty());
        let older = SessionsFrame { source: source.into(), rows: vec![row("a", 2, "Old", "old", 5)], bodies: None };
        assert_eq!(past.take(&node, &older).unwrap().older, 1);
        assert_eq!(past.row(&node, source, "a").unwrap().row.title, "Fix the lexer");
        // Removed: kept as a row that says so, found no more.
        let gone = SessionsFrame { source: source.into(), rows: vec![SessionRow { id: "b".into(), version: 4, removed: true, ..SessionRow::default() }], bodies: None };
        past.take(&node, &gone).unwrap();
        assert!(past.row(&node, source, "b").unwrap().row.removed);
        // Not held whole: read from its node.
        assert!(!past.row(&node, source, "a").unwrap().ingested);
        assert!(past.kept_page(&node, source, "a", 0, None).is_none());
        assert!(past.find("tides", None, None, 10).unwrap().is_empty());
        assert_eq!(past.find("", None, None, 10).unwrap().len(), 1, "newest first, removed left out");
        assert_eq!(past.versions(&node)[0].version, 4);
        // A quote in what is searched for is only a character.
        assert!(past.find("\"", None, None, 10).unwrap().is_empty());
        past.forget(&node, source).unwrap();
        assert_eq!(past.count(), (0, 0));
        assert!(past.versions(&node).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Words in many newer sessions never bury the one that is about them:
    /// the most relevant first (a title says more than a word deep in a
    /// long body), the newest few kept besides, and the snippet long
    /// enough to hold the fact beside the word.
    #[test]
    fn the_most_relevant_session_comes_first_however_many_newer_ones_mention_its_words() {
        let dir = scratch("relevance");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let source = "~/.codex/sessions";
        let filler = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua ".repeat(30);
        let mut rows = vec![row("signup", 1, "boat.dev account sign up", "sign up for a boat.dev account", 1_000)];
        let mut bodies = vec![body(
            "signup",
            1,
            0,
            &["Signed up for the boat.dev account today. We picked the team plan and named the org rowan so every box bills there. The login email for the account is owner@example.com and the backup codes are in Keychain."],
            true,
        )];
        // Forty newer sessions mentioning the words in passing, deep in long bodies.
        let texts: Vec<String> = (0..40).map(|n| format!("{filler} the boat {filler} an account {n} {filler} sign the form {filler}")).collect();
        for (n, text) in texts.iter().enumerate() {
            let id = format!("newer-{n}");
            rows.push(row(&id, 1, &format!("Other work {n}"), "something else", 10_000 + n as i64));
            bodies.push(body(&id, 1, 0, &[text.as_str()], true));
        }
        past.take(&node, &frame(source, rows, bodies)).unwrap();

        let found = past.find("boat account sign", None, None, 10).unwrap();
        assert_eq!(found.len(), 10);
        assert_eq!(found[0].row.id, "signup", "{:?}", found.iter().map(|h| &h.row.id).collect::<Vec<_>>());
        assert!(found[0].relevance.is_some_and(|r| r < 0.0));
        assert!(found.windows(2).all(|pair| pair[0].relevance <= pair[1].relevance), "most relevant first");
        let snippet = found[0].snippet.as_deref().unwrap();
        assert!(snippet.contains("example.com"), "the fact beside the word: {snippet}");
        // The newest of them is there too, though no more relevant.
        assert!(found.iter().any(|held| held.row.id == "newer-39"), "the newest kept");
        // One alone: the most relevant only where nothing else fits.
        assert_eq!(past.find("boat account sign", None, None, 1).unwrap()[0].row.id, "signup");
        // No words: newest first, as before.
        assert_eq!(past.find("", None, None, 1).unwrap()[0].row.id, "newer-39");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_search_keeps_the_most_relevant_and_the_newest_few() {
        // Lower relevance is better.
        let hits: Vec<Scored> = (0..20).map(|n| Scored { n, relevance: -(20 - n) as f64, changed: n }).collect();
        // Limit 9: the 6 most relevant (0..=5), and the 3 newest of the rest (19, 18, 17).
        let picked: Vec<i64> = pick_hits(hits.clone(), 9).into_iter().map(|(n, _)| n).collect();
        assert_eq!(picked, [0, 1, 2, 3, 4, 5, 17, 18, 19]);
        assert_eq!(pick_hits(hits.clone(), 3).into_iter().map(|(n, _)| n).collect::<Vec<_>>(), [0, 1, 19]);
        assert_eq!(pick_hits(hits.clone(), 1).into_iter().map(|(n, _)| n).collect::<Vec<_>>(), [0]);
        assert!(pick_hits(hits.clone(), 0).is_empty());
        assert_eq!(pick_hits(hits[..4].to_vec(), 9).len(), 4);
    }

    /// A snippet is cut where most of the words are, together: a body that
    /// names one word early and all of them later shows the later place.
    #[test]
    fn a_snippet_shows_where_most_of_the_words_are_together() {
        let terms = query_terms("boat.dev account sign");
        assert_eq!(terms, ["boat", "dev", "account", "sign"]);
        let filler = "lorem ipsum dolor sit amet ".repeat(20);
        let body = format!("An account was mentioned. {filler} We signed up for boat.dev with the account owner@example.com today. {filler}");
        let snippet = snippet_of(&terms, [Some(body.as_str()), Some("first message"), Some("title")]).unwrap();
        assert!(snippet.contains("[signed] up for [boat].[dev] with the [account] owner@example.com"), "{snippet}");
        assert!(snippet.starts_with('…') && snippet.ends_with('…'), "cut both ends: {snippet}");
        assert!(!snippet.contains("An account was mentioned"), "the lone mention loses: {snippet}");
        assert!(tokens(&snippet).count() <= SNIPPET_TOKENS + 4, "{snippet}");
        // Not in the body: the first message, then the title.
        assert_eq!(snippet_of(&terms, [Some("nothing here"), Some("sign up on boat.dev"), Some("Boat")]).as_deref(), Some("[sign] up on [boat].[dev]"));
        assert_eq!(snippet_of(&terms, [Some("nothing"), Some("nor here"), Some("Boat dev")]).as_deref(), Some("[Boat] [dev]"));
        assert_eq!(snippet_of(&terms, [None, Some(""), Some("about tides")]).as_deref(), Some("about tides"), "none match: the start of what there is");
        assert_eq!(snippet_of(&terms, [None, None, None]), None);
        // Words joined by marks are the index's words; accents fold.
        let terms = query_terms("trading-core café");
        assert_eq!(terms, ["trading", "core", "cafe"]);
        assert_eq!(snippet_of(&terms, [Some("Branch for Trading-Core: main-dev, at the Café"), None, None]).as_deref(), Some("Branch for [Trading]-[Core]: main-dev, at the [Café]"));
        assert_eq!(term_of("design", &query_terms("sign")), None, "never inside a word");
        assert_eq!(term_of("Signed", &query_terms("sign")), Some(0));
        assert_eq!(term_of("Signup", &query_terms("sign")), None, "a short word only as the search matched it");
        assert_eq!(term_of("Gateways", &query_terms("gateway")), Some(0), "a long one as the start of a word");
        // A long body is read once, with no copy per word.
        let long = format!("{} the boat account sign {}", "word ".repeat(200_000), "word ".repeat(1_000));
        let snippet = snippet_of(&query_terms("boat account sign"), [Some(long.as_str()), None, None]).unwrap();
        assert!(snippet.contains("[boat] [account] [sign]"), "{snippet}");
    }

    /// A word in fewer sessions tells more: `boat` before `account`, though
    /// shorter.
    #[test]
    fn the_index_says_how_many_sessions_hold_a_word() {
        let dir = scratch("vocab");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let mut rows = Vec::new();
        for n in 0..12 {
            let title = if n < 2 { "boat.dev account" } else { "account settings" };
            rows.push(row(&format!("s{n}"), 1, title, "", n));
        }
        past.take(&node, &SessionsFrame { source: "s".into(), rows, bodies: None }).unwrap();
        let words: Vec<String> = ["account", "boat", "dev", "zebra", "boat.dev", "Account"].iter().map(|w| w.to_string()).collect();
        let docs = past.doc_freqs(&words).unwrap();
        assert_eq!((docs["account"], docs["boat"], docs["dev"], docs["zebra"], docs["boat.dev"], docs["Account"]), (12, 2, 2, 0, 2, 12));
        // Opened again (the vocabulary is the connection's own): still there.
        drop(past);
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        assert_eq!(past.doc_freqs(&["boat".to_owned()]).unwrap()["boat"], 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A short word, or a short last part of a word the index splits, is
    /// matched whole: never as the start of every word in a large index.
    /// A plural is looked for by its stem, each clause once.
    #[test]
    fn a_short_word_is_matched_whole_and_a_plural_by_its_stem() {
        assert_eq!(fts_match_query("1 2 a go s3").as_deref(), Some("\"1\" AND \"2\" AND \"go\" AND \"s3\""), "`a` says nothing beside the rest");
        assert_eq!(fts_match_query("l_i").as_deref(), Some("\"l i\""), "a short tail: a phrase matched whole");
        assert_eq!(fts_match_query("job_start").as_deref(), Some("\"job start\"*"));
        assert_eq!(fts_match_query("acme.test zephyr-relay").as_deref(), Some("\"acme test\" AND \"zephyr relay\"*"), "a compound's short tail exactly as written");
        assert_eq!(fts_match_query("boat.dev main.rs").as_deref(), Some("\"boat dev\" AND \"main rs\""), "never `boat devved`");
        assert_eq!(fts_match_query("2026 443 731 v1.2 port-8080").as_deref(), Some("\"2026\" AND \"443\" AND \"731\" AND \"v1 2\" AND \"port 8080\""), "a number is matched whole");
        assert_eq!(
            fts_match_query("webhooks Webhook class bus").as_deref(),
            Some("\"webhook\"* AND \"class\"* AND (\"bus\" OR \"buses\" OR \"bused\" OR \"busing\")"),
            "stems, folded, each once"
        );
        assert_eq!(fts_match_query("Café's \"quoted\" NOT").as_deref(), Some("\"cafe s\" AND \"quoted\"*"), "no query syntax gets through");
        assert_eq!(fts_match_query("  ?? -- "), None);
        assert_eq!(fts_match_query(""), None);
        assert_eq!((plural_stem("webhooks"), plural_stem("class"), plural_stem("bus"), plural_stem("dogs")), ("webhook", "class", "bus", "dog"));
    }

    /// Searches with short words and plurals find what they should, and
    /// a word in more sessions than a search reads keeps the most relevant
    /// and the newest.
    #[test]
    fn a_search_with_short_words_and_plurals_finds_the_right_sessions() {
        let dir = scratch("short-words");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let rows = vec![
            row("hook", 1, "Zephyr webhook retries", "the webhook retries 3 times", 1_000),
            row("li", 1, "Matrix notes", "the l_i entry of the nova matrix", 2_000),
            row("lily", 1, "Lily garden", "lily and lilac in the garden", 3_000),
            row("v1", 1, "Release 1", "release 1 of acme", 4_000),
            row("v15", 1, "Release 15", "release 15 of acme", 5_000),
        ];
        past.take(&node, &SessionsFrame { source: "s".into(), rows, bodies: None }).unwrap();
        let ids = |words: &str| {
            let mut found: Vec<String> = past.find(words, None, None, 10).unwrap().into_iter().map(|held| held.row.id).collect();
            found.sort();
            found
        };
        assert_eq!(ids("webhooks"), ["hook"], "a plural finds the word");
        assert_eq!(ids("l_i matrix"), ["li"], "`l i` whole: never `lily` or `lilac`");
        assert_eq!(ids("release 1"), ["v1"], "`1` whole: never `15`");
        assert_eq!(ids("acme release"), ["v1", "v15"]);
        let docs = past.doc_freqs(&["webhooks".to_owned(), "releases".to_owned(), "class".to_owned()]).unwrap();
        assert_eq!((docs["webhooks"], docs["releases"], docs["class"]), (1, 2, 0), "a plural none holds is counted as its stem");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_word_in_more_sessions_than_are_read_keeps_the_most_relevant_and_the_newest() {
        let dir = scratch("bounded");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let total = SCORED_REL_MOST + 400;
        // The newer a session, the longer and so the less relevant: the
        // most relevant are the oldest, the newest the least relevant.
        let mut rows: Vec<SessionRow> = (0..total).map(|n| row(&format!("s{n}"), 1, "notes", &format!("nova {}", "filler ".repeat(1 + n / 40)), 10_000 + n as i64)).collect();
        // The oldest says it most, in its title: the most relevant.
        rows[0] = row("best", 1, "nova nova nova", "nova", 1);
        past.take(&node, &SessionsFrame { source: "s".into(), rows, bodies: None }).unwrap();
        let hits = past.scored("nova", None, None).unwrap();
        assert_eq!(hits.len(), SCORED_REL_MOST + SCORED_REC_MOST, "the most relevant and the newest, apart");
        let mut seen = std::collections::HashSet::new();
        assert!(hits.iter().all(|hit| seen.insert(hit.n)), "each once");
        let newest = hits.iter().map(|hit| hit.changed).max().unwrap();
        assert_eq!(newest, 10_000 + total as i64 - 1, "the newest is read");
        let least = hits.iter().map(|hit| hit.relevance).fold(f64::MAX, f64::min);
        let best = hits.iter().find(|hit| hit.changed == 1).expect("the most relevant is read");
        assert_eq!(best.relevance, least);
        let found = past.find("nova", None, None, 5).unwrap();
        assert_eq!(found[0].row.id, "best", "{:?}", found.iter().map(|h| &h.row.id).collect::<Vec<_>>());
        assert!(found.iter().any(|held| held.row.id == format!("s{}", total - 1)), "the newest kept");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Matches stream through two bounded heaps: the lowest BM25 and the
    /// latest changes are kept, each match once however both keep it.
    #[test]
    fn matches_stream_into_the_most_relevant_and_the_newest_each_once() {
        let mut kept = Kept::new(3, 2);
        // n: relevance falls as n rises (more relevant); changed rises with n
        // but the two newest are n 0 and 1.
        for n in 0..10i64 {
            let changed = if n < 2 { 1_000 + n } else { n };
            kept.offer(Scored { n, relevance: -(n as f64), changed });
        }
        let mut ns: Vec<i64> = kept.into_hits().into_iter().map(|hit| hit.n).collect();
        ns.sort();
        assert_eq!(ns, [0, 1, 7, 8, 9]);
        // One kept by both: once.
        let mut kept = Kept::new(2, 2);
        for n in 0..5i64 {
            kept.offer(Scored { n, relevance: -(n as f64), changed: n });
        }
        let mut ns: Vec<i64> = kept.into_hits().into_iter().map(|hit| hit.n).collect();
        ns.sort();
        assert_eq!(ns, [3, 4]);
        assert!(Kept::new(0, 0).into_hits().is_empty());
    }

    /// A number is matched whole: `731` never finds `7311`.
    #[test]
    fn a_number_never_finds_the_longer_numbers_it_starts() {
        let dir = scratch("numbers");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let rows = vec![row("short", 1, "Gateway", "the gateway is on port 731", 1), row("long", 1, "Gateway", "the gateway moved to port 7311", 2), row("stamp", 1, "Log", "logged at 20260114", 3)];
        past.take(&node, &SessionsFrame { source: "s".into(), rows, bodies: None }).unwrap();
        let ids = |words: &str| past.find(words, None, None, 10).unwrap().into_iter().map(|held| held.row.id).collect::<Vec<_>>();
        assert_eq!(ids("port 731"), ["short"]);
        // Few hold every word of three: the one without the number comes
        // too (a relaxed search for the others), after the one with it.
        assert_eq!(ids("gateway port 731"), ["short", "long"]);
        assert!(ids("731").iter().all(|id| id == "short"), "the number alone never finds the longer one");
        assert!(ids("2026").is_empty(), "a year never finds every timestamp in it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Words said far apart in one long text: the snippet shows both
    /// places, joined; where one place holds every word, one place alone.
    #[test]
    fn a_snippet_shows_a_second_place_for_words_said_far_from_the_first() {
        let terms = query_terms("zephyr gateway port webhooks");
        assert_eq!(terms, ["zephyr", "gateway", "port", "webhook"]);
        let filler = "lorem ipsum dolor sit amet ".repeat(40);
        let body = format!("{filler} The zephyr gateway listens on port 7311 for everyone. {filler} Separately the webhook relay was retired in spring. {filler}");
        let snippet = snippet_of(&terms, [Some(body.as_str()), None, None]).unwrap();
        assert!(snippet.contains("[zephyr] [gateway] listens on [port] 7311"), "{snippet}");
        assert!(snippet.contains("[webhook] relay was retired"), "the second place: {snippet}");
        assert_eq!(snippet.matches(" … ").count(), 1, "two places, joined once: {snippet}");
        assert!(snippet.find("7311").unwrap() < snippet.find("relay").unwrap(), "in the text's order");
        assert!(tokens(&snippet).count() <= SNIPPET_TOKENS + SECOND_WINDOW_TOKENS + 4, "{snippet}");
        // The second place said first: still in the text's order.
        let before = format!("{filler} Separately the webhook relay was retired in spring. {filler} The zephyr gateway listens on port 7311 for everyone. {filler}");
        let snippet = snippet_of(&terms, [Some(before.as_str()), None, None]).unwrap();
        assert!(snippet.find("relay").unwrap() < snippet.find("7311").unwrap(), "{snippet}");
        // Every word in one place: that place alone.
        let one = format!("{filler} The zephyr gateway port for webhooks is 7311. {filler}");
        let snippet = snippet_of(&terms, [Some(one.as_str()), None, None]).unwrap();
        assert!(!snippet.contains(" … "), "{snippet}");
        assert!(snippet.contains("[webhooks] is 7311"), "a plural marked by its stem: {snippet}");
    }

    #[test]
    fn whole_sessions_are_kept_searched_and_read_from_the_hub() {
        let dir = scratch("whole");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let source = "~/sessions";
        let sent = frame(
            source,
            vec![row("a", 1, "Fix the parser", "the parser drops commas", 10), row("b", 2, "Tide tables", "a report on tides", 20)],
            vec![
                body("a", 1, 0, &["the parser drops commas", "The lexer splits on a semicolon first.", "Fixed it."], true),
                body("b", 2, 0, &["a report on tides", "High water at Dover is at 06:14."], true),
            ],
        );
        assert_eq!(past.take(&node, &sent).unwrap(), Taken { written: 2, older: 0, ingested: 2, unreadable: 0 });
        assert_eq!(past.ingested(&node, source), (2, 0));
        assert_eq!(past.versions(&node), vec![SourceHave { source: source.into(), version: 2 }]);
        // Words from inside a session are found, with where they are.
        let hits = past.find("semicolon", None, None, 10).unwrap();
        assert_eq!(hits.iter().map(|held| held.row.id.as_str()).collect::<Vec<_>>(), ["a"]);
        assert!(hits[0].ingested);
        assert!(hits[0].snippet.as_deref().is_some_and(|snippet| snippet.contains("[semicolon]")), "{:?}", hits[0].snippet);
        // Every word, in the title, the first message or the body.
        assert_eq!(past.find("tide dover", None, None, 10).unwrap().len(), 1);
        assert!(past.find("tide semicolon", None, None, 10).unwrap().is_empty());
        // Read in pages from the hub's store.
        let page = past.kept_page(&node, source, "a", 0, Some(2)).unwrap();
        assert_eq!((texts(&page), page.next), (vec!["the parser drops commas", "The lexer splits on a semicolon first."], Some(2)));
        let page = past.kept_page(&node, source, "a", 2, Some(2)).unwrap();
        assert_eq!((texts(&page), page.next), (vec!["Fixed it."], None));
        // The same frame again changes nothing.
        assert_eq!(past.take(&node, &sent).unwrap(), Taken { written: 0, older: 2, ingested: 0, unreadable: 0 });
        // A newer version: what it said before is no longer found, and until
        // its entries are in it is read from its node.
        let newer = frame(source, vec![row("a", 3, "Fix the lexer", "the lexer", 30)], Vec::new());
        assert_eq!(past.take(&node, &newer).unwrap(), Taken { written: 1, older: 0, ingested: 0, unreadable: 0 });
        assert_eq!(past.find("semicolon", None, None, 10).unwrap().len(), 1, "found by what it said until the new entries are in");
        assert_eq!(past.find("lexer", None, None, 10).unwrap().len(), 1, "the new title is what is found");
        assert!(past.kept_page(&node, source, "a", 0, None).is_none());
        assert_eq!(past.versions(&node)[0].version, 2, "held back to before the session not in whole");
        assert_eq!(past.ingested(&node, source), (1, 0));
        past.take(&node, &frame(source, Vec::new(), vec![body("a", 3, 0, &["the lexer", "Now on a comma."], true)])).unwrap();
        assert_eq!(texts(&past.kept_page(&node, source, "a", 0, None).unwrap()), ["the lexer", "Now on a comma."]);
        assert!(past.find("semicolon", None, None, 10).unwrap().is_empty(), "what it said before is gone");
        assert_eq!(past.versions(&node)[0].version, 3);
        // Entries of a version the hub does not hold are left out.
        assert_eq!(past.take(&node, &frame(source, Vec::new(), vec![body("a", 1, 0, &["old"], true)])).unwrap().ingested, 0);
        assert_eq!(past.take(&node, &frame(source, Vec::new(), vec![body("nobody", 1, 0, &["old"], true)])).unwrap().ingested, 0);
        assert_eq!(texts(&past.kept_page(&node, source, "a", 0, None).unwrap()), ["the lexer", "Now on a comma."]);
        // Removed: its entries are found no more.
        past.take(&node, &frame(source, vec![SessionRow { id: "b".into(), version: 4, removed: true, ..SessionRow::default() }], Vec::new())).unwrap();
        assert!(past.find("dover", None, None, 10).unwrap().is_empty());
        assert!(past.kept_page(&node, source, "b", 0, None).is_none());
        assert_eq!(past.versions(&node)[0].version, 4, "a removed session holds nothing back");
        // A source removed: rows and entries go.
        past.forget(&node, source).unwrap();
        assert_eq!(past.count(), (0, 0));
        assert!(past.find("comma", None, None, 10).unwrap().is_empty());
        let left: i64 = past.conn().query_row("SELECT count(*) FROM entry", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_long_session_comes_in_parts_and_one_cut_off_is_sent_again_from_its_start() {
        let dir = scratch("parts");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let source = "~/sessions";
        past.take(&node, &frame(source, vec![row("a", 1, "Short", "hi", 10)], vec![body("a", 1, 0, &["hi"], true)])).unwrap();
        // The long one's first part, then the connection drops.
        past.take(&node, &frame(source, vec![row("b", 2, "Long", "go", 20)], vec![body("b", 2, 0, &["go", "one"], false)])).unwrap();
        assert!(past.kept_page(&node, source, "b", 0, None).is_none(), "not whole yet");
        assert_eq!(past.versions(&node)[0].version, 1, "the node sends it again");
        // A part that does not follow on is left out.
        past.take(&node, &frame(source, Vec::new(), vec![body("b", 2, 5, &["five"], true)])).unwrap();
        assert!(past.kept_page(&node, source, "b", 0, None).is_none());
        // Sent again from its start, in two parts.
        assert_eq!(past.take(&node, &frame(source, vec![row("b", 2, "Long", "go", 20)], vec![body("b", 2, 0, &["go", "one"], false)])).unwrap(), Taken { written: 0, older: 1, ingested: 0, unreadable: 0 });
        assert_eq!(past.take(&node, &frame(source, Vec::new(), vec![body("b", 2, 2, &["two", "three"], true)])).unwrap().ingested, 1);
        assert_eq!(texts(&past.kept_page(&node, source, "b", 0, None).unwrap()), ["go", "one", "two", "three"]);
        assert_eq!(past.versions(&node)[0].version, 2);
        assert_eq!(past.find("three", None, None, 10).unwrap().len(), 1);
        // One the node could not read whole is read from the node, and holds
        // nothing back.
        let mut broken = body("c", 3, 0, &[], true);
        broken.error = Some("the harness's command failed".into());
        past.take(&node, &frame(source, vec![row("c", 3, "Broken", "x", 30)], vec![broken])).unwrap();
        assert!(past.kept_page(&node, source, "c", 0, None).is_none());
        assert!(!past.row(&node, source, "c").unwrap().ingested);
        assert_eq!(past.versions(&node)[0].version, 3);
        assert_eq!(past.ingested(&node, source), (2, 1));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A store from before entries were sent: its rows are found as before,
    /// and the versions go back so their nodes send their entries.
    #[test]
    fn a_store_from_before_is_indexed_again_and_its_sessions_asked_for_whole() {
        let dir = scratch("before");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE session (n INTEGER PRIMARY KEY, node TEXT NOT NULL, source TEXT NOT NULL, id TEXT NOT NULL, version INTEGER NOT NULL,
                   removed INTEGER NOT NULL DEFAULT 0, row TEXT NOT NULL, changed INTEGER NOT NULL DEFAULT 0, UNIQUE (node, source, id));
                 CREATE TABLE source_version (node TEXT NOT NULL, source TEXT NOT NULL, version INTEGER NOT NULL, PRIMARY KEY (node, source)) WITHOUT ROWID;
                 CREATE VIRTUAL TABLE session_text USING fts5 (title, first);",
            )
            .unwrap();
            for (id, version, title) in [("a", 4, "Fix the parser"), ("b", 7, "Tide tables")] {
                let text = serde_json::to_string(&row(id, version, title, "", version as i64)).unwrap();
                conn.execute("INSERT INTO session (node, source, id, version, row, changed) VALUES (?1, 's', ?2, ?3, ?4, ?3)", params![node.as_str(), id, version, text]).unwrap();
            }
            conn.execute("INSERT INTO source_version VALUES (?1, 's', 7)", params![node.as_str()]).unwrap();
        }
        let past = Past::open(&path).unwrap();
        assert_eq!(past.find("parser", None, None, 10).unwrap().len(), 1);
        assert_eq!(past.versions(&node), vec![SourceHave { source: "s".into(), version: 3 }]);
        past.take(&node, &frame("s", vec![row("a", 4, "Fix the parser", "", 4)], vec![body("a", 4, 0, &["a comma"], true)])).unwrap();
        assert_eq!(past.versions(&node)[0].version, 6);
        // A node from before sends the rows again without entries: nothing
        // is held back from then.
        past.take(&node, &SessionsFrame { source: "s".into(), rows: vec![row("b", 7, "Tide tables", "", 7)], bodies: None }).unwrap();
        assert_eq!(past.versions(&node)[0].version, 7);
        drop(past);
        // Opened again: nothing is indexed twice.
        let past = Past::open(&path).unwrap();
        assert_eq!(past.find("parser", None, None, 10).unwrap().len(), 1);
        assert_eq!(past.find("comma", None, None, 10).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A version that only adds entries goes on from the last one's: only
    /// what was added comes.
    #[test]
    fn a_newer_version_goes_on_from_the_entries_of_the_one_before() {
        let dir = scratch("base");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let source = "~/sessions";
        past.take(&node, &frame(source, vec![row("a", 1, "Live", "one", 10)], vec![body("a", 1, 0, &["one", "two", "three"], true)])).unwrap();
        let mut added = body("a", 2, 3, &["four"], true);
        added.base = Some(1);
        assert_eq!(past.take(&node, &frame(source, vec![row("a", 2, "Live", "one", 20)], vec![added])).unwrap().ingested, 1);
        assert_eq!(texts(&past.kept_page(&node, source, "a", 0, None).unwrap()), ["one", "two", "three", "four"]);
        assert_eq!(past.find("four", None, None, 10).unwrap().len(), 1);
        // The last entry changed as well: on from one before it.
        let mut changed = body("a", 3, 3, &["four, and more", "five"], true);
        changed.base = Some(2);
        past.take(&node, &frame(source, vec![row("a", 3, "Live", "one", 30)], vec![changed])).unwrap();
        assert_eq!(texts(&past.kept_page(&node, source, "a", 0, None).unwrap()), ["one", "two", "three", "four, and more", "five"]);
        // On from a version the hub does not hold: left out, and the session
        // is asked for again from its start.
        let mut stranger = body("a", 4, 5, &["six"], true);
        stranger.base = Some(1);
        assert_eq!(past.take(&node, &frame(source, vec![row("a", 4, "Live", "one", 40)], vec![stranger])).unwrap().ingested, 0);
        assert!(past.kept_page(&node, source, "a", 0, None).is_none());
        assert_eq!(past.versions(&node)[0].version, 3);
        // On from more entries than the hub holds: left out too.
        let mut beyond = body("a", 4, 9, &["six"], true);
        beyond.base = Some(3);
        past.take(&node, &frame(source, Vec::new(), vec![beyond])).unwrap();
        assert!(past.kept_page(&node, source, "a", 0, None).is_none());
        past.take(&node, &frame(source, Vec::new(), vec![body("a", 4, 0, &["one", "six"], true)])).unwrap();
        assert_eq!(texts(&past.kept_page(&node, source, "a", 0, None).unwrap()), ["one", "six"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Sessions a node from before sent alone are asked for again once it
    /// sends entries: when it says so in its hello, or with its first entries.
    #[test]
    fn a_node_that_sends_entries_now_is_asked_again_for_what_it_sent_alone() {
        let dir = scratch("upgrade");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let other: NodeId = IdGen::new().id(2);
        for node in [&node, &other] {
            past.take(node, &SessionsFrame { source: "s".into(), rows: vec![row("a", 1, "Old", "", 1), row("b", 2, "Old too", "", 2)], bodies: None }).unwrap();
            assert_eq!(past.versions(node)[0].version, 2, "rows alone hold nothing back");
        }
        // Says so in its hello.
        assert_eq!(past.sends_bodies(&node).unwrap(), 2);
        assert_eq!(past.versions(&node)[0].version, 0, "both are asked for again");
        assert_eq!(past.versions(&other)[0].version, 2, "another node's are its own");
        past.take(&node, &frame("s", vec![row("a", 1, "Old", "", 1), row("b", 2, "Old too", "", 2)], vec![body("a", 1, 0, &["x"], true), body("b", 2, 0, &["y"], true)])).unwrap();
        assert_eq!(past.versions(&node)[0].version, 2);
        assert_eq!(past.ingested(&node, "s"), (2, 0));
        // Or with its first entries, of another source.
        past.take(&other, &frame("t", vec![row("c", 1, "New", "", 3)], vec![body("c", 1, 0, &["z"], true)])).unwrap();
        let versions = past.versions(&other);
        assert_eq!(versions.iter().find(|have| have.source == "s").unwrap().version, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_session_its_node_could_not_read_is_asked_for_again_later_and_less_often() {
        let dir = scratch("retry");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let failed = |version: u64| {
            let mut broken = body("a", version, 0, &[], true);
            broken.error = Some("the harness's command failed".into());
            broken
        };
        assert_eq!(past.take(&node, &frame("s", vec![row("a", 1, "Broken", "", 1)], vec![failed(1)])).unwrap().unreadable, 1);
        assert_eq!(past.ingested(&node, "s"), (0, 1));
        let now = now_ms();
        assert!(past.retries_at(&node, now).is_empty(), "not at once");
        assert_eq!(past.retries_at(&node, now + 61_000), vec![SourceRetry { source: "s".into(), sessions: vec!["a".into()] }]);
        // Fails again: waits twice as long.
        past.take(&node, &frame("s", Vec::new(), vec![failed(1)])).unwrap();
        let now = now_ms();
        assert!(past.retries_at(&node, now + 61_000).is_empty());
        assert_eq!(past.retries_at(&node, now + 121_000).len(), 1);
        // Read at last: held whole, and asked for no more.
        assert_eq!(past.take(&node, &frame("s", Vec::new(), vec![body("a", 1, 0, &["at last"], true)])).unwrap().ingested, 1);
        assert_eq!(past.ingested(&node, "s"), (1, 0));
        assert!(past.retries_at(&node, now + 100_000_000).is_empty());
        assert_eq!(texts(&past.kept_page(&node, "s", "a", 0, None).unwrap()), ["at last"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Only a word of five characters or more is matched as the start of
    /// longer ones; a shorter one whole, or as its plural whole; words of
    /// how a question is put are left out where anything else is there.
    #[test]
    fn a_word_under_five_characters_is_matched_whole_and_stopwords_are_left_out() {
        assert_eq!(fts_match_query("port").as_deref(), Some("(\"port\" OR \"ports\" OR \"ported\" OR \"porting\")"));
        assert_eq!(fts_match_query("ports").as_deref(), fts_match_query("port").as_deref(), "a plural by its stem");
        assert_eq!(fts_match_query("sign").as_deref(), Some("(\"sign\" OR \"signs\" OR \"signed\" OR \"signing\")"));
        assert_eq!(fts_match_query("deploy").as_deref(), Some("\"deploy\"*"));
        assert_eq!(fts_match_query("relay").as_deref(), Some("\"relay\"*"), "five characters: the start of a word");
        assert_eq!(fts_match_query("box save").as_deref(), Some("(\"box\" OR \"boxes\" OR \"boxed\" OR \"boxing\") AND (\"save\" OR \"saves\" OR \"saved\" OR \"saving\")"));
        assert_eq!(
            fts_match_query("what is the deploy schedule for the gateway").as_deref(),
            Some("\"deploy\"* AND \"schedule\"* AND \"gateway\"*"),
            "no `\"the\"*` reading most of the index"
        );
        assert_eq!(fts_match_query("The For the").as_deref(), Some("\"the\" AND \"for\""), "only stopwords: each matched whole");
        assert_eq!(fts_match_query("this is").as_deref(), Some("\"this\" AND \"is\""), "never stemmed to `thi`");
        for clause in fts_match_query("the a an of set run go s3 1 l_i ab-cd").unwrap().split(" AND ") {
            assert!(!clause.ends_with('*'), "no short prefix: {clause}");
        }
        assert_eq!(query_terms("the parser of the tides"), ["parser", "tide"]);
        assert_eq!(query_terms("the for"), ["the", "for"]);
        assert_eq!(short_forms("copy"), ["copies", "copied", "copying"]);
        assert_eq!(short_forms("stop"), ["stops", "stoped", "stoping", "stopped", "stopping"]);
        assert_eq!(short_forms("day"), ["days", "dayed", "daying"]);
        assert_eq!(short_forms("pass"), ["passes", "passed", "passing"]);
        assert_eq!(short_forms("bus"), ["buses", "bused", "busing"]);
        assert!(short_forms("bias").is_empty() && short_forms("a1").is_empty());
        assert_eq!(fts_match_query("日本語").as_deref(), Some("\"日本語\"*"), "not Latin letters: the start of a word from three");
        assert_eq!(fts_match_query("2026").as_deref(), Some("\"2026\""));
    }

    #[test]
    fn a_search_with_stopwords_and_short_words_finds_the_session_about_them() {
        let dir = scratch("stopwords");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let rows = vec![
            row("parser", 1, "Fix parser", "commas break it", 1),
            row("ports", 1, "Gateway", "it listens on two ports", 2),
            row("portal", 1, "Portal", "the portal page", 3),
            row("signed", 1, "Paperwork", "we signed the lease", 4),
            row("signal", 1, "Radio", "a weak signal", 5),
            row("passed", 1, "Checks", "all checks passed", 6),
            row("cjk", 1, "メモ", "日本語の文書", 7),
        ];
        past.take(&node, &SessionsFrame { source: "s".into(), rows, bodies: None }).unwrap();
        let ids = |words: &str| {
            let mut found: Vec<String> = past.find(words, None, None, 10).unwrap().into_iter().map(|held| held.row.id).collect();
            found.sort();
            found
        };
        assert_eq!(ids("what is the parser for"), ["parser"], "found though it never says `the`");
        assert_eq!(ids("port"), ["ports"], "a plural of a short word, never `portal`");
        assert_eq!(ids("sign"), ["signed"], "a short verb finds its past, never `signal`");
        assert_eq!(ids("did the checks pass"), ["passed"]);
        assert_eq!(ids("日本語"), ["cjk"], "a word not in Latin letters as the start of a token");
        // A short word is marked only where the search matched it.
        let terms = query_terms("port sign");
        assert_eq!((term_of("portal", &terms), term_of("ports", &terms), term_of("Signed", &terms), term_of("signal", &terms)), (None, Some(0), Some(1), None));
        assert_eq!(ids("the"), ["portal", "signed"], "only a stopword: matched whole");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_harness_scaffolding_block_is_left_out_and_what_was_said_kept() {
        let said = strip_harness_scaffolding("before <skills>\nskill: zebra\n</skills> after");
        assert_eq!(said, "before  after");
        assert_eq!(strip_harness_scaffolding("<system-reminder kind=\"x\">hidden</system-reminder>kept <identity>me</identity>too"), "kept too");
        assert_eq!(
            strip_harness_scaffolding("a<available_skills>x</available_skills>b<mcp_servers>y</mcp_servers>c<user_information>z</user_information>d"),
            "abcd"
        );
        assert_eq!(strip_harness_scaffolding("keep <identity>still mine, never closed"), "keep still mine, never closed", "an unclosed block loses only its tag");
        assert_eq!(strip_harness_scaffolding("a <skillset>b</skillset> and <skills"), "a <skillset>b</skillset> and <skills", "only whole tags");
        assert_eq!(strip_harness_scaffolding("été <skills>日本語</skills> 終わり"), "été  終わり");
        assert!(matches!(strip_harness_scaffolding("nothing to strip <b>here</b>"), std::borrow::Cow::Borrowed(_)));
        // A `<tag` with no `>` on its line soon after is prose: nothing far
        // after it is lost.
        assert_eq!(strip_harness_scaffolding("we use <skills and more\nlater a > sign"), "we use <skills and more\nlater a > sign");
        let far = format!("<identity {}> kept", "x".repeat(TAG_ATTRIBUTES_MOST + 10));
        assert_eq!(strip_harness_scaffolding(&far), far);
        assert_eq!(strip_harness_scaffolding(""), "");
    }

    #[test]
    fn what_was_said_and_what_tools_did_are_indexed_apart_within_their_room() {
        let entry = PastEntry {
            text: Some("We chose <skills>marmalade</skills> the blue plan".into()),
            note: Some("a note".into()),
            tool: Some("shell".into()),
            output: Some(format!("zebrafish {} narwhal", "é".repeat(600))),
            thinking: Some("weighing it".into()),
            ..PastEntry::default()
        };
        let (mut said, mut detail) = (String::new(), String::new());
        words_of_v2(&entry, &mut said, &mut detail);
        assert_eq!(said, "We chose  the blue plan\na note");
        assert!(detail.starts_with("shell\nweighing it\nzebrafish "), "{detail}");
        assert!(!detail.contains("narwhal"), "only the head of an output");
        // A block that runs past the head of a field is left out whole.
        let wrapped = PastEntry { input: Some(format!("<system-reminder>{}</system-reminder>the command", "secret ".repeat(200))), ..PastEntry::default() };
        let (mut said, mut detail) = (String::new(), String::new());
        words_of_v2(&wrapped, &mut said, &mut detail);
        assert_eq!(detail, "the command");
        assert!(detail.len() <= "shell\nweighing it\n".len() + DETAIL_FIELD_MOST);
        // Each room is kept, cut where a character starts.
        let long = PastEntry { text: Some("日本".repeat(SAID_INDEXED)), output: Some("é".repeat(DETAIL_FIELD_MOST)), ..PastEntry::default() };
        let (mut said, mut detail) = (String::new(), String::new());
        for _ in 0..(DETAIL_INDEXED / DETAIL_FIELD_MOST + 10) {
            words_of_v2(&long, &mut said, &mut detail);
        }
        assert!(said.len() <= SAID_INDEXED && said.len() > SAID_INDEXED - 4, "{}", said.len());
        assert!(detail.len() <= DETAIL_INDEXED && detail.len() > DETAIL_INDEXED - DETAIL_FIELD_MOST, "{}", detail.len());
        let first = first_indexed(&format!("<system-reminder>x</system-reminder>{}", "ü".repeat(FIRST_INDEXED)));
        assert!(first.len() <= FIRST_INDEXED && first.starts_with('ü') && first.chars().all(|c| c == 'ü'));
        assert_eq!((head("aé", 2), head("aé", 3), head("", 4)), ("a", "aé", ""));
    }

    /// A word only a tool's output says is found, with a snippet from it;
    /// one a person said comes before it.
    #[test]
    fn what_was_said_outweighs_a_tools_output_and_the_output_is_a_snippets_last_resort() {
        let dir = scratch("detail");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let tool = |output: &str| PastEntry { tool: Some("shell".into()), output: Some(output.into()), ..PastEntry::default() };
        let listing = format!("{} kubectl rollout restart gateway {}", "drwxr-xr-x ".repeat(5), "drwxr-xr-x ".repeat(5));
        let rows = vec![row("listed", 1, "Cleanup", "tidy", 10), row("decided", 1, "Rollout", "plans", 5)];
        let bodies = vec![
            SessionBody { id: "listed".into(), version: 1, from: 0, base: None, entries: vec![said("tidy the folder"), tool(&listing)], done: true, error: None },
            SessionBody { id: "decided".into(), version: 1, from: 0, base: None, entries: vec![said("We restart the gateway with kubectl rollout after each deploy.")], done: true, error: None },
        ];
        past.take(&node, &frame("s", rows, bodies)).unwrap();
        let found = past.find("kubectl rollout", None, None, 10).unwrap();
        assert_eq!(found.iter().map(|held| held.row.id.as_str()).collect::<Vec<_>>(), ["decided", "listed"], "said first");
        let snippet = found[1].snippet.as_deref().unwrap();
        assert!(snippet.contains("[kubectl] [rollout] restart"), "from the tool's output: {snippet}");
        // Said holds one of three words, the tool's output the other two:
        // a second place from the output.
        let terms = query_terms("tidy kubectl restart");
        let both = snippet_with_detail(&terms, [Some("tidy the folder"), None, None], Some(&listing)).unwrap();
        assert!(both.starts_with("[tidy] the folder … ") && both.contains("[kubectl] rollout [restart]"), "{both}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A 4096-bit key's 50 lines as base64 writes them, `+` and `/` in
    /// each, so every line is many words: hundreds in all, far more than a
    /// snippet's [`SNIPPET_TOKENS`]. Each line starts apart (`K07q`).
    fn long_key() -> (String, Vec<String>) {
        let lines: Vec<String> = (0..50).map(|n| format!("K{n:02}q{}", "Ab+Cd/Ef9".repeat(8))[..64].to_owned()).collect();
        let key = format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----", lines.join("\n"));
        assert!(tokens(&key).count() > 400, "{}", tokens(&key).count());
        (key, lines)
    }

    fn no_key_line(snippet: &str, lines: &[String]) {
        assert!(!lines.iter().any(|line| snippet.contains(&line[..4])) && !snippet.contains("Cd/Ef") && !snippet.contains("Ab+Cd"), "a line of the key: {snippet}");
    }

    /// No bracket inside another (`[redacted [private] [key]]`), and none
    /// left open or closed alone.
    fn balanced(snippet: &str) {
        let mut depth = 0i32;
        for c in snippet.chars() {
            depth += match c {
                '[' => 1,
                ']' => -1,
                _ => 0,
            };
            assert!((0..=1).contains(&depth), "{snippet}");
        }
        assert_eq!(depth, 0, "{snippet}");
    }

    /// A key longer than a snippet, the word looked for after it: its
    /// secrets go before the window is cut, so the window never opens
    /// partway through the key with no header left to tell it is one.
    #[test]
    fn a_key_longer_than_a_snippet_is_redacted_before_the_window_is_cut() {
        use pill_record::redact::PRIVATE_KEY;
        let (key, lines) = long_key();
        let terms = query_terms("osprey");
        let said = format!("ferret notes:\n{key}\nthe osprey rotation runs weekly");
        for at in 0..3 {
            let mut parts = [None, None, None];
            parts[at] = Some(said.as_str());
            let snippet = snippet_with_detail(&terms, parts, None).unwrap();
            no_key_line(&snippet, &lines);
            assert!(snippet.contains(PRIVATE_KEY) && snippet.contains("[osprey]"), "{snippet}");
            balanced(&snippet);
        }

        // Where only what its tools did says it.
        let detail = format!("cat notes.md\n{key}\nthe osprey rotation runs weekly");
        let snippet = snippet_with_detail(&terms, [Some("tidy the folder"), None, Some("Cleanup")], Some(&detail)).unwrap();
        no_key_line(&snippet, &lines);
        assert!(snippet.contains(PRIVATE_KEY) && snippet.contains("[osprey]"), "{snippet}");
        // Its second place, after what was said.
        let terms = query_terms("tidy osprey rotation");
        let snippet = snippet_with_detail(&terms, [Some("tidy the folder"), None, None], Some(&detail)).unwrap();
        no_key_line(&snippet, &lines);
        assert!(snippet.starts_with("[tidy] the folder … ") && snippet.contains(PRIVATE_KEY) && snippet.contains("[osprey] [rotation]"), "{snippet}");
        balanced(&snippet);
    }

    /// A redaction's mark is one unit of a snippet: never a word of it
    /// found or marked, never cut, its brackets whole where it starts or
    /// ends a window.
    #[test]
    fn a_redactions_mark_is_kept_whole_and_never_found() {
        use pill_record::redact::{PRIVATE_KEY, TOKEN, VALUE};
        let marks = format!("{PRIVATE_KEY} alpha beta {TOKEN}");
        assert_eq!(snippet_units(&marks).map(|(_, _, unit, mark)| (unit, mark)).collect::<Vec<_>>(), [(PRIVATE_KEY, true), ("alpha", false), ("beta", false), (TOKEN, true)]);
        assert_eq!(snippet_units("[redacted").count(), 1, "no mark, its words");
        let terms = query_terms("private key token redacted");
        assert_eq!(window_text(&marks, &terms, 0, 4), marks);
        assert_eq!(window_text(&marks, &terms, 0, 1), PRIVATE_KEY, "first and last");
        assert_eq!(window_text(&marks, &terms, 1, 3), format!("alpha beta {TOKEN}"), "last");
        assert_eq!(marked_in(&marks, &terms), [false; 4]);
        assert_eq!(best_window_of(&marks, &terms, &[true; 4], SNIPPET_TOKENS, None), (0, 4, false));

        let (key, lines) = long_key();
        let said = format!("{key}\nthe deploy sends sk-ant-api03-AbCd3fGh5jKl7nOp9rSt1vWx as its token, password: hunter22, and the real key sits in the vault");
        for words in ["private key", "token", "redacted", "key", "vault"] {
            let snippet = snippet_with_detail(&query_terms(words), [Some(&said), None, None], None).unwrap();
            no_key_line(&snippet, &lines);
            assert!(!snippet.contains("hunter22") && !snippet.contains("sk-ant"), "{words}: {snippet}");
            assert!(snippet.starts_with(PRIVATE_KEY), "{words}: its first unit whole: {snippet}");
            assert!(snippet.contains(TOKEN) && snippet.contains(&format!("password: {VALUE}")), "{words}: {snippet}");
            balanced(&snippet);
        }
        let snippet = snippet_with_detail(&query_terms("private key"), [Some(&said), None, None], None).unwrap();
        assert!(snippet.contains("real [key] sits"), "{snippet}");
        let snippet = snippet_with_detail(&query_terms("token"), [Some(&said), None, None], None).unwrap();
        assert!(snippet.contains(&format!("{TOKEN} as its [token],")), "{snippet}");

        // The real word, far after a mark, is where the snippet is.
        let filler = (0..120).map(|n| format!("aside{n}")).collect::<Vec<_>>().join(" ");
        let said = format!("{key}\n{filler} the key sits in the vault {filler}");
        let snippet = snippet_with_detail(&query_terms("key"), [Some(&said), None, None], None).unwrap();
        assert!(snippet.starts_with('…') && snippet.contains("the [key] sits") && !snippet.contains(PRIVATE_KEY), "{snippet}");
        balanced(&snippet);
        // Only the mark says it: no place is found, the start is given.
        let snippet = snippet_with_detail(&query_terms("private"), [Some(&format!("{key}\n{filler}")), None, None], None).unwrap();
        assert!(snippet.starts_with(PRIVATE_KEY) && !snippet.contains("[private]"), "{snippet}");
        balanced(&snippet);
    }

    fn tool_said(text: &str, output: &str) -> PastEntry {
        PastEntry { text: Some(text.into()), tool: Some("shell".into()), output: Some(output.into()), ..PastEntry::default() }
    }

    /// How long opening a store may take on a loaded test machine: no
    /// session is read or moved while it opens (asserted apart).
    const OPEN_AT_ONCE: Duration = Duration::from_millis(500);

    /// How many sessions are in the new index, and how many are marked
    /// moved.
    fn moved_so_far(past: &Past) -> (i64, i64) {
        let conn = past.conn();
        let rows: i64 = conn.query_row("SELECT count(*) FROM session_words_v2", [], |r| r.get(0)).unwrap();
        let marked: i64 = conn.query_row("SELECT count(*) FROM session WHERE indexed_v2 = 1", [], |r| r.get(0)).unwrap();
        (rows, marked)
    }

    /// What `past_meta` says of the move.
    fn said_of_move(past: &Past) -> (Option<String>, Option<String>) {
        let conn = past.conn();
        let one = |k: &str| conn.query_row("SELECT v FROM past_meta WHERE k = ?1", [k], |r| r.get::<_, String>(0)).optional().unwrap();
        (one(V2_READY), one(V2_NEEDS_RESET))
    }

    /// Moved, then run by an older hub (it makes the index from before
    /// again, from titles and first messages, writes only there, and leaves
    /// new sessions unmarked), then this one again: the store opens at once,
    /// is read as the older hub left it, and every session is moved again,
    /// the new and the changed ones as they are now.
    #[test]
    fn a_store_an_older_hub_wrote_after_the_move_is_moved_again() {
        let dir = scratch("rollback");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let sessions: Vec<LegacySession> = (0..4).map(|n| LegacySession::new(&format!("s{n}"), &format!("Session {n}"), vec![said(&format!("session {n} about kestrels"))])).collect();
        legacy_store(&path, &node, &sessions);
        let past = Past::open_without_background_migration(&path).unwrap();
        while !past.migrate_v2_batch(10).unwrap().ready {}
        assert_eq!(said_of_move(&past), (Some("2".into()), None));
        drop(past);

        // The older hub: the index from before made again from rows, a new
        // session written there alone, and one session's entries changed.
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!(
                "{WORDS};
                 INSERT INTO session_words (rowid, title, first, body)
                   SELECT n, coalesce(json_extract(row, '$.title'), ''), coalesce(json_extract(row, '$.first'), ''), '' FROM session WHERE removed = 0;"
            ))
            .unwrap();
            let fresh = SessionRow { id: "fresh".into(), version: 1, title: "Fresh".into(), first: "Fresh".into(), changed: 100, ..SessionRow::default() };
            conn.execute(
                "INSERT INTO session (node, source, id, version, row, changed, body, entries_of, body_next) VALUES (?1, 's', 'fresh', 1, ?2, 100, 1, 1, 1)",
                params![node.as_str(), serde_json::to_string(&fresh).unwrap()],
            )
            .unwrap();
            let n = conn.last_insert_rowid();
            conn.execute("INSERT INTO entry (session, seq, entry) VALUES (?1, 0, ?2)", params![n, serde_json::to_string(&said("an osprey came back")).unwrap()]).unwrap();
            conn.execute("INSERT INTO session_words (rowid, title, first, body) VALUES (?1, 'Fresh', 'Fresh', 'an osprey came back')", params![n]).unwrap();
            let changed: i64 = conn.query_row("SELECT n FROM session WHERE id = 's1'", [], |r| r.get(0)).unwrap();
            conn.execute("UPDATE entry SET entry = ?2 WHERE session = ?1 AND seq = 0", params![changed, serde_json::to_string(&said("now about cormorants")).unwrap()]).unwrap();
            conn.execute("UPDATE session SET version = 2, body = 2, entries_of = 2 WHERE n = ?1", params![changed]).unwrap();
            conn.execute("UPDATE session_words SET body = 'now about cormorants' WHERE rowid = ?1", params![changed]).unwrap();
        }

        let began = std::time::Instant::now();
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(began.elapsed() < OPEN_AT_ONCE, "opened in {:?}", began.elapsed());
        assert!(!past.v2_ready(), "an older hub wrote since: moved again");
        assert_eq!(said_of_move(&past), (None, Some("1".into())), "marked to move again, nothing reset while it opened");
        let ids = |words: &str| {
            let mut found: Vec<String> = past.find(words, None, None, 20).unwrap().into_iter().map(|held| held.row.id).collect();
            found.sort();
            found
        };
        assert_eq!(ids("osprey"), ["fresh"], "read as the older hub left it");
        let first = past.migrate_v2_batch(2).unwrap();
        assert_eq!((first.migrated, first.remaining, first.ready), (2, 3, false), "every session to move again");
        assert_eq!(said_of_move(&past), (None, None));
        while !past.migrate_v2_batch(2).unwrap().ready {}
        assert_eq!(said_of_move(&past), (Some("2".into()), None));
        assert_eq!(ids("osprey"), ["fresh"], "the new session");
        assert_eq!(ids("cormorants"), ["s1"], "the changed one as it is now");
        assert!(ids("about kestrels").iter().all(|id| id != "s1"), "never as it was");
        assert_eq!(ids("kestrels").len(), 3);
        drop(past);
        let past = Past::open(&path).unwrap();
        assert!(past.v2_ready() && !has_table(&past.conn(), "session_words").unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `PRAGMA integrity_check` of the store, as one line.
    fn integrity(past: &Past) -> String {
        past.conn().query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap()
    }

    /// Which of the index from before's tables are there: whole
    /// (`session_words`), detaching ([`RETIRED`]), detached ([`DRAIN`]).
    fn legacy_tables(past: &Past) -> (bool, bool, bool) {
        let conn = past.conn();
        (has_table(&conn, "session_words").unwrap(), has_table(&conn, RETIRED).unwrap(), has_drain(&conn).unwrap())
    }

    /// Whether `session_unmigrated_v2` is there.
    fn unmigrated_index(past: &Past) -> bool {
        past.conn().prepare("SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'session_unmigrated_v2'").unwrap().exists([]).unwrap()
    }

    /// A legacy store of `count` sessions about plovers, moved until every
    /// session is in the new index (the last batch run, nothing dropped by
    /// a step after).
    fn moved_to_one(dir: &Path, count: usize) -> (std::path::PathBuf, NodeId, Arc<Past>) {
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let sessions: Vec<LegacySession> =
            (0..count).map(|n| LegacySession::new(&format!("s{n}"), &format!("Session {n}"), vec![said(&format!("session {n} about plovers and {}", "dunes ".repeat(50)))])).collect();
        legacy_store(&path, &node, &sessions);
        let past = Past::open_without_background_migration(&path).unwrap();
        while !past.v2_ready() {
            past.migrate_v2_batch(64).unwrap();
        }
        (path, node, past)
    }

    /// Stopped after the move with the index from before whole (as a hub
    /// before this one could leave it): the store opens at once without
    /// dropping it (on a large store a drop holds the writer for minutes),
    /// searches read the new index, and the background move detaches it,
    /// empties it and drops it.
    #[test]
    fn a_drop_left_undone_is_finished_in_the_background_never_while_the_store_opens() {
        let dir = scratch("drop-left");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        legacy_store(&path, &node, &[LegacySession::new("a", "A", vec![said("a heron")])]);
        let past = Past::open_without_background_migration(&path).unwrap();
        while !past.migrate_v2_batch(10).unwrap().ready {}
        drop(past);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!("{WORDS}; INSERT INTO session_words (rowid, title, first, body) VALUES (1, 'A', 'A', 'a heron'); UPDATE past_meta SET v = '1' WHERE k = 'v2_ready';")).unwrap();
        }
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(past.v2_ready() && past.legacy_left());
        assert_eq!(legacy_tables(&past), (true, false, false), "never dropped while it opens");
        assert_eq!(said_of_move(&past), (Some("1".into()), None), "nothing moved again: no session was left unmoved");
        assert_eq!(past.find("heron", None, None, 5).unwrap().len(), 1);
        drop(past);
        let past = Past::open(&path).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while past.legacy_left() {
            assert!(std::time::Instant::now() < until, "the drop never finished");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(legacy_tables(&past), (false, false, false));
        assert_eq!(said_of_move(&past).0.as_deref(), Some("2"));
        assert_eq!(integrity(&past), "ok");
        assert_eq!(past.find("heron", None, None, 5).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The last batch of the move detaches the index from before at once:
    /// its tables become plain ones, no index is left half emptied, and the
    /// store checks whole at every step; they are emptied a few rows at a
    /// time by the batches after, each held to its budget, and dropped; a
    /// store opened again partway goes on where it was. Searches read the
    /// new index all along, and `session_unmigrated_v2` stays until the
    /// end, so whether a session is still to move is one look-up.
    #[test]
    fn the_index_from_before_is_detached_at_once_and_emptied_in_steps() {
        let dir = scratch("retire");
        let (path, _, past) = moved_to_one(&dir, 60);
        assert!(past.legacy_left());
        assert_eq!(legacy_tables(&past), (false, false, true), "detached by the last batch");
        assert_eq!(said_of_move(&past), (Some("1".into()), None));
        assert!(unmigrated_index(&past), "kept through `'1'`");
        assert_eq!(integrity(&past), "ok", "after the detach");
        let plan: Vec<String> = past.conn().prepare(&format!("EXPLAIN QUERY PLAN {UNMOVED}")).unwrap().query_map([], |r| r.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
        assert!(plan.iter().any(|step| step.contains("session_unmigrated_v2")), "{plan:?}");
        assert!(!past.conn().prepare(UNMOVED).unwrap().exists([]).unwrap());
        let rows = |past: &Past| -> i64 {
            let conn = past.conn();
            if !has_table(&conn, &format!("{DRAIN}_content")).unwrap() {
                return -1;
            }
            conn.query_row(&format!("SELECT count(*) FROM {DRAIN}_content"), [], |r| r.get(0)).unwrap()
        };
        assert_eq!(rows(&past), 60);
        // One statement a step: four of what sessions said at a time.
        let first = past.migrate_v2_within(64, Duration::ZERO).unwrap();
        assert!(!first.ready);
        assert_eq!(rows(&past), 56);
        assert_eq!(integrity(&past), "ok", "partway");
        assert_eq!(past.find("plovers", None, None, 100).unwrap().len(), 60, "searches read the new index meanwhile");
        drop(past);
        // Opened again partway: at once, and on from where it was.
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(past.v2_ready() && past.legacy_left());
        assert_eq!(rows(&past), 56);
        assert_eq!(integrity(&past), "ok", "opened again partway");
        let mut steps = 0;
        while !past.migrate_v2_within(64, Duration::ZERO).unwrap().ready {
            steps += 1;
            assert!(steps < 100);
        }
        assert!(steps >= 14, "in steps: {steps}");
        assert!(!past.legacy_left());
        assert_eq!(legacy_tables(&past), (false, false, false));
        assert!(!unmigrated_index(&past), "dropped with the rest");
        assert_eq!(said_of_move(&past), (Some("2".into()), None));
        assert_eq!(integrity(&past), "ok", "at the end");
        assert_eq!(past.find("plovers", None, None, 100).unwrap().len(), 60);
        assert_eq!(past.migrate_v2_batch(64).unwrap(), MigrateV2Progress { migrated: 0, remaining: 0, ready: true });
        drop(past);
        let past = Past::open(&path).unwrap();
        assert!(past.v2_ready() && !past.legacy_left());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Detached, partway through emptying, then an older hub made the index
    /// from before again and wrote a session there alone: the store opens
    /// at once, reads as the older hub left it, and every session is moved
    /// again. The new index from before is kept by that move's last batch
    /// (the tables of the one before are still to empty), and a hub opened
    /// then never takes it for an older hub's: both are emptied, the store
    /// whole all along.
    #[test]
    fn an_older_hub_after_the_detach_has_every_session_moved_again() {
        let dir = scratch("rollback-left");
        let (path, node, past) = moved_to_one(&dir, 3);
        past.migrate_v2_within(64, Duration::ZERO).unwrap();
        assert!(legacy_tables(&past).2);
        drop(past);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&format!(
                "{WORDS};
                 INSERT INTO session_words (rowid, title, first, body)
                   SELECT n, coalesce(json_extract(row, '$.title'), ''), coalesce(json_extract(row, '$.first'), ''), '' FROM session WHERE removed = 0;"
            ))
            .unwrap();
            let fresh = SessionRow { id: "fresh".into(), version: 1, title: "Fresh".into(), first: "Fresh".into(), changed: 100, ..SessionRow::default() };
            conn.execute(
                "INSERT INTO session (node, source, id, version, row, changed, body, entries_of, body_next) VALUES (?1, 's', 'fresh', 1, ?2, 100, 1, 1, 1)",
                params![node.as_str(), serde_json::to_string(&fresh).unwrap()],
            )
            .unwrap();
            let n = conn.last_insert_rowid();
            conn.execute("INSERT INTO entry (session, seq, entry) VALUES (?1, 0, ?2)", params![n, serde_json::to_string(&said("a stilt came by")).unwrap()]).unwrap();
            conn.execute("INSERT INTO session_words (rowid, title, first, body) VALUES (?1, 'Fresh', 'Fresh', 'a stilt came by')", params![n]).unwrap();
        }
        let began = std::time::Instant::now();
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(began.elapsed() < OPEN_AT_ONCE, "opened in {:?}", began.elapsed());
        assert!(!past.v2_ready() && !past.legacy_left(), "moved again");
        assert_eq!(said_of_move(&past), (None, Some("1".into())));
        assert_eq!(past.find("stilt", None, None, 5).unwrap().len(), 1, "read as the older hub left it");
        while !past.v2_ready() {
            past.migrate_v2_batch(2).unwrap();
        }
        assert_eq!(legacy_tables(&past), (true, false, true), "kept whole while the tables of the one before empty");
        assert_eq!(integrity(&past), "ok");
        drop(past);
        // Opened again now: this hub's own, never moved again.
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(past.v2_ready() && past.legacy_left(), "{:?}", said_of_move(&past));
        while !past.migrate_v2_within(64, Duration::ZERO).unwrap().ready {
            assert_eq!(integrity(&past), "ok");
        }
        assert_eq!(said_of_move(&past), (Some("2".into()), None));
        assert_eq!(legacy_tables(&past), (false, false, false));
        assert_eq!(integrity(&past), "ok");
        assert_eq!(past.find("stilt", None, None, 5).unwrap().len(), 1);
        assert_eq!(past.find("plovers", None, None, 5).unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An older hub let go of the index from before (`'2'`) while its
    /// detached tables were still to empty: the store opens at once and
    /// the background move empties them.
    #[test]
    fn detached_tables_left_at_two_are_emptied_after() {
        let dir = scratch("drain-at-two");
        let (path, _, past) = moved_to_one(&dir, 5);
        drop(past);
        Connection::open(&path).unwrap().execute_batch("UPDATE past_meta SET v = '2' WHERE k = 'v2_ready'; DROP INDEX session_unmigrated_v2;").unwrap();
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(past.v2_ready() && past.legacy_left());
        assert_eq!(integrity(&past), "ok");
        drop(past);
        let past = Past::open(&path).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while past.legacy_left() {
            assert!(std::time::Instant::now() < until, "never emptied");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(legacy_tables(&past), (false, false, false));
        assert_eq!(said_of_move(&past), (Some("2".into()), None));
        assert_eq!(integrity(&past), "ok");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A store that refuses writes to an index's own tables: the index from
    /// before cannot be detached, so it is dropped whole once every session
    /// is moved, and searches read the new one all along.
    #[test]
    fn a_store_that_refuses_writes_to_an_indexs_tables_drops_it_whole() {
        let dir = scratch("defensive");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let sessions: Vec<LegacySession> = (0..4).map(|n| LegacySession::new(&format!("s{n}"), &format!("Session {n}"), vec![said(&format!("session {n} about avocets"))])).collect();
        legacy_store(&path, &node, &sessions);
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(past.conn().set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true).unwrap());
        while !past.v2_ready() {
            past.migrate_v2_batch(64).unwrap();
        }
        assert_eq!(legacy_tables(&past), (true, false, false), "not detached");
        assert!(past.migrate_v2_batch(64).unwrap().ready);
        assert_eq!(legacy_tables(&past), (false, false, false));
        assert_eq!(said_of_move(&past), (Some("2".into()), None));
        assert_eq!(integrity(&past), "ok");
        assert_eq!(past.find("avocets", None, None, 10).unwrap().len(), 4);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A batch holds the writer for its budget, one session at least, and
    /// a session of megabytes of tools' output is read only so far.
    #[test]
    fn a_batch_keeps_to_its_budget_and_a_huge_session_is_read_only_so_far() {
        let dir = scratch("budget");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let heavy = |n: usize| {
            let mut entries = vec![said(&format!("heavy {n} starts here"))];
            entries.extend((0..12).map(|_| tool_said("", &"x".repeat(512 << 10))));
            entries.push(said("a word only at the very end"));
            LegacySession::new(&format!("h{n}"), &format!("Heavy {n}"), entries)
        };
        legacy_store(&path, &node, &(0..6).map(heavy).collect::<Vec<_>>());
        let past = Past::open_without_background_migration(&path).unwrap();
        let began = std::time::Instant::now();
        let first = past.migrate_v2_batch(64).unwrap();
        assert!(first.migrated >= 1, "{first:?}");
        assert!(began.elapsed() < MIGRATE_BUDGET * 20, "{:?}", began.elapsed());
        while !past.migrate_v2_batch(64).unwrap().ready {}
        assert_eq!(past.find("heavy starts", None, None, 10).unwrap().len(), 6);
        assert!(past.find("end", None, None, 10).unwrap().is_empty(), "past {} bytes of entries nothing more is read", BODY_INDEXED);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A store from before: it opens at once and is read as it was while
    /// its sessions move a batch at a time, newest first, new ones and
    /// changed ones found all along; then the index from before is gone,
    /// searches and word counts read the new one, and harness scaffolding
    /// and the tails of tools' output are found no more.
    #[test]
    fn a_store_from_before_opens_at_once_and_moves_to_the_new_index_in_batches() {
        let dir = scratch("migrate");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let mut sessions: Vec<LegacySession> = vec![
            LegacySession::new("deploy", "Deploy day", vec![said("We moved the deploy to tuesday <skills>marmalade</skills>"), tool_said("", &format!("zebrafish {} narwhal", "x ".repeat(400)))]),
            LegacySession { body: Some("quokka notes from before <mcp_servers>falafel</mcp_servers>".into()), ..LegacySession::new("header", "Header only", Vec::new()) },
            LegacySession::new("empty", "Nothing said", Vec::new()),
        ];
        for n in 0..7 {
            sessions.push(LegacySession::new(&format!("filler-{n}"), &format!("Filler {n}"), vec![said(&format!("filler {n} talks about lanterns"))]));
        }
        legacy_store(&path, &node, &sessions);

        let began = std::time::Instant::now();
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(began.elapsed() < OPEN_AT_ONCE, "opened in {:?}", began.elapsed());
        assert!(!past.v2_ready());
        assert_eq!(moved_so_far(&past), (0, 0), "nothing moved while it opened");
        let ids = |words: &str| {
            let mut found: Vec<String> = past.find(words, None, None, 20).unwrap().into_iter().map(|held| held.row.id).collect();
            found.sort();
            found
        };
        // Read as it was.
        assert_eq!(ids("marmalade"), ["deploy"]);
        assert_eq!(past.doc_freqs(&["lanterns".to_owned()]).unwrap()["lanterns"], 7);
        // A new session while it moves: found at once.
        past.take(&node, &frame("s", vec![row("fresh", 1, "Birds", "a pelican", 100)], vec![body("fresh", 1, 0, &["a pelican arrived"], true)])).unwrap();
        assert_eq!(ids("pelican"), ["fresh"]);

        let first = past.migrate_v2_batch(4).unwrap();
        assert_eq!(first, MigrateV2Progress { migrated: 4, remaining: 6, ready: false });
        let moved: Vec<String> = past
            .conn()
            .prepare("SELECT id FROM session WHERE indexed_v2 = 1 AND id <> 'fresh' ORDER BY changed DESC")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(moved, ["filler-6", "filler-5", "filler-4", "filler-3"], "newest first");
        assert_eq!(ids("marmalade"), ["deploy"], "still read from the index from before");
        // A session not moved yet changes: what it said stays found, in both.
        past.take(&node, &frame("s", vec![row("deploy", 2, "Deploy moved", "Deploy moved", 200)], Vec::new())).unwrap();
        assert_eq!(ids("tuesday"), ["deploy"]);
        assert_eq!(ids("moved"), ["deploy"]);

        let mut batches = 1;
        let last = loop {
            let progress = past.migrate_v2_batch(4).unwrap();
            batches += 1;
            if progress.ready {
                break progress;
            }
            assert!(batches < 10, "{progress:?}");
        };
        // Three batches move them, one more drops the index from before.
        assert_eq!((last.remaining, batches), (0, 4));
        assert!(past.v2_ready());
        assert_eq!(past.migrate_v2_batch(4).unwrap(), MigrateV2Progress { migrated: 0, remaining: 0, ready: true });
        {
            let conn = past.conn();
            assert!(!has_table(&conn, "session_words").unwrap(), "the index from before is gone");
            let said: String = conn.query_row("SELECT v FROM past_meta WHERE k = 'v2_ready'", [], |r| r.get(0)).unwrap();
            assert_eq!(said, "2", "moved, and the index from before dropped");
            let left: i64 = conn.query_row("SELECT count(*) FROM session WHERE removed = 0 AND indexed_v2 = 0", [], |r| r.get(0)).unwrap();
            assert_eq!(left, 0, "the session with nothing said is moved too");
        }
        // The reader counts words in the new index, with no error.
        assert_eq!(past.doc_freqs(&["lanterns".to_owned(), "tuesday".to_owned()]).unwrap()["lanterns"], 7);
        assert_eq!(ids("tuesday"), ["deploy"], "what it said before its new entries are in");
        assert_eq!(ids("pelican"), ["fresh"]);
        assert_eq!(ids("quokka"), ["header"], "no entries: what the index from before said");
        assert!(ids("marmalade").is_empty() && ids("falafel").is_empty(), "scaffolding left out");
        assert_eq!(ids("zebrafish"), ["deploy"], "the head of a tool's output");
        assert!(ids("narwhal").is_empty(), "never its tail");
        assert_eq!(ids("lanterns").len(), 7);
        // Written after: only to the new index.
        past.take(&node, &frame("s", vec![row("late", 1, "Late", "an otter", 300)], vec![body("late", 1, 0, &["an otter swims"], true)])).unwrap();
        assert_eq!(ids("otter"), ["late"]);
        past.forget(&node, "s").unwrap();
        assert!(ids("otter").is_empty());
        drop(past);
        // Opened again: moved already.
        let past = Past::open(&path).unwrap();
        assert!(past.v2_ready());
        assert!(past.find("pelican", None, None, 10).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Opened as the hub opens it, a store from before moves by itself, and
    /// a store let go stops its move: nothing keeps it alive.
    #[test]
    fn the_background_move_finishes_by_itself_and_stops_when_the_store_is_let_go() {
        let dir = scratch("background");
        let node: NodeId = IdGen::new().id(1);
        let sessions: Vec<LegacySession> =
            (0..2_000).map(|n| LegacySession::new(&format!("s{n}"), &format!("Session {n}"), vec![said(&format!("session {n} about herons")), tool_said("", "ls -la")])).collect();
        let path = dir.join("let-go.db");
        legacy_store(&path, &node, &sessions);
        let began = std::time::Instant::now();
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(began.elapsed() < OPEN_AT_ONCE, "opened in {:?}: nothing moved before it opens", began.elapsed());
        assert_eq!(moved_so_far(&past), (0, 0));
        drop(past);
        let past = Past::open(&path).unwrap();
        let weak = Arc::downgrade(&past);
        drop(past);
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while weak.upgrade().is_some() {
            assert!(std::time::Instant::now() < until, "the move keeps the store alive");
            std::thread::sleep(Duration::from_millis(10));
        }

        let path = dir.join("finishes.db");
        legacy_store(&path, &node, &sessions[..300]);
        let past = Past::open(&path).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(30);
        while !past.v2_ready() {
            assert!(std::time::Instant::now() < until, "the move never finished");
            // Searches answer all along.
            assert!(!past.find("herons", None, None, 5).unwrap().is_empty());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(past.scored("herons", None, None).unwrap().len(), 300);
        assert_eq!(past.doc_freqs(&["herons".to_owned()]).unwrap()["herons"], 300);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn clause(word: &str) -> MatchClause {
        match_clauses(word).remove(0)
    }

    /// A search whose every word few sessions hold is relaxed: its rarest
    /// word with any of the next three, then without it, rarest first;
    /// words that only say when and words none holds left out, a word in
    /// most sessions never an alternative beside a rarer one, three
    /// searches at most.
    #[test]
    fn a_relaxed_search_anchors_on_the_rarest_words_and_leaves_calendar_words_out() {
        let counted = |pairs: &[(&str, u64)]| pairs.iter().map(|(w, df)| (clause(w), *df)).collect::<Vec<_>>();
        let temporal = crate::calendar::temporal_words("brass latch heron gate february 2026");
        let queries = relaxed_queries(counted(&[("heron", 40), ("february", 2), ("brass", 3), ("2026", 1), ("latch", 3), ("gate", 900), ("fixed", 0)]), &temporal);
        let texts: Vec<&str> = queries.iter().map(|q| q.matching.as_str()).collect();
        assert_eq!(
            texts,
            [
                "\"brass\"* AND (\"latch\"* OR \"heron\"* OR (\"gate\" OR \"gates\" OR \"gated\" OR \"gating\"))",
                "\"latch\"* AND (\"heron\"* OR (\"gate\" OR \"gates\" OR \"gated\" OR \"gating\"))",
                "\"heron\"* AND ((\"gate\" OR \"gates\" OR \"gated\" OR \"gating\"))",
            ]
        );
        assert!(queries[0].always && queries[1].always, "the rarest word is rare: searched without it whatever was found");
        // Common words: the second search only while few were found; a word
        // in most sessions never an alternative beside a rarer one.
        let queries = relaxed_queries(counted(&[("orchard", 900), ("kiwi", 1_200), ("supplier", 70_000), ("crates", 80_000)]), &temporal);
        assert_eq!(queries.len(), 2);
        assert_eq!(queries[0].matching, "\"orchard\"* AND ((\"kiwi\" OR \"kiwis\" OR \"kiwied\" OR \"kiwiing\"))");
        assert!(queries[0].always && !queries[1].always);
        // Only one word besides those that say when: they are kept.
        let queries = relaxed_queries(counted(&[("heron", 40), ("february", 2), ("2026", 9)]), &temporal);
        assert_eq!(queries[0].matching, "\"february\"* AND (\"2026\" OR \"heron\"*)");
        // One word some session holds: nothing to relax.
        assert!(relaxed_queries(counted(&[("heron", 40), ("zzz", 0), ("yyy", 0)]), &temporal).is_empty());
    }

    /// Relaxed matches rank after every match of all the words, in their
    /// own order, each once.
    #[test]
    fn relaxed_matches_rank_after_every_strict_one() {
        let hit = |n: i64, relevance: f64| Scored { n, relevance, changed: n };
        let merged = merged_relaxed(vec![hit(1, -3.0), hit(2, -1.0)], vec![hit(2, -9.0), hit(3, -8.0), hit(4, -2.0)]);
        let mut order = merged.clone();
        order.sort_by(by_relevance);
        assert_eq!(order.iter().map(|h| h.n).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(merged.iter().filter(|h| h.n == 2).count(), 1);
        assert_eq!(merged_relaxed(Vec::new(), vec![hit(5, -2.0)]), vec![hit(5, -2.0)]);
    }

    /// A question asked in other words than were said finds the sessions
    /// on it; a search of one or two words, or one that finds enough with
    /// every word, is never relaxed.
    #[test]
    fn a_question_few_sessions_hold_every_word_of_finds_those_with_its_rarest() {
        let dir = scratch("relaxed");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let mut rows = vec![row("latch", 1, "Heron gate", "the heron gate latch was replaced with brass", 100), row("inspect", 1, "Gate inspection", "heron gate inspection notes", 200)];
        rows.extend((0..8).map(|n| row(&format!("filler-{n}"), 1, "Garden", &format!("filler {n} about tomatoes and the shed"), 10 + n)));
        past.take(&node, &SessionsFrame { source: "s".into(), rows, bodies: None }).unwrap();
        let ids = |words: &str| {
            let mut found: Vec<String> = past.find(words, None, None, 20).unwrap().into_iter().map(|held| held.row.id).collect();
            found.sort();
            found
        };
        let question = "which brass latch fixed the heron gate in February 2026";
        assert_eq!(ids(question), ["inspect", "latch"]);
        let found = past.find(question, None, None, 20).unwrap();
        assert_eq!(found[0].row.id, "latch", "the one with the rarest words first");
        assert!(found[0].snippet.as_deref().is_some_and(|s| s.contains("[brass]")), "{:?}", found[0].snippet);
        // Two words: every one, as before.
        assert!(ids("brass shed").is_empty());
        // Enough with every word: nothing relaxed.
        assert_eq!(ids("filler tomatoes shed").len(), 8);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What Memory reads of a session whole is no more than was kept of
    /// it when it was indexed, however long the session.
    #[test]
    fn what_a_session_said_is_read_no_longer_than_it_was_kept() {
        let dir = scratch("said-bound");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let long = "the heron gate latch was replaced. ".repeat(2 * SAID_INDEXED / 35 + 1);
        let texts = [long.as_str(), long.as_str()];
        past.take(&node, &frame("s", vec![row("long", 1, "Heron gate", "the heron gate", 10)], vec![body("long", 1, 0, &texts, true)])).unwrap();
        let (title, said) = past.said_text(&node, "s", "long").unwrap().expect("read");
        assert_eq!(title, "Heron gate");
        assert!(said.len() <= SAID_INDEXED && said.len() > SAID_INDEXED / 2, "{}", said.len());
        let kept: i64 = past.conn().query_row("SELECT max(length(CAST(said AS BLOB))) FROM session_words_v2", [], |r| r.get(0)).unwrap();
        assert!(kept as usize <= SAID_INDEXED, "{kept}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_threads_origin_names_the_session_it_goes_on_from() {
        let node: NodeId = IdGen::new().id(1);
        let from = origin_of(&node, "~/a folder: with a colon", "0199-ab");
        assert_eq!(continued_from(&from), Some((node, "~/a folder: with a colon".into(), "0199-ab".into())));
        assert_eq!(continued_from("a member"), None);
    }

    /// A node's hello reads its sessions by an index of its own for each
    /// query: asking for the bodies again, the versions held whole and the
    /// sessions to try again each seek to the node's sessions in question
    /// in their partial index, never scan them all nor sort what they read.
    #[test]
    fn a_hello_reads_the_nodes_sessions_by_an_index() {
        let dir = scratch("hello-index");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let conn = past.conn();
        let indexes: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'session' AND name LIKE 'session_node_%' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(indexes, ["session_node_pending", "session_node_retry", "session_node_unbodied"]);
        for (query, index) in [(ASK_BODIES_AGAIN, "session_node_unbodied"), (VERSIONS, "session_node_pending"), (RETRIES, "session_node_retry")] {
            let plan: Vec<String> =
                conn.prepare(&format!("EXPLAIN QUERY PLAN {query}")).unwrap().query_map(["nod_test"], |r| r.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap();
            assert!(plan.iter().any(|step| step.starts_with(&format!("SEARCH session USING INDEX {index} "))), "{index}: {plan:?}");
            assert!(!plan.iter().any(|step| step.starts_with("SCAN session")), "{index}: {plan:?}");
            assert!(!plan.iter().any(|step| step.contains("TEMP B-TREE")), "{index}: {plan:?}");
        }
        drop(conn);
        // Opened again: made already, nothing changes.
        drop(past);
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        assert_eq!(past.conn().query_row("SELECT count(*) FROM sqlite_master WHERE name LIKE 'session_node_%'", [], |r| r.get::<_, i64>(0)).unwrap(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node that said on a hello that it sends entries is asked for its
    /// sessions sent alone once; on every hello after, nothing is written
    /// and the writer's lock is not taken.
    #[test]
    fn a_repeat_hello_that_sends_bodies_writes_nothing() {
        let dir = scratch("hello-once");
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let alone = |rows: Vec<SessionRow>| SessionsFrame { source: "~/.claude/projects".into(), rows, bodies: None };
        past.take(&node, &alone(vec![row("a", 1, "A", "a", 10), row("b", 1, "B", "b", 20)])).unwrap();
        assert_eq!(past.sends_bodies(&node).unwrap(), 2, "asked for again, whole");
        past.take(&node, &alone(vec![row("c", 1, "C", "c", 30)])).unwrap();
        // Held, the writer's lock is not waited on: a hello after the first
        // never takes it.
        let held = past.conn();
        let (said, heard) = std::sync::mpsc::channel();
        let (again, on) = (past.clone(), node.clone());
        std::thread::spawn(move || {
            let _ = said.send(again.sends_bodies(&on));
        });
        let answered = heard.recv_timeout(Duration::from_secs(2)).expect("a repeat hello waited for the writer's lock");
        assert_eq!(answered.unwrap(), 0);
        drop(held);
        let alone_still: i64 = past.conn().query_row("SELECT count(*) FROM session WHERE node = ?1 AND body = ?2", params![node.as_str(), NO_BODY], |r| r.get(0)).unwrap();
        assert_eq!(alone_still, 1, "nothing written by the repeat");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A synthetic login as someone pastes it to open a session, and its
    /// password.
    const PASTED: &str = "Proxmox https://192.0.2.10:8006 user: root@pam pass: Kestrel77 heron rack";
    const PASTED_PASSWORD: &str = "Kestrel77";

    /// Everything the store holds of its sessions but their entries (which
    /// stay as they were said).
    fn kept(past: &Past) -> String {
        let conn = past.conn();
        let mut out = String::new();
        let mut queries = vec!["SELECT row FROM session", "SELECT title || ' ' || first || ' ' || said || ' ' || detail FROM session_words_v2"];
        if has_table(&conn, "session_words").unwrap() {
            queries.push("SELECT title || ' ' || first || ' ' || body FROM session_words");
        }
        for query in queries {
            for text in conn.prepare(query).unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap() {
                out.push_str(&text.unwrap());
                out.push('\n');
            }
        }
        out
    }

    /// The store as an older hub left it: `text` as the title, the first
    /// message and the words of every session, and none said redacted.
    fn as_an_older_hub_kept(past: &Past, text: &str) {
        let conn = past.conn();
        conn.execute("UPDATE session SET row = json_set(row, '$.title', ?1, '$.first', ?1, '$.later', 'kept'), redacted_of = NULL", [text]).unwrap();
        conn.execute("UPDATE session_words_v2 SET title = ?1, first = ?1, said = ?1, detail = ?1", [text]).unwrap();
        conn.execute("DELETE FROM past_meta WHERE k = ?1", [REDACT_RULES]).unwrap();
        conn.execute_batch("DROP INDEX IF EXISTS session_unredacted_v2;").unwrap();
    }

    fn found(past: &Past, words: &str) -> usize {
        past.find(words, None, None, 10).unwrap().len()
    }

    #[test]
    fn a_password_in_a_title_or_first_message_is_never_kept_or_found() {
        let dir = scratch("redact-take");
        let past = Past::open_without_background_migration(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        let tool = PastEntry { tool: Some("Bash".into()), input: Some(format!("sshpass -p {PASTED_PASSWORD} ssh root@192.0.2.10")), ..PastEntry::default() };
        let mut whole = body("a", 1, 0, &[PASTED], true);
        whole.entries.push(tool);
        past.take(&node, &frame("s", vec![row("a", 1, PASTED, PASTED, 10)], vec![whole])).unwrap();
        assert!(!kept(&past).contains(PASTED_PASSWORD), "{}", kept(&past));
        assert_eq!(found(&past, PASTED_PASSWORD), 0, "not found by its password");
        assert_eq!((found(&past, "heron rack"), found(&past, "192.0.2.10"), found(&past, "sshpass")), (1, 1, 1), "found by the rest");
        let held = past.row(&node, "s", "a").unwrap();
        assert_eq!(held.row.title, PASTED.replace(PASTED_PASSWORD, "[redacted]"));
        assert_eq!(held.row.first, held.row.title);
        // The session itself is as it was.
        assert_eq!(texts(&past.kept_page(&node, "s", "a", 0, None).unwrap())[0], PASTED);
        // A newer version, its entries not in yet: what the last one said is
        // kept, and still says none.
        past.take(&node, &frame("s", vec![row("a", 2, "Heron rack", PASTED, 20)], Vec::new())).unwrap();
        assert!(!kept(&past).contains(PASTED_PASSWORD));
        assert_eq!((found(&past, PASTED_PASSWORD), found(&past, "sshpass")), (0, 1));
        // A node that sends no entries.
        past.take(&node, &SessionsFrame { source: "t".into(), rows: vec![row("b", 1, PASTED, PASTED, 30)], bodies: None }).unwrap();
        assert!(!kept(&past).contains(PASTED_PASSWORD));
        // Nothing of these is left for the background.
        while !past.redact_batch(64).unwrap() {}
        assert_eq!(unredacted(&past), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_password_past_what_is_indexed_of_a_first_message_is_never_cut_in_half() {
        for at in FIRST_INDEXED - 40..FIRST_INDEXED + 4 {
            let first = format!("{} password: Kestrel77-Heron-4417", "a".repeat(at - 20));
            assert!(!first_indexed(&first).contains("Kes"), "{at}");
        }
    }

    #[test]
    fn passwords_kept_before_are_redacted_once_in_batches() {
        let dir = scratch("redact-before");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let past = Past::open_without_background_migration(&path).unwrap();
        let rows: Vec<SessionRow> = (0..5).map(|n| row(&format!("s{n}"), 1, "t", "f", n)).collect();
        let bodies = (0..5).map(|n| body(&format!("s{n}"), 1, 0, &[PASTED], true)).collect();
        past.take(&node, &frame("s", rows, bodies)).unwrap();
        as_an_older_hub_kept(&past, PASTED);
        drop(past);

        let past = Past::open_without_background_migration(&path).unwrap();
        assert_eq!(found(&past, PASTED_PASSWORD), 5, "not redacted while it opens");
        for held in past.find("", None, None, 10).unwrap() {
            assert!(!held.row.title.contains(PASTED_PASSWORD) && !held.row.first.contains(PASTED_PASSWORD), "never shown meanwhile");
        }
        assert!(!past.said_text(&node, "s", "s0").unwrap().unwrap().0.contains(PASTED_PASSWORD));
        assert!(!past.redact_batch(2).unwrap());
        assert_eq!(found(&past, PASTED_PASSWORD), 3, "the first two");
        let shown = past.row(&node, "s", "s4").unwrap().row;
        assert_eq!(shown.title, PASTED.replace(PASTED_PASSWORD, "[redacted]"));
        // Let go partway: goes on where it was.
        drop(past);
        let past = Past::open_without_background_migration(&path).unwrap();
        while !past.redact_batch(2).unwrap() {}
        assert!(!kept(&past).contains(PASTED_PASSWORD), "{}", kept(&past));
        assert_eq!((found(&past, PASTED_PASSWORD), found(&past, "heron rack")), (0, 5));
        let later: i64 = past.conn().query_row("SELECT count(*) FROM session WHERE json_extract(row, '$.later') = 'kept'", [], |r| r.get(0)).unwrap();
        assert_eq!(later, 5, "the rest of a row stays");
        assert_eq!(past.versions(&node), vec![SourceHave { source: "s".into(), version: 1 }], "no session is asked for again");
        // Done: again, nothing is written, nor after another start.
        let writes = |past: &Past| past.conn().total_changes();
        let before = writes(&past);
        assert!(past.redact_batch(64).unwrap());
        assert_eq!(writes(&past), before);
        drop(past);
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(!past.unredacted.load(Ordering::Acquire));
        // An older hub writes a session's next version: that one is done again.
        let raw = serde_json::to_string(&row("s1", 2, PASTED, PASTED, 50)).unwrap();
        past.conn().execute("UPDATE session SET version = 2, row = ?1 WHERE id = 's1'", [raw]).unwrap();
        drop(past);
        let past = Past::open(&path).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while past.unredacted.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < until, "never redacted in the background");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!kept(&past).contains(PASTED_PASSWORD));
        assert_eq!(integrity(&past), "ok");
        drop(past);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A store redacted whole by the rules before these, as they left it: they
    /// took what closes a label for its value and kept the password after it.
    /// Looked at again, once.
    #[test]
    fn passwords_the_rules_before_left_are_redacted_once_they_change() {
        const LEFT: &[&str] = &[
            "Proxmox heron rack **_Password:[redacted] Kestrel77",
            "Proxmox heron rack _**Password:[redacted] Kestrel77",
            "Proxmox heron rack ___Password:[redacted] Kestrel77",
            "Proxmox heron rack <b>Password:[redacted] Kestrel77",
            "Proxmox heron rack <strong>Password:[redacted] Kestrel77",
            "Proxmox heron rack <b>API_KEY:[redacted] Kestrel77",
            "Proxmox heron rack user/password: [redacted] / Kestrel77",
            // With a user name before the label.
            "Proxmox heron rack <b>User:</b> root <b>Password:[redacted] Kestrel77",
            "Proxmox heron rack <b>User:</b> root, <b>Password:[redacted] Kestrel77",
            "Proxmox heron rack <b>User:</b> root\n<b>Password:[redacted] Kestrel77",
            "Proxmox heron rack Username: root <b>Password:[redacted] Kestrel77",
            // With another password's label before it, or a token's.
            "Proxmox heron rack <b>Login/password:[redacted] root/<b>Password:[redacted] Kestrel77",
            "Proxmox heron rack <b>Password:[redacted] Heron88!,<b>API_KEY:[redacted] Kestrel77",
            "Proxmox heron rack <b>Token:[redacted] Heron88!x9/<b>Password:[redacted] Kestrel77",
            // Left whole by them.
            "Proxmox heron rack [Password]: Kestrel77",
            "Proxmox heron rack ~~Password~~: Kestrel77",
        ];
        let dir = scratch("redact-rules");
        for (n, left) in LEFT.iter().enumerate() {
            let path = dir.join(format!("sessions-{n}.db"));
            let node: NodeId = IdGen::new().id(1);
            let past = Past::open_without_background_migration(&path).unwrap();
            past.take(&node, &frame("s", vec![row("a", 1, "t", "f", 1)], vec![body("a", 1, 0, &["said"], true)])).unwrap();
            while !past.redact_batch(64).unwrap() {}
            as_an_older_hub_kept(&past, left);
            past.conn().execute(&format!("UPDATE session SET redacted_of = {REDACTED}"), []).unwrap();
            past.conn().execute("INSERT INTO past_meta (k, v) VALUES (?1, '1')", [REDACT_RULES]).unwrap();
            drop(past);
            let past = Past::open_without_background_migration(&path).unwrap();
            assert_eq!(found(&past, PASTED_PASSWORD), 1, "the premise: said redacted, by rules that left it: {left}");
            while !past.redact_batch(64).unwrap() {}
            assert!(!kept(&past).contains(PASTED_PASSWORD), "{left}: {}", kept(&past));
            assert_eq!((found(&past, PASTED_PASSWORD), found(&past, "heron rack")), (0, 1), "{left}");
            drop(past);
            let past = Past::open_without_background_migration(&path).unwrap();
            assert!(!past.unredacted.load(Ordering::Acquire), "and only once");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The rules a store is kept by are the redactor's own, whatever they are:
    /// one kept by any others, or by the numbers kept by hand before, is
    /// looked at again, once, and says the rules it is kept by then.
    #[test]
    fn a_store_kept_by_any_other_rules_is_redacted_again() {
        let now = pill_record::redact::rules();
        let dir = scratch("redact-rules-now");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let past = Past::open_without_background_migration(&path).unwrap();
        past.take(&node, &frame("s", vec![row("a", 1, "t", "f", 1)], vec![body("a", 1, 0, &["said"], true)])).unwrap();
        drop(past);
        for kept_by in ["1", "2", "3-0000000000000000", &format!("{now}0")] {
            let past = Past::open_without_background_migration(&path).unwrap();
            while !past.redact_batch(64).unwrap() {}
            // As the rules before version 4 left it.
            as_an_older_hub_kept(&past, "Proxmox heron rack password (rack42, pass: Kestrel77): [redacted]");
            past.conn().execute(&format!("UPDATE session SET redacted_of = {REDACTED}"), []).unwrap();
            past.conn().execute("INSERT INTO past_meta (k, v) VALUES (?1, ?2)", [REDACT_RULES, kept_by]).unwrap();
            drop(past);
            let past = Past::open_without_background_migration(&path).unwrap();
            assert!(past.unredacted.load(Ordering::Acquire), "{kept_by}");
            while !past.redact_batch(64).unwrap() {}
            assert!(!kept(&past).contains(PASTED_PASSWORD), "{kept_by}: {}", kept(&past));
            let says: String = past.conn().query_row("SELECT v FROM past_meta WHERE k = ?1", [REDACT_RULES], |r| r.get(0)).unwrap();
            assert_eq!(says, now, "{kept_by}");
            drop(past);
            let past = Past::open_without_background_migration(&path).unwrap();
            assert!(!past.unredacted.load(Ordering::Acquire), "{kept_by}: and only once");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// How many sessions [`Past::redact_batch`] is still to look at.
    fn unredacted(past: &Past) -> i64 {
        let conn = past.conn();
        conn.execute_batch(UNREDACTED_INDEX).unwrap();
        conn.query_row(&format!("SELECT count(*) FROM session WHERE redacted_of IS NOT ({REDACTED})"), [], |r| r.get(0)).unwrap()
    }

    /// Rolled back before a session's entries came, after they could not be
    /// read, or where its node sent none: the older hub takes them, and
    /// indexes them as they are said, under the very version this one had
    /// redacted. They are redacted once this hub is back.
    #[test]
    fn entries_an_older_hub_indexed_after_a_rollback_are_redacted() {
        let unreadable = SessionBody { id: "a".into(), version: 3, error: Some("unreadable".into()), ..SessionBody::default() };
        let session = || vec![row("a", 3, PASTED, PASTED, 10)];
        for (before, sent) in [
            ("awaited", frame("s", session(), Vec::new())),
            ("partly in", frame("s", session(), vec![body("a", 3, 0, &["said"], false)])),
            ("unreadable", frame("s", session(), vec![unreadable])),
            ("sent alone", SessionsFrame { source: "s".into(), rows: session(), bodies: None }),
        ] {
            let dir = scratch(&format!("redact-rollback-{}", before.replace(' ', "-")));
            let path = dir.join("sessions.db");
            let node: NodeId = IdGen::new().id(1);
            let past = Past::open_without_background_migration(&path).unwrap();
            past.take(&node, &sent).unwrap();
            while !past.redact_batch(64).unwrap() {}
            assert_eq!(unredacted(&past), 0, "{before}: nothing to do meanwhile");
            drop(past);
            {
                // As the hub before this one takes a body.
                let conn = Connection::open(&path).unwrap();
                conn.execute("UPDATE session_words_v2 SET said = ?1", [PASTED]).unwrap();
                conn.execute("UPDATE session SET entries_of = 3, body_next = 1, body = 3, body_error = NULL, body_tries = 0, body_tried_at = NULL, indexed_v2 = 1", []).unwrap();
            }
            let past = Past::open_without_background_migration(&path).unwrap();
            assert_eq!(found(&past, PASTED_PASSWORD), 1, "{before}");
            while !past.redact_batch(64).unwrap() {}
            assert_eq!((found(&past, PASTED_PASSWORD), found(&past, "heron rack")), (0, 1), "{before}");
            assert!(!kept(&past).contains(PASTED_PASSWORD), "{before}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A store a build before this one opened has `session_unredacted` with
    /// another `WHERE`: the store opens all the same, and it is dropped.
    #[test]
    fn a_store_with_the_index_of_a_build_before_opens() {
        let dir = scratch("redact-index");
        let path = dir.join("sessions.db");
        let node: NodeId = IdGen::new().id(1);
        let past = Past::open_without_background_migration(&path).unwrap();
        past.take(&node, &frame("s", vec![row("a", 1, PASTED, PASTED, 10)], vec![body("a", 1, 0, &[PASTED], true)])).unwrap();
        while !past.redact_batch(64).unwrap() {}
        past.conn()
            .execute_batch("DROP INDEX session_unredacted_v2; CREATE INDEX session_unredacted ON session (changed DESC) WHERE redacted_of IS NOT version;")
            .unwrap();
        drop(past);
        let past = Past::open_without_background_migration(&path).unwrap();
        assert!(past.redact_batch(64).unwrap(), "nothing left to do");
        let names: Vec<String> = past
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name LIKE 'session_unredacted%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(names, ["session_unredacted_v2"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// However this hub takes a session, what it redacted as it came is
    /// never looked at again; and one kept raw before stays to be redacted.
    #[test]
    fn a_session_redacted_as_it_came_is_never_looked_at_again() {
        let dir = scratch("redact-stamps");
        let past = Past::open_without_background_migration(&dir.join("sessions.db")).unwrap();
        let node: NodeId = IdGen::new().id(1);
        while !past.redact_batch(64).unwrap() {}
        let alone = |rows: Vec<SessionRow>| SessionsFrame { source: "s".into(), rows, bodies: None };
        // Sent alone, then asked for whole, then in parts.
        past.take(&node, &alone(vec![row("a", 1, PASTED, PASTED, 10)])).unwrap();
        assert_eq!(unredacted(&past), 0, "sent alone");
        assert_eq!(past.sends_bodies(&node).unwrap(), 1);
        assert_eq!(unredacted(&past), 0, "asked for whole");
        past.take(&node, &frame("s", Vec::new(), vec![body("a", 1, 0, &[PASTED], false)])).unwrap();
        assert_eq!(unredacted(&past), 0, "partly in");
        past.take(&node, &frame("s", Vec::new(), vec![body("a", 1, 1, &["more"], true)])).unwrap();
        assert_eq!(unredacted(&past), 0, "all in");
        // Not readable, then read again.
        let bad = SessionBody { id: "b".into(), version: 2, error: Some("unreadable".into()), ..SessionBody::default() };
        past.take(&node, &frame("s", vec![row("b", 2, PASTED, PASTED, 20)], vec![bad])).unwrap();
        assert_eq!(unredacted(&past), 0, "unreadable");
        past.take(&node, &frame("s", Vec::new(), vec![body("b", 2, 0, &[PASTED], true)])).unwrap();
        assert_eq!(unredacted(&past), 0, "read after all");
        // Awaited, then sent by a node that sends no entries; and removed.
        past.take(&node, &frame("s", vec![row("c", 3, PASTED, PASTED, 30)], Vec::new())).unwrap();
        past.take(&node, &alone(vec![row("c", 3, PASTED, PASTED, 30)])).unwrap();
        past.take(&node, &frame("s", vec![SessionRow { id: "a".into(), version: 4, removed: true, ..SessionRow::default() }], Vec::new())).unwrap();
        assert_eq!(unredacted(&past), 0, "sent alone again, and removed");
        assert!(!kept(&past).contains(PASTED_PASSWORD));
        // Kept raw by an older hub: its entries coming redacts them, not its
        // title, so it stays to be looked at.
        past.take(&node, &frame("s", vec![row("d", 5, "t", "f", 40)], Vec::new())).unwrap();
        let raw = serde_json::to_string(&row("d", 5, PASTED, PASTED, 40)).unwrap();
        past.conn().execute("UPDATE session SET row = ?1, redacted_of = NULL WHERE id = 'd'", [raw]).unwrap();
        past.take(&node, &frame("s", Vec::new(), vec![body("d", 5, 0, &["said"], true)])).unwrap();
        assert_eq!(unredacted(&past), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A tool's output, and all that is said, are cut to what is indexed: a
    /// password the cut falls on is redacted first, whole.
    #[test]
    fn a_password_an_entry_is_cut_at_is_never_indexed_in_half() {
        let address = "https://ops:kestrelheron77@pve.example.com";
        for at in DETAIL_FIELD_MOST - 40..DETAIL_FIELD_MOST {
            let output = format!("{} {address} and on", "a".repeat(at));
            let entry = PastEntry { tool: Some("Bash".into()), output: Some(output), ..PastEntry::default() };
            let (mut said, mut detail) = (String::new(), String::new());
            words_of_v2(&entry, &mut said, &mut detail);
            assert!(!detail.contains("kes") && detail.len() <= DETAIL_FIELD_MOST + 5, "{at}: {}", &detail[detail.len() - 60..]);
            let mut said = "b".repeat(SAID_INDEXED - at - 2);
            said_of_v2([Some(&format!("{} {address} and on", "a".repeat(at))), None], &mut said);
            assert!(!said.contains("kes") && said.len() <= SAID_INDEXED, "{at}");
        }
    }

    /// A store still on the index from before: redacted there, and in the
    /// new one as its sessions move, in either order.
    #[test]
    fn passwords_in_the_index_from_before_are_redacted_there_and_as_they_move() {
        for redact_first in [true, false] {
            let dir = scratch(&format!("redact-legacy-{redact_first}"));
            let path = dir.join("sessions.db");
            let node: NodeId = IdGen::new().id(1);
            let from_body = LegacySession { body: Some(PASTED.into()), ..LegacySession::new("b", PASTED, Vec::new()) };
            legacy_store(&path, &node, &[LegacySession::new("a", PASTED, vec![said(PASTED)]), from_body]);
            let past = Past::open_without_background_migration(&path).unwrap();
            assert_eq!(found(&past, PASTED_PASSWORD), 2);
            if redact_first {
                while !past.redact_batch(1).unwrap() {}
                assert!(!past.v2_ready() && !kept(&past).contains(PASTED_PASSWORD));
                assert_eq!((found(&past, PASTED_PASSWORD), found(&past, "heron rack")), (0, 2), "in the index from before");
            }
            while !past.migrate_v2_batch(1).unwrap().ready {}
            assert_eq!((found(&past, PASTED_PASSWORD), found(&past, "heron rack")), (0, 2), "in the new one");
            while !past.redact_batch(1).unwrap() {}
            assert!(!kept(&past).contains(PASTED_PASSWORD));
            assert_eq!(integrity(&past), "ok");
            drop(past);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
