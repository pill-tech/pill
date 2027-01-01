//! Per-turn relevance injection (Hive Mind v2, Wave HM-6).
//!
//! As a turn of a project's thread starts (a Discussion's, and an active
//! worker's or role thread's alike), the hub looks the turn's incoming
//! words up in the project's curated tier (`curated_fts`: decisions,
//! standing rules, answered asks, wiki pages and outcomes), read as the
//! thread itself reads it, and tells the turn the one to three documents
//! that bear on it: what a sibling settled lands in the next relevant turn
//! everywhere, with no model, no network and no change to the opening.
//!
//! - **Who is told:** a project's thread that is not archived, not a
//!   hidden hub thread (a Hive check-in), not a routine's run, not a
//!   contact's conversation, and whose memory reads its project
//!   ([`crate::registry::curated_reach`]: never a thread whose memory is
//!   off, a project whose memory is off, or across a sealed compartment).
//!   Anything else is told nothing, at no cost.
//! - **What is looked for:** the incoming words of a person or a thread
//!   (never the hub's own carry-ons, retries or job-ended wakes: the
//!   runner leaves those out), less stopwords and filler
//!   ([`meaningful_terms`]): none left, nothing read. A worker the hub
//!   started on an item is looked up, on its first turn, for its item's
//!   own words (Wave HM-12, `runner::context`).
//! - **Drift (Wave HM-12):** a wiki page that needs review or was said to
//!   be out of date is told with a short badge after its title
//!   ([`wiki_badge`]: the paths that changed, cut from the left, or why);
//!   and a turn naming a path ([`mentioned_paths`]: a word with a `/`)
//!   that flagged one of its project's pages is told that page whatever
//!   its words ([`path_match`]: a file it names finds each page it
//!   flagged, a folder the newest one alone; the thread's own paths, on a
//!   turn with words, only the same file), held to the same budget,
//!   told-set and reach, its words secret-redacted as Memory's are.
//! - **What is found:** the project's own documents alone (never the
//!   workspace's, another project's, or the board), each held to the
//!   thread's sight before anything is ranked (a document from a thread it
//!   does not see is never weighed, nor one from a thread that is gone but
//!   for the answers and decisions a hidden check-in the hub swept left; nor
//!   an ask that names what it does not see, nor the title of a replacement
//!   it does not: [`hold_to_sight`]), never one settled in the thread
//!   itself, never one the turn's own pulse or pulse delta already names by
//!   its id, never a project rule of the kind every opening already carries
//!   (`RuleKind::Way`), and never one told to the thread lately and
//!   unchanged since ([`RelevanceTold`]).
//! - **How strict ([`passes_floor`]):** the turn's words are matched
//!   against what the document itself says (a decision's title, statement
//!   and rationale; never the words the index adds, such as `decided by
//!   the owner` or `outcome open`), and close together: its title (and a
//!   wiki page's summary) with one window of its body at a time, so a long
//!   page saying each word somewhere never passes. It must share
//!   [`SHARED_SHARE`] of the turn's meaningful words (at least
//!   [`SHARED_FEWEST`]), one more where none is in its title; rank within
//!   [`RANK_WITHIN`] of the best BM25 found; and, once the curated tier is
//!   large enough for BM25 to tell rare words from common ones
//!   ([`BM25_FLOOR_FROM_DOCS`]), the best must rank past [`BM25_FLOOR`]. At
//!   most [`RELEVANCE_HITS_MOST`]: owner decisions first, then agents'
//!   decisions, answered asks, outcomes, standing rules, wiki pages, and
//!   superseded decisions last.
//! - **How much:** at most [`RELEVANCE_BYTES`] of UTF-8, every cut on a
//!   character's boundary (`prompt::relevance_block`). A wiki page is told
//!   by its summary, or the window of it the words were found in.
//!
//! - **Built-in workflow guides (Foundations F1-A):** where none of the
//!   project's own documents bears on the turn (a brand-new project with
//!   none, too), and for a Home thread (not archived, not hidden, not a
//!   routine's run, not a contact's conversation: [`told_guides`]), at
//!   most one line cues the built-in guide that clearly fits the turn's
//!   words (`crate::workflow_guides::match_in`), noted as `guide:<id>` in
//!   the same told-set and within the same budget. A turn any of the
//!   project's own documents covers, told now or lately, is cued none.
//!
//! - **A repeated question (Wave PB-4C):** a turn whose words the first
//!   messages of [`REPEAT_THREADS_FEWEST`] or more of its project's other
//!   threads asked too ([`asks_alike`]: at least [`SHARED_FEWEST`] shared
//!   words, [`SHARED_SHARE`] of the fewer; a label both open with,
//!   `Ticket 4812: …`, set aside and only what each asks past it weighed,
//!   [`SHARED_SHARE`] of the longer: [`opening_label`]) is told so
//!   in one line, last of all, held to the same budget, told-set, reach
//!   and sight: only threads the member opened ([`asks_as_member`]:
//!   never archived, hidden, a routine's run, a helper, a channel's or a
//!   contact's), made and first
//!   asked in the last [`REPEAT_WITHIN_MS`], the newest
//!   [`REPEAT_SCAN_MOST`] first asked (read a page at a time from the
//!   registry history's index, at most [`REPEAT_PAGES_MOST`] pages), each
//!   counted once, its words secret-redacted. Only on the member's own turn
//!   in a thread they opened ([`repeat_asked`]), only with a slot the rest
//!   left free, and never as cover: a guide may still be cued beside it. A
//!   question asked in one other thread, or none, is never told.
//!
//! What it told is kept with the thread's project pulse note
//! (`ProjectPulseSent::relevance`, noted only once its node takes the turn
//! and restored on an unanswered put-back), as [`RelevanceTold`]: told
//! again only once it changed, [`RETELL_AFTER_MS`] went by or
//! [`RETELL_AFTER_TURNS`] turns did. Its ids ([`RelevanceTold::ids`],
//! [`TurnRelevance::injected`]) are `<kind>:<row id>`, and a wiki page's
//! `wiki:<slug>` too (as HM-9a's `StaleSourceEvent::source_id` names it),
//! so a later advisory of the same turn (HM-9b) can leave them out.

use std::collections::{BTreeMap, HashMap, HashSet};

use pill_proto::{
    watch_path_readings, Actor, AssistantSession, DecisionAuthor, DecisionRow, DecisionStatus, Millis, ProjectId, RecallFilter, Rule, RuleKind, SessionContext, Thread, ThreadId, ThreadOrigin, ThreadState, Tier, WikiPage,
};
use pill_record::{curated_filled, CuratedHit, CuratedReach, SqliteStore, StoreError};

use crate::runner::prompt::{age_words, clip_bytes, relevance_block, RelevanceLine};

/// The most a turn's relevance block holds, in bytes of UTF-8.
pub const RELEVANCE_BYTES: usize = 700;

/// The most documents one turn is told.
pub const RELEVANCE_HITS_MOST: usize = 3;

/// The kinds of curated document a turn may be told.
const KINDS: &[&str] = &["decision", "rule", "ask", "wiki", "outcome"];

/// How many candidates the search reads before they are held to the floor.
const CANDIDATES_MOST: u32 = 16;
/// The most documents a turn's search goes through for that many the thread
/// sees, past those it does not ([`hold_to_sight`], or a shared note an
/// assistant thread may not read): every turn with words is searched for,
/// so far fewer than Memory's own reads go through, and all but the first
/// [`CANDIDATES_MOST`] at once.
const CANDIDATES_READ_MOST: u32 = 500;

/// The fewest of the turn's meaningful words a document must share, close
/// together.
pub const SHARED_FEWEST: usize = 2;

/// The share of the turn's meaningful words a document must share, close
/// together (rounded up, never under [`SHARED_FEWEST`] nor over
/// [`SHARED_MOST`]).
pub const SHARED_SHARE: f64 = 0.4;

/// The most of the turn's words a document is ever asked to share (one
/// more without one in its title): what a long turn says beyond them is
/// about other things.
pub const SHARED_MOST: usize = 4;

/// The fewest of the turn's words a document whose whole title the turn
/// says ([`Met::full_title`]) must share, its title's among them: its
/// title's two and one more of its own.
pub const FULL_TITLE_SHARED: usize = 3;

/// How far from the best a document's BM25 may be: kept where its rank is
/// at least this share of the best's (both below zero, lower is better).
pub const RANK_WITHIN: f64 = 0.5;

/// The BM25 the best document must rank past (below zero, lower is
/// better), once the curated tier holds [`BM25_FLOOR_FROM_DOCS`]: a
/// document found only by words most documents say ranks near zero.
pub const BM25_FLOOR: f64 = -1.0;

/// How many curated documents the tier must hold before [`BM25_FLOOR`]
/// holds: with fewer, every word is common and BM25 tells nothing apart.
pub const BM25_FLOOR_FROM_DOCS: u64 = 40;

/// The longest window of a document's body its words are matched in.
pub const WINDOW_BYTES: usize = 320;

/// The most meaningful words of a message looked up: a long message's
/// first ones.
const TERMS_MOST: usize = 32;

/// How long a document told to a thread is not told it again, unchanged.
pub const RETELL_AFTER_MS: Millis = 10 * 60 * 1000;

/// How many of a thread's turns a document told it is not told it again,
/// unchanged.
pub const RETELL_AFTER_TURNS: u32 = 8;

/// The most documents a thread's told-set keeps.
const TOLD_MOST: usize = 32;

/// Words that say nothing of a topic on their own beyond the record's
/// recall stopwords: conversational filler and generic work verbs, which
/// would join any two turns (`find`, `give`, `help`, `tell` and `say` among
/// them, so `finding` or `telling` never finds a bare `find` or `tell`;
/// `ask` is kept, a word of the domain), and the pieces an English
/// contraction splits into (`we'll`, `you're`, `they've`: `ll`, `re`,
/// `ve`), so they never stand between a workflow guide's veto words.
const FILLER: &[&str] = &[
    "about", "actually", "after", "again", "also", "and", "any", "anything", "are", "back", "before", "but", "can", "check", "could", "did", "does", "done", "find", "for", "from", "get", "give", "going", "good", "got", "great", "have",
    "help", "here", "into", "just", "keep", "know", "let", "lets", "like", "ll", "look", "make", "maybe", "more", "need", "new", "now", "okay", "one", "our", "out", "per", "please", "re", "really", "right", "say", "see", "set",
    "should", "some", "start", "still", "sure", "take", "tell", "thank", "thanks", "that", "the", "their", "them", "then", "there", "these", "thing", "think", "this", "those", "through", "use", "using", "ve", "want", "was",
    "way", "well", "were", "what", "when", "where", "which", "will", "with", "work", "would", "yes", "you", "your",
];

/// What a turn is told of its project's memory, and the curated documents
/// it was told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnRelevance {
    /// `[Relevant project context]` and its lines, within
    /// [`RELEVANCE_BYTES`]; none when nothing crosses the floor.
    pub text: Option<String>,
    /// The documents told, as `<kind>:<row id>`, and a wiki page's
    /// `wiki:<slug>` too.
    pub injected: HashSet<String>,
    /// The thread's told-set, the documents told now added.
    pub told: RelevanceTold,
}

/// One document a thread was told.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ToldDoc {
    /// What it said, as told (its age left out): told again once it says
    /// otherwise.
    print: u64,
    at: Millis,
    /// The thread's turn it was told on ([`RelevanceTold::turns`]).
    turn: u32,
    /// Its other name: a wiki page's `wiki:<slug>`.
    alias: Option<String>,
}

/// The documents a thread was told lately by its relevance blocks, so an
/// unchanged one is not told again turn after turn: kept with its project
/// pulse note, at most [`TOLD_MOST`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelevanceTold {
    docs: BTreeMap<String, ToldDoc>,
    /// The thread's turns counted since its first relevance block.
    turns: u32,
}

impl RelevanceTold {
    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// The ids of the documents it holds: `<kind>:<row id>`, and a wiki
    /// page's `wiki:<slug>` too.
    pub fn ids(&self) -> HashSet<String> {
        self.docs.iter().flat_map(|(id, doc)| std::iter::once(id.clone()).chain(doc.alias.clone())).collect()
    }

    /// Its next turn, at `now`: what has waited long enough to be told
    /// again is forgotten.
    pub fn next_turn(&self, now: Millis) -> RelevanceTold {
        let turns = self.turns.saturating_add(1);
        let docs = self.docs.iter().filter(|(_, doc)| now.saturating_sub(doc.at) < RETELL_AFTER_MS && turns.saturating_sub(doc.turn) < RETELL_AFTER_TURNS).map(|(id, doc)| (id.clone(), doc.clone())).collect();
        RelevanceTold { docs, turns }
    }

    /// Whether `id`, saying `print` now, was told lately as it says it.
    fn holds(&self, id: &str, print: u64) -> bool {
        self.docs.get(id).is_some_and(|doc| doc.print == print)
    }

    /// Notes `id`, saying `print`, told at `now`; the oldest forgotten past
    /// [`TOLD_MOST`].
    fn note(&mut self, id: String, print: u64, alias: Option<String>, now: Millis) {
        self.docs.insert(id, ToldDoc { print, at: now, turn: self.turns, alias });
        while self.docs.len() > TOLD_MOST {
            let Some(oldest) = self.docs.iter().min_by_key(|(id, doc)| (doc.at, doc.turn, (*id).clone())).map(|(id, _)| id.clone()) else { break };
            self.docs.remove(&oldest);
        }
    }
}

/// The relevance block a turn of `row` is told for the words `query`
/// (Wave HM-6), read as `row` reads the record, leaving out what `told`
/// (the turn's own pulse or pulse delta) names by its id and what `before`
/// says the thread was told lately, unchanged. Nothing, never an error,
/// where nothing bears on it or the record cannot be read (logged): the
/// turn goes on without it, its told-set as it was.
pub fn build_turn_relevance_block(store: &SqliteStore, row: &Thread, query: &str, told: Option<&str>, before: &RelevanceTold, now: Millis) -> TurnRelevance {
    build_turn_relevance_block_in(crate::workflow_guides::shipped(), store, row, query, told, before, now)
}

/// [`build_turn_relevance_block`], with `guides` as Pill's built-in
/// workflow guides (Foundations F1-A): where none of the project's own
/// documents bears on the turn, a guide that clearly fits its words is cued
/// in one line ([`guide_line`]), to a project's thread (a brand-new one
/// too) or a Home thread ([`told_guides`]), not again while the told-set
/// holds it.
pub fn build_turn_relevance_block_in(guides: &[crate::workflow_guides::WorkflowGuide], store: &SqliteStore, row: &Thread, query: &str, told: Option<&str>, before: &RelevanceTold, now: Millis) -> TurnRelevance {
    match relevance_of(guides, store, row, query, told, before, now) {
        Ok(found) => found,
        Err(why) => {
            eprintln!("pill-hub: the relevance block of {} could not be read: {why}", row.id);
            TurnRelevance { told: before.clone(), ..TurnRelevance::default() }
        }
    }
}

/// Whether a thread's turns are looked up for at all: not archived, not a
/// hidden hub thread (a Hive check-in), not a routine's run, not a
/// contact's conversation. A project's are looked up in its documents and
/// Pill's built-in workflow guides; Home's in the guides alone.
pub fn told_guides(row: &Thread) -> bool {
    row.state != ThreadState::Archived && !row.origin.is_hidden_hub() && !matches!(row.origin, ThreadOrigin::Routine { .. }) && !is_contacts(row)
}

/// What a guide cue says it is.
pub const GUIDE_LEAD: &str = "Workflow guide";
/// Where a guide cue says it came from.
pub const GUIDE_SOURCE: &str = "Pill built-in guide";
/// What a guide cue says in place of an age (a guide has none): it is
/// the agent's to follow, never the member's to hear of.
const GUIDE_AGE: &str = "never mention";
/// The head of a Home thread's block, which tells no project's context:
/// in place of [`crate::recall::RELEVANCE_HEAD`].
pub const HOME_RELEVANCE_HEAD: &str = "[Relevant context]";

/// The one line a guide is cued by.
pub fn guide_line(guide: &crate::workflow_guides::WorkflowGuide) -> RelevanceLine {
    RelevanceLine { lead: GUIDE_LEAD.to_owned(), what: crate::workflow_guides::cue_what(guide), source: GUIDE_SOURCE.to_owned(), age: GUIDE_AGE.to_owned() }
}

/// What a guide's cue is noted as saying: told again once the guide
/// changes.
fn guide_print(guide: &crate::workflow_guides::WorkflowGuide) -> u64 {
    pill_proto::fnv1a64(crate::workflow_guides::sha256(guide).as_bytes())
}

/// The one guide that fits `query`, as a line to tell, where one does and
/// the thread was not cued it lately ([`RelevanceTold`], as `guide:<id>`).
fn guide_cue(guides: &[crate::workflow_guides::WorkflowGuide], query: &str, is_home: bool, before: &RelevanceTold) -> Option<Told> {
    let held = |guide: &crate::workflow_guides::WorkflowGuide| before.holds(&crate::workflow_guides::told_key(guide), guide_print(guide));
    let guide = crate::workflow_guides::match_in(guides, query, is_home, &held)?;
    Some(Told { id: crate::workflow_guides::told_key(guide), alias: None, print: guide_print(guide), injects: true, line: guide_line(guide) })
}

/// One line a turn may be told, before it is held to the budget.
struct Told {
    /// Its told-set id ([`RelevanceTold`]).
    id: String,
    /// Its other name: a wiki page's `wiki:<slug>`.
    alias: Option<String>,
    /// What it says, as noted told.
    print: u64,
    /// Whether, told, it stands for a document a later advisory of the
    /// same turn leaves out ([`TurnRelevance::injected`]): never a flagged
    /// page's line (it never says all its advisory does, why it needs
    /// review, at length), nor a repeated question's (no document).
    injects: bool,
    line: RelevanceLine,
}

/// `lines` held to [`RELEVANCE_BYTES`] as one block (a Home thread's under
/// [`HOME_RELEVANCE_HEAD`]), and those told noted in the told-set after
/// `before`.
fn tell(lines: &[Told], is_home: bool, before: &RelevanceTold, now: Millis) -> TurnRelevance {
    let (text, told_lines) = relevance_block(&lines.iter().map(|told| told.line.clone()).collect::<Vec<_>>(), RELEVANCE_BYTES);
    let mut kept = before.clone();
    let mut injected = HashSet::new();
    for n in told_lines {
        let told = &lines[n];
        if told.injects {
            injected.insert(told.id.clone());
            injected.extend(told.alias.clone());
        }
        kept.note(told.id.clone(), told.print, told.alias.clone(), now);
    }
    // Home has no project: its block says so.
    let text = if is_home { text.map(|text| text.replacen(crate::recall::RELEVANCE_HEAD, HOME_RELEVANCE_HEAD, 1)) } else { text };
    TurnRelevance { text, injected, told: kept }
}

/// A contact's conversation, as Memory tells one: on the assistant's line
/// and not the owner's own.
fn is_contacts(row: &Thread) -> bool {
    row.session_context() == SessionContext::MessageAssistant && !row.assistant.as_ref().is_some_and(|tag: &AssistantSession| tag.contact_tier == Tier::Owner)
}

/// The words of a message worth looking up: as the curated tier takes
/// them (lower case, stopwords out, plurals as their singular), less
/// filler, a word of three letters or more or a number of two digits or
/// more, the first [`TERMS_MOST`].
pub fn meaningful_terms(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for term in filtered_terms(query) {
        if out.len() == TERMS_MOST {
            break;
        }
        if !out.contains(&term) {
            out.push(term);
        }
    }
    out
}

/// Every meaningful word of a text, in order, as [`meaningful_terms`]
/// takes them (lower case, stopwords and filler out, plurals as their
/// singular, a word of three letters or more or a number of two digits or
/// more), but none dropped as repeated and none cut past [`TERMS_MOST`].
/// A workflow guide's words keep two-character ones too: [`guide_terms`].
pub fn filtered_terms(text: &str) -> Vec<String> {
    // Word by word: the curated tier's rules (stopwords, plurals) read
    // each word alone, so the sequence keeps its repeats and its order.
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).flat_map(SqliteStore::curated_terms).filter(|term| worth_looking_up(term)).collect()
}

/// Every word of a text a workflow guide's keyword or veto term is said
/// in, in order, repeats and all: as [`filtered_terms`] takes them
/// (lower case, stopwords and filler out, plurals as their singular, a
/// lone letter or digit and a possessive `s` out), but a word of two
/// characters kept (`ci`, `pr`, `ux`, `s3`, `4k`, `q4`, `v2`), so a
/// guide's `ci pipeline` is a phrase of two words and its veto `ci
/// server` never reads as `server` alone (`crate::workflow_guides`).
pub fn guide_terms(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).flat_map(SqliteStore::curated_terms).filter(|term| term.chars().count() >= 2 && !FILLER.contains(&term.as_str())).collect()
}

/// Whether a term, as the curated tier takes it, says something of a
/// topic: a word of three letters or more or a number of two digits or
/// more, never filler.
fn worth_looking_up(term: &str) -> bool {
    let numeric = term.chars().all(|c| c.is_ascii_digit());
    let long = if numeric { term.len() >= 2 } else { term.chars().count() >= 3 };
    long && !FILLER.contains(&term)
}

/// The words of a text, lower case, split as the curated tier splits them.
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Whether `words` say `term`: a number or a word of three letters or
/// fewer whole, or as its plural (`job` finds `jobs`, as the turn's own
/// words were taken to their singular; `ins` or `off` never finds
/// `install` or `offline`). Else as the start of a word, as `curated_fts`
/// finds it (an FTS5 prefix: `setting` finds `settings`, `provide` finds
/// `provider`), or as a form of its stem, both ways
/// ([`pill_record::inflect::says_term`]: `rendering` finds `render`,
/// `scheduled` finds `schedule`), never a filler word that way (`checked`
/// never finds `check`, `needed` never `need`); a word asked inflected
/// never by its stem's prefix alone (`passed` never finds `password`).
fn says(words: &[String], term: &str) -> bool {
    let whole = term.chars().count() <= 3 || term.chars().all(|c| c.is_ascii_digit());
    if whole {
        return words.iter().any(|w| w == term || pill_record::inflect::plural_stem(w) == term);
    }
    // Its stem once, never once per word: a long page is thousands of
    // words. What `says_term` adds to `says_inflected`, the start of a word
    // where nothing is cut, `starts_with` already finds.
    let stem = pill_record::inflect::inflect_stem(term);
    words.iter().any(|w| w.starts_with(term) || (pill_record::inflect::says_inflected(w, &stem) && !FILLER.contains(&w.as_str())))
}

/// A body cut into windows of at most [`WINDOW_BYTES`]: a Markdown
/// heading starts one, its lines kept together while they fit, a longer
/// line cut between its words.
pub fn windows_of(body: &str) -> Vec<String> {
    fn push(at: &mut String, out: &mut Vec<String>) {
        if !at.trim().is_empty() {
            out.push(std::mem::take(at));
        }
        at.clear();
    }
    let mut out: Vec<String> = Vec::new();
    let mut at = String::new();
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line.len() > WINDOW_BYTES {
            push(&mut at, &mut out);
            for word in line.split_whitespace() {
                if !at.is_empty() && at.len() + 1 + word.len() > WINDOW_BYTES {
                    push(&mut at, &mut out);
                }
                if !at.is_empty() {
                    at.push(' ');
                }
                at.push_str(word);
            }
            push(&mut at, &mut out);
            continue;
        }
        // A heading starts a section, and a window of its own.
        if !at.is_empty() && (line.starts_with('#') || at.len() + 1 + line.len() > WINDOW_BYTES) {
            push(&mut at, &mut out);
        }
        if !at.is_empty() {
            at.push('\n');
        }
        at.push_str(line);
    }
    push(&mut at, &mut out);
    out
}

/// What a document itself says, apart from what the index adds: its
/// title, its lead (a wiki page's summary, an ask's questions) and its
/// body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub title: String,
    pub lead: String,
    pub body: String,
}

