//! Turn-end decision capture (Wave HM-5): after a turn of a project's
//! Discussion that a member's own message started, and that completed, the
//! explicit choices, constraints and reversals that message settled are
//! written to the project's decision ledger (`decision.record`), beside the
//! reply and never holding it up.
//!
//! Capture is deterministic and cheap: a message with no decision cue is
//! let go before the record is read. Where one is found, the hub reads
//! where it may capture (`SqliteStore::decision_capture_scope`: a listed
//! Discussion, memory on, no contact's conversation, its project seen) and
//! the project's active decisions; a repeat of one is skipped, and a
//! reversal of one on the same topic supersedes it (`supersedes`). Each is
//! written once under its command key (`decision-capture:<thread>:<turn>:<n>`),
//! as the owner's (`DecisionAuthor::Owner`), naming its thread and message.
//!
//! Nothing here names a project, a tool or a person: the cues are plain
//! English phrasings of a choice, a rule of thumb or a change of mind.

use std::collections::BTreeSet;

use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::EntryFrame;
use pill_proto::*;

use crate::record::Record;
use crate::transcripts::Transcripts;

/// The most decisions one message is captured as.
pub const CAPTURED_MOST: usize = 3;
/// The most characters of a message read for decisions.
const READ_MOST: usize = 4_000;
/// The shortest and longest sentence taken as a decision, in characters.
const SENTENCE_LEAST: usize = 8;
const SENTENCE_MOST: usize = 400;
/// The longest title, in characters (within `DECISION_TITLE_MOST`).
const TITLE_CHARS: usize = 80;

/// One decision found in a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub title: String,
    pub statement: String,
    /// It says a mind changed (`actually`, `instead`, `switch back`).
    pub reversal: bool,
}

/// One decision to record: what it says, and the active one it replaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub title: String,
    pub statement: String,
    pub supersedes: Option<DecisionId>,
    /// It says a mind changed: kept to plan it again.
    pub reversal: bool,
}

/// What opens a sentence without saying anything: dropped before its cue
/// is looked for. `true`: it says a mind changed.
const FILLERS: &[(&str, bool)] = &[
    ("ok so", false),
    ("okay so", false),
    ("ok", false),
    ("okay", false),
    ("alright", false),
    ("all right", false),
    ("right", false),
    ("so", false),
    ("fine", false),
    ("great", false),
    ("cool", false),
    ("yes", false),
    ("yeah", false),
    ("yep", false),
    ("then", false),
    ("and", false),
    ("also", false),
    ("but", false),
    ("hmm", false),
    ("actually", true),
    ("on second thought", true),
    ("scratch that", true),
    ("change of plan", true),
    ("nope", true),
];

/// The phrasings a sentence opens with (after its fillers) that state a
/// decision or a standing constraint on their own. Matched at a word's
/// end, any case; `'` and `’` alike.
const EXPLICIT_CUES: &[&str] = &[
    "decision:",
    "decided:",
    "the decision is",
    "final decision:",
    "we decided",
    "we've decided",
    "we have decided",
    "i decided",
    "i've decided",
    "i have decided",
    "from now on",
    "going forward",
    "always use",
    "never use",
    "don't use",
    "do not use",
    "we don't use",
    "we do not use",
    "we no longer",
    "let's standardize on",
    "no more",
];

/// The phrasings that state a choice only with a frame of one after them:
/// what it is for or as, or what it is instead of (`let's go with Postgres
/// for the main database`), never a turn of phrase (`let's go with what you
/// think is best`) or a step of the work (`let's switch to the feature
/// branch and run the tests`).
const SCOPED_CUES: &[&str] = &[
    "let's go with",
    "lets go with",
    "we'll go with",
    "we will go with",
    "we're going with",
    "we are going with",
    "let's stick with",
    "let's stay with",
    "let's switch back to",
];

/// What frames a scoped cue's choice, as whole words after it.
const CHOICE_FRAMES: &[&str] = &["for", "as", "instead", "instead of", "rather than", "over"];

/// A frame word that opens one of these is a turn of phrase or a time,
/// never what a choice is for (`for now`, `as soon as`).
const IDIOMS: &[&str] = &[
    "for now", "for a sec", "for a second", "for a moment", "for a bit", "for a while", "for the time being", "for the moment", "for today", "for you", "for me", "for us", "as soon as", "as long as", "as far as", "as well", "as is",
];

/// What a scoped cue's choice may never be: a word that names nothing
/// (`let's go with whatever works for you`).
const VAGUE_HEADS: &[&str] = &["whatever", "what", "this", "that", "it"];

/// What goes on to a next step after a choice (`..., then run the tests`).
const STEP_JOINS: &[&str] = &[" and then ", ", then ", " then ", " & ", " and "];

/// The steps of the work a scoped cue's sentence goes on to (`... and run
/// the tests`): an instruction, never a choice.
const TASK_VERBS: &[&str] = &[
    "run", "rerun", "push", "read", "check", "test", "try", "look", "fix", "commit", "merge", "deploy", "open", "build", "rebuild", "restart", "retry", "see", "find", "figure",
];

/// Words that say a mind changed, anywhere in a sentence.
const REVERSAL_WORDS: &[&str] = &["instead", "rather than", "no longer", "not anymore", "switch back", "revert to", "change of plan", "on second thought", "scratch that"];

