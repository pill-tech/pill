//! `threads.search`: Search's opt-in "Search thread text". Finds words in
//! what was said in the threads the caller may see, newest first, a page at
//! a time.
//!
//! Who sees what is decided before the index is read: the member (not
//! revoked) every thread, a thread what `crate::reads::sight_of` lets it
//! see (sealed compartments, straddlers and held assistant conversations
//! kept apart). Those threads, held to `project` and `kind`, are the only
//! ones the query reads ([`crate::transcripts::Transcripts::search_threads`]), so matches in
//! threads left out never crowd out the ones asked for. A hidden Hive
//! check-in is never searched. A thread naming a project it may not see is
//! refused exactly as one naming no project is.
//!
//! A thread finds only what Memory would give it: a thread whose own
//! project's memory is off is refused in Memory's words ([`MEMORY_OFF`]),
//! no thread of a project whose memory is off is searched, and nothing
//! said before a project's memory came on (`memory.since`) is found, that
//! floor held in the query so pages stay exact. The member's own Search is
//! not Memory: it finds every thread, whatever a project's memory says.
//! A query with no word finds nothing, and reads no thread to say so.
//!
//! `kind` is `discussions` as the app lists a project's Discussions
//! (`client/app/src/thread/messageable.ts`), or `threads` for every other.
//!
//! `thread.find` is Find (`Cmd+F`) inside one thread ([`find`]): exact
//! substrings, newest first, read through the thread's own token in the
//! index, and on request the threads linked to it ([`linked`]), under the
//! same sight and Memory rules.

use std::collections::{HashMap, HashSet};

use pill_proto::reads::{
    parse_thread_find_cursor, parse_threads_search_cursor, ThreadFindArgs, ThreadFindHit, ThreadFindRelation, ThreadFindResult, ThreadSearchHit, ThreadSearchKind, ThreadsSearchArgs, ThreadsSearchResult, THREADS_SEARCH_DEFAULT_LIMIT,
    THREADS_SEARCH_MAX_LIMIT, THREADS_SEARCH_QUERY_MAX, THREAD_FIND_DEFAULT_LIMIT, THREAD_FIND_EXTRA_MOST, THREAD_FIND_MAX_LIMIT, THREAD_FIND_QUERY_MAX,
};
use pill_proto::{Actor, Ask, Contact, Item, Member, MemberRole, Millis, Page, ParentAs, Project, ProjectId, ProjectRole, Role, RoleId, Scope, SessionContext, Thread, ThreadId, ThreadOrigin};
use serde_json::Value;

use crate::record::Record;
use crate::registry::ReadWith;
use crate::transcripts::said;

/// What a caller is told of what it may not see (a project, a row), and of
/// what is not there: the same words, so neither is told from the other and
/// a sealed compartment's ids tell nothing. Said by `reads.rs` too.
pub const NOT_SEEN: &str = "there is no such thing this caller may see";

/// What a thread whose own project's memory is off is told, in Memory's
/// words: it searches no thread text at all.
pub const MEMORY_OFF: &str = "memory is off for the thread's project: its threads have no memory";

/// What a search reads of a thread: enough to say who sees it, which kind it
/// is and what a hit of it is called. The rest of its row (its queue, what
/// it heard and sent, its versions) is never built.
#[derive(Clone, Debug, serde::Deserialize)]
struct ThreadRead {
    id: ThreadId,
    #[serde(default)]
    project: Option<ProjectId>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    role: Option<RoleId>,
    origin: ThreadOrigin,
    #[serde(default)]
    parent: Option<pill_proto::ThreadParent>,
    #[serde(default)]
    outcomes: Vec<pill_proto::OutcomeId>,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    turn_by: Option<Actor>,
    #[serde(default)]
    joined_at: Option<Millis>,
    #[serde(default)]
    project_setup: bool,
}

impl ThreadRead {
    /// [`kind_of`] this thread.
    fn kind(&self, roles: &HashMap<RoleId, Role>) -> Option<ThreadSearchKind> {
        // As `Thread::members_discussion`, which the tests hold it to.
        let members = !matches!(self.origin, ThreadOrigin::Thread { .. } | ThreadOrigin::Hub { .. }) || self.project_setup || self.pinned || self.joined_at.is_some() || matches!(self.turn_by, Some(Actor::Member { .. }));
        let shape = Shape { project: self.project.is_some(), role: self.role.as_ref(), origin: &self.origin, parent: self.parent.as_ref(), no_outcomes: self.outcomes.is_empty(), members };
        shape.kind(roles)
    }
}

/// What of a thread tells its kind.
struct Shape<'a> {
    project: bool,
    role: Option<&'a RoleId>,
    origin: &'a ThreadOrigin,
    parent: Option<&'a pill_proto::ThreadParent>,
    no_outcomes: bool,
    /// Whether a Hive discussion is the member's: any not opened by an agent
    /// or the hub, or one he pinned, wrote in (`joined_at`) or took a turn
    /// in (`Thread::members_discussion`).
    members: bool,
}

impl<'a> From<&'a Thread> for Shape<'a> {
    fn from(thread: &'a Thread) -> Shape<'a> {
        Shape { project: thread.project.is_some(), role: thread.role.as_ref(), origin: &thread.origin, parent: thread.parent.as_ref(), no_outcomes: thread.outcomes.is_empty(), members: thread.members_discussion() }
    }
}

/// Which of Search's thread kinds `thread` is: none for a hidden Hive
/// check-in, which is never searched.
pub fn kind_of(thread: &Thread, roles: &HashMap<RoleId, Role>) -> Option<ThreadSearchKind> {
    Shape::from(thread).kind(roles)
}

/// Whether a thread is one of a project's Discussions as the app lists
/// them: never a routine's run or a helper; Hive's (or not yet named Hive's,
/// with no role) when it is the member's own; or a member's own thread
/// moved in under a workspace role, with no outcomes.
pub fn is_discussion(thread: &Thread, roles: &HashMap<RoleId, Role>) -> bool {
    Shape::from(thread).is_discussion(roles)
}