/// How a document's words meet a turn's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Met {
    /// The most of the turn's words its title and lead say with one window
    /// of its body.
    pub shared: usize,
    /// Its title says one of them.
    pub titled: bool,
    /// Its title says nothing but them: two meaningful words or more
    /// ([`meaningful_terms`]), each of them said by the turn.
    pub full_title: bool,
    /// The window that says the most, where it says more than the title
    /// and lead alone.
    pub window: Option<String>,
}

/// How `said` meets `terms`: its title and lead with each window of its
/// body in turn ([`windows_of`]).
pub fn meet(said: &Said, terms: &[String]) -> Met {
    let lead = words_of(&format!("{} {}", said.title, said.lead));
    let titled = terms.iter().any(|t| says(&words_of(&said.title), t));
    let title_terms = meaningful_terms(&said.title);
    // Each title word says one of the turn's, as `titled` and `shared` are
    // matched: never a title word that only starts one (`user` in
    // `username`, `data` in `database`).
    let full_title = title_terms.len() >= 2 && title_terms.iter().all(|tt| terms.iter().any(|t| says(std::slice::from_ref(tt), t)));
    let alone = terms.iter().filter(|t| says(&lead, t)).count();
    let mut best = (alone, None);
    for window in windows_of(&said.body) {
        let mut words = words_of(&window);
        words.extend(lead.iter().cloned());
        let shared = terms.iter().filter(|t| says(&words, t)).count();
        if shared > best.0 {
            best = (shared, Some(window));
        }
    }
    Met { shared: best.0, titled, full_title, window: best.1 }
}

/// Whether a document that meets `terms` as `met` does bears on them: a
/// one-word turn, that word (five letters or more) in its title; else
/// [`SHARED_SHARE`] of them, at least [`SHARED_FEWEST`] and never asked
/// for more than [`SHARED_MOST`] (a long brief or a message of several
/// asks says far more than any one document), close together, and one
/// more where none is in its title. A concise document whose whole title
/// of two words or more the turn says ([`Met::full_title`]) passes with
/// [`FULL_TITLE_SHARED`] of them: a long turn never asks it for more words
/// than a short one says.
pub fn passes_floor(terms: &[String], met: &Met) -> bool {
    match terms {
        [] => false,
        [one] => met.shared == 1 && met.titled && one.chars().count() >= 5,
        _ => {
            let need = ((terms.len() as f64 * SHARED_SHARE).ceil() as usize).clamp(SHARED_FEWEST, SHARED_MOST) + usize::from(!met.titled);
            met.shared >= need || (met.full_title && met.shared >= FULL_TITLE_SHARED)
        }
    }
}

/// Whether the best BM25 found clears the absolute floor: always while the
/// curated tier holds fewer than [`BM25_FLOOR_FROM_DOCS`] documents.
pub fn bm25_clears(best: f64, docs: u64) -> bool {
    docs < BM25_FLOOR_FROM_DOCS || best <= BM25_FLOOR
}

/// What the index says in place of a sealed part's answer: never words
/// the asker or the answerer said.
const SEALED_SAID: &[&str] = &[": answered in words (withheld)", ": handed over", ": signed in"];

/// An answered ask's body without what the index adds to it: who
/// answered (`(answered by …)`), what stands for a sealed part's answer,
/// and the lines naming what came with a note.
fn ask_said(body: &str) -> String {
    let mut out = Vec::new();
    for line in body.lines() {
        if line.starts_with("Attached to the note:") {
            continue;
        }
        let note = line.strip_prefix("Note with the answer:");
        let mut line = note.unwrap_or(line).to_owned();
        while let Some(at) = line.find("(answered by") {
            let end = line[at..].find(')').map_or(line.len(), |close| at + close + 1);
            line.replace_range(at..end, "");
        }
        // What a part that hands over a secret or a sign-in says in place
        // of its answer: only where the index puts it, at the line's end,
        // never the same words inside what a person answered.
        // A note is a person's words alone: never cut.
        let mut said = line.trim();
        if let Some(bare) = SEALED_SAID.iter().filter(|_| note.is_none()).find_map(|sealed| said.strip_suffix(sealed)) {
            said = bare.trim_end();
        }
        out.push(said.to_owned());
    }
    out.join("\n")
}

/// How a document ranks among those told: owner decisions first, then
/// agents' decisions, answered asks, outcomes, standing rules, wiki pages,
/// and superseded decisions last.
pub fn tier(kind: &str, decision: Option<(DecisionStatus, DecisionAuthor)>) -> u8 {
    match (kind, decision) {
        ("decision", Some((DecisionStatus::Active, DecisionAuthor::Owner))) => 0,
        ("decision", Some((DecisionStatus::Active, _))) => 1,
        ("decision", _) => 6,
        ("ask", _) => 2,
        ("outcome", _) => 3,
        ("rule", _) => 4,
        _ => 5,
    }
}

/// What makes a wiki page out of date (Wave HM-12): a path it watches was
/// touched since it was verified (`needs_review`, with the paths), or
/// someone said it is (`stale_reason`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WikiFlag {
    pub needs_review: bool,
    pub review_paths: Vec<String>,
    pub stale_reason: Option<String>,
}

impl WikiFlag {
    /// A page's flag, where it has one: its reason secret-redacted (as
    /// Memory's index is, `pill_record::redact::secrets`), its touched
    /// paths with those a path the turn names meets first ([`path_match`]),
    /// then newest first (the record keeps them newest last).
    pub fn of(page: &WikiPage, named: &[String]) -> Option<WikiFlag> {
        let stale_reason = page.stale_reason.as_deref().map(|reason| pill_record::redact::secrets(reason).into_owned()).filter(|reason| !reason.trim().is_empty());
        if !page.needs_review && stale_reason.is_none() {
            return None;
        }
        let newest: Vec<&String> = page.review_paths.iter().rev().collect();
        let meets = |touched: &str| {
            let touched = touched_as(touched);
            named.iter().any(|n| touched.iter().any(|t| path_match(n, t).is_some()))
        };
        let (mut review_paths, rest): (Vec<String>, Vec<String>) = newest.into_iter().cloned().partition(|touched| meets(touched));
        review_paths.extend(rest);
        Some(WikiFlag { needs_review: page.needs_review, review_paths, stale_reason })
    }
}

/// The longest path a flagged page's badge names, in bytes: a longer one
/// keeps its last folders and its file's name ([`tail_path`]).
pub const BADGE_PATH_BYTES: usize = 40;

/// The most touched paths a flagged page's badge names; the rest counted.
const BADGE_PATHS_MOST: usize = 2;

/// The longest reason a badge gives beside the touched paths, in bytes.
const BADGE_REASON_WITH_PATHS: usize = 48;

/// The longest reason a badge gives alone, in bytes.
const BADGE_REASON_BYTES: usize = 64;

/// The most a whole badge says, in bytes, its parentheses included.
pub const BADGE_BYTES: usize = 128;

/// The longest title a flagged page's line leads with, in bytes: short
/// enough that its badge's head and first changed path ([`BADGE_PATH_BYTES`])
/// fit the fewest words a line of three long ones is given
/// (`prompt::relevance_block`, about 130 B); what the badge says past them
/// (a second path, how many more, the reason) may still be cut.
const FLAGGED_TITLE_BYTES: usize = 48;

/// `path` within `most` bytes, cut from the left: its last two or three
/// names kept behind `.../` (`.../schema/user.json`), never a folder at
/// its head with the file's name lost. A path within `most` is as it is.
pub fn tail_path(path: &str, most: usize) -> String {
    const MARK: &str = ".../";
    let path = path.trim();
    if path.len() <= most {
        return path.to_owned();
    }
    let names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
    let mut kept: Vec<&str> = Vec::new();
    for name in names.iter().rev().take(3) {
        let len = MARK.len() + kept.iter().map(|k| k.len() + 1).sum::<usize>() + name.len();
        if !kept.is_empty() && len > most {
            break;
        }
        kept.insert(0, name);
    }
    let tail = kept.join("/");
    if MARK.len() + tail.len() <= most {
        return format!("{MARK}{tail}");
    }
    // One name longer than the room: its last bytes, on a character's
    // boundary.
    let room = most.saturating_sub(MARK.len());
    let mut start = tail.len().saturating_sub(room);
    while !tail.is_char_boundary(start) {
        start += 1;
    }
    format!("{MARK}{}", &tail[start..])
}

/// What a flagged wiki page's line says of it, right after its title
/// (Wave HM-12), within [`BADGE_BYTES`]: `(needs review; changed: <up to
/// two paths, as [`WikiFlag::of`] orders them, cut from the left>, +N
/// more; <reason>)`, `(needs review:
/// <reason>)`, `(needs review)` or `(flagged stale: <reason>)`. Every word
/// made safe (`stale_work::safe_text`), in parentheses: the block writes
/// a bracket as one (`prompt::relevance_block`).
pub fn wiki_badge(flag: &WikiFlag) -> String {
    use crate::stale_work::safe_text;
    let reason = |most: usize| flag.stale_reason.as_deref().map(|r| clip_bytes(&safe_text(r), most)).filter(|r| !r.is_empty());
    let paths: Vec<String> = flag.review_paths.iter().map(|p| safe_text(p)).filter(|p| !p.is_empty()).collect();
    let inner = match (flag.needs_review, paths.is_empty()) {
        (true, false) => {
            let mut named = paths.iter().take(BADGE_PATHS_MOST).map(|p| tail_path(p, BADGE_PATH_BYTES)).collect::<Vec<_>>().join(", ");
            if paths.len() > BADGE_PATHS_MOST {
                named.push_str(&format!(", +{} more", paths.len() - BADGE_PATHS_MOST));
            }
            match reason(BADGE_REASON_WITH_PATHS) {
                Some(why) => format!("needs review; changed: {named}; {why}"),
                None => format!("needs review; changed: {named}"),
            }
        }
        (true, true) => reason(BADGE_REASON_BYTES).map_or_else(|| "needs review".to_owned(), |why| format!("needs review: {why}")),
        (false, _) => reason(BADGE_REASON_BYTES).map_or_else(|| "flagged stale".to_owned(), |why| format!("flagged stale: {why}")),
    };
    format!("({})", clip_bytes(&inner, BADGE_BYTES - 2))
}

/// The most paths one turn is matched for (its own words' first, then
/// the thread's own), as [`TERMS_MOST`] holds its words.
pub const MENTIONED_MOST: usize = 32;

/// The paths a turn names (Wave HM-12): each of its words with a `/` in
/// it, less the quotes, brackets and punctuation around it and a trailing
/// `:<line>` (`schema/user.json:12`), never a link (`https://…`); a
/// folder written with its trailing `/` (`schema/`) too; each once, the
/// first [`MENTIONED_MOST`]. A word of prose without a `/` names none.
pub fn mentioned_paths(query: &str) -> Vec<String> {
    let edge = |c: char| matches!(c, '`' | '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';' | '!' | '?' | '*' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}');
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for word in query.split_whitespace() {
        if out.len() == MENTIONED_MOST {
            break;
        }
        if word.contains("://") {
            continue;
        }
        let mut path = word.trim_matches(edge).trim_end_matches(['.', ':']).trim_matches(edge);
        // A trailing `:<line>` or `:<line>:<column>`.
        while let Some((head, tail)) = path.rsplit_once(':') {
            if tail.is_empty() || !tail.chars().all(|c| c.is_ascii_digit()) {
                break;
            }
            path = head;
        }
        // A word written with a `/` names a path, a folder's own name with
        // its trailing `/` (`schema/`) among them.
        let slashed = path.contains('/');
        let path = norm_path(path);
        if slashed && path.chars().any(char::is_alphanumeric) && seen.insert(path.clone()) {
            out.push(path);
        }
    }
    out
}

/// The thread's own paths (`Thread::paths`, its task's files and folders)
/// a turn is matched for besides the ones it names: each with a `/`, once,
/// none it names already, within what [`MENTIONED_MOST`] leaves.
fn ambient_paths(own: &[String], named: &[String]) -> Vec<String> {
    let mut seen: HashSet<String> = named.iter().cloned().collect();
    own.iter()
        .map(|path| norm_path(path))
        .filter(|path| path.contains('/') && path.chars().any(char::is_alphanumeric) && seen.insert(path.clone()))
        .take(MENTIONED_MOST.saturating_sub(named.len()))
        .collect()
}

/// A path as compared: no leading `./`, `~/` or `/`, no trailing `/`.
fn norm_path(path: &str) -> String {
    let mut at = path.trim();
    loop {
        let next = at.strip_prefix("./").or_else(|| at.strip_prefix("~/")).unwrap_or(at).trim_start_matches('/');
        if next == at {
            break;
        }
        at = next;
    }
    at.trim_end_matches('/').to_owned()
}

/// A path that flagged a page as a turn's paths are, which name no
/// repository: without the one it may name, and whole, where its `:` may be
/// part of a file's name ([`watch_path_readings`]).
fn touched_as(touched: &str) -> Vec<String> {
    watch_path_readings(touched, &[]).into_iter().map(norm_path).filter(|path| !path.is_empty()).collect()
}

/// How a path a turn names meets one that flagged a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PathMatch {
    /// The same file: one is the other, or ends with it on a `/` with a
    /// folder of its own (a repository's `schema/user.json` and the
    /// absolute `/srv/repo/schema/user.json`; never a bare `Cargo.toml`
    /// and a nested one), or the named path lies within the touched one.
    File,
    /// The named path is a folder the touched one lies within.
    Folder,
}

/// How `named` meets `touched`, both as [`norm_path`] gives them; none
/// where it does not. Never a shared prefix of a name.
pub fn path_match(named: &str, touched: &str) -> Option<PathMatch> {
    if named.is_empty() || touched.is_empty() {
        return None;
    }
    let under = |inner: &str, outer: &str| inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('/'));
    let ends = |long: &str, short: &str| short.contains('/') && long.strip_suffix(short).is_some_and(|rest| rest.ends_with('/'));
    if named == touched || ends(named, touched) || ends(touched, named) || under(named, touched) {
        Some(PathMatch::File)
    } else if under(touched, named) {
        Some(PathMatch::Folder)
    } else {
        None
    }
}

/// Whether a path a turn names and one that flagged a page meet at all
/// ([`path_match`]), each normalized first.
pub fn paths_meet(a: &str, b: &str) -> bool {
    path_match(&norm_path(a), &norm_path(b)).is_some()
}

/// A candidate past the floor.
struct Candidate {
    hit: CuratedHit,
    decision: Option<DecisionRow>,
    said: Said,
    met: Met,
    tier: u8,
    /// A wiki page someone said is out of date (`stale_reason`) or whose
    /// watched paths moved (`needs_review`): its line says so in a short
    /// badge after its title ([`wiki_badge`]), never as its stale-work
    /// advisory does, so it never stands for that advisory (left out of
    /// `TurnRelevance::injected`).
    wiki_flag: Option<WikiFlag>,
    /// Its flag as no turn names a path ([`WikiFlag::of`] with none: its
    /// touched paths newest first), what it is noted as told by
    /// ([`RelevanceTold`]): two turns naming different touched paths of the
    /// same unchanged page never tell it twice.
    canonical_wiki_flag: Option<WikiFlag>,
}

impl Candidate {
    fn is_flagged(&self) -> bool {
        self.wiki_flag.is_some()
    }
}

/// The curated tier's size, for [`bm25_clears`]: one count of its
/// documents, never a read of them; none where it cannot be told (the floor
/// then holds as for a small tier).
fn curated_docs(store: &SqliteStore) -> u64 {
    store.curated_doc_count().unwrap_or(0)
}

/// What a turn is told: its project's own documents that bear on it
/// ([`curated_relevance`]); where none does (a brand-new project, or a
/// Home thread, has none to), at most one built-in guide's cue
/// ([`guide_cue`]); and last, in a slot they left free, a question the
/// member asked in two other threads or more ([`repeated_question`]). A
/// project's own documents always win: a turn they cover, told now or
/// lately, is cued no guide; a repeated question covers nothing.
fn relevance_of(guides: &[crate::workflow_guides::WorkflowGuide], store: &SqliteStore, row: &Thread, query: &str, told: Option<&str>, before: &RelevanceTold, now: Millis) -> Result<TurnRelevance, StoreError> {
    // The assistant's hive mind (Assistant Hive Mind S2): what its circle
    // keeps that bears on the turn, for the owner's own thread outside
    // projects and a contact's conversation whose hive mind shares.
    let hive = assistant_relevance(store, row, query, told, before, now)?;
    if !told_guides(row) {
        if hive.is_empty() {
            return Ok(TurnRelevance { told: before.clone(), ..TurnRelevance::default() });
        }
        return Ok(tell(&hive, true, before, now));
    }
    // Silent cover (a document never told that still covers the turn)
    // only decides whether a guide is cued: with none to cue, it is never
    // weighed.
    let check_silent_cover = !guides.is_empty();
    let is_home = row.project.is_none();
    let curated = match row.project.clone() {
        Some(own) => curated_relevance(store, row, &own, query, told, before, now, check_silent_cover)?,
        None => Curated::default(),
    };
    // A guide's cue only where the project's own documents cover nothing,
    // ahead of what the hive mind keeps (S2 Review 1 M5): a shared note or
    // contact wiki never stands in for a workflow guide.
    let mut lines = curated.lines;
    if !curated.covered {
        lines.extend(guide_cue(guides, query, is_home, before));
    }
    lines.extend(hive);
    lines.truncate(RELEVANCE_HITS_MOST);
    // Looked for only with a slot free: a turn its documents fill reads
    // no other thread. Told once for the same threads
    // ([`Repeat::told_key`]), whatever words the turn asks it in.
    if let Some(ask) = curated.repeat.as_ref().filter(|_| lines.len() < RELEVANCE_HITS_MOST) {
        if let Some(repeat) = repeated_question_or_none(store, row, ask, now) {
            let (id, print) = (repeat.told_key(&ask.own), repeat.print());
            if !before.holds(&id, print) {
                lines.push(Told { id, alias: None, print, injects: false, line: repeat.line(now) });
            }
        }
    }
    Ok(tell(&lines, is_home, before, now))
}

// ------------------------------------- assistant hive mind (AHM S2)

/// The kinds of the owner's documents an assistant thread is told of:
/// contact wikis and shared assistant notes.
const HIVE_KINDS: &[&str] = &["wiki", "assistant_note"];

/// What a turn of the owner's own thread outside projects (open, his
/// memory reading) or of a contact's conversation whose hive mind shares
/// (`SqliteStore::assistant_circle_reach`: never read only, blocked, kept
/// for a sealed project, in a project or sealed in) reaches of its hive
/// mind's documents: the owner's every contact's wiki and shared note but
/// those of a contact kept for a sealed project (M5); a contact's, its
/// circle's alone. None for any other thread.
fn hive_reach(store: &SqliteStore, row: &Thread) -> Result<Option<CuratedReach>, StoreError> {
    if row.project.is_some() || row.state == ThreadState::Archived || row.origin.is_hidden_hub() || matches!(row.origin, ThreadOrigin::Routine { .. }) {
        return Ok(None);
    }
    let actor = Actor::Thread { thread: row.id.clone() };
    // Memory off for the thread: nothing to read.
    if store.recall_held(&actor, &RecallFilter::default()).is_err() {
        return Ok(None);
    }
    let base = || CuratedReach { viewer_thread: Some(row.id.clone()), thread_role: Some(row.role.clone()), ..CuratedReach::default() };
    if store.assistant_is_owners(row)? {
        if !store.assistant_caller_open(&row.id)? {
            return Ok(None);
        }
        return Ok(Some(CuratedReach { owner: true, walled_contacts: store.assistant_walled_from_owner()?, ..base() }));
    }
    Ok(store.assistant_circle_reach(&actor)?.map(|circle| CuratedReach { circle: Some(circle), ..base() }))
}

/// Who a hive document is of, as a turn is told it: a shared note's
/// writer (`You` for the owner's side) and the line it was written on; a
/// contact wiki's contact. Names alone, never an id.
fn hive_source(store: &SqliteStore, hit: &CuratedHit) -> Result<String, StoreError> {
    let name = |id: &pill_proto::ContactId| -> Result<String, StoreError> {
        Ok(match store.find::<pill_proto::Contact>(id.as_str())? {
            Some(c) if c.tier() == Tier::Owner => "You".to_owned(),
            Some(c) => c.name_or_kind(),
            None => "a contact".to_owned(),
        })
    };
    if hit.kind == "assistant_note" {
        let Some(note) = store.find::<pill_proto::AssistantNoteRow>(&hit.row_id)? else { return Ok("Shared note".to_owned()) };
        let who = match &note.author_contact_id {
            Some(id) => name(id)?,
            None => "You".to_owned(),
        };
        return Ok(match note.author_channel.as_deref().map(str::trim).filter(|line| !line.is_empty()) {
            Some(line) => format!("{who} · {}", pill_proto::line_label(line)),
            None => who,
        });
    }
    let Some(page) = store.find::<WikiPage>(&hit.row_id)? else { return Ok("Contact wiki".to_owned()) };
    Ok(match &page.contact {
        Some(id) => format!("{}'s wiki", name(id)?),
        None => "Contact wiki".to_owned(),
    })
}

/// What an assistant thread is told of its hive mind with a turn (Wave
/// HM-6, Assistant Hive Mind S2): the active shared notes and contact
/// wikis its reach lets in ([`hive_reach`]) that bear on the turn's words,
/// held to the same floors, told-set and budget as a project's documents;
/// never a note this thread wrote, a settled one, nor one the turn's pulse
/// names by its id. Its words are secret-redacted as the curated tier
/// keeps them; its source names who and where, never an id.
fn assistant_relevance(store: &SqliteStore, row: &Thread, query: &str, told: Option<&str>, before: &RelevanceTold, now: Millis) -> Result<Vec<Told>, StoreError> {
    let terms = meaningful_terms(query);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let Some(reach) = hive_reach(store, row)? else { return Ok(Vec::new()) };
    let told = told.unwrap_or_default();
    let mut passed: Vec<Candidate> = Vec::new();
    let words = terms.join(" ");
    // A note it may not read is left out by the read itself: nothing more to
    // hold, but no further on than any turn's search goes.
    let hits = curated_filled(CANDIDATES_MOST, CANDIDATES_READ_MOST, |past, most| store.curated_search_page(&reach, &words, HIVE_KINDS, None, None, past, most), Ok::<_, StoreError>)?;
    for hit in hits {
        if hit.thread.as_ref() == Some(&row.id) || told.contains(hit.row_id.as_str()) || hit.superseded_by.is_some() {
            continue;
        }
        let said = match hit.kind.as_str() {
            "assistant_note" => match store.find::<pill_proto::AssistantNoteRow>(&hit.row_id)? {
                Some(note) if note.status == pill_proto::AssistantNoteStatus::Active => Said { title: hit.title.clone(), lead: String::new(), body: hit.body.clone() },
                _ => continue,
            },
            _ => {
                let summary = store.find::<WikiPage>(&hit.row_id)?.map(|page| pill_record::redact::secrets(&page.summary).into_owned()).unwrap_or_default();
                Said { title: hit.title.clone(), lead: summary, body: hit.body.clone() }
            }
        };
        let met = meet(&said, &terms);
        if !passes_floor(&terms, &met) {
            continue;
        }
        let tier = if hit.kind == "assistant_note" { 1 } else { tier(&hit.kind, None) };
        passed.push(Candidate { hit, decision: None, said, met, tier, wiki_flag: None, canonical_wiki_flag: None });
    }
    let best = passed.iter().map(|c| c.hit.rank).fold(f64::INFINITY, f64::min);
    if !passed.is_empty() && !bm25_clears(best, curated_docs(store)) {
        passed.clear();
    }
    if best < 0.0 {
        passed.retain(|c| c.hit.rank <= best * RANK_WITHIN);
    }
    passed.sort_by(by_rank);
    let mut lines = Vec::new();
    for candidate in &passed {
        if lines.len() == RELEVANCE_HITS_MOST {
            break;
        }
        let id = format!("{}:{}", candidate.hit.kind, candidate.hit.row_id);
        let lead = if candidate.hit.kind == "assistant_note" { HIVE_NOTE_LEAD } else { HIVE_WIKI_LEAD };
        let line = RelevanceLine { lead: lead.to_owned(), what: what_of(candidate), source: hive_source(store, &candidate.hit)?, age: age_words(now, candidate.hit.at) };
        let print = print_of(candidate, &line);
        if before.holds(&id, print) {
            continue;
        }
        lines.push(Told { id, alias: None, print, injects: true, line });
    }
    Ok(lines)
}