/// What makes a sentence a question, a guess or a condition: never a
/// decision. Matched at its start (after its fillers) or as whole words.
const HEDGES_START: &[&str] = &[
    "if ", "maybe", "perhaps", "should we", "should i", "could we", "can we", "can you", "could you", "would you", "what if", "what about", "how about", "do we", "does ", "is it", "i wonder", "not sure", "i think", "i guess", "i'm not sure", "let me know", "would it", "unless",
];
const HEDGE_WORDS: &[&str] = &["maybe", "perhaps", "might", "possibly", "probably", "unless", "or not"];

/// Words that say nothing of what a decision is about: left out of its
/// topic when two are compared.
const STOPWORDS: &[&str] = &[
    "a", "an", "the", "to", "for", "of", "with", "and", "or", "on", "in", "at", "by", "as", "is", "are", "be", "it", "its", "this", "that", "these", "those", "we", "i", "our", "us", "you", "let", "lets", "s", "ll", "re", "ve", "use", "using", "go", "going", "stick", "keep", "switch", "back", "move", "instead", "rather", "than", "from", "now", "on", "forward", "always", "never", "no", "not", "don", "t", "do", "will", "won", "decided", "decision", "plan", "more", "longer", "anymore", "all", "just", "also", "please", "then", "so", "actually", "them", "one", "whatever", "what",
];

/// A message's text as decisions are read from it: fenced code and quoted
/// lines (`>`) left out, at most [`READ_MOST`] characters.
fn readable(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced || trimmed.starts_with('>') {
            continue;
        }
        out.push_str(line);
        out.push('\n');
        if out.chars().count() >= READ_MOST {
            break;
        }
    }
    out.chars().take(READ_MOST).collect()
}

/// A text's sentences, each with whether it ends asking (`?`): split at
/// `.`, `!` or `?` before whitespace or the end, at `;`, and at a line's
/// end, so `v1.2` and `e.g.x` stay whole.
fn sentences(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (at, c) in chars.iter().enumerate() {
        let next_blank = chars.get(at + 1).is_none_or(|n| n.is_whitespace());
        let ends = matches!(c, '\n' | ';') || (matches!(c, '.' | '!' | '?') && next_blank);
        if ends {
            let asks = *c == '?';
            let said = current.trim().to_owned();
            if !said.is_empty() {
                out.push((said, asks));
            }
            current.clear();
        } else {
            current.push(*c);
        }
    }
    let said = current.trim().to_owned();
    if !said.is_empty() {
        out.push((said, false));
    }
    out
}

/// Lowercase, `’` read as `'`, a list's marker (`-`, `*`, `1.`) and
/// Markdown emphasis left out.
fn plain(sentence: &str) -> String {
    let lower = sentence.to_lowercase().replace('\u{2019}', "'").replace(['*', '`'], "");
    let trimmed = lower.trim_start_matches(|c: char| c == '-' || c == '•' || c.is_whitespace());
    let numbered = trimmed.split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    numbered.map_or(trimmed, |(_, rest)| rest).trim().to_owned()
}

/// Whether `text` starts with `prefix` ending at a word's end.
fn opens_with(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|rest| prefix.ends_with([':', ' ']) || rest.is_empty() || !rest.starts_with(|c: char| c.is_alphanumeric()))
}

/// Whether `word` is in `text` as whole words.
fn has_words(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = text[at + word.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

/// `text` with its fillers taken off the front, and whether one said a
/// mind changed.
fn without_fillers(mut text: &str) -> (&str, bool) {
    let mut reversal = false;
    'more: loop {
        for (filler, turns) in FILLERS {
            if opens_with(text, filler) {
                reversal |= turns;
                text = text[filler.len()..].trim_start_matches(|c: char| c == ',' || c == ':' || c == '-' || c == '\u{2014}' || c == '!' || c.is_whitespace());
                continue 'more;
            }
        }
        return (text, reversal);
    }
}

/// A line cut to `most` characters at a word, with an ellipsis.
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let head: String = text.chars().take(most.saturating_sub(1)).collect();
    let at = head.rfind(' ').filter(|at| *at > most / 2).unwrap_or(head.len());
    format!("{}\u{2026}", head[..at].trim_end())
}