impl Shape<'_> {
    fn kind(&self, roles: &HashMap<RoleId, Role>) -> Option<ThreadSearchKind> {
        if self.origin.is_hidden_hub() {
            return None;
        }
        Some(if self.is_discussion(roles) { ThreadSearchKind::Discussions } else { ThreadSearchKind::Threads })
    }

    fn is_discussion(&self, roles: &HashMap<RoleId, Role>) -> bool {
        if !self.project || matches!(self.origin, ThreadOrigin::Routine { .. }) {
            return false;
        }
        if self.parent.is_some_and(|parent| parent.parent_as == ParentAs::Helper) {
            return false;
        }
        let role = self.role.and_then(|id| roles.get(id));
        let hive = self.role.is_none() || role.is_some_and(|role| role.project_role == Some(ProjectRole::Hive));
        if hive && self.members {
            return true;
        }
        matches!(self.origin, ThreadOrigin::Member { .. }) && self.no_outcomes && role.is_some_and(|role| matches!(role.scope, Scope::Workspace))
    }
}

/// A thread searched: what a hit of it says of it.
struct Candidate {
    title: String,
    project: Option<ProjectId>,
    project_name: Option<String>,
    kind: ThreadSearchKind,
    /// What was said before this is not found (a thread's caller, by its
    /// project's memory); none, from the start.
    since: Option<Millis>,
}

/// From when Memory remembers a thread of `project`: none when that
/// project's memory is off; a thread outside any project, or of a project
/// gone, from the start.
fn remembered_from(store: &pill_record::SqliteStore, project: Option<&ProjectId>) -> Result<Option<Millis>, pill_record::StoreError> {
    let Some(project) = project else { return Ok(Some(0)) };
    Ok(match store.find::<Project>(project.as_str())? {
        Some(row) => row.settings.memory.remembered_from(),
        None => Some(0),
    })
}

/// Answers `threads.search` for `actor`.
pub async fn search(record: &Record, with: &ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let args = if args.is_null() { serde_json::json!({}) } else { args };
    let asked: ThreadsSearchArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `threads.search`: {err}"))?;
    if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. }) {
        return Err("this read is a member's or a thread's".into());
    }
    let cursor = asked.cursor.as_deref().map(parse_threads_search_cursor).transpose()?;
    let query = asked.query.trim().to_owned();
    if query.chars().count() > THREADS_SEARCH_QUERY_MAX {
        return Err(format!("`query` is at most {THREADS_SEARCH_QUERY_MAX} characters"));
    }
    let limit = asked.limit.unwrap_or(THREADS_SEARCH_DEFAULT_LIMIT).clamp(1, THREADS_SEARCH_MAX_LIMIT) as usize;
    let transcripts = with.transcripts.ok_or("thread text is searched on the hub")?;
    // A query with no word finds nothing: known before any thread is read.
    let matching = said::match_all(&query);

    // Who may see what, and the project asked for, before anything else:
    // a refusal never depends on what the index holds.
    let (who, project, kind, wants) = (actor.clone(), asked.project.clone(), asked.kind, matching.is_some());
    let candidates = record
        .read_bulk("thread_search", move |store| {
            let seen: Option<crate::reads::Sight> = match &who {
                Actor::Member { member } => match store.find::<Member>(member.as_str())? {
                    Some(row) if !row.revoked => None,
                    _ => return Ok(Err("a revoked member reads nothing".to_owned())),
                },
                Actor::Thread { thread } => {
                    let Some(row) = store.find::<Thread>(thread.as_str())? else {
                        return Ok(Err(format!("thread {thread} does not exist")));
                    };
                    // A thread reads what was said as Memory lets it: none
                    // at all when its own project's memory is off.
                    if remembered_from(store, row.project.as_ref())?.is_none() {
                        return Ok(Err(MEMORY_OFF.to_owned()));
                    }
                    Some(crate::reads::sight_of(store, row)?)
                }
                _ => return Ok(Err("this read is a member's or a thread's".to_owned())),
            };
            if let Some(asked) = &project {
                let sees = store.find::<Project>(asked.as_str())?.is_some() && seen.as_ref().is_none_or(|sight| sight.sees_project(asked));
                if !sees {
                    return Ok(Err(NOT_SEEN.to_owned()));
                }
            }
            if !wants {
                return Ok(Ok(HashMap::new()));
            }
            // Each project's name, and from when Memory remembers it.
            let projects: HashMap<ProjectId, (String, Option<Millis>)> = store.all::<Project>()?.into_iter().map(|p| (p.id, (p.name, p.settings.memory.remembered_from()))).collect();
            let roles: HashMap<RoleId, Role> = store.all::<Role>()?.into_iter().map(|role| (role.id.clone(), role)).collect();
            let mut out: HashMap<ThreadId, Candidate> = HashMap::new();
            // A project asked for reads its own threads alone, by index; and
            // each thread only as far as a search needs.
            for thread in store.threads_as::<ThreadRead>(project.as_ref())? {
                if seen.as_ref().is_some_and(|sight| !sight.sees_thread_id(&thread.id)) {
                    continue;
                }
                if project.as_ref().is_some_and(|asked| thread.project.as_ref() != Some(asked)) {
                    continue;
                }
                let Some(its) = thread.kind(&roles) else { continue };
                if kind.is_some_and(|wanted| wanted != its) {
                    continue;
                }
                let held = thread.project.as_ref().and_then(|p| projects.get(p));
                // A thread finds only what Memory gives it: nothing of a
                // project whose memory is off, nothing said before its
                // memory came on. The member's own search is not Memory.
                let since = match (&seen, held) {
                    (None, _) | (Some(_), None) => None,
                    (Some(_), Some((_, None))) => continue,
                    (Some(_), Some((_, Some(since)))) => Some(*since).filter(|since| *since > 0),
                };
                let project_name = held.map(|(name, _)| name.clone());
                out.insert(thread.id.clone(), Candidate { title: thread.title, project: thread.project, project_name, kind: its, since });
            }
            Ok(Ok(out))
        })
        .await
        .map_err(|err| err.to_string())??;

    let Some(matching) = matching else {
        return answer(query, Vec::new(), false, None);
    };
    if candidates.is_empty() {
        return answer(query, Vec::new(), false, None);
    }
    let mut allowed: Vec<(ThreadId, Option<Millis>)> = candidates.iter().map(|(id, c)| (id.clone(), c.since)).collect();
    allowed.sort();
    let (found, more) = {
        let store = transcripts.clone();
        tokio::task::spawn_blocking(move || store.search_threads(&matching, &allowed, cursor, limit)).await.map_err(|err| err.to_string())??
    };
    let next_cursor = more.then(|| found.last().map(|hit| format!("{}:{}", hit.at, hit.id))).flatten();

    // Who said each, as the member reads it.
    let named = speakers_named(record, actor, found.iter().map(|hit| (hit.speaker.clone(), hit.thread.clone()))).await?;

    // Each hit's cursor, kept beside it: a thread's page cut to the cap
    // reads on from the last it kept.
    let mut keys: Vec<String> = Vec::with_capacity(found.len());
    let hits: Vec<ThreadSearchHit> = found
        .into_iter()
        .filter_map(|hit| {
            let thread = candidates.get(&hit.thread)?;
            keys.push(format!("{}:{}", hit.at, hit.id));
            let speaker = named.name(&hit.speaker, &hit.thread);
            let hit_thread = hit.thread;
            Some(ThreadSearchHit {
                thread_id: hit_thread.clone(),
                title: named.title(&hit_thread, &thread.title),
                project: thread.project.clone(),
                project_name: thread.project_name.clone(),
                kind: thread.kind,
                seq: hit.seq,
                last_seq: hit.last_seq,
                at: hit.at,
                snippet: hit.snippet,
                excerpt: hit.excerpt,
                speaker,
                message_kind: hit.kind,
            })
        })
        .collect();
    let whole = answer(query, hits, more, next_cursor)?;
    Ok(match actor {
        Actor::Thread { .. } => capped(whole, &keys, crate::reads::THREAD_PAGE_CAP),
        _ => whole,
    })
}