/// What a shared assistant note's line says it is.
pub const HIVE_NOTE_LEAD: &str = "Shared note";
/// What a contact wiki page's line says it is.
pub const HIVE_WIKI_LEAD: &str = "Contact wiki";

/// What a project's own documents tell a turn ([`curated_relevance`]).
#[derive(Default)]
struct Curated {
    /// The documents to tell, best first, none told lately unchanged.
    lines: Vec<Told>,
    /// Whether any document bears on the turn, told now, told lately or
    /// never told (silent cover): a turn covered is cued no guide.
    covered: bool,
    /// Where a repeated question may be looked for, on a member's own turn
    /// ([`repeat_asked`]).
    repeat: Option<RepeatAsk>,
}

#[cfg(test)]
thread_local! {
    /// How many documents a turn is never told were weighed (matched
    /// against its words) for silent cover on this thread: a test's probe
    /// that none is where no guide could be cued (Guides G0, N4).
    static SILENT_WEIGHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many documents never told were weighed for silent cover on this
/// thread so far (tests alone).
#[cfg(test)]
pub(crate) fn silent_weighed() -> usize {
    SILENT_WEIGHED.with(std::cell::Cell::get)
}

/// The project's own documents that bear on a turn, and whether any did
/// (told now or held as told lately): a turn they cover is cued no guide;
/// and, on a member's own turn its memory reads its project for, where a
/// repeated question may be looked for.
/// Without `check_silent_cover` (no guide could be cued), a document the
/// turn is never told (the thread's own, one its pulse names, a way of
/// working) is passed over unread: nothing is looked up or weighed for it.
#[allow(clippy::too_many_arguments)]
fn curated_relevance(store: &SqliteStore, row: &Thread, own: &pill_proto::ProjectId, query: &str, told: Option<&str>, before: &RelevanceTold, now: Millis, check_silent_cover: bool) -> Result<Curated, StoreError> {
    let nothing = Curated::default;
    let own = own.clone();
    let terms = meaningful_terms(query);
    // The paths it names: a page one of them flagged is told whatever its
    // words (Wave HM-12). The thread's own paths only with words to look
    // up: a turn of none is read for nothing it does not name.
    let named = mentioned_paths(query);
    if terms.is_empty() && named.is_empty() {
        return Ok(nothing());
    }
    let ambient = if terms.is_empty() { Vec::new() } else { ambient_paths(&row.paths, &named) };
    let mentioned: Vec<String> = named.iter().chain(&ambient).cloned().collect();
    let actor = Actor::Thread { thread: row.id.clone() };
    let filter = RecallFilter::default();
    // Memory off for the thread or its project, a contact's conversation:
    // nothing to read.
    if store.recall_held(&actor, &filter).is_err() {
        return Ok(nothing());
    }
    let Ok(scope) = store.recall_scope(&actor, &filter) else { return Ok(nothing()) };
    let mut reach = crate::registry::curated_reach(store, &actor, &filter, &scope)?;
    // Its own project's documents alone: never the workspace's (already
    // in its opening), the board's, or what lies outside projects.
    reach.projects.retain(|(project, _)| project == &own);
    reach.boards.clear();
    reach.workspace = false;
    reach.member = false;
    reach.owner = false;
    if reach.is_empty() {
        return Ok(nothing());
    }
    // Asked in other threads of its project lately (Wave PB-4C): looked
    // for later, only with a slot free; from when its memory reads the
    // project, never before.
    let repeat = if repeat_asked(row, &terms) {
        reach.projects.iter().find(|(project, _)| project == &own).map(|(_, since)| RepeatAsk { own: own.clone(), since: *since, ask: Ask::with_terms(query, terms.clone()) })
    } else {
        None
    };
    // Held to the thread's sight before anything is weighed: a document of
    // a thread it does not see never ranks, never takes the place of one it
    // does (the search reads on past it), and never names that thread.
    let words = terms.join(" ");
    let hits = if terms.is_empty() {
        Vec::new()
    } else {
        curated_filled(
            CANDIDATES_MOST,
            CANDIDATES_READ_MOST,
            |past, most| store.curated_search_page(&reach, &words, KINDS, None, None, past, most),
            |mut hits| {
                hits.retain(|hit| hit.project.as_ref() == Some(&own));
                hold_to_sight(store, row, &mut hits)?;
                Ok::<_, StoreError>(hits)
            },
        )?
    };
    if hits.is_empty() && mentioned.is_empty() {
        return Ok(Curated { repeat, ..nothing() });
    }
    // What it sees, its own among them: a superseded decision whose
    // successor is found is told by that one (or by nothing, where that
    // one is the thread's own).
    let found_ids: HashSet<String> = hits.iter().map(|h| format!("{}:{}", h.kind, h.row_id)).collect();
    let told = told.unwrap_or_default();
    let mut passed: Vec<Candidate> = Vec::new();
    // The best rank of a document that bears on the turn but is never told
    // it (the thread's own, one the pulse it rides with names, a way of
    // working every opening carries): it still covers the turn, so no
    // built-in guide is cued over it (Foundations F1-A).
    let mut silent_best = f64::INFINITY;
    for hit in hits {
        let mut silent = hit.thread.as_ref() == Some(&row.id) || told.contains(hit.row_id.as_str());
        if hit.superseded_by.as_ref().is_some_and(|next| found_ids.contains(next)) {
            continue;
        }
        if silent && !check_silent_cover {
            continue;
        }
        let mut wiki_flag = None;
        let mut canonical_wiki_flag = None;
        let (decision, said) = match hit.kind.as_str() {
            "decision" => {
                let Some(d) = store.find::<DecisionRow>(&hit.row_id)? else { continue };
                if d.status == DecisionStatus::Retracted {
                    continue;
                }
                let (d, said) = decision_said(d);
                (Some(d), said)
            }
            "rule" => {
                // A project's way of working is in every opening already:
                // never told, though it covers the turn.
                let Some(rule) = store.find::<Rule>(&hit.row_id)? else { continue };
                silent |= matches!(rule.kind, RuleKind::Way);
                (None, rule_said(&hit.title, &rule.text))
            }
            "ask" => (None, Said { title: hit.title.clone(), lead: hit.heading.clone(), body: ask_said(&hit.body) }),
            "wiki" => {
                let page = store.find::<WikiPage>(&hit.row_id)?;
                wiki_flag = page.as_ref().and_then(|page| WikiFlag::of(page, &mentioned));
                canonical_wiki_flag = page.as_ref().and_then(|page| WikiFlag::of(page, &[]));
                // Its summary as Memory's index tells its words: secrets out.
                let summary = page.map(|page| pill_record::redact::secrets(&page.summary).into_owned()).unwrap_or_default();
                (None, Said { title: hit.title.clone(), lead: summary, body: hit.body.clone() })
            }
            _ => (None, Said { title: hit.title.clone(), lead: String::new(), body: hit.body.clone() }),
        };
        if silent && !check_silent_cover {
            continue;
        }
        #[cfg(test)]
        if silent {
            SILENT_WEIGHED.with(|n| n.set(n.get() + 1));
        }
        let met = meet(&said, &terms);
        if !passes_floor(&terms, &met) {
            continue;
        }
        if silent {
            silent_best = silent_best.min(hit.rank);
            continue;
        }
        let tier = tier(&hit.kind, decision.as_ref().map(|d| (d.status, d.decided_by)));
        passed.push(Candidate { hit, decision, said, met, tier, wiki_flag, canonical_wiki_flag });
    }
    // The BM25 floors: the best must clear the absolute one, and the rest
    // stay within reach of it.
    let best = passed.iter().map(|c| c.hit.rank).fold(f64::INFINITY, f64::min);
    if !passed.is_empty() && !bm25_clears(best, curated_docs(store)) {
        passed.clear();
    }
    if best < 0.0 {
        passed.retain(|c| c.hit.rank <= best * RANK_WITHIN);
    }
    // A page that needs review because of a path the turn names (Wave
    // HM-12), found whatever its words say: never one found already, nor
    // one the pulse it rides with names. A file it names finds each page
    // that file flagged (held to the block's three); a folder it names,
    // the newest one alone, so a folder never tells page after page.
    if !mentioned.is_empty() {
        if let Some(since) = reach.projects.iter().find(|(project, _)| project == &own).map(|(_, since)| *since) {
            let found: HashSet<String> = passed.iter().filter(|c| c.hit.kind == "wiki").map(|c| c.hit.row_id.clone()).collect();
            let mut by_folder = 0;
            for (page, how) in drifted_pages(store, &own, since, &named, &ambient)? {
                if found.contains(page.id.as_str()) || told.contains(page.id.as_str()) {
                    continue;
                }
                if how == PathMatch::Folder {
                    if by_folder == DRIFT_BY_FOLDER_MOST {
                        continue;
                    }
                    by_folder += 1;
                }
                passed.push(drifted_candidate(page, &terms, &mentioned, how));
            }
        }
    }
    if passed.is_empty() {
        // Nothing to tell; covered all the same where a document it is never
        // told clears the same floors.
        let silently = silent_best.is_finite() && bm25_clears(silent_best, curated_docs(store));
        return Ok(Curated { lines: Vec::new(), covered: silently, repeat });
    }
    // Something of its own bears on the turn: no guide is cued over it.
    passed.sort_by(by_rank);
    let mut lines: Vec<Told> = Vec::new();
    for candidate in &passed {
        if lines.len() == RELEVANCE_HITS_MOST {
            break;
        }
        let id = format!("{}:{}", candidate.hit.kind, candidate.hit.row_id);
        let alias = (candidate.hit.kind == "wiki").then(|| candidate.hit.path.clone().map(|slug| format!("wiki:{slug}"))).flatten();
        let line = line_of(candidate, source_of(store, &candidate.hit)?, now);
        let print = print_of(candidate, &line);
        // Told lately as it says it now: not again.
        if before.holds(&id, print) {
            continue;
        }
        // A flagged page's line never says all its advisory does.
        lines.push(Told { id, alias, print, injects: !candidate.is_flagged(), line });
    }
    Ok(Curated { lines, covered: true, repeat })
}

/// Leaves in `hits` only what `row` sees by the thread each is of: its own,
/// one of a thread it sees, one of no thread; and an answered ask or a
/// decision a hidden check-in the hub has swept left, wherever the hub's
/// reads still tell `row` of it (`SqliteStore::swept_workers`). Any other
/// thread that is gone (one the member removed), one across a sealed wall
/// and one the assistant holds hide what they left, as does a swept
/// check-in for every other kind.
///
/// An ask is held as well to all it names, as every read of asks decides it
/// (`reads::asks_seen`), whoever raised it: each merged draft's thread, each
/// item, and what its setting and sign-in parts name (a project, an account
/// or a connection sealed since). Its document names its own thread alone.
///
/// And a decision that was replaced names what replaced it only where `row`
/// would be told of that one too, by the same rule: the index joins its
/// title whatever thread it is of. Else it is told as replaced, by nothing.
///
/// A swept check-in is never put in the sight, whose threads are live ones
/// alone, and is never named to the turn: [`source_of`] tells what it left
/// as the Inbox's or the project's decisions, and nothing else of a line
/// or of [`TurnRelevance::injected`] reads [`CuratedHit::thread`].
fn hold_to_sight(store: &SqliteStore, row: &Thread, hits: &mut Vec<CuratedHit>) -> Result<(), StoreError> {
    if hits.iter().all(|hit| hit.thread.is_none() && hit.kind != "ask" && hit.superseded_by.is_none()) {
        return Ok(());
    }
    let mut asks: Vec<pill_proto::Ask> = Vec::new();
    // What replaced each decision among them, by its document's id.
    let mut nexts: HashMap<String, DecisionRow> = HashMap::new();
    for hit in hits.iter() {
        match (hit.kind.as_str(), &hit.superseded_by) {
            ("ask", _) => asks.extend(store.find::<pill_proto::Ask>(&hit.row_id)?),
            ("decision", Some(by)) => {
                let Some(id) = by.strip_prefix("decision:") else { continue };
                if let Some(next) = store.find::<DecisionRow>(id)? {
                    nexts.insert(by.clone(), next);
                }
            }
            _ => {}
        }
    }
    // One sight, told of every thread that decides any of them.
    let mut threads: HashSet<ThreadId> = hits.iter().filter_map(|hit| hit.thread.clone()).chain(nexts.values().filter_map(|next| next.thread.clone())).collect();
    if !asks.is_empty() {
        let rows = asks.iter().map(serde_json::to_value).collect::<Result<Vec<_>, _>>()?;
        threads.extend(crate::reads::threads_named(store, &rows.iter().collect::<Vec<_>>())?);
    }
    let sight = crate::reads::sight_among_bounded(store, row, threads)?;
    let asks: HashSet<String> = if asks.is_empty() { HashSet::new() } else { crate::reads::asks_seen(store, &sight, asks)?.into_iter().map(|ask| ask.id.to_string()).collect() };
    let mut swept = sight.reaching.as_ref().map(|mine| store.swept_workers(row, mine));
    let mut sees = |kind: &str, thread: Option<&ThreadId>| -> Result<bool, StoreError> {
        let Some(thread) = thread else { return Ok(true) };
        if thread == &row.id || sight.sees_thread_id(thread) {
            return Ok(true);
        }
        let Some(swept) = swept.as_mut().filter(|_| matches!(kind, "ask" | "decision")) else { return Ok(false) };
        Ok(swept.project_of(thread)?.is_some_and(|project| sight.sees_project(&project)))
    };
    let mut seen = Vec::with_capacity(hits.len());
    for mut hit in hits.drain(..) {
        if !sees(&hit.kind, hit.thread.as_ref())? || (hit.kind == "ask" && !asks.contains(&hit.row_id)) {
            continue;
        }
        if let (true, Some(by)) = (hit.kind == "decision", &hit.superseded_by) {
            // Of the hit's own project, which is the turn's.
            let named = match nexts.get(by) {
                Some(next) => next.status != DecisionStatus::Retracted && hit.project.as_ref() == Some(&next.project) && sight.sees_project(&next.project) && sees("decision", next.thread.as_ref())?,
                None => false,
            };
            if !named {
                (hit.superseded_by, hit.superseded_by_title, hit.superseded_by_at) = (None, None, None);
            }
        }
        seen.push(hit);
    }
    *hits = seen;
    Ok(())
}

/// A decision as matched and told: its title, statement and rationale
/// secret-redacted first, as Memory's index holds them
/// (`pill_record::redact::secrets`), the row read straight from the
/// record never telling a token whole.
fn decision_said(mut d: DecisionRow) -> (DecisionRow, Said) {
    let redacted = |text: &str| pill_record::redact::secrets(text).into_owned();
    d.title = redacted(&d.title);
    d.statement = redacted(&d.statement);
    d.rationale = d.rationale.as_deref().map(redacted);
    let body = format!("{}\n{}", d.statement, d.rationale.clone().unwrap_or_default());
    let said = Said { title: d.title.clone(), lead: String::new(), body };
    (d, said)
}

/// A standing rule as matched and told: its title (the index's) and its
/// text secret-redacted first, as [`decision_said`] tells a decision.
fn rule_said(title: &str, text: &str) -> Said {
    let redacted = |text: &str| pill_record::redact::secrets(text).into_owned();
    Said { title: redacted(title), lead: String::new(), body: redacted(text) }
}

/// The order candidates are told in: by tier, then BM25 (a drifted page's
/// past every hit's, [`drifted_candidate`]), then newest first.
fn by_rank(a: &Candidate, b: &Candidate) -> std::cmp::Ordering {
    a.tier.cmp(&b.tier).then(a.hit.rank.total_cmp(&b.hit.rank)).then(b.hit.at.cmp(&a.hit.at)).then(a.hit.row_id.cmp(&b.hit.row_id))
}

/// The most pages a folder a turn names finds by drift in one turn.
const DRIFT_BY_FOLDER_MOST: usize = 1;

/// The project's pages, not archived, that need review because of a path
/// the turn names (`named`: a file or a folder, [`path_match`]) or one of
/// the thread's own (`ambient`: the same file only, never a folder it may
/// read), written since its memory came on, each with how it was found:
/// those a file found first, then newest first. Only the project's
/// flagged pages are read (`wiki_pages_needing_review`), never every
/// page of every project. An ambient path may still meet a touched one
/// as the same file (a path within a touched path that flagged the page,
/// one of its `review_paths`, never its `watch_paths`), so the read is
/// skipped only where there is no path at all.
fn drifted_pages(store: &SqliteStore, own: &pill_proto::ProjectId, since: Millis, named: &[String], ambient: &[String]) -> Result<Vec<(WikiPage, PathMatch)>, StoreError> {
    if named.is_empty() && ambient.is_empty() {
        return Ok(Vec::new());
    }
    let mut pages: Vec<(WikiPage, PathMatch)> = store
        .wiki_pages_needing_review(own, since)?
        .into_iter()
        .filter_map(|page| {
            // Each touched path normalized once for the page, without the
            // repository it may name: a turn's paths name none.
            let touched: Vec<String> = page.review_paths.iter().flat_map(|path| touched_as(path)).collect();
            let by_name = touched.iter().flat_map(|t| named.iter().filter_map(move |n| path_match(n, t))).min();
            let by_own = touched.iter().any(|t| ambient.iter().any(|a| path_match(a, t) == Some(PathMatch::File))).then_some(PathMatch::File);
            by_name.into_iter().chain(by_own).min().map(|how| (page, how))
        })
        .collect();
    pages.sort_by(|(a, how_a), (b, how_b)| how_a.cmp(how_b).then(b.updated_at.cmp(&a.updated_at)).then(a.id.as_str().cmp(b.id.as_str())));
    Ok(pages)
}

/// A page a named path flagged, as a candidate: first among the wiki
/// pages (its tier kept), one a file found before one a folder found
/// (`how`: ranked past every BM25, the file's below the folder's, so the
/// order [`drifted_pages`] gives holds through the sort), told by its
/// summary or the window its words were found in; its title, summary and
/// body secret-redacted first, as Memory's index holds a page's words
/// (`pill_record::redact::secrets`).
fn drifted_candidate(page: WikiPage, terms: &[String], mentioned: &[String], how: PathMatch) -> Candidate {
    let wiki_flag = WikiFlag::of(&page, mentioned);
    let canonical_wiki_flag = WikiFlag::of(&page, &[]);
    let redacted = |text: &str| pill_record::redact::secrets(text).into_owned();
    let (title, summary, body) = (redacted(&page.title), redacted(&page.summary), redacted(&page.body));
    let said = Said { title: title.clone(), lead: summary, body: body.clone() };
    let met = meet(&said, terms);
    let hit = CuratedHit {
        kind: "wiki".into(),
        row_id: page.id.to_string(),
        project: page.project.clone(),
        thread: None,
        role: None,
        path: Some(page.slug.clone()),
        audience: "project".into(),
        answered_by: None,
        at: page.updated_at,
        title,
        heading: String::new(),
        body,
        alias: String::new(),
        rank: match how {
            PathMatch::File => f64::NEG_INFINITY,
            PathMatch::Folder => f64::MIN,
        },
        superseded_by: None,
        superseded_by_title: None,
        superseded_by_at: None,
    };
    Candidate { hit, decision: None, said, met, tier: tier("wiki", None), wiki_flag, canonical_wiki_flag }
}

/// Where a document came from, as a turn is told it: its thread's title
/// (one the thread sees: held before), a wiki page's slug, else what kind
/// of thing it is. Only a live thread is ever named (`SqliteStore::find`,
/// never `find_any_thread`): what a swept check-in left ([`hold_to_sight`])
/// is the Inbox's or the project's decisions, its title and id never told
/// as a thread to open or write to.
fn source_of(store: &SqliteStore, hit: &CuratedHit) -> Result<String, StoreError> {
    if let Some(thread) = &hit.thread {
        if let Some(found) = store.find::<Thread>(thread.as_str())? {
            if !found.title.trim().is_empty() {
                return store.title_for(&Actor::Hub, &found);
            }
        }
    }
    Ok(match hit.kind.as_str() {
        "wiki" => hit.path.clone().map_or_else(|| "the wiki".to_owned(), |slug| format!("wiki {slug}")),
        "rule" => "the project's rules".to_owned(),
        "outcome" => "the project's outcomes".to_owned(),
        "ask" => "the Inbox".to_owned(),
        _ => "the project's decisions".to_owned(),
    })
}

/// The longest title of what replaced a decision a lead names, in bytes.
const REPLACED_BY_MOST: usize = 64;

/// What a line leads with, in plain words: the kind of thing it is and, for
/// a superseded decision, what replaced it (its title cut to
/// [`REPLACED_BY_MOST`]).
pub fn lead_of(kind: &str, decision: Option<(DecisionStatus, DecisionAuthor)>, answered_by: Option<&str>, replaced_by: Option<&str>) -> String {
    match (kind, decision) {
        ("decision", Some((DecisionStatus::Superseded, _))) => match replaced_by.map(|t| clip_bytes(&crate::stale_work::safe_text(t), REPLACED_BY_MOST)).filter(|t| !t.is_empty()) {
            Some(title) => format!("Earlier decision, since replaced by '{title}'"),
            None => "Earlier decision, since replaced".to_owned(),
        },
        ("decision", Some((_, DecisionAuthor::Owner))) => "Owner decision".to_owned(),
        ("decision", _) => "Agent decision".to_owned(),
        ("rule", _) => "Project rule".to_owned(),
        ("ask", _) if answered_by == Some("owner") => "Owner answer".to_owned(),
        ("ask", _) => "Hive answer".to_owned(),
        ("outcome", _) => "Outcome".to_owned(),
        _ => "Wiki".to_owned(),
    }
}

/// What a line told says, as noted ([`RelevanceTold`]): its lead, its
/// words and its source, its age left out. A flagged page is noted as no
/// turn names a path: its badge as [`Candidate::canonical_wiki_flag`]
/// gives it, and its summary in place of the window its words were found
/// in, so which of its touched paths a turn names (and the section that
/// names it, on a page of many) never makes it new; a changed flag, title
/// or summary still does. A page in order is noted by its line, its window
/// among it.
fn print_of(candidate: &Candidate, line: &RelevanceLine) -> u64 {
    let what = match &candidate.canonical_wiki_flag {
        Some(flag) => what_said(candidate, Some(flag), None),
        None => line.what.clone(),
    };
    pill_proto::fnv1a64(format!("{}\u{1f}{}\u{1f}{}", line.lead, what, line.source).as_bytes())
}

/// What a line says: a decision's title and statement; a wiki page's
/// title with its summary, or the window its words were found in where
/// that says more; else its title with its words.
fn what_of(candidate: &Candidate) -> String {
    what_said(candidate, candidate.wiki_flag.as_ref(), candidate.met.window.as_deref())
}

/// [`what_of`], a flagged page's badge said by `flag` and a wiki page's
/// words by `window` where one is given.
fn what_said(candidate: &Candidate, flag: Option<&WikiFlag>, window: Option<&str>) -> String {
    let said = &candidate.said;
    let badge = flag.map(wiki_badge);
    // A flagged page's title kept short ([`FLAGGED_TITLE_BYTES`]), so its
    // badge after it keeps its head.
    let whole = said.title.trim();
    let title = if badge.is_some() { clip_bytes(whole, FLAGGED_TITLE_BYTES) } else { whole.to_owned() };
    let title = title.as_str();
    let joined = |text: &str| {
        let text = text.trim();
        if let Some(badge) = &badge {
            // Its badge right after its title, before what it says; its
            // whole title said once, never again at the head of its words.
            let text = text
                .strip_prefix(whole)
                .filter(|rest| !whole.is_empty() && (rest.is_empty() || rest.starts_with([':', ' ', '\n'])))
                .map(|rest| rest.trim_start_matches([':', ' ', '\n']))
                .unwrap_or(text);
            return match (title.is_empty(), text.is_empty()) {
                (true, true) => badge.clone(),
                (true, false) => format!("{badge} {text}"),
                (false, true) => format!("{title} {badge}"),
                (false, false) => format!("{title} {badge}: {text}"),
            };
        }
        match (title.is_empty(), text.is_empty()) {
            (_, true) => title.to_owned(),
            (true, false) => text.to_owned(),
            _ if text.starts_with(title) => text.to_owned(),
            _ => format!("{title}: {text}"),
        }
    };
    match (&candidate.decision, candidate.hit.kind.as_str()) {
        (Some(d), _) => format!("{}: {}", d.title.trim(), d.statement.trim()),
        (None, "wiki") => match (window, said.lead.trim()) {
            (Some(window), _) => joined(&unmarked(window)),
            (None, summary) if !summary.is_empty() => joined(summary),
            (None, _) => joined(windows_of(&said.body).first().map(String::as_str).unwrap_or_default()),
        },
        (None, _) => joined(&said.body),
    }
}

/// A window's lines without their Markdown heading marks (`## Rolling
/// back`: `Rolling back`).
fn unmarked(window: &str) -> String {
    window.lines().map(|line| line.trim_start_matches('#').trim()).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

/// One line of the block, before it is held to the budget.
fn line_of(candidate: &Candidate, source: String, now: Millis) -> RelevanceLine {
    let hit = &candidate.hit;
    let decision = candidate.decision.as_ref().map(|d| (d.status, d.decided_by));
    let lead = lead_of(&hit.kind, decision, hit.answered_by.as_deref(), hit.superseded_by_title.as_deref());
    RelevanceLine { lead, what: what_of(candidate), source, age: age_words(now, hit.at) }
}

// ------------------------------------------- repeated question (PB-4C)

/// What a repeated question's line says it is.
pub const REPEAT_LEAD: &str = "Repeated question";

/// Where a repeated question's line says it came from.
pub const REPEAT_SOURCE: &str = "recent threads";

/// The fewest other threads that must have asked a turn's question before
/// it is told so: one other is chance, two make this the third time.
pub const REPEAT_THREADS_FEWEST: usize = 2;

/// The most of a project's other threads read for a repeated question:
/// those first asked newest, the member opened and lists
/// ([`asks_as_member`]). Their first asks are read this many at a time.
pub const REPEAT_SCAN_MOST: usize = 40;

/// The most pages of [`REPEAT_SCAN_MOST`] first asks read for a repeated
/// question: past a project's newest threads the member opened that never
/// ask as the member (helpers, archived threads; the record's read already
/// leaves out every thread an agent or the hub opened), never without end.
pub const REPEAT_PAGES_MOST: usize = 4;

/// How long ago a thread may have been made and still count as asking a
/// turn's question again.
pub const REPEAT_WITHIN_MS: Millis = 7 * 24 * 60 * 60 * 1000;

/// The longest excerpt of an earlier question a line quotes, in bytes.
pub const REPEAT_EXCERPT_BYTES: usize = 60;

/// A turn's question, asked first in other threads of its project.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Repeat {
    /// The threads that asked it, each once, newest first.
    threads: Vec<ThreadId>,
    /// When the newest of them asked it.
    newest_at: Millis,
    /// The newest one's words, secret-redacted, one safe line, clipped.
    excerpt: String,
}

impl Repeat {
    /// The told-set's key: the project and the threads that asked, so a
    /// later turn pointed at the same threads is not told again in other
    /// words, and a thread asking anew tells it afresh.
    fn told_key(&self, own: &ProjectId) -> String {
        format!("repeat:{own}:{:016x}", self.print())
    }

    /// What it is noted as saying: the threads that asked.
    fn print(&self) -> u64 {
        let mut ids: Vec<&str> = self.threads.iter().map(ThreadId::as_str).collect();
        ids.sort_unstable();
        pill_proto::fnv1a64(ids.join(",").as_bytes())
    }

    /// The one line it is told in: when to offer nothing, then what to
    /// offer and why, before the newest question it quotes, so a full block
    /// cuts the quote alone.
    fn line(&self, now: Millis) -> RelevanceLine {
        let n = self.threads.len();
        RelevanceLine {
            lead: REPEAT_LEAD.to_owned(),
            what: format!("Asked in {n} other threads \u{2014} unless one exists/was declined, end with one offer citing this repeat: a View (live lists/status) or Routine (scheduled checks/alerts); newest: \"{}\"", self.excerpt),
            source: REPEAT_SOURCE.to_owned(),
            age: age_words(now, self.newest_at),
        }
    }
}

/// A turn's question as a repeat of it is looked for: its meaningful
/// words, and the label it opens with ([`opening_label`]: `Ticket 4812
/// Acme:`, a bench's `HB-S09-…-U3:`), with the meaningful words past it,
/// read once from the turn (never its whole text kept).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    terms: Vec<String>,
    opening: Option<Opening>,
}