/// A sentence's first letter capitalized.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The explicit decisions a member's message states, at most
/// [`CAPTURED_MOST`], in the order said: each sentence that opens (after
/// fillers such as `ok,` or `actually,`) with a decision cue
/// (`EXPLICIT_CUES`, `SCOPED_CUES`), never a question, a guess or a condition. Its title is what follows the
/// cue; its statement the sentence as said, tidied.
pub fn extract(text: &str) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for (sentence, asks) in sentences(&readable(text)) {
        if out.len() >= CAPTURED_MOST {
            break;
        }
        let length = sentence.chars().count();
        if asks || !(SENTENCE_LEAST..=SENTENCE_MOST).contains(&length) {
            continue;
        }
        let lower = plain(&sentence);
        let (opened, mut reversal) = without_fillers(&lower);
        if HEDGES_START.iter().any(|hedge| opened.starts_with(hedge)) || HEDGE_WORDS.iter().any(|hedge| has_words(opened, hedge)) {
            continue;
        }
        let explicit = EXPLICIT_CUES.iter().find(|cue| opens_with(opened, cue));
        let scoped = SCOPED_CUES.iter().find(|cue| opens_with(opened, cue));
        let Some(cue) = explicit.or(scoped) else { continue };
        // Only words that say a mind changed make a reversal, never a cue.
        reversal |= REVERSAL_WORDS.iter().any(|word| has_words(opened, word));
        let rest = opened[cue.len()..].trim_start_matches(|c: char| c == ',' || c == ':' || c == '-' || c.is_whitespace());
        // What it is about must say something: never `go with it`.
        if topic_words(rest).is_empty() {
            continue;
        }
        // A scoped cue states a choice only in a frame (`for`, `as`,
        // `instead of`), and never as a step of the work.
        if explicit.is_none() && !scoped_choice(rest) {
            continue;
        }
        // The statement as said, its fillers and list marker gone, in the
        // member's own case: the same length of text from the original's
        // end as the tidied lowercase holds.
        let said: String = {
            let keep = opened.chars().count();
            let original: Vec<char> = sentence.replace('\u{2019}', "'").replace(['*', '`'], "").chars().collect();
            original[original.len().saturating_sub(keep)..].iter().collect::<String>().trim().to_owned()
        };
        let said = if plain(&said) == opened { said } else { opened.to_owned() };
        let skip = opened[..opened.len() - rest.len()].chars().count();
        let topic: String = said.chars().skip(skip).collect();
        // A secret said in passing (a token, a key) is never kept.
        let title = capitalized(&cut(redacted(topic.trim().trim_end_matches([',', ':', '-', '.', '!', ' '])).trim(), TITLE_CHARS));
        let statement = capitalized(&cut(redacted(said.trim().trim_end_matches(['.', '!'])).trim(), DECISION_STATEMENT_MOST));
        if title.is_empty() || statement.is_empty() || out.iter().any(|c| c.statement.eq_ignore_ascii_case(&statement)) {
            continue;
        }
        out.push(Candidate { title, statement, reversal });
    }
    out
}

/// Whether what follows a scoped cue states a choice: it names something
/// (never `whatever`, `what`, `this`, `that`, `it`), in a frame of a choice
/// (`for`, `as`, `instead of`) that is no turn of phrase or time (`for
/// now`, `as soon as`), and goes on to no step of the work (`and run`,
/// `then rerun`, `& push`).
fn scoped_choice(rest: &str) -> bool {
    let head = rest.split(|c: char| !c.is_alphanumeric() && c != '\'').next().unwrap_or_default();
    if VAGUE_HEADS.contains(&head) {
        return false;
    }
    // Every idiom's span: a frame word anywhere inside one (the second
    // `as` of `as soon as`) frames nothing.
    let idioms: Vec<(usize, usize)> = IDIOMS.iter().flat_map(|idiom| word_spans(rest, idiom)).collect();
    let framed = CHOICE_FRAMES
        .iter()
        .any(|frame| word_spans(rest, frame).into_iter().any(|(at, end)| !idioms.iter().any(|(from, to)| at < *to && *from < end)));
    let step = STEP_JOINS.iter().any(|join| rest.split(join).skip(1).any(|tail| TASK_VERBS.iter().any(|verb| opens_with(tail.trim_start(), verb))));
    framed && !step
}

/// Where `words` stands in `text` as whole words: each match's byte span.
fn word_spans(text: &str, words: &str) -> Vec<(usize, usize)> {
    text.match_indices(words)
        .filter(|(at, _)| {
            let before = text[..*at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
            let after = text[at + words.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
            before && after
        })
        .map(|(at, _)| (at, at + words.len()))
        .collect()
}

/// Whether a statement says no: a prohibition or a negation (`never`,
/// `don't`, `no longer`, `no more`, `stop using`, `avoid`).
pub fn negative(text: &str) -> bool {
    let lower = text.to_lowercase().replace('\u{2019}', "'");
    ["no longer", "no more", "never", "don't", "do not", "won't", "will not", "not", "stop using", "stop", "avoid", "without"].iter().any(|word| has_words(&lower, word))
}

/// `text` with every secret in it redacted (`pill_record::redact`).
fn redacted(text: &str) -> String {
    pill_record::redact::secrets(text).into_owned()
}

/// The words a text says something with: lowercase, split at anything but
/// a letter or a digit, [`STOPWORDS`] left out.
fn topic_words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .replace('\u{2019}', "'")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !STOPWORDS.contains(w))
        .map(str::to_owned)
        .collect()
}

/// How alike two sets of words are: what they share over what they hold
/// together (0 when either is empty).
fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(b).count() as f64;
    shared / a.union(b).count() as f64
}

/// Words that say the same thing again: a decision this alike an active
/// one is a repeat of it.
const REPEAT_LEAST: f64 = 0.8;
/// A decision on the same topic as an active one supersedes it: this
/// alike, by their titles or their statements, for an agent's; by their
/// titles, and only where it says a mind changed (`actually`, `instead`),
/// for an owner's.
const SAME_TOPIC_LEAST: f64 = 0.5;
const REVERSED_TOPIC_LEAST: f64 = 0.5;