/// Who said what, as the member reads it: a member by name (the owner as
/// `You`), a contact by name, another thread, the system, else the agent
/// (the assistant's, in one of its conversations).
struct Speakers {
    named: HashMap<String, String>,
    assistants: HashSet<ThreadId>,
    /// How the contacts' conversations among them are titled to the caller
    /// (`SqliteStore::contact_words`): none for the member.
    words: HashMap<ThreadId, pill_proto::ContactWords>,
}

impl Speakers {
    fn title(&self, thread: &ThreadId, title: &str) -> String {
        match self.words.get(thread) {
            Some(words) if !title.trim().is_empty() => words.title(title),
            _ => title.to_owned(),
        }
    }

    fn name(&self, speaker: &str, thread: &ThreadId) -> String {
        match self.named.get(speaker).filter(|name| !name.is_empty()) {
            Some(name) => name.clone(),
            None if self.assistants.contains(thread) => "Your assistant".to_owned(),
            None => "Agent".to_owned(),
        }
    }
}

async fn speakers_named(record: &Record, actor: &Actor, entries: impl Iterator<Item = (String, ThreadId)>) -> Result<Speakers, String> {
    let (speakers, threads): (HashSet<String>, HashSet<ThreadId>) = entries.unzip();
    let actor = actor.clone();
    record
        .read(move |store| {
            let mut named: HashMap<String, String> = HashMap::new();
            for speaker in speakers {
                let name = match speaker.split_once(':') {
                    Some(("member", id)) => match store.find::<Member>(id)? {
                        Some(member) if member.role == MemberRole::Owner => "You".to_owned(),
                        Some(member) => member.name,
                        None => "A member".to_owned(),
                    },
                    Some(("contact", id)) => store.find::<Contact>(id)?.map(|c| c.name_for(&actor)).unwrap_or_else(|| "A contact".to_owned()),
                    Some(("thread", _)) => "Another thread".to_owned(),
                    None if speaker == "system" => "System".to_owned(),
                    _ => String::new(),
                };
                named.insert(speaker, name);
            }
            let mut rows: Vec<Thread> = Vec::new();
            if !matches!(actor, Actor::Member { .. }) {
                for thread in &threads {
                    rows.extend(store.find::<Thread>(thread.as_str())?);
                }
            }
            let words = store.contact_words(&actor, &rows).map_err(|why| pill_record::StoreError::Refused(Box::new(why)))?;
            let assistants: HashSet<ThreadId> = threads
                .into_iter()
                .filter(|thread| store.attribution(&actor, thread).ok().flatten().is_some_and(|source| source.context == SessionContext::MessageAssistant))
                .collect();
            Ok(Speakers { named, assistants, words })
        })
        .await
        .map_err(|err| err.to_string())
}

/// The characters of an excerpt or snippet a capped page keeps.
const CAPPED_WORDS_MOST: usize = 160;

/// A thread's page of hits held to `cap` bytes (Hill-Climb Wave 5C): its
/// free text first (each excerpt cut short, then left out, then each
/// snippet cut short), then hits from its end, `next_cursor` reading on
/// from the last kept and `more.hits` counting those left off. At least
/// one hit is kept.
fn capped(mut page: Value, keys: &[String], cap: usize) -> Value {
    use crate::projection::json_bytes;
    let cut = |page: &mut Value, key: &str, most: Option<usize>| {
        for hit in page["hits"].as_array_mut().into_iter().flatten() {
            let Some(map) = hit.as_object_mut() else { continue };
            match most {
                Some(most) => {
                    if let Some(short) = map.get(key).and_then(Value::as_str).and_then(|text| pill_proto::cut_at_word(text, most)) {
                        map.insert(key.to_owned(), Value::String(balanced(short)));
                    }
                }
                None => drop(map.remove(key)),
            }
        }
    };
    for (key, most) in [("excerpt", Some(CAPPED_WORDS_MOST)), ("excerpt", None), ("snippet", Some(CAPPED_WORDS_MOST))] {
        if json_bytes(&page) <= cap {
            return page;
        }
        cut(&mut page, key, most);
    }
    let reserve = 120;
    let total = page["hits"].as_array().map_or(0, Vec::len);
    let mut kept = total;
    while kept > 1 && json_bytes(&page) + reserve > cap {
        kept -= 1;
        if let Some(hits) = page["hits"].as_array_mut() {
            hits.truncate(kept);
        }
    }
    if kept < total {
        page["has_more"] = Value::Bool(true);
        if let Some(key) = keys.get(kept - 1) {
            page["next_cursor"] = Value::String(key.clone());
        }
        page["more"] = serde_json::json!({ "hits": total - kept });
    }
    page
}