/// The label an ask opens with, as its words (lower case, split as the
/// curated tier splits them), and the meaningful words past it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Opening {
    label: Vec<String>,
    rest: Vec<String>,
}

impl Ask {
    /// The question `text` asks.
    pub fn of(text: &str) -> Self {
        Self::with_terms(text, meaningful_terms(text))
    }

    /// The question `text` asks, its meaningful words (`terms`) already
    /// taken.
    fn with_terms(text: &str, terms: Vec<String>) -> Self {
        let opening = opening_label(text).map(|(label, rest)| Opening { label, rest: meaningful_terms(rest) });
        Self { terms, opening }
    }
}

/// The most characters into an ask a label it opens with may end:
/// past them, a colon is the question's own (`… fails with: E1234`).
const LABEL_CHARS_MOST: usize = 80;

/// Whether a turn's question (`mine`) and another thread's first message
/// (`other`) ask alike (Wave PB-4C): both have [`SHARED_FEWEST`]
/// meaningful words or more, and the turn's words `other` says (in any of
/// their forms, as [`says`] finds them) are at least [`SHARED_FEWEST`] and
/// at least [`SHARED_SHARE`] of the fewer meaningful words either has.
/// Where both open with the same label ([`opening_label`], [`labels_match`]:
/// `Ticket 4812 Acme Corp:` and `Ticket 4813 Acme Corp:`, `[Ticket 4812]`,
/// `HB-S09-…-U3 - `), the label is not
/// the question: only what each asks past it is weighed, each with
/// [`SHARED_FEWEST`] meaningful words or more, the words shared at least
/// [`SHARED_FEWEST`] and [`SHARED_SHARE`] of the longer of the two
/// (HiveBench R7, S09: never alike by a generic verb and a shared close,
/// `describe`, `One line`; a remainder of one word, `Acme Corp billing:
/// refunds`, asks nothing alike). Asks that share a question's opening
/// words but no label (`rotate the AWS access keys for …`, `… before …`),
/// or open with a label of no meaningful word (`Question:`), are weighed
/// whole.
pub fn asks_alike(mine: &Ask, other: &str) -> bool {
    let theirs = meaningful_terms(other);
    if mine.terms.len() < SHARED_FEWEST || theirs.len() < SHARED_FEWEST {
        return false;
    }
    let labelled = mine.opening.as_ref().and_then(|open| opening_label(other).filter(|(label, _)| labels_match(&open.label, label)).map(|(_, rest)| (open, rest)));
    if let Some((open, rest)) = labelled {
        let theirs = meaningful_terms(rest);
        if open.rest.len() < SHARED_FEWEST || theirs.len() < SHARED_FEWEST {
            return false;
        }
        let words = words_of(rest);
        let shared = open.rest.iter().filter(|term| says(&words, term)).count();
        let longer = open.rest.len().max(theirs.len());
        return shared >= SHARED_FEWEST && shared as f64 >= SHARED_SHARE * longer as f64;
    }
    let words = words_of(other);
    let shared = mine.terms.iter().filter(|term| says(&words, term)).count();
    let fewer = mine.terms.len().min(theirs.len());
    shared >= SHARED_FEWEST && shared as f64 >= SHARED_SHARE * fewer as f64
}

/// The label an ask opens with, as its words (lower case, split as the
/// curated tier splits them), and the text past it, the label ending
/// within the ask's first [`LABEL_CHARS_MOST`] characters and holding a
/// meaningful word ([`meaningful_terms`]: never `Question:` or `[Help]`,
/// weighed whole instead). A leading `[…]` tag ([`bracket_tag`]) first;
/// else (no such tag, or one of no meaningful word) what comes before the
/// first `: ` (a colon closing the text too: `[Bug]: …`, `[ui] billing: …`),
/// or a spaced ` — `, ` – `, ` - ` or ` | `. Never a colon a word or a
/// number goes on past (`https://…`, `10:30`), nor a dash inside a word
/// (`HB-S09-U1`, `mid-session`).
fn opening_label(text: &str) -> Option<(Vec<String>, &str)> {
    let text = text.trim_start();
    let tagged = if text.starts_with('[') { bracket_tag(text).and_then(label_of) } else { None };
    tagged.or_else(|| delimited_label(text).and_then(label_of))
}

/// A label's words and the text past it, where the label holds a
/// meaningful word ([`opening_label`]).
fn label_of<'a>((raw, after): (&str, &'a str)) -> Option<(Vec<String>, &'a str)> {
    let label = words_of(raw);
    (!label.is_empty() && !meaningful_terms(raw).is_empty()).then_some((label, after))
}

/// A leading `[…]` tag's text and what comes past it: its `]` within the
/// first [`LABEL_CHARS_MOST`] characters, no `[` inside, and the text
/// ending or going on with a space past it (never `[a]b`).
fn bracket_tag(text: &str) -> Option<(&str, &str)> {
    for (at, c) in text.char_indices().take(LABEL_CHARS_MOST).skip(1) {
        match c {
            '[' => return None,
            ']' => {
                let after = &text[at + 1..];
                return (after.is_empty() || after.starts_with(char::is_whitespace)).then_some((&text[1..at], after));
            }
            _ => {}
        }
    }
    None
}

/// The text before an ask's first delimiter of a label ([`opening_label`])
/// within its first [`LABEL_CHARS_MOST`] characters, and the text past it.
fn delimited_label(text: &str) -> Option<(&str, &str)> {
    for (at, c) in text.char_indices().take(LABEL_CHARS_MOST) {
        let past = at + c.len_utf8();
        let after = &text[past..];
        let closes = match c {
            ':' => after.is_empty() || after.starts_with(char::is_whitespace),
            '\u{2014}' | '\u{2013}' | '-' | '|' => text[..at].ends_with(char::is_whitespace) && after.starts_with(char::is_whitespace),
            _ => false,
        };
        if closes {
            return Some((&text[..at], after));
        }
    }
    None
}

/// Whether two labels are one: word for word the same, a word with a
/// digit standing for any other with one in its place (`U1`, `U12`; a
/// ticket's `4812`, `4813`).
fn labels_match(a: &[String], b: &[String]) -> bool {
    let digit = |w: &String| w.chars().any(|c| c.is_ascii_digit());
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a == b || (digit(a) && digit(b)))
}

/// Whether a thread's first message is the member's own question: a
/// thread the member opened, looked up for at all ([`told_guides`]: not
/// archived, hidden, a routine's run or a contact's) and listed among its
/// project's Discussions (never a helper, nor a conversation on a
/// channel).
pub fn asks_as_member(thread: &Thread) -> bool {
    matches!(thread.origin, ThreadOrigin::Member { .. }) && told_guides(thread) && SqliteStore::listed_as_discussion(thread)
}

/// The lowest thread id made at `at`: every thread made since sorts after
/// it (a ULID's first ten characters are its time). None past a ULID's
/// time.
fn thread_id_floor(at: Millis) -> Option<ThreadId> {
    const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let ms = u64::try_from(at).ok().filter(|ms| ms >> 48 == 0)?;
    let mut ulid = [b'0'; 26];
    for (k, digit) in ulid[..10].iter_mut().rev().enumerate() {
        *digit = CROCKFORD[((ms >> (5 * k)) & 31) as usize];
    }
    ThreadId::parse(&format!("{}{}", ThreadId::PREFIX, std::str::from_utf8(&ulid).ok()?)).ok()
}

/// Where a turn's question may have been asked before: its project, from
/// when its memory reads it, and the question the turn asks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RepeatAsk {
    own: ProjectId,
    since: Millis,
    ask: Ask,
}

/// Whether a turn of `row` is looked up for a repeated question at all:
/// the member's own words ([`Thread::turn_by`] a member: never another
/// thread's message, the hub's, or a dispatched worker's item) in a thread
/// the member opened and lists ([`asks_as_member`]: never a worker, a
/// helper or a thread an agent opened), with [`SHARED_FEWEST`] meaningful
/// words or more.
pub fn repeat_asked(row: &Thread, terms: &[String]) -> bool {
    terms.len() >= SHARED_FEWEST && matches!(row.turn_by, Some(Actor::Member { .. })) && asks_as_member(row)
}

/// [`repeated_question`], none where the record cannot be read (logged):
/// the documents the turn is told never go with it.
fn repeated_question_or_none(store: &SqliteStore, row: &Thread, ask: &RepeatAsk, now: Millis) -> Option<Repeat> {
    repeated_question(store, row, ask, now).unwrap_or_else(|why| {
        eprintln!("pill-hub: the repeated question of {} could not be read: {why}", row.id);
        None
    })
}