/// What to record of `found` against the project's `active` decisions
/// (oldest first): a repeat of an active one (or of one found before it)
/// skipped; one on the same topic as an active one superseding the most
/// alike (the newest of equals), each active one superseded once. An
/// owner's decision is superseded only by one that says a mind changed in
/// so many words, on the same topic by its title: one that merely shares
/// its topic is recorded beside it, so both are told and the owner's
/// choice is never erased by a loose match.
pub fn plan(found: Vec<Candidate>, active: &[DecisionRow]) -> Vec<Capture> {
    let mut out: Vec<Capture> = Vec::new();
    let mut taken: BTreeSet<DecisionId> = BTreeSet::new();
    for candidate in found {
        let said = topic_words(&candidate.statement);
        // A decision that says the opposite of another (`never` to
        // `always`) is never a repeat of it, however alike their words.
        let says_no = negative(&candidate.statement);
        let repeat = active.iter().any(|d| negative(&d.statement) == says_no && (d.statement.eq_ignore_ascii_case(&candidate.statement) || jaccard(&said, &topic_words(&d.statement)) >= REPEAT_LEAST))
            || out.iter().any(|c| negative(&c.statement) == says_no && jaccard(&said, &topic_words(&c.statement)) >= REPEAT_LEAST);
        if repeat {
            continue;
        }
        let topic = topic_words(&candidate.title);
        let mut best: Option<(&DecisionRow, f64)> = None;
        for decision in active.iter().rev() {
            if taken.contains(&decision.id) || decision.status != DecisionStatus::Active {
                continue;
            }
            let by_title = jaccard(&topic, &topic_words(&decision.title));
            // Saying the opposite of what the titles say alike is a changed
            // mind in so many words; a prohibition about something else
            // that only shares half a title is not, and stays beside.
            let flipped = negative(&decision.statement) != says_no;
            let alike = match decision.decided_by {
                DecisionAuthor::Owner if (candidate.reversal && by_title >= REVERSED_TOPIC_LEAST) || (flipped && by_title >= REPEAT_LEAST) => by_title,
                DecisionAuthor::Owner => continue,
                DecisionAuthor::Agent => by_title.max(jaccard(&said, &topic_words(&decision.statement))),
            };
            if alike >= SAME_TOPIC_LEAST && best.is_none_or(|(_, was)| alike > was) {
                best = Some((decision, alike));
            }
        }
        let supersedes = best.map(|(decision, _)| decision.id.clone());
        if let Some(id) = &supersedes {
            taken.insert(id.clone());
        }
        out.push(Capture { title: candidate.title, statement: candidate.statement, supersedes, reversal: candidate.reversal });
    }
    out
}

/// A message's id as a decision names it: one word within its limit, else
/// none.
fn message_id_of(message: &QueuedMessage) -> Option<String> {
    let id = message.id.trim();
    (!id.is_empty() && id.chars().count() <= DECISION_MESSAGE_ID_MOST && !id.contains(char::is_whitespace)).then(|| id.to_owned())
}

/// How far before its turn's start mark a turn's opening message is
/// looked for, in transcript pieces.
const OPENING_LOOKBACK: u64 = 8;
/// The most pieces read to find a turn's opening message.
const OPENING_READ_MOST: usize = 512;

/// How many pieces a page holds, and how many pages are read back at most,
/// to find a message shown before its turn ([`shown_before_seq`]).
const SHOWN_PAGE: usize = 512;
const SHOWN_PAGES: usize = 8;

/// The transcript piece of the member's message that opened a turn, from
/// that turn's pieces (`pieces`, in order; its start mark at `started`):
/// the member's message whose words are the turn's message's (`text`),
/// the nearest its start (a warm session writes it before the start mark);
/// else one whose words start with them (an older node's, with its
/// attachments' notes after); else the first member's message from the
/// start on. Never a message steered into the turn later, which says other
/// words. None when the transcript holds none of them.
pub fn opening_seq(pieces: &[EntryFrame], started: u64, text: &str) -> Option<u64> {
    let members = || {
        pieces.iter().filter_map(|piece| match &piece.entry {
            Some(EntryBody::Message { from: MessageFrom::Member { .. }, text, .. }) => Some((piece.seq, text.as_str())),
            _ => None,
        })
    };
    let said = text.trim();
    let nearest = |found: &dyn Fn(&str) -> bool| members().filter(|(_, words)| found(words.trim())).min_by_key(|(seq, _)| seq.abs_diff(started));
    nearest(&|words| words == said)
        // An older node keeps the message with its attachments' notes after
        // its words.
        .or_else(|| nearest(&|words| !said.is_empty() && words.starts_with(said)))
        .or_else(|| members().find(|(seq, _)| *seq >= started))
        .map(|(seq, _)| seq)
}

/// The transcript piece of a member's message that says `text`, for one the
/// transcript showed before the turn that began at `started`
/// ([`QueuedMessage::in_transcript`]): the nearest before it, however many
/// turns failed on it in between, each adding pieces and no copy of it. Read
/// back a page at a time, [`SHOWN_PAGES`] at most. None where it is not among
/// them: never another message, as one in the turn itself was steered in.
fn shown_before_seq(transcripts: &Transcripts, thread: &ThreadId, started: u64, text: &str) -> Option<u64> {
    let said = text.trim();
    let is = |piece: &&EntryFrame| !piece.retract && matches!(&piece.entry, Some(EntryBody::Message { from: MessageFrom::Member { .. }, text, .. }) if text.trim() == said);
    let mut below = started;
    for _ in 0..SHOWN_PAGES {
        let pieces = transcripts.read_before(thread, below, SHOWN_PAGE).ok()?;
        if let Some(piece) = pieces.iter().rev().find(is) {
            return Some(piece.seq);
        }
        below = pieces.first()?.seq;
        // Its first pieces were on this page: nothing is before them.
        if pieces.len() < SHOWN_PAGE || below <= 1 {
            break;
        }
    }
    None
}