/// A cut snippet whose last `[` opens a mark its cut closed off: cut
/// again before that `[`, so every `[found]` it shows is whole.
fn balanced(cut: String) -> String {
    let body = cut.strip_suffix('…').unwrap_or(&cut);
    match (body.rfind('['), body.rfind(']')) {
        (Some(open), close) if close.is_none_or(|close| close < open) => format!("{}…", body[..open].trim_end()),
        _ => cut,
    }
}

fn answer(query: String, hits: Vec<ThreadSearchHit>, has_more: bool, next_cursor: Option<String>) -> Result<Value, String> {
    serde_json::to_value(ThreadsSearchResult { query, hits, has_more, next_cursor }).map_err(|err| err.to_string())
}

#[cfg(test)]
mod capped_page {
    use super::*;
    use serde_json::json;

    fn page(hits: usize, words: usize) -> (Value, Vec<String>) {
        let text = "found words in what was said ".repeat(words);
        let hits: Vec<Value> = (0..hits).map(|n| json!({ "thread_id": format!("thr_01JD{n:022}"), "title": "A thread", "at": 1_000 - n, "snippet": text, "excerpt": text, "speaker": "Agent" })).collect();
        let keys = (0..hits.len()).map(|n| format!("{}:hit{n}", 1_000 - n)).collect();
        (json!({ "query": "found", "hits": hits, "has_more": false }), keys)
    }

    /// A small page is whole; a big one loses its free text first, then
    /// its last hits, reading on from the last it kept.
    #[test]
    fn a_threads_page_is_held_to_the_cap() {
        let (small, keys) = page(2, 2);
        assert_eq!(capped(small.clone(), &keys, 3_800), small);

        let (big, keys) = page(4, 20);
        let cut = capped(big, &keys, 3_800);
        assert!(crate::projection::json_bytes(&cut) <= 3_800, "{cut}");
        assert_eq!(cut["hits"].as_array().unwrap().len(), 4, "free text went first: {cut}");
        assert!(cut["hits"][0].get("excerpt").is_none() || cut["hits"][0]["excerpt"].as_str().unwrap().chars().count() <= CAPPED_WORDS_MOST);
        assert_eq!(cut["has_more"], false);

        let (many, keys) = page(60, 20);
        let cut = capped(many, &keys, 3_800);
        assert!(crate::projection::json_bytes(&cut) <= 3_800, "{} B", crate::projection::json_bytes(&cut));
        let kept = cut["hits"].as_array().unwrap().len();
        assert!((1..60).contains(&kept));
        assert_eq!(cut["has_more"], true);
        assert_eq!(cut["more"]["hits"], 60 - kept);
        assert_eq!(cut["next_cursor"], keys[kept - 1]);
    }

    /// A snippet cut inside a long unspaced token keeps its marks whole:
    /// a `[` its cut left open is cut off too.
    #[test]
    fn a_cut_snippet_never_leaves_a_mark_open() {
        let token = format!("{}[found]{}", "x".repeat(155), "y".repeat(40));
        let (mut many, keys) = page(60, 20);
        for hit in many["hits"].as_array_mut().unwrap() {
            hit["snippet"] = json!(token);
        }
        let cut = capped(many, &keys, 3_800);
        let snippet = cut["hits"][0]["snippet"].as_str().unwrap();
        assert!(snippet.ends_with('…'), "{snippet}");
        assert_eq!(snippet.matches('[').count(), snippet.matches(']').count(), "{snippet}");
        assert_eq!(balanced("before [fou…".to_owned()), "before…");
        assert_eq!(balanced("a [found] b…".to_owned()), "a [found] b…");
        assert_eq!(balanced("[found] and [ag…".to_owned()), "[found] and…");
    }
}

/// The most threads `thread.find` reads beside the origin when it follows
/// the threads linked to it (`include_linked`).
pub const LINKED_MOST: usize = 64;
/// How far up and down helpers and handoffs are followed.
const LINK_DEPTH: usize = 16;
/// The room each group of linked threads ([`linked`]) is kept, in its
/// order, out of [`LINKED_MOST`]: what one group leaves goes to the next
/// that has more, so many old helpers never take every place.
const LINKED_ROOM: [usize; 5] = [16, 16, 8, 12, 12];