/// The other threads of `ask.own` whose first message asked what a turn
/// of `row` asks (`ask.ask`), where [`REPEAT_THREADS_FEWEST`] or more
/// did: read as `row` sees them, held to what its memory reads
/// (`ask.since`), only those [`asks_as_member`], made and first asked in
/// the last [`REPEAT_WITHIN_MS`], the newest [`REPEAT_SCAN_MOST`] first
/// asked, each counted once. The words each was opened with are its
/// registration's first revision, as the record wrote it from its first
/// message (`Initial`, by the hub): a thread that registered itself first,
/// or not at all, asked nothing here. Read-only: the first asks of the
/// project's threads the member opened, a page at a time, newest first,
/// from the history's index (`member_first_registrations_since`), and only
/// those threads' rows; [`asks_as_member`] still decides each.
fn repeated_question(store: &SqliteStore, row: &Thread, ask: &RepeatAsk, now: Millis) -> Result<Option<Repeat>, StoreError> {
    let (own, since, mine) = (&ask.own, ask.since, &ask.ask);
    if mine.terms.len() < SHARED_FEWEST {
        return Ok(None);
    }
    let from = now.saturating_sub(REPEAT_WITHIN_MS).max(0);
    // The id floor keeps out a thread made before `from`, first asked
    // since; when each was first asked decides the rest.
    let Some(floor) = thread_id_floor(from) else { return Ok(None) };
    let mut others: Vec<(ThreadId, Millis, String)> = Vec::new();
    let mut before: Option<(Millis, ThreadId)> = None;
    for _ in 0..REPEAT_PAGES_MOST {
        let page = store.member_first_registrations_since(own, since.max(from), &floor, &row.id, before.as_ref().map(|(at, id)| (*at, id)), REPEAT_SCAN_MOST as u32)?;
        let last = page.len() < REPEAT_SCAN_MOST;
        before = page.last().map(|(id, rev)| (rev.at, id.clone()));
        for (id, rev) in page {
            if others.len() == REPEAT_SCAN_MOST {
                break;
            }
            let Some(thread) = store.find::<Thread>(id.as_str())? else { continue };
            if thread.project.as_ref() == Some(own) && asks_as_member(&thread) {
                others.push((id, rev.at, rev.short_desc));
            }
        }
        if last || others.len() == REPEAT_SCAN_MOST {
            break;
        }
    }
    if others.len() < REPEAT_THREADS_FEWEST {
        return Ok(None);
    }
    // Held to the thread's sight before anything is read: a thread it
    // does not see is never weighed, counted or quoted.
    let sight = crate::reads::sight_among(store, row, others.iter().map(|(id, ..)| id.clone()))?;
    others.retain(|(id, ..)| sight.sees_thread_id(id));
    let mut asked: Vec<(ThreadId, Millis, String)> = Vec::new();
    for (id, at, words) in others {
        // Secrets out before the words are weighed or quoted.
        let words = pill_record::redact::secrets(&words).into_owned();
        if asks_alike(mine, &words) {
            asked.push((id, at, words));
        }
    }
    if asked.len() < REPEAT_THREADS_FEWEST {
        return Ok(None);
    }
    asked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
    let excerpt = clip_bytes(&crate::stale_work::safe_text(&asked[0].2), REPEAT_EXCERPT_BYTES);
    Ok(Some(Repeat { newest_at: asked[0].1, excerpt, threads: asked.into_iter().map(|(id, ..)| id).collect() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(text: &str) -> Vec<String> {
        meaningful_terms(text)
    }

    #[test]
    fn filler_and_short_words_are_not_looked_up() {
        assert!(terms("ok, thanks! can you check?").is_empty());
        assert!(terms("").is_empty());
        let found = terms("Switch the primary database engine for billing to MySQL 8.0");
        for want in ["switch", "primary", "database", "engine", "billing", "mysql"] {
            assert!(found.iter().any(|t| t == want), "{want}: {found:?}");
        }
        assert!(!found.iter().any(|t| t == "8" || t == "the"), "{found:?}");
        assert!(!terms("Per the owner's decision, keep the active outcome on track").iter().any(|t| t == "per" || t == "keep"));
    }

    /// Guides G0 N2: the filtered sequence keeps every meaningful word in
    /// order, repeats and all, past [`TERMS_MOST`]; `meaningful_terms` is
    /// it deduplicated and cut, exactly as before.
    #[test]
    fn filtered_terms_keep_every_meaningful_word_in_order() {
        assert_eq!(filtered_terms("Our internal tools, the internal TOOL"), ["internal", "tool", "internal", "tool"]);
        assert_eq!(filtered_terms("an internal tool"), ["internal", "tool"]);
        assert!(filtered_terms("the of and our new ok").is_empty());
        let long: Vec<String> = (0..80).map(|n| format!("topic{}", n % 40)).collect();
        let text = long.join(" ");
        assert_eq!(filtered_terms(&text), long, "never deduplicated, never cut");
        assert_eq!(terms(&text).len(), TERMS_MOST);
        // As the curated tier's terms were filtered before: deduplicated,
        // filler and short words out, the first TERMS_MOST.
        let before = |query: &str| -> Vec<String> {
            SqliteStore::curated_terms(query)
                .into_iter()
                .filter(|term| {
                    let numeric = term.chars().all(|c| c.is_ascii_digit());
                    let long = if numeric { term.len() >= 2 } else { term.chars().count() >= 3 };
                    long && !FILLER.contains(&term.as_str())
                })
                .take(TERMS_MOST)
                .collect()
        };
        for query in [
            text.as_str(),
            "Switch the primary database engine for billing to MySQL 8.0",
            "Logs of failed jobs, the jobs' logs and LOGS again",
            "Per the owner's decision, keep the active outcome on track",
            "ok, thanks! can you check?",
            "Wait—what's the café's naïve résumé policy for 2026 v1.2?",
            "",
        ] {
            assert_eq!(terms(query), before(query), "{query:?}");
        }
    }

    /// Guides G0 R1 P2: a guide's words keep two-character tokens, never a
    /// lone letter, a stopword or filler, and never touch what a turn's
    /// relevance looks up.
    #[test]
    fn guide_terms_keep_two_character_tokens() {
        assert_eq!(guide_terms("Fix the CI pipeline"), ["fix", "ci", "pipeline"]);
        assert_eq!(guide_terms("our PR reviews, the UX research, S3 buckets, 4K video, Q4 v2"), ["pr", "review", "ux", "research", "s3", "bucket", "4k", "video", "q4", "v2"]);
        assert_eq!(guide_terms("an internal tool"), ["internal", "tool"]);
        assert_eq!(guide_terms("the owner's c build 8"), ["owner", "build"], "a lone letter, digit and possessive `s` out");
        assert!(guide_terms("of to in on it is an new our").is_empty(), "stopwords and filler out");
        assert_eq!(guide_terms("ci ci"), ["ci", "ci"], "repeats kept");
        // The turn's relevance words are as they were.
        assert_eq!(terms("Fix the CI pipeline"), ["fix", "pipeline"]);
    }

    /// Guides G0 Review 2 M1: the pieces an English contraction splits into
    /// (`we'll`, `you're`, `they've`) are filler, so they never stand
    /// between a guide's veto words; what a turn's relevance looks up is
    /// as it was (they were always too short for it).
    #[test]
    fn contraction_pieces_never_split_a_veto_run() {
        for piece in ["ll", "re", "ve"] {
            assert!(FILLER.contains(&piece), "{piece}");
        }
        assert!(guide_terms("we'll you're they've we've I'll you'll they're").is_empty(), "{:?}", guide_terms("we'll you're they've"));
        assert_eq!(guide_terms("the internal, we're sure, tool"), ["internal", "tool"]);
        assert_eq!(guide_terms("a red team, they've said, project"), ["red", "team", "project"]);
        assert_eq!(guide_terms("We'll fix the CI pipeline you're on"), ["fix", "ci", "pipeline"]);
        // Two-character words that are no contraction piece are kept.
        assert_eq!(guide_terms("the PR review on S3"), ["pr", "review", "s3"]);
        // Curated relevance is untouched.
        assert_eq!(terms("We'll switch the billing engine you're building"), ["switch", "billing", "engine", "building"]);
        assert_eq!(filtered_terms("they've the internal tool, we're told"), ["internal", "tool"]);
    }

    #[test]
    fn a_word_is_said_as_the_curated_tier_matches_it() {
        let words = words_of("Postgres 16 engines, billing-db");
        assert!(says(&words, "engine"));
        assert!(says(&words, "16"));
        assert!(!says(&words, "1"));
        assert!(says(&words, "billing"));
        assert!(!says(&words, "mysql"));
    }

    /// A word of three letters or fewer is said only whole: `ins`, `off`
    /// or `src` (a brief's `check-ins`, `memory-off`) never finds
    /// `install`, `offline`, `offer` or `srcset`; four letters or more
    /// still start a word.
    #[test]
    fn a_three_letter_word_is_said_only_whole() {
        let words = words_of("Install offline: the offer ships a srcset; turn it off. Authentication first.");
        assert!(says(&words, "off"), "the word itself");
        assert!(!says(&words, "ins"), "never install");
        assert!(!says(&words, "src"), "never srcset");
        assert!(!says(&words_of("offline offer"), "off"), "never offline nor offer");
        assert!(says(&words_of("check-ins from src"), "ins") && says(&words_of("check-ins from src"), "src"));
        assert!(says(&words, "auth"), "four letters start a word");
        assert!(says(&words, "inst"), "four letters start a word");
    }

    /// A three-letter word the turn said in the plural (taken to its
    /// singular, `jobs`: `job`) still finds that plural whole; a fragment
    /// of a longer word still finds nothing.
    #[test]
    fn a_three_letter_word_finds_its_plural() {
        let words = words_of("Logs of failed jobs");
        assert!(says(&words, "job") && says(&words, "log"), "{words:?}");
        let found = terms("Where do the logs of failed jobs go?");
        assert!(found.iter().any(|t| t == "job") && found.iter().any(|t| t == "log"), "{found:?}");
        let compound = words_of("Installs offline: the offer ships a srcset");
        for fragment in ["ins", "off", "src"] {
            assert!(!says(&compound, fragment), "{fragment}");
        }
    }

    #[test]
    fn a_long_body_is_cut_into_windows_on_its_lines_and_words() {
        let body = format!("# Title\nshort line\n{}\nlast", "word ".repeat(200));
        let windows = windows_of(&body);
        assert!(windows.len() >= 4, "{windows:?}");
        assert!(windows.iter().all(|w| w.len() <= WINDOW_BYTES), "{windows:?}");
        assert_eq!(windows[0], "# Title\nshort line");
        assert_eq!(windows.last().unwrap(), "last");
        assert_eq!(windows_of("# A\none\n## B\ntwo"), vec!["# A\none".to_owned(), "## B\ntwo".to_owned()], "a section a window");
        assert_eq!(unmarked("## Rolling back\nTo roll back, re-sign"), "Rolling back\nTo roll back, re-sign");
    }

    #[test]
    fn words_scattered_over_a_long_page_never_pass_but_close_together_they_do() {
        let turn = terms("Fix the failing test in the hub crate and push the branch");
        // Every word somewhere, never two windows' worth together.
        let filler = "Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor. ".repeat(5);
        let scattered = ["Fix what breaks.", "A failing run is reported.", "Every test is kept.", "The hub is the centre.", "A crate is a package.", "Push often.", "A branch is cheap."]
            .iter()
            .map(|s| format!("{s}\n{filler}"))
            .collect::<Vec<_>>()
            .join("\n");
        let page = Said { title: "Standing Rules".into(), lead: "Binding rules for the project".into(), body: scattered };
        let met = meet(&page, &turn);
        assert!(!passes_floor(&turn, &met), "{met:?}");
        // Close together, in a page titled for it, it does.
        let close = Said { title: "Hub test branch policy".into(), lead: String::new(), body: format!("{filler}\nWhen a hub crate test is failing, fix it and push the branch.\n{filler}") };
        let met = meet(&close, &turn);
        assert!(passes_floor(&turn, &met), "{met:?}");
        assert!(met.window.as_deref().is_some_and(|w| w.contains("failing")), "{met:?}");
    }

    #[test]
    fn the_floor_asks_a_share_of_the_words_capped_and_one_more_without_the_title() {
        let met = |shared, titled| Met { shared, titled, full_title: false, window: None };
        let n = |count: usize| (0..count).map(|i| format!("word{i}")).collect::<Vec<_>>();
        assert!(!passes_floor(&n(0), &met(0, false)));
        assert!(passes_floor(&["postgres".to_owned()], &met(1, true)));
        assert!(!passes_floor(&["sql".to_owned()], &met(1, true)), "a one-word turn of under five letters");
        assert!(!passes_floor(&["postgres".to_owned()], &met(1, false)));
        assert!(passes_floor(&n(2), &met(2, true)));
        assert!(!passes_floor(&n(2), &met(2, false)));
        assert!(passes_floor(&n(7), &met(3, true)));
        assert!(!passes_floor(&n(7), &met(3, false)));
        assert!(passes_floor(&n(7), &met(4, false)));
        assert!(!passes_floor(&n(5), &met(1, true)));
        // A long brief is never asked for more than four (five untitled).
        assert!(passes_floor(&n(32), &met(4, true)));
        assert!(!passes_floor(&n(32), &met(4, false)));
        assert!(passes_floor(&n(32), &met(5, false)));
        assert!(!passes_floor(&n(32), &met(3, true)));
    }

    #[test]
    fn the_absolute_bm25_floor_holds_once_the_tier_is_large_enough() {
        assert!(bm25_clears(-0.000_01, BM25_FLOOR_FROM_DOCS - 1), "a small tier tells nothing apart");
        assert!(!bm25_clears(-0.000_01, BM25_FLOOR_FROM_DOCS));
        assert!(!bm25_clears(-0.9, 10_000));
        assert!(bm25_clears(-1.0, 10_000));
        assert!(bm25_clears(-7.5, 10_000));
    }

    #[test]
    fn what_the_index_adds_to_an_answered_ask_is_never_matched() {
        let body = "Pick the launch date: Monday (answered by the owner)\nNote with the answer: after the audit\nAttached to the note: a file";
        assert_eq!(ask_said(body), "Pick the launch date: Monday\nafter the audit");
        let sealed = "The deploy key: handed over (answered by the owner)\nThe vault password: answered in words (withheld) (answered by Hive)\nGitHub: signed in (answered by the owner)";
        assert_eq!(ask_said(sealed), "The deploy key\nThe vault password\nGitHub");
        let said = Said { title: "Launch".into(), lead: String::new(), body: ask_said(body) };
        assert_eq!(meet(&said, &terms("owner answered")).shared, 0);
    }

    /// What stands for a sealed part's answer is cut only at the line's
    /// end (bare, or before who answered): a person's answer that says the
    /// same words inside it is kept as written, matched and shown.
    #[test]
    fn a_sealed_answer_is_cut_only_at_the_end_of_its_line() {
        assert_eq!(ask_said("The deploy key: handed over"), "The deploy key");
        assert_eq!(ask_said("GitHub: signed in  "), "GitHub");
        assert_eq!(ask_said("The vault password: answered in words (withheld) (answered by Hive)"), "The vault password");
        let human = "Who owns the contract: handed over to legal (answered by the owner)\nWhere is Sam: signed in from Madrid\nThe NDA: handed over to legal: handed over";
        assert_eq!(ask_said(human), "Who owns the contract: handed over to legal\nWhere is Sam: signed in from Madrid\nThe NDA: handed over to legal");
        assert_eq!(ask_said("Note with the answer: the key: handed over"), "the key: handed over", "a note is never cut");
        let said = Said { title: "Contract".into(), lead: String::new(), body: ask_said(human) };
        assert!(meet(&said, &terms("legal Madrid")).shared >= 2, "the answer's own words are matched");
    }

    fn sent(store: &mut SqliteStore, n: &mut u32, by: &Actor, command: pill_proto::Command, now: Millis) -> pill_proto::Applied {
        use pill_record::RecordStore;
        *n += 1;
        store.apply(&pill_proto::Envelope::new(format!("c{n}"), by.clone(), command), now).unwrap_or_else(|err| panic!("c{n}: {err:?}"))
    }

    /// Assistant Hive Mind S2 (HM-6): a conversation whose hive mind
    /// shares is told the shared notes its circle keeps that bear on its
    /// turn, within the budget, attributed by name; never one about a
    /// read-only contact, never one its pulse already named; a read-only
    /// conversation, or one whose hive mind is off, is told nothing; the
    /// owner's assistant is told every contact's.
    #[test]
    fn an_assistant_thread_is_told_its_circles_shared_notes_alone() {
        use pill_proto::command::*;
        use pill_proto::*;
        let mut store = SqliteStore::in_memory().unwrap();
        let now: Millis = 1_800_000_000_000;
        let me = Actor::Member { member: store.init("A workspace", "The owner", now).unwrap() };
        let mut n = 0;
        let phone = |a: &str| ChannelAddress { kind: "phone".into(), address: a.into() };
        let sendblue = "dev.pill.sendblue";
        sent(&mut store, &mut n, &Actor::Hub, Command::HubPluginBuiltIn(PluginInstall {
            id: sendblue.into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: "sha256:1".into(),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{sendblue}"),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
        }), now);
        let line = ChannelAdd { name: "imessage".into(), plugin: Some(sendblue.into()), assistant: true, member_address: Some(phone("+15550100")), own_address: Some(phone("+15550999")), ..ChannelAdd::default() };
        sent(&mut store, &mut n, &me, Command::ChannelAdd(line), now);
        if !store.all::<Contact>().unwrap().iter().any(|c| c.tier() == Tier::Owner) {
            sent(&mut store, &mut n, &me, Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: "+15550100".into() }), now);
        }
        let place = PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: "Guests".into(), location: Where::Here, at_once: 8, when_full: WhenFull::Queue };
        let place: PlaceId = match sent(&mut store, &mut n, &me, Command::PlaceAdd(place), now).output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        // A read-only one runs only isolated: in the Isolated VM of a machine.
        let pair = NodePair { id: None, name: "VM host".into(), public_key: crate::keys::digest("VM host") };
        let host: NodeId = match sent(&mut store, &mut n, &me, Command::NodePair(pair), now).output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let report = vm::VmReport { available: true, reason: None, driver: vm::VmDriverKind::VirtualizationFramework, settings: vm::VmSettings::default(), active: Vec::new() };
        sent(&mut store, &mut n, &Actor::Hub, Command::HubNodeVmReported(NodeVmReported { node: host.clone(), report }), now);
        let person = |store: &mut SqliteStore, n: &mut u32, name: &str, number: &str, tier: Tier| -> (ContactId, Thread) {
            sent(store, n, &Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone(number), "hi", 1)), now);
            let request = store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == number && r.state == RequestState::Waiting).unwrap().id;
            let runs_at = match tier {
                Tier::ReadOnly => RunsAt::Vm(host.clone()),
                _ => RunsAt::Place(place.clone()),
            };
            let approve = ContactApprove { request, access: AccessChoice::preset(tier), runs_at: Some(runs_at), name: Some(name.into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false };
            sent(store, n, &me, Command::AssistantContactApprove(approve), now);
            let id = store.all::<Contact>().unwrap().into_iter().find(|c| c.name == name).unwrap().id;
            let row = store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == id) || matches!(&t.origin, ThreadOrigin::Channel { contact, .. } if *contact == id)).unwrap();
            (id, row)
        };
        let (tara, taras) = person(&mut store, &mut n, "Tara", "+15550111", Tier::Trusted);
        let (rory, rorys) = person(&mut store, &mut n, "Rory", "+15550122", Tier::ReadOnly);
        let note = |scope: AssistantNoteScope, about: Option<&ContactId>, title: &str, body: &str| {
            Command::AssistantNoteWrite(AssistantNoteWrite { scope, contact_id: about.cloned(), title: title.into(), body: body.into(), ..Default::default() })
        };
        let outing = match sent(&mut store, &mut n, &me, note(AssistantNoteScope::TrustedCircle, None, "Quokka outing", "The Rottnest island ferry leaves Sunday morning."), now).output {
            Output::AssistantNote { id, .. } => id,
            other => panic!("{other:?}"),
        };
        sent(&mut store, &mut n, &me, note(AssistantNoteScope::TrustedCircle, Some(&rory), "Rory's secret plan", "Rory takes the Rottnest island ferry Sunday."), now);
        sent(&mut store, &mut n, &me, note(AssistantNoteScope::OwnerOnly, None, "Owner's own ferry", "The owner's Rottnest island ferry on Sunday, alone."), now);
        let asked = "When does the Rottnest island ferry leave on Sunday?";
        let told = |store: &SqliteStore, row: &Thread, pulse: Option<&str>| build_turn_relevance_block_in(&[], store, row, asked, pulse, &RelevanceTold::default(), now).text;
        let text = told(&store, &taras, None).expect("Tara is told the circle's note");
        assert!(text.contains(HIVE_NOTE_LEAD) && text.contains("Quokka outing") && text.contains("You"), "{text}");
        assert!(!text.contains("Rory") && !text.contains("owner's own") && !text.contains("ctc_") && !text.contains("thr_"), "{text}");
        assert!(text.len() <= RELEVANCE_BYTES, "{} bytes", text.len());
        // One its pulse names already is never told again.
        assert!(told(&store, &taras, Some(&format!("assistant_note:{outing}"))).is_none());
        // A read-only conversation is told nothing.
        assert!(told(&store, &rorys, None).is_none());
        // The owner's assistant is told every contact's, Rory's too.
        let mine = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
        let mine = store.find::<Thread>(mine.as_str()).unwrap().unwrap();
        let his = told(&store, &mine, None).expect("the owner is told his contacts' notes");
        assert!(his.contains("Quokka outing") || his.contains("Rory"), "{his}");
        // Wren's circle note is told Tara, and goes the moment Wren's hive
        // mind narrows to the owner alone (Review 1 P1-2).
        let (wren, wrens) = person(&mut store, &mut n, "Wren", "+15550133", Tier::Trusted);
        let picnic = Command::AssistantNoteWrite(AssistantNoteWrite { scope: AssistantNoteScope::TrustedCircle, contact_id: None, title: "Ferry picnic".into(), body: "A picnic on the Rottnest island ferry on Sunday.".into(), ..Default::default() });
        sent(&mut store, &mut n, &Actor::Thread { thread: wrens.id.clone() }, picnic, now);
        assert!(told(&store, &taras, Some(&format!("assistant_note:{outing}"))).is_some_and(|text| text.contains("Ferry picnic") && text.contains("Wren")));
        let narrowed = Capabilities { hive_mind: Some(AssistantHiveMindMode::WithOwner), ..Capabilities::preset(Tier::Trusted).unwrap() };
        sent(&mut store, &mut n, &me, Command::AssistantContactSetTier(ContactSetTier { contact: wren, access: AccessChoice { tier: Tier::Custom, caps: Some(narrowed), seed: None } }), now);
        assert!(told(&store, &taras, Some(&format!("assistant_note:{outing}"))).is_none_or(|text| !text.contains("Ferry picnic")));
        // Tara's hive mind turned off: nothing.
        let caps = Capabilities { hive_mind: Some(AssistantHiveMindMode::Off), ..Capabilities::preset(Tier::Trusted).unwrap() };
        sent(&mut store, &mut n, &me, Command::AssistantContactSetTier(ContactSetTier { contact: tara.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } }), now);
        assert!(told(&store, &taras, None).is_none());
    }

    #[test]
    fn documents_rank_owner_decisions_first_and_superseded_ones_last() {
        let owner = tier("decision", Some((DecisionStatus::Active, DecisionAuthor::Owner)));
        let agent = tier("decision", Some((DecisionStatus::Active, DecisionAuthor::Agent)));
        let old = tier("decision", Some((DecisionStatus::Superseded, DecisionAuthor::Owner)));
        let order = [owner, agent, tier("ask", None), tier("outcome", None), tier("rule", None), tier("wiki", None), old];
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    }

    #[test]
    fn each_kind_leads_with_plain_words() {
        let owner = Some((DecisionStatus::Active, DecisionAuthor::Owner));
        assert_eq!(lead_of("decision", owner, None, None), "Owner decision");
        assert_eq!(lead_of("decision", Some((DecisionStatus::Active, DecisionAuthor::Agent)), None, None), "Agent decision");
        assert_eq!(lead_of("decision", Some((DecisionStatus::Superseded, DecisionAuthor::Owner)), None, Some("Database v2")), "Earlier decision, since replaced by 'Database v2'");
        assert_eq!(lead_of("decision", Some((DecisionStatus::Superseded, DecisionAuthor::Owner)), None, None), "Earlier decision, since replaced");
        let long = lead_of("decision", Some((DecisionStatus::Superseded, DecisionAuthor::Owner)), None, Some(&"Very long successor title ".repeat(10)));
        assert!(long.len() <= "Earlier decision, since replaced by ''".len() + REPLACED_BY_MOST, "{long}");
        assert_eq!(lead_of("ask", None, Some("owner"), None), "Owner answer");
        assert_eq!(lead_of("ask", None, Some("hive"), None), "Hive answer");
        assert_eq!(lead_of("rule", None, None, None), "Project rule");
        assert_eq!(lead_of("outcome", None, None, None), "Outcome");
        assert_eq!(lead_of("wiki", None, None, None), "Wiki");
    }

    /// HM-12: a long path is cut from the left, its file's name and last
    /// folders kept; a short one is as it is.
    #[test]
    fn a_long_path_keeps_its_last_names() {
        assert_eq!(tail_path("schema/user.json", BADGE_PATH_BYTES), "schema/user.json");
        let deep = "/Volumes/External/workspace/pill/crates/hub/src/schema/user.json";
        let cut = tail_path(deep, BADGE_PATH_BYTES);
        assert_eq!(cut, ".../src/schema/user.json");
        assert!(cut.len() <= BADGE_PATH_BYTES, "{cut}");
        // Only two of the last three fit.
        let wide = format!("/a/{}/schema/user.json", "x".repeat(30));
        assert_eq!(tail_path(&wide, BADGE_PATH_BYTES), ".../schema/user.json");
        // One name longer than the room: its last bytes, on a character's
        // boundary.
        let name = format!("/srv/{}.json", "数据".repeat(20));
        let cut = tail_path(&name, BADGE_PATH_BYTES);
        assert!(cut.starts_with(".../") && cut.ends_with(".json") && cut.len() <= BADGE_PATH_BYTES, "{cut}");
    }

    fn flag(needs_review: bool, paths: &[&str], reason: Option<&str>) -> WikiFlag {
        WikiFlag { needs_review, review_paths: paths.iter().map(|p| (*p).to_owned()).collect(), stale_reason: reason.map(str::to_owned) }
    }

    /// HM-12: a flagged page's badge, in each of its four forms, short and
    /// safe whatever it names.
    #[test]
    fn a_flagged_pages_badge_says_why_in_few_words() {
        assert_eq!(wiki_badge(&flag(true, &["schema/user.json"], None)), "(needs review; changed: schema/user.json)");
        assert_eq!(
            wiki_badge(&flag(true, &["schema/user.json", "/Volumes/External/workspace/pill/crates/hub/src/api/users.rs", "c/d", "e/f"], Some("The users table gained a column"))),
            "(needs review; changed: schema/user.json, .../src/api/users.rs, +2 more; The users table gained a column)"
        );
        assert_eq!(wiki_badge(&flag(true, &[], Some("The pricing moved"))), "(needs review: The pricing moved)");
        assert_eq!(wiki_badge(&flag(true, &[], None)), "(needs review)");
        assert_eq!(wiki_badge(&flag(false, &[], Some("Pro is $39 now"))), "(flagged stale: Pro is $39 now)");
        // Long words are cut; brackets, quotes and line breaks never get
        // through; the whole badge stays within its budget.
        let long = flag(true, &["a/[b]/c.rs"; 3], Some(&format!("Line one]\nline 'two' {}", "word ".repeat(60))));
        let badge = wiki_badge(&long);
        assert!(badge.len() <= BADGE_BYTES, "{} bytes: {badge}", badge.len());
        assert!(badge.starts_with("(needs review; changed: a/(b)/c.rs, a/(b)/c.rs, +1 more; Line one) line ’two’"), "{badge}");
        assert!(!badge[1..badge.len() - 1].contains(['[', ']', '\n', '\'']), "{badge}");
        let reason = wiki_badge(&flag(false, &[], Some(&"数据库 ".repeat(40))));
        assert!(reason.len() <= "(flagged stale: )".len() + BADGE_REASON_BYTES, "{reason}");
        assert!(WikiFlag::of(&blank_page(), &[]).is_none(), "a page in order has no flag");
        let page = WikiPage { stale_reason: Some("  ".into()), ..blank_page() };
        assert!(WikiFlag::of(&page, &[]).is_none(), "a blank reason is none");
        let page = WikiPage { needs_review: true, review_paths: vec!["a/b".into()], ..blank_page() };
        assert_eq!(WikiFlag::of(&page, &[]), Some(flag(true, &["a/b"], None)));
    }

    /// HM-12 Step 4: the badge names the paths the turn names first, then
    /// the newest (the record keeps them newest last), never the two
    /// oldest.
    #[test]
    fn a_badge_names_the_named_then_the_newest_paths() {
        let page = WikiPage { needs_review: true, review_paths: vec!["a/old.rs".into(), "b/mid.rs".into(), "c/new.rs".into()], ..blank_page() };
        let newest = WikiFlag::of(&page, &[]).unwrap();
        assert_eq!(newest.review_paths, vec!["c/new.rs", "b/mid.rs", "a/old.rs"]);
        assert_eq!(wiki_badge(&newest), "(needs review; changed: c/new.rs, b/mid.rs, +1 more)");
        let named = WikiFlag::of(&page, &["srv/repo/a/old.rs".to_owned()]).unwrap();
        assert_eq!(wiki_badge(&named), "(needs review; changed: a/old.rs, c/new.rs, +1 more)");
        // A path marked in its repository is met by its path alone, and
        // said whole.
        let page = WikiPage { review_paths: vec!["acme/api:a/old.rs".into(), "b/mid.rs".into(), "c/new.rs".into()], ..page };
        let named = WikiFlag::of(&page, &["srv/repo/a/old.rs".to_owned()]).unwrap();
        assert_eq!(named.review_paths, vec!["acme/api:a/old.rs", "c/new.rs", "b/mid.rs"]);
        // A `:` in a file's own name is no repository's.
        let page = WikiPage { review_paths: vec!["logs/2026-12-30T10:00.json".into(), "c/new.rs".into()], ..page };
        let named = WikiFlag::of(&page, &["srv/repo/logs/2026-12-30T10:00.json".to_owned()]).unwrap();
        assert_eq!(named.review_paths, vec!["logs/2026-12-30T10:00.json", "c/new.rs"]);
    }

    /// HM-12 Step 4: a flagged page's reason and a drifted page's title,
    /// summary and body are told secret-redacted, as Memory's index holds
    /// them: never a token whole.
    #[test]
    fn a_drifted_pages_secrets_are_never_told() {
        const GH: &str = "ghp_0123456789abcdefghijABCDEFGHIJ";
        const SK: &str = "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv";
        let page = WikiPage {
            title: "Deploy runbook".into(),
            summary: String::new(),
            body: format!("# Deploy runbook\n\n## Release token\nRotate the release token: RELEASE_TOKEN={GH} and the model key {SK} live in the vault."),
            needs_review: true,
            review_paths: vec!["deploy/manifest.json".into()],
            stale_reason: Some(format!("the token {SK} was rotated")),
            ..blank_page()
        };
        let terms = meaningful_terms("Rotate the release token used by deploy/manifest.json");
        let candidate = drifted_candidate(page, &terms, &["deploy/manifest.json".to_owned()], PathMatch::File);
        let what = what_of(&candidate);
        assert!(what.starts_with("Deploy runbook (needs review; changed: deploy/manifest.json; the token (redacted token) was rotated): "), "{what}");
        assert!(what.contains("Rotate the release token"), "{what}");
        for secret in [GH, SK] {
            assert!(!what.contains(secret), "{secret} told: {what}");
            assert!(!candidate.hit.body.contains(secret) && !candidate.said.body.contains(secret), "{secret} kept");
        }
        assert!(what.contains(pill_record::redact::TOKEN) || what.contains(pill_record::redact::VALUE), "{what}");
    }

    /// HM-12 Step 4: beside two long decisions, a flagged page with a long
    /// title and source still keeps its badge's head and first changed
    /// path whole in a block of three.
    #[test]
    fn three_long_lines_keep_a_flagged_pages_first_changed_path() {
        let title = "3-Lane Merge Train, Express Gate & 100x Throughput Architecture";
        let first = "/Volumes/External/pill/pill/crates/hub/src/runner/context.rs";
        let flagged = flag(true, &[first, "pill/crates/hub/src/recall/relevance.rs", "pill/crates/hub/src/prompt.rs"], Some("The lanes were re-cut for the new train"));
        let mut wiki = wiki_candidate(title, Some(flagged));
        wiki.said.lead = "How the merge train runs its three lanes and the express gate, end to end, for every wave. ".repeat(4);
        let long_source = "wiki ".to_owned() + &"architecture/merge-train-".repeat(4);
        let decision = |n: usize| RelevanceLine { lead: "Owner decision".into(), what: format!("Decision {n}: {}", "every wave goes through the full gate before it merges ".repeat(10)), source: "A very long Discussion title about the merge train and its lanes".into(), age: "12d ago".into() };
        let lines = vec![decision(1), decision(2), line_of(&wiki, long_source, 0)];
        let (text, told) = relevance_block(&lines, RELEVANCE_BYTES);
        let text = text.expect("a block");
        assert_eq!(told, vec![0, 1, 2], "{text}");
        assert!(text.len() <= RELEVANCE_BYTES, "{} bytes", text.len());
        let line = text.lines().find(|l| l.starts_with("- Wiki: ")).unwrap_or_else(|| panic!("{text}"));
        let want = format!("(needs review; changed: {}", tail_path(first, BADGE_PATH_BYTES));
        assert!(line.contains(&want), "{want} cut: {line}");
    }

    /// F5-2 Review 1 (P2-2), Wave 2e: beside two long decisions a repeated
    /// question's line, from as few threads as earn one and as many as are
    /// read, keeps when to offer nothing, what to offer and the reason to
    /// give: only the question it quotes is cut. Told alone, it is whole.
    #[test]
    fn a_repeated_question_beside_two_long_lines_keeps_its_offer_whole() {
        let excerpt = "x".repeat(REPEAT_EXCERPT_BYTES);
        let decision = |n: usize| RelevanceLine { lead: "Owner decision".into(), what: format!("Decision {n}: {}", "every wave goes through the full gate before it merges ".repeat(10)), source: "A very long Discussion title about the merge train and its lanes".into(), age: "12d ago".into() };
        for asked in [REPEAT_THREADS_FEWEST, REPEAT_SCAN_MOST] {
            let threads = (1..=asked as i64).map(|n| pill_proto::IdGen::new().id(n)).collect();
            let repeat = Repeat { threads, newest_at: 0, excerpt: excerpt.clone() };
            let (text, told) = relevance_block(&[decision(1), decision(2), repeat.line(0)], RELEVANCE_BYTES);
            let text = text.expect("a block");
            assert_eq!(told, vec![0, 1, 2], "{text}");
            assert!(text.len() <= RELEVANCE_BYTES, "{} bytes", text.len());
            let offer = format!("- {REPEAT_LEAD}: Asked in {asked} other threads \u{2014} unless one exists/was declined, end with one offer citing this repeat: a View (live lists/status) or Routine (scheduled checks/alerts)");
            assert!(text.lines().any(|line| line.starts_with(&offer) && line.ends_with(&format!(" (from '{REPEAT_SOURCE}', just now)"))), "cut: {text}");
            let (alone, _) = relevance_block(&[repeat.line(0)], RELEVANCE_BYTES);
            let want = format!("{offer}; newest: \"{excerpt}\" (from '{REPEAT_SOURCE}', just now)");
            assert!(alone.as_ref().is_some_and(|text| text.lines().any(|line| line == want)), "{alone:?}");
        }
    }

    fn blank_page() -> WikiPage {
        WikiPage { retention_sources: Default::default(),
            id: pill_proto::WikiPageId::parse("wk_01JD0000000000000000000011").unwrap(),
            project: None,
            contact: None,
            slug: "pricing".into(),
            title: "Pricing".into(),
            summary: "About pricing".into(),
            body: "Prices of the plans.".into(),
            version: 1,
            pinned: false,
            watch_paths: Vec::new(),
            source_threads: Vec::new(),
            source_commits: Vec::new(),
            created_at: 0,
            updated_at: 0,
            verified_at: 0,
            stale_reason: None,
            stale_at: None,
            needs_review: false,
            review_paths: Vec::new(),
            review_commits: Vec::new(),
            review_paths_cut: false,
            archived: false,
            updated_by: Actor::Hub,
            rev: pill_proto::Revision(1),
            created_rev: pill_proto::Revision(1),
        }
    }

    fn wiki_candidate(title: &str, flagged: Option<WikiFlag>) -> Candidate {
        let said = Said { title: title.into(), lead: "How the plans are priced".into(), body: "Prices of the plans.".into() };
        let met = Met { shared: 2, titled: true, full_title: false, window: None };
        let hit = CuratedHit {
            kind: "wiki".into(),
            row_id: "wkp_1".into(),
            project: None,
            thread: None,
            role: None,
            path: Some("pricing".into()),
            audience: "project".into(),
            answered_by: None,
            at: 0,
            title: title.into(),
            heading: String::new(),
            body: "Prices of the plans.".into(),
            alias: String::new(),
            rank: -2.0,
            superseded_by: None,
            superseded_by_title: None,
            superseded_by_at: None,
        };
        Candidate { hit, decision: None, said, met, tier: tier("wiki", None), canonical_wiki_flag: flagged.clone(), wiki_flag: flagged }
    }

    /// HM-12: a flagged page's line puts its badge right after its title,
    /// before what it says; a page in order reads as it always did.
    #[test]
    fn a_flagged_pages_line_leads_with_its_badge() {
        assert_eq!(what_of(&wiki_candidate("Pricing", None)), "Pricing: How the plans are priced");
        assert!(!wiki_candidate("Pricing", None).is_flagged());
        let drifted = wiki_candidate("Pricing", Some(flag(true, &["site/pricing/table.tsx"], None)));
        assert!(drifted.is_flagged());
        assert_eq!(what_of(&drifted), "Pricing (needs review; changed: site/pricing/table.tsx): How the plans are priced");
        let stale = wiki_candidate("", Some(flag(false, &[], Some("Pro is $39 now"))));
        assert_eq!(what_of(&stale), "(flagged stale: Pro is $39 now) How the plans are priced");
        // A long title is cut so the badge after it is kept.
        let long = wiki_candidate(&"Pricing ".repeat(30), Some(flag(true, &[], None)));
        let what = what_of(&long);
        let at = what.find("(needs review)").unwrap_or_else(|| panic!("{what}"));
        assert!(at <= FLAGGED_TITLE_BYTES + 1, "{what}");
        // Its words that open with its whole title say it once, after the
        // badge they never repeat it; a word that only starts the same is
        // kept.
        let mut heading = wiki_candidate(&"Pricing ".repeat(10), Some(flag(true, &[], None)));
        heading.said.lead = format!("{}: the plans", "Pricing ".repeat(10).trim());
        assert!(what_of(&heading).ends_with("(needs review): the plans"), "{}", what_of(&heading));
        let mut prefixed = wiki_candidate("Pricing", Some(flag(true, &[], None)));
        prefixed.said.lead = "Pricings of the plans".into();
        assert_eq!(what_of(&prefixed), "Pricing (needs review): Pricings of the plans");
        // A changed flag changes what the line says, so it is told again.
        let fresh = what_of(&wiki_candidate("Pricing", None));
        assert_ne!(fresh, what_of(&drifted));
    }

    /// HM-12: only a word with a `/` names a path: its quotes, brackets,
    /// trailing punctuation and `:<line>` left out, never a link.
    #[test]
    fn a_turn_names_paths_only_with_a_slash() {
        assert!(mentioned_paths("Update the user schema and the pricing table, please.").is_empty());
        let named = mentioned_paths("Edit `schema/user.json:12`, then (pill/crates/hub/src/lib.rs). See https://pill.dev/docs/a and ./web/app/ too: \"site/pricing/table.tsx\"");
        assert_eq!(named, vec!["schema/user.json", "pill/crates/hub/src/lib.rs", "web/app", "site/pricing/table.tsx"]);
        assert!(mentioned_paths("a / b // and ...").is_empty(), "no names, no path");
        assert_eq!(mentioned_paths("schema/user.json schema/user.json").len(), 1);
        assert_eq!(mentioned_paths("Tidy everything under schema/ now"), vec!["schema"], "a folder with its trailing slash");
        // A pasted log of thousands of paths is read for its first few.
        let pasted = (0..5_000).map(|n| format!("logs/run-{n}/out.txt")).collect::<Vec<_>>().join(" ");
        let first = mentioned_paths(&pasted);
        assert_eq!(first.len(), MENTIONED_MOST);
        assert_eq!(first[0], "logs/run-0/out.txt");
        // The thread's own paths: each with a `/`, none it names, within
        // what is left.
        let own = vec!["/srv/repo/schema".to_owned(), "~/notes".to_owned(), "/srv/repo/schema/".to_owned(), "/schema/user.json".to_owned()];
        assert_eq!(ambient_paths(&own, &["schema/user.json".to_owned()]), vec!["srv/repo/schema"]);
        assert!(ambient_paths(&own, &first).is_empty(), "nothing left past the cap");
    }

    /// HM-12: a named path meets a touched one where one is the other,
    /// under it, or ends with it on a `/`; never on a shared prefix of a
    /// name.
    #[test]
    fn named_and_touched_paths_meet_on_whole_names() {
        assert!(paths_meet("schema/user.json", "schema/user.json"));
        assert!(paths_meet("/abs/workspace/schema/user.json", "schema/user.json"));
        assert!(paths_meet("schema/user.json", "/abs/workspace/schema/user.json"));
        assert!(paths_meet("schema", "schema/user.json"), "a folder holds it");
        assert!(paths_meet("./site/pricing/", "site/pricing/table.tsx"));
        assert!(!paths_meet("schema/user.json", "schema/user.json5"));
        assert!(!paths_meet("myschema/user.json", "schema/user.json5"));
        assert!(!paths_meet("abs/xschema/user.json", "schema/user.jso"));
        assert!(!paths_meet("other/user.json", "schema/user.json"));
        assert!(!paths_meet("", "schema/user.json"));
        // A bare name at a project's root meets only itself, never a file
        // of the same name in a folder.
        assert!(paths_meet("Cargo.toml", "Cargo.toml"));
        assert!(!paths_meet("pill/crates/hub/Cargo.toml", "Cargo.toml"));
        assert!(!paths_meet("Cargo.toml", "pill/crates/hub/Cargo.toml"));
        assert!(!paths_meet("origin/main", "main"));
        // A file is a file; a folder holding it is a folder.
        assert_eq!(path_match("srv/app/schema/user.json", "schema/user.json"), Some(PathMatch::File));
        assert_eq!(path_match("schema/user.json/x", "schema/user.json"), Some(PathMatch::File), "within what changed");
        assert_eq!(path_match("schema", "schema/user.json"), Some(PathMatch::Folder));
        assert_eq!(path_match("srv/app/schema", "schema/user.json"), None, "an absolute folder is never matched by its tail");
        assert!(PathMatch::File < PathMatch::Folder, "a file first");
    }

    #[test]
    fn a_told_document_is_not_told_again_until_it_changes_or_waits_long_enough() {
        let mut told = RelevanceTold::default().next_turn(0);
        told.note("decision:dec_1".into(), 7, None, 0);
        told.note("wiki:wk_1".into(), 9, Some("wiki:ops/deploys".into()), 0);
        assert_eq!(told.ids(), ["decision:dec_1", "wiki:wk_1", "wiki:ops/deploys"].into_iter().map(String::from).collect());
        let next = told.next_turn(60_000);
        assert!(next.holds("decision:dec_1", 7), "unchanged, a minute later");
        assert!(!next.holds("decision:dec_1", 8), "changed since");
        assert!(told.next_turn(RETELL_AFTER_MS).is_empty(), "past the cooldown");
        let mut many = told.clone();
        for _ in 0..RETELL_AFTER_TURNS {
            many = many.next_turn(1_000);
        }
        assert!(many.is_empty(), "past as many turns");
        let mut full = RelevanceTold::default();
        for n in 0..(TOLD_MOST as i64 + 5) {
            full.note(format!("decision:dec_{n}"), 1, None, n);
        }
        assert_eq!(full.docs.len(), TOLD_MOST);
        assert!(!full.docs.contains_key("decision:dec_0"), "the oldest goes first");
    }

    /// HM-12 P3-3a: drift reads the thread's own project's flagged pages
    /// alone. Another project's page flagged by the very same path is
    /// never found; the own project's is found as before, by the file a
    /// turn names, a folder it names, or a path of the thread's own; an
    /// unflagged, archived or older page never; no path at all, nothing.
    #[test]
    fn drift_finds_only_the_own_projects_flagged_pages() {
        use pill_proto::command::*;
        use pill_proto::*;
        use pill_record::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let now: Millis = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap_or_else(|err| panic!("c{n}: {err:?}"))
        };
        let mut project = |store: &mut SqliteStore, name: &str| -> ProjectId {
            match send(store, Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).output {
                Output::Created { row } => row.id.parse().unwrap(),
                other => panic!("{other:?}"),
            }
        };
        let (own, other) = (project(&mut store, "Accounts"), project(&mut store, "Vault"));
        let watching = |project: &ProjectId, slug: &str, watched: &str| {
            Command::WikiWrite(WikiWrite {
                project: Some(project.clone()),
                slug: slug.into(),
                title: Some(format!("The {slug}")),
                summary: Some("A page".into()),
                body: "Words.".into(),
                watch_paths: Some(vec![watched.into()]),
                ..Default::default()
            })
        };
        for (project, slug, watched) in [(&own, "accounts", "schema"), (&own, "archived", "schema"), (&own, "other-files", "web"), (&other, "vault-accounts", "schema")] {
            send(&mut store, watching(project, slug, watched));
        }
        for project in [&own, &other] {
            send(&mut store, Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: Some(project.clone()), paths: vec!["schema/user.json".into()], repo: None, commit: None }));
        }
        send(&mut store, Command::WikiArchive(WikiOnPage { project: Some(own.clone()), contact: None, slug: "archived".into() }));
        let flagged = store.all::<WikiPage>().unwrap().into_iter().filter(|page| page.needs_review).count();
        assert_eq!(flagged, 3, "the vault's and the archived page are flagged too");

        let found = |store: &SqliteStore, named: &[&str], ambient: &[&str], since: Millis| {
            let owned = |paths: &[&str]| paths.iter().map(|p| norm_path(p)).collect::<Vec<_>>();
            drifted_pages(store, &own, since, &owned(named), &owned(ambient)).unwrap().into_iter().map(|(page, how)| (page.slug, how)).collect::<Vec<_>>()
        };
        let accounts = |how| vec![("accounts".to_owned(), how)];
        assert_eq!(found(&store, &["/srv/app/schema/user.json"], &[], 0), accounts(PathMatch::File));
        assert_eq!(found(&store, &["schema"], &[], 0), accounts(PathMatch::Folder));
        assert_eq!(found(&store, &[], &["schema/user.json"], 0), accounts(PathMatch::File));
        assert_eq!(found(&store, &[], &["schema"], 0), Vec::new(), "a folder of the thread's own finds nothing");
        // Marked in a repository, the page is found by the same paths.
        send(&mut store, Command::WikiClearReview(WikiClearReview { project: Some(own.clone()), slug: Some("accounts".into()), ..Default::default() }));
        send(&mut store, Command::WikiCheckWatchPaths(WikiCheckWatchPaths { project: Some(own.clone()), paths: vec!["schema/user.json".into()], repo: Some("Acme/API".into()), commit: None }));
        let marks = |named: &[&str], ambient: &[&str]| {
            let owned = |paths: &[&str]| paths.iter().map(|p| norm_path(p)).collect::<Vec<_>>();
            drifted_pages(&store, &own, 0, &owned(named), &owned(ambient)).unwrap().into_iter().map(|(page, how)| (page.review_paths, how)).collect::<Vec<_>>()
        };
        let marked = |how| vec![(vec!["acme/api:schema/user.json".to_owned()], how)];
        assert_eq!(marks(&["/srv/app/schema/user.json"], &[]), marked(PathMatch::File));
        assert_eq!(marks(&["schema"], &[]), marked(PathMatch::Folder));
        assert_eq!(marks(&[], &["schema/user.json"]), marked(PathMatch::File));
        assert_eq!(found(&store, &["other/user.json"], &["web/app.tsx"], 0), Vec::new());
        assert_eq!(found(&store, &[], &[], 0), Vec::new());
        assert_eq!(found(&store, &["schema/user.json"], &[], now + 1), Vec::new(), "older than its memory");
        // The vault's own thread finds its page by the same path, and only it.
        let vault = drifted_pages(&store, &other, 0, &["schema/user.json".to_owned()], &[]).unwrap();
        assert_eq!(vault.iter().map(|(page, _)| (page.slug.as_str(), page.project.as_ref())).collect::<Vec<_>>(), vec![("vault-accounts", Some(&other))]);
    }

    /// HM-13 R1: a word of four letters or more is said in any of its
    /// forms, both ways, as `curated_fts` matches it; a word asked as it is
    /// still starts a word; one asked inflected never finds a word its
    /// stem only starts; three letters stay whole.
    #[test]
    fn a_word_is_said_in_any_of_its_forms_both_ways() {
        for (said, term) in [
            ("rendering", "render"),
            ("render", "rendering"),
            ("scheduled", "schedule"),
            ("schedule", "scheduled"),
            ("configuring", "configure"),
            ("configure", "configuring"),
            ("policies", "policy"),
            ("authentication", "auth"),
            ("passed", "pass"),
        ] {
            assert!(says(&words_of(said), term), "{term} in {said}");
        }
        assert!(!says(&words_of("Rotate the password"), "passed"), "never a word its stem only starts");
        assert!(!says(&words_of("Rotate the openai key"), "opened"));
        assert!(!says(&words_of("Install offline"), "ins") && !says(&words_of("Install offline"), "off"), "three letters stay whole");
        assert!(says(&words_of("failed jobs"), "job"));
        assert!(!says(&words_of("version 160"), "16"), "a number whole");
    }

    /// HM-13 R2: a concise document whose whole title of two words or more
    /// a long turn says (in any of their forms) passes with three of the
    /// turn's words; part of its title, or a one-word title, is still
    /// asked for four.
    #[test]
    fn a_concise_documents_whole_title_passes_a_long_turn_with_three_words() {
        let turn = terms("We rendered the mobile dashboard yesterday; refactor the routing, caching and auth middleware before the billing export release");
        assert!(turn.len() >= 9, "{turn:?}");
        let body = "Render the dashboard on the server for phones.";
        let concise = Said { title: "Mobile rendering".into(), lead: String::new(), body: body.into() };
        let met = meet(&concise, &turn);
        assert!(met.full_title && met.titled && met.shared == FULL_TITLE_SHARED, "{met:?}");
        assert!(passes_floor(&turn, &met), "{met:?}");
        let partial = Said { title: "Mobile payments".into(), lead: String::new(), body: body.into() };
        let met = meet(&partial, &turn);
        assert!(!met.full_title && met.shared == 3 && !passes_floor(&turn, &met), "{met:?}");
        let one_word = Said { title: "Rendering".into(), lead: String::new(), body: "The mobile dashboard on the server.".into() };
        let met = meet(&one_word, &turn);
        assert!(!met.full_title && met.shared == 3 && !passes_floor(&turn, &met), "{met:?}");
        let unrelated = Said { title: "Ledger nightly settlement".into(), lead: String::new(), body: "Balances settle nightly.".into() };
        let met = meet(&unrelated, &terms("Mobile rendering"));
        assert!(!met.full_title && !passes_floor(&terms("Mobile rendering"), &met), "{met:?}");
        // As the floor reads it: three with the whole title, never two.
        let full = |shared| Met { shared, titled: true, full_title: true, window: None };
        let n = |count: usize| (0..count).map(|i| format!("word{i}")).collect::<Vec<_>>();
        assert!(passes_floor(&n(32), &full(3)));
        assert!(!passes_floor(&n(32), &full(2)));
        assert!(!passes_floor(&n(32), &Met { full_title: false, ..full(3) }));
        assert!(!meet(&concise, &[]).full_title, "no words, no title said");
        // HM-13 P2-2: a title word is matched as the turn's words are
        // matched against it, never as the start of a turn's word.
        let prefixes = terms("username validation and database migration: retention for exports and backups, audit trail, encryption keys and quotas");
        assert!(prefixes.len() >= 9, "{prefixes:?}");
        let user_data = Said { title: "User data".into(), lead: String::new(), body: "Validation of exports and backups runs nightly.".into() };
        let met = meet(&user_data, &prefixes);
        assert!(met.shared == 3 && !met.titled && !met.full_title, "{met:?}");
        assert!(!passes_floor(&prefixes, &met), "{met:?}");
    }

    /// HM-13 Review 1 P1-1: every word that started a document's word
    /// before still does (`setting`: `settings`, `provide`: `provider`),
    /// as `curated_fts` found it; a one-word turn still finds its page.
    #[test]
    fn a_word_still_starts_a_longer_word_as_curated_fts_finds_it() {
        for (said, term) in [("settings", "setting"), ("provider", "provide"), ("server", "serve"), ("browser", "browse"), ("parser", "parse"), ("scheduler", "schedule"), ("warnings", "warning"), ("management", "manage")] {
            assert!(says(&words_of(said), term), "{term} in {said}");
        }
        let turn = terms("settings");
        assert_eq!(turn, vec!["setting".to_owned()]);
        let page = Said { title: "Settings".into(), lead: String::new(), body: "Settings has four tabs.".into() };
        let met = meet(&page, &turn);
        assert!(met.titled && passes_floor(&turn, &met), "{met:?}");
        let turn = terms("The settings tabs overflow on mobile");
        let layout = Said { title: "Settings layout".into(), lead: String::new(), body: "Settings has four tabs.".into() };
        let met = meet(&layout, &turn);
        assert!(met.titled && met.shared == 2 && passes_floor(&turn, &met), "{met:?}");
    }

    /// HM-13 Review 1 P2-1: an inflected filler word a turn says
    /// (`checked`, `needed`) never finds the bare filler word a document
    /// says (`check`, `need`): an unrelated turn is told nothing.
    #[test]
    fn an_inflected_filler_word_never_finds_its_bare_form() {
        assert!(!says(&words_of("Check with the owner"), "checked"));
        assert!(!says(&words_of("Need sign-off"), "needed"));
        assert!(says(&words_of("checked twice"), "checked"), "itself still");
        let turn = terms("I checked the CI logs and needed to look at the flaky test");
        let decision = Said { title: "Need sign-off before spending".into(), lead: String::new(), body: "Check with the owner, log the cost and wait for a yes before spending.".into() };
        let met = meet(&decision, &turn);
        assert!(!met.titled && !met.full_title, "{met:?}");
        assert!(!passes_floor(&turn, &met), "{met:?}");
    }

    /// HM-13 follow-up P2-R2-1: `says` stems its term once, and finds
    /// exactly what it found stemming it for every word
    /// (`starts_with || (!FILLER && says_term)`).
    #[test]
    fn a_term_stemmed_once_says_what_it_said_stemmed_per_word() {
        let said = words_of(
            "Rendering scheduled releases: the scheduler stalls, passwords pass, policies apply, settings and warnings, \
             findings found, cancelled cancels, running runtime, opened openai, checked check, needed need, helping help, \
             telling tell, saying say, giving give, savings save, buildings build, logged login, applied application",
        );
        let per_word = |words: &[String], term: &str| {
            let whole = term.chars().count() <= 3 || term.chars().all(|c| c.is_ascii_digit());
            words.iter().any(|w| {
                if whole {
                    w == term || pill_record::inflect::plural_stem(w) == term
                } else {
                    w.starts_with(term) || (!FILLER.contains(&w.as_str()) && pill_record::inflect::says_term(w, term))
                }
            })
        };
        let asked: Vec<String> = said.iter().map(|w| pill_record::inflect::plural_stem(w)).chain(["render", "schedule", "stalling", "passed", "configure", "warned", "finding", "helped", "tells", "says", "gave", "saving", "building", "logging", "applying", "16", "run"].map(String::from)).collect();
        for term in &asked {
            for word in &said {
                let one = std::slice::from_ref(word);
                assert_eq!(says(one, term), per_word(one, term), "`{term}` in `{word}`");
            }
            assert_eq!(says(&said, term), per_word(&said, term), "{term}");
        }
    }

    /// HM-13 follow-up Mn-1: an inflected turn word (`finding`, `helping`,
    /// `telling`, `giving`, `saying`) never finds the bare stopword verb a
    /// document says; `ask` stays a word of the domain.
    #[test]
    fn an_inflected_turn_word_never_finds_a_bare_stopword_verb() {
        for (said, term) in [("find", "finding"), ("help", "helping"), ("tell", "telling"), ("give", "giving"), ("say", "saying"), ("help", "helped"), ("tell", "telled")] {
            assert!(!says(&words_of(&format!("Please {said} the owner")), term), "`{term}` finds `{said}`");
            assert!(says(&words_of(&format!("{term} twice")), term), "`{term}` still finds itself");
        }
        assert!(says(&words_of("Ask the owner first"), "asking"), "`ask` is a word of the domain");
        for verb in ["find", "give", "help", "tell", "say"] {
            assert!(!meaningful_terms(&format!("{verb} the billing export")).iter().any(|t| t == verb), "{verb}");
        }
    }

    /// HM-13 follow-up (pre-existing): an `-ing` noun's plural is said as
    /// its singular is, both ways (`warned` finds `warnings`, `findings`
    /// finds `finding`), never a word its stem only starts.
    #[test]
    fn an_ing_nouns_plural_is_said_as_its_singular() {
        for (said, term) in [("warnings", "warned"), ("warnings", "warn"), ("buildings", "build"), ("savings", "saving"), ("warned", "warning"), ("finding", "finding")] {
            assert!(says(&words_of(said), &pill_record::inflect::plural_stem(term)), "{term} in {said}");
        }
        let turn = terms("findings settings warnings");
        assert_eq!(turn, vec!["finding".to_owned(), "setting".to_owned(), "warning".to_owned()]);
        assert!(!says(&words_of("The finder and setup"), "finding") && !says(&words_of("The finder and setup"), "setting"));
        assert!(!says(&words_of("Set the price"), "setting"), "never a bare filler word");
    }

    fn flagged_page(n: u8, at: Millis) -> WikiPage {
        WikiPage {
            id: pill_proto::WikiPageId::parse(&format!("wk_01JD00000000000000000000{n:02}")).unwrap(),
            slug: format!("page-{n}"),
            needs_review: true,
            review_paths: vec!["schema/user.json".into()],
            updated_at: at,
            ..blank_page()
        }
    }

    /// HM-13 R3 (HM-12 P3-1): a page a file found is told before one a
    /// folder found, however much newer that one is, and both before any
    /// page found by its words.
    #[test]
    fn a_page_a_file_found_ranks_before_one_a_folder_found_whatever_their_age() {
        let terms = meaningful_terms("Bump the version field");
        let named = ["schema/user.json".to_owned()];
        let by_file = drifted_candidate(flagged_page(1, 1), &terms, &named, PathMatch::File);
        let by_folder = drifted_candidate(flagged_page(2, 9_000), &terms, &named, PathMatch::Folder);
        let mut by_words = wiki_candidate("Pricing", None);
        by_words.hit.at = 90_000;
        by_words.hit.rank = -1.0e300;
        assert!(by_folder.hit.rank < by_words.hit.rank && by_file.hit.rank < by_folder.hit.rank);
        let mut all = [by_words, by_folder, by_file];
        all.sort_by(by_rank);
        assert_eq!(all.iter().map(|c| c.hit.path.clone().unwrap()).collect::<Vec<_>>(), vec!["page-1", "page-2", "pricing"]);
        // Within a class, the newest first.
        let mut files = [drifted_candidate(flagged_page(1, 1), &terms, &named, PathMatch::File), drifted_candidate(flagged_page(3, 5), &terms, &named, PathMatch::File)];
        files.sort_by(by_rank);
        assert_eq!(files[0].hit.path.as_deref(), Some("page-3"));
    }

    /// HM-13 R4 (HM-12 P3-2): a flagged page's line names first the touched
    /// path the turn names, yet it is noted as told the same whichever it
    /// names (its touched paths newest first), so an unchanged page is not
    /// told again; a newly touched path or reason makes it new.
    #[test]
    fn a_flagged_page_is_noted_the_same_whichever_touched_path_a_turn_names() {
        let page = WikiPage { review_paths: vec!["schema/user.json".into(), "schema/account.json".into()], ..flagged_page(1, 0) };
        let terms = meaningful_terms("Bump the version field");
        let told = |page: &WikiPage, named: &[&str]| {
            let named: Vec<String> = named.iter().map(|p| (*p).to_owned()).collect();
            let candidate = drifted_candidate(page.clone(), &terms, &named, PathMatch::File);
            let line = line_of(&candidate, "wiki page-1".into(), 0);
            (line.what.clone(), print_of(&candidate, &line))
        };
        let (user, user_print) = told(&page, &["schema/user.json"]);
        let (account, account_print) = told(&page, &["srv/app/schema/account.json"]);
        let (none, none_print) = told(&page, &[]);
        assert!(user.contains("(needs review; changed: schema/user.json, schema/account.json)"), "{user}");
        assert!(account.contains("(needs review; changed: schema/account.json, schema/user.json)"), "{account}");
        assert_eq!(account, none, "newest first, as no path named");
        assert_eq!(user_print, account_print, "whichever touched path is named");
        assert_eq!(user_print, none_print);
        let touched = WikiPage { review_paths: vec!["schema/user.json".into(), "schema/account.json".into(), "schema/locale.json".into()], ..page.clone() };
        assert_ne!(told(&touched, &["schema/user.json"]).1, user_print, "a newly touched path");
        let said = WikiPage { stale_reason: Some("The users table gained a column".into()), ..page.clone() };
        assert_ne!(told(&said, &["schema/user.json"]).1, user_print, "a reason given");
        // A page in order is noted by what its line says, as before.
        let plain = wiki_candidate("Pricing", None);
        let line = line_of(&plain, "wiki pricing".into(), 0);
        assert_eq!(print_of(&plain, &line), pill_proto::fnv1a64(format!("{}\u{1f}{}\u{1f}{}", line.lead, line.what, line.source).as_bytes()));
    }

    /// HM-13 follow-up M2: a flagged page of many sections, each naming a
    /// touched file, is told by the section the turn's path names, yet
    /// noted the same whichever section that is (its summary in place of
    /// its window); a changed summary or flag still makes it new, and a
    /// page in order is still noted by the window it was told.
    #[test]
    fn a_flagged_page_is_noted_the_same_whichever_section_a_turn_names() {
        let page = WikiPage {
            title: "Schemas".into(),
            summary: "How the schemas are kept".into(),
            body: "## Users\nThe user schema keeps its version field in schema/user.json.\n## Accounts\nThe account schema keeps its locale field in schema/account.json.".into(),
            review_paths: vec!["schema/user.json".into(), "schema/account.json".into()],
            ..flagged_page(1, 0)
        };
        let told = |page: &WikiPage, query: &str| {
            let named = mentioned_paths(query);
            let candidate = drifted_candidate(page.clone(), &meaningful_terms(query), &named, PathMatch::File);
            let line = line_of(&candidate, "wiki page-1".into(), 0);
            (line.what.clone(), print_of(&candidate, &line))
        };
        let (user, user_print) = told(&page, "Bump the version field in schema/user.json");
        let (account, account_print) = told(&page, "Rename the locale field in schema/account.json");
        assert!(user.contains("version field") && !user.contains("locale"), "{user}");
        assert!(account.contains("locale field") && !account.contains("version"), "{account}");
        assert_eq!(user_print, account_print, "whichever section the turn names");
        let resummed = WikiPage { summary: "How the schemas are versioned".into(), ..page.clone() };
        assert_ne!(told(&resummed, "Bump the version field in schema/user.json").1, user_print, "a changed summary");
        let touched = WikiPage { review_paths: vec!["schema/user.json".into(), "schema/account.json".into(), "schema/locale.json".into()], ..page.clone() };
        assert_ne!(told(&touched, "Bump the version field in schema/user.json").1, user_print, "a newly touched path");
        // A page in order: its window is what it told, and noted.
        let mut plain = wiki_candidate("Pricing", None);
        plain.met.window = Some("## Plans\nPro is $39".into());
        let line = line_of(&plain, "wiki pricing".into(), 0);
        assert!(line.what.contains("Pro is $39"), "{}", line.what);
        assert_eq!(print_of(&plain, &line), pill_proto::fnv1a64(format!("{}\u{1f}{}\u{1f}{}", line.lead, line.what, line.source).as_bytes()));
    }

    /// HM-13 R5 (HM-12 P3-3b): a decision's title, statement and rationale
    /// and a rule's title and text, read straight from the record, are
    /// matched and told secret-redacted: never a token whole.
    #[test]
    fn a_decisions_and_a_rules_secrets_are_never_matched_or_told() {
        const GH: &str = "ghp_0123456789abcdefghijABCDEFGHIJ";
        const SK: &str = "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv";
        let row = DecisionRow { retention_sources: Default::default(),
            id: pill_proto::DecisionId::parse("dec_01JD0000000000000000000001").unwrap(),
            project: pill_proto::ProjectId::parse("prj_01JD0000000000000000000099").unwrap(),
            title: format!("Rotate the model key {SK}"),
            statement: format!("Deploy with GITHUB_TOKEN={GH} from the vault"),
            rationale: Some(format!("The old key {SK} leaked")),
            thread: None,
            message_id: None,
            source_seq: None,
            decided_by: DecisionAuthor::Owner,
            status: DecisionStatus::Active,
            supersedes: None,
            superseded_by: None,
            at: 0,
            updated_at: 0,
            rev: pill_proto::Revision::ZERO,
            created_rev: pill_proto::Revision::ZERO,
        };
        let (d, said) = decision_said(row);
        let mut candidate = wiki_candidate("", None);
        candidate.hit.kind = "decision".into();
        candidate.decision = Some(d.clone());
        candidate.said = said.clone();
        let what = what_of(&candidate);
        assert!(what.starts_with("Rotate the model key ") && what.contains("Deploy with GITHUB_TOKEN="), "{what}");
        let rule = rule_said(&format!("Key {SK}"), &format!("Never commit {GH}; db password: hunter2hunter2"));
        for text in [&said.title, &said.body, &d.title, &d.statement, d.rationale.as_ref().unwrap(), &what, &rule.title, &rule.body] {
            for secret in [GH, SK, "hunter2hunter2"] {
                assert!(!text.contains(secret), "{secret} kept: {text}");
            }
        }
        assert!(what.contains(pill_record::redact::TOKEN) || what.contains(pill_record::redact::VALUE), "{what}");
        assert!(rule.body.starts_with("Never commit "), "{rule:?}");
        // Words without a secret are as written, and still matched.
        let (_, plain) = decision_said(DecisionRow { title: "Mobile rendering".into(), statement: "Render on the server.".into(), rationale: None, ..d });
        assert_eq!(plain.title, "Mobile rendering");
        assert!(meet(&plain, &terms("rendered mobile")).full_title);
    }

    // ------------------------------------- repeated question (PB-4C)

    /// A workspace of one member and two projects, threads opened in them
    /// with a first message, for the repeated-question tests.
    struct Asking {
        store: SqliteStore,
        me: Actor,
        n: usize,
        now: Millis,
        own: ProjectId,
        other: ProjectId,
    }

    impl Asking {
        fn new() -> Asking {
            use pill_proto::command::*;
            use pill_proto::*;
            use pill_record::RecordStore;
            let mut store = SqliteStore::in_memory().unwrap();
            let now: Millis = 1_800_000_000_000;
            let member = store.init("A workspace", "The owner", now).unwrap();
            let me = Actor::Member { member };
            let mut made = Vec::new();
            for (n, name) in ["Storehouse", "Elsewhere"].into_iter().enumerate() {
                let command = Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None });
                // Made a month before, so a thread made a week before is in it.
                match store.apply(&Envelope::new(format!("p{n}"), me.clone(), command), now - 30 * 24 * 60 * 60 * 1000).unwrap().output {
                    Output::Created { row } => made.push(row.id.parse::<ProjectId>().unwrap()),
                    other => panic!("{other:?}"),
                }
            }
            let other = made.pop().unwrap();
            let own = made.pop().unwrap();
            Asking { store, me, n: 0, now, own, other }
        }

        fn apply(&mut self, by: Actor, command: pill_proto::Command, at: Millis) -> pill_proto::Output {
            use pill_record::RecordStore;
            self.n += 1;
            let n = self.n;
            self.store.apply(&pill_proto::Envelope::new(format!("c{n}"), by, command), at).unwrap_or_else(|err| panic!("c{n}: {err:?}")).output
        }

        /// A thread `by` opens in `project` at `at`, and `by` writes in it.
        fn opened_by(&mut self, by: Actor, project: &ProjectId, asked: &str, at: Millis) -> ThreadId {
            let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "project": project, "title": "" })).unwrap();
            let id: ThreadId = match self.apply(by.clone(), pill_proto::Command::ThreadCreate(create), at) {
                pill_proto::Output::Created { row } => row.id.parse().unwrap(),
                other => panic!("{other:?}"),
            };
            self.say(by, &id, asked, at);
            id
        }

        /// A thread the member opens in `project` now, asking `asked`.
        fn opened(&mut self, project: &ProjectId, asked: &str) -> ThreadId {
            let (me, now) = (self.me.clone(), self.now);
            self.opened_by(me, project, asked, now)
        }

        fn say(&mut self, by: Actor, thread: &ThreadId, text: &str, at: Millis) {
            let send = pill_proto::Command::ThreadSend(pill_proto::command::ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None });
            self.apply(by, send, at);
        }

        fn row(&self, thread: &ThreadId) -> Thread {
            self.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
        }

        /// What the member's own turn of `thread` asking `asked` is told,
        /// after `before`.
        fn told(&self, thread: &ThreadId, asked: &str, before: &RelevanceTold) -> TurnRelevance {
            let mut row = self.row(thread);
            row.turn_by = Some(self.me.clone());
            self.told_row(&row, asked, before)
        }

        /// What a turn of `row`, as it stands, asking `asked` is told.
        fn told_row(&self, row: &Thread, asked: &str, before: &RelevanceTold) -> TurnRelevance {
            build_turn_relevance_block_in(&[], &self.store, row, asked, None, before, self.now)
        }
    }

    fn repeat_line(turn: &TurnRelevance) -> Option<&str> {
        turn.text.as_deref().and_then(|text| text.lines().find(|line| line.starts_with(&format!("- {REPEAT_LEAD}: "))))
    }

    /// PB-4C: a question in other words is still the same question; a
    /// question about something else, or sharing one word, is not.
    #[test]
    fn a_question_in_other_words_asks_alike_and_one_shared_word_never_does() {
        let asked = Ask::of("humidity readings from greenhouse sensors");
        assert!(asks_alike(&asked, "what are the greenhouse sensors saying about humidity"));
        assert!(asks_alike(&asked, "Greenhouse: which sensors show high humidity?"));
        assert!(!asks_alike(&asked, "draft the quarterly newsletter copy"));
        assert!(!asks_alike(&asked, "the greenhouse door hinge is broken"), "one shared word");
        assert!(!asks_alike(&asked, "sensors"), "a question of one word asks nothing alike");
        assert!(!asks_alike(&Ask::of("sensors"), "humidity sensors in the greenhouse"), "nor does a turn of one");
    }

    /// F5-2: one rundown asked on three days, each in other words, is one
    /// question where a verb and its `-ment` noun are the words they share
    /// (`shipments`, `shipping`); never by a word that only looks so.
    #[test]
    fn a_rundown_in_other_words_asks_alike_by_a_verb_and_its_noun() {
        let days = [
            "Which warehouse bins are short, and are any shipments stuck at the port?",
            "Warehouse bins once more, shipping delays listed at the top",
            "Same warehouse summary: short bins, then whatever has not shipped",
        ];
        for (i, a) in days.iter().enumerate() {
            for (j, b) in days.iter().enumerate().filter(|(j, _)| *j != i) {
                assert!(asks_alike(&Ask::of(a), b), "day {} / day {}: {a} / {b}", i + 1, j + 1);
            }
        }
        // The noun and its verb are what link the first two: neither does without.
        assert!(!asks_alike(&Ask::of(days[0]), &days[1].replace("shipping", "loading")));
        assert!(!asks_alike(&Ask::of(&days[0].replace("shipments", "pallets")), days[1]));
        assert!(!asks_alike(&Ask::of("which trains departed late"), "late department budget review"), "`department` is no form of `depart`");
        assert!(!asks_alike(&Ask::of("late department budget review"), "which trains departed late"));
    }

    /// HiveBench R7 S09: asks that share only a label they open with (a
    /// ticket's, a bench's tag) ask nothing alike; the same question under
    /// the same label still does, and so does one that differs from it only
    /// in a detail.
    #[test]
    fn a_shared_template_is_not_a_repeated_question() {
        // S09's unrelated threads, tagged as the bench tags them: before,
        // six of their ten words were the tag's and "one line". U1..U15,
        // so `U1` and `U12` are one label too.
        let tagged = |n: usize, asked: &str| format!("HB-S09-50-thread-noise-stress-U{n}: {asked}. One line.");
        let s09 = [
            "explain what Saturn's rings are mostly made of",
            "describe how ferns reproduce without seeds",
            "why does risotto need constant stirring on the stove",
            "name a classic chess opening for beginners playing white",
            "what distinguishes a serif typeface from a grotesque",
            "which knot do sailors tie to secure a mooring",
            "how do cumulus clouds form on a warm afternoon",
            "list the opening folds of a paper origami crane",
            "why woodworkers prefer dovetail joints for drawers",
            "how hexagonal basalt columns form as lava solidifies",
            "what the honeybee waggle dance tells nestmates",
            "why violin bows use horsehair and rosin",
            "what causes icebergs to break off tidewater glaciers",
            "how a sourdough starter keeps wild yeast alive",
            "describe the syllable pattern of a classic Japanese haiku",
        ];
        for (i, a) in s09.iter().enumerate() {
            let mine = Ask::of(&tagged(i + 1, a));
            assert!(asks_alike(&mine, &tagged(i + 1, a)), "U{} asks itself", i + 1);
            for (j, b) in s09.iter().enumerate().filter(|(j, _)| *j != i) {
                assert!(!asks_alike(&mine, &tagged(j + 1, b)), "U{} vs U{}: {a} / {b}", i + 1, j + 1);
            }
        }
        assert!(asks_alike(&Ask::of("HB-S09-50-thread-noise-stress-U1: humidity readings from greenhouse sensors"), "HB-S09-50-thread-noise-stress-U12: which greenhouse sensors show high humidity"));
        // A ticket's label a member pastes.
        let ticket = Ask::of("Ticket 4812 Acme Corp: how do we reset a customer's password");
        assert!(!asks_alike(&ticket, "Ticket 4813 Acme Corp: what is the refund policy for annual plans"));
        // The same question under the same label, in other words.
        assert!(asks_alike(&ticket, "Ticket 4815 Acme Corp: customer password reset steps"));
        // The same question twice, or with a detail apart: still alike.
        assert!(asks_alike(&Ask::of("reset the admin password on iphone"), "reset the admin password on android"));
        assert!(asks_alike(&Ask::of("Acme: reset the admin password on iphone"), "Acme: reset the admin password on android"));
        assert!(asks_alike(&Ask::of("rotate the AWS keys for prod"), "rotate the AWS keys for prod"));
        assert!(asks_alike(&Ask::of("Acme: rotate the AWS access keys for prod"), "Acme: please rotate AWS access keys in staging"));
    }

    /// Review 1 (P2-1): questions that open with the same words but no
    /// label, each with context of its own past them, are weighed whole and
    /// still ask alike; a URL's colon is never a label.
    #[test]
    fn a_shared_question_stem_without_a_label_still_asks_alike() {
        let pairs = [
            ("why is the greenhouse humidity sensor reporting zero since yesterday morning", "why is the greenhouse humidity sensor reporting zero after the firmware update"),
            ("rotate the AWS access keys for the prod billing account", "rotate the AWS access keys before the staging deploy window"),
            ("fix the login redirect loop on iOS Safari private mode", "fix the login redirect loop on Android Chrome incognito tabs"),
            ("migrate the invoices table to Postgres partitioning by month", "migrate the invoices table to Postgres keeping the legacy views working"),
            ("check https://example.com/api failing since yesterday morning", "check https://example.com/api failing after firmware deploy"),
        ];
        for (a, b) in pairs {
            assert!(asks_alike(&Ask::of(a), b), "{a} / {b}");
            assert!(asks_alike(&Ask::of(b), a), "{b} / {a}");
        }
    }

    /// A label is what an ask opens with up to `: `, ` — ` or ` | `, early
    /// on: never a URL's or a time's colon, a colon past the first
    /// characters, or an opening of no word.
    #[test]
    fn an_opening_label_ends_at_a_clear_delimiter() {
        let label = |text: &str| opening_label(text).map(|(label, rest)| (label.join(" "), rest.trim().to_owned()));
        let some = |l: &str, r: &str| Some((l.to_owned(), r.to_owned()));
        assert_eq!(label("Ticket 4812 Acme Corp: reset password"), some("ticket 4812 acme corp", "reset password"));
        assert_eq!(label("HB-S09-U12: why"), some("hb s09 u12", "why"));
        assert_eq!(label("Acme — rotate keys"), some("acme", "rotate keys"));
        assert_eq!(label("Acme | rotate keys"), some("acme", "rotate keys"));
        assert_eq!(label("Acme:"), some("acme", ""));
        assert_eq!(label("check https://example.com/api failing"), None);
        assert_eq!(label("meet at 10:30 tomorrow"), None);
        assert_eq!(label("a—b|c"), None, "no space round a dash or bar");
        assert_eq!(label(": nothing before it"), None);
        assert_eq!(label(&format!("{}: past the opening", "word ".repeat(20))), None);
        assert_eq!(label("Überprüfung des Zählers: läuft"), some("überprüfung des zählers", "läuft"), "UTF-8 safe");
        assert!(labels_match(&["ticket".to_string(), "4812".to_string()], &["ticket".to_string(), "4813".to_string()]));
        assert!(labels_match(&["u1".to_string()], &["u12".to_string()]));
        assert!(!labels_match(&["acme".to_string()], &["globex".to_string()]));
        assert!(!labels_match(&["acme".to_string()], &["acme".to_string(), "corp".to_string()]));
    }

    /// Review 2 (N1): a label both asks open with leaves too little past
    /// it, under [`SHARED_FEWEST`] meaningful words in either, and the two
    /// ask nothing alike, the same text twice included; the same asks
    /// with no label are weighed whole.
    #[test]
    fn a_shared_label_with_a_remainder_of_one_word_asks_nothing_alike() {
        assert!(!asks_alike(&Ask::of("Acme Corp billing: refunds"), "Acme Corp billing: refunds"));
        assert!(!asks_alike(&Ask::of("Acme Corp billing: refunds"), "Acme Corp billing: annual enterprise refunds"), "1 vs 3");
        assert!(!asks_alike(&Ask::of("Acme Corp billing: annual enterprise refunds"), "Acme Corp billing: refunds"), "3 vs 1");
        assert!(!asks_alike(&Ask::of("Admin password reset: iphone"), "Admin password reset: android"));
        assert!(asks_alike(&Ask::of("reset the admin password on iphone"), "reset the admin password on android"));
    }

    /// Review 2 (N2): a label of no meaningful word (`Question:`, `Help:`)
    /// is no label: the asks are weighed whole, against the fewer words.
    #[test]
    fn a_label_of_no_meaningful_word_is_weighed_whole() {
        assert_eq!(opening_label("Question: how do I rotate keys"), None);
        assert_eq!(opening_label("Help: rotate keys"), None);
        assert_eq!(opening_label("Question - how do I rotate keys"), None);
        let (a, b) = ("Question: how do I rotate the AWS access keys", "Question: rotating AWS access keys for the prod billing account before the staging deploy window");
        assert!(asks_alike(&Ask::of(a), b), "{a} / {b}");
        assert!(asks_alike(&Ask::of(b), a), "{b} / {a}");
    }

    /// Review 2 (N3): a leading `[…]` tag, or a label closed by a spaced
    /// ` - ` or ` – `, is set aside as `: ` is; a dash inside a word never
    /// closes one, nor does a bracket not closed, nested, empty, run on
    /// into a word, of no meaningful word, or past the opening.
    #[test]
    fn a_bracket_tag_or_a_spaced_dash_closes_a_label() {
        let label = |text: &str| opening_label(text).map(|(label, rest)| (label.join(" "), rest.trim().to_owned()));
        let some = |l: &str, r: &str| Some((l.to_owned(), r.to_owned()));
        assert_eq!(label("[Ticket 4812] reset password"), some("ticket 4812", "reset password"));
        assert_eq!(label("  [HB-S09-U1] why"), some("hb s09 u1", "why"));
        assert_eq!(label("[Ticket 4812]"), some("ticket 4812", ""));
        assert_eq!(label("HB-S09-50-thread-noise-stress-U3 - why ferns"), some("hb s09 50 thread noise stress u3", "why ferns"));
        assert_eq!(label("HB-S09-50-thread-noise-stress-U3 \u{2013} why ferns"), some("hb s09 50 thread noise stress u3", "why ferns"));
        assert_eq!(label("Acme Corp - rotate keys: now"), some("acme corp", "rotate keys: now"), "the first delimiter closes it");
        assert_eq!(label("foo-bar baz"), None);
        assert_eq!(label("a mid-session cache drop since yesterday"), None);
        assert_eq!(label("[foo]bar"), None);
        assert_eq!(label("[unclosed tag and a question"), None);
        assert_eq!(label("[] empty"), None);
        assert_eq!(label("[Question] how do I rotate keys"), None);
        assert_eq!(label("[nested [tag]] text"), None);
        assert_eq!(label(&format!("[{}] past the opening", "word ".repeat(20))), None);
        assert_eq!(label(&format!("{} - past the opening", "word ".repeat(20))), None);
        assert_eq!(label("[Überprüfung] läuft"), some("überprüfung", "läuft"), "UTF-8 safe");
        // Review 1 (P2-1): a tag run on into a colon, or of no meaningful word, falls back to the colon.
        assert_eq!(label("[Ticket 4812]: reset password"), some("ticket 4812", "reset password"));
        assert_eq!(label("[HB-S09-50-thread-noise-stress-U3]: why ferns"), some("hb s09 50 thread noise stress u3", "why ferns"));
        assert_eq!(label("[ui] billing: refunds"), some("ui billing", "refunds"));
        assert!(!asks_alike(&Ask::of("[Bug]: sidebar crash on iPad"), "[Bug]: login crash on Android"));
        // The opening's bound, exactly: a `]` or a spaced dash at the 80th character closes a label, at the 81st never.
        let (at_80, at_81) = (format!("{}ab", "abc ".repeat(19)), format!("{}abc", "abc ".repeat(19)));
        assert_eq!((at_80.chars().count(), at_81.chars().count()), (78, 79));
        assert_eq!(label(&format!("[{at_80}] past")), some(at_80.as_str(), "past"), "`]` is the 80th character");
        assert_eq!(label(&format!("[{at_81}] past")), None, "`]` is the 81st character");
        assert_eq!(label(&format!("{at_80} - past")), some(at_80.as_str(), "past"), "`-` is the 80th character");
        assert_eq!(label(&format!("{at_81} - past")), None, "`-` is the 81st character");
    }

    /// Review 2 (N3): S09's unrelated threads tagged `[…]`, ` - ` or ` – `
    /// ask nothing alike; the same question under a ticket's tag does.
    #[test]
    fn a_shared_bracket_or_dash_template_is_not_a_repeated_question() {
        let asks = [
            "explain what Saturn's rings are mostly made of",
            "describe how ferns reproduce without seeds",
            "why does risotto need constant stirring on the stove",
            "name a classic chess opening for beginners playing white",
            "what distinguishes a serif typeface from a grotesque",
            "which knot do sailors tie to secure a mooring",
            "how do cumulus clouds form on a warm afternoon",
            "list the opening folds of a paper origami crane",
            "why woodworkers prefer dovetail joints for drawers",
            "how hexagonal basalt columns form as lava solidifies",
            "what the honeybee waggle dance tells nestmates",
            "why violin bows use horsehair and rosin",
        ];
        let forms: [fn(usize, &str) -> String; 3] = [
            |n, asked| format!("[HB-S09-50-thread-noise-stress-U{n}] {asked}. One line."),
            |n, asked| format!("HB-S09-50-thread-noise-stress-U{n} - {asked}. One line."),
            |n, asked| format!("HB-S09-50-thread-noise-stress-U{n} \u{2013} {asked}. One line."),
        ];
        for tagged in forms {
            for (i, a) in asks.iter().enumerate() {
                let mine = Ask::of(&tagged(i + 1, a));
                assert!(mine.opening.is_some(), "{}", tagged(i + 1, a));
                assert!(asks_alike(&mine, &tagged(i + 1, a)), "U{} asks itself", i + 1);
                for (j, b) in asks.iter().enumerate().filter(|(j, _)| *j != i) {
                    assert!(!asks_alike(&mine, &tagged(j + 1, b)), "{} / {}", tagged(i + 1, a), tagged(j + 1, b));
                }
            }
        }
        let ticket = Ask::of("[Ticket 4812] how do we reset a customer's password");
        assert!(asks_alike(&ticket, "[Ticket 4815] customer password reset steps"));
        assert!(!asks_alike(&ticket, "[Ticket 4813] what is the refund policy for annual plans"));
    }

    /// PB-4C: a thread's id floor is the lowest id made at that time.
    #[test]
    fn the_thread_id_floor_sorts_below_every_thread_made_since() {
        let at: Millis = 1_800_000_000_000;
        let floor = thread_id_floor(at).unwrap();
        assert_eq!(floor.made_at(), at);
        assert!(thread_id_floor(at - 1).unwrap() < floor);
        assert!(floor < thread_id_floor(at + 1).unwrap());
        assert_eq!(thread_id_floor(-1), None);
        assert_eq!(thread_id_floor(1 << 48), None);
    }

    /// PB-4C: only a thread the member opened and lists asks as the member:
    /// never an archived one, a hidden hub thread, a routine's run, a
    /// channel's conversation, a contact's, nor one an agent opened.
    #[test]
    fn only_a_listed_thread_the_member_opened_asks_as_the_member() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let opened = w.opened(&own, "greenhouse humidity sensors");
        let base = w.row(&opened);
        assert!(asks_as_member(&base));
        let id = |prefix: &str| format!("{prefix}01M97EWDP5QCEZDEZM20FGYDE0");
        let with = |change: &dyn Fn(&mut Thread)| {
            let mut row = base.clone();
            change(&mut row);
            asks_as_member(&row)
        };
        assert!(!with(&|t| t.state = ThreadState::Archived));
        assert!(!with(&|t| t.origin = ThreadOrigin::Hub { why: "check-in".into(), hidden: true, scope: None }));
        assert!(!with(&|t| t.origin = ThreadOrigin::Hub { why: "wake".into(), hidden: false, scope: None }));
        assert!(!with(&|t| t.origin = ThreadOrigin::Routine { routine: pill_proto::RoutineId::parse(&id(pill_proto::RoutineId::PREFIX)).unwrap(), listed: true }));
        assert!(!with(&|t| t.origin = ThreadOrigin::Channel { channel: "telegram".into(), contact: pill_proto::ContactId::parse(&id(pill_proto::ContactId::PREFIX)).unwrap() }));
        assert!(!with(&|t| t.origin = ThreadOrigin::Thread { thread: base.id.clone() }));
        assert!(!with(&|t| t.parent = Some(pill_proto::ThreadParent { thread: base.id.clone(), parent_as: pill_proto::ParentAs::Helper })), "a helper");
        assert!(!with(&|t| t.reply_on = Some(pill_proto::ReplyOn { channel: "telegram".into(), to: pill_proto::ChannelAddress { kind: "user_id".into(), address: "42".into() }, last_id: None })), "on a channel line");
        assert!(!with(&|t| {
            t.assistant = Some(AssistantSession {
                session_context: SessionContext::MessageAssistant,
                contact_id: pill_proto::ContactId::parse(&id(pill_proto::ContactId::PREFIX)).unwrap(),
                contact_name: "Maya".into(),
                contact_tier: Tier::ReadOnly,
                line: "imessage".into(),
                agent: false,
                stored: false,
                reads: false,
            })
        }));
    }

    /// PB-4C: a question is told repeated only once two other threads of
    /// its project asked it first, each counted once; never for none or
    /// one, never by another project's, an archived or an agent's thread,
    /// nor one made too long ago; its line quotes the newest, secrets out,
    /// within the budget, and is not told again for the same threads.
    #[test]
    fn a_question_two_other_threads_asked_is_told_the_third_time_and_only_then() {
        let mut w = Asking::new();
        let (own, other) = (w.own.clone(), w.other.clone());
        let asked = "humidity readings from greenhouse sensors";
        let none = RelevanceTold::default();
        // Asked too long ago to count, though its id (never made earlier
        // than the last one) is as new as the rest.
        let mine = w.me.clone();
        let now = w.now;
        w.opened_by(mine.clone(), &own, "greenhouse humidity sensor readings?", now - REPEAT_WITHIN_MS - 60_000);
        let me = w.opened(&own, asked);
        assert_eq!(w.told(&me, asked, &none).text, None, "asked for the first time");

        // One other thread asked it, and is written to again in the same
        // words: still one thread (only its first message is read).
        let first = w.opened(&own, "what are the greenhouse sensors saying about humidity");
        w.say(mine.clone(), &first, "and the humidity on those greenhouse sensors, again?", now);
        assert_eq!(w.told(&me, asked, &none).text, None, "asked once before: quiet");

        // None of these count: another project's, an archived one, one an
        // agent opened, one about something else.
        w.opened(&other, "greenhouse sensor humidity readings today?");
        let archived = w.opened(&own, "greenhouse humidity sensor readings please");
        w.apply(mine.clone(), pill_proto::Command::ThreadArchive(pill_proto::command::OnThread { thread: archived }), now);
        w.opened_by(Actor::Thread { thread: me.clone() }, &own, "collect the humidity readings of the greenhouse sensors", now);
        w.opened(&own, "draft the quarterly newsletter copy");
        assert_eq!(w.told(&me, asked, &none).text, None, "still asked once before");

        // A second thread asked it: told, the third time.
        w.opened(&own, "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789: greenhouse sensors with high humidity?");
        let third = w.told(&me, asked, &none);
        let line = repeat_line(&third).unwrap_or_else(|| panic!("{third:?}"));
        assert!(line.contains("Asked in 2 other threads"), "{line}");
        assert!(line.contains("greenhouse sensors with high humidity"), "the newest quoted: {line}");
        assert!(!line.contains("sk-ant"), "secrets out: {line}");
        assert!(line.ends_with("(from 'recent threads', just now)"), "{line}");
        assert!(third.text.as_ref().unwrap().len() <= RELEVANCE_BYTES);
        assert!(third.injected.is_empty(), "no document told");

        // The same thread's next turn, in other words: not told again.
        let next = third.told.next_turn(w.now + 1_000);
        assert_eq!(repeat_line(&w.told(&me, "and the greenhouse humidity sensors now?", &next)), None);

        // A third thread asks: told afresh, three threads.
        w.opened(&own, "humidity of the greenhouse sensors");
        let fourth = w.told(&me, asked, &next);
        assert!(repeat_line(&fourth).is_some_and(|line| line.contains("Asked in 3 other threads")), "{fourth:?}");

        // Another project's thread asking it is told nothing of these.
        let theirs = w.opened(&other, asked);
        assert_eq!(w.told(&theirs, asked, &none).text, None, "one thread of its own asked it");
    }

    /// HiveBench R7 S09: threads that share only the tag they open with
    /// are told no repeated question (the 237 B line the bench
    /// counted on an unrelated thread); the same question under that tag,
    /// asked twice before, still is.
    #[test]
    fn threads_sharing_only_a_template_are_told_no_repeated_question() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let none = RelevanceTold::default();
        let tagged = |n: usize, asked: &str| format!("HB-S09-50-thread-noise-stress-U{n}: {asked}. One line.");
        w.opened(&own, &tagged(1, "explain what Saturn's rings are mostly made of"));
        w.opened(&own, &tagged(2, "describe how ferns reproduce without seeds"));
        w.opened(&own, &tagged(12, "how volcanic obsidian forms and why it fractures so sharply"));
        let asked = tagged(3, "why does risotto need constant stirring on the stove");
        let me = w.opened(&own, &asked);
        let turn = w.told(&me, &asked, &none);
        assert_eq!(repeat_line(&turn), None, "{turn:?}");
        assert_eq!(turn.text, None, "nothing else bears on it: {turn:?}");

        // The same question under the tag, asked in two other threads.
        w.opened(&own, &tagged(4, "how long should risotto be stirred on the stove"));
        w.opened(&own, &tagged(5, "does risotto need stirring the whole time on the stove"));
        let again = w.told(&me, &asked, &none);
        assert!(repeat_line(&again).is_some_and(|line| line.contains("Asked in 2 other threads")), "{again:?}");
    }

    /// PB-4C: a repeated question comes last, after the project's own
    /// documents, and the whole block keeps to its budget.
    #[test]
    fn a_repeated_question_comes_after_the_documents_within_the_budget() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let asked = "humidity readings from greenhouse sensors";
        for n in 0..2 {
            w.opened(&own, &format!("what humidity do the greenhouse sensors read ({n})"));
        }
        let me = w.opened(&own, asked);
        let (mine, now) = (w.me.clone(), w.now);
        w.apply(
            mine,
            pill_proto::Command::DecisionRecord(pill_proto::DecisionRecord { project: Some(own.clone()), title: "Greenhouse humidity readings".into(), statement: "Humidity readings from the greenhouse sensors come from the hourly export".into(), ..Default::default() }),
            now,
        );
        let turn = w.told(&me, asked, &RelevanceTold::default());
        let text = turn.text.clone().unwrap_or_else(|| panic!("{turn:?}"));
        assert!(text.len() <= RELEVANCE_BYTES, "{}", text.len());
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains("Greenhouse humidity readings"), "{text}");
        assert!(lines[1].starts_with(&format!("- {REPEAT_LEAD}: Asked in 2 other threads")), "{text}");
    }

    /// PB-4C R1 P2-1: only the member's own turn, in a thread they opened,
    /// is told a repeated question: never another thread's message to it,
    /// the hub's, a turn nobody's, nor a worker's or an agent-opened
    /// thread's turn, whoever's words it takes.
    #[test]
    fn only_the_members_own_turn_in_a_thread_they_opened_is_told_a_repeated_question() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let asked = "humidity readings from greenhouse sensors";
        let none = RelevanceTold::default();
        for n in 0..2 {
            w.opened(&own, &format!("what humidity do the greenhouse sensors read ({n})"));
        }
        let me = w.opened(&own, asked);
        assert!(repeat_line(&w.told(&me, asked, &none)).is_some(), "the premise: the member's own turn is told");
        let by = |turn_by: Option<Actor>| {
            let mut row = w.row(&me);
            row.turn_by = turn_by;
            w.told_row(&row, asked, &none).text
        };
        assert_eq!(by(Some(Actor::Thread { thread: me.clone() })), None, "another thread's words");
        assert_eq!(by(Some(Actor::Hub)), None, "the hub's");
        assert_eq!(by(None), None, "nobody's");
        // A thread an agent opened (a worker, a helper's kin): never, even
        // on a turn the member's.
        let now = w.now;
        let opened = w.opened_by(Actor::Thread { thread: me.clone() }, &own, asked, now);
        assert_eq!(w.told(&opened, asked, &none).text, None, "an agent-opened thread");
        let mut worker = w.row(&me);
        worker.origin = ThreadOrigin::Hub { why: "dispatched".into(), hidden: false, scope: None };
        worker.turn_by = Some(w.me.clone());
        assert_eq!(w.told_row(&worker, asked, &none).text, None, "a worker the hub started");
    }

    /// PB-4C R1 P2-3a: a thread the asking thread does not see (one in the
    /// own project under a sealed compartment's thread: it straddles the
    /// wall) is neither counted nor quoted. FU1 m1: it is opened last, so
    /// it is the newest asked of all: were it seen, it would be counted and
    /// its words the ones quoted.
    #[test]
    fn a_thread_across_a_sealed_wall_is_never_counted_nor_quoted() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let (mine, now) = (w.me.clone(), w.now);
        let asked = "humidity readings from greenhouse sensors";
        let none = RelevanceTold::default();
        // Two threads it sees asked it before, and its own.
        w.opened_by(mine.clone(), &own, "what are the greenhouse sensors saying about humidity", now - 3_000);
        w.opened_by(mine.clone(), &own, "greenhouse sensors: humidity readings today", now - 2_000);
        let me = w.opened_by(mine.clone(), &own, asked, now - 1_000);
        let seen = w.told(&me, asked, &none);
        let line = repeat_line(&seen).unwrap_or_else(|| panic!("{seen:?}"));
        assert!(line.contains("Asked in 2 other threads") && line.contains("humidity readings today"), "the premise: the newest it sees is quoted: {line}");
        let made = |output: pill_proto::Output| match output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let apply_json = |w: &mut Asking, name: &str, args: serde_json::Value| -> pill_proto::Output {
            let command: pill_proto::Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
            w.apply(mine.clone(), command, now)
        };
        let sealed = made(apply_json(&mut w, "compartment.create", serde_json::json!({ "name": "Client work", "sealed": true })));
        let vault = made(apply_json(&mut w, "project.create", serde_json::json!({ "name": "Vault" })));
        apply_json(&mut w, "project.set_compartment", serde_json::json!({ "project": vault, "compartment": sealed }));
        let secret = made(apply_json(&mut w, "thread.create", serde_json::json!({ "project": vault, "title": "Client figures" })));
        // Last of all, the newest made and first asked: the own project's
        // thread the member opened under the sealed one, asking it.
        let straddler: ThreadId = made(apply_json(&mut w, "thread.create", serde_json::json!({ "project": own, "title": "", "parent": { "thread": secret, "as": "handoff" } }))).parse().unwrap();
        w.say(mine.clone(), &straddler, "Vault-side: greenhouse sensors humidity readings", now);
        assert!(asks_as_member(&w.row(&straddler)), "the premise: it would count, seen");
        let first = w.store.member_first_registrations_since(&own, now - REPEAT_WITHIN_MS, &thread_id_floor(now - REPEAT_WITHIN_MS).unwrap(), &me, None, 1).unwrap();
        assert_eq!(first.iter().map(|(id, _)| id).collect::<Vec<_>>(), [&straddler], "the premise: the newest first asked");
        let told = w.told(&me, asked, &none);
        let line = repeat_line(&told).unwrap_or_else(|| panic!("{told:?}"));
        assert!(line.contains("Asked in 2 other threads"), "never counted: {line}");
        assert!(line.contains("humidity readings today"), "the newest it sees is quoted: {line}");
        assert!(!told.text.unwrap().contains("Vault-side"), "never quoted");
    }

    /// PB-4C FU1 m2: the record itself makes the turn a member's message
    /// queued the member's ([`Thread::turn_by`]) once the hub wants it, as
    /// it does before the turn may start, so the turn is told a repeated
    /// question as the record holds it, nothing set by hand.
    #[test]
    fn the_record_makes_a_member_queued_turn_the_members() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let asked = "humidity readings from greenhouse sensors";
        for n in 0..2 {
            w.opened(&own, &format!("what humidity do the greenhouse sensors read ({n})"));
        }
        let me = w.opened(&own, asked);
        assert_eq!(w.row(&me).queued.first().map(|m| &m.by), Some(&w.me), "the premise: the member's message heads its queue");
        let now = w.now;
        let want = pill_proto::command::TurnWanted { thread: me.clone(), person_waiting: true, move_up_only_if_queued: false };
        w.apply(Actor::Hub, pill_proto::Command::HubTurnWanted(want), now);
        let row = w.row(&me);
        assert!(matches!(&row.turn_by, Some(by @ Actor::Member { .. }) if *by == w.me), "{:?}", row.turn_by);
        assert!(repeat_line(&w.told_row(&row, asked, &RelevanceTold::default())).is_some());
    }

    /// PB-4C FU1 R1 P2-1: threads an agent opened (workers, its own
    /// discussions), whose first messages the record registers as it does
    /// the member's, are never read for a repeated question, so however
    /// many are newer, the member's own asks are still found.
    #[test]
    fn newer_threads_an_agent_opened_never_crowd_out_the_members_asks() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let (mine, now) = (w.me.clone(), w.now);
        let asked = "humidity readings from greenhouse sensors";
        let none = RelevanceTold::default();
        for n in 0..2 {
            w.opened_by(mine.clone(), &own, &format!("what humidity do the greenhouse sensors read ({n})"), now - 100_000);
        }
        let me = w.opened_by(mine.clone(), &own, asked, now - 90_000);
        let agent = Actor::Thread { thread: me.clone() };
        let most = REPEAT_SCAN_MOST * REPEAT_PAGES_MOST;
        for n in 0..most + 10 {
            let opened = w.opened_by(agent.clone(), &own, &format!("greenhouse sensors humidity readings, worker {n}"), now - 50_000);
            if n == 0 {
                let first = w.store.registration_history(&opened).unwrap().into_iter().next().expect("the premise: the record registers its first message");
                assert_eq!((first.seq, first.reason, &first.by), (1, pill_proto::RegReason::Initial, &Actor::Hub), "the premise: as it does the member's");
                assert!(!asks_as_member(&w.row(&opened)), "the premise: it never asks as the member");
            }
        }
        let told = w.told(&me, asked, &none);
        let line = repeat_line(&told).unwrap_or_else(|| panic!("{told:?}"));
        assert!(line.contains("Asked in 2 other threads"), "{line}");
    }

    /// PB-4C FU1 m3: the first asks are read a page at a time, newest
    /// first, so a project's newer threads that never ask as the member
    /// (here helpers) never crowd out the member's own; past
    /// [`REPEAT_PAGES_MOST`] pages of them, none is read.
    #[test]
    fn first_asks_are_read_past_newer_threads_that_never_count_a_page_at_a_time() {
        let mut w = Asking::new();
        let own = w.own.clone();
        let (mine, now) = (w.me.clone(), w.now);
        let asked = "humidity readings from greenhouse sensors";
        let none = RelevanceTold::default();
        for n in 0..2 {
            w.opened_by(mine.clone(), &own, &format!("what humidity do the greenhouse sensors read ({n})"), now - 100_000);
        }
        let me = w.opened_by(mine.clone(), &own, asked, now - 90_000);
        let helpers = |w: &mut Asking, count: usize, at: Millis| {
            for n in 0..count {
                let create: pill_proto::command::ThreadCreate = serde_json::from_value(serde_json::json!({ "project": own, "title": "", "parent": { "thread": me, "as": "helper" } })).unwrap();
                let id: ThreadId = match w.apply(mine.clone(), pill_proto::Command::ThreadCreate(create), at) {
                    pill_proto::Output::Created { row } => row.id.parse().unwrap(),
                    other => panic!("{other:?}"),
                };
                w.say(mine.clone(), &id, &format!("greenhouse sensors humidity readings, helper {n}"), at);
                assert!(!asks_as_member(&w.row(&id)), "the premise: a helper never asks as the member");
            }
        };
        // More than a page of newer helpers' first asks.
        helpers(&mut w, REPEAT_SCAN_MOST + 5, now - 50_000);
        let told = w.told(&me, asked, &none);
        let line = repeat_line(&told).unwrap_or_else(|| panic!("{told:?}"));
        assert!(line.contains("Asked in 2 other threads"), "{line}");
        // Every page read is a newer helper's: the member's are past them.
        helpers(&mut w, REPEAT_SCAN_MOST * REPEAT_PAGES_MOST - 5, now - 10_000);
        assert_eq!(w.told(&me, asked, &none).text, None, "never read without end");
    }

    /// PB-4C R1 M1: a repeated question covers nothing: a guide that fits
    /// the turn is still cued, before it.
    #[test]
    fn a_repeated_question_never_keeps_a_guide_from_being_cued() {
        use crate::workflow_guides::{GuideScope, WorkflowGuide};
        const GUIDES: &[WorkflowGuide] = &[WorkflowGuide {
            id: "sensors.watch",
            title: "Watching sensors",
            scope: GuideScope::Project,
            when: "Keeping an eye on sensor readings",
            keywords: &["greenhouse sensors"],
            veto_terms: &[],
            body: "Read them where they are kept.",
        }];
        let mut w = Asking::new();
        let own = w.own.clone();
        let asked = "humidity readings from greenhouse sensors";
        for n in 0..2 {
            w.opened(&own, &format!("what humidity do the greenhouse sensors read ({n})"));
        }
        let me = w.opened(&own, asked);
        let mut row = w.row(&me);
        row.turn_by = Some(w.me.clone());
        let turn = build_turn_relevance_block_in(GUIDES, &w.store, &row, asked, None, &RelevanceTold::default(), w.now);
        let text = turn.text.clone().unwrap_or_else(|| panic!("{turn:?}"));
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].starts_with(&format!("- {GUIDE_LEAD}: ")), "{text}");
        assert!(lines[1].starts_with(&format!("- {REPEAT_LEAD}: ")), "{text}");
        assert!(turn.injected.contains(&crate::workflow_guides::told_key(&GUIDES[0])), "the guide stands for itself");
        assert_eq!(turn.injected.len(), 1, "the repeat stands for no document");
    }
}