/// Where `message`, which started the turn of `thread` from piece `started`
/// to `ended`, sits in the transcript: above that turn or in it
/// ([`opening_seq`]), or, shown by an earlier turn that failed on it, before
/// it ([`shown_before_seq`]). This reads the disk: call it off the async
/// threads.
fn source_seq_of(transcripts: &Transcripts, thread: &ThreadId, started: u64, ended: u64, message: &QueuedMessage) -> Option<u64> {
    if message.in_transcript {
        return shown_before_seq(transcripts, thread, started, &message.text);
    }
    let from = started.saturating_sub(OPENING_LOOKBACK);
    let most = usize::try_from(ended.saturating_sub(from)).unwrap_or(OPENING_READ_MOST).clamp(1, OPENING_READ_MOST);
    let pieces = transcripts.read(thread, from.saturating_sub(1), most, false).ok()?;
    opening_seq(&pieces, started, &message.text)
}

/// After a completed turn of `thread` that `message` started, ended at
/// transcript piece `ended`: when a member sent it and it states a
/// decision, capture it beside the reply (`tokio::spawn`), never holding
/// the turn's end up, stamped with where that message sits in the
/// transcript (an edit from there on retracts it). `turn`: the turn it ran
/// in, for the command keys (else the message's id).
pub(crate) fn capture_after_turn(record: &Record, transcripts: &Transcripts, thread: &ThreadId, turn: Option<&TurnId>, message: &QueuedMessage, ended: u64) {
    if !matches!(message.by, Actor::Member { .. }) {
        return;
    }
    let found = extract(&message.text);
    if found.is_empty() {
        return;
    }
    let started = transcripts.view(thread).map(|view| view.started_seq).unwrap_or(0);
    let (record, transcripts, thread, message_id, message) = (record.clone(), transcripts.clone(), thread.clone(), message_id_of(message), message.clone());
    let key = turn.map(|t| t.to_string()).unwrap_or_else(|| message.id.clone());
    tokio::spawn(async move {
        let id = thread.clone();
        let source_seq = tokio::task::spawn_blocking(move || source_seq_of(&transcripts, &id, started, ended, &message)).await.ok().flatten();
        let id = thread.clone();
        let scope = record.read(move |store| store.decision_capture_scope(&id)).await;
        let (project, active) = match scope {
            Ok(Some(scope)) => scope,
            Ok(None) => return,
            Err(why) => {
                eprintln!("pill-hub: thread {thread}: its decisions could not be captured: {why}");
                return;
            }
        };
        for (n, capture) in plan(found, &active).into_iter().enumerate() {
            let key = format!("decision-capture:{thread}:{key}:{n}");
            if let Err(why) = write_capture(&record, &thread, &project, message_id.clone(), source_seq, &key, capture).await {
                eprintln!("pill-hub: thread {thread}: a decision it settled was not captured: {why}");
            }
        }
    });
}