/// The threads linked to `origin`, each once, with how, in groups: its
/// parents (the nearest first); its helpers and handoffs and theirs; its
/// parent's other helpers; the other threads that claimed the same task;
/// a contact's other conversations. Every group but the parents newest
/// first (latest active, then latest made). Nothing here says who may see
/// them.
fn linked(origin: &Thread, all: &HashMap<ThreadId, Thread>, items: &[Item]) -> [Vec<(ThreadId, ThreadFindRelation)>; 5] {
    let mut had: HashSet<ThreadId> = HashSet::from([origin.id.clone()]);
    let mut groups: [Vec<(ThreadId, ThreadFindRelation)>; 5] = Default::default();
    let by_link = |parent_as: ParentAs, up: bool| match (parent_as, up) {
        (ParentAs::Handoff, _) => ThreadFindRelation::Handoff,
        // A fork sits under its source: found up from it as its parent,
        // and down from the source as its child.
        (ParentAs::Helper | ParentAs::Fork, true) => ThreadFindRelation::Parent,
        (ParentAs::Helper | ParentAs::Fork, false) => ThreadFindRelation::Child,
    };
    let newest = |list: &mut Vec<(ThreadId, ThreadFindRelation)>| {
        list.sort_by(|a, b| {
            let active = |id: &ThreadId| all.get(id).and_then(|row| row.last_at).unwrap_or(0);
            active(&b.0).cmp(&active(&a.0)).then(b.0.cmp(&a.0))
        });
    };
    // Up.
    let mut at = origin;
    for _ in 0..LINK_DEPTH {
        let Some(parent) = &at.parent else { break };
        if had.insert(parent.thread.clone()) {
            groups[0].push((parent.thread.clone(), by_link(parent.parent_as, true)));
        }
        match all.get(&parent.thread) {
            Some(row) => at = row,
            None => break,
        }
    }
    // Down.
    let mut children: HashMap<&ThreadId, Vec<&Thread>> = HashMap::new();
    for row in all.values() {
        if let Some(parent) = &row.parent {
            children.entry(&parent.thread).or_default().push(row);
        }
    }
    let mut queue = std::collections::VecDeque::from([(&origin.id, 0usize)]);
    while let Some((id, depth)) = queue.pop_front() {
        for child in children.get(id).map(Vec::as_slice).unwrap_or_default() {
            let parent_as = child.parent.as_ref().map_or(ParentAs::Helper, |parent| parent.parent_as);
            if had.insert(child.id.clone()) {
                groups[1].push((child.id.clone(), by_link(parent_as, false)));
                if depth + 1 < LINK_DEPTH {
                    queue.push_back((&child.id, depth + 1));
                }
            }
        }
    }
    // Beside: its parent's other helpers.
    if let Some(parent) = origin.parent.as_ref().filter(|parent| parent.parent_as == ParentAs::Helper) {
        for sibling in children.get(&parent.thread).map(Vec::as_slice).unwrap_or_default() {
            if sibling.parent.as_ref().is_some_and(|link| link.parent_as == ParentAs::Helper) && had.insert(sibling.id.clone()) {
                groups[2].push((sibling.id.clone(), ThreadFindRelation::Sibling));
            }
        }
    }
    // The task it claimed (or claims): every other claim of it.
    for item in items {
        let mut of_it: Vec<&ThreadId> = item.past_claims.iter().map(|past| &past.thread).collect();
        if let Some(claim) = &item.claim {
            of_it.push(&claim.thread);
        }
        if of_it.contains(&&origin.id) {
            for claim in of_it {
                if had.insert(claim.clone()) {
                    groups[3].push((claim.clone(), ThreadFindRelation::PastClaim));
                }
            }
        }
    }
    // A contact's other conversations.
    if let Some(contact) = origin.assistant.as_ref().map(|tag| &tag.contact_id) {
        for row in all.values().filter(|row| row.assistant.as_ref().is_some_and(|tag| &tag.contact_id == contact)) {
            if had.insert(row.id.clone()) {
                groups[4].push((row.id.clone(), ThreadFindRelation::Stitched));
            }
        }
    }
    for group in groups.iter_mut().skip(1) {
        newest(group);
    }
    groups
}

/// How many of each group of linked threads (of `sizes`, those the caller
/// may search) are read: each its room ([`LINKED_ROOM`]), then what is left
/// of [`LINKED_MOST`] to each group in order; and whether any is left out.
fn by_room(sizes: [usize; 5]) -> ([usize; 5], bool) {
    let mut taken = [0usize; 5];
    for (n, size) in sizes.iter().enumerate() {
        taken[n] = (*size).min(LINKED_ROOM[n]);
    }
    let mut spare = LINKED_MOST.saturating_sub(taken.iter().sum());
    for (n, size) in sizes.iter().enumerate() {
        let more = (size - taken[n]).min(spare);
        taken[n] += more;
        spare -= more;
    }
    (taken, sizes.iter().zip(taken).any(|(size, taken)| *size > taken))
}

/// A thread `thread.find` reads.
struct Searched {
    thread: ThreadId,
    title: String,
    relation: ThreadFindRelation,
    since: Option<Millis>,
    versions: Vec<pill_proto::ThreadVersion>,
}

/// Who `thread.find` reads, as the record says.
struct Plan {
    searched: Vec<Searched>,
    /// Whether the origin is among them (a thread's caller finds nothing of
    /// a project whose memory is off).
    origin: bool,
    linked_truncated: bool,
}

/// Of the asks and pages each thread shows (`shown`, by their ids), those
/// whose title holds `needle`, with it. A thread (`reader`) reading where one
/// is shown may still not see it: an ask names other work (a draft merged
/// into it, an item, a sign-in), and either may have gone behind a sealed
/// wall since. So each is held to its sight, as `entities.resolve` gives its
/// chip: an ask by `reads::asks_seen`, a page by `reads::page_seen`. None
/// (`reader`): the member, who sees them all.
fn shown_titled(store: &pill_record::SqliteStore, reader: Option<&Thread>, needle: &said::Needle, shown: Vec<Vec<String>>) -> Result<Vec<Vec<(String, String)>>, pill_record::StoreError> {
    let holds = |title: &str| needle.scan(&pill_record::redact::secrets(title), 0).0 > 0;
    // Each once, however many threads show it.
    let (mut asks, mut pages): (HashMap<String, Ask>, HashMap<String, Page>) = Default::default();
    for id in shown.iter().flatten().collect::<HashSet<_>>() {
        if id.starts_with("pag_") {
            pages.extend(store.find::<Page>(id)?.filter(|page| holds(&page.title)).map(|page| (id.clone(), page)));
        } else {
            asks.extend(store.find::<Ask>(id)?.filter(|ask| holds(&ask.title)).map(|ask| (id.clone(), ask)));
        }
    }
    if let Some(reader) = reader.filter(|_| !asks.is_empty() || !pages.is_empty()) {
        let rows = asks.values().map(serde_json::to_value).collect::<Result<Vec<_>, _>>()?;
        let mut threads = crate::reads::threads_named(store, &rows.iter().collect::<Vec<_>>())?;
        threads.extend(pages.values().filter_map(|page| page.thread.clone()));
        let sight = crate::reads::sight_among_bounded(store, reader, threads)?;
        asks = crate::reads::asks_seen(store, &sight, asks.into_values().collect())?.into_iter().map(|ask| (ask.id.to_string(), ask)).collect();
        let mut seen = HashMap::with_capacity(pages.len());
        for (id, page) in pages {
            if crate::reads::page_seen(store, &sight, &page)? {
                seen.insert(id, page);
            }
        }
        pages = seen;
    }
    let title = |id: &String| asks.get(id).map(|ask| &ask.title).or_else(|| pages.get(id).map(|page| &page.title)).cloned();
    Ok(shown.into_iter().map(|ids| ids.into_iter().filter_map(|id| title(&id).map(|title| (id, title))).collect()).collect())
}