/// Writes one captured decision under `key`, as the owner's. Where the
/// active decision it was planned to supersede was superseded or
/// retracted meanwhile (another capture, the member, an agent), it is
/// planned once more against the project's active decisions as they are
/// now, and written under `<key>:r1`: never lost, never refused for a
/// race.
pub async fn write_capture(record: &Record, thread: &ThreadId, project: &ProjectId, message_id: Option<String>, source_seq: Option<u64>, key: &str, capture: Capture) -> Result<Applied, Rejected> {
    let command = |capture: &Capture| {
        Command::DecisionRecord(DecisionRecord { retention_sources: Default::default(),
            project: Some(project.clone()),
            title: capture.title.clone(),
            statement: capture.statement.clone(),
            rationale: None,
            supersedes: capture.supersedes.clone(),
            thread: Some(thread.clone()),
            message_id: message_id.clone(),
            source_seq,
            decided_by: Some(DecisionAuthor::Owner),
        })
    };
    let first = record.hub(key.to_owned(), command(&capture)).await;
    if !(capture.supersedes.is_some() && matches!(first, Err(Rejected::Invalid { .. }))) {
        return first;
    }
    let id = thread.clone();
    let active = match record.read(move |store| store.decision_capture_scope(&id)).await {
        Ok(Some((_, active))) => active,
        _ => return first,
    };
    let again = Candidate { title: capture.title, statement: capture.statement, reversal: capture.reversal };
    let Some(replanned) = plan(vec![again], &active).into_iter().next() else {
        // Now a repeat of what is active: nothing more to record.
        return first;
    };
    record.hub(format!("{key}:r1"), command(&replanned)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::{TurnMark, TurnOutcome};

    fn titles(text: &str) -> Vec<String> {
        extract(text).into_iter().map(|c| c.title).collect()
    }

    fn row(id: u8, title: &str, statement: &str) -> DecisionRow {
        DecisionRow { retention_sources: Default::default(),
            id: DecisionId::parse(&format!("dec_01JD00000000000000000000{id:02}")).unwrap(),
            project: ProjectId::parse("prj_01JD0000000000000000000099").unwrap(),
            title: title.into(),
            statement: statement.into(),
            rationale: None,
            thread: None,
            message_id: None,
            source_seq: None,
            decided_by: DecisionAuthor::Owner,
            status: DecisionStatus::Active,
            supersedes: None,
            superseded_by: None,
            at: id as i64,
            updated_at: id as i64,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    fn by(mut decision: DecisionRow, author: DecisionAuthor) -> DecisionRow {
        decision.decided_by = author;
        decision
    }

    #[test]
    fn explicit_choices_constraints_and_reversals_are_found() {
        let found = extract("Ok, let's go with Postgres for the main database. Also from now on, never deploy on Fridays!");
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].title, "Postgres for the main database");
        assert_eq!(found[0].statement, "Let's go with Postgres for the main database");
        assert!(!found[0].reversal);
        assert_eq!(found[1].title, "Never deploy on Fridays");
        let back = extract("Actually, let's go with MySQL for the main database instead.");
        assert_eq!(back.len(), 1);
        assert!(back[0].reversal, "{back:?}");
        assert_eq!(back[0].title, "MySQL for the main database instead");
        assert_eq!(titles("Decision: ship the beta on the 12th"), ["Ship the beta on the 12th"]);
        assert_eq!(titles("- We'll go with pnpm instead of npm"), ["Pnpm instead of npm"]);
        assert_eq!(titles("We\u{2019}re going with the blue theme for the site."), ["The blue theme for the site"]);
        // `no` opens no reversal of its own: `no more` is the cue (m1).
        let more = extract("No more console.log calls.");
        assert_eq!(more.len(), 1, "{more:?}");
        assert_eq!((more[0].title.as_str(), more[0].statement.as_str()), ("Console.log calls", "No more console.log calls"));
        // `let's switch to` is no cue now; switching back, in a frame, is a
        // changed mind.
        assert!(extract("Let's switch to Bun as the test runner.").is_empty());
        assert!(extract("Let's switch back to Jest as the test runner.")[0].reversal);
    }

    #[test]
    fn questions_guesses_conditions_instructions_and_chatter_are_not_decisions() {
        for said in [
            "Should we go with Postgres?",
            "Maybe let's go with Redis for the cache.",
            "If it works, go with the faster build.",
            "Let's go with whatever might be fastest.",
            "I think we should use Rust",
            "Can you look into the logs and tell me what failed",
            "Please read the file and summarize it.",
            "Go with it.",
            "use",
            // Review 1's: steps of the work and turns of phrase.
            "Wait, let's move to the next step.",
            "Then switch to the feature branch and run the tests.",
            "We're using too much memory on the main database.",
            "We won't make it by Friday.",
            "Go with what you think is best.",
            "Stick with me here, read the file first.",
            "Let's use the logs to figure out why it failed.",
            "Let's drop the second commit and push again.",
            // A scoped cue with no frame of a choice, or going on to a step.
            "Let's go with what you think is best.",
            "Let's go with the feature branch for now and run the tests.",
            // Review 2's (P2-2): times and turns of phrase, vague heads, steps.
            "Let's go with the feature branch for now.",
            "Let's go with the feature branch for a sec.",
            "Let's go with the feature branch as soon as possible.",
            "Let's go with whatever works for you.",
            "Let's go with what works best for now.",
            "Let's go with the feature branch for now and then run the tests.",
            // Review 3's (P2-1): a frame word inside an idiom frames nothing.
            "We'll go with the hotfix branch as soon as we can.",
            "Let's go with the old parser as long as it works.",
            "We'll go with Postgres as far as I can tell.",
            "Let's go with the old parser for the time being.",
            "We'll go with the hotfix branch for the moment.",
            "Let's go with the hotfix branch for today.",
            "Let's go with Postgres for the fix, then run the tests.",
            "Let's go with Postgres for the migration & rerun it.",
            "The plan is to run the tests for the API first.",
            "Let's stick with this for a while.",
            "Let's go with the old parser for now.",
        ] {
            assert!(extract(said).is_empty(), "{said}: {:?}", extract(said));
        }
        // Code and quotes are never read.
        assert!(extract("```\nlet's go with the old parser for parsing\n```\n> let's go with plan B for launch").is_empty());
        // At most three a message.
        let many = "Decision: A1 widgets. Decision: B2 gadgets. Decision: C3 gizmos. Decision: D4 doodads.";
        assert_eq!(extract(many).len(), CAPTURED_MOST);
        // A version number never splits a sentence.
        assert_eq!(titles("Let's stick with v1.2 of the protocol for the release."), ["V1.2 of the protocol for the release"]);
    }

    #[test]
    fn a_secret_said_in_a_decision_is_never_kept() {
        let token = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
        let found = extract(&format!("From now on, push to CI with the token {token} as the credential."));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(!found[0].statement.contains(&token) && !found[0].title.contains(&token), "{found:?}");
        assert!(found[0].statement.contains("[redacted"), "{found:?}");
    }

    #[test]
    fn a_repeat_is_skipped_and_a_reversal_supersedes_the_same_topic() {
        let active = vec![row(1, "Postgres for the main database", "Let's go with Postgres for the main database"), row(2, "Never deploy on Fridays", "From now on, never deploy on Fridays")];
        // Said again: nothing new.
        assert!(plan(extract("OK, let's go with Postgres for the main database."), &active).is_empty());
        // Reversed: supersedes the database decision, not the deploy one.
        let back = plan(extract("Actually, let's go with MySQL for the main database instead."), &active);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].supersedes, Some(active[0].id.clone()));
        // Another topic: a new decision, superseding nothing.
        let other = plan(extract("Let's go with Tailwind for styling."), &active);
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].supersedes, None);
        // Two in one message on one topic: the second is a repeat of the first.
        let twice = plan(extract("Let's go with Bun for scripts. We'll go with Bun for scripts."), &[]);
        assert_eq!(twice.len(), 1);
    }

    #[test]
    fn an_owners_decision_is_never_superseded_on_a_loose_match() {
        let postgres = row(1, "Postgres for the main database", "Let's go with Postgres for the main database");
        let active = vec![postgres.clone()];
        // Review 1's repro: an instruction on the same words is no decision.
        assert!(extract("Switch to the main database branch and rerun the migration.").is_empty());
        assert!(plan(extract("Switch to the main database branch and rerun the migration."), &active).is_empty());
        // The same topic with no word of a changed mind: recorded beside the
        // owner's, never over it.
        let beside = plan(extract("Let's go with Postgres 16 for the main database."), &active);
        assert_eq!(beside.len(), 1, "{beside:?}");
        assert_eq!(beside[0].supersedes, None, "both are told");
        // A switch named with no frame of a changed mind is no decision.
        assert!(plan(extract("Let's switch to MySQL for the main database."), &active).is_empty());
        // A changed mind on a topic the titles barely share: beside it.
        let loose = plan(extract("Actually, let's go with Redis for the main cache instead."), &active);
        assert_eq!(loose[0].supersedes, None, "{loose:?}");
        // An agent's decision is superseded on the same topic.
        let agents = vec![by(postgres, DecisionAuthor::Agent)];
        let over = plan(extract("Let's go with Postgres 16 for the main database."), &agents);
        assert_eq!(over[0].supersedes, Some(agents[0].id.clone()), "{over:?}");
    }

    /// A decision drawn from what the member said, as capture would keep it.
    fn active_from(id: u8, said: &str, author: DecisionAuthor) -> DecisionRow {
        let found = extract(said);
        assert_eq!(found.len(), 1, "{said}: {found:?}");
        let mut decision = row(id, &found[0].title, &found[0].statement);
        decision.decided_by = author;
        decision
    }

    /// Review 2's P2-1: saying the opposite of an active decision (`never`
    /// to `always`, `no longer`, `no more`, `don't`) is never dropped as a
    /// repeat: it supersedes it, the owner's too.
    #[test]
    fn saying_the_opposite_supersedes_and_is_never_a_repeat() {
        for (active, said, author) in [
            ("Let's go with Postgres for the main database.", "We no longer use Postgres for the main database.", DecisionAuthor::Owner),
            ("Always use tabs.", "Actually, never use tabs.", DecisionAuthor::Owner),
            ("Always use tabs.", "Don't use tabs.", DecisionAuthor::Owner),
            ("From now on, always use console.log for debugging.", "No more console.log for debugging.", DecisionAuthor::Owner),
            ("Always use Redis for caching.", "Never use Redis for caching.", DecisionAuthor::Agent),
        ] {
            let was = active_from(1, active, author);
            let planned = plan(extract(said), std::slice::from_ref(&was));
            assert_eq!(planned.len(), 1, "{said} after {active}: never a repeat: {planned:?}");
            assert_eq!(planned[0].supersedes, Some(was.id.clone()), "{said} supersedes {active}");
        }
        // Review 3's P1-1: a prohibition or negation about something else
        // that only shares half the owner's title stays beside it.
        for (active, said) in [
            ("Let's go with Postgres for the main database.", "We decided not to shard the main database."),
            ("Let's go with Postgres for the main database.", "Don't use the main database for tests."),
            ("Let's go with Jest for unit tests.", "From now on, don't skip unit tests."),
            ("Let's go with Vercel for hosting the frontend.", "Don't use Vercel for hosting the docs."),
            ("We decided to use Stripe for payments in the US.", "Don't use Stripe for payments in Europe."),
            ("From now on, deploy the API with Docker.", "From now on, never deploy the API on Fridays."),
        ] {
            let was = active_from(1, active, DecisionAuthor::Owner);
            let planned = plan(extract(said), std::slice::from_ref(&was));
            assert_eq!(planned.len(), 1, "{said} after {active}: {planned:?}");
            assert_eq!(planned[0].supersedes, None, "{said} stays beside {active}");
        }
        // The same thing said again, the same way round, is still a repeat.
        let tabs = active_from(1, "Never use tabs.", DecisionAuthor::Owner);
        assert!(plan(extract("Don't use tabs."), std::slice::from_ref(&tabs)).is_empty());
        assert!(negative("We no longer use Postgres") && negative("Don\u{2019}t use tabs") && !negative("Always use tabs"));
    }

    /// The opening message of a turn is found by its words, never a
    /// message steered into the turn after it; with no words that match, the
    /// first member's message from the turn's start.
    #[test]
    fn a_turns_opening_message_is_found_in_its_transcript() {
        let thread = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let member = MemberId::parse("mem_01JD0000000000000000000002").unwrap();
        let piece = |seq: u64, entry: Option<EntryBody>| EntryFrame { thread: thread.clone(), seq, at: seq as i64, block: seq, open: false, entry, detail: None, turn: None, ask: None, retract: false };
        let said = |seq: u64, text: &str| piece(seq, Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: text.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: true, via_from: None, sender_name: None, attached: None }));
        let reply = |seq: u64| piece(seq, Some(EntryBody::Text { text: "Noted.".into() }));
        let pieces = vec![said(3, "An older message"), reply(4), said(6, "From now on, use Postgres for storage."), reply(7), said(8, "Also add an index on user_id."), reply(9)];
        assert_eq!(opening_seq(&pieces, 5, "From now on, use Postgres for storage."), Some(6));
        assert_eq!(opening_seq(&pieces, 5, "Words the transcript never had"), Some(6), "the first member's message from the start");
        assert_eq!(opening_seq(&pieces[..2], 5, "Anything"), None);
        // Warm order: the opening message before the start mark (7), the
        // steer after it; with no words that match, never the steer when a
        // message starts with the turn's words.
        let warm = vec![said(6, "From now on, use Postgres for storage."), reply(8), said(9, "Also add an index on user_id."), reply(10)];
        assert_eq!(opening_seq(&warm, 7, "From now on, use Postgres for storage."), Some(6));
        // An older node keeps attachments' notes after the words.
        let noted = vec![said(6, "From now on, use Postgres for storage.\n[attached: schema.sql]"), reply(8), said(9, "Also add an index on user_id."), reply(10)];
        assert_eq!(opening_seq(&noted, 7, "From now on, use Postgres for storage."), Some(6));
    }

    /// The look back stops at the transcript's first piece and no sooner:
    /// with exactly a page of pieces before the turn, or one more or fewer,
    /// a message shown by the very first is found and one never shown is not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_look_back_for_a_message_ends_at_the_first_piece() {
        const SAID: &str = "From now on, use Postgres for storage.";
        let dir = std::env::temp_dir().join(format!("pill-hub-decision-look-back-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx).unwrap();
        let mut ids = IdGen::new();
        let (node, member): (NodeId, MemberId) = (ids.id(1), ids.id(1));
        let page = SHOWN_PAGE as u64;
        for before in [0, 1, page - 1, page, page + 1, 2 * page, 2 * page + 1] {
            for shown in [true, false] {
                let thread: ThreadId = ids.id(1);
                for seq in 1..=before {
                    let entry = match seq {
                        1 if shown => EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: SAID.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: true, via_from: None, sender_name: None, attached: None },
                        _ => EntryBody::Text { text: "Noted.".into() },
                    };
                    let piece = EntryFrame { thread: thread.clone(), seq, at: seq as i64, block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
                    transcripts.take(&node, &piece);
                    transcripts.write(&node, piece).await;
                }
                transcripts.flush().await;
                let found = (shown && before > 0).then_some(1);
                assert_eq!(shown_before_seq(&transcripts, &thread, before + 1, SAID), found, "shown {shown}, {before} pieces before");
            }
        }
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A message shown once and run again until it was answered: found
    /// where it was shown, however many silent runs failed in between, and
    /// past a whole page of pieces. A member's steer into the turn that
    /// answered it is never taken for it, found or not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_run_again_many_times_is_found_where_it_was_first_shown() {
        const SAID: &str = "From now on, use Postgres for storage.";
        const STEER: &str = "From now on, use Postgres for storage. Also add an index on user_id.";
        let dir = std::env::temp_dir().join(format!("pill-hub-decision-source-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx).unwrap();
        let mut ids = IdGen::new();
        let (node, member): (NodeId, MemberId) = (ids.id(1), ids.id(1));
        // Each a thread whose message, shown or not, failed `silent` runs of
        // `streamed` pieces taken back, then was steered and answered.
        for (shown, silent, streamed) in [(true, 1, 0), (true, 12, 0), (true, 3, 400), (false, 12, 0)] {
            let thread: ThreadId = ids.id(1);
            let mut pieces: Vec<EntryFrame> = Vec::new();
            let mut add = |entry: Option<EntryBody>, turn: Option<TurnMark>, retract: bool| {
                let seq = pieces.len() as u64 + 1;
                pieces.push(EntryFrame { thread: thread.clone(), seq, at: seq as i64, block: seq, open: false, entry, detail: None, turn, ask: None, retract });
                seq
            };
            let by_member = |text: &str| Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: text.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: true, via_from: None, sender_name: None, attached: None });
            let started = || Some(TurnMark::Started { harness: None, model: None, member: true, grant: None, turn_id: None });
            let ended = |outcome: TurnOutcome| Some(TurnMark::Ended { outcome, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None });
            add(by_member("An older message"), None, false);
            let opener = add(by_member(if shown { SAID } else { "Another message" }), None, false);
            for _ in 0..=silent {
                add(None, started(), false);
                for _ in 0..streamed {
                    add(None, None, true);
                }
                add(None, ended(TurnOutcome::Failed), false);
            }
            let began = add(None, started(), false);
            add(by_member(STEER), None, false);
            add(Some(EntryBody::Text { text: "Noted.".into() }), None, false);
            let over = add(None, ended(TurnOutcome::Completed), false);
            for piece in pieces {
                transcripts.take(&node, &piece);
                transcripts.write(&node, piece).await;
            }
            transcripts.flush().await;

            let message = QueuedMessage { id: "failed-1".into(), text: SAID.into(), by: Actor::Member { member: member.clone() }, at: 0, via: None, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key: false, attached: None, opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: true };
            assert_eq!(source_seq_of(&transcripts, &thread, began, over, &message), shown.then_some(opener), "shown {shown}, {silent} silent runs of {streamed}");
        }
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