/// Answers `thread.find` for `actor`: Find in one thread (and, asked, the
/// threads linked to it), each thread read through its own token in the
/// index. Who may see what is decided as `threads.search` decides it, and
/// before the index is read: a thread names an origin, or an extra thread,
/// it may not see (or a hidden Hive check-in, unless it is that thread) and
/// is refused as for one that is not there; a linked thread it may not see
/// is left out. A thread finds only what Memory gives it ([`MEMORY_OFF`],
/// each project's floor), and an ask or a page a thread shows by its title
/// only where it sees that ask or page itself ([`shown_titled`]).
pub async fn find(record: &Record, with: &ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let args = if args.is_null() { serde_json::json!({}) } else { args };
    let asked: ThreadFindArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `thread.find`: {err}"))?;
    if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. }) {
        return Err("this read is a member's or a thread's".into());
    }
    let cursor = asked.cursor.as_deref().map(parse_thread_find_cursor).transpose()?;
    if asked.query.chars().count() > THREAD_FIND_QUERY_MAX {
        return Err(format!("`query` is at most {THREAD_FIND_QUERY_MAX} characters"));
    }
    if asked.extra_threads.len() > THREAD_FIND_EXTRA_MOST {
        return Err(format!("`extra_threads` names at most {THREAD_FIND_EXTRA_MOST} threads"));
    }
    let limit = asked.limit.unwrap_or(THREAD_FIND_DEFAULT_LIMIT).clamp(1, THREAD_FIND_MAX_LIMIT) as usize;
    let transcripts = with.transcripts.ok_or("thread text is searched on the hub")?;

    let (who, origin, extra, include_linked) = (actor.clone(), asked.thread.clone(), asked.extra_threads.clone(), asked.include_linked);
    let plan: Plan = record
        .read(move |store| {
            let seen: Option<crate::reads::Sight> = match &who {
                Actor::Member { member } => match store.find::<Member>(member.as_str())? {
                    Some(row) if !row.revoked => None,
                    _ => return Ok(Err("a revoked member reads nothing".to_owned())),
                },
                Actor::Thread { thread } => {
                    let Some(row) = store.find::<Thread>(thread.as_str())? else {
                        return Ok(Err(format!("thread {thread} does not exist")));
                    };
                    if remembered_from(store, row.project.as_ref())?.is_none() {
                        return Ok(Err(MEMORY_OFF.to_owned()));
                    }
                    Some(crate::reads::sight_of(store, row)?)
                }
                _ => return Ok(Err("this read is a member's or a thread's".to_owned())),
            };
            // A hidden Hive check-in is never searched, but by itself.
            let caller = match &who {
                Actor::Thread { thread } => Some(thread.clone()),
                _ => None,
            };
            let named = |row: &Thread| seen.as_ref().is_none_or(|sight| sight.sees_thread(row)) && (!row.origin.is_hidden_hub() || caller.as_ref() == Some(&row.id));
            let Some(origin) = store.find::<Thread>(origin.as_str())?.filter(|row| named(row)) else {
                return Ok(Err(NOT_SEEN.to_owned()));
            };
            // From when Memory gives a thread caller each project's words;
            // none, not at all. The member's own Find is not Memory.
            let mut floors: HashMap<ProjectId, Option<Millis>> = HashMap::new();
            let mut floor = |row: &Thread| -> Result<Option<Option<Millis>>, pill_record::StoreError> {
                if seen.is_none() {
                    return Ok(Some(None));
                }
                let Some(project) = &row.project else { return Ok(Some(None)) };
                let from = match floors.get(project) {
                    Some(from) => *from,
                    None => {
                        let from = remembered_from(store, Some(project))?;
                        floors.insert(project.clone(), from);
                        from
                    }
                };
                Ok(from.map(|since| Some(since).filter(|since| *since > 0)))
            };
            let as_searched = |row: &Thread, relation: ThreadFindRelation, since: Option<Millis>| Searched { thread: row.id.clone(), title: row.title.clone(), relation, since, versions: row.versions.clone() };
            let mut plan = Plan { searched: Vec::new(), origin: false, linked_truncated: false };
            if let Some(since) = floor(&origin)? {
                plan.searched.push(as_searched(&origin, ThreadFindRelation::Origin, since));
                plan.origin = true;
            }
            // The whole record is read only when more than one thread is.
            if !include_linked && extra.is_empty() {
                return Ok(Ok(plan));
            }
            let all: HashMap<ThreadId, Thread> = store.all::<Thread>()?.into_iter().map(|row| (row.id.clone(), row)).collect();
            let items: Vec<Item> = store.all::<Item>()?;
            let groups = linked(&origin, &all, &items);
            let mut had: HashSet<ThreadId> = HashSet::from([origin.id.clone()]);
            for thread in &extra {
                let Some(row) = all.get(thread).filter(|row| named(row)) else {
                    return Ok(Err(NOT_SEEN.to_owned()));
                };
                if !had.insert(row.id.clone()) {
                    continue;
                }
                let relation = groups.iter().flatten().find(|(id, _)| id == thread).map_or(ThreadFindRelation::Stitched, |(_, relation)| *relation);
                if let Some(since) = floor(row)? {
                    plan.searched.push(as_searched(row, relation, since));
                }
            }
            if include_linked {
                // Only those the caller may search take room.
                let mut open: [Vec<(&Thread, ThreadFindRelation, Option<Millis>)>; 5] = Default::default();
                for (n, group) in groups.iter().enumerate() {
                    for (thread, relation) in group {
                        let Some(row) = all.get(thread).filter(|row| seen.as_ref().is_none_or(|sight| sight.sees_thread(row)) && !row.origin.is_hidden_hub()) else { continue };
                        if had.contains(&row.id) {
                            continue;
                        }
                        if let Some(since) = floor(row)? {
                            open[n].push((row, *relation, since));
                        }
                    }
                }
                let (taken, truncated) = by_room(open.each_ref().map(Vec::len));
                plan.linked_truncated = truncated;
                for (group, take) in open.iter().zip(taken) {
                    for (row, relation, since) in group.iter().take(take) {
                        if had.insert(row.id.clone()) {
                            plan.searched.push(as_searched(row, *relation, *since));
                        }
                    }
                }
            }
            Ok(Ok(plan))
        })
        .await
        .map_err(|err| err.to_string())??;
    let searched = plan.searched;

    let cursor = match cursor {
        Some(read) => match searched.iter().position(|one| one.thread == read.thread) {
            Some(scope) => Some(said::FindCursor { scope, id: read.id, scan: read.scan, unfound: read.unfound }),
            None => return Err(format!("`cursor` names {}, not a thread this search reads: pass its `next_cursor` as it was", read.thread)),
        },
        None => None,
    };
    let linked_thread_count = searched.len().saturating_sub(usize::from(plan.origin)) as u32;
    let empty = |query: String| ThreadFindResult {
        query,
        origin: asked.thread.clone(),
        hits: Vec::new(),
        total_matches: 0,
        total_exact: true,
        other_versions_hits: 0,
        linked_thread_count,
        linked_truncated: plan.linked_truncated,
        scanned: false,
        has_more: false,
        next_cursor: None,
    };
    let needle = said::Needle::new(&asked.query);
    if needle.is_empty() || searched.is_empty() {
        return serde_json::to_value(empty(asked.query)).map_err(|err| err.to_string());
    }

    // The asks and pages shown in them whose titles hold the query.
    let threads: Vec<ThreadId> = searched.iter().map(|one| one.thread.clone()).collect();
    let shown = {
        let store = transcripts.clone();
        tokio::task::spawn_blocking(move || store.shown_inline(&threads)).await.map_err(|err| err.to_string())??
    };
    let (query_words, who) = (asked.query.clone(), actor.clone());
    let titled = record
        .read(move |store| {
            // The member finds every one; a thread, what it sees now.
            let reader = match &who {
                Actor::Thread { thread } => match store.find::<Thread>(thread.as_str())? {
                    Some(row) => Some(row),
                    // Gone since: it sees none.
                    None => return Ok(vec![Vec::new(); shown.len()]),
                },
                _ => None,
            };
            shown_titled(store, reader.as_ref(), &said::Needle::new(&query_words), shown)
        })
        .await
        .map_err(|err| err.to_string())?;

    let query = said::FindQuery {
        needle: asked.query.clone(),
        scopes: searched
            .iter()
            .zip(titled)
            .map(|(one, titled)| said::FindScope { thread: Some(one.thread.clone()), since: one.since, versions: one.versions.clone(), titled })
            .collect(),
        include_tools: asked.include_tools,
        include_earlier_versions: asked.include_earlier_versions,
        cursor,
        limit,
        scan_most: None,
        times: said::FindTimes::default(),
    };
    let page = {
        let store = transcripts.clone();
        tokio::task::spawn_blocking(move || store.find(&query)).await.map_err(|err| err.to_string())??
    };
    let named = speakers_named(record, actor, page.hits.iter().map(|hit| (hit.speaker.clone(), searched[hit.scope].thread.clone()))).await?;
    let next_cursor = page.next.map(|next| {
        let how = match (next.scan, next.unfound) {
            (true, _) => ":scan",
            (false, true) => ":unfound",
            (false, false) => "",
        };
        format!("{}:{}{how}", searched[next.scope].thread, next.id)
    });
    let hits: Vec<ThreadFindHit> = page
        .hits
        .into_iter()
        .map(|hit| {
            let one = &searched[hit.scope];
            ThreadFindHit {
                speaker: named.name(&hit.speaker, &one.thread),
                thread_id: one.thread.clone(),
                thread_title: named.title(&one.thread, &one.title),
                relation: one.relation,
                seq: hit.seq,
                last_seq: hit.last_seq,
                block: hit.block,
                at: hit.at,
                message_kind: hit.kind,
                snippet: hit.snippet,
                snippet_matches: hit.snippet_matches,
                match_count: hit.match_count,
                superseded: hit.superseded,
                version: hit.version,
            }
        })
        .collect();
    let result = ThreadFindResult {
        hits,
        total_matches: page.total_matches,
        total_exact: page.total_exact,
        other_versions_hits: page.other_versions_hits,
        scanned: page.scanned,
        has_more: page.has_more,
        next_cursor,
        ..empty(asked.query)
    };
    serde_json::to_value(result).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of threads narrowed by `search_kind` (`threads_page_scopes`,
    /// read from the feed's copy) tells Discussions from Threads exactly as
    /// `threads.search` does, over every shape of thread that bears on it.
    #[test]
    fn thread_search_kind_matches_a_page_of_threads_scoped_by_kind() {
        use serde_json::json;
        const PRJ: &str = "prj_01JD0000000000000000000002";
        const MEM: &str = "mem_01JD0000000000000000000003";
        let role = |n: u32, scope: Value, project_role: Option<&str>| -> Role {
            let mut row = json!({"id": format!("rol_01JD00000000000000000000{n:02}"), "scope": scope, "name": format!("Role {n}"), "rev": 1, "created_rev": 1});
            if let Some(r) = project_role {
                row["project_role"] = json!(r);
            }
            serde_json::from_value(row).unwrap()
        };
        let roles: HashMap<RoleId, Role> = [
            role(10, json!({"kind": "project", "project": PRJ}), Some("hive")),
            role(11, json!({"kind": "project", "project": PRJ}), Some("workhorse")),
            role(12, json!({"kind": "workspace"}), None),
            role(13, json!({"kind": "workspace"}), Some("hive")),
            role(14, json!({"kind": "project", "project": PRJ}), None),
        ]
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();
        let origins = [
            json!({"kind": "member", "member": MEM}),
            json!({"kind": "hub", "why": "Hive check-in", "hidden": true}),
            json!({"kind": "hub", "why": "Hive check-in", "hidden": true, "scope": {"kind": "outcome", "outcome": "out_01JD0000000000000000000021"}}),
            json!({"kind": "hub", "why": "A wake"}),
            json!({"kind": "hub", "why": "Dispatched", "scope": {"kind": "item", "item": "itm_01JD0000000000000000000022"}}),
            json!({"kind": "thread", "thread": "thr_01JD0000000000000000000001"}),
            json!({"kind": "routine", "routine": "rtn_01JD0000000000000000000024"}),
            json!({"kind": "routine", "routine": "rtn_01JD0000000000000000000024", "listed": true}),
            json!({"kind": "channel", "channel": "telegram", "contact": "ctc_01JD0000000000000000000023"}),
            json!({"kind": "import", "from": "claude"}),
        ];
        let role_ids = [None, Some("rol_01JD0000000000000000000010"), Some("rol_01JD0000000000000000000011"), Some("rol_01JD0000000000000000000012"), Some("rol_01JD0000000000000000000013"), Some("rol_01JD0000000000000000000014"), Some("rol_01JD0000000000000000000099")];
        let mut n = 0u32;
        let mut seen = HashMap::<Option<ThreadSearchKind>, u32>::new();
        for origin in &origins {
            for role in role_ids {
                for project in [Some(PRJ), None] {
                    for outcomes in [json!([]), json!(["out_01JD0000000000000000000021"])] {
                        for parent in [
                            Value::Null,
                            json!({"thread": "thr_01JD0000000000000000000001", "as": "helper"}),
                            json!({"thread": "thr_01JD0000000000000000000001", "as": "handoff"}),
                            // A member's fork: a thread of its own, never a helper, on both sides.
                            json!({"thread": "thr_01JD0000000000000000000001", "as": "fork"}),
                        ] {
                            for (pinned, joined, turn_by) in [(false, false, false), (true, false, false), (false, true, false), (false, false, true)] {
                                n += 1;
                                let mut row = json!({"id": format!("thr_01JD{:022}", n), "project": project, "state": "asleep", "origin": origin, "role": role,
                                    "outcomes": outcomes, "parent": parent, "pinned": pinned, "rev": n, "created_rev": n});
                                if joined {
                                    row["joined_at"] = json!(1_794_873_600_000i64);
                                }
                                if turn_by {
                                    row["turn_by"] = json!({"kind": "member", "member": MEM});
                                }
                                let thread: Thread = serde_json::from_value(row.clone()).unwrap_or_else(|e| panic!("{row}: {e}"));
                                let hub = kind_of(&thread, &roles);
                                assert_eq!(pill_sync::search_kind_of(&thread, &roles), hub, "{row}");
                                // And as a search reads it, never whole.
                                let searched: ThreadRead = serde_json::from_str(&serde_json::to_string(&thread).unwrap()).unwrap();
                                assert_eq!(searched.kind(&roles), hub, "{row}");
                                *seen.entry(hub).or_default() += 1;
                            }
                        }
                    }
                }
            }
        }
        // Every answer was reached, so the matrix tells them apart.
        for kind in [None, Some(ThreadSearchKind::Discussions), Some(ThreadSearchKind::Threads)] {
            assert!(seen.get(&kind).copied().unwrap_or(0) > 0, "{kind:?} never reached: {seen:?}");
        }
    }

    #[test]
    fn each_kind_of_link_keeps_its_room_and_what_is_left_goes_on() {
        // Many helpers alone: every place theirs.
        assert_eq!(by_room([0, 100, 0, 0, 0]), ([0, 64, 0, 0, 0], true));
        // Old helpers never crowd out the task's claims or a contact's.
        assert_eq!(by_room([2, 70, 5, 20, 20]), ([2, 33, 5, 12, 12], true));
        assert_eq!(by_room([3, 10, 2, 4, 1]), ([3, 10, 2, 4, 1], false));
        assert_eq!(by_room([0, 0, 0, 0, 0]), ([0; 5], false));
        assert_eq!(LINKED_ROOM.iter().sum::<usize>(), LINKED_MOST);
    }

    /// A fork is linked to its source both ways, as a child of it and it as
    /// the fork's parent, and is never taken for one of its helpers' siblings.
    #[test]
    fn a_fork_and_its_source_find_each_other() {
        let id = |n: usize| -> ThreadId { format!("thr_01ARZ3NDEKTSV4RRFF{n:08}").parse().unwrap() };
        let thread = |n: usize, parent: Option<(&str, usize)>| -> Thread {
            let member = serde_json::json!({ "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5F01" });
            let mut t: Thread = serde_json::from_value(serde_json::json!({ "id": id(n).to_string(), "state": "warm", "origin": member, "rev": 0, "created_rev": 0 })).unwrap();
            t.parent = parent.map(|(as_, of)| serde_json::from_value(serde_json::json!({ "thread": id(of).to_string(), "as": as_ })).unwrap());
            t
        };
        let source = thread(1, None);
        let fork = thread(2, Some(("fork", 1)));
        let helper = thread(3, Some(("helper", 1)));
        let all: HashMap<ThreadId, Thread> = [source.clone(), fork.clone(), helper.clone()].into_iter().map(|t| (t.id.clone(), t)).collect();
        let down = linked(&source, &all, &[]);
        assert!(down[1].contains(&(id(2), ThreadFindRelation::Child)), "{down:?}");
        assert!(down[1].contains(&(id(3), ThreadFindRelation::Child)), "{down:?}");
        let up = linked(&fork, &all, &[]);
        assert_eq!(up[0], vec![(id(1), ThreadFindRelation::Parent)]);
        assert!(up[2].is_empty(), "a fork has no siblings among its source's helpers: {up:?}");
    }
}
