//! The reads of the thread work registry, answered for a thread's tools
//! and the local socket alike (`pill_proto::reads`): `threads.index`,
//! Memory's `recall.search`, `recall.ask` and `recall.read`. The record
//! decides who sees what (sealed compartments, memory switched off, a
//! contact's conversation held to its own contact); the hub adds what the
//! record does not hold: live transcripts and imported past sessions.
//!
//! Five places are searched, each hit attributed:
//!
//! - live threads' transcripts (`transcripts.db`, indexed as they are
//!   written), every hit held to the threads the caller may recall;
//! - what assistant sessions stored (`assistant_memory`);
//! - what threads said they were doing (`thread_registry_fts`);
//! - imported past sessions (`sessions.db`), for the member and for
//!   threads that are not a contact's conversation;
//! - project Board posts and Wiki pages, for the member and for threads of
//!   work (never a contact's conversation), each project's held to the
//!   caller's board read gate, its reach and its memory;
//! - standing rules and the roles work is handed to (`r_rule`, `r_role`),
//!   for the same callers: the workspace's, and those of the projects whose
//!   wiki the caller reads ([`rules_reach`]).
//!
//! A broad question about what went on lately that finds little live work
//! by its words is given the most recent work besides
//! ([`recent_activity`]); and live evidence keeps most of an answer's
//! places, so imported past sessions never drown it out (`evidence_of`).
//!
//! Transcripts are ranked twice, by relevance and by how new they are, so
//! a correction made seconds ago in another chat is never buried under
//! older talk of the same thing. `recall.ask` puts the evidence newest
//! first and has a fast model write the answer from it
//! (`crate::decisions::Decider::synthesize`), or gives the evidence itself.

use std::sync::Arc;

use std::collections::{HashMap, HashSet};

use pill_proto::reads::{RecallAskArgs, RecallReadArgs, RecallSearchArgs, RegistryHit, SessionRef, SessionThread, ThreadsIndexArgs, TimeRange};
use pill_proto::wire::PastEntry;
use pill_proto::{Actor, Attribution, ContextFilter, Device, GROUP_SPEAKER, Member, MemoryHit, Millis, NodeId, ProjectId, Recall, RecallFilter, RecalledFrom, SessionContext, Shown, ThreadId, Workspace, WORKSPACE_KEY, is_opaque_address_str};
use serde::Serialize;
use serde_json::{json, Value};

use crate::calendar::AsOf;
use crate::past::{origin_of, Held, Past};
use crate::recall::ask_sight;
use crate::record::Record;
use pill_record::{CuratedHit, CuratedReach, DEVICE_ONLY};
use crate::transcripts::said::{self, SaidHit};
use crate::transcripts::Transcripts;

/// What a read is answered with beside the record.
pub struct ReadWith<'a> {
    pub now: Millis,
    pub transcripts: Option<&'a Transcripts>,
    /// Imported past sessions (`sessions.db`), searched for the member and
    /// for threads that are not a contact's conversation.
    pub past: Option<&'a Arc<Past>>,
    /// The hub's side of places: sandbox providers and moving.
    pub places: Option<&'a crate::places::Places>,
    /// The hub's way in, for the reads of what only it holds: usage, the
    /// kept secrets' names, pages, files on nodes (`crate::reads`).
    pub way: Option<&'a crate::way_in::WayIn>,
    /// Where the hub keeps files, for the member's read of a revealed one.
    pub stores: Option<&'a crate::attachments::Stores>,
    /// What writes `recall.ask`'s answer from its evidence: a fast model
    /// where one is configured. None: the evidence itself is the answer.
    pub decider: Option<&'a Arc<crate::decisions::Decider>>,
    /// The nodes' outboxes, to read a past session from its node when the
    /// hub does not hold it whole. None: only what the hub holds is read.
    pub outbox: Option<&'a crate::outbox::Outbox>,
    /// What the caller showed the hub to be let in, as a command's envelope
    /// says it (`Envelope::shown`): one who showed the hub's local key alone
    /// reads files on the hub's own machine and no other once a device is
    /// paired ([`ReadWith::machines`]), and what a read sends on goes as he
    /// came.
    pub shown: Shown,
}

/// The machines a read may be answered from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Machines {
    /// Any the caller may otherwise read on.
    #[default]
    Any,
    /// The hub's own alone (`Workspace::local_node`), or none where it runs
    /// no node: all that the hub's local key alone reads on once a device is
    /// paired.
    HubsOwn(Option<NodeId>),
    /// None: a machine's own files, and what is found on it, are the
    /// workspace's owner's, and the caller is another member
    /// ([`Machines::owners`]).
    OwnersAlone,
}

/// What a member who is no owner is told of a read of a machine's own files
/// or of what is on it.
pub const MACHINES_OWNER_ONLY: &str = "only the workspace's owner looks at a machine's files and what is on it";

/// Whether `actor` is a member who does not own the workspace, or did and
/// was removed. A thread is held to its own reach, not to a member's.
pub(crate) async fn is_other_member(record: &Record, actor: &Actor) -> Result<bool, String> {
    let Actor::Member { member } = actor else { return Ok(false) };
    let id = member.clone();
    let row = record.read_fast(move |store| store.find::<Member>(id.as_str())).await.map_err(|err| err.to_string())?;
    Ok(!row.is_some_and(|row| row.role == pill_proto::MemberRole::Owner && !row.revoked))
}

impl Machines {
    /// Those `actor`, who showed the hub `shown`, may read on. The local
    /// key is a file any program of the hub's user can read, on a machine
    /// it is on already: it reaches no other of the owner's.
    pub(crate) async fn of(record: &Record, shown: &Shown, actor: &Actor) -> Result<Machines, String> {
        if *shown != Shown::LocalKey {
            return Ok(Machines::Any);
        }
        let member = actor.member().cloned();
        record
            .read(move |store| {
                if !pill_record::device_holds(&store.all::<Device>()?, &store.all::<Member>()?, member.as_ref()) {
                    return Ok(Machines::Any);
                }
                Ok(Machines::HubsOwn(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|workspace| workspace.local_node)))
            })
            .await
            .map_err(|err| err.to_string())
    }

    /// Refuses a read on `node`, where it is not one of these.
    pub(crate) fn allow(&self, node: &NodeId) -> Result<(), String> {
        match self {
            Machines::Any => Ok(()),
            Machines::HubsOwn(own) if own.as_ref() == Some(node) => Ok(()),
            Machines::HubsOwn(_) => Err(DEVICE_ONLY.to_owned()),
            Machines::OwnersAlone => Err(MACHINES_OWNER_ONLY.to_owned()),
        }
    }

    /// These, or none where `actor` is a member who does not own the
    /// workspace: for a read of a machine's own files, or of what is found
    /// on it, by any path a caller names. What is a thread's (its changes,
    /// its deliverables, the files kept with it) is its members' as the
    /// thread is, and is not weighed by this.
    pub(crate) async fn owners(self, record: &Record, actor: &Actor) -> Result<Machines, String> {
        Ok(if is_other_member(record, actor).await? { Machines::OwnersAlone } else { self })
    }

    /// Refuses a read of a machine, whichever it would be, where there is
    /// none of these to read on.
    pub(crate) fn allow_some(&self) -> Result<(), String> {
        match self {
            Machines::HubsOwn(None) => Err(DEVICE_ONLY.to_owned()),
            Machines::OwnersAlone => Err(MACHINES_OWNER_ONLY.to_owned()),
            _ => Ok(()),
        }
    }
}

impl ReadWith<'_> {
    /// The machines this read may be answered from.
    pub(crate) async fn machines(&self, record: &Record, actor: &Actor) -> Result<Machines, String> {
        Machines::of(record, &self.shown, actor).await
    }

    /// [`ReadWith::machines`], for a read of a machine's own files or of
    /// what is found on it ([`Machines::owners`]).
    pub(crate) async fn owners_machines(&self, record: &Record, actor: &Actor) -> Result<Machines, String> {
        self.machines(record, actor).await?.owners(record, actor).await
    }
}

/// The most transcript pieces given of one thread.
const PIECES_MOST: u32 = 200;

fn shape(name: &str) -> impl Fn(serde_json::Error) -> String + '_ {
    move |err| format!("the arguments of `{name}`: {err}")
}

/// Puts the thread that went on from each past session beside it, with its
/// work history, where Memory may read it.
pub async fn enrich_sessions(record: &Record, found: &mut [Held]) {
    let _ = try_enrich_sessions(record, found).await;
}

/// [`enrich_sessions`], saying when the record could not be read: a search
/// that leaves sessions out by their thread's project must not take a
/// session it could not place as one outside every project.
async fn try_enrich_sessions(record: &Record, found: &mut [Held]) -> Result<(), String> {
    let origins: Vec<String> = found.iter().map(|held| origin_of(&held.node, &held.source, &held.row.id)).collect();
    let threads = record.read(move |store| store.registry_from_sessions(&origins)).await.map_err(|err| err.to_string())?;
    for held in found.iter_mut() {
        let origin = origin_of(&held.node, &held.source, &held.row.id);
        if let Some((_, thread, history)) = threads.iter().find(|(from, _, _)| *from == origin) {
            held.thread = Some(SessionThread { thread: thread.clone(), work_history: history.clone() });
        }
    }
    Ok(())
}

/// One of the registry's reads, for a caller.
pub async fn read(record: &Record, with: &ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let args = if args.is_null() { json!({}) } else { args };
    match name {
        "threads.index" => {
            let mut asked: ThreadsIndexArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
            let who = actor.clone();
            let now = with.now;
            let (view, fields) = (asked.view, asked.fields.clone());
            // A brief index drops each thread's history: never read it.
            let agent = matches!(actor, Actor::Thread { .. });
            if crate::projection::effective_view(view, agent, crate::projection::has_fields(&fields), false) == pill_proto::reads::ReadView::Brief && (agent || view.is_some()) {
                asked.include_history = false;
            }
            let (rev, index) = record
                .read(move |store| {
                    use pill_record::RecordStore;
                    Ok((store.revision(), store.threads_index(&who, &asked, now)))
                })
                .await
                .map_err(|err| err.to_string())?;
            let mut index = index.map_err(|why| why.to_string())?;
            if let Some(way) = with.way {
                mark_stood_down(&mut index.threads, &way.stood_down, actor, now);
            }
            let mut out = json!({ "rev": rev, "threads": [], "next_cursor": index.next_cursor });
            let entries: Vec<Value> = index.threads.iter().map(|entry| serde_json::to_value(entry).unwrap_or(Value::Null)).collect();
            if !matches!(actor, Actor::Thread { .. }) && view.is_none() && !crate::projection::has_fields(&fields) {
                out["threads"] = Value::Array(entries);
                return Ok(out);
            }
            out["threads"] = Value::Array(index_page(&mut out, entries, &index.threads, view, &fields, matches!(actor, Actor::Thread { .. }))?);
            Ok(out)
        }
        "recall.search" => {
            let asked: RecallSearchArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
            let limit = asked.limit.unwrap_or(20).clamp(1, 100);
            let range = asked.when.range()?;
            let mut found = search_in(record, with, actor, &asked.query, &asked.filter, &range, limit).await?;
            // Standing rules and roles beside the hits: the few that bear
            // most on the words.
            found.rules.truncate(RULES_SEARCH_MOST);
            found.roles.truncate(RULES_SEARCH_MOST);
            // An answered ask's or a page's words, as a search hit: the
            // start of them (`recall.ask` and `recall.read` give more).
            for hit in &mut found.asks {
                hit.text = capped(&hit.text, SEARCH_TEXT_MOST);
            }
            for hit in &mut found.pages {
                hit.text = capped(&hit.text, SEARCH_TEXT_MOST);
            }
            let mut out = json!({
                "threads": found.threads,
                "memories": found.memories,
                "sessions": with_session_previews(found.sessions),
                "transcripts": found.transcripts,
                "board": found.board,
                "wiki": found.wiki,
                "rules": found.rules,
                "roles": found.roles,
                "asks": found.asks,
                "outcomes": found.outcomes,
                "pages": found.pages,
                "outward": found.outward,
            });
            redact_raw_hits(&mut out);
            // Redacted whole first: a cut never hides half a secret.
            if matches!(actor, Actor::Thread { .. }) {
                cap_search(&mut out);
            }
            Ok(out)
        }
        "recall.ask" => {
            let asked: RecallAskArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
            let limit = asked.limit.unwrap_or(10).clamp(1, 50);
            let range = asked.when.range()?;
            // A caller whose harness gives up on a tool before Memory would
            // be done is answered within its budget: the evidence found, or
            // why none was in time (`crate::recall_budget`).
            let asking = ask(record, with, actor, &asked.question, &asked.filter, &range, limit);
            let mut out = match crate::recall_budget::RecallBudget::current() {
                Some(budget) => {
                    let started = tokio::time::Instant::now();
                    match tokio::time::timeout_at(budget.by, asking).await {
                        Ok(out) => out?,
                        Err(_) => return Err(budget.late(started)),
                    }
                }
                None => asking.await?,
            };
            // A synthesized answer is given to a thread alone, with its
            // sources: the evidence and hits behind it only when asked for.
            // The member's Memory view, and any snippet answer, keep them.
            let synthesized = out["synthesized_by"] != "snippets" && out.get("synthesis_error").is_none();
            let want_raw = asked.include_raw.unwrap_or(!matches!(actor, Actor::Thread { .. }));
            if synthesized && !want_raw {
                out = compact_answer(out);
            }
            Ok(out)
        }
        "recall.read" => {
            let asked: RecallReadArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
            // An imported past session, by where it is kept.
            if let Some(session) = &asked.session {
                if asked.thread.is_some() || asked.recall.is_some() {
                    return Err("read a past session (`session`) on its own, not with `thread` or `recall`".into());
                }
                let mut out = read_session(record, with, actor, session, &asked.filter, asked.from.unwrap_or(0), asked.limit).await?;
                recall_session_page(&mut out, asked.view, &asked.fields, matches!(actor, Actor::Thread { .. }))?;
                return Ok(out);
            }
            let limit = asked.limit.unwrap_or(pill_proto::reads::RECALL_READ_DEFAULT).clamp(1, PIECES_MOST) as usize;
            // What to read: the thread named, and each thread the answer
            // named came from.
            let mut wanted: Vec<(ThreadId, Option<u64>, Option<u64>)> = Vec::new();
            let mut recall_row: Option<Recall> = None;
            if let Some(id) = &asked.recall {
                // Another's answer reads to a thread as one never given,
                // word for word: what a thread may not read, it is not told
                // is there (#7127 O2), whoever asked it (a peer, a thread
                // across a sealed compartment, the owner's assistant).
                let missing = || format!("no question Memory answered is {id}");
                let key = id.to_string();
                let row = record
                    .read(move |store| store.find::<Recall>(&key))
                    .await
                    .map_err(|err| err.to_string())?
                    .ok_or_else(missing)?;
                match actor {
                    Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } => {}
                    _ if row.by == *actor => {}
                    _ => return Err(missing()),
                }
                for from in &row.from {
                    if let RecalledFrom::Thread { thread, from_seq, to_seq } = from {
                        wanted.push((thread.clone(), *from_seq, *to_seq));
                    }
                }
                recall_row = Some(row);
            }
            if let Some(thread) = &asked.thread {
                wanted.push((thread.clone(), asked.from_seq, asked.to_seq));
            }
            if wanted.is_empty() && recall_row.is_none() {
                return Err("name a thread (`thread`), a question Memory answered (`recall`) or a past session (`session`)".into());
            }
            let mut threads: Vec<Value> = Vec::new();
            for (thread, from_seq, to_seq) in wanted {
                let who = actor.clone();
                let of = thread.clone();
                let filter = asked.filter.clone();
                let gate = record
                    .read(move |store| {
                        // A thread it may not see is refused by the gate as
                        // no thread at all; only one it sees is held out by
                        // the filter it asked for, in these words.
                        Ok(store.recall_gate(&who, &of).and_then(|since| {
                            // By name: one the member let an open Home thread
                            // read by attaching it is read here, and only here.
                            if !store.recall_passes_named(&who, &of, &filter)? {
                                return Err(pill_proto::Rejected::not_allowed("that thread is outside the contacts, context and projects asked for"));
                            }
                            let source = store.attribution(&who, &of)?;
                            let tag = store.project_tag(&of)?;
                            Ok((since, store.work_history(&who, &of)?, source, tag))
                        }))
                    })
                    .await
                    .map_err(|err| err.to_string())?;
                // From when its project's memory came on: nothing it said
                // before is read, its registry's revisions nor its words.
                let (since, history, source, (project, project_name)) = match gate {
                    Ok(gated) => gated,
                    // The thread a caller asked for by name: refused outright.
                    Err(why) if recall_row.is_none() => return Err(why.to_string()),
                    // One of an answer's: said, and the rest read.
                    Err(why) => {
                        threads.push(json!({ "thread": thread, "withheld": why.to_string() }));
                        continue;
                    }
                };
                let mut transcript: Vec<Value> = Vec::new();
                // Where the next page starts, when this one is full and the
                // range asked for goes on.
                let mut next_from_seq: Option<u64> = None;
                if let Some(transcripts) = with.transcripts {
                    let transcripts = transcripts.clone();
                    let of = thread.clone();
                    let after = from_seq.map(|seq| seq.saturating_sub(1)).unwrap_or(0);
                    // One more than the page, to know whether another follows.
                    let mut pieces = tokio::task::spawn_blocking(move || transcripts.read_since(&of, after, since, limit + 1))
                        .await
                        .map_err(|err| err.to_string())??;
                    let label = source.as_ref().map(|s| s.label.clone()).unwrap_or_default();
                    if pieces.len() > limit {
                        // The next page starts at the piece past this one,
                        // gaps in the seqs or not; none past `to_seq`.
                        next_from_seq = Some(pieces[limit].seq).filter(|next| to_seq.is_none_or(|to| *next <= to));
                        pieces.truncate(limit);
                    }
                    let pieces: Vec<pill_proto::wire::EntryFrame> = pieces.into_iter().filter(|piece| to_seq.is_none_or(|to| piece.seq <= to)).collect();
                    // To a thread, another thread a piece names is named
                    // only where the caller may see it (#8450).
                    let seen = match actor {
                        Actor::Thread { .. } => {
                            let mut named: Vec<ThreadId> = pieces.iter().filter_map(|piece| piece.entry.as_ref()).flat_map(threads_named).cloned().collect();
                            named.sort();
                            named.dedup();
                            if named.is_empty() {
                                None
                            } else {
                                let who = actor.clone();
                                let seen = record
                                    .read(move |store| store.sees_thread_ids(&who, &named).map_err(|why| pill_record::StoreError::Refused(Box::new(why))))
                                    .await
                                    .map_err(|err| err.to_string())?;
                                Some(seen)
                            }
                        }
                        Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } | Actor::Routine { .. } | Actor::Page { .. } => None,
                    };
                    transcript = pieces
                        .into_iter()
                        .map(|piece| {
                            let mut value = serde_json::to_value(&piece).unwrap_or(Value::Null);
                            if let Value::Object(map) = &mut value {
                                map.insert("source".into(), json!(label));
                            }
                            if let (Some(seen), Some(entry)) = (&seen, &piece.entry) {
                                unname_threads(&mut value, entry, seen);
                            }
                            value
                        })
                        .collect();
                }
                // The work history comes first: the timeline, oldest first,
                // then the lineage and what it says now, then the transcript.
                let timeline: Vec<Value> = history
                    .as_ref()
                    .map(|h| h.history.iter().map(|r| json!({ "seq": r.seq, "at": r.at, "title": r.title, "short_desc": r.short_desc })).collect())
                    .unwrap_or_default();
                threads.push(json!({
                    "thread": thread,
                    "project": project,
                    "project_name": project_name,
                    "source": source,
                    "timeline": timeline,
                    "work_history": history,
                    "transcript": transcript,
                }));
                if let (Some(next), Some(Value::Object(read))) = (next_from_seq, threads.last_mut()) {
                    read.insert("next_from_seq".into(), json!(next));
                }
            }
            let mut out = json!({
                "recall": recall_row.as_ref().map(|r| json!({ "id": r.id, "question": r.question, "answer": r.answer, "at": r.at })),
                "threads": threads,
            });
            recall_threads_page(&mut out, asked.view, &asked.fields, matches!(actor, Actor::Thread { .. }), asked.from_seq.is_some())?;
            mirror_next_from_seq(&mut out);
            Ok(out)
        }
        other => Err(format!("`{other}` is not one of the reads")),
    }
}

/// Says of each entry the thread it stood down for (HM-14,
/// [`crate::stale_work::StoodDownLedger::leader_for`]): the reading thread
/// itself, else a leader on this very page, so nothing is said of a thread
/// the reader does not see.
fn mark_stood_down(threads: &mut [pill_proto::reads::IndexEntry], ledger: &crate::stale_work::StoodDownLedger, actor: &Actor, now: Millis) {
    if ledger.is_empty() {
        return;
    }
    let me = match actor {
        Actor::Thread { thread } => Some(thread),
        _ => None,
    };
    let visible: HashSet<ThreadId> = threads.iter().map(|entry| entry.thread.clone()).collect();
    for entry in threads.iter_mut() {
        entry.stood_down_for = ledger.leader_for(&entry.thread, me, &|leader| visible.contains(leader), now);
    }
}

/// The threads index as a thread's page (Hill-Climb Wave 3): each entry
/// `brief` ([`crate::projection::brief_index_entry`]) unless it asks
/// `full` or names `fields`, only the `fields` it names, and (for a
/// thread, or a member asking `brief`) the page held near
/// [`crate::projection::AGENT_READ_BYTE_CAP`] bytes, at least one entry
/// kept. A page cut short reads on from the last entry kept: its cursor is
/// the record's own ([`pill_record::index_cursor`]), so the next page
/// skips and repeats none.
///
/// `fields` are an entry's own keys ([`INDEX_ENTRY_KEYS`], and a brief
/// entry's `parent`): a name that is none of them (`title`, which is in
/// `current`) is never dropped unsaid, whatever the page holds, an empty
/// one too. Where no name it gives is a key, the read is refused, naming
/// the keys; where only some are, the page says which (`unknown_fields`,
/// and its note). A key a brief entry leaves out (`history`, `source`,
/// `lineage`) is said to want `view: "full"`, and a brief entry's
/// `parent` named in a full read is said to want `view: "brief"` (or
/// `lineage`), never answered `{}` unsaid ([`index_entry_keys`]).
fn index_page(out: &mut Value, mut entries: Vec<Value>, threads: &[pill_proto::reads::IndexEntry], view: Option<pill_proto::reads::ReadView>, fields: &[String], agent: bool) -> Result<Vec<Value>, String> {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    let picked = projection::has_fields(fields);
    let view = projection::effective_view(view, agent, picked, false);
    let brief = view == pill_proto::reads::ReadView::Brief;
    if brief {
        entries.iter_mut().for_each(projection::brief_index_entry);
    }
    let mut checked = projection::FieldsCheck::default();
    if picked {
        checked = projection::check_fields(fields, &index_entry_keys(), view)?;
        checked.mark(out);
        entries = entries.into_iter().map(|entry| projection::select_fields(entry, fields)).collect();
    }
    out["view"] = json!(view);
    if !(agent || view == pill_proto::reads::ReadView::Brief) {
        checked.say(out);
        return Ok(entries);
    }
    // The fields' note is part of what the page costs.
    let overhead = projection::json_bytes(out) + NOTE_RESERVE + checked.note_bytes();
    let (kept, dropped) = projection::cap_json_array(entries, AGENT_READ_BYTE_CAP, overhead);
    if dropped > 0 {
        if let Some(last) = threads.get(kept.len() - 1) {
            let next = pill_record::index_cursor(last.updated_at, last.thread.as_str());
            let beyond = out["next_cursor"].is_string();
            out["next_cursor"] = json!(next);
            out["has_more"] = json!(true);
            out["remaining"] = json!(dropped);
            // Only a member's brief read is capped for being brief: for a
            // thread the cap holds whatever the view, so `view="full"` is
            // no way on there. A thread is told the cap instead, and (unless
            // it already names `fields`) that fewer fields, kept brief, fit
            // more a page: naming `fields` alone reads full, so the hint
            // says `view="brief"` too. A full read naming `current` is told
            // brief trims it (its `short_desc` and `focus_paths`), unless it
            // also names a key a brief entry leaves out ([`BRIEF_DROPS`]):
            // following the hint would drop a field it asked for.
            let at_least = if beyond { "at least " } else { "" };
            let trims_current = !brief
                && fields.iter().any(|field| field.trim() == "current")
                && !fields.iter().any(|field| BRIEF_DROPS.contains(&field.trim()));
            out["note"] = json!(if !agent {
                format!("{at_least}{dropped} more; pass cursor=\"{next}\" (or view=\"full\")")
            } else if picked && trims_current {
                format!("{at_least}{dropped} more (capped at {AGENT_READ_BYTE_CAP} B); pass cursor=\"{next}\" (or view=\"brief\" for more per page)")
            } else if picked {
                format!("{at_least}{dropped} more (capped at {AGENT_READ_BYTE_CAP} B); pass cursor=\"{next}\"")
            } else {
                format!("{at_least}{dropped} more (capped at {AGENT_READ_BYTE_CAP} B); pass cursor=\"{next}\" (or view=\"brief\" with fields=[\"thread\",\"status\",\"current\"] for more per page)")
            });
        }
    } else if out["next_cursor"].is_string() {
        out["has_more"] = json!(true);
    }
    checked.say(out);
    Ok(kept)
}

/// The keys of a thread's entry in the index ([`pill_proto::reads::IndexEntry`]),
/// as `fields` names them: held equal to the entry's own fields by a test.
pub const INDEX_ENTRY_KEYS: &[&str] = &[
    "thread", "project", "project_name", "role", "status", "state", "hidden_check_in", "can_ask_peer", "stale", "registered_at", "updated_at", "verified_at", "finished_at", "stood_down_for", "lineage", "current", "history", "history_total", "source",
];

/// What a brief entry says of its lineage instead (`projection::brief_index_entry`).
const BRIEF_PARENT: &str = "parent";

/// The keys a brief entry leaves out (`projection::brief_index_entry`).
const BRIEF_DROPS: &[&str] = &["history", "source", "lineage"];

/// What `fields` is checked against on the index
/// ([`crate::projection::check_fields`]): a full entry's keys
/// ([`INDEX_ENTRY_KEYS`]), and a brief one's (those but [`BRIEF_DROPS`],
/// with [`BRIEF_PARENT`]). `parent` is a brief entry's alone: a full read
/// naming it is told so, and where a full entry says it (`lineage`).
fn index_entry_keys() -> crate::projection::EntryKeys {
    let brief: Vec<&str> = INDEX_ENTRY_KEYS.iter().copied().filter(|key| !BRIEF_DROPS.contains(key)).chain([BRIEF_PARENT]).collect();
    let mut keys = crate::projection::EntryKeys::new("a thread's entry", INDEX_ENTRY_KEYS, &brief);
    keys.unknown_hint = Some("A thread's title and what it is doing are in `current` (its `title` and `short_desc`): ask for `current`".into());
    keys.brief_only_hint = Some("`lineage` on a full entry".into());
    keys
}

/// The keys of a transcript piece as `recall.read` gives it whole: an
/// [`pill_proto::wire::EntryFrame`]'s, and the `source` the read adds.
/// Held equal to a piece's own by a test.
pub const PIECE_KEYS: &[&str] = &["thread", "seq", "at", "block", "open", "entry", "detail", "turn", "ask", "retract", "source"];

/// What `fields` is checked against on `recall.read`'s pieces: brief, a
/// piece has no `thread` or `source` (the read says them once), and says
/// what was cut (`crate::projection::brief_piece`).
fn piece_keys() -> crate::projection::EntryKeys {
    let brief: Vec<&str> = PIECE_KEYS.iter().copied().filter(|key| !["thread", "source"].contains(key)).chain(["text_truncated", "text_bytes"]).collect();
    let mut keys = crate::projection::EntryKeys::new("a transcript piece", PIECE_KEYS, &brief);
    keys.unknown_hint = Some("What was said is in `entry`".into());
    keys
}

/// The keys of a past session's entry ([`pill_proto::wire::PastEntry`]):
/// held equal to an entry's own by a test. Anything else a session's line
/// held is kept beside them, so these are open.
pub const PAST_ENTRY_KEYS: &[&str] = &["from", "name", "text", "thinking", "action", "tool", "input", "output", "failed", "note", "at", "files"];

/// What `fields` is checked against on a past session's page: an entry's
/// keys, and those the page's entries hold (a session line's own).
fn past_entry_keys() -> crate::projection::EntryKeys {
    let brief: Vec<&str> = PAST_ENTRY_KEYS.iter().copied().chain(["text_truncated", "text_bytes"]).collect();
    let mut keys = crate::projection::EntryKeys::new("a past session's entry", PAST_ENTRY_KEYS, &brief);
    keys.open = true;
    keys
}

/// How many of a thread's timeline entries a brief `recall.read` gives,
/// the newest: shared out among the threads of a multi-thread read (at
/// least one each).
const BRIEF_TIMELINE_MOST: usize = 8;

/// Room kept under the cap, beside [`crate::projection::NOTE_RESERVE`], for
/// what a cut thread says of itself (`truncated`, `remaining`,
/// `next_from_seq`).
const CUT_THREAD_RESERVE: usize = 80;

/// What a `recall.read` says of a thread beside its pieces, which a thread
/// may name in `fields`.
const THREAD_META_KEYS: &[&str] = &["timeline", "work_history"];

/// The most a capped `recall.read` spends on all but its pieces: half the
/// cap, so the pieces have the rest.
const THREADS_META_BYTES: usize = crate::projection::AGENT_READ_BYTE_CAP / 2;

/// Trims a page whose pieces are taken out to [`THREADS_META_BYTES`], as
/// far as its timelines and work histories go: the oldest timeline entries
/// first (off the longest timeline, the last thread's of equal ones, one
/// always left), then the work
/// histories, then the timelines, each from the last thread back.
/// `timeline_more` counts every entry left off.
fn shrink_threads_meta(out: &mut Value) {
    let over = |out: &Value| crate::projection::json_bytes(out) > THREADS_META_BYTES;
    let entries = |thread: &Value| thread["timeline"].as_array().map_or(0, Vec::len);
    let count = out["threads"].as_array().map_or(0, Vec::len);
    while over(out) {
        let Some(longest) = (0..count).max_by_key(|at| entries(&out["threads"][*at])).filter(|at| entries(&out["threads"][*at]) > 1) else { break };
        let thread = &mut out["threads"][longest];
        if let Some(Value::Array(timeline)) = thread.get_mut("timeline") {
            timeline.remove(0);
        }
        thread["timeline_more"] = json!(thread["timeline_more"].as_u64().unwrap_or(0) + 1);
    }
    for key in ["work_history", "timeline"] {
        for at in (0..count).rev() {
            if !over(out) {
                return;
            }
            let thread = &mut out["threads"][at];
            let left_off = if key == "timeline" { entries(thread) as u64 } else { 0 };
            if let Value::Object(map) = thread {
                map.remove(key);
            }
            if left_off > 0 {
                thread["timeline_more"] = json!(thread["timeline_more"].as_u64().unwrap_or(0) + left_off);
            }
        }
    }
}

/// A `recall.read` of threads as a thread's page (Hill-Climb Wave 3):
/// `brief` unless it asks `full` or names `fields`, only the `fields` of
/// each piece it names, and (for a thread, or a member asking `brief`) the
/// pieces held near [`crate::projection::AGENT_READ_BYTE_CAP`] bytes, at
/// least one kept.
///
/// Brief, each thread keeps its lineage and what it says now
/// (`work_history.current` and `lineage`) and its newest timeline entries
/// ([`BRIEF_TIMELINE_MOST`], shared out among several threads), with no
/// `work_history.history` (the timeline says it); a read on from a piece
/// (`continuing`: `from_seq` given) leaves the timeline and work history
/// out, so the page is pieces. Each piece goes without the thread and
/// source the read says once, its text cut to 300 characters. Each
/// piece's `seq` is read before `fields` may take it away, so a thread
/// whose pieces were cut says the right `next_from_seq`; a one-thread read
/// says it at the top too.
///
/// A thread's page is trimmed so whatever its view, and (as a member's
/// brief one) keeps what is beside the pieces within
/// [`THREADS_META_BYTES`] ([`shrink_threads_meta`]).
///
/// `fields` are held to a piece's keys ([`PIECE_KEYS`], by
/// [`crate::projection::check_fields`]), the page's pieces or none. A
/// thread may name [`THREAD_META_KEYS`] too: those are kept on a read on
/// from a piece as well, and naming them alone picks nothing of a piece.
fn recall_threads_page(out: &mut Value, view: Option<pill_proto::reads::ReadView>, fields: &[String], agent: bool, continuing: bool) -> Result<(), String> {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    use pill_proto::reads::ReadView;
    let (meta, of_pieces): (Vec<String>, Vec<String>) = fields.iter().cloned().partition(|field| agent && THREAD_META_KEYS.contains(&field.trim()));
    let fields = of_pieces.as_slice();
    let picked = projection::has_fields(fields);
    if !agent && view.is_none() && !picked {
        return Ok(());
    }
    let view = projection::effective_view(view, agent, picked, false);
    let cap = agent || view == ReadView::Brief;
    let checked = if picked { projection::check_fields(fields, &piece_keys(), view)? } else { projection::FieldsCheck::default() };
    let Some(Value::Array(threads)) = out.get_mut("threads") else {
        checked.say(out);
        return Ok(());
    };
    let count = threads.len().max(1);
    let timeline_most = (BRIEF_TIMELINE_MOST / count).max(1);
    // Every thread's pieces, in order, beside the thread they are of and
    // their seq.
    let mut pieces: Vec<(usize, Option<u64>, Value)> = Vec::new();
    for (at, thread) in threads.iter_mut().enumerate() {
        if cap {
            if let Value::Object(map) = thread {
                if continuing {
                    for key in THREAD_META_KEYS.iter().filter(|key| !meta.iter().any(|named| named.trim() == **key)) {
                        map.remove(*key);
                    }
                }
                if let Some(Value::Object(history)) = map.get_mut("work_history") {
                    history.remove("history");
                }
                let mut earlier = 0;
                if let Some(Value::Array(timeline)) = map.get_mut("timeline") {
                    if timeline.len() > timeline_most {
                        earlier = timeline.len() - timeline_most;
                        timeline.drain(..earlier);
                    }
                    for entry in timeline.iter_mut() {
                        if let Some(desc) = entry.get("short_desc").and_then(Value::as_str).map(str::to_owned) {
                            entry["short_desc"] = json!(projection::truncate_utf8_chars(&desc, 160).0);
                        }
                    }
                }
                if earlier > 0 {
                    map.insert("timeline_more".into(), json!(earlier));
                }
            }
        }
        let Some(Value::Array(transcript)) = thread.get_mut("transcript").map(Value::take) else { continue };
        for mut piece in transcript {
            let seq = piece["seq"].as_u64();
            if view == ReadView::Brief {
                projection::brief_piece(&mut piece);
            }
            if picked {
                piece = projection::select_fields(piece, fields);
            }
            pieces.push((at, seq, piece));
        }
        thread["transcript"] = json!([]);
    }
    out["view"] = json!(view);
    checked.mark(out);
    if cap {
        shrink_threads_meta(out);
    }
    let overhead = projection::json_bytes(out) + NOTE_RESERVE + CUT_THREAD_RESERVE * count + checked.note_bytes();
    let mut owners: Vec<usize> = Vec::with_capacity(pieces.len());
    let mut seqs: Vec<Option<u64>> = Vec::with_capacity(pieces.len());
    let mut items: Vec<Value> = Vec::with_capacity(pieces.len());
    for (owner, seq, piece) in pieces {
        owners.push(owner);
        seqs.push(seq);
        items.push(piece);
    }
    let (kept, dropped) = if cap { projection::cap_json_array(items, AGENT_READ_BYTE_CAP, overhead) } else { (items, 0) };
    let Some(Value::Array(threads)) = out.get_mut("threads") else { return Ok(()) };
    // Each cut thread: its first piece left off, and how many.
    let mut first_dropped: Vec<(usize, u64, usize)> = Vec::new();
    for (index, owner) in owners.iter().enumerate().skip(kept.len()) {
        match first_dropped.iter_mut().find(|(of, _, _)| of == owner) {
            Some(entry) => entry.2 += 1,
            None => first_dropped.push((*owner, seqs[index].unwrap_or(0), 1)),
        }
    }
    for (owner, piece) in owners.iter().zip(kept) {
        if let Some(Value::Array(transcript)) = threads.get_mut(*owner).and_then(|thread| thread.get_mut("transcript")) {
            transcript.push(piece);
        }
    }
    for (owner, seq, cut) in &first_dropped {
        if let Some(thread) = threads.get_mut(*owner) {
            thread["truncated"] = json!(true);
            thread["remaining"] = json!(cut);
            thread["next_from_seq"] = json!(seq);
        }
    }
    let one_thread = threads.len() == 1;
    if dropped > 0 {
        out["truncated"] = json!(true);
        out["remaining"] = json!(dropped);
        // A thread's read is capped whatever its view: `view="full"` reads
        // on only for a member's brief one.
        match (one_thread, first_dropped.first()) {
            (true, Some((_, seq, _))) => {
                out["next_from_seq"] = json!(seq);
                let or_full = if agent { "" } else { " (or view=\"full\")" };
                out["note"] = json!(format!("{dropped} more pieces left off to keep this under {AGENT_READ_BYTE_CAP} B; pass from_seq={seq}{or_full}"));
            }
            _ => {
                let or_full = if agent { "" } else { ", or view=\"full\"" };
                out["note"] = json!(format!("{dropped} more pieces left off to keep this under {AGENT_READ_BYTE_CAP} B; each cut thread says its next_from_seq (pass thread and from_seq{or_full})"));
            }
        }
    }
    checked.say(out);
    Ok(())
}

/// A one-thread `recall.read` cut by its count (`limit`, or
/// [`pill_proto::reads::RECALL_READ_DEFAULT`]) but under the byte cap says
/// where to read on at the top too, as one cut by the cap does
/// ([`recall_threads_page`]): `next_from_seq` and a `note` naming it.
fn mirror_next_from_seq(out: &mut Value) {
    if out.get("next_from_seq").is_some() {
        return;
    }
    let next = match out.get("threads") {
        Some(Value::Array(threads)) if threads.len() == 1 => threads[0].get("next_from_seq").and_then(Value::as_u64),
        _ => None,
    };
    if let Some(next) = next {
        out["next_from_seq"] = json!(next);
        // A page cut by its count has no paging note yet: what is there is
        // the fields' note, said first, as every read says it.
        let paging = format!("more pieces follow; pass from_seq={next}");
        out["note"] = json!(match out.get("note").and_then(Value::as_str) {
            Some(said) => format!("{said} {paging}"),
            None => paging,
        });
    }
}

/// A past session's page as a thread's (Hill-Climb Wave 3): each entry
/// brief unless it asks `full` or names `fields` (strings cut to 300
/// characters), only the `fields` named, and the entries held near
/// [`crate::projection::AGENT_READ_BYTE_CAP`] bytes, at least one kept,
/// `next_from` (and `next`) saying where to read on.
///
/// `fields` are held to an entry's keys ([`PAST_ENTRY_KEYS`], and those the
/// page's entries hold: a session line's own are kept beside them), by
/// [`crate::projection::check_fields`].
fn recall_session_page(out: &mut Value, view: Option<pill_proto::reads::ReadView>, fields: &[String], agent: bool) -> Result<(), String> {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    use pill_proto::reads::ReadView;
    let picked = projection::has_fields(fields);
    if !agent && view.is_none() && !picked {
        return Ok(());
    }
    let view = projection::effective_view(view, agent, picked, false);
    let mut entries: Vec<Value> = match out.get_mut("entries").map(Value::take) {
        Some(Value::Array(entries)) => entries,
        _ => Vec::new(),
    };
    let mut keys = past_entry_keys();
    keys.observe(&entries, false);
    if view == ReadView::Brief {
        entries.iter_mut().for_each(projection::brief_piece);
        keys.observe(&entries, true);
    }
    let mut checked = projection::FieldsCheck::default();
    if picked {
        checked = projection::check_fields(fields, &keys, view)?;
        entries = entries.into_iter().map(|entry| projection::select_fields(entry, fields)).collect();
    }
    out["view"] = json!(view);
    out["entries"] = json!([]);
    checked.mark(out);
    if !(agent || view == ReadView::Brief) {
        out["entries"] = Value::Array(entries);
        checked.say(out);
        return Ok(());
    }
    let overhead = projection::json_bytes(out) + NOTE_RESERVE + checked.note_bytes();
    let (kept, dropped) = projection::cap_json_array(entries, AGENT_READ_BYTE_CAP, overhead);
    if dropped > 0 {
        let next = out["from"].as_u64().unwrap_or(0) + kept.len() as u64;
        out["truncated"] = json!(true);
        out["remaining"] = json!(dropped);
        out["next"] = json!(next);
        out["next_from"] = json!(next);
        // A thread's read is capped whatever its view: `view="full"` reads
        // on only for a member's brief one.
        let or_full = if agent { "" } else { " (or view=\"full\")" };
        out["note"] = json!(format!("{dropped} more entries left off to keep this under {AGENT_READ_BYTE_CAP} B; pass from={next}{or_full}"));
    } else if let Some(next) = out["next"].as_u64() {
        out["next_from"] = json!(next);
    }
    out["entries"] = Value::Array(kept);
    checked.say(out);
    Ok(())
}

/// What one search found, each piece with whose it is.
pub struct Found {
    pub threads: Vec<RegistryHit>,
    pub memories: Vec<MemoryHit>,
    /// Past sessions, each with `attribution` beside it.
    pub sessions: Vec<Value>,
    /// What was said in live threads, newest first.
    pub transcripts: Vec<TranscriptHit>,
    /// Project Board posts, newest first.
    pub board: Vec<BoardHit>,
    /// Project Wiki pages, most relevant first.
    pub wiki: Vec<WikiHit>,
    /// Standing rules in force, those that say most of the words first.
    pub rules: Vec<RuleHit>,
    /// Roles work is handed to, those that say most of the words first.
    pub roles: Vec<RoleHit>,
    /// Answered asks (one question and answer each, secrets redacted),
    /// from the curated tier, best first.
    pub asks: Vec<CuratedFound>,
    /// Outcomes, from the curated tier, best first.
    pub outcomes: Vec<CuratedFound>,
    /// Pages (`r_page`), each with its chunks that say the words, those
    /// that say the most of them first.
    pub pages: Vec<PageHit>,
    /// Outward actions threads recorded (a charge, an email, a booking),
    /// read from the record as they are now: those that hold most of the
    /// words first.
    pub outward: Vec<OutwardHit>,
}

/// An outward action Memory found, with whose it is: read straight from
/// the record, so one recorded a second ago is found before any transcript
/// that tells of it is indexed.
#[derive(Clone, Debug, Serialize)]
pub struct OutwardHit {
    pub id: pill_proto::OutwardActionId,
    /// Its project; none: work outside projects.
    pub project: Option<ProjectId>,
    pub project_name: Option<String>,
    /// The thread that recorded it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub kind: String,
    pub counterparty: String,
    pub references: Vec<String>,
    pub summary: String,
    pub status: pill_proto::OutwardActionStatus,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// The label, then the action in one line.
    pub snippet: String,
    pub source: Attribution,
    /// `words` (found by the question's words) or `recent` (the newest,
    /// for a broad question).
    pub found_by: &'static str,
    /// How many of the words it holds.
    #[serde(skip)]
    pub matched: usize,
}

impl OutwardHit {
    /// The action in one line: `kind · counterparty [refs: …] (status) — summary`.
    fn line(&self) -> String {
        let refs = if self.references.is_empty() { String::new() } else { format!(" [refs: {}]", self.references.join(", ")) };
        one_line(&format!("{} \u{00b7} {}{refs} ({}) \u{2014} {}", self.kind, self.counterparty, self.status.as_str(), self.summary))
    }
}

/// An answered ask or an outcome Memory found in its curated tier
/// (`curated_fts`), with whose it is: its words as indexed, secrets
/// redacted (the ask itself is never changed).
#[derive(Clone, Debug, Serialize)]
pub struct CuratedFound {
    /// The ask's or the outcome's id.
    pub id: String,
    pub project: Option<ProjectId>,
    pub project_name: Option<String>,
    /// The thread an ask was raised in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub title: String,
    /// An answered ask's: `owner` (a member answered it) or `hive` (only a
    /// Hive thread did: an agent's claim, never the owner's ruling).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// An ask's context, questions and answers (each saying who answered);
    /// an outcome's statement.
    pub text: String,
    /// When it was answered (an ask), or stated (an outcome).
    pub at: Millis,
    /// The label, then the start of its words; where it is superseded, the
    /// note of what replaced it first.
    pub snippet: String,
    pub source: Attribution,
    /// The newer document that supersedes it (`<kind>:<row id>`), where the
    /// caller reaches that one too: still found, never taken for what is
    /// in force now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
}

impl CuratedFound {
    /// Marked superseded by `by` (its id, title and when it was said): the
    /// field, and its snippet led by the note.
    fn mark_superseded(&mut self, by: &str, by_title: &str, by_at: Millis) {
        let note = superseded_line(by, by_title, by_at);
        self.snippet = self.source.prefix(&cut(&format!("{note} {}: {}", self.title, self.text), CURATED_SNIPPET_MOST));
        self.superseded_by = Some(by.to_owned());
    }

    /// Superseded by nothing the caller is told of: the field empty, and its
    /// snippet its own words alone, as [`curated_found`] first gives them.
    fn mark_in_force(&mut self) {
        self.snippet = self.source.prefix(&cut(&format!("{}: {}", self.title, self.text), CURATED_SNIPPET_MOST));
        self.superseded_by = None;
    }
}

/// The answered asks and outcomes found, each marked with what `superseded`
/// (keyed `<kind>:<id>`, [`superseded_keys`]) says replaced it now, and one
/// it says nothing of with nothing: what replaced it as it was found may
/// have been kept from the caller since, behind a wall raised while a
/// planner chose, and its id and its title are told no more.
fn mark_replaced(superseded: &HashMap<String, pill_record::Superseded>, asks: &mut [CuratedFound], outcomes: &mut [CuratedFound]) {
    for (kind, list) in [("ask", asks), ("outcome", outcomes)] {
        for hit in list {
            match superseded.get(&format!("{kind}:{}", hit.id)) {
                Some(by) => hit.mark_superseded(&by.by, &by.by_title, by.by_at),
                None if hit.superseded_by.is_some() => hit.mark_in_force(),
                None => {}
            }
        }
    }
}

/// A page Memory found (`r_page`): its chunks that say the words most,
/// secrets redacted, with whose it is.
#[derive(Clone, Debug, Serialize)]
pub struct PageHit {
    pub id: pill_proto::PageId,
    pub project: Option<ProjectId>,
    pub project_name: Option<String>,
    /// The thread it was written in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub title: String,
    pub kind: String,
    /// When its newest version was written.
    pub at: Millis,
    /// Its chunks that say the words, under their headings.
    pub text: String,
    pub snippet: String,
    pub source: Attribution,
    /// How many of the words it holds.
    #[serde(skip)]
    pub held: usize,
}

/// A standing rule Memory found, with whose it is.
#[derive(Clone, Debug, Serialize)]
pub struct RuleHit {
    pub id: pill_proto::RuleId,
    /// Its project; none: the workspace's.
    pub project: Option<ProjectId>,
    pub project_name: Option<String>,
    /// The rule, whole.
    pub text: String,
    /// When it was said.
    pub at: Millis,
    /// Written down by a thread that learned it, not said by a member.
    pub learned: bool,
    /// The one role it holds for, if it holds for one only, and its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<pill_proto::RoleId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_name: Option<String>,
    /// The label, then the start of the rule ([`RULE_SNIPPET_MOST`]).
    pub snippet: String,
    pub source: Attribution,
}

/// A role Memory found: when to hand work to it, with whose it is.
#[derive(Clone, Debug, Serialize)]
pub struct RoleHit {
    pub id: pill_proto::RoleId,
    /// Its project; none: the workspace's.
    pub project: Option<ProjectId>,
    pub project_name: Option<String>,
    pub name: String,
    /// When to hand work to it, whole.
    pub text: String,
    /// When it last changed.
    pub at: Millis,
    /// The label, then its name and the start of when to use it
    /// ([`RULE_SNIPPET_MOST`]).
    pub snippet: String,
    pub source: Attribution,
}

/// A project Board post Memory found, with whose it is.
#[derive(Clone, Debug, Serialize)]
pub struct BoardHit {
    pub project: ProjectId,
    pub project_name: String,
    /// Its channel's path.
    pub channel: String,
    /// The post's seq (for a recent thread head: its root's).
    pub seq: u64,
    /// The seq of the board thread it is in.
    pub thread_seq: u64,
    /// Who wrote it, as the board shows them.
    pub handle: String,
    /// When it was written (for a recent thread head: its newest message).
    pub at: Millis,
    /// What it says, cut to [`BOARD_TEXT_MOST`] characters.
    pub text: String,
    /// The label, then what it says.
    pub snippet: String,
    pub source: Attribution,
    /// `words` (found by the question's words) or `recent` (the newest
    /// activity, for a broad question).
    pub found_by: &'static str,
}

/// A Wiki page Memory found, with whose it is: a project's, or (for the
/// owner's side alone) a contact's.
#[derive(Clone, Debug, Serialize)]
pub struct WikiHit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// A contact wiki's page: whose (its name is `project_name`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact: Option<pill_proto::ContactId>,
    pub project_name: String,
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub version: u64,
    pub updated_at: Millis,
    /// The label, then its summary and the sections that say the words.
    pub snippet: String,
    pub source: Attribution,
    /// Found holding every word, not by a search for any of them.
    #[serde(skip)]
    pub every_word: bool,
    /// The newest document along its chain that supersedes it
    /// (`<kind>:<row id>`), where the caller reaches that one too: still
    /// found, never taken for what is in force now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
}

impl WikiHit {
    /// Marked superseded by `by`: the field, and its snippet led by the
    /// note of what replaced it, after its label.
    fn mark_superseded(&mut self, by: &pill_record::Superseded) {
        let note = superseded_note(by);
        let rest = self.snippet.strip_prefix(self.source.label.as_str()).unwrap_or(&self.snippet).trim_start().to_owned();
        self.snippet = self.source.prefix(&format!("{note} {rest}"));
        self.superseded_by = Some(by.by.clone());
    }
}

/// The most bytes of an answered ask's or a page's words a
/// `recall.search` hit carries.
const SEARCH_TEXT_MOST: usize = 1024;

/// The bytes (compact JSON) a thread's `recall.search` answer is held to.
/// Twice a list read's: it is up to twelve lists in one.
pub const RECALL_SEARCH_BYTE_CAP: usize = 8_192;
/// The bytes a cut answer may come to as a harness is sent it: a string in
/// a JSON message, its quotes and backslashes escaped again. Under the
/// about 10 KB Antigravity's ACP keeps inline, however many there are.
const RECALL_SEARCH_SENT_CAP: usize = 10_000;

/// A cut search's kinds of hit, in the order places are given out, each
/// with what is kept of its hits beside their title and snippet: what
/// opens one, when it was and how well it matched, and what a reader would
/// go wrong without (a document superseded, an answer that is no owner's, a
/// rule a thread wrote down).
const SEARCH_KINDS: &[(&str, &[&str])] = &[
    ("threads", &["thread"]),
    ("memories", &["thread", "speaker", "at"]),
    ("sessions", &["session", "changed", "relevance"]),
    ("transcripts", &["thread", "seq", "who", "at", "relevance"]),
    ("board", &["project", "channel", "seq", "thread_seq", "at"]),
    ("wiki", &["project", "contact", "slug", "updated_at", "superseded_by"]),
    ("rules", &["id", "at", "learned"]),
    ("roles", &["id", "at"]),
    ("asks", &["id", "answered_by", "at", "superseded_by"]),
    ("outcomes", &["id", "at", "superseded_by"]),
    ("pages", &["id", "at"]),
    ("outward", &["id", "status", "created_at"]),
];

/// The most bytes of a hit's title and of its snippet in a cut search,
/// tried in turn until the best hit of every kind fits.
const SEARCH_CUTS: &[(usize, usize)] = &[(120, 240), (120, 120), (120, 0), (0, 0)];

/// `text` in at most `most` bytes, its `…` counted, on a character's edge.
fn within(text: &str, most: usize) -> String {
    if text.len() <= most { text.to_owned() } else { capped(text, most.saturating_sub('…'.len_utf8())) }
}

/// One hit of a cut search: `keys` as they are where they hold something (a
/// `false` says nothing its absence does not), its title and its snippet
/// cut short (left out at 0).
fn brief_search_hit(hit: &Value, keys: &[&str], (title_most, snippet_most): (usize, usize)) -> Value {
    let mut out = serde_json::Map::new();
    for key in keys {
        if let Some(value) = hit.get(*key).filter(|value| !value.is_null() && **value != json!(false)) {
            out.insert((*key).to_owned(), value.clone());
        }
    }
    // A thread's title and time are those of the registration that matched.
    if let Some(at) = hit["matched"].get("at") {
        out.insert("at".into(), at.clone());
    }
    let title = [&hit["title"], &hit["name"], &hit["matched"]["title"]].into_iter().find_map(Value::as_str);
    for (key, text, most) in [("title", title, title_most), ("snippet", hit["snippet"].as_str(), snippet_most)] {
        if let Some(text) = text.filter(|text| most > 0 && !text.is_empty()) {
            out.insert(key.to_owned(), json!(within(text, most)));
        }
    }
    Value::Object(out)
}

/// A search answered to a thread, held to [`RECALL_SEARCH_BYTE_CAP`], and to
/// [`RECALL_SEARCH_SENT_CAP`] as it is sent. One under both is left as it
/// is. One over either has its hits made brief ([`brief_search_hit`]) and the places given out fairly: the best hit of
/// every kind first, then the next best of each kind in turn, a kind done
/// once its next does not fit. So each kind's hits are its best ones, none
/// skipped for a smaller one below it, and no kind that found something
/// goes unsaid. `omitted` counts what was found (all the caller may read)
/// and left off, by kind.
fn cap_search(out: &mut Value) {
    use crate::projection::json_bytes;
    let fits = |page: &Value| json_bytes(page) <= RECALL_SEARCH_BYTE_CAP && json_bytes(&json!(page.to_string())) <= RECALL_SEARCH_SENT_CAP;
    if fits(out) {
        return;
    }
    let found: Vec<Vec<Value>> = SEARCH_KINDS
        .iter()
        .map(|(kind, _)| match out.get_mut(*kind).map(Value::take) {
            Some(Value::Array(hits)) => hits,
            _ => Vec::new(),
        })
        .collect();
    // The whole answer with so many of each kind's hits: measured as it is
    // sent, what it says of the cut and all.
    let page = |brief: &[Vec<Value>], kept: &[usize]| {
        let mut page = serde_json::Map::new();
        let mut omitted = serde_json::Map::new();
        for (((kind, _), hits), &kept) in SEARCH_KINDS.iter().zip(brief).zip(kept) {
            page.insert((*kind).to_owned(), json!(hits[..kept]));
            if hits.len() > kept {
                omitted.insert((*kind).to_owned(), json!(hits.len() - kept));
            }
        }
        page.insert("truncated".into(), json!(true));
        page.insert("omitted".into(), Value::Object(omitted));
        page.insert("note".into(), json!(SEARCH_CUT_NOTE));
        Value::Object(page)
    };
    for (tried, cuts) in SEARCH_CUTS.iter().enumerate() {
        let brief: Vec<Vec<Value>> = SEARCH_KINDS.iter().zip(&found).map(|((_, keys), hits)| hits.iter().map(|hit| brief_search_hit(hit, keys, *cuts)).collect()).collect();
        let mut kept: Vec<usize> = brief.iter().map(|hits| hits.len().min(1)).collect();
        let mut best = page(&brief, &kept);
        if !fits(&best) && tried + 1 < SEARCH_CUTS.len() {
            continue;
        }
        let mut open: Vec<usize> = (0..brief.len()).collect();
        while !open.is_empty() {
            open.retain(|&kind| {
                if kept[kind] == brief[kind].len() {
                    return false;
                }
                kept[kind] += 1;
                let more = page(&brief, &kept);
                if fits(&more) {
                    best = more;
                    return true;
                }
                kept[kind] -= 1;
                false
            });
        }
        *out = best;
        return;
    }
}

/// What a cut search says of itself. Every argument it names is one of
/// `recall.search`'s.
const SEARCH_CUT_NOTE: &str = "Cut to fit: the best hits of each kind, shortened; `omitted` counts the rest. A higher `limit` gives no more: narrow `query`, `project`, `after` or `before`. recall_read opens a thread or session whole.";

/// `text` cut to at most `most` bytes on a character's edge, `…` where cut.
fn capped(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    format!("{}…", crate::tiers::head(text, most))
}

/// The most of a board post's words a hit carries.
const BOARD_TEXT_MOST: usize = 600;

/// An outward action's attribution: `[Outward: <kind> | Project: <name>]`,
/// or `[Outward: <kind> | Workspace]` for work outside projects.
fn outward_source(project: Option<(&ProjectId, &str)>, kind: &str) -> Attribution {
    match project {
        Some((id, name)) => Attribution {
            context: SessionContext::Project,
            contact: None,
            project: Some(project_ref(id, name)),
            label: format!("[Outward: {} | Project: {}]", label_part(kind), label_part(name)),
        },
        None => Attribution { context: SessionContext::default(), contact: None, project: None, label: format!("[Outward: {} | Workspace]", label_part(kind)) },
    }
}

/// A search's words as outward actions are matched by them: each
/// whitespace-separated word, its edges' punctuation trimmed, any case,
/// with what makes it an id kept (`INV-901`, `4242`, `shop.example`,
/// `oac_…`). A word that says nothing is left out: a digit or two
/// (`pill_proto::outward_word_counts`), or letters alone that are short or
/// common.
fn outward_words(words: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in words.split_whitespace() {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        let letters = word.chars().all(char::is_alphabetic);
        if word.is_empty() || !pill_proto::outward_word_counts(&word) || (letters && (word.chars().count() < 3 || COMMON.contains(&word.as_str()))) || out.contains(&word) {
            continue;
        }
        out.push(word);
    }
    out
}

/// How outward actions are matched: by enough of the words or by an id
/// (a search), by any one of them (the curated sweep, weighed with the
/// rest after), or none at all, the newest (a broad question).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutwardMatch {
    Words,
    Any,
    Recent,
}

/// How many of `words` an action holds, in its kind, counterparty,
/// references, summary or project's name (its id only by an `oac_` word
/// that names it): `None` when it bears on too little of them
/// ([`enough_of`]), unless a word that reads as an id matched
/// (`pill_proto::outward_id_like`), or with `any` none matched.
fn outward_matched(words: &[String], action: &pill_proto::OutwardAction, project_name: Option<&str>, any: bool) -> Option<usize> {
    let mut fields = action.haystack();
    fields.extend(project_name.map(str::to_lowercase));
    let mut matched = 0usize;
    let mut by_id = false;
    for word in words {
        let singular = word.chars().all(char::is_alphabetic) && word.len() > 3 && word.ends_with('s');
        let found = action.finds(word, &fields) || (singular && action.finds(&word[..word.len() - 1], &fields));
        if found {
            matched += 1;
            by_id |= word.starts_with("oac_") || pill_proto::outward_id_like(word);
        }
    }
    (matched > 0 && (any || by_id || matched >= enough_of(words.len()))).then_some(matched)
}

/// Outward actions with `words` that `actor` may read, read straight from
/// the record: never for a contact's conversation or a search held to a
/// contact, a line or the assistant's conversations, nor a thread whose
/// memory is off ([`reads_project_internals`]); as `outward.list` gives
/// them to it (a project's thread its own project's alone, a thread
/// outside projects only what its whole reach sees, the owner's own
/// outside projects held from work), and besides, for a thread, only work
/// its whole reach sees (`sees_thread`: a straddler none); held to
/// `scope`, to when each project's memory came on, and to `range`. Those
/// that hold most of the words first, then the newest; at most `limit`.
/// `Recent`: the newest, whatever the words, read no further than needed.
#[allow(clippy::too_many_arguments)]
fn outward_hits(
    store: &pill_record::SqliteStore,
    actor: &Actor,
    words: &str,
    filter: &RecallFilter,
    scope: &pill_proto::ProjectScope,
    range: &TimeRange,
    limit: usize,
    mode: OutwardMatch,
) -> Result<Vec<OutwardHit>, pill_record::StoreError> {
    let words = outward_words(words);
    let recent = mode == OutwardMatch::Recent;
    if limit == 0 || (words.is_empty() && !recent) || !reads_project_internals(store, actor, filter)? {
        return Ok(Vec::new());
    }
    // A thread's whole reach, against each action's work: never work it
    // does not see, whatever else let it through.
    let mine = match actor {
        Actor::Thread { thread } => match store.find::<pill_proto::Thread>(thread.as_str())? {
            Some(row) => Some(crate::reach::reaching(store, &row)?),
            None => return Ok(Vec::new()),
        },
        _ => None,
    };
    // Held in SQL to the projects asked for, to each project's memory and
    // to `range` before any limit, so a busier project never crowds out a
    // narrowed read; the newest are read no further than a few times what
    // is asked, matched words read every one the caller sees.
    let seen = match store.outward_remembered(actor, recent.then_some(limit.saturating_mul(8)), scope, range) {
        Ok(seen) => seen,
        Err(pill_record::StoreError::Refused(_)) => return Ok(Vec::new()),
        Err(other) => return Err(other),
    };
    let remembered: HashMap<ProjectId, Millis> = store.all::<pill_proto::Project>()?.into_iter().filter_map(|p| p.settings.memory.remembered_from().map(|since| (p.id, since))).collect();
    let mut sees: HashMap<Option<ProjectId>, bool> = HashMap::new();
    let mut hits: Vec<OutwardHit> = Vec::new();
    for (action, name) in seen {
        if recent && hits.len() >= limit {
            break;
        }
        if !scope.passes(action.project.as_ref()) || !range.overlaps(action.created_at, action.updated_at) {
            continue;
        }
        if let Some(project) = &action.project {
            match remembered.get(project) {
                Some(since) if action.created_at >= *since => {}
                _ => continue,
            }
        }
        if let Some(mine) = &mine {
            let seen_here = match sees.get(&action.project) {
                Some(seen_here) => *seen_here,
                None => {
                    let seen_here = pill_proto::sees_thread(mine, &crate::reach::of_work(store, action.project.as_ref())?);
                    sees.insert(action.project.clone(), seen_here);
                    seen_here
                }
            };
            if !seen_here {
                continue;
            }
        }
        let matched = if recent {
            0
        } else {
            match outward_matched(&words, &action, name.as_deref(), mode == OutwardMatch::Any) {
                Some(matched) => matched,
                None => continue,
            }
        };
        let source = outward_source(action.project.as_ref().zip(name.as_deref()), &action.kind);
        let mut hit = OutwardHit {
            id: action.id,
            project: action.project,
            project_name: name,
            thread: action.thread,
            kind: action.kind,
            counterparty: action.counterparty,
            references: action.references,
            summary: action.summary,
            status: action.status,
            created_at: action.created_at,
            updated_at: action.updated_at,
            snippet: String::new(),
            source,
            found_by: if recent { "recent" } else { "words" },
            matched,
        };
        hit.snippet = hit.source.prefix(&hit.line());
        hits.push(hit);
    }
    hits.sort_by(|a, b| b.matched.cmp(&a.matched).then(b.updated_at.cmp(&a.updated_at)).then_with(|| b.id.as_str().cmp(a.id.as_str())));
    hits.truncate(limit);
    Ok(hits)
}

fn cut(text: &str, most: usize) -> String {
    let line = one_line(text);
    if line.chars().count() <= most {
        return line;
    }
    let mut out: String = line.chars().take(most).collect();
    out.push('…');
    out
}

/// The most characters of a past session's first message a `recall.search`
/// hit gives, `…` included. A whole first message (an uploaded prompt can
/// run to many KB) filled a harness's tool-output preview and drowned out
/// everything else found; `recall.read` gives it whole.
const SESSION_FIRST_MOST: usize = 240;

/// A past session's first message as a search hit gives it: one line, at
/// most [`SESSION_FIRST_MOST`] characters.
fn session_first_preview(text: &str) -> String {
    let line = one_line(text);
    if line.chars().count() <= SESSION_FIRST_MOST {
        return line;
    }
    let mut out = line.chars().take(SESSION_FIRST_MOST - 1).collect::<String>().trim_end().to_owned();
    out.push('…');
    out
}

/// Past sessions found by a search, each one's `first` cut to a preview
/// ([`session_first_preview`]).
fn with_session_previews(mut sessions: Vec<Value>) -> Vec<Value> {
    for session in &mut sessions {
        if let Some(first) = session.get_mut("first") {
            if let Some(text) = first.as_str() {
                // Redacted whole, before it is made one line and cut: a
                // key's lines and its END go with it.
                *first = Value::String(session_first_preview(&pill_record::redact::secrets(text)));
            }
        }
    }
    sessions
}

fn project_ref(project: &ProjectId, name: &str) -> pill_proto::ProjectRef {
    pill_proto::ProjectRef { id: project.clone(), name: name.to_owned() }
}

/// A board post's attribution: `[Board: <channel> #<seq> | Project: <name>]`.
fn board_source(project: &ProjectId, name: &str, channel: &str, seq: u64) -> Attribution {
    Attribution {
        context: SessionContext::Project,
        contact: None,
        project: Some(project_ref(project, name)),
        label: format!("[Board: {} #{seq} | Project: {}]", label_part(channel), label_part(name)),
    }
}

/// A wiki page's attribution: `[Wiki: <slug> | Project: <name>]`.
fn wiki_source(project: &ProjectId, name: &str, slug: &str) -> Attribution {
    Attribution {
        context: SessionContext::Project,
        contact: None,
        project: Some(project_ref(project, name)),
        label: format!("[Wiki: {} | Project: {}]", label_part(slug), label_part(name)),
    }
}

/// A wiki hit's key: `<kind>:<project>:<slug>` for a project's page,
/// `<kind>:<contact>:<slug>` for a contact's.
fn wiki_key(kind: &str, hit: &WikiHit) -> String {
    let whose = hit.project.as_ref().map(|p| p.to_string()).or_else(|| hit.contact.as_ref().map(|c| c.to_string())).unwrap_or_default();
    format!("{kind}:{whose}:{}", hit.slug)
}

/// A contact wiki page's attribution, for the owner's side alone:
/// `[Wiki: <slug> | <Name>'s contact wiki]`.
fn contact_wiki_source(name: &str, slug: &str) -> Attribution {
    Attribution {
        context: SessionContext::MessageAssistant,
        contact: None,
        project: None,
        label: format!("[Wiki: {} | {}'s contact wiki]", label_part(slug), label_part(name)),
    }
}

/// A standing rule's attribution: `[Standing rule]` for the workspace's,
/// `[Rule | Project: <name>]` for a project's; one for one role only says
/// which (`[Rule (role: <role>) | Project: <name>]`).
fn rule_source(project: Option<(&ProjectId, &str)>, role: Option<&str>) -> Attribution {
    let held = role.map(|role| format!(" (role: {})", label_part(role))).unwrap_or_default();
    match project {
        Some((id, name)) => Attribution {
            context: SessionContext::Project,
            contact: None,
            project: Some(project_ref(id, name)),
            label: format!("[Rule{held} | Project: {}]", label_part(name)),
        },
        None => Attribution { context: SessionContext::default(), contact: None, project: None, label: format!("[Standing rule{held}]") },
    }
}

/// The most of a rule's or role's words its hit's `snippet` carries; its
/// `text` is whole.
const RULE_SNIPPET_MOST: usize = 240;
/// The most standing rules, and roles, `recall.search` gives.
const RULES_SEARCH_MOST: usize = 5;

/// A role's attribution: `[Role: <name> | Project: <name>]`, or
/// `[Role: <name> | Workspace]`.
fn role_source(role: &str, project: Option<(&ProjectId, &str)>) -> Attribution {
    match project {
        Some((id, name)) => Attribution {
            context: SessionContext::Project,
            contact: None,
            project: Some(project_ref(id, name)),
            label: format!("[Role: {} | Project: {}]", label_part(role), label_part(name)),
        },
        None => Attribution { context: SessionContext::default(), contact: None, project: None, label: format!("[Role: {} | Workspace]", label_part(role)) },
    }
}

/// An attribution of a curated-tier document that is not a rule, a role,
/// a board post or a wiki page: `[<What> | Project: <name>]`, `[<What> |
/// Outside projects]` for the member's own work, or `[<What> | Your
/// assistant]` (in the assistant's context) for the owner's own assistant
/// work.
fn curated_source(what: &str, project: Option<(&ProjectId, &str)>, owner: bool) -> Attribution {
    if owner && project.is_none() {
        return Attribution { context: SessionContext::MessageAssistant, contact: None, project: None, label: format!("[{} | Your assistant]", label_part(what)) };
    }
    match project {
        Some((id, name)) => Attribution {
            context: SessionContext::Project,
            contact: None,
            project: Some(project_ref(id, name)),
            label: format!("[{} | Project: {}]", label_part(what), label_part(name)),
        },
        None => Attribution { context: SessionContext::default(), contact: None, project: None, label: format!("[{} | Outside projects]", label_part(what)) },
    }
}

/// What of the curated tier `actor` may be given with `filter` and
/// `scope`, worked out once here and held in SQL by the record
/// (`SqliteStore::curated_search`). Nothing for a caller the record holds
/// to nothing (`recall_held` refuses: a thread whose memory is off, a
/// contact that reads no memory), nor for a routine or one from outside.
///
/// - Project internals ([`reads_project_internals`]: never a contact's
///   conversation or a search held to a contact, a line or the
///   assistant's conversations): the workspace's rules and roles, the
///   curated internals of each project whose wiki it reads and the board of
///   each whose board it reads ([`project_reads`]: memory on and from
///   when, in the scope, never across a sealed compartment, a thread's own
///   project alone).
/// - Work outside every project (`member`): the member, the hub and the
///   owner's own assistant thread, where it reads internals and the scope
///   takes in what is outside every project.
/// - The owner's own assistant work (`owner`): the same callers, where the
///   scope takes in what is outside every project and the filter lets the
///   owner's own conversations through (`RecallFilter::passes` with the
///   owner's tag: never held to `project` context or a line, never another
///   contact, never with the owner left out).
///
/// A thread is held to its own role's rules, and to the pages of threads
/// it sees.
pub(crate) fn curated_reach(store: &pill_record::SqliteStore, actor: &Actor, filter: &RecallFilter, scope: &pill_proto::ProjectScope) -> Result<CuratedReach, pill_record::StoreError> {
    let Ok(held) = store.recall_held(actor, filter) else { return Ok(CuratedReach::default()) };
    let (owners, viewer_thread, thread_role) = match actor {
        Actor::Member { .. } | Actor::Hub => (true, None, None),
        Actor::Thread { thread } => match store.find::<pill_proto::Thread>(thread.as_str())? {
            Some(row) => (store.assistant_is_owners(&row)?, Some(thread.clone()), Some(row.role.clone())),
            None => return Ok(CuratedReach::default()),
        },
        _ => return Ok(CuratedReach::default()),
    };
    let internals = reads_project_internals(store, actor, filter)?;
    let (projects, boards) = if internals {
        let reads = project_reads(store, actor, filter, scope)?;
        let projects = reads.iter().filter(|r| r.wiki).map(|r| (r.project.clone(), r.since)).collect();
        let boards = reads.iter().filter_map(|r| r.gate.clone().map(|gate| (r.project.clone(), r.since, gate))).collect();
        (projects, boards)
    } else {
        (Vec::new(), Vec::new())
    };
    let outside = owners && scope.passes(None);
    let member = outside && internals;
    let owner = outside && {
        let tag = owner_tag(store)?;
        held.passes(SessionContext::MessageAssistant, tag.as_ref())
    };
    // The owner's own thread is given nothing of a contact kept for a
    // sealed project (M5); the member and the hub every contact's.
    let walled_contacts = if owner && viewer_thread.is_some() { store.assistant_walled_from_owner()? } else { Vec::new() };
    // A contact's conversation that shares the hive mind: its circle's
    // contact wikis and shared notes (Assistant Hive Mind S2), where the
    // search takes in the assistant's conversations and its circle's
    // contacts pass what it asked for.
    let circle = if owners || held.context == Some(pill_proto::ContextFilter::Project) || held.line.is_some() {
        None
    } else {
        store.assistant_circle_reach(actor)?.map(|mut circle| {
            let passes = |id: &pill_proto::ContactId| held.contact.as_ref().is_none_or(|asked| asked.list().iter().any(|who| who == id.as_str()));
            circle.wikis.retain(|id| passes(id));
            circle.circle.retain(|id| passes(id));
            circle.me = circle.me.filter(|id| passes(id));
            circle
        })
    };
    Ok(CuratedReach { workspace: internals, member, owner, projects, boards, thread_role, viewer_thread, circle, walled_contacts })
}

/// The owner's own conversations' tag, as a filter is held to it: the
/// owner's contact, where there is one.
fn owner_tag(store: &pill_record::SqliteStore) -> Result<Option<pill_proto::AssistantSession>, pill_record::StoreError> {
    let owner = store.owner_contact()?;
    Ok(owner.map(|contact| pill_proto::AssistantSession {
        session_context: SessionContext::MessageAssistant,
        contact_id: contact.id,
        contact_name: contact.name,
        contact_tier: pill_proto::Tier::Owner,
        line: String::new(),
        agent: false,
        stored: false,
        reads: true,
    }))
}

/// What one `recall.ask` reads of the curated tier once, for all its
/// searches: what the caller may be given, and the pages it may search.
struct CuratedPrep {
    reach: CuratedReach,
    metas: Vec<(pill_record::PageMeta, Option<String>)>,
}

/// [`CuratedPrep`] for one caller: an empty one where it cannot be told.
async fn curated_prep(record: &Record, actor: &Actor, filter: &RecallFilter, read_pages: bool) -> CuratedPrep {
    let (who, asked) = (actor.clone(), filter.clone());
    let read = record
        .read(move |store| {
            let Ok(scope) = store.recall_scope(&who, &asked) else { return Ok(CuratedPrep { reach: CuratedReach::default(), metas: Vec::new() }) };
            let reach = curated_reach(store, &who, &asked, &scope)?;
            let metas = if read_pages { page_metas(store, &reach)? } else { Vec::new() };
            Ok(CuratedPrep { reach, metas })
        })
        .await;
    read.unwrap_or_else(|why| {
        eprintln!("pill-hub: Memory could not tell what of its curated tier a caller reads: {why}");
        CuratedPrep { reach: CuratedReach::default(), metas: Vec::new() }
    })
}

/// The pages `reach` may search, newest first, each with its project's
/// name: all of them (what the record keeps of a page, not its words), so
/// a search held to a time finds its older pages too; [`page_hits`] holds
/// them to the range, then reads the words of [`PAGES_READ_MOST`] at most.
fn page_metas(store: &pill_record::SqliteStore, reach: &CuratedReach) -> Result<Vec<(pill_record::PageMeta, Option<String>)>, pill_record::StoreError> {
    if reach.is_empty() {
        return Ok(Vec::new());
    }
    let metas = store.recall_pages_meta(reach, None, None, PAGE_METAS_MOST)?;
    let names = project_names(store, metas.iter().filter_map(|m| m.project.clone()))?;
    Ok(metas
        .into_iter()
        .map(|meta| {
            let name = meta.project.as_ref().and_then(|p| names.get(p)).cloned();
            (meta, name)
        })
        .collect())
}

/// Each project's name, for the projects `hits` are of.
fn project_names(store: &pill_record::SqliteStore, ids: impl IntoIterator<Item = ProjectId>) -> Result<HashMap<ProjectId, String>, pill_record::StoreError> {
    let mut out = HashMap::new();
    for id in ids {
        if out.contains_key(&id) {
            continue;
        }
        if let Some(project) = store.find::<pill_proto::Project>(id.as_str())? {
            out.insert(id, project.name);
        }
    }
    Ok(out)
}

/// The most of an ask's or an outcome's words its hit's `snippet` carries.
const CURATED_SNIPPET_MOST: usize = 240;

/// An answered ask or an outcome the curated tier found, as a hit: an
/// ask answered by a Hive thread alone says so, never passing for the
/// owner's ruling.
fn curated_found(hit: &CuratedHit, names: &HashMap<ProjectId, String>) -> CuratedFound {
    let name = hit.project.as_ref().and_then(|p| names.get(p)).cloned();
    let what = match (hit.kind.as_str(), hit.answered_by.as_deref()) {
        ("ask", Some("owner")) => "Answered ask",
        ("ask", _) => "Hive answer",
        _ => "Outcome",
    };
    let source = curated_source(what, hit.project.as_ref().zip(name.as_deref()), hit.audience == "owner");
    let text = if hit.kind == "ask" { hit.body.trim().to_owned() } else { format!("{}: {}", hit.title, hit.body.trim()).trim_end_matches(": ").to_owned() };
    let mut found = CuratedFound {
        id: hit.row_id.clone(),
        project: hit.project.clone(),
        project_name: name,
        thread: hit.thread.clone(),
        title: hit.title.clone(),
        answered_by: hit.answered_by.clone(),
        snippet: source.prefix(&cut(&format!("{}: {}", hit.title, text), CURATED_SNIPPET_MOST)),
        text,
        at: hit.at,
        source,
        superseded_by: None,
    };
    // Superseded, where the caller reaches what replaced it: said so.
    if let Some(by) = hit.superseded_by.as_deref() {
        found.mark_superseded(by, hit.superseded_by_title.as_deref().unwrap_or_default(), hit.superseded_by_at.unwrap_or(hit.at));
    }
    found
}

/// The answered asks and outcomes with `words` that `reach` lets in, each
/// ask one its thread sees ([`ask_sight`]), said within `range`, at most
/// `limit` of each, best first. One that cannot be searched is left out
/// (and said in the hub's log), never the search.
fn curated_asks_outcomes(store: &pill_record::SqliteStore, reach: &CuratedReach, words: &str, range: &TimeRange, limit: u32) -> (Vec<CuratedFound>, Vec<CuratedFound>) {
    let hits = match ask_sight::search(store, reach, words, &["ask", "outcome"], range.after, range.before, limit.saturating_mul(2)) {
        Ok(hits) => hits,
        Err(why) => {
            eprintln!("pill-hub: Memory could not search its curated tier: {why}");
            return (Vec::new(), Vec::new());
        }
    };
    let names = project_names(store, hits.iter().filter_map(|h| h.project.clone())).unwrap_or_default();
    let (mut asks, mut outcomes) = (Vec::new(), Vec::new());
    for hit in &hits {
        let found = curated_found(hit, &names);
        match hit.kind.as_str() {
            "ask" if asks.len() < limit as usize => asks.push(found),
            "outcome" if outcomes.len() < limit as usize => outcomes.push(found),
            _ => {}
        }
    }
    (asks, outcomes)
}

/// The most pages a search reads the words of: the newest that the
/// caller may read within the search's range.
const PAGES_READ_MOST: usize = 300;
/// The most pages listed for one `recall.ask` (what the record keeps of
/// each, not its words), before any range.
const PAGE_METAS_MOST: u32 = 20_000;
/// The most of a page's words one hit carries.
const PAGE_TEXT_MOST: usize = 4 * 1024;

/// The pages with `words` among `metas` (the pages the caller may read,
/// newest first, as the record gave them), each with its chunks that say
/// the most of them (read through the page cache: a blob never changes),
/// those that say the most of the words first, then the newest; at most
/// `limit`. A page whose words cannot be read is left out.
async fn page_hits(pages: &crate::pages::Pages, metas: &[(pill_record::PageMeta, Option<String>)], words: &str, range: &TimeRange, limit: u32) -> Vec<PageHit> {
    let terms = significant(words);
    if terms.is_empty() || metas.is_empty() || limit == 0 {
        return Vec::new();
    }
    // Within the range first, then the newest few read: a search held to a
    // month reads that month's pages, however many came after.
    let metas: Vec<(pill_record::PageMeta, Option<String>)> = metas.iter().filter(|(meta, _)| range.overlaps(meta.at, meta.at)).take(PAGES_READ_MOST).cloned().collect();
    let pages = pages.clone();
    let found = tokio::task::spawn_blocking(move || {
        let matcher = |text: &str| matched_each(&terms, text);
        let mut out: Vec<PageHit> = Vec::new();
        for (meta, name) in metas {
            let Some(chunks) = crate::tiers::page_cache().chunks(&meta.blob, || pages.get(&meta.blob)) else { continue };
            let Some((held, text)) = crate::tiers::page_hit(&meta.title, &chunks, &matcher, PAGE_TEXT_MOST) else { continue };
            let source = curated_source(&format!("Page: {}", meta.title), meta.project.as_ref().zip(name.as_deref()), meta.owner);
            out.push(PageHit {
                id: meta.id,
                project: meta.project,
                project_name: name,
                thread: meta.thread,
                snippet: source.prefix(&cut(&text, CURATED_SNIPPET_MOST)),
                title: meta.title,
                kind: meta.kind,
                at: meta.at,
                text,
                source,
                held,
            });
        }
        out.sort_by(|a, b| b.held.cmp(&a.held).then(b.at.cmp(&a.at)));
        out.truncate(limit as usize);
        out
    })
    .await;
    found.unwrap_or_default()
}

/// A project whose rules and roles a caller reads: its id, its name, and
/// from when its memory is on.
type RulesProject = (ProjectId, String, Millis);

/// Where `actor` reads standing rules and roles with `filter` and `scope`:
/// the workspace's wherever it reads project internals at all
/// ([`reads_project_internals`]: never a contact's conversation or a
/// search held to a contact, a line or the assistant's conversations, nor
/// a thread whose memory is off), and those of each project whose wiki it
/// reads ([`project_reads`]: memory on, in the scope, never across a
/// sealed compartment, a thread's own project alone), with its name and
/// from when its memory is on.
fn rules_reach(store: &pill_record::SqliteStore, actor: &Actor, filter: &RecallFilter, scope: &pill_proto::ProjectScope) -> Result<(bool, Vec<RulesProject>), pill_record::StoreError> {
    if !reads_project_internals(store, actor, filter)? {
        return Ok((false, Vec::new()));
    }
    let projects = project_reads(store, actor, filter, scope)?.into_iter().filter(|reads| reads.wiki).map(|reads| (reads.project, reads.name, reads.since)).collect();
    Ok((true, projects))
}

/// The standing rules and roles with `words` that `actor` reads
/// ([`rules_reach`]), at most `limit` of each, held to `range` (a rule
/// holds from when it was said until now) and, a project's, to when its
/// memory came on.
#[allow(clippy::too_many_arguments)]
fn rule_hits(
    store: &pill_record::SqliteStore,
    actor: &Actor,
    words: &str,
    filter: &RecallFilter,
    scope: &pill_proto::ProjectScope,
    range: &TimeRange,
    now: Millis,
    limit: u32,
) -> Result<(Vec<RuleHit>, Vec<RoleHit>), pill_record::StoreError> {
    let (workspace, projects) = rules_reach(store, actor, filter, scope)?;
    if !workspace && projects.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let ids: Vec<ProjectId> = projects.iter().map(|(id, _, _)| id.clone()).collect();
    let of = |project: Option<&ProjectId>| projects.iter().find(|(id, _, _)| Some(id) == project);
    // A rule or role of a project from before its memory came on, or
    // outside the range, is left out.
    let kept = |project: Option<&ProjectId>, at: Millis| of(project).is_none_or(|(_, _, since)| at >= *since) && range.overlaps(at, now.max(at));
    // Every one that bears on the words is read (rules and roles are few),
    // and the limit taken after the range and the memory's start, so a
    // range never leaves fewer than there are in it.
    let mut rules = Vec::new();
    for hit in store.recall_rules(actor, words, filter, workspace, &ids, u32::MAX)? {
        if rules.len() >= limit as usize {
            break;
        }
        if !kept(hit.project.as_ref(), hit.at) {
            continue;
        }
        let name = of(hit.project.as_ref()).map(|(_, name, _)| name.clone());
        let source = rule_source(hit.project.as_ref().zip(name.as_deref()), hit.role_name.as_deref());
        let text = one_line(&pill_record::redact::secrets(&hit.text));
        rules.push(RuleHit {
            id: hit.id,
            project: hit.project,
            project_name: name,
            snippet: source.prefix(&cut(&text, RULE_SNIPPET_MOST)),
            text,
            at: hit.at,
            learned: hit.learned,
            role: hit.role,
            role_name: hit.role_name,
            source,
        });
    }
    let mut roles = Vec::new();
    for hit in store.recall_roles(actor, words, filter, workspace, &ids, u32::MAX, now)? {
        if roles.len() >= limit as usize {
            break;
        }
        if !kept(hit.project.as_ref(), hit.at) {
            continue;
        }
        let name = of(hit.project.as_ref()).map(|(_, name, _)| name.clone());
        let source = role_source(&hit.name, hit.project.as_ref().zip(name.as_deref()));
        let text = one_line(&pill_record::redact::secrets(&hit.text));
        roles.push(RoleHit { id: hit.id, project: hit.project, project_name: name, snippet: source.prefix(&cut(&format!("{}: {text}", hit.name), RULE_SNIPPET_MOST)), name: hit.name, text, at: hit.at, source });
    }
    Ok((rules, roles))
}

/// A project whose Board or Wiki Memory reads for one caller.
struct ProjectReads {
    project: ProjectId,
    name: String,
    /// From when its memory is on: nothing of it from before is read.
    since: Millis,
    /// What of its board the caller may read; none: nothing.
    gate: Option<pill_record::ReadGate>,
    /// Whether the caller reads its wiki.
    wiki: bool,
}

/// Whether `actor` reads project internals (Board posts, Wiki pages, the
/// recent-activity fallback) with `filter`: the member, the hub, and a
/// thread of work. Never a contact's conversation (by its tag or by what
/// kind of work it is, as [`past_open`] tells it), nor a search held to a
/// contact, a line or the assistant's conversations, nor a thread whose
/// memory is off, a routine's run or a caller from outside.
fn reads_project_internals(store: &pill_record::SqliteStore, actor: &Actor, filter: &RecallFilter) -> Result<bool, pill_record::StoreError> {
    if !sessions_pass(filter) {
        return Ok(false);
    }
    match actor {
        Actor::Member { .. } | Actor::Hub => {}
        Actor::Thread { thread } => match store.find::<pill_proto::Thread>(thread.as_str())? {
            Some(row) => {
                let contacts = row.session_context() == SessionContext::MessageAssistant
                    && !row.assistant.as_ref().is_some_and(|tag| tag.contact_tier == pill_proto::Tier::Owner);
                if contacts {
                    return Ok(false);
                }
            }
            None => return Ok(false),
        },
        _ => return Ok(false),
    }
    // As the record holds it for the caller: a contact's assistant is held
    // to its contact, and a thread whose memory is off reads nothing.
    Ok(store.recall_held(actor, filter).is_ok_and(|held| sessions_pass(&held)))
}

/// The projects whose Board or Wiki `actor` reads with `filter` and
/// `scope`: in the scope, memory on, within the caller's whole reach (a
/// sealed compartment is never crossed, and a thread that straddles reads
/// none), and for the board, a read gate that lets something through
/// (`board_read_gate`: a thread reads its own project's alone, as its
/// grants allow). A thread reads its own project's wiki alone.
fn project_reads(store: &pill_record::SqliteStore, actor: &Actor, filter: &RecallFilter, scope: &pill_proto::ProjectScope) -> Result<Vec<ProjectReads>, pill_record::StoreError> {
    if !reads_project_internals(store, actor, filter)? {
        return Ok(Vec::new());
    }
    let mine = match actor {
        Actor::Thread { thread } => match store.find::<pill_proto::Thread>(thread.as_str())? {
            Some(row) => Some((row.project.clone(), crate::reach::reaching(store, &row)?)),
            None => return Ok(Vec::new()),
        },
        _ => None,
    };
    let mut out = Vec::new();
    for project in store.all::<pill_proto::Project>()? {
        let Some(since) = project.settings.memory.remembered_from().filter(|_| scope.passes(Some(&project.id))) else {
            continue;
        };
        if let Some((_, reach)) = &mine {
            if !pill_proto::sees_thread(reach, &crate::reach::of_work(store, Some(&project.id))?) {
                continue;
            }
        }
        let gate = match store.board_read_gate(&project.id, actor) {
            Ok(gate) if gate.any() => Some(gate),
            Ok(_) | Err(pill_record::StoreError::Refused(_)) => None,
            Err(other) => return Err(other),
        };
        let wiki = match &mine {
            Some((own, _)) => own.as_ref() == Some(&project.id),
            None => true,
        };
        if gate.is_none() && !wiki {
            continue;
        }
        out.push(ProjectReads { since, project: project.id, name: project.name, gate, wiki });
    }
    Ok(out)
}

/// The words of a search as the Board's and the Wiki's indexes take them:
/// words only, never a mark that reads as a query's syntax. A place in a
/// file (`store.rs:3237`) stays one word, so the Board's search knows the
/// number for a line and finds a range that starts there
/// (`store.rs:3237-3286`), where a bare `3237` is matched whole; any other
/// `:` parts words (`12:30`, `status:ready`). A host's port (`boat.dev:8080`,
/// `localhost:5173`) stays with it as a line does: the Board's search then
/// finds it with a path after it (`localhost:5173/inbox`), and the Wiki's
/// parts the two itself.
fn index_words(words: &str) -> String {
    let file = |word: &str| word.eq_ignore_ascii_case("localhost") || (word.contains(['.', '/']) && word.chars().any(char::is_alphabetic));
    let lines = |word: &str| word.starts_with(|c: char| c.is_ascii_digit()) && word.chars().all(|c| c.is_ascii_digit() || c == '-');
    let mut out = String::new();
    for run in words.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':'))) {
        let mut before = "";
        for word in run.split(':').map(|word| word.trim_matches(['-', '.', '/'])) {
            if !word.is_empty() {
                if !out.is_empty() {
                    out.push(if file(before) && lines(word) { ':' } else { ' ' });
                }
                out.push_str(word);
            }
            before = word;
        }
    }
    out
}

/// A board post as a hit.
fn board_hit(reads: &ProjectReads, post: &pill_proto::BoardPost, found_by: &'static str) -> BoardHit {
    let source = board_source(&reads.project, &reads.name, &post.path, post.seq);
    // Redacted whole, before it is made one line and cut: cut first, a
    // key's END is lost and its lines stay.
    let text = cut(&pill_record::redact::secrets(&post.body), BOARD_TEXT_MOST);
    BoardHit {
        project: reads.project.clone(),
        project_name: reads.name.clone(),
        channel: post.path.clone(),
        seq: post.seq,
        thread_seq: post.thread_seq(),
        handle: post.handle.clone(),
        at: post.at,
        snippet: source.prefix(&text),
        text,
        source,
        found_by,
    }
}

/// Project Board posts and Wiki pages with `words` that `actor` may read
/// ([`project_reads`]), held to `range` and to when each project's memory
/// came on; at most `limit` of each. A board or wiki that cannot be
/// searched is left out (and said in the hub's log), never the search.
#[allow(clippy::too_many_arguments)]
async fn project_hits(
    record: &Record,
    actor: &Actor,
    words: &str,
    filter: &RecallFilter,
    scope: &pill_proto::ProjectScope,
    range: &TimeRange,
    now: Millis,
    limit: u32,
) -> Result<(Vec<BoardHit>, Vec<WikiHit>), String> {
    let words = index_words(words);
    if words.is_empty() || limit == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let (who, asked, scope, within) = (actor.clone(), filter.clone(), scope.clone(), *range);
    record
        .read(move |store| {
            let mut board: Vec<BoardHit> = Vec::new();
            // Each page with its place in its own project's search, most
            // relevant first (the index's order).
            let mut wiki: Vec<(usize, WikiHit)> = Vec::new();
            for reads in project_reads(store, &who, &asked, &scope)? {
                if let Some(gate) = &reads.gate {
                    // Paged: a page's newest may all be left out (a channel
                    // the caller may not read, before its memory came on,
                    // outside the range), and never cost the rest their
                    // places.
                    let page = (limit * 3).clamp(20, 100);
                    let mut before: Option<u64> = None;
                    let mut taken = 0usize;
                    for _ in 0..BOARD_PAGES_MOST {
                        let (posts, next) = match store.board_search_prefix(&reads.project, &words, &pill_proto::BoardScope::All, before, page) {
                            Ok(found) => found,
                            Err(why) => {
                                eprintln!("pill-hub: Memory could not search the board of {}: {why}", reads.project);
                                break;
                            }
                        };
                        for post in &posts {
                            if taken >= limit as usize {
                                break;
                            }
                            if post.deleted || post.kind == pill_proto::BoardPostKind::Notice || !gate.allows(&post.path) || post.at < reads.since {
                                continue;
                            }
                            if !within.overlaps(post.at, post.edited_at.unwrap_or(post.at).max(post.at)) {
                                continue;
                            }
                            board.push(board_hit(&reads, post, "words"));
                            taken += 1;
                        }
                        match next {
                            Some(next) if taken < limit as usize => before = Some(next),
                            _ => break,
                        }
                    }
                }
                if reads.wiki {
                    // Over-fetched: pages from before its memory came on, or
                    // outside the range, are left out after the search.
                    // Every word first, then any of them; each page with
                    // its summary and the sections that say them.
                    match store.wiki_recall_search(&who, &reads.project, &words, (limit * 4).clamp(20, 100), now) {
                        Ok(found) => {
                            let mut rank = 0usize;
                            for page in found.get("pages").and_then(Value::as_array).into_iter().flatten() {
                                let text = |name: &str| page.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
                                let updated_at = page.get("updated_at").and_then(Value::as_i64).unwrap_or_default();
                                if updated_at < reads.since || !within.overlaps(updated_at, updated_at) {
                                    continue;
                                }
                                let slug = text("slug");
                                let source = wiki_source(&reads.project, &reads.name, &slug);
                                wiki.push((rank, WikiHit {
                                    project: Some(reads.project.clone()),
                                    contact: None,
                                    project_name: reads.name.clone(),
                                    title: text("title"),
                                    summary: text("summary"),
                                    version: page.get("version").and_then(Value::as_u64).unwrap_or_default(),
                                    updated_at,
                                    snippet: source.prefix(&one_line(&redact_marked(&text("snippet")))),
                                    source,
                                    slug,
                                    every_word: page.get("every_word").and_then(Value::as_bool).unwrap_or(true),
                                    superseded_by: None,
                                }));
                                rank += 1;
                            }
                        }
                        Err(why) => eprintln!("pill-hub: Memory could not search the wiki of {}: {why}", reads.project),
                    }
                }
            }
            board.sort_by(|a, b| b.at.cmp(&a.at).then(b.seq.cmp(&a.seq)));
            board.truncate(limit as usize);
            // Each project's most relevant first, taken in turn across
            // projects: a newer page that matches less never goes first.
            wiki.sort_by(|(rank_a, a), (rank_b, b)| {
                rank_a.cmp(rank_b).then(b.updated_at.cmp(&a.updated_at)).then(a.project.cmp(&b.project)).then(a.slug.cmp(&b.slug))
            });
            let wiki: Vec<WikiHit> = wiki.into_iter().map(|(_, hit)| hit).take(limit as usize).collect();
            Ok((board, wiki))
        })
        .await
        .map_err(|err| err.to_string())
}

/// The most recent threads and board thread heads a broad question is
/// given besides what its words found, of each.
const RECENT_MOST: usize = 8;
/// The most pages of a board read for one search or one fallback.
const BOARD_PAGES_MOST: usize = 5;
/// The messages of a board read at once by the fallback.
const RECENT_PAGE: u32 = 100;

/// The most recent work `actor` may recall with `filter`, `scope` and
/// `range`, for a broad question that found little live work by its words:
/// the threads whose registration changed most lately (each held as a
/// transcript hit's thread is: `recall_gate`, `recall_passes`, the scope,
/// from when its project's memory came on) and the newest board thread
/// heads of the projects whose board it reads ([`project_reads`]). Never
/// the caller's own thread, nor a line that only asks `question` again;
/// none at all for a contact's conversation or a search held to a contact.
#[allow(clippy::too_many_arguments)]
async fn recent_activity(
    record: &Record,
    actor: &Actor,
    question: &str,
    filter: &RecallFilter,
    scope: &pill_proto::ProjectScope,
    range: &TimeRange,
    most: usize,
) -> Result<(Vec<RegistryHit>, Vec<BoardHit>), String> {
    let (who, asked, scope, within, question) = (actor.clone(), filter.clone(), scope.clone(), *range, question.to_owned());
    record
        .read(move |store| {
            let mut threads: Vec<RegistryHit> = Vec::new();
            let mut board: Vec<BoardHit> = Vec::new();
            if most == 0 || !reads_project_internals(store, &who, &asked)? {
                return Ok((threads, board));
            }
            let own = match &who {
                Actor::Thread { thread } => Some(thread.clone()),
                _ => None,
            };
            // Read well past `most`: many of the newest may be threads the
            // caller does not see (a sealed compartment, a contact's).
            for thread in store.recent_registered_threads((most * 25) as u32)? {
                if threads.len() >= most {
                    break;
                }
                if own.as_ref() == Some(&thread) {
                    continue;
                }
                let gated = (|| -> Result<Option<RegistryHit>, pill_proto::Rejected> {
                    let since = store.recall_gate(&who, &thread)?;
                    if !store.recall_passes(&who, &thread, &asked)? {
                        return Ok(None);
                    }
                    let (project, project_name) = store.project_tag(&thread)?;
                    if !scope.passes(project.as_ref()) {
                        return Ok(None);
                    }
                    let Some(source) = store.attribution(&who, &thread)? else { return Ok(None) };
                    let Some(history) = store.work_history(&who, &thread)? else { return Ok(None) };
                    let Some(newest) = history.history.last().cloned() else { return Ok(None) };
                    // Current until it was last confirmed: a thread confirmed
                    // today is today's work, however long ago it was written.
                    let confirmed = store.registration(&thread).ok().flatten().map(|reg| reg.last_fresh_at()).unwrap_or(0);
                    let fresh = history.current.updated_at.max(history.current.finished_at.unwrap_or(0)).max(confirmed).max(newest.at);
                    if newest.at < since || !within.overlaps(newest.at, fresh) {
                        return Ok(None);
                    }
                    let said = format!("{}: {}", newest.title, newest.short_desc);
                    if echoes(&newest.short_desc, &question) || echoes(&said, &question) {
                        return Ok(None);
                    }
                    Ok(Some(RegistryHit {
                        thread: thread.clone(),
                        project,
                        project_name,
                        snippet: source.prefix(&newest.short_desc),
                        matched: newest,
                        timeline: history.history.clone(),
                        registration: history,
                        source,
                    }))
                })();
                if let Ok(Some(hit)) = gated {
                    threads.push(hit);
                }
            }
            for reads in project_reads(store, &who, &asked, &scope)? {
                let Some(gate) = &reads.gate else { continue };
                // Each board thread once, by its newest message; a thread
                // left out (a channel it may not read, before its memory
                // came on, outside the range) takes no place, and the board
                // is read on, a page at a time, until `most` are taken.
                let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
                let mut accepted = 0usize;
                let mut before: Option<u64> = None;
                'pages: for _ in 0..BOARD_PAGES_MOST {
                    let (posts, next) = match store.board_recent_posts(&reads.project, before, RECENT_PAGE) {
                        Ok(found) => found,
                        Err(why) => {
                            eprintln!("pill-hub: Memory could not read the newest of the board of {}: {why}", reads.project);
                            break;
                        }
                    };
                    for latest in &posts {
                        if accepted >= most {
                            break 'pages;
                        }
                        if !seen.insert(latest.thread_seq()) {
                            continue;
                        }
                        if !gate.allows(&latest.path) || latest.at < reads.since || !within.overlaps(latest.at, latest.at) || echoes(&latest.body, &question) {
                            continue;
                        }
                        // Its root, where the caller may read it and it is
                        // remembered: a root from before the project's memory
                        // came on is never given, only what came after.
                        let root = match latest.root_seq {
                            None => None,
                            Some(seq) => match store.board_post(&reads.project, seq) {
                                Ok(Some(root)) if !root.deleted && gate.allows(&root.path) && root.at >= reads.since => Some(root),
                                _ => None,
                            },
                        };
                        let hit = match root {
                            Some(root) => {
                                let mut hit = board_hit(&reads, &root, "recent");
                                let (root_said, latest_said) = (pill_record::redact::secrets(&root.body), pill_record::redact::secrets(&latest.body));
                                let text = format!("{} → latest #{} @{}: {}", cut(&root_said, BOARD_TEXT_MOST / 2), latest.seq, latest.handle, cut(&latest_said, BOARD_TEXT_MOST / 2));
                                hit.snippet = hit.source.prefix(&text);
                                hit.text = text;
                                hit.at = latest.at;
                                hit
                            }
                            None => board_hit(&reads, latest, "recent"),
                        };
                        board.push(hit);
                        accepted += 1;
                    }
                    match next {
                        Some(next) => before = Some(next),
                        None => break,
                    }
                }
            }
            board.sort_by(|a, b| b.at.cmp(&a.at).then(b.seq.cmp(&a.seq)));
            board.truncate(most);
            Ok((threads, board))
        })
        .await
        .map_err(|err| err.to_string())
}

/// Words that ask what went on lately, by when or by catching up: a broad
/// question holds at least one ([`broad`]).
const STRONG: &[&str] = &[
    "happened", "happen", "happening", "happens", "recent", "recently", "lately", "latest", "yesterday", "today", "todays", "tonight",
    "night", "morning", "afternoon", "evening", "week", "weekend", "month", "monday", "tuesday", "wednesday", "thursday", "friday",
    "saturday", "sunday", "hour", "hours", "minute", "minutes", "day", "days", "earlier", "since", "progress", "news", "recap", "summary",
    "summarize", "overview", "catch", "miss", "missed", "changed", "changes", "decided", "decisions", "status", "update", "updates",
    "updated", "activity", "activities", "coordination", "coordinating", "coordinate",
];

/// Words that say what kind of work is asked about, never about which
/// topic: a broad question may hold them, but they make none broad alone
/// (`how does the board work?` is about the board).
const WEAK: &[&str] = &[
    "discussion", "discussions", "discussed", "discussing", "discuss", "work", "working", "board", "agent", "agents", "thread", "threads",
    "task", "tasks", "chat", "chats", "conversation", "conversations", "talk", "talked", "talking", "team", "everyone", "everybody",
    "people", "folks", "done", "new", "hive", "going", "away", "else", "elsewhere", "state", "things", "active", "project", "projects",
];

/// Time words too common to be looked for ([`COMMON`]) that still ask what
/// went on lately.
const COMMON_CUES: &[&str] = &["today", "latest", "now", "current", "currently"];

/// Words that make a question broad only when they are all it asks:
/// `what's new?`, `anything new?`, `what's going on?`; never with a topic
/// beside them (`new api endpoint`, `where is the board going?`).
const BARE_CUES: &[&str] = &["new", "going"];

/// Whether a question could ask what went on lately at all: one of its
/// words is [`STRONG`] or a bare cue ([`BARE_CUES`]), or it says a time
/// word [`COMMON`] drops ([`COMMON_CUES`]). Cheap, and read first: a
/// question with none is never [`broad`], and no project is read for it.
fn has_cue(question: &str, words: &[String]) -> bool {
    words.iter().any(|word| STRONG.contains(&word.as_str()) || BARE_CUES.contains(&word.as_str()))
        || plain(question).split(' ').any(|word| STRONG.contains(&word) || COMMON_CUES.contains(&word))
}

/// A broad question ([`broad`]): the projects it names, and how many of
/// its words worth looking for are not their names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Broad {
    /// The reachable projects it names whole (`what happened in Pill
    /// today?` names Pill), maybe none.
    named: Vec<ProjectId>,
    /// Its words worth looking for ([`significant`]) that are not the
    /// names of `named` (`what happened in Pill today?`: one, `happened`).
    topic_words: usize,
}

/// Whether a question asks what went on lately, not about a topic, and
/// which of `projects` (each an id and its name) it names whole: none
/// when it is not broad. A project whose name has no word worth looking
/// for (`I`, `A`, `Today`) or only cue words (`New`, `Status`) is never
/// named: its name is the question's cue, not where it asks about.
/// Broad: every word worth looking for
/// ([`significant`]) is one of [`STRONG`] or [`WEAK`], leaving out the
/// names of the projects named; and at least one of its words is
/// [`STRONG`], or it says a time word [`COMMON`] drops ([`COMMON_CUES`]:
/// `what's the latest?`), or all it asks besides is a bare cue
/// ([`BARE_CUES`]: `what's new?`, `what's going on?`). A question with no
/// word worth looking for is broad only by such a cue.
fn broad(question: &str, words: &[String], projects: &[(ProjectId, String)]) -> Option<Broad> {
    let said = plain(question);
    let padded = format!(" {said} ");
    let mut named_ids: Vec<ProjectId> = Vec::new();
    let mut named: Vec<String> = Vec::new();
    for (id, name) in projects {
        let sig = significant(name);
        if sig.is_empty() || sig.iter().all(|word| STRONG.contains(&word.as_str()) || BARE_CUES.contains(&word.as_str())) {
            continue;
        }
        let name = plain(name);
        if name.is_empty() || !padded.contains(&format!(" {name} ")) {
            continue;
        }
        named.extend(name.split(' ').map(str::to_owned));
        if !named_ids.contains(id) {
            named_ids.push(id.clone());
        }
    }
    let rest: Vec<&str> = words.iter().map(String::as_str).filter(|word| !named.iter().any(|n| n == word)).collect();
    if !rest.iter().all(|word| STRONG.contains(word) || WEAK.contains(word)) {
        return None;
    }
    let cued = rest.iter().any(|word| STRONG.contains(word)) || said.split(' ').any(|word| STRONG.contains(&word) || COMMON_CUES.contains(&word));
    // `going` catches up only as `going on`: `where is it going?` does not.
    let bare = !rest.is_empty() && rest.iter().all(|word| BARE_CUES.contains(word)) && (!rest.contains(&"going") || padded.contains(" going on "));
    (cued || bare).then_some(Broad { named: named_ids, topic_words: rest.len() })
}

/// `scope` held to `named` for a broad question that names projects
/// (`what happened in Pill today?`): only those of them it already lets
/// in, so it is never widened; as it was when it lets in none of them.
fn narrowed(scope: &pill_proto::ProjectScope, named: &[ProjectId]) -> pill_proto::ProjectScope {
    let projects: std::collections::BTreeSet<ProjectId> = named.iter().filter(|id| scope.passes(Some(id))).cloned().collect();
    if projects.is_empty() {
        return scope.clone();
    }
    pill_proto::ProjectScope { only: Some(pill_proto::ProjectSet { projects, projectless: false }), except: scope.except.clone() }
}

/// Something said in a live thread that Memory found, with whose it is.
#[derive(Clone, Debug, Serialize)]
pub struct TranscriptHit {
    #[serde(flatten)]
    pub hit: SaidHit,
    /// Who said it, in words: `You`, a contact's name, `Your assistant`,
    /// `Agent`, `Another thread`.
    pub who: String,
    pub source: Attribution,
    pub project: Option<ProjectId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
}

/// Whether `actor` reads imported past sessions with this filter. The
/// member does, as the filter allows; a thread does when it reads memory
/// at all and is not a contact's conversation (its own work, a project's,
/// the owner's assistant). Nobody else does.
async fn past_open(record: &Record, actor: &Actor, filter: &RecallFilter) -> Result<bool, String> {
    if !sessions_pass(filter) {
        return Ok(false);
    }
    match actor {
        Actor::Member { .. } => Ok(true),
        Actor::Thread { thread } => {
            let (who, asked, id) = (actor.clone(), filter.clone(), thread.clone());
            let (held, contacts) = record
                .read(move |store| {
                    let held = store.recall_held(&who, &asked);
                    // A contact's conversation is told by what kind of
                    // work it is (as `attribution` tells it), not only by
                    // its assistant tag: a thread that came in on a line
                    // with no tag is a contact's too. The owner's own
                    // conversation with the assistant is his work. A thread
                    // the record no longer has reads nothing.
                    let contacts = match store.find::<pill_proto::Thread>(id.as_str())? {
                        Some(row) => {
                            row.session_context() == SessionContext::MessageAssistant
                                && !row.assistant.as_ref().is_some_and(|tag| tag.contact_tier == pill_proto::Tier::Owner)
                        }
                        None => true,
                    };
                    Ok((held, contacts))
                })
                .await
                .map_err(|err| err.to_string())?;
            Ok(!contacts && held.is_ok_and(|held| sessions_pass(&held)))
        }
        _ => Ok(false),
    }
}

/// One past session as its gate is asked of it: its projects (that of the
/// thread that went on from it, else its folder's, and its folder's too),
/// that thread, and when it last changed.
type SessionAsk = (Vec<Option<ProjectId>>, Option<ThreadId>, Millis);

/// Each past session's gate for a caller: whether it may see the session at
/// all, and whether it may see the thread that went on from it
/// (`recall_gate`). Every one of its projects must pass: a session of a
/// sealed folder never leaves its compartment by the thread it went on in.
///
/// - Its project's memory, for every caller, as a live thread's is held
///   (`recall_gate`): a project whose memory is off is neither searched
///   nor read, and nothing of it from before its memory came on.
/// - For a thread, the same compartment rule as a live thread's
///   (`pill_proto::sees_thread`), by the caller's whole reach (itself, its
///   parents, its root): a sealed thread sees only its own compartment's
///   sessions, a helper outside projects is held to its sealed root, and a
///   thread that straddles sees none. A thread the record no longer has
///   sees none.
async fn session_gates(record: &Record, actor: &Actor, sessions: &[SessionAsk]) -> Result<Vec<(bool, bool)>, String> {
    let (who, sessions) = (actor.clone(), sessions.to_vec());
    record
        .read(move |store| {
            // None: not a thread, held by memory alone. Some(None): a
            // thread the record no longer has.
            let mine: Option<Option<pill_proto::Reaching>> = match &who {
                Actor::Thread { thread } => Some(match store.find::<pill_proto::Thread>(thread.as_str())? {
                    Some(row) => Some(crate::reach::reaching(store, &row)?),
                    None => None,
                }),
                _ => None,
            };
            let mut gates = Vec::with_capacity(sessions.len());
            for (projects, went_on, changed) in &sessions {
                let mut sees = true;
                for project in projects {
                    let remembered = match project {
                        None => true,
                        Some(project) => match store.find::<pill_proto::Project>(project.as_str())? {
                            Some(row) => row.settings.memory.remembered_from().is_some_and(|since| *changed >= since),
                            None => true,
                        },
                    };
                    let reached = match &mine {
                        None => true,
                        Some(None) => false,
                        Some(Some(mine)) => pill_proto::sees_thread(mine, &crate::reach::of_work(store, project.as_ref())?),
                    };
                    sees = sees && remembered && reached;
                }
                let sees_thread = sees && went_on.as_ref().is_some_and(|t| store.recall_gate(&who, t).is_ok());
                gates.push((sees, sees_thread));
            }
            Ok(gates)
        })
        .await
        .map_err(|err| err.to_string())
}

/// A past session's entry with its secrets redacted, as a search's hits are
/// ([`redact_raw_hits`]): everything said, thought and done, and whatever
/// else its line held. Ids, times and files stay as they were.
fn redact_entry(entry: &mut PastEntry) {
    fn deep(value: &mut Value) {
        match value {
            Value::String(text) => redact_text(text),
            Value::Array(items) => items.iter_mut().for_each(deep),
            Value::Object(fields) => fields.values_mut().for_each(deep),
            _ => {}
        }
    }
    for text in [&mut entry.text, &mut entry.thinking, &mut entry.action, &mut entry.input, &mut entry.output, &mut entry.note].into_iter().flatten() {
        redact_text(text);
    }
    entry.rest.values_mut().for_each(deep);
}

/// `text` with its secrets redacted, in place.
fn redact_text(text: &mut String) {
    if let std::borrow::Cow::Owned(safe) = pill_record::redact::secrets(text) {
        *text = safe;
    }
}

/// Reads a page of an imported past session for a caller who may: the
/// same gate as finding it ([`past_open`]), and its project (the thread
/// that went on from it, else its folder's) within the caller's scope.
async fn read_session(
    record: &Record,
    with: &ReadWith<'_>,
    actor: &Actor,
    session: &SessionRef,
    filter: &RecallFilter,
    from: u64,
    limit: Option<u32>,
) -> Result<Value, String> {
    let Some(past) = with.past else { return Err("this hub reads no past sessions here".into()) };
    if !past_open(record, actor, filter).await? {
        return Err("past sessions are not this caller's to read: a contact's conversation reads only its own contact's".into());
    }
    let row = {
        let (past, node, source, id) = (past.clone(), session.node.clone(), session.source.clone(), session.id.clone());
        tokio::task::spawn_blocking(move || past.row(&node, &source, &id)).await.map_err(|err| err.to_string())?
    };
    let Some(mut held) = row.filter(|held| !held.row.removed) else {
        return Err(format!("no past session {} is kept from {} on {}", session.id, session.source, session.node));
    };
    let (who, asked) = (actor.clone(), filter.clone());
    let scope = record.read(move |store| Ok(store.recall_scope(&who, &asked))).await.map_err(|err| err.to_string())?.map_err(|why| why.to_string())?;
    try_enrich_sessions(record, std::slice::from_mut(&mut held)).await?;
    let tags = session_tags(record, std::slice::from_ref(&held)).await?;
    // A thread never takes a session it could not place as one outside
    // every project.
    let (project, project_name) = match tags.into_iter().next().flatten() {
        Some(tag) => tag,
        None if scope.everything() && !matches!(actor, Actor::Thread { .. }) => (None, None),
        None => return Err("that past session's project could not be told, so it is not read".into()),
    };
    // Named by the caller: only the projects it names keep it out, never
    // a project's soft defaults (as a thread named is read).
    let named = filter.project.is_some() || !filter.exclude_projects.is_empty();
    if named && !scope.passes(project.as_ref()) {
        return Err("that past session is outside the projects asked for".into());
    }
    let folder = folder_projects(record, std::slice::from_ref(&held)).await?.pop().flatten();
    let gates = session_gates(record, actor, &[(vec![project.clone(), folder], held.thread.as_ref().map(|t| t.thread.clone()), held.row.changed)]).await?;
    match gates.first() {
        Some((true, sees_thread)) => {
            if !sees_thread {
                held.thread = None;
            }
        }
        _ => return Err("that past session is not this caller's to read: its project's memory is off or began after it, or it is in a sealed compartment this thread does not reach".into()),
    }
    let limit = Some(limit.unwrap_or(pill_proto::reads::RECALL_READ_DEFAULT).clamp(1, 500));
    let machines = with.machines(record, actor).await?;
    // One kept on a machine the caller may not read on is given only as far
    // as the hub holds it.
    let outbox = with.outbox.filter(|_| machines.allow(&session.node).is_ok());
    let mut page = match outbox {
        Some(outbox) => past.read(outbox, &session.node, &session.source, &session.id, from, limit).await?,
        None => {
            let (past, node, source, id) = (past.clone(), session.node.clone(), session.source.clone(), session.id.clone());
            tokio::task::spawn_blocking(move || past.kept_page(&node, &source, &id, from, limit))
                .await
                .map_err(|err| err.to_string())?
                .ok_or("the hub does not hold this past session whole yet, and its node cannot be asked from here")?
        }
    };
    let (from, next) = (page.from, page.next);
    // Up to 500 entries, each as long as it was said: off the async worker.
    let entries = tokio::task::spawn_blocking(move || {
        page.entries.iter_mut().for_each(redact_entry);
        page.entries
    })
    .await
    .map_err(|err| err.to_string())?;
    let source = session_source(&held);
    let mut out = json!({
        "session": {
            "node": session.node,
            "source": session.source,
            "id": session.id,
            "title": held.row.title,
            "changed": held.row.changed,
            "project": project,
            "project_name": project_name,
            "attribution": source,
            "thread": held.thread,
        },
        "from": from,
        "next": next,
        "entries": entries,
        "label": source.label,
    });
    // Its title, and what the thread that went on from it says it did.
    redact_text_fields(&mut out["session"]);
    Ok(out)
}

/// Past sessions are direct work, never a contact's: a search held to
/// contacts or to the assistant has none.
fn sessions_pass(filter: &RecallFilter) -> bool {
    filter.contact.is_none() && filter.line.is_none() && filter.context != Some(ContextFilter::MessageAssistant)
}

fn session_source(held: &Held) -> Attribution {
    Attribution { context: SessionContext::Direct, contact: None, project: None, label: format!("[Past session ({})]", held.source) }
}

/// A past session's project, by the thread that went on from it, else by
/// the folder it is in (`SessionSource::project`): `Some` of none for one
/// outside every project (a folder outside any, or a thread outside any).
/// A thread that went on from it and is gone since leaves it its folder's
/// project, never none: a session of a sealed folder stays sealed. `None`
/// is kept for a session that cannot be placed at all, which no thread
/// ever reads.
type SessionTag = Option<(Option<pill_proto::ProjectId>, Option<String>)>;

/// Each past session's tag ([`SessionTag`]). A record that cannot be read
/// is an error, never every session outside projects.
async fn session_tags(record: &Record, found: &[Held]) -> Result<Vec<SessionTag>, String> {
    let threads: Vec<(Option<ThreadId>, NodeId, String)> =
        found.iter().map(|held| (held.thread.as_ref().map(|t| t.thread.clone()), held.node.clone(), held.source.clone())).collect();
    record
        .read(move |store| {
            let refused = |why| pill_record::StoreError::Refused(Box::new(why));
            let mut tags = Vec::with_capacity(threads.len());
            for (thread, node, source) in &threads {
                tags.push(match thread {
                    // Its thread is gone: its folder's project.
                    Some(thread) if store.find::<pill_proto::Thread>(thread.as_str())?.is_none() => Some(store.source_project_tag(node, source).map_err(refused)?),
                    Some(thread) => Some(store.project_tag(thread).map_err(refused)?),
                    // No thread went on from it: its folder's project.
                    None => Some(store.source_project_tag(node, source).map_err(refused)?),
                });
            }
            Ok(tags)
        })
        .await
        .map_err(|err| err.to_string())
}

/// Each past session's folder's project (`SessionSource::project`): none for
/// a folder outside every project.
async fn folder_projects(record: &Record, found: &[Held]) -> Result<Vec<Option<ProjectId>>, String> {
    let folders: Vec<(NodeId, String)> = found.iter().map(|held| (held.node.clone(), held.source.clone())).collect();
    record
        .read(move |store| {
            let refused = |why| pill_record::StoreError::Refused(Box::new(why));
            folders.iter().map(|(node, source)| Ok(store.source_project_tag(node, source).map_err(refused)?.0)).collect()
        })
        .await
        .map_err(|err| err.to_string())
}

/// The most past sessions a search of memory reads to fill its limit when
/// some are left out by project.
const PAST_SESSIONS_READ_MOST: u32 = 2_000;
/// The most past sessions sifted at once ([`Sifting`]).
const SIFT_MOST: usize = 400;
/// How many times as many are sifted at once after each batch: each batch
/// reads the record a few times however small it is, so a small limit whose
/// matches are nearly all another project's takes a handful of them, never
/// over a hundred.
const SIFT_GROWS: usize = 4;

/// Memory's search: live transcripts, the registry, what assistant
/// sessions stored, and imported past sessions for whoever may read them
/// ([`past_open`]). Every hit says whose it is.
pub async fn search(record: &Record, with: &ReadWith<'_>, actor: &Actor, words: &str, filter: &RecallFilter, limit: u32) -> Result<Found, String> {
    search_in(record, with, actor, words, filter, &TimeRange::ALWAYS, limit).await
}

/// [`search`], held to what went on in `range` (`TimeRange::overlaps`):
/// each kind by its own times, before its limit is taken, so a range never
/// leaves fewer hits than there are in it.
pub async fn search_in(record: &Record, with: &ReadWith<'_>, actor: &Actor, words: &str, filter: &RecallFilter, range: &TimeRange, limit: u32) -> Result<Found, String> {
    let prep = curated_prep(record, actor, filter, with.way.is_some()).await;
    let mut found = search_in_with(record, with, actor, words, filter, range, limit, &prep).await?;
    mark_chain_heads(record, &prep.reach, &mut found).await;
    Ok(found)
}

/// The wiki pages, answered asks and outcomes a search found that a newer
/// document supersedes, each marked with the newest document along its
/// chain the caller reaches (`A -> B -> C`: `C`), as Memory's answer marks
/// them: every hop read under `reach`, and an ask only where its thread sees
/// it ([`ask_sight`]), so none names a document the caller could not find,
/// nor one it no longer could ([`mark_replaced`]). Where they cannot be
/// read, the hits are left as they were (and it is said in the hub's log).
async fn mark_chain_heads(record: &Record, reach: &CuratedReach, found: &mut Found) {
    if found.wiki.is_empty() && found.asks.is_empty() && found.outcomes.is_empty() {
        return;
    }
    let reach = reach.clone();
    let doc_ids: Vec<String> = found.asks.iter().map(|h| format!("ask:{}", h.id)).chain(found.outcomes.iter().map(|h| format!("outcome:{}", h.id))).collect();
    let pages: Vec<(ProjectId, String)> = found.wiki.iter().filter_map(|h| Some((h.project.clone()?, h.slug.clone()))).collect();
    let superseded = match record.read(move |store| ask_sight::superseded_for(store, &reach, &doc_ids, &pages)).await {
        Ok(read) => superseded_keys(read),
        Err(why) => {
            eprintln!("pill-hub: Memory could not read what is superseded: {why}");
            return;
        }
    };
    mark_replaced(&superseded, &mut found.asks, &mut found.outcomes);
    for hit in &mut found.wiki {
        let Some(project) = &hit.project else { continue };
        if let Some(by) = superseded.get(&format!("wiki:{}:{}", project, hit.slug)) {
            hit.mark_superseded(by);
        }
    }
}

/// [`search_in`] with what of the curated tier the caller reads worked out
/// already ([`curated_prep`]): one `recall.ask` reads it once for all its
/// searches.
#[allow(clippy::too_many_arguments)]
async fn search_in_with(record: &Record, with: &ReadWith<'_>, actor: &Actor, words: &str, filter: &RecallFilter, range: &TimeRange, limit: u32, prep: &CuratedPrep) -> Result<Found, String> {
    let who = actor.clone();
    let words_owned = words.to_string();
    let held = filter.clone();
    let within = *range;
    let now = with.now;
    let reach = prep.reach.clone();
    let (threads, memories, scope, ruled, curated, outward) = record
        .read_search("recall_search", move |store| {
            let threads = store.registry_search_in(&who, &words_owned, &held, &within, limit);
            let memories = store.assistant_memory_search_in(&who, &words_owned, &held, &within, limit);
            let scope = store.recall_scope(&who, &held);
            // Rules and roles that cannot be read are left out (and said
            // in the hub's log), never the search.
            let ruled = match &scope {
                Ok(scope) => rule_hits(store, &who, &words_owned, &held, scope, &within, now, limit).unwrap_or_else(|why| {
                    eprintln!("pill-hub: Memory could not search the standing rules and roles: {why}");
                    (Vec::new(), Vec::new())
                }),
                Err(_) => (Vec::new(), Vec::new()),
            };
            // The curated tier: what the caller may be given is held in
            // SQL, before anything is read whole.
            let curated = if scope.is_ok() { curated_asks_outcomes(store, &reach, &words_owned, &within, limit) } else { (Vec::new(), Vec::new()) };
            // Outward actions, as the record holds them now: no index lags.
            let outward = match &scope {
                Ok(scope) => outward_hits(store, &who, &words_owned, &held, scope, &within, limit as usize, OutwardMatch::Words).unwrap_or_else(|why| {
                    eprintln!("pill-hub: Memory could not search the outward actions: {why}");
                    Vec::new()
                }),
                Err(_) => Vec::new(),
            };
            Ok((threads, memories, scope, ruled, curated, outward))
        })
        .await
        .map_err(|err| err.to_string())?;
    let (rules, roles) = ruled;
    let (asks, outcomes) = curated;
    let threads = threads.map_err(|why| why.to_string())?;
    let memories = memories.map_err(|why| why.to_string())?;
    let scope = scope.map_err(|why| why.to_string())?;
    // Live transcripts and past sessions are apart: both are looked
    // through at once.
    let live = async {
        match (with.transcripts, said::match_all(words)) {
            (Some(store), Some(query)) => transcript_hits(record, store, actor, &query, filter, &scope, range, limit as usize).await,
            _ => Ok(Vec::new()),
        }
    };
    let pages = async {
        match with.way {
            Some(way) => page_hits(&way.pages, &prep.metas, words, range, limit).await,
            None => Vec::new(),
        }
    };
    let (transcripts, sessions, project, pages) = tokio::join!(
        live,
        past_sessions(record, with, actor, words, filter, &scope, range, limit),
        project_hits(record, actor, words, filter, &scope, range, with.now, limit),
        pages
    );
    let mut transcripts = transcripts?;
    let sessions = sessions?;
    let (board, wiki) = project?;
    // The same words stored by the assistant and said in its conversation
    // are one thing found: the stored one, with its contact, stays.
    transcripts.retain(|hit| !memories.iter().any(|memory| same_said(memory, hit)));
    Ok(Found { threads, memories, sessions, transcripts, board, wiki, rules, roles, asks, outcomes, pages, outward })
}

/// Imported past sessions with `words` for whoever may read them
/// ([`past_open`]), each placed in its project and held to `scope`, at most
/// `limit`, most relevant first. The words are searched once
/// (`Past::scored`); of what is found, the most relevant and the newest
/// few (`past::recent_share`) of those that pass, as `Past::find` picks
/// them, so a scope never costs the newest their places. Only those taken
/// are read whole, with their snippets (`Past::hydrate`).
#[allow(clippy::too_many_arguments)]
async fn past_sessions(
    record: &Record,
    with: &ReadWith<'_>,
    actor: &Actor,
    words: &str,
    filter: &RecallFilter,
    scope: &pill_proto::ProjectScope,
    range: &TimeRange,
    limit: u32,
) -> Result<Vec<Value>, String> {
    let mut sessions: Vec<Value> = Vec::new();
    let Some(past) = with.past else { return Ok(sessions) };
    let limit = limit as usize;
    if limit == 0 || !past_open(record, actor, filter).await? {
        return Ok(sessions);
    }
    // A thread's search places every session or fails: one it could
    // not place is never taken as one outside every project.
    let lenient = scope.everything() && !matches!(actor, Actor::Thread { .. });
    let hits = {
        let (past, words, range) = (past.clone(), words.to_string(), *range);
        tokio::task::spawn_blocking(move || {
            if words.split_whitespace().next().is_none() {
                past.newest_in(PAST_SESSIONS_READ_MOST as usize, &range)
            } else {
                past.scored_in(&words, None, None, &range)
            }
        })
        .await
        .map_err(|err| err.to_string())??
    };
    let mut relevant = hits.clone();
    relevant.sort_by(crate::past::by_relevance);
    let mut sifting = Sifting { record, actor, scope, lenient, past, verdicts: HashMap::new(), read: 0, chunk: (limit * 4).clamp(16, SIFT_MOST) };
    let mut taken: Vec<i64> = Vec::new();
    if hits.len() <= limit {
        taken = sifting.take(&relevant, limit, &taken).await?;
    } else {
        let recent = crate::past::recent_share(limit);
        taken = sifting.take(&relevant, limit - recent, &taken).await?;
        let mut newest = hits;
        newest.sort_by(crate::past::by_newest);
        let more = sifting.take(&newest, recent, &taken).await?;
        taken.extend(more);
        // Too few newer ones pass: the next most relevant take their places.
        if taken.len() < limit {
            let more = sifting.take(&relevant, limit - taken.len(), &taken).await?;
            taken.extend(more);
        }
    }
    let picked: Vec<(i64, f64)> = relevant.iter().filter(|hit| taken.contains(&hit.n)).map(|hit| (hit.n, hit.relevance)).collect();
    let found = {
        let (past, words) = (past.clone(), words.to_string());
        tokio::task::spawn_blocking(move || past.hydrate(&picked, &words)).await.map_err(|err| err.to_string())??
    };
    let mut verdicts = sifting.verdicts;
    for (n, mut held) in found {
        let Some(Some(passed)) = verdicts.remove(&n) else { continue };
        held.thread = passed.thread;
        let source = session_source(&held);
        held.snippet = held.snippet.map(|s| source.prefix(&s));
        let mut value = serde_json::to_value(&held).unwrap_or(Value::Null);
        if let Value::Object(map) = &mut value {
            map.insert("attribution".into(), serde_json::to_value(&source).unwrap_or(Value::Null));
            map.insert("project".into(), json!(passed.project));
            map.insert("project_name".into(), json!(passed.project_name));
            // How to open it: `recall.read` with this.
            map.insert("session".into(), json!({ "node": held.node, "source": held.source, "id": held.row.id }));
        }
        sessions.push(value);
    }
    Ok(sessions)
}

/// A past session that passed: its project, and the thread that went on
/// from it where the caller may see that too.
struct Passed {
    project: Option<ProjectId>,
    project_name: Option<String>,
    thread: Option<SessionThread>,
}

/// Holds a search's past sessions to who may read them and to a scope, a
/// batch at a time and each once, never more than
/// [`PAST_SESSIONS_READ_MOST`] in all.
struct Sifting<'a> {
    record: &'a Record,
    actor: &'a Actor,
    scope: &'a pill_proto::ProjectScope,
    /// A session that cannot be placed passes (the member asked for
    /// everything).
    lenient: bool,
    past: &'a Arc<crate::past::Past>,
    /// Each session sifted, by number: whether it passed (none: it did
    /// not, or is gone since).
    verdicts: HashMap<i64, Option<Passed>>,
    /// How many were sifted.
    read: usize,
    /// How many are sifted at once next: more each time
    /// ([`SIFT_GROWS`]), up to [`SIFT_MOST`].
    chunk: usize,
}

impl Sifting<'_> {
    /// Up to `want` of `order` that pass, in its order, leaving out
    /// `taken`. Stops at the end of `order` or when as many as may be
    /// were sifted.
    async fn take(&mut self, order: &[crate::past::Scored], want: usize, taken: &[i64]) -> Result<Vec<i64>, String> {
        let mut out: Vec<i64> = Vec::new();
        for (at, hit) in order.iter().enumerate() {
            if out.len() >= want {
                break;
            }
            if taken.contains(&hit.n) {
                continue;
            }
            if !self.verdicts.contains_key(&hit.n) {
                let room = (PAST_SESSIONS_READ_MOST as usize).saturating_sub(self.read).min(self.chunk);
                if room == 0 {
                    break;
                }
                let batch: Vec<crate::past::Scored> =
                    order[at..].iter().filter(|h| !taken.contains(&h.n) && !self.verdicts.contains_key(&h.n)).take(room).copied().collect();
                self.read += batch.len();
                self.sift(batch).await?;
                self.chunk = (self.chunk * SIFT_GROWS).min(SIFT_MOST);
            }
            if matches!(self.verdicts.get(&hit.n), Some(Some(_))) {
                out.push(hit.n);
            }
        }
        Ok(out)
    }

    /// Whether each of `batch` passes: placed in its project (by the
    /// thread that went on from it, else its folder), in the scope, and
    /// readable by the caller ([`session_gates`]: no project whose memory
    /// is off or from before it came on, no sealed compartment a thread
    /// is not wholly in).
    async fn sift(&mut self, batch: Vec<crate::past::Scored>) -> Result<(), String> {
        let probes = {
            let (past, batch) = (self.past.clone(), batch.clone());
            tokio::task::spawn_blocking(move || past.probes(&batch)).await.map_err(|err| err.to_string())??
        };
        for hit in &batch {
            self.verdicts.insert(hit.n, None);
        }
        let (scored, mut found): (Vec<crate::past::Scored>, Vec<Held>) = probes.into_iter().unzip();
        let tags = if self.lenient {
            enrich_sessions(self.record, &mut found).await;
            session_tags(self.record, &found).await.unwrap_or_else(|_| vec![None; found.len()])
        } else {
            try_enrich_sessions(self.record, &mut found).await?;
            session_tags(self.record, &found).await?
        };
        let folders = folder_projects(self.record, &found).await?;
        let asked: Vec<SessionAsk> = found
            .iter()
            .zip(&tags)
            .zip(folders)
            .map(|((held, tag), folder)| {
                (vec![tag.as_ref().and_then(|(project, _)| project.clone()), folder], held.thread.as_ref().map(|t| t.thread.clone()), held.row.changed)
            })
            .collect();
        let gates = session_gates(self.record, self.actor, &asked).await?;
        for (((hit, held), tag), (sees, sees_thread)) in scored.iter().zip(found).zip(tags).zip(gates) {
            // A past session is its thread's project's, else its folder's;
            // one that could not be placed is left out, unless the member
            // asked for everything.
            let placed = match tag {
                Some(tag) => Some(tag),
                None if self.lenient => Some((None, None)),
                None => None,
            };
            let passed = placed.filter(|(project, _)| sees && self.scope.passes(project.as_ref())).map(|(project, project_name)| Passed {
                project,
                project_name,
                thread: if sees_thread { held.thread } else { None },
            });
            self.verdicts.insert(hit.n, passed);
        }
        Ok(())
    }
}

/// The most transcript hits read before those the caller may not recall
/// are left out, at the widest.
const TRANSCRIPT_READ_MOST: usize = 2_000;

/// What a thread's gate says of it for this caller: from when it is
/// remembered, whose it is, its project, and who its speakers are.
struct Gated {
    since: Millis,
    source: Attribution,
    project: Option<ProjectId>,
    project_name: Option<String>,
}

/// Live transcript hits for `query`, held to the threads `actor` may
/// recall with `filter` (the record's own gate, filter and scope: sealed
/// compartments, memory switched off, a contact's conversation held to its
/// own contact) and to what was said since each one's memory came on. The
/// most relevant and the newest, half each where there are more than
/// `limit`, newest first.
#[allow(clippy::too_many_arguments)]
async fn transcript_hits(
    record: &Record,
    store: &Transcripts,
    actor: &Actor,
    query: &str,
    filter: &RecallFilter,
    scope: &pill_proto::ProjectScope,
    range: &TimeRange,
    limit: usize,
) -> Result<Vec<TranscriptHit>, String> {
    let limit = limit.max(1);
    let mut window = (limit * 3).max(30);
    let mut gates: HashMap<ThreadId, Option<Gated>> = HashMap::new();
    let mut speakers: HashMap<String, String> = HashMap::new();
    // To a thread, the other threads it may not see that spoke
    // (`thread:<id>`): said only as `thread` (#8450).
    let mut unnamed: HashSet<String> = HashSet::new();
    let kept = loop {
        let found = {
            let (store, query, range) = (store.clone(), query.to_owned(), *range);
            tokio::task::spawn_blocking(move || store.search_in(&query, window, window, &range)).await.map_err(|err| err.to_string())??
        };
        // Each thread and speaker not yet gated, read in one go.
        let mut new_threads: Vec<ThreadId> = found.iter().map(|hit| hit.thread.clone()).filter(|t| !gates.contains_key(t)).collect();
        new_threads.sort();
        new_threads.dedup();
        let mut new_speakers: Vec<String> = found.iter().map(|hit| hit.speaker.clone()).filter(|s| !speakers.contains_key(s)).collect();
        new_speakers.sort();
        new_speakers.dedup();
        if !new_threads.is_empty() || !new_speakers.is_empty() {
            let (who, asked, scope) = (actor.clone(), filter.clone(), scope.clone());
            let (gated, named, hidden) = record
                .read(move |store| {
                    // Which threads that spoke the caller may not see: one
                    // across a sealed compartment, one the assistant holds
                    // from it, removed or not, and an id that names none.
                    let mut hidden = Vec::new();
                    if matches!(who, Actor::Thread { .. }) {
                        let spoke: Vec<(&String, Option<ThreadId>)> =
                            new_speakers.iter().filter_map(|speaker| speaker.strip_prefix("thread:").map(|id| (speaker, ThreadId::parse(id).ok()))).collect();
                        let ids: Vec<ThreadId> = spoke.iter().filter_map(|(_, id)| id.clone()).collect();
                        let seen = if ids.is_empty() {
                            HashSet::new()
                        } else {
                            store.sees_thread_ids(&who, &ids).map_err(|why| pill_record::StoreError::Refused(Box::new(why)))?
                        };
                        hidden = spoke.into_iter().filter(|(_, id)| id.as_ref().is_none_or(|id| !seen.contains(id))).map(|(speaker, _)| speaker.clone()).collect();
                    }
                    let mut gated = Vec::with_capacity(new_threads.len());
                    for thread in new_threads {
                        let gate = (|| -> Result<Option<Gated>, pill_proto::Rejected> {
                            let since = store.recall_gate(&who, &thread)?;
                            if !store.recall_passes(&who, &thread, &asked)? {
                                return Ok(None);
                            }
                            let (project, project_name) = store.project_tag(&thread)?;
                            if !scope.passes(project.as_ref()) {
                                return Ok(None);
                            }
                            let Some(source) = store.attribution(&who, &thread)? else { return Ok(None) };
                            Ok(Some(Gated { since, source, project, project_name }))
                        })();
                        gated.push((thread, gate.ok().flatten()));
                    }
                    let mut named = Vec::new();
                    for speaker in new_speakers {
                        let name = match speaker.split_once(':') {
                            Some(("member", id)) => match store.find::<pill_proto::Member>(id)? {
                                Some(member) if member.role == pill_proto::MemberRole::Owner => "You".to_owned(),
                                Some(member) => member.name,
                                None => "A member".to_owned(),
                            },
                            Some(("contact", id)) => store.find::<pill_proto::Contact>(id)?.map(|c| c.name_for(&who)).unwrap_or_else(|| "A contact".to_owned()),
                            Some(("thread", _)) => "Another thread".to_owned(),
                            // What the hub or the record wrote.
                            None if speaker == "system" => "System".to_owned(),
                            _ => String::new(),
                        };
                        named.push((speaker, name));
                    }
                    Ok((gated, named, hidden))
                })
                .await
                .map_err(|err| err.to_string())?;
            gates.extend(gated);
            speakers.extend(named);
            unnamed.extend(hidden);
        }
        let kept: Vec<TranscriptHit> = found
            .iter()
            .filter_map(|hit| {
                let gate = gates.get(&hit.thread)?.as_ref()?;
                // Nothing said before its project's memory came on, nor
                // outside the range asked for.
                if hit.first_at < gate.since || !range.overlaps(hit.first_at, hit.at) {
                    return None;
                }
                let who = match speakers.get(&hit.speaker).filter(|name| !name.is_empty()) {
                    Some(name) => name.clone(),
                    None if gate.source.context == SessionContext::MessageAssistant => "Your assistant".to_owned(),
                    None => "Agent".to_owned(),
                };
                let mut hit = hit.clone();
                if unnamed.contains(&hit.speaker) {
                    hit.speaker = "thread".to_owned();
                }
                hit.snippet = gate.source.prefix(&hit.snippet);
                Some(TranscriptHit { hit, who, source: gate.source.clone(), project: gate.project.clone(), project_name: gate.project_name.clone() })
            })
            .collect();
        if kept.len() >= limit || found.len() < window || window >= TRANSCRIPT_READ_MOST {
            break kept;
        }
        window = (window * 4).min(TRANSCRIPT_READ_MOST);
    };
    Ok(pick(kept, limit))
}

/// The other threads a transcript entry names by id: who sent a message,
/// the peer of a question or an answer between threads, a helper, which
/// thread holds the desktop (and whose hold it is), and whose desktop
/// action it is.
fn threads_named(entry: &pill_proto::transcript::EntryBody) -> Vec<&ThreadId> {
    use pill_proto::cua::CuaLeaseState;
    use pill_proto::transcript::{EntryBody, MessageFrom};
    match entry {
        EntryBody::Message { from: MessageFrom::Thread { thread }, .. } | EntryBody::Helper { thread, .. } => vec![thread],
        EntryBody::PeerAsk { peer_thread, .. } | EntryBody::PeerAnswer { peer_thread, .. } => vec![peer_thread],
        EntryBody::CuaLease { lease } => match &lease.state {
            CuaLeaseState::Queued { holder_thread_id, .. } => vec![&lease.thread_id, holder_thread_id],
            _ => vec![&lease.thread_id],
        },
        EntryBody::CuaAction { action } => vec![&action.thread_id],
        _ => Vec::new(),
    }
}

/// A transcript piece as written for a thread (`recall.read`): each other
/// thread it names ([`threads_named`]) that the caller may not see
/// (`seen`) is left out, so a held or sealed thread's id is never told. A
/// message from one reads as from `{"kind": "thread"}`; a question or an
/// answer from one names no peer nor its role, and calls it `Another
/// thread`.
fn unname_threads(piece: &mut Value, entry: &pill_proto::transcript::EntryBody, seen: &HashSet<ThreadId>) {
    use pill_proto::cua::CuaLeaseState;
    use pill_proto::transcript::{EntryBody, MessageFrom};
    let Some(Value::Object(said)) = piece.get_mut("entry") else { return };
    match entry {
        EntryBody::Message { from: MessageFrom::Thread { thread }, .. } if !seen.contains(thread) => {
            if let Some(Value::Object(from)) = said.get_mut("from") {
                from.remove("thread");
            }
        }
        EntryBody::Helper { thread, .. } if !seen.contains(thread) => {
            said.remove("thread");
        }
        EntryBody::PeerAsk { peer_thread, .. } | EntryBody::PeerAnswer { peer_thread, .. } if !seen.contains(peer_thread) => {
            said.remove("peer_thread");
            // Its label is the held thread's title, else its role: as its
            // role, neither is told.
            said.remove("peer_role");
            said.insert("peer_label".into(), json!("Another thread"));
        }
        EntryBody::CuaAction { action } if !seen.contains(&action.thread_id) => {
            if let Some(Value::Object(told)) = said.get_mut("action") {
                told.remove("thread_id");
            }
        }
        EntryBody::CuaLease { lease } => {
            let Some(Value::Object(told)) = said.get_mut("lease") else { return };
            if !seen.contains(&lease.thread_id) {
                told.remove("thread_id");
            }
            if let CuaLeaseState::Queued { holder_thread_id, .. } = &lease.state {
                if !seen.contains(holder_thread_id) {
                    told.remove("holder_thread_id");
                }
            }
        }
        _ => {}
    }
}

/// At most `limit` hits: the newest half and the most relevant of the
/// rest, newest first. A brand-new correction is always among them.
fn pick(mut hits: Vec<TranscriptHit>, limit: usize) -> Vec<TranscriptHit> {
    if hits.len() <= limit {
        return hits;
    }
    // Newest first already.
    let newest = limit.div_ceil(2);
    let mut rest = hits.split_off(newest);
    rest.sort_by(|a, b| match (a.hit.relevance, b.hit.relevance) {
        (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => b.hit.at.cmp(&a.hit.at),
    });
    hits.extend(rest.into_iter().take(limit - newest));
    hits.sort_by(|a, b| b.hit.at.cmp(&a.hit.at).then(b.hit.seq.cmp(&a.hit.seq)));
    hits
}

/// Text as it is compared: lower case, words only.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a transcript hit is what an assistant memory stored: the same
/// conversation, about the same time, the same words.
fn same_said(memory: &MemoryHit, hit: &TranscriptHit) -> bool {
    if memory.thread != hit.hit.thread || (memory.at - hit.hit.at).abs() > 10 * 60_000 {
        return false;
    }
    let said = plain(&hit.hit.text);
    let core = strip_label(&memory.snippet, &memory.source.label);
    let parts: Vec<String> = core.split('…').map(plain).filter(|part| !part.is_empty()).collect();
    !parts.is_empty() && parts.iter().all(|part| said.contains(part.as_str()))
}

/// Whether a line said is only `question` asked again: the same words,
/// whatever its case or marks. A line that says more is kept.
fn echoes(said: &str, question: &str) -> bool {
    let asked = plain(question);
    !asked.is_empty() && plain(said) == asked
}

/// Words too common to look for.
const COMMON: &[&str] = &[
    "the", "and", "for", "are", "was", "were", "what", "when", "where", "who", "why", "how", "did", "does", "has", "have", "had", "with",
    "that", "this", "from", "about", "into", "they", "them", "their", "you", "your", "our", "she", "her", "his", "him", "any", "can",
    "could", "would", "should", "will", "there", "been", "say", "said", "tell", "told", "ask", "asked", "last", "time", "know",
    "now", "before", "after", "then", "also", "just", "still", "get", "got", "its", "one", "all", "some", "yet", "not", "dont", "don", "whats",
    "currently", "current", "latest", "today", "anything", "something", "things", "thing", "need", "needs", "want", "wants", "please",
    // Question and filler words: a search for them alone finds everything
    // said lately, whatever it is about.
    "which", "whom", "whose", "use", "used", "using", "uses", "make", "made", "making", "take", "took", "give", "gave", "find", "found",
    "look", "looked", "worked", "working", "knew", "think", "thought", "well", "good", "back", "even", "very", "much", "more",
    "most", "many", "such", "only", "same", "than", "other", "these", "those", "here", "onto", "over", "under", "without", "between",
    "through", "during", "again", "both", "each", "either", "neither", "because", "while", "being", "having", "doing", "didn", "doesn",
    "isn", "aren", "wasn", "weren", "won", "cant", "cannot", "shouldn", "wouldn", "couldn", "really", "actually", "check", "help",
    "question",
    // How a question is put, never what it is about.
    "exact", "exactly", "chosen", "identified", "agreed", "directly", "instead", "whether", "already", "supposed",
];

/// The most words of a question looked for: enough for every word that
/// matters in a long question, so a topic named at its end is never left
/// out.
const SIGNIFICANT_MOST: usize = 24;

/// The words of a question worth looking for, in its order, at most
/// [`SIGNIFICANT_MOST`].
fn significant(question: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in question.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '\'') {
        // `dogs'` and `dog's` are `dogs` and `dog`.
        let word = word.trim_matches('\'').to_lowercase();
        let word = word.strip_suffix("'s").unwrap_or(&word).replace('\'', "");
        if word.chars().count() < 3 || COMMON.contains(&word.as_str()) || out.contains(&word) {
            continue;
        }
        out.push(word);
        if out.len() == SIGNIFICANT_MOST {
            break;
        }
    }
    out
}

/// A time as the evidence says it: `2026-11-30 13:02:05Z`.
fn when(at: Millis) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at).map(|at| at.format("%Y-%m-%d %H:%M:%SZ").to_string()).unwrap_or_default()
}

/// One piece of evidence for an answer. Every part of it a person or a
/// node wrote (who, whose, what was said) is made one line, and the label's
/// parts lose what reads as a label's edge, so nothing said can pass for
/// another entry, another speaker or another time.
#[derive(Clone, Debug, Serialize)]
struct Evidence {
    /// `[Who | Source | when]`.
    label: String,
    /// Who said it, as the label has it.
    who: String,
    /// Whose it is, as the label has it.
    source: String,
    /// When, never later than now.
    at: Millis,
    /// What was said, one line; for what Memory gives whole (a wiki page or
    /// its sections and outline, an answered ask, a page's chunks, a past
    /// session's passage under its date and title), its lines kept.
    text: String,
    /// `transcript`, `memory`, `registry`, `board`, `wiki`, `rule`, `role`,
    /// `ask`, `outcome`, `page`, `rule_index`, `outward` or `session`.
    kind: &'static str,
    /// `curated`, `live` or `archive`: from the store the piece is from
    /// ([`tier_of`]), never from what it says.
    tier: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread: Option<ThreadId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seq: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<Value>,
    /// Where a Board post is: `{project, channel, seq, thread_seq}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    board: Option<Value>,
    /// Where a Wiki page is: `{project, slug}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    wiki: Option<Value>,
    /// Which standing rule it is: `{id, project}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    rule: Option<Value>,
    /// Which role it is: `{id, project, name}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<Value>,
    /// Which answered ask it is: `{id, project}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    ask: Option<Value>,
    /// Which outcome it is: `{id, project}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<Value>,
    /// Which page it is: `{id, project}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<Value>,
    /// For one past session that stands for several near-identical ones:
    /// `{times, first, last}` ([`collapse_archive`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    stated: Option<Value>,
    /// What it said before it was given whole (a passage, a page): what it
    /// goes back to where the evidence would not fit ([`within_budget`]).
    #[serde(skip)]
    short: Option<String>,
    /// An answered ask a Hive thread alone answered: weighed as a claim.
    #[serde(skip)]
    hive: bool,
    /// A past session's: what it says where the words are, without its
    /// title (a session's id in its title never tells two notes apart).
    #[serde(skip)]
    said: String,
    /// Which outward action it is: `{id, project, thread, kind, status}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    outward: Option<Value>,
    /// A past session's, a Board post's or a Wiki page's project, for the
    /// reach its answer is written under.
    #[serde(skip)]
    project: Option<ProjectId>,
    /// Brought in as the newest activity for a broad question, not by its
    /// words: always eligible.
    #[serde(skip)]
    recent: bool,
    /// The newer document that supersedes a piece found, read whole by its
    /// id along a real `superseded_by` edge (an answer about now), under the
    /// caller's reach in SQL: always eligible, so what is in force now is
    /// never left out.
    #[serde(skip)]
    replacement: bool,
    /// Named by Memory's planner from the catalogue, read whole by its id
    /// under the caller's reach in SQL: never weighed by that, only ever an
    /// overflow beside what the question's own words found
    /// ([`planner_rescues`]).
    #[serde(skip)]
    planned_id: bool,
    /// How many of the planner's words it holds, and their weight: never
    /// part of how it weighs for the question's own words.
    #[serde(skip)]
    plan_matched: usize,
    #[serde(skip)]
    plan_score: f64,
    /// Brought in by the planner alone ([`planner_rescues`]), beside the
    /// evidence the question's own words chose: the first to go where the
    /// evidence would not fit ([`within_budget`]), never given a whole-page
    /// place a page found by the words holds ([`hydrate`]).
    #[serde(skip)]
    planner_rescue: bool,
    /// The newer document that supersedes it, where the caller reaches
    /// that one too: demoted in an answer about now, and said in a field
    /// of its own (`superseded_by`: `{id, title, when}`), never in its
    /// words, so nothing a document says passes for it.
    #[serde(rename = "superseded_by", skip_serializing_if = "Option::is_none", serialize_with = "superseded_as_field")]
    superseded: Option<pill_record::Superseded>,
    /// How many of the question's words it holds.
    #[serde(skip)]
    matched: usize,
    /// The weight of the question's words it holds ([`word_weights`]): a
    /// rare word weighs more than many common ones.
    #[serde(skip)]
    idf_score: f64,
    /// The weight of the rarest of the question's words it holds.
    #[serde(skip)]
    best_word: f64,
    /// How much its kind says, as a multiplier ([`authority_of`]).
    #[serde(skip)]
    authority: f64,
    /// Where it is in the hits of its kind.
    #[serde(skip)]
    index: usize,
}

impl Evidence {
    /// One piece, labelled from its parts, made safe.
    #[allow(clippy::too_many_arguments)]
    fn new(who: &str, source: &str, at: Millis, now: Millis, text: &str, kind: &'static str, words: &[String]) -> Evidence {
        // A time later than now (a node's clock, or a forged one) never
        // passes for the newest.
        let at = at.min(now);
        let (who, source, text) = (label_part(who), label_part(source), unmarked(&one_line(&redact_marked(text))));
        let mut one = Evidence {
            label: format!("[{who} | {source} | {}]", when(at)),
            who,
            source,
            at,
            matched: 0,
            idf_score: 0.0,
            best_word: 0.0,
            authority: authority_of(kind),
            text,
            kind,
            tier: tier_of(kind),
            thread: None,
            seq: None,
            session: None,
            board: None,
            wiki: None,
            rule: None,
            role: None,
            ask: None,
            outcome: None,
            page: None,
            stated: None,
            short: None,
            hive: false,
            said: String::new(),
            outward: None,
            project: None,
            recent: false,
            replacement: false,
            planned_id: false,
            plan_matched: 0,
            plan_score: 0.0,
            planner_rescue: false,
            superseded: None,
            index: 0,
        };
        one.weigh(words, &word_weights(words, None));
        one
    }

    /// Counts the question's `words` it holds ([`matched_each`]) and their
    /// weight by `weights`.
    fn weigh(&mut self, words: &[String], weights: &HashMap<String, f64>) {
        let each = matched_each(words, &self.text);
        self.matched = each.iter().filter(|&&m| m).count();
        let held: Vec<f64> = words.iter().zip(&each).filter(|(_, &m)| m).map(|(word, _)| weights.get(word).copied().unwrap_or(0.0)).collect();
        self.idf_score = held.iter().sum();
        self.best_word = held.iter().copied().fold(0.0, f64::max);
    }

    /// The line it is given as when there is no model: its label, then what
    /// was said with its brackets made plain, so no line it holds reads as
    /// another entry.
    fn line(&self) -> String {
        // What it said before it was given whole, and at most
        // [`LINE_MOST`] characters of it: the evidence as the answer is a
        // list to read, never the whole pages and passages a model is
        // given. A standing rule stays whole.
        // A superseded piece says so first, with what replaced it and when.
        let said = self.short.as_deref().unwrap_or(&self.text);
        let text = match &self.superseded {
            Some(by) => said_plain(&format!("{} {said}", superseded_note(by))),
            None => said_plain(said),
        };
        let text = if matches!(self.kind, "rule" | "rule_index") { text } else { cut(&text, LINE_MOST) };
        format!("{} {}", self.label, text)
    }

    /// As the model is sent it, inside `<evidence_json>`: what supersedes
    /// it in a field of its own, and its words with any marker of that kind
    /// made plain, so only the field says it.
    fn wire(&self, id: usize) -> Value {
        let mut wired = json!({ "id": id, "who": self.who, "source": self.source, "when": when(self.at), "tier": self.tier, "kind": self.kind, "text": unmarked(&self.text) });
        if let Some(by) = &self.superseded {
            wired["superseded_by"] = superseded_field(by);
        }
        wired
    }

    /// Its words given whole, lines kept ([`structured`]), what it said
    /// before kept to go back to.
    fn give_whole(&mut self, text: &str) {
        let text = unmarked(&structured(text));
        if text.is_empty() || text == self.text {
            return;
        }
        if self.short.is_none() {
            self.short = Some(self.text.clone());
        }
        self.text = text;
    }

    /// How it ranks for a place: the weight of the words it holds times its
    /// kind's authority.
    fn score(&self) -> f64 {
        self.idf_score * self.authority
    }
}

/// The most characters of one piece of evidence given as a line of the
/// answer where no model writes it ([`Evidence::line`]).
const LINE_MOST: usize = 600;

/// The tier a kind of evidence is from: what the owner and a project set
/// down and keep (`curated`), what was said lately (`live`), or the
/// imported archive (`archive`). Assigned from the store a piece is read
/// from, never from what it says.
fn tier_of(kind: &str) -> &'static str {
    match kind {
        "rule" | "rule_index" | "ask" | "wiki" | "outcome" | "board" | "page" | "role" => "curated",
        "session" => "archive",
        _ => "live",
    }
}

/// Text given whole, made safe: secrets redacted; every line made plain
/// (control characters, invisible marks and line or paragraph separators
/// left out, tabs as spaces, trailing space trimmed); one blank line at
/// most between lines. Its brackets are kept: inside an entry's `text` a
/// label is only words (`SYNTHESIS_INSTRUCTIONS`), and the snippets'
/// answer makes them plain ([`Evidence::line`]).
fn structured(text: &str) -> String {
    let text = pill_record::redact::secrets(text);
    let mut out = String::with_capacity(text.len());
    let mut blank = 0usize;
    for line in text.split('\n') {
        let line: String = line
            .chars()
            .map(|c| if c == '\t' || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c })
            .filter(|c| !c.is_control() && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'))
            .collect();
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 || out.is_empty() {
                continue;
            }
            out.push('\n');
            continue;
        }
        blank = 0;
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_owned()
}

/// Whether a character breaks or hides text: white space, line and
/// paragraph separators, control characters, and the invisible marks that
/// reorder or join what is shown.
fn breaks(c: char) -> bool {
    c.is_whitespace() || c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// One line: each run of [`breaks`] one space, trimmed.
fn one_line(text: &str) -> String {
    text.split(breaks).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A label's part, one line, with nothing that reads as a label's edge.
fn label_part(text: &str) -> String {
    one_line(text).replace('[', "(").replace(']', ")").replace('|', "/")
}

/// What was said, one line, with its brackets made plain.
fn said_plain(text: &str) -> String {
    one_line(text).replace('[', "(").replace(']', ")")
}

fn source_words(label: &str) -> &str {
    label.trim().trim_start_matches('[').trim_end_matches(']').trim()
}

/// How many of `words` a text holds, each as search finds it: as the
/// start of a word (`sign` in `signed` and `signup`, `dog` for `dogs`),
/// never inside one (`sign` is not in `design`).
#[cfg(test)]
fn matched(words: &[String], text: &str) -> usize {
    matched_each(words, text).into_iter().filter(|&m| m).count()
}

/// Which of `words` a text holds, each as search finds it: as the start of
/// a word, never inside one. A word
/// joined by `_` (`job_start`) is held as it is written, or as its parts
/// one after another (`job start`, `job-start`), as search finds it.
fn matched_each(words: &[String], text: &str) -> Vec<bool> {
    let lower = text.to_lowercase();
    let said_words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).collect();
    let said_parts: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words
        .iter()
        .map(|word| {
            // A word of letters as any of its forms (`scheduled` is held
            // by `schedule`, never `passed` by `password`); anything else
            // as search finds it.
            if word.len() >= 3 && word.chars().all(|c| c.is_ascii_alphabetic()) {
                let term = pill_record::inflect::plural_stem(word);
                return said_words.iter().any(|said| pill_record::inflect::says_term(said, &term));
            }
            let stem = said::stem(word);
            if stem.is_empty() {
                return false;
            }
            if said_words.iter().any(|said| said.starts_with(stem.as_str())) {
                return true;
            }
            let parts: Vec<&str> = stem.split('_').filter(|part| !part.is_empty()).collect();
            parts.len() > 1
                && said_parts.windows(parts.len()).any(|run| {
                    run.iter().zip(&parts).enumerate().all(|(n, (said, part))| if n + 1 == parts.len() { said.starts_with(part) } else { said == part })
                })
        })
        .collect()
}

/// How many of a question's `words` a piece must hold to bear on it: one
/// for a question of one or two words; at least two, and half of them,
/// for a longer one. A line with only one word of a long question is about
/// something else.
fn enough_of(words: usize) -> usize {
    if words <= 2 {
        1
    } else {
        (words / 2).max(2)
    }
}

/// How much a kind of evidence says, as a multiplier of its words' weight:
/// what the owner set down (a standing rule) and what a project keeps
/// curated (its wiki, its roles) above what was said; an imported past
/// session a little below.
fn authority_of(kind: &str) -> f64 {
    match kind {
        "rule" => 1.5,
        "ask" => 1.45,
        "outcome" => 1.3,
        "page" => 1.15,
        // What a thread recorded of an action it took, as it took it.
        "outward" => 1.4,
        "wiki" => 1.35,
        "role" => 1.25,
        "memory" => 1.2,
        "session" => 0.95,
        _ => 1.0,
    }
}

/// How much heavier a question's rarest word must weigh than its most
/// common one for past sessions' counts to tell its words apart.
const CONTRAST_LEAST: f64 = 1.5;

/// A question's words weighed ([`word_weights`]), and the weight of the
/// heaviest where the weights tell them apart; `0.0` where they do not.
/// Past sessions' counts tell words apart only where the rarest word
/// weighs at least [`CONTRAST_LEAST`] times the most common: an empty
/// store, words none holds, or a few sessions that say one of them once
/// (`0/1/0`, `2/5/3`) weigh all of them nearly alike, and no word is then
/// rarer than another. Where they do not, by length, and no word tells
/// much.
fn weights_for(words: &[String], docs: Option<&HashMap<String, u64>>) -> (HashMap<String, f64>, f64) {
    if let Some(docs) = docs {
        let weights = word_weights(words, Some(docs));
        let least = weights.values().copied().fold(f64::INFINITY, f64::min);
        let most = weights.values().copied().fold(0.0, f64::max);
        if weights.len() >= 2 && most >= CONTRAST_LEAST * least {
            return (weights, most);
        }
    }
    (word_weights(words, None), 0.0)
}

/// Each of a question's words weighed by how much it tells: with past
/// sessions counted (`docs`), the rarer the more (an inverse document
/// frequency, over at least a thousand sessions so a small store never
/// weighs a word by chance; a word none holds as the rarest), else by the
/// root of its length.
fn word_weights(words: &[String], docs: Option<&HashMap<String, u64>>) -> HashMap<String, f64> {
    match docs {
        Some(docs) => {
            let held = |word: &String| docs.get(word).copied().unwrap_or(0) as f64;
            let total = words.iter().map(held).fold(0.0, f64::max).max(1_000.0) + 1.0;
            words.iter().map(|word| (word.clone(), (1.0 + total / (held(word) + 1.0)).ln())).collect()
        }
        None => words.iter().map(|word| (word.clone(), (word.chars().count() as f64).sqrt())).collect(),
    }
}

/// The words of a question, those that tell most first: the rarest in
/// past sessions (`docs`: how many hold each, `Past::doc_freqs`), then the
/// longest (`trading`, `branch`, `orbix` before `dev` or `core`); a word
/// none holds, last. With no counts, by length alone.
fn telling(words: &[String], docs: &HashMap<String, u64>) -> Vec<String> {
    // A word no past session holds (or not counted) tells nothing of them:
    // after every word some hold, so a word written another way
    // (`forwarding` where they say `forward`) is the first left out.
    let held_by = |word: &String| match docs.get(word) {
        Some(&n) if n > 0 => n,
        _ => u64::MAX,
    };
    let mut out = words.to_vec();
    out.sort_by_key(|word| (held_by(word), std::cmp::Reverse(word.chars().count())));
    out
}

/// The words of a question, those that tell most of the live stores first:
/// a word no past session holds (or not counted: `docs`, `Past::doc_freqs`)
/// is new (a feature, a name, a term coined since), so rarest of all; then
/// the rarest in past sessions, then the longest. With no counts, by
/// length alone.
fn telling_live(words: &[String], docs: &HashMap<String, u64>) -> Vec<String> {
    let held_by = |word: &String| docs.get(word).copied().unwrap_or(0);
    let mut out = words.to_vec();
    out.sort_by_key(|word| (held_by(word), std::cmp::Reverse(word.chars().count())));
    out
}

/// The searches a question is answered from after the one for all its
/// words, three at most ([`RELAXED_MOST`]), the most telling words kept
/// ([`telling`]). Four words or more, with past sessions counted (`docs`):
/// all but the least telling, then the two most telling (a past session
/// that leaves out a common word such as `account` is found without
/// searching every one with a single word), then the most telling alone.
/// Not counted (the caller reads no past sessions, so a single word costs
/// little): all but the least telling, then each of the two most telling
/// alone, so one word written another way (`forwarding` for `forward`)
/// never empties every search. Three: the two most telling, then each of
/// them alone. Two: each alone, the most telling first. The two most
/// telling words, where past sessions are counted, are always searched in
/// past sessions too ([`Fewer::always_past`]).
#[derive(Debug, Default, PartialEq)]
struct Relaxed {
    /// Searches of more than one word.
    fewer: Vec<Fewer>,
    /// Searches of one word.
    singles: Vec<String>,
    /// The two most telling words as the live stores tell them
    /// ([`telling_live`]: a word no past session holds first), searched in
    /// the live stores alone, where they are not the two most telling of
    /// past sessions.
    live: Option<String>,
    /// The three most telling words, searched in past sessions too while
    /// the searches before found few of them: five words or more, counted.
    past_three: Option<String>,
    /// The second most telling word alone, while few past sessions were
    /// found: four words or more, counted.
    second_single: Option<String>,
    /// The most telling word for the live stores alone, where it is not
    /// one of the singles already.
    live_single: Option<String>,
    /// Searches that leave the most telling word out (the second and third
    /// most telling; the third and fourth too where the most telling is
    /// rare, [`RARE_TELLING_DF`]): a rare word the session meant never says
    /// finds few, older sessions that do, and hides the ones on the topic
    /// that never say it. In past sessions too while few were found, or
    /// whatever was found where the most telling word is rare.
    drop_first: Vec<String>,
    /// The most telling word is in fewer than [`RARE_TELLING_DF`] past
    /// sessions (counted): [`Relaxed::drop_first`] searches them however
    /// many were found.
    rare_first: bool,
}

/// A search of more than one word of a question.
#[derive(Debug, PartialEq)]
struct Fewer {
    query: String,
    /// Searched in past sessions however many were found already: the
    /// rarest two words find a past session that leaves out a common word
    /// (`account`), which the searches before, all holding it, never do.
    /// One fast search, a few rows read.
    always_past: bool,
}

impl Fewer {
    fn of(words: &[String], always_past: bool) -> Fewer {
        Fewer { query: words.join(" "), always_past }
    }
}

fn relaxed_passes(words: &[String], docs: Option<&HashMap<String, u64>>, temporal: &HashSet<String>) -> Relaxed {
    let none = HashMap::new();
    let telling = topic_first(telling(words, docs.unwrap_or(&none)), temporal);
    // All but the least telling; of a long question (searched first for its
    // most telling few), fewer still.
    let most = |n: usize| if n > FIRST_PASS_MOST { RELAXED_FEWER_LONG } else { n - 1 };
    let mut relaxed = match telling.len() {
        0 | 1 => return Relaxed::default(),
        2 => Relaxed { singles: telling.clone(), ..Relaxed::default() },
        3 => Relaxed { fewer: vec![Fewer::of(&telling[..2], docs.is_some())], singles: telling[..2].to_vec(), ..Relaxed::default() },
        n if docs.is_some() => Relaxed {
            fewer: vec![Fewer::of(&telling[..most(n)], false), Fewer::of(&telling[..2], true)],
            singles: vec![telling[0].clone()],
            past_three: (n >= 5).then(|| telling[..3].join(" ")),
            second_single: Some(telling[1].clone()),
            ..Relaxed::default()
        },
        n => Relaxed { fewer: vec![Fewer::of(&telling[..most(n)], false)], singles: telling[..2].to_vec(), ..Relaxed::default() },
    };
    debug_assert!(relaxed.fewer.len() + relaxed.singles.len() <= RELAXED_MOST);
    // Without the most telling word.
    relaxed.rare_first = docs.and_then(|docs| docs.get(&telling[0])).is_some_and(|&n| n > 0 && n < RARE_TELLING_DF);
    if telling.len() >= 3 {
        relaxed.drop_first.push(telling[1..3].join(" "));
        if relaxed.rare_first && telling.len() >= 4 {
            relaxed.drop_first.push(telling[2..4].join(" "));
        }
        relaxed.drop_first.retain(|query| !relaxed.fewer.iter().any(|fewer| fewer.query == *query));
    }
    // Counted: the live stores' own most telling, where they differ.
    if let Some(docs) = docs {
        let live = topic_first(telling_live(words, docs), temporal);
        let (mut theirs, mut past) = (live[..2].to_vec(), telling[..2].to_vec());
        theirs.sort();
        past.sort();
        if theirs != past {
            relaxed.live = Some(live[..2].join(" "));
        }
        let searched = relaxed.singles.contains(&live[0]) || relaxed.second_single.as_ref() == Some(&live[0]);
        if !searched {
            relaxed.live_single = Some(live[0].clone());
        }
    }
    relaxed
}

/// Past sessions the most telling word of a question may be in to be
/// rare: searched without it too ([`Relaxed::drop_first`]), however many
/// were found.
const RARE_TELLING_DF: u64 = 500;

/// A question's words in `order`, those that only say when ([`temporal`]:
/// `february`, `2026`) after every other where any other is there: past
/// sessions carry times, not names of months, so few hold them and they
/// would pass for the most telling.
///
/// [`temporal`]: crate::calendar::temporal_words
fn topic_first(order: Vec<String>, temporal: &HashSet<String>) -> Vec<String> {
    if temporal.is_empty() || order.iter().all(|word| temporal.contains(word)) {
        return order;
    }
    let (mut topic, when): (Vec<String>, Vec<String>) = order.into_iter().partition(|word| !temporal.contains(word));
    topic.extend(when);
    topic
}

/// The words a question that names a month with its year is searched for
/// within that month ([`crate::calendar::month_window`]), besides every
/// other search: its most telling words that do not say when, three, and
/// two of them where it has three or more.
fn time_scoped(topic: &[String], docs: Option<&HashMap<String, u64>>, temporal: &HashSet<String>) -> Vec<String> {
    let none = HashMap::new();
    let order: Vec<String> = telling(topic, docs.unwrap_or(&none)).into_iter().filter(|word| !temporal.contains(word)).collect();
    let mut out = Vec::new();
    if !order.is_empty() {
        out.push(order[..order.len().min(3)].join(" "));
    }
    if order.len() >= 3 {
        out.push(order[..2].join(" "));
    }
    out
}

/// A question's words weighed ([`weights_for`]) with those that only say
/// when weighing no more than the lightest word it is about, where it is
/// about any: few past sessions hold `february`, which would make a line
/// that only says the month weigh most. The heaviest weight again where
/// the weights still tell the words apart ([`CONTRAST_LEAST`]), else
/// `0.0`.
fn tempered(weights: HashMap<String, f64>, max_word: f64, temporal: &HashSet<String>) -> (HashMap<String, f64>, f64) {
    let lightest_topic = weights.iter().filter(|(word, _)| !temporal.contains(*word)).map(|(_, &w)| w).fold(f64::INFINITY, f64::min);
    if !lightest_topic.is_finite() {
        return (weights, max_word);
    }
    let weights: HashMap<String, f64> = weights.into_iter().map(|(word, w)| if temporal.contains(&word) { (word, w.min(lightest_topic)) } else { (word, w) }).collect();
    // Told apart still, as `weights_for` asks, or no word tells much.
    let least = weights.values().copied().fold(f64::INFINITY, f64::min);
    let most = weights.values().copied().fold(0.0, f64::max);
    let max_word = if max_word > 0.0 && weights.len() >= 2 && most >= CONTRAST_LEAST * least { most } else { 0.0 };
    (weights, max_word)
}

/// Whether a piece bears only on when a question asks about, none of what
/// it is about, and so on nothing: it holds none of the question's words
/// that do not say when, where there are two or more (one may be a word
/// of how it is put, `happened`: then the month is what it asks about),
/// and is from outside the month it names (`time_hint`), where it names
/// one.
fn only_when(piece: &Evidence, non_temporal: &[String], temporal: &HashSet<String>, time_hint: Option<&TimeRange>) -> bool {
    non_temporal.len() >= 2
        && !temporal.is_empty()
        && !time_hint.is_some_and(|window| window.holds(piece.at))
        && !matched_each(non_temporal, &piece.text).contains(&true)
}

/// The most searches after the first for all of a question's words, of
/// [`Relaxed::fewer`] and [`Relaxed::singles`]; the live stores' own and
/// those run only while few past sessions were found come besides.
const RELAXED_MOST: usize = 3;
/// The most words of a question searched for together first: a longer one
/// is searched for its most telling few, for the live stores
/// ([`telling_live`]) and for past sessions ([`telling`]), so no search
/// asks one line or session to hold every word of a long question.
const FIRST_PASS_MOST: usize = 6;
/// The words of a long question's search for fewer of them.
const RELAXED_FEWER_LONG: usize = 4;
/// The most past sessions a word may be in to be searched for alone there
/// once few were found: a word in more says nothing of which is meant.
const SINGLE_PAST_MOST: u64 = 25_000;
/// Past sessions found by the searches so far that make a question found
/// well enough: past sessions (the largest store) are not searched again
/// for fewer words.
const FOUND_WELL: usize = 6;
/// Past sessions found by the searches so far below which they are
/// searched for single words too.
const FOUND_FEW: usize = 4;

/// The most evidence a model is given.
const EVIDENCE_MOST: usize = 24;
/// Live hits found by a broad question's whole words below which the
/// newest activity is given besides ([`recent_activity`]).
const RECENT_WHEN_FEWER: usize = 3;

/// The projects whose Board or Wiki `actor` reads with `filter`
/// ([`project_reads`]), each an id and its name: none where that cannot
/// be told.
async fn reachable_projects(record: &Record, actor: &Actor, filter: &RecallFilter) -> Vec<(ProjectId, String)> {
    let (who, asked) = (actor.clone(), filter.clone());
    record
        .read(move |store| {
            let Ok(scope) = store.recall_scope(&who, &asked) else { return Ok(Vec::new()) };
            Ok(project_reads(store, &who, &asked, &scope)?.into_iter().map(|reads| (reads.project, reads.name)).collect())
        })
        .await
        .unwrap_or_default()
}
/// Why Memory's answer is the evidence itself when no model may write it:
/// a piece of it came from a thread the record never had, so whose it is
/// cannot be told ([`reach_required_in`]). A removed thread's is told by
/// its row as it was left. Read inside "No summary this time (...)".
pub const SYNTHESIS_NO_REACH: &str = "some matching evidence came from a thread the record cannot verify";
/// Why Memory's answer is the evidence itself when there was no model to
/// ask at all: none set up, or none whose account reaches all of it.
pub const SYNTHESIS_NO_MODEL: &str = "no model was asked: Memory has no model it may run on whose account reaches everything the evidence is from, so the evidence itself is the answer";

/// Memory's answer to a question. Every place is searched for the whole
/// question's words; then for fewer of its most telling words and for the
/// most telling alone ([`relaxed_passes`]), the past sessions only while
/// too little was found. The evidence is what bears on enough of the
/// question ([`enough_of`]): the most relevant and the newest of it,
/// newest first, each labelled with who said it, whose it is and when. A fast model writes the answer
/// from it (latest wins, standing rules called out, every claim cited);
/// with none, or when it fails, the evidence itself is the answer.
pub async fn ask(record: &Record, with: &ReadWith<'_>, actor: &Actor, question: &str, filter: &RecallFilter, range: &TimeRange, limit: u32) -> Result<Value, String> {
    let words = significant(question);
    // What holds now, or what held then: a question that names a time or
    // asks how things were gives the archive more places.
    let mut mode = crate::calendar::as_of(question, range, with.now);
    // What of the curated tier the caller reads, and the pages it may
    // search, read once for every search below.
    let prep = curated_prep(record, actor, filter, with.way.is_some()).await;
    // Words that only say when (`February`, `2026`): never what the
    // question is about where it names anything else. Its fewer-word
    // searches are of the words it is about where two or more are there;
    // a month named with its year is searched within it besides, where no
    // range is asked for.
    let temporal: HashSet<String> = crate::calendar::temporal_words(question).into_iter().filter(|word| words.contains(word)).collect();
    let non_temporal: Vec<String> = words.iter().filter(|word| !temporal.contains(*word)).cloned().collect();
    let topic: &[String] = if non_temporal.len() >= 2 { &non_temporal } else { &words };
    let time_hint = if range.is_always() && !non_temporal.is_empty() { crate::calendar::month_window(question) } else { None };
    // Whether it asks what went on lately: the names of the projects the
    // caller reads are never its topic (`what happened in Pill today?`),
    // and the projects it names are what its newest work is held to. A
    // question with no cue is never broad, and reads no project for it.
    let named = if !has_cue(question, &words) {
        None
    } else {
        let projects = if words.is_empty() { Vec::new() } else { reachable_projects(record, actor, filter).await };
        broad(question, &words, &projects)
    };
    let is_broad = named.is_some();
    let named_projects: &[ProjectId] = named.as_ref().map(|broad| broad.named.as_slice()).unwrap_or_default();
    if words.is_empty() {
        if !is_broad {
            return Err("the question has no words to look for".into());
        }
        // Nothing to look for by words (`what's the latest?`): only the
        // newest work, for a caller that reads memory at all.
        let (who, asked) = (actor.clone(), filter.clone());
        record.read(move |store| Ok(store.recall_held(&who, &asked))).await.map_err(|err| err.to_string())?.map_err(|why| why.to_string())?;
    }
    let mut memories: Vec<MemoryHit> = Vec::new();
    let mut threads: Vec<RegistryHit> = Vec::new();
    let mut sessions: Vec<Value> = Vec::new();
    let mut transcripts: Vec<TranscriptHit> = Vec::new();
    let mut board: Vec<BoardHit> = Vec::new();
    let mut wiki: Vec<WikiHit> = Vec::new();
    let mut rules: Vec<RuleHit> = Vec::new();
    let mut roles: Vec<RoleHit> = Vec::new();
    let mut asks: Vec<CuratedFound> = Vec::new();
    let mut outcomes: Vec<CuratedFound> = Vec::new();
    let mut pages: Vec<PageHit> = Vec::new();
    let mut outward: Vec<OutwardHit> = Vec::new();
    // Memory's fast planner, beside the first searches and never after
    // them (it never waits on how little they found): words the answer is
    // likely written in, curated documents to read whole, and whether the
    // question asks how things were. Held to `recall_plan::PLAN_WITHIN`;
    // nothing, never an error, where it is off, late or has no model.
    let plan_began = std::time::Instant::now();
    let planning = match with.decider.filter(|_| !words.is_empty() && crate::recall_plan::planner_on(with.decider)) {
        Some(decider) => {
            let (record, decider, actor, question, words, reach, now) = (record.clone(), decider.clone(), actor.clone(), question.to_owned(), words.clone(), prep.reach.clone(), with.now);
            Some(tokio::spawn(async move { crate::recall_plan::plan(&record, &decider, &actor, &question, &words, &reach, now).await }))
        }
        None => None,
    };
    // Stopped with the answer, whatever ends it first.
    let planning = planning.map(AbortOnDrop);
    // How many past sessions hold each word, where the caller may read
    // them: the rarest tell most of what the question is about.
    let docs = match with.past {
        Some(past) if words.len() > 1 && past_open(record, actor, filter).await? => {
            let (past, asked) = (past.clone(), words.clone());
            // Not counted: by length, as with no past sessions.
            match tokio::task::spawn_blocking(move || past.doc_freqs(&asked)).await.map_err(|err| err.to_string())? {
                Ok(docs) => Some(docs),
                Err(why) => {
                    eprintln!("pill-hub: Memory could not count its words in past sessions: {why}");
                    None
                }
            }
        }
        _ => None,
    };
    let mut found: Vec<Found> = Vec::new();
    // How many of `found` the first search (or searches) of the whole
    // question are.
    let mut first_found = 0usize;
    if !words.is_empty() {
        let live_only = ReadWith { past: None, shown: with.shown.clone(), ..*with };
        let none = HashMap::new();
        let counted = docs.as_ref().unwrap_or(&none);
        // The whole question first; a long one by its most telling few, as
        // the live stores tell them and as past sessions do.
        if words.len() <= FIRST_PASS_MOST {
            found.push(search_in_with(record, with, actor, &words.join(" "), filter, range, limit, &prep).await?);
        } else {
            let past_first = topic_first(telling(&words, counted), &temporal)[..FIRST_PASS_MOST].to_vec();
            let live_first = topic_first(telling_live(&words, counted), &temporal)[..FIRST_PASS_MOST].to_vec();
            let same = {
                let (mut a, mut b) = (past_first.clone(), live_first.clone());
                a.sort();
                b.sort();
                a == b
            };
            if same {
                found.push(search_in_with(record, with, actor, &past_first.join(" "), filter, range, limit, &prep).await?);
            } else {
                let (past_query, live_query) = (past_first.join(" "), live_first.join(" "));
                let (past, live) = tokio::join!(
                    search_in_with(record, with, actor, &past_query, filter, range, limit, &prep),
                    search_in_with(record, &live_only, actor, &live_query, filter, range, limit, &prep)
                );
                found.push(past?);
                found.push(live?);
            }
        }
        first_found = found.len();
        // Past sessions found so far: only they decide whether past sessions
        // are searched again, so lines said lately never keep them out.
        // Each counted once, however many searches found it.
        let past_hits = |found: &[Found]| {
            let key = |s: &Value| -> (String, String, String) {
                let part = |name: &str| s.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
                (part("node"), part("source"), part("id"))
            };
            found.iter().flat_map(|f| f.sessions.iter().map(key)).collect::<std::collections::HashSet<_>>().len()
        };
        // Then fewer words, and single words: the live stores always, so a
        // correction just made in other words is never missed; the past
        // sessions only while too few of them were found. Each round's
        // searches at once.
        let relaxed = relaxed_passes(topic, docs.as_ref(), &temporal);
        let found_now = past_hits(&found);
        let mut round: Vec<(&ReadWith<'_>, String, TimeRange)> = Vec::new();
        for fewer in &relaxed.fewer {
            round.push((if fewer.always_past || found_now < FOUND_WELL { with } else { &live_only }, fewer.query.clone(), *range));
        }
        if let Some(live) = &relaxed.live {
            round.push((&live_only, live.clone(), *range));
        }
        // Without the most telling word: a rare one can find a few old
        // sessions and pass for found well while newer ones on the topic,
        // which never say it, wait.
        if found_now < FOUND_WELL || relaxed.rare_first {
            for pair in &relaxed.drop_first {
                round.push((with, pair.clone(), *range));
            }
        }
        // Within the month it names, besides the searches of all time
        // (the latest, written after it, still wins).
        if let Some(hint) = time_hint {
            for query in time_scoped(&non_temporal, docs.as_ref(), &temporal) {
                round.push((with, query, hint));
            }
        }
        for one in futures_util::future::join_all(round.iter().map(|(reads, query, within)| search_in_with(record, reads, actor, query, filter, within, limit, &prep))).await {
            found.push(one?);
        }
        let found_now = past_hits(&found);
        let few = found_now < FOUND_FEW;
        // A single word reaches past sessions while few were found, and
        // only one that is in some of them and not in most; the most telling
        // always, where none was found at all.
        let reaches_past = |word: &str, first: bool| -> bool {
            let held = docs.as_ref().map(|docs| docs.get(word).copied().unwrap_or(0));
            few && (held.is_none_or(|n| n > 0 && n <= SINGLE_PAST_MOST) || (first && found_now == 0))
        };
        let mut round: Vec<(&ReadWith<'_>, String)> = Vec::new();
        if let Some(three) = relaxed.past_three.as_ref().filter(|_| few) {
            round.push((with, three.clone()));
        }
        for (n, single) in relaxed.singles.iter().enumerate() {
            round.push((if reaches_past(single, n == 0) { with } else { &live_only }, single.clone()));
        }
        if let Some(second) = relaxed.second_single.as_ref().filter(|_| few) {
            round.push((if reaches_past(second, false) { with } else { &live_only }, second.clone()));
        }
        if let Some(single) = &relaxed.live_single {
            round.push((&live_only, single.clone()));
        }
        for one in futures_util::future::join_all(round.iter().map(|(reads, query)| search_in_with(record, reads, actor, query, filter, range, limit, &prep))).await {
            found.push(one?);
        }
    }
    // The curated tier swept once for any of the question's words (joined
    // below), beside the planner still running: what it finds says, with
    // the first searches, how well the question's own words found it.
    let lexical_swept = if words.is_empty() { None } else { Some(curated_sweep(record, &prep.reach, &words.join(" "), range).await) };
    // Found well by its own words already (strong curated and exact
    // coverage, no rule question its rules miss): the planner is waited for
    // [`crate::recall_plan::PLAN_STRONG_GRACE`] at most, so a fast plan still
    // lands and a slow one never holds the answer. Else for its whole
    // deadline, so a question in other words is planned.
    let planned = match planning {
        Some(mut task) => {
            let strong = match first_pass_verdict(question, &words, &first_pass_of(question, actor, &found, lexical_swept.as_ref())) {
                FirstVerdict::Weak => false,
                FirstVerdict::Strong => true,
                FirstVerdict::StrongIfInForce(keys) => any_in_force(record, &prep.reach, &keys).await,
            };
            if strong {
                match tokio::time::timeout(crate::recall_plan::PLAN_STRONG_GRACE, &mut task.0).await {
                    Ok(done) => done.ok(),
                    Err(_) => Some(crate::recall_plan::PlanOutcome { plan: None, ms: plan_began.elapsed().as_millis() as u64, skipped: Some("fast_pass1") }),
                }
            } else {
                (&mut task.0).await.ok()
            }
        }
        None => None,
    };
    // What the planner found besides: its words searched (each of its
    // first phrases in every store, all of them across the curated tier),
    // and the documents it named read whole, each only where the caller
    // reaches it. A question it reads as one about how things were is
    // answered so, never the other way round, and never one that asks what
    // holds now in so many words (`now`, `currently`, `latest`).
    let plan = planned.as_ref().and_then(|outcome| outcome.plan.clone()).unwrap_or_default();
    if mode == AsOf::Current && plan.as_of == Some(AsOf::Historical) && !crate::calendar::has_present_marker(question) {
        mode = AsOf::Historical;
    }
    let plan_words = crate::recall_plan::term_words(&plan.terms, &words);
    // The curated documents the question's own words found (its searches
    // and the curated tier's sweep of its words), before anything the
    // planner's terms or ids find is added: only what replaces one of them
    // is read as a replacement (always eligible, weighed up); what replaces
    // a document the planner alone found comes beside, as its own finds do.
    let lexical_found = found.len();
    let lexical_keys = curated_keys(&found[..lexical_found], lexical_swept.as_ref());
    let mut planned_swept = Swept::default();
    if !plan.terms.is_empty() {
        let phrases: Vec<&String> = plan.terms.iter().take(crate::recall_plan::PLAN_PHRASES_MOST).collect();
        let all = plan.terms.join(" ");
        let (more, swept) = tokio::join!(
            futures_util::future::join_all(phrases.iter().map(|phrase| search_in_with(record, with, actor, phrase, filter, range, limit, &prep))),
            curated_sweep(record, &prep.reach, &all, range)
        );
        for one in more {
            found.push(one?);
        }
        planned_swept = swept;
    }
    let by_ids = curated_by_ids(record, &prep.reach, &plan.curated_ids, range).await;
    // Live work found by the whole question alone: the fewer words and
    // single words find old lines that share one word (`happened`), which
    // say nothing of what went on lately.
    // For a question that names projects, only theirs: old lines of
    // another project that share its words never hold its newest work back.
    let in_named = |project: Option<&ProjectId>| named_projects.is_empty() || project.is_some_and(|p| named_projects.contains(p));
    // A wiki page found by any of the words (not every one) is no live work
    // found. Each counted once, however many of the first searches found it.
    let live_in_scope: usize = {
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        for all in &found[..first_found] {
            for hit in all.transcripts.iter().filter(|hit| !echoes(&hit.hit.text, question) && in_named(hit.project.as_ref())) {
                seen.insert(format!("t:{}:{}", hit.hit.thread, hit.hit.seq));
            }
            for hit in all.memories.iter().filter(|hit| in_named(hit.project.as_ref())) {
                seen.insert(format!("m:{}:{}:{}", hit.thread, hit.at, hit.speaker));
            }
            for hit in all.threads.iter().filter(|hit| in_named(hit.project.as_ref())) {
                seen.insert(format!("r:{}", hit.thread));
            }
            for hit in all.board.iter().filter(|hit| in_named(Some(&hit.project))) {
                seen.insert(format!("b:{}:{}", hit.project, hit.seq));
            }
            for hit in all.wiki.iter().filter(|hit| hit.every_word && in_named(hit.project.as_ref())) {
                seen.insert(wiki_key("w", hit));
            }
        }
        seen.len()
    };
    for found in found {
        for hit in found.memories {
            if !memories.iter().any(|h| h.thread == hit.thread && h.at == hit.at && h.speaker == hit.speaker) {
                memories.push(hit);
            }
        }
        for hit in found.threads {
            if !threads.iter().any(|h| h.thread == hit.thread) {
                threads.push(hit);
            }
        }
        for hit in found.sessions {
            if !sessions.iter().any(|h| h.get("id") == hit.get("id") && h.get("node") == hit.get("node") && h.get("source") == hit.get("source")) {
                sessions.push(hit);
            }
        }
        for hit in found.transcripts {
            if !transcripts.iter().any(|h| h.hit.thread == hit.hit.thread && h.hit.seq == hit.hit.seq) {
                transcripts.push(hit);
            }
        }
        for hit in found.board {
            if !board.iter().any(|h| h.project == hit.project && h.seq == hit.seq) {
                board.push(hit);
            }
        }
        for hit in found.wiki {
            if !wiki.iter().any(|h| h.project == hit.project && h.contact == hit.contact && h.slug == hit.slug) {
                wiki.push(hit);
            }
        }
        for hit in found.rules {
            if !rules.iter().any(|h| h.id == hit.id) {
                rules.push(hit);
            }
        }
        for hit in found.roles {
            if !roles.iter().any(|h| h.id == hit.id) {
                roles.push(hit);
            }
        }
        for hit in found.outward {
            if !outward.iter().any(|h| h.id == hit.id) {
                outward.push(hit);
            }
        }
        for hit in found.asks {
            if !asks.iter().any(|h| h.id == hit.id) {
                asks.push(hit);
            }
        }
        for hit in found.outcomes {
            if !outcomes.iter().any(|h| h.id == hit.id) {
                outcomes.push(hit);
            }
        }
        for hit in found.pages {
            if !pages.iter().any(|h| h.id == hit.id) {
                pages.push(hit);
            }
        }
    }
    transcripts.retain(|hit| !memories.iter().any(|memory| same_said(memory, hit)));
    // The curated tier swept once for any of the question's words (BM25,
    // its titles and headings first): what each store's own search for
    // more of them missed is there to weigh with the rest.
    if let Some(swept) = lexical_swept {
        CuratedLists { wiki: &mut wiki, board: &mut board, asks: &mut asks, outcomes: &mut outcomes, rules: &mut rules }.join(swept);
        // Outward actions are no part of the curated index: swept from the
        // record itself, by any of the words, and weighed with the rest.
        let (who, asked, within, any_words) = (actor.clone(), filter.clone(), *range, words.join(" "));
        let swept_outward = record
            .read(move |store| {
                Ok(match store.recall_scope(&who, &asked) {
                    Ok(scope) => outward_hits(store, &who, &any_words, &asked, &scope, &within, CURATED_SWEEP_MOST as usize, OutwardMatch::Any),
                    Err(_) => Ok(Vec::new()),
                })
            })
            .await
            .map_err(|err| err.to_string())?
            .unwrap_or_else(|why| {
                eprintln!("pill-hub: Memory could not sweep the outward actions: {why}");
                Vec::new()
            });
        for hit in swept_outward {
            if !outward.iter().any(|h| h.id == hit.id) {
                outward.push(hit);
            }
        }
    }

    // The planner's: what its words swept, and the documents it named,
    // read whole (each under the caller's reach): never weighed for the
    // question's words, only ever beside what they chose.
    let ids_hydrated = by_ids.wiki.len() + by_ids.board.len() + by_ids.asks.len() + by_ids.outcomes.len() + by_ids.rules.len();
    let mut planned_id_keys: HashSet<String> = HashSet::new();
    let mut replacement_keys: HashSet<String> = HashSet::new();
    {
        let mut lists = CuratedLists { wiki: &mut wiki, board: &mut board, asks: &mut asks, outcomes: &mut outcomes, rules: &mut rules };
        lists.join(planned_swept);
        planned_id_keys.extend(lists.join(by_ids));
    }
    // What of it a newer document supersedes, where the caller reaches
    // that one too: never left out, demoted in an answer about now and
    // annotated always. About now, the newer documents themselves are
    // read besides (always eligible), so what replaced it is there.
    // Only what was found is looked up, each followed along its chain to
    // the newest document the caller reaches (`A -> B -> C`: `C`).
    let superseded: HashMap<String, pill_record::Superseded> = if wiki.is_empty() && asks.is_empty() && outcomes.is_empty() {
        HashMap::new()
    } else {
        let reach = prep.reach.clone();
        let doc_ids: Vec<String> = asks.iter().map(|h| format!("ask:{}", h.id)).chain(outcomes.iter().map(|h| format!("outcome:{}", h.id))).collect();
        let pages: Vec<(ProjectId, String)> = wiki.iter().filter_map(|h| Some((h.project.clone()?, h.slug.clone()))).collect();
        match record.read(move |store| ask_sight::superseded_for(store, &reach, &doc_ids, &pages)).await {
            Ok(read) => {
                let superseded = superseded_keys(read);
                // An ask's or an outcome's hit says what replaced it, as its
                // evidence does.
                mark_replaced(&superseded, &mut asks, &mut outcomes);
                superseded
            }
            Err(why) => {
                eprintln!("pill-hub: Memory could not read what is superseded: {why}");
                HashMap::new()
            }
        }
    };
    if mode == AsOf::Current && !superseded.is_empty() {
        let found_keys = wiki
            .iter()
            .map(|h| wiki_key("wiki", h))
            .chain(asks.iter().map(|h| format!("ask:{}", h.id)))
            .chain(outcomes.iter().map(|h| format!("outcome:{}", h.id)));
        let (mut newer, mut planners_newer): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        for key in found_keys {
            if let Some(by) = superseded.get(&key) {
                let list = if lexical_keys.contains(&key) { &mut newer } else { &mut planners_newer };
                if !list.contains(&by.by) {
                    list.push(by.by.clone());
                }
            }
        }
        newer.truncate(REPLACEMENTS_MOST);
        planners_newer.retain(|by| !newer.contains(by));
        planners_newer.truncate(REPLACEMENTS_MOST);
        let (read, planners_read) = tokio::join!(curated_by_ids(record, &prep.reach, &newer, range), curated_by_ids(record, &prep.reach, &planners_newer, range));
        replacement_keys.extend(CuratedLists { wiki: &mut wiki, board: &mut board, asks: &mut asks, outcomes: &mut outcomes, rules: &mut rules }.join(read));
        planned_id_keys.extend(CuratedLists { wiki: &mut wiki, board: &mut board, asks: &mut asks, outcomes: &mut outcomes, rules: &mut rules }.join(planners_read));
    }

    // A broad question about what went on lately that found little live
    // work by its words: the newest work besides, so the answer is never
    // nothing (or only month-old archives) when work went on minutes ago.
    // A question of one topic word or none besides the projects it names
    // (`what happened today?`, `what's new in Pill?`, `what's the latest?`)
    // always is: any old line with that word is no answer to it.
    let mut recent_threads: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut recent_board: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut recent_outward: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let topic_words = named.as_ref().map_or(words.len(), |broad| broad.topic_words);
    if is_broad && (topic_words <= 1 || live_in_scope < RECENT_WHEN_FEWER) {
        let (who, asked) = (actor.clone(), filter.clone());
        let scope = record.read(move |store| Ok(store.recall_scope(&who, &asked))).await.map_err(|err| err.to_string())?.map_err(|why| why.to_string())?;
        // Held to the projects it names, so a busier project never crowds
        // out the one asked about; never wider than its scope.
        let scope = narrowed(&scope, named_projects);
        let (more_threads, more_board) = recent_activity(record, actor, question, filter, &scope, range, RECENT_MOST).await?;
        // And the newest outward actions it may see, straight from the
        // record.
        let (who, asked, within) = (actor.clone(), filter.clone(), *range);
        let more_outward = record
            .read(move |store| Ok(outward_hits(store, &who, "", &asked, &scope, &within, RECENT_MOST, OutwardMatch::Recent)))
            .await
            .map_err(|err| err.to_string())?
            .unwrap_or_else(|why| {
                eprintln!("pill-hub: Memory could not read the newest outward actions: {why}");
                Vec::new()
            });
        for hit in more_outward {
            if !outward.iter().any(|h| h.id == hit.id) {
                recent_outward.insert(outward.len());
                outward.push(hit);
            }
        }
        for hit in more_threads {
            if !threads.iter().any(|h| h.thread == hit.thread) {
                recent_threads.insert(threads.len());
                threads.push(hit);
            }
        }
        for hit in more_board {
            if !board.iter().any(|h| h.project == hit.project && h.thread_seq == hit.thread_seq) {
                recent_board.insert(board.len());
                board.push(hit);
            }
        }
    }

    let now = with.now;
    let mut pool: Vec<Evidence> = Vec::new();
    for (index, hit) in transcripts.iter().enumerate() {
        // The question itself, asked before: no evidence of its answer, and
        // never in the newest places.
        if echoes(&hit.hit.text, question) {
            continue;
        }
        let mut one = Evidence::new(&hit.who, source_words(&hit.source.label), hit.hit.at, now, &hit.hit.text, "transcript", &words);
        one.thread = Some(hit.hit.thread.clone());
        one.project = hit.project.clone();
        one.seq = Some(hit.hit.seq);
        one.index = index;
        pool.push(one);
    }
    for (index, hit) in memories.iter().enumerate() {
        let text = strip_label(&hit.snippet, &hit.source.label);
        let mut one = Evidence::new(&speaker_words(&hit.speaker, &hit.contact.name), source_words(&hit.source.label), hit.at, now, text, "memory", &words);
        one.thread = Some(hit.thread.clone());
        one.project = hit.project.clone();
        one.index = index;
        pool.push(one);
    }
    for (index, hit) in threads.iter().enumerate() {
        // The asking thread's own registration is no evidence for it (as
        // `recent_activity` leaves it out): registered from its first
        // message, it is often the question itself, and would lead.
        if matches!(actor, Actor::Thread { thread } if *thread == hit.thread) {
            continue;
        }
        // A registration that only asks the question again is no evidence.
        if echoes(&hit.matched.short_desc, question) || echoes(&hit.matched.title, question) {
            continue;
        }
        let text = format!("{}: {}", hit.matched.title, strip_label(&hit.snippet, &hit.source.label));
        let mut one = Evidence::new("Work registry", source_words(&hit.source.label), hit.matched.at, now, &text, "registry", &words);
        one.thread = Some(hit.thread.clone());
        one.project = hit.project.clone();
        one.index = index;
        one.recent = recent_threads.contains(&index);
        pool.push(one);
    }
    for (index, hit) in board.iter().enumerate() {
        if echoes(&hit.text, question) {
            continue;
        }
        let who = format!("@{} (Board: {} #{})", hit.handle, hit.channel, hit.seq);
        let mut one = Evidence::new(&who, &format!("Project: {}", hit.project_name), hit.at, now, &hit.text, "board", &words);
        one.index = index;
        one.project = Some(hit.project.clone());
        one.recent = recent_board.contains(&index);
        one.board = Some(json!({ "project": hit.project, "channel": hit.channel, "seq": hit.seq, "thread_seq": hit.thread_seq }));
        pool.push(one);
    }
    for (index, hit) in wiki.iter().enumerate() {
        let snippet = strip_label(&hit.snippet, &hit.source.label);
        let text = if snippet.is_empty() { format!("{}: {}", hit.title, hit.summary) } else { format!("{}: {}", hit.title, snippet) };
        let whose = if hit.contact.is_some() { format!("{}'s contact wiki", hit.project_name) } else { format!("Project: {}", hit.project_name) };
        let mut one = Evidence::new(&format!("Wiki: {}", hit.slug), &whose, hit.updated_at, now, &text, "wiki", &words);
        one.index = index;
        one.project = hit.project.clone();
        one.wiki = Some(match (&hit.project, &hit.contact) {
            (None, Some(contact)) => json!({ "contact": contact, "slug": hit.slug }),
            _ => json!({ "project": hit.project, "slug": hit.slug }),
        });
        pool.push(one);
    }
    for (index, hit) in sessions.iter().enumerate() {
        let label = hit.pointer("/attribution/label").and_then(Value::as_str).unwrap_or("[Past session]");
        let title = hit.get("title").and_then(Value::as_str).unwrap_or_default();
        let snippet = hit.get("snippet").and_then(Value::as_str).unwrap_or_default();
        let at = hit.get("changed").and_then(Value::as_i64).unwrap_or_default();
        let text = format!("{title}: {}", strip_label(snippet, label));
        let mut one = Evidence::new("Past session", source_words(label), at, now, &text, "session", &words);
        one.said = one_line(strip_label(snippet, label));
        one.index = index;
        one.session = hit.get("session").cloned();
        one.project = hit.get("project").and_then(Value::as_str).and_then(|p| ProjectId::parse(p).ok());
        pool.push(one);
    }
    for (index, hit) in rules.iter().enumerate() {
        // Said by a member, or written down by a thread that learned it.
        let who = match (hit.learned, &hit.project) {
            (false, _) => "Member",
            (true, Some(_)) => "Project rule",
            (true, None) => "Workspace rule",
        };
        let held = hit.role_name.as_ref().map(|role| format!(", role: {role}")).unwrap_or_default();
        let source = match &hit.project_name {
            Some(name) => format!("Project: {name} (rule{held})"),
            None if held.is_empty() => "Standing rule".to_owned(),
            None => format!("Standing rule (role: {})", hit.role_name.as_deref().unwrap_or_default()),
        };
        let mut one = Evidence::new(who, &source, hit.at, now, &hit.text, "rule", &words);
        one.index = index;
        one.project = hit.project.clone();
        one.rule = Some(json!({ "id": hit.id, "project": hit.project, "role": hit.role_name }));
        pool.push(one);
    }
    for (index, hit) in roles.iter().enumerate() {
        let source = match &hit.project_name {
            Some(name) => format!("Project: {name} (role)"),
            None => "Workspace (role)".to_owned(),
        };
        let who = if hit.project.is_some() { "Project role" } else { "Workspace role" };
        let mut one = Evidence::new(who, &source, hit.at, now, &format!("{}: {}", hit.name, hit.text), "role", &words);
        one.index = index;
        one.project = hit.project.clone();
        one.role = Some(json!({ "id": hit.id, "project": hit.project, "name": hit.name }));
        pool.push(one);
    }
    for (index, hit) in outward.iter().enumerate() {
        // Whose work it is says the reach its answer is written under: its
        // project's (or none, outside projects), never the thread that
        // recorded it, which may be gone.
        let source = match &hit.project_name {
            Some(name) => format!("Project: {name}"),
            None => "Workspace".to_owned(),
        };
        let mut one = Evidence::new(&format!("Outward: {}", hit.kind), &source, hit.updated_at, now, &hit.line(), "outward", &words);
        one.index = index;
        one.thread = None;
        one.project = hit.project.clone();
        one.recent = recent_outward.contains(&index);
        one.outward = Some(json!({ "id": hit.id, "project": hit.project, "thread": hit.thread, "kind": hit.kind, "status": hit.status }));
        pool.push(one);
    }
    // The curated tier's own: an answered ask whole (its questions and the
    // answers given), an outcome, a page's chunks that say the words.
    for (index, hit) in asks.iter().enumerate() {
        // An ask a Hive thread alone answered is an agent's claim: said so,
        // and weighed as a board post is, below a wiki page; never as the
        // owner's ruling.
        let hive = hit.answered_by.as_deref() != Some("owner");
        let (who, what) = if hive { ("Hive (ask answer)", "Hive answer") } else { ("Owner (answered ask)", "answered ask") };
        let source = match (&hit.project_name, hit.source.context == SessionContext::MessageAssistant) {
            (Some(name), _) => format!("Project: {name} ({what})"),
            (None, true) => format!("Your assistant ({what})"),
            (None, false) => format!("Outside projects ({what})"),
        };
        let mut one = Evidence::new(who, &source, hit.at, now, &format!("{}: {}", hit.title, hit.text), "ask", &words);
        let short = cut(&one.text, CURATED_SNIPPET_MOST);
        one.give_whole(&format!("{}\n{}", hit.title, hit.text));
        one.short = Some(short);
        one.hive = hive;
        if hive {
            one.authority = curated_authority("board");
        }
        one.index = index;
        one.project = hit.project.clone();
        one.thread = hit.thread.clone();
        one.ask = Some(json!({ "id": hit.id, "project": hit.project, "answered_by": hit.answered_by }));
        pool.push(one);
    }
    for (index, hit) in outcomes.iter().enumerate() {
        let source = match &hit.project_name {
            Some(name) => format!("Project: {name} (outcome)"),
            None => "Outcome".to_owned(),
        };
        let mut one = Evidence::new("Outcome", &source, hit.at, now, &hit.text, "outcome", &words);
        one.index = index;
        one.project = hit.project.clone();
        one.outcome = Some(json!({ "id": hit.id, "project": hit.project }));
        pool.push(one);
    }
    for (index, hit) in pages.iter().enumerate() {
        let source = match &hit.project_name {
            Some(name) => format!("Project: {name} (page)"),
            None => "Page".to_owned(),
        };
        let mut one = Evidence::new(&format!("Page: {}", hit.title), &source, hit.at, now, &format!("{}: {}", hit.title, hit.text), "page", &words);
        let short = cut(&one.text, CURATED_SNIPPET_MOST);
        one.give_whole(&format!("{}\n{}", hit.title, hit.text));
        one.short = Some(short);
        one.index = index;
        one.project = hit.project.clone();
        one.thread = hit.thread.clone();
        one.page = Some(json!({ "id": hit.id, "project": hit.project }));
        pool.push(one);
    }
    // The curated documents that replace one found (always eligible), those
    // the planner named, and what supersedes each piece.
    for one in &mut pool {
        if let Some(key) = hit_key(one) {
            one.replacement = replacement_keys.contains(&key);
            one.planned_id = planned_id_keys.contains(&key);
            one.superseded = superseded.get(&key).cloned();
        }
    }
    // Near-identical past sessions are one thing said often: one stands
    // for them all, with how often and over what time.
    collapse_archive(&mut pool, mode);
    // Each word weighed by how rare it is in past sessions where their
    // counts tell the words apart (by its length where not: then no word
    // tells much, `max_word` 0), and each piece by the words it holds and
    // its kind's authority.
    let (weights, max_word) = weights_for(&words, docs.as_ref());
    let (weights, max_word) = tempered(weights, max_word, &temporal);
    // Weighed by the question's own words alone: the planner's never add to
    // it. What the planner's words say of a piece is counted apart, each
    // weighing as the lightest of the question's, for what it may bring in
    // beside ([`planner_rescues`]).
    let plan_weight = {
        let lightest = weights.values().copied().fold(f64::INFINITY, f64::min);
        if lightest.is_finite() && lightest > 0.0 { lightest } else { 1.0 }
    };
    for one in &mut pool {
        weigh_both(one, &words, &weights, &plan_words, plan_weight);
        if only_when(one, &non_temporal, &temporal, time_hint.as_ref()) {
            one.matched = 0;
            one.idf_score = 0.0;
            one.best_word = 0.0;
        }
    }
    // A document that replaces one found weighs as well as most that bear
    // on the question, whatever words it holds.
    let top = pool.iter().map(|e| e.idf_score).fold(0.0, f64::max);
    for one in pool.iter_mut().filter(|e| e.replacement) {
        one.idf_score = one.idf_score.max(0.6 * top);
    }
    // What the question's own words choose, from what they found alone;
    // then, beside it and never in its place, the planner's best few.
    let lexical: Vec<Evidence> = pool.iter().filter(|e| !planner_only(e)).cloned().collect();
    let mut evidence = evidence_tiered(lexical, words.len(), EVIDENCE_MOST.min((limit as usize).max(4) * 2), max_word, mode);
    let rescued = planner_rescues(&pool, &evidence, plan_words.len(), mode, time_hint.as_ref().filter(|_| !temporal.is_empty()));
    if !rescued.is_empty() {
        evidence.extend(rescued);
        evidence.sort_by_key(|p| std::cmp::Reverse(p.at));
    }
    // What was chosen, given whole where it pays: the best wiki pages, the
    // best past sessions as passages; then all of it held to the budget.
    hydrate(record, with, &mut evidence, &words, &plan_words, mode).await;
    within_budget(&mut evidence);

    let lines: Vec<String> = evidence.iter().map(Evidence::line).collect();
    let mut answer = match (lines.is_empty(), range.is_always()) {
        (false, _) => lines.join("\n"),
        (true, true) => "Nothing in memory matches that.".to_string(),
        (true, false) => "Nothing in memory matches that in that time range.".to_string(),
    };
    let mut synthesized_by = "snippets".to_string();
    let mut synthesis_error: Option<String> = None;
    // Whether its model was stopped at the caller's budget: said to a
    // thread as it is, no provider named.
    let mut late = false;
    if let (Some(decider), false) = (with.decider, evidence.is_empty()) {
        // Written only by a model whose account reaches everything the
        // evidence is (and the caller is); none such: the evidence itself.
        // As long as it takes: Memory's answer is never cut off while it is
        // being written (only a provider that stalls is given up on, and
        // the next tried), but for a caller whose harness gives up on a
        // tool sooner (`crate::recall_budget`). Whenever it is not written,
        // why is said.
        let failed = match synthesis_reach(record, actor, &evidence).await? {
            Some(required) => {
                let items: Vec<Value> = evidence.iter().enumerate().map(|(n, e)| e.wire(n + 1)).collect();
                // A question about then that asks how things went over time
                // is sent its evidence oldest first; what is given back
                // stays newest first.
                let timeline = mode == AsOf::Historical && crate::calendar::is_timeline(question);
                let now = when(with.now);
                let writing = decider.synthesize_ordered(question, &now, mode.as_str(), &items, &required, timeline);
                // A caller with a budget (`crate::recall_budget`): its model
                // stopped near the budget's end, the evidence the answer.
                let written = match crate::recall_budget::RecallBudget::current() {
                    Some(budget) => tokio::time::timeout_at(budget.synthesis_by(), writing).await.map_err(|_| budget),
                    None => Ok(writing.await),
                };
                match written {
                    Ok(Ok(Some(written))) => {
                        answer = written.text;
                        synthesized_by = written.by;
                        None
                    }
                    Ok(Ok(None)) => Some(SYNTHESIS_NO_MODEL.to_owned()),
                    Ok(Err(why)) if why.trim().is_empty() => Some("the model gave no answer and said no reason".to_owned()),
                    Ok(Err(why)) => Some(why),
                    Err(budget) => {
                        late = true;
                        Some(format!("{SYNTHESIS_LATE} (under the {} s this thread's harness waits on a tool)", budget.ceiling.as_secs()))
                    }
                }
            }
            None => Some(SYNTHESIS_NO_REACH.to_owned()),
        };
        {
            if let Some(why) = failed {
                // A thread is never told a provider's address, an account's
                // name or what a provider answered: the hub's log is.
                synthesis_error = Some(match actor {
                    Actor::Member { .. } => why,
                    _ if late => {
                        eprintln!("pill-hub: Memory's answer was not written within its caller's budget, the evidence is the answer: {why}");
                        why
                    }
                    _ => {
                        eprintln!("pill-hub: Memory's answer was not written, the evidence is the answer: {why}");
                        SYNTHESIS_UNAVAILABLE.to_owned()
                    }
                });
            }
        }
    }

    // What is given back besides is what the answer was drawn from: a hit
    // that bears on too little of the question is no source of it.
    let chosen = |kind: &str| -> std::collections::HashSet<usize> { evidence.iter().filter(|e| e.kind == kind).map(|e| e.index).collect() };
    let (in_memories, in_threads, in_sessions, in_transcripts) = (chosen("memory"), chosen("registry"), chosen("session"), chosen("transcript"));
    let (in_board, in_wiki, in_rules, in_roles) = (chosen("board"), chosen("wiki"), chosen("rule"), chosen("role"));
    let (in_asks, in_outcomes, in_pages) = (chosen("ask"), chosen("outcome"), chosen("page"));
    let mut asks: Vec<CuratedFound> = asks.into_iter().enumerate().filter(|(i, _)| in_asks.contains(i)).map(|(_, hit)| hit).collect();
    let mut outcomes: Vec<CuratedFound> = outcomes.into_iter().enumerate().filter(|(i, _)| in_outcomes.contains(i)).map(|(_, hit)| hit).collect();
    let mut pages: Vec<PageHit> = pages.into_iter().enumerate().filter(|(i, _)| in_pages.contains(i)).map(|(_, hit)| hit).collect();
    let in_outward = chosen("outward");
    let mut outward: Vec<OutwardHit> = outward.into_iter().enumerate().filter(|(i, _)| in_outward.contains(i)).map(|(_, hit)| hit).collect();
    let mut rules: Vec<RuleHit> = rules.into_iter().enumerate().filter(|(i, _)| in_rules.contains(i)).map(|(_, hit)| hit).collect();
    let mut roles: Vec<RoleHit> = roles.into_iter().enumerate().filter(|(i, _)| in_roles.contains(i)).map(|(_, hit)| hit).collect();
    let mut board: Vec<BoardHit> = board.into_iter().enumerate().filter(|(i, _)| in_board.contains(i)).map(|(_, hit)| hit).collect();
    let mut wiki: Vec<WikiHit> = wiki.into_iter().enumerate().filter(|(i, _)| in_wiki.contains(i)).map(|(_, hit)| hit).collect();
    let mut memories: Vec<MemoryHit> = memories.into_iter().enumerate().filter(|(i, _)| in_memories.contains(i)).map(|(_, hit)| hit).collect();
    let mut threads: Vec<RegistryHit> = threads.into_iter().enumerate().filter(|(i, _)| in_threads.contains(i)).map(|(_, hit)| hit).collect();
    let mut sessions: Vec<Value> = sessions.into_iter().enumerate().filter(|(i, _)| in_sessions.contains(i)).map(|(_, hit)| hit).collect();
    let mut transcripts: Vec<TranscriptHit> = transcripts.into_iter().enumerate().filter(|(i, _)| in_transcripts.contains(i)).map(|(_, hit)| hit).collect();
    let mut sources: Vec<Value> = Vec::new();
    let all_sources = transcripts
        .iter()
        .map(|h| &h.source)
        .chain(memories.iter().map(|h| &h.source))
        .chain(threads.iter().map(|h| &h.source))
        .chain(board.iter().map(|h| &h.source))
        .chain(wiki.iter().map(|h| &h.source))
        .chain(rules.iter().map(|h| &h.source))
        .chain(roles.iter().map(|h| &h.source))
        .chain(asks.iter().map(|h| &h.source))
        .chain(outcomes.iter().map(|h| &h.source))
        .chain(pages.iter().map(|h| &h.source))
        .chain(outward.iter().map(|h| &h.source));
    for source in all_sources {
        let value = serde_json::to_value(source).unwrap_or(Value::Null);
        if !sources.contains(&value) {
            sources.push(value);
        }
    }
    for hit in &sessions {
        if let Some(value) = hit.get("attribution").cloned() {
            if !sources.contains(&value) {
                sources.push(value);
            }
        }
    }
    let limit = limit as usize;
    memories.truncate(limit);
    threads.truncate(limit);
    sessions.truncate(limit);
    transcripts.sort_by_key(|t| std::cmp::Reverse(t.hit.at));
    transcripts.truncate(limit);
    board.sort_by_key(|hit| std::cmp::Reverse(hit.at));
    board.truncate(limit);
    wiki.truncate(limit);
    rules.truncate(limit);
    roles.truncate(limit);
    asks.truncate(limit);
    outcomes.truncate(limit);
    pages.truncate(limit);
    outward.truncate(limit);
    let mut out = json!({
        "question": question,
        "answer": answer,
        "synthesized_by": synthesized_by,
        "as_of": mode.as_str(),
        "evidence": evidence,
        "sources": sources,
        "memories": memories,
        "threads": threads,
        "sessions": with_session_previews(sessions),
        "transcripts": transcripts,
        "board": board,
        "wiki": wiki,
        "rules": rules,
        "roles": roles,
        "asks": asks,
        "outcomes": outcomes,
        "pages": pages,
        "outward": outward,
    });
    // How the planner went is the member's to see alone: never a
    // thread's, raw output and snippets included.
    if matches!(actor, Actor::Member { .. }) {
        out["planner_used"] = json!(planned.as_ref().is_some_and(|outcome| outcome.plan.is_some()));
        out["planner_ms"] = json!(planned.as_ref().map(|outcome| outcome.ms));
        out["planner_skipped"] = json!(planned.as_ref().and_then(|outcome| outcome.skipped));
        out["planner_terms_added"] = json!(plan_words.len());
        out["planner_ids_hydrated"] = json!(ids_hydrated);
    }
    if let Some(why) = synthesis_error {
        out["synthesis_error"] = json!(why);
    }
    redact_raw_hits(&mut out);
    Ok(out)
}

/// A task stopped when its handle is dropped: Memory's planner never
/// outlives the answer it was for.
struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The arrays of hits a search or an answer gives beside its evidence.
const RAW_HIT_ARRAYS: &[&str] = &["memories", "threads", "sessions", "transcripts", "board", "wiki", "rules", "roles", "asks", "outcomes", "pages", "outward"];
/// The fields of a hit that hold what was said or written: never an id, a
/// path, a label or a time.
const RAW_TEXT_FIELDS: &[&str] = &["text", "snippet", "summary", "title", "short_desc", "first", "said", "preview"];

/// The raw hits made as safe as the evidence: what each says, at any
/// depth (a thread's timeline, a session's preview), with its secrets
/// redacted ([`pill_record::redact::secrets`]), as the curated tier is
/// indexed and the evidence given. Ids, paths, labels and times are kept,
/// so every hit still opens with `recall_read`.
fn redact_raw_hits(out: &mut Value) {
    for key in RAW_HIT_ARRAYS {
        if let Some(hits) = out.get_mut(*key) {
            redact_text_fields(hits);
        }
    }
}

fn redact_text_fields(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            // A hit's label, which its snippet starts with: kept as it is.
            let label = ["source", "attribution"].iter().find_map(|key| fields.get(*key)?.get("label")?.as_str()).map(str::to_owned);
            for (key, field) in fields.iter_mut() {
                match field {
                    Value::String(text) if key == "snippet" => {
                        if let Some(safe) = redact_snippet(text, label.as_deref()) {
                            *text = safe;
                        }
                    }
                    Value::String(text) if RAW_TEXT_FIELDS.contains(&key.as_str()) => {
                        redact_text(text);
                    }
                    Value::Object(_) | Value::Array(_) => redact_text_fields(field),
                    _ => {}
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_text_fields),
        _ => {}
    }
}

/// A search hit's snippet with its secrets redacted, its search marks
/// notwithstanding ([`redact_marked`]); its leading label (`[Board: …]`,
/// `[Past session (…)]`) kept as it is. `None` where it holds none.
fn redact_snippet(text: &str, label: Option<&str>) -> Option<String> {
    let (label, said) = match label {
        Some(label) if !label.is_empty() && text.starts_with(label) => text.split_at(label.len()),
        _ => ("", text),
    };
    match redact_marked(said) {
        std::borrow::Cow::Owned(safe) => Some(format!("{label}{safe}")),
        std::borrow::Cow::Borrowed(_) => None,
    }
}

/// `text` with its secrets redacted ([`pill_record::redact::secrets`]),
/// where a search marked the words it found (`my [password]: hunter22`,
/// `-----BEGIN [RSA PRIVATE KEY]-----`): the marks split what names a
/// secret from its value, so they are taken out to look. Where a secret is
/// found, the redacted text is given without its marks; else `text` as it
/// was, its marks kept. A mark already made (`[redacted token]`) stays.
fn redact_marked(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('[') {
        let unmarked = unmark(text);
        if unmarked != text {
            if let std::borrow::Cow::Owned(safe) = pill_record::redact::secrets(&unmarked) {
                return std::borrow::Cow::Owned(safe);
            }
        }
    }
    pill_record::redact::secrets(text)
}

/// `text` without a search's marks: each `[…]` of words, digits, spaces,
/// `_` and `-` alone (`[password]`, `[RSA PRIVATE KEY]`, `[4111 1111]`)
/// made its words; a redaction's own (`[redacted …]`) and any other
/// bracket kept.
fn unmark(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        // Read up to the first character no mark holds: linear however
        // many brackets open and never close.
        let inner_len = after.find(|c: char| !(c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'))).unwrap_or(after.len());
        let inner = &after[..inner_len];
        if inner_len > 0 && after[inner_len..].starts_with(']') && !inner.starts_with("redacted") {
            out.push_str(inner);
            rest = &after[inner_len + 1..];
        } else {
            out.push('[');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// A synthesized answer without the evidence and hits it was drawn from:
/// the question, the answer, who wrote it and its sources.
fn compact_answer(mut out: Value) -> Value {
    let mut take = |key: &str| out.get_mut(key).map(Value::take).unwrap_or(Value::Null);
    json!({
        "question": take("question"),
        "answer": take("answer"),
        "synthesized_by": take("synthesized_by"),
        "sources": take("sources"),
    })
}

/// What a caller with a budget (`crate::recall_budget`) is told when its
/// answer's model was stopped near the budget's end.
pub const SYNTHESIS_LATE: &str = "memory's answer was not written in time for this caller; returned matching snippets instead: recall_read the sources for more";

/// What a thread is told when its answer could not be written.
pub const SYNTHESIS_UNAVAILABLE: &str = "memory synthesis was unavailable; returned matching snippets instead: recall_read the sources for more";

/// The reach an answer's model must cover: the asking thread's own, and
/// for any caller each piece of evidence's besides (each live thread's
/// whole reach, each past session's project and folder, each Board post's
/// and Wiki page's project; a removed thread's as it was left). `None`
/// when one cannot be told (a thread the record never had, or the asking
/// thread gone): then no model writes it.
async fn synthesis_reach(record: &Record, actor: &Actor, evidence: &[Evidence]) -> Result<Option<Vec<pill_proto::Reaching>>, String> {
    // A past session is its project's work and its folder's both.
    let folder_of = |e: &Evidence| -> Option<(NodeId, String)> {
        let session = e.session.as_ref()?;
        Some((NodeId::parse(session.get("node")?.as_str()?).ok()?, session.get("source")?.as_str()?.to_owned()))
    };
    // A workspace rule or role is in every thread's opening already: no
    // reach to write it under. A project's is its project's work.
    let items: Vec<ReachItem> = evidence
        .iter()
        .filter(|e| !(matches!(e.kind, "rule" | "role" | "rule_index") && e.project.is_none() && e.thread.is_none()))
        .map(|e| (e.thread.clone(), e.project.clone(), folder_of(e)))
        .collect();
    reach_required(record, actor, items).await
}

/// What a piece of Memory's work is, for the reach a model must have to
/// be sent it: its thread, its project, and a past session's node and
/// folder.
pub(crate) type ReachItem = (Option<ThreadId>, Option<ProjectId>, Option<(NodeId, String)>);

/// The reach a model's account must cover to be sent `items` for `actor`
/// (each a thread, a project and a past session's folder), read in one
/// read of the record ([`reach_required_in`]). Memory's answer
/// ([`synthesis_reach`]), its planner and its curated enrichment
/// ([`crate::recall_plan`]) are held to it alike.
pub(crate) async fn reach_required(record: &Record, actor: &Actor, items: Vec<ReachItem>) -> Result<Option<Vec<pill_proto::Reaching>>, String> {
    let who = actor.clone();
    record.read(move |store| reach_required_in(store, &who, &items)).await.map_err(|err| err.to_string())
}

/// [`reach_required`] within a read already open: a thread's own reach
/// where a thread asks (a live one: an asking thread that is gone is
/// `None`), and each item's besides: its thread's whole reach, read removed
/// or not ([`crate::reach::reaching_any`]: a removed thread's row and its
/// parents' are kept, so its own project, its parents', its root's and any
/// sealed compartment of theirs still hold), and the item's own project's
/// work where none of that thread's sides is in it (an ask about another
/// project's item); else its project's work; and its folder's project's.
/// `None` where an item's thread is one the record never had: then no model
/// may be sent it. A workspace rule or role is in every thread's opening
/// already, and is left out by the caller.
pub(crate) fn reach_required_in(store: &pill_record::SqliteStore, who: &Actor, items: &[ReachItem]) -> Result<Option<Vec<pill_proto::Reaching>>, pill_record::StoreError> {
    let mut required: Vec<pill_proto::Reaching> = Vec::new();
    // A thread's own reach, and each piece of the evidence's besides:
    // what it found may be stored somewhere sealed it can see, and that
    // is never written by a model that does not reach it.
    if let Actor::Thread { thread } = who {
        match store.find::<pill_proto::Thread>(thread.as_str())? {
            Some(row) => required.push(crate::reach::reaching(store, &row)?),
            None => return Ok(None),
        }
    }
    for (thread, project, folder) in items {
        let mut reachings = Vec::new();
        match thread {
            Some(thread) => {
                let Some(row) = store.find_any_thread(thread.as_str())? else {
                    return Ok(None);
                };
                let reaching = crate::reach::reaching_any(store, &row)?;
                // Whose the item is besides, where its thread's work is
                // not in that project (an ask about another project's
                // item): held to both.
                let elsewhere = project.as_ref().filter(|p| reaching.sides().all(|side| side.project.as_ref() != Some(*p)));
                reachings.push(reaching);
                if let Some(project) = elsewhere {
                    reachings.push(crate::reach::of_work(store, Some(project))?);
                }
            }
            None => reachings.push(crate::reach::of_work(store, project.as_ref())?),
        }
        if let Some((node, source)) = folder {
            let refused = |why| pill_record::StoreError::Refused(Box::new(why));
            let (folder_project, _) = store.source_project_tag(node, source).map_err(refused)?;
            reachings.push(crate::reach::of_work(store, folder_project.as_ref())?);
        }
        for reaching in reachings {
            if !required.contains(&reaching) {
                required.push(reaching);
            }
        }
    }
    if required.is_empty() {
        required.push(pill_proto::Reaching::work(Default::default()));
    }
    Ok(Some(required))
}

/// [`evidence_weighed`], the heaviest word weighed as the heaviest any
/// piece holds.
#[cfg(test)]
fn evidence_of(pool: Vec<Evidence>, words: usize, most: usize) -> Vec<Evidence> {
    let max_word = pool.iter().map(|e| e.best_word).fold(0.0, f64::max);
    evidence_weighed(pool, words, most, max_word)
}

/// The evidence an answer is drawn from, newest first, `most` at most:
/// only what bears on the question where any does, else the best there
/// is. A piece bears on it when it was brought in as the newest activity
/// (`recent`), holds enough of its words ([`enough_of`], of six at most,
/// so a long question never asks one line for half of it), or holds
/// nearly half the weight the best piece does ([`word_weights`]: one rare
/// word of a long question can be enough); never by one word of three or
/// more that tells little (under a third of `max_word`, the heaviest
/// word's weight). A standing rule or a role takes a place only holding two
/// of the words (one of a one-word question) or the rarest (or nearly the
/// rarest) of them, where the words' weights tell them apart: never one
/// that shares a word in passing.
///
/// Of what bears on it, the newest (a third, so a correction just made on
/// the topic is always there), then the most relevant: the weight it holds
/// times its kind's authority ([`authority_of`]), then most words, then
/// newest.
///
/// One group of kinds that are not what was said ([`cap_group`]: a wiki's
/// many pages, rules and roles together, say) takes at most
/// [`MAX_PER_NON_SESSION_KIND`] places while other eligible evidence waits,
/// of them half at most as the newest, so its newest never take the places
/// of its most relevant; more only where nothing else is left to fill the
/// places, so never fewer than `most` come back where that many are
/// eligible.
///
/// Live evidence (what was said, stored, registered, posted, written in a
/// wiki, set down as a rule or a role) is never drowned out by imported
/// past sessions: where any that holds at least half the weight of the
/// best past session is eligible, past sessions take at most
/// [`ARCHIVE_SHARE_TENTHS`] tenths of `most`, and only fill more where too
/// little live evidence is left to fill the rest. Live pieces that only
/// brush the question never hold back a past session on it.
#[cfg(test)]
fn evidence_weighed(mut pool: Vec<Evidence>, words: usize, most: usize, max_word: f64) -> Vec<Evidence> {
    if most == 0 {
        return Vec::new();
    }
    pool.sort_by_key(|p| std::cmp::Reverse(p.at));
    let eligible = eligible_of(&pool, words, max_word);
    let chosen = pick_places(&pool, eligible, most, Places { curated: 0, archive: 0, archive_tenths: ARCHIVE_SHARE_TENTHS, newest: true, span: None });
    chosen.into_iter().map(|i| pool[i].clone()).collect()
}

/// Of a pool sorted newest first, what bears on the question
/// ([`evidence_weighed`]): where none does, the best there is.
fn eligible_of(pool: &[Evidence], words: usize, max_word: f64) -> Vec<usize> {
    let enough = enough_of(words.min(FIRST_PASS_MOST));
    let max_idf = pool.iter().map(|e| e.idf_score).fold(0.0, f64::max);
    let ruled = |e: &Evidence| !matches!(e.kind, "rule" | "role") || e.matched >= words.clamp(1, 2) || (max_word > 0.0 && e.best_word >= 0.9 * max_word);
    let passing = |e: &Evidence| words >= 3 && e.matched == 1 && max_word > 0.0 && e.best_word < 0.35 * max_word;
    // Weight bears only where the words' weights tell them apart.
    let bears = |e: &Evidence| e.matched >= enough || (max_word > 0.0 && max_idf > 0.0 && e.idf_score >= 0.45 * max_idf);
    let bearing: Vec<usize> = (0..pool.len()).filter(|&i| pool[i].recent || pool[i].replacement || (ruled(&pool[i]) && !passing(&pool[i]) && bears(&pool[i]))).collect();
    if bearing.is_empty() {
        (0..pool.len()).filter(|&i| ruled(&pool[i])).collect()
    } else {
        bearing
    }
}

/// The authority of a curated kind for its reserved places
/// ([`evidence_tiered`]): what the owner set down or answered above what a
/// project keeps, a page (a claim, not a decision) and a role last.
fn curated_authority(kind: &str) -> f64 {
    match kind {
        "rule" => 1.5,
        "ask" => 1.45,
        "wiki" => 1.35,
        "outcome" => 1.3,
        "board" => 1.2,
        "page" => 1.15,
        "role" => 1.1,
        _ => 1.0,
    }
}

/// How [`pick_places`] shares its places out.
#[derive(Clone, Copy, Debug)]
struct Places {
    /// Places first for the curated tier's best.
    curated: usize,
    /// Places next for the archive's best (a question about another time).
    archive: usize,
    /// Past sessions' most, in tenths, while live evidence is there.
    archive_tenths: usize,
    /// The newest third first (a question about now).
    newest: bool,
    /// For a question about another time, of so many words: places next
    /// for the earliest and the latest piece that bear on it strongly, so a
    /// run of hits from one week never crowds out where it began or how it
    /// ended.
    span: Option<usize>,
}

/// Picks from `eligible` (indices into `pool`, newest first) at most
/// `most`, as [`evidence_weighed`] says, with `places.curated` places
/// first for the curated tier's best ([`tier_of`]: by the weight they hold
/// times [`curated_authority`]), then `places.archive` for the archive's
/// best, and past sessions held to `places.archive_tenths` tenths of
/// `most` while live evidence is there. The indices chosen, in the pool's
/// order.
fn pick_places(pool: &[Evidence], eligible: Vec<usize>, most: usize, places: Places) -> Vec<usize> {
    if most == 0 {
        return Vec::new();
    }
    let reserved = places.curated;
    let top_session = eligible.iter().filter(|&&i| pool[i].kind == "session").map(|&i| pool[i].idf_score).fold(0.0, f64::max);
    let strong_live = eligible.iter().filter(|&&i| pool[i].kind != "session" && (pool[i].recent || top_session == 0.0 || pool[i].idf_score >= 0.5 * top_session)).count();
    let archive_most = archive_most_of(strong_live, most, places.archive_tenths).max(places.archive.min(most));
    let mut archives = 0usize;
    let mut chosen: Vec<usize> = Vec::new();
    // The places a capped group ([`cap_group`]) holds among `chosen`.
    let of_group = |chosen: &[usize], group: &str| chosen.iter().filter(|&&j| cap_group(pool[j].kind) == Some(group)).count();
    let mut take = |i: usize, chosen: &mut Vec<usize>| -> bool {
        if chosen.contains(&i) {
            return false;
        }
        if pool[i].kind == "session" {
            if archives >= archive_most {
                return false;
            }
            archives += 1;
        }
        chosen.push(i);
        true
    };
    // The curated tier's reserved places: never taken by what was said,
    // however much of it there is.
    if reserved > 0 {
        let mut curated: Vec<usize> = eligible.iter().copied().filter(|&i| pool[i].tier == "curated").collect();
        let weight = |e: &Evidence| e.idf_score * if e.hive { curated_authority("board") } else { curated_authority(e.kind) };
        curated.sort_by(|&a, &b| {
            weight(&pool[b])
                .partial_cmp(&weight(&pool[a]))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(pool[b].matched.cmp(&pool[a].matched))
                .then(pool[b].at.cmp(&pool[a].at))
                .then(a.cmp(&b))
        });
        for i in curated {
            if chosen.len() >= reserved.min(most) {
                break;
            }
            if cap_group(pool[i].kind).is_some_and(|group| of_group(&chosen, group) >= MAX_PER_NON_SESSION_KIND) {
                continue;
            }
            take(i, &mut chosen);
        }
    }
    // The archive's reserved places, for a question about another time:
    // the sessions of then are never starved by what was said since.
    if places.archive > 0 {
        let mut archived: Vec<usize> = eligible.iter().copied().filter(|&i| pool[i].kind == "session").collect();
        archived.sort_by(|&a, &b| pool[b].score().partial_cmp(&pool[a].score()).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
        let until = (chosen.len() + places.archive).min(most);
        for i in archived {
            if chosen.len() >= until {
                break;
            }
            take(i, &mut chosen);
        }
    }
    // The span's ends, for a question about another time: the earliest and
    // the latest piece that holds enough of its words, or half the weight
    // the best one does.
    if let Some(words) = places.span {
        let enough = enough_of(words.min(FIRST_PASS_MOST));
        let max_idf = eligible.iter().map(|&i| pool[i].idf_score).fold(0.0, f64::max);
        let strong: Vec<usize> = eligible.iter().copied().filter(|&i| pool[i].matched >= enough || (max_idf > 0.0 && pool[i].idf_score >= 0.5 * max_idf)).collect();
        let earliest = strong.iter().copied().min_by_key(|&i| (pool[i].at, i));
        let latest = strong.iter().copied().max_by_key(|&i| (pool[i].at, std::cmp::Reverse(i)));
        for end in [earliest, latest].into_iter().flatten() {
            if chosen.len() >= most {
                break;
            }
            take(end, &mut chosen);
        }
    }
    let mut newest = 0usize;
    for &i in &eligible {
        if !places.newest || newest >= most.div_ceil(3) || chosen.len() >= most {
            break;
        }
        // The newest of one group take half its places at most: the rest
        // wait for its most relevant.
        if cap_group(pool[i].kind).is_some_and(|group| of_group(&chosen, group) >= MAX_PER_NON_SESSION_KIND / 2) {
            continue;
        }
        if take(i, &mut chosen) {
            newest += 1;
        }
    }
    let mut relevant = eligible;
    relevant.sort_by(|&a, &b| {
        pool[b]
            .score()
            .partial_cmp(&pool[a].score())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(pool[b].matched.cmp(&pool[a].matched))
            .then(pool[b].at.cmp(&pool[a].at))
            .then(a.cmp(&b))
    });
    for &i in &relevant {
        if chosen.len() >= most {
            break;
        }
        if cap_group(pool[i].kind).is_some_and(|group| of_group(&chosen, group) >= MAX_PER_NON_SESSION_KIND) {
            continue;
        }
        take(i, &mut chosen);
    }
    // Places left with nothing else eligible: the kinds held back fill them.
    for &i in &relevant {
        if chosen.len() >= most {
            break;
        }
        take(i, &mut chosen);
    }
    chosen.sort();
    chosen
}

/// The most standing rules' words an answer is given whole, beside the
/// rest of its evidence: past it, the best rules whole and one line naming
/// the others ([`evidence_tiered`]).
const RULES_TEXT_MOST: usize = 10 * 1024;
/// The most of the line naming the standing rules left out.
const RULE_INDEX_MOST: usize = 2 * 1024;

/// The curated tier's reserved places, of the evidence's, for a question
/// about now and for one about another time.
const CURATED_RESERVED_CURRENT: usize = 8;
const CURATED_RESERVED_HISTORICAL: usize = 4;
/// Past sessions' share (in tenths) for a question about another time:
/// the sessions of then are not crowded out by what was said since.
const ARCHIVE_SHARE_TENTHS_HISTORICAL: usize = 6;

/// The evidence an answer is drawn from, by tier ([`evidence_weighed`]'s
/// rules, and besides): every standing rule that bears on the question,
/// whole and outside the count, the best first within [`RULES_TEXT_MOST`]
/// (past it, one line a project naming the others); then, of the rest,
/// reserved places for the curated tier's best (never taken by what was
/// said, however often it was said), the newest, and the most relevant,
/// with past sessions held to their share. A question about now
/// ([`AsOf::Current`]) reserves more for the curated tier and gives the
/// newest third first; one about another time reserves half the places
/// for the archive's best and lifts its share, the newest given no
/// precedence. Newest first.
fn evidence_tiered(mut pool: Vec<Evidence>, words: usize, most: usize, max_word: f64, mode: AsOf) -> Vec<Evidence> {
    if most == 0 {
        return Vec::new();
    }
    pool.sort_by_key(|p| std::cmp::Reverse(p.at));
    let eligible = eligible_of(&pool, words, max_word);
    let mut rules: Vec<usize> = eligible.iter().copied().filter(|&i| pool[i].kind == "rule").collect();
    // One rule never takes more than all rules' room, however long.
    for &i in &rules {
        if pool[i].text.len() > RULES_TEXT_MOST {
            pool[i].text = format!("{}…", crate::tiers::head(&pool[i].text, RULES_TEXT_MOST));
        }
    }
    rules.sort_by(|&a, &b| pool[b].score().partial_cmp(&pool[a].score()).unwrap_or(std::cmp::Ordering::Equal).then(pool[b].at.cmp(&pool[a].at)).then(a.cmp(&b)));
    let (mut whole, mut named): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut used = 0usize;
    for i in rules {
        let size = pool[i].text.len();
        if whole.is_empty() || used + size <= RULES_TEXT_MOST {
            used += size;
            whole.push(i);
        } else {
            named.push(i);
        }
    }
    let others: Vec<usize> = eligible.into_iter().filter(|&i| pool[i].kind != "rule").collect();
    // About now: what is still in force outranks every superseded piece,
    // which only takes a place left over, [`SUPERSEDED_MOST_CURRENT`] at
    // most. About then: each keeps its place, the trace whole.
    let (others, stale): (Vec<usize>, Vec<usize>) = match mode {
        AsOf::Current => others.into_iter().partition(|&i| pool[i].superseded.is_none()),
        AsOf::Historical => (others, Vec::new()),
    };
    let places = match mode {
        AsOf::Current => Places { curated: CURATED_RESERVED_CURRENT, archive: 0, archive_tenths: ARCHIVE_SHARE_TENTHS, newest: true, span: None },
        AsOf::Historical => Places { curated: CURATED_RESERVED_HISTORICAL, archive: most / 2, archive_tenths: ARCHIVE_SHARE_TENTHS_HISTORICAL, newest: false, span: Some(words) },
    };
    let mut chosen = pick_places(&pool, others, most, places);
    if !stale.is_empty() {
        let mut stale = stale;
        stale.sort_by(|&a, &b| pool[b].score().partial_cmp(&pool[a].score()).unwrap_or(std::cmp::Ordering::Equal).then(pool[b].at.cmp(&pool[a].at)).then(a.cmp(&b)));
        let room = most.saturating_sub(chosen.len()).min(SUPERSEDED_MOST_CURRENT);
        chosen.extend(stale.into_iter().take(room));
    }
    chosen.extend(whole);
    chosen.sort();
    let mut out: Vec<Evidence> = chosen.into_iter().map(|i| pool[i].clone()).collect();
    // The rules left out, named a line each project, so none is missed.
    let mut by_project: Vec<(Option<ProjectId>, Vec<usize>)> = Vec::new();
    for i in named {
        match by_project.iter_mut().find(|(p, _)| *p == pool[i].project) {
            Some((_, rules)) => rules.push(i),
            None => by_project.push((pool[i].project.clone(), vec![i])),
        }
    }
    for (project, rules) in by_project {
        let titles: Vec<String> = rules.iter().map(|&i| cut(&pool[i].text, 120)).collect();
        let newest = rules.iter().map(|&i| pool[i].at).max().unwrap_or_default();
        let source = pool[rules[0]].source.clone();
        let mut one = pool[rules[0]].clone();
        one.kind = "rule_index";
        one.tier = tier_of("rule_index");
        one.who = "Standing rules".into();
        one.at = newest;
        one.label = format!("[Standing rules | {source} | {}]", when(newest));
        let index = format!("{} more standing rules bear on this; their first words (recall_search them for each whole): {}", titles.len(), titles.join(" / "));
        one.text = capped(&index, RULE_INDEX_MOST);
        one.rule = None;
        one.index = usize::MAX;
        one.project = project;
        out.push(one);
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.at));
    out
}

/// The most curated pieces the planner alone brings in beside the evidence
/// the question's own words chose ([`planner_rescues`]).
const PLANNER_OVERFLOW_CURATED: usize = 2;
/// The most pieces said in threads or past sessions it brings in so.
const PLANNER_OVERFLOW_ARCHIVE: usize = 2;

/// Whether a piece was found by Memory's planner alone: it holds none of
/// the question's own words, was not brought in as the newest activity or
/// as what replaces a piece found, and the planner named it or its words
/// are in it. Never weighed among what the question's words found.
fn planner_only(e: &Evidence) -> bool {
    e.matched == 0 && !e.recent && !e.replacement && (e.planned_id || e.plan_matched > 0)
}

/// The keys ([`hit_key`]'s) of the wiki pages, answered asks and outcomes
/// `found` and `swept` hold.
fn curated_keys(found: &[Found], swept: Option<&Swept>) -> HashSet<String> {
    found
        .iter()
        .map(|f| (&f.wiki, &f.asks, &f.outcomes))
        .chain(swept.map(|s| (&s.wiki, &s.asks, &s.outcomes)))
        .flat_map(|(wiki, asks, outcomes)| {
            wiki.iter().map(|h| wiki_key("wiki", h)).chain(asks.iter().map(|h| format!("ask:{}", h.id))).chain(outcomes.iter().map(|h| format!("outcome:{}", h.id)))
        })
        .collect()
}

/// A piece weighed for the question's own `words` by their `weights`
/// ([`Evidence::weigh`]: the planner's words never part of it), and apart
/// for the planner's (`plan_words`), each weighing `plan_weight`.
fn weigh_both(one: &mut Evidence, words: &[String], weights: &HashMap<String, f64>, plan_words: &[String], plan_weight: f64) {
    one.weigh(words, weights);
    one.plan_matched = if plan_words.is_empty() { 0 } else { matched_each(plan_words, &one.text).iter().filter(|&&m| m).count() };
    one.plan_score = one.plan_matched as f64 * plan_weight;
}

/// What Memory's planner brings in beside `chosen` (the evidence the
/// question's own words chose), never in place of any of it, each marked
/// [`Evidence::planner_rescue`]: of `pool`'s pieces not chosen, those it
/// named, or whose words (of `plan_words`) they hold. Standing rules it
/// reaches first, within [`RULES_TEXT_MOST`] beside the rules chosen; then
/// [`PLANNER_OVERFLOW_CURATED`] curated pieces at most (those it named
/// first, then by its words' weight times their kind's authority, then
/// newest), never a superseded one about now; then
/// [`PLANNER_OVERFLOW_ARCHIVE`] at most of what was said or the archive,
/// by its words' weight times their kind's authority, then newest. A piece
/// of another time than the one the question names (`outside`) only where
/// the planner named it. A standing rule or a role it did not name only
/// holding two of its words (one of one).
fn planner_rescues(pool: &[Evidence], chosen: &[Evidence], plan_words: usize, mode: AsOf, outside: Option<&TimeRange>) -> Vec<Evidence> {
    let picked: HashSet<(&str, usize)> = chosen.iter().map(|e| (e.kind, e.index)).collect();
    let in_time = |e: &Evidence| outside.is_none_or(|window| window.holds(e.at));
    let by_words = |e: &Evidence| e.plan_matched > 0 && in_time(e) && (!matches!(e.kind, "rule" | "role") || e.plan_matched >= plan_words.clamp(1, 2));
    let open: Vec<&Evidence> = pool.iter().filter(|e| !picked.contains(&(e.kind, e.index)) && (e.planned_id || by_words(e))).collect();
    let weight = |e: &Evidence| e.plan_score * if e.hive { curated_authority("board") } else if e.tier == "curated" { curated_authority(e.kind) } else { e.authority };
    let order = |a: &&Evidence, b: &&Evidence| b.planned_id.cmp(&a.planned_id).then(weight(b).partial_cmp(&weight(a)).unwrap_or(std::cmp::Ordering::Equal)).then(b.at.cmp(&a.at));
    let mut out: Vec<Evidence> = Vec::new();
    let take = |e: &Evidence, out: &mut Vec<Evidence>| {
        let mut one = e.clone();
        one.planner_rescue = true;
        out.push(one);
    };
    // Standing rules in other words: within all rules' room.
    let mut rules: Vec<&Evidence> = open.iter().copied().filter(|e| e.kind == "rule").collect();
    rules.sort_by(order);
    let mut used: usize = chosen.iter().filter(|e| e.kind == "rule").map(|e| e.text.len()).sum();
    for rule in rules {
        let size = rule.text.len().min(RULES_TEXT_MOST);
        if used + size > RULES_TEXT_MOST {
            continue;
        }
        used += size;
        take(rule, &mut out);
        if let Some(last) = out.last_mut().filter(|e| e.text.len() > RULES_TEXT_MOST) {
            last.text = format!("{}…", crate::tiers::head(&last.text, RULES_TEXT_MOST));
        }
    }
    let in_force = |e: &&Evidence| mode == AsOf::Historical || e.superseded.is_none();
    let mut curated: Vec<&Evidence> = open.iter().copied().filter(|e| e.tier == "curated" && e.kind != "rule").filter(in_force).collect();
    curated.sort_by(order);
    for e in curated.into_iter().take(PLANNER_OVERFLOW_CURATED) {
        take(e, &mut out);
    }
    let mut said: Vec<&Evidence> = open.iter().copied().filter(|e| e.tier != "curated" && e.plan_matched > 0).filter(in_force).collect();
    said.sort_by(order);
    for e in said.into_iter().take(PLANNER_OVERFLOW_ARCHIVE) {
        take(e, &mut out);
    }
    out
}

/// Words and phrases that ask what a standing rule allows or forbids
/// (each matched as whole words).
const POLICY_CUES: &[&str] = &["rule", "rules", "policy", "allowed", "forbidden", "prohibited", "permission", "approve", "approval", "can i", "should i", "must", "never", "always"];

/// Whether a question asks what a rule allows ([`POLICY_CUES`]).
fn policy_question(question: &str) -> bool {
    let words: Vec<String> = question.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let spaced = format!(" {} ", words.join(" "));
    POLICY_CUES.iter().any(|cue| spaced.contains(&format!(" {cue} ")))
}

/// What a piece the first searches found is, for whether they found the
/// question well ([`first_pass_verdict`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FirstTier {
    /// Curated and never superseded: a board post, a standing rule, a page.
    InForce,
    /// Curated, and superseded or not as the record says when read
    /// ([`any_in_force`]): a wiki page, an answered ask, an outcome.
    Curated,
    /// What was said: a transcript, stored memory, a registration, a past
    /// session.
    Said,
}

/// The pieces the first searches found, each once, as the pool weighs
/// them ([`first_pass_of`]).
#[derive(Debug, Default)]
struct FirstPass {
    /// By key: what it says (its label left out, as the pool leaves it) and
    /// its tier.
    pieces: HashMap<String, (String, FirstTier)>,
    /// The standing rules found, whole.
    rules: Vec<String>,
}

impl FirstPass {
    fn note(&mut self, key: String, text: String, tier: FirstTier) {
        self.pieces.entry(key).or_insert((text, tier));
    }
}

/// What the first searches (`found`, and the curated tier's sweep of the
/// question's words) found, as the pool will weigh it: each piece's words
/// with its label left out, never the question asked again (a transcript,
/// a board post or a registration that only echoes it) nor the asking
/// thread's own registration.
fn first_pass_of(question: &str, actor: &Actor, found: &[Found], swept: Option<&Swept>) -> FirstPass {
    let mut pass = FirstPass::default();
    let curated = found.iter().map(|f| (&f.wiki, &f.board, &f.asks, &f.outcomes, &f.rules)).chain(swept.map(|s| (&s.wiki, &s.board, &s.asks, &s.outcomes, &s.rules)));
    for (wiki, board, asks, outcomes, rules) in curated {
        for hit in wiki {
            let snippet = strip_label(&hit.snippet, &hit.source.label);
            let text = if snippet.is_empty() { format!("{}: {}", hit.title, hit.summary) } else { format!("{}: {}", hit.title, snippet) };
            pass.note(wiki_key("wiki", hit), text, FirstTier::Curated);
        }
        for hit in board.iter().filter(|hit| !echoes(&hit.text, question)) {
            pass.note(format!("board:{}:{}", hit.project, hit.seq), hit.text.clone(), FirstTier::InForce);
        }
        for hit in asks {
            pass.note(format!("ask:{}", hit.id), format!("{}: {}", hit.title, hit.text), FirstTier::Curated);
        }
        for hit in outcomes {
            pass.note(format!("outcome:{}", hit.id), hit.text.clone(), FirstTier::Curated);
        }
        for hit in rules {
            pass.note(format!("rule:{}", hit.id), hit.text.clone(), FirstTier::InForce);
            pass.rules.push(hit.text.clone());
        }
    }
    for f in found {
        for hit in &f.pages {
            pass.note(format!("page:{}", hit.id), format!("{}: {}", hit.title, hit.text), FirstTier::InForce);
        }
        for hit in f.transcripts.iter().filter(|hit| !echoes(&hit.hit.text, question)) {
            pass.note(format!("t:{}:{}", hit.hit.thread, hit.hit.seq), hit.hit.text.clone(), FirstTier::Said);
        }
        for hit in &f.memories {
            pass.note(format!("m:{}:{}:{}", hit.thread, hit.at, hit.speaker), strip_label(&hit.snippet, &hit.source.label).to_owned(), FirstTier::Said);
        }
        for hit in &f.threads {
            let own = matches!(actor, Actor::Thread { thread } if *thread == hit.thread);
            if own || echoes(&hit.matched.short_desc, question) || echoes(&hit.matched.title, question) {
                continue;
            }
            pass.note(format!("r:{}", hit.thread), format!("{}: {}", hit.matched.title, strip_label(&hit.snippet, &hit.source.label)), FirstTier::Said);
        }
        for hit in &f.sessions {
            let part = |name: &str| hit.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
            let label = hit.pointer("/attribution/label").and_then(Value::as_str).unwrap_or("[Past session]");
            let text = format!("{}: {}", part("title"), strip_label(&part("snippet"), label));
            pass.note(format!("s:{}:{}:{}", part("node"), part("source"), part("id")), text, FirstTier::Said);
        }
    }
    pass
}

/// Whether the first searches found the question well by its own words.
#[derive(Debug, PartialEq, Eq)]
enum FirstVerdict {
    Weak,
    Strong,
    /// Strong where any of these curated documents (keys, as
    /// [`hit_key`] names them) is still in force.
    StrongIfInForce(Vec<String>),
}

/// Whether `pass` found the question well: at least two pieces, each
/// holding enough of its words ([`enough_of`]), one of them curated and
/// in force; never a question about what a rule allows ([`policy_question`])
/// that no standing rule found holds the words of. Then Memory's planner is
/// waited for only briefly.
fn first_pass_verdict(question: &str, words: &[String], pass: &FirstPass) -> FirstVerdict {
    if words.is_empty() {
        return FirstVerdict::Weak;
    }
    let holds = |text: &str| matched_each(words, text).iter().filter(|&&m| m).count();
    if policy_question(question) && !pass.rules.iter().any(|text| holds(text) >= words.len().clamp(1, 2)) {
        return FirstVerdict::Weak;
    }
    let enough = enough_of(words.len());
    let strong: Vec<(&String, FirstTier)> = pass.pieces.iter().filter(|(_, (text, _))| holds(text) >= enough).map(|(key, (_, tier))| (key, *tier)).collect();
    if strong.len() < 2 {
        return FirstVerdict::Weak;
    }
    if strong.iter().any(|(_, tier)| *tier == FirstTier::InForce) {
        return FirstVerdict::Strong;
    }
    let mut check: Vec<String> = strong.iter().filter(|(_, tier)| *tier == FirstTier::Curated).map(|(key, _)| (*key).clone()).collect();
    check.sort();
    if check.is_empty() {
        FirstVerdict::Weak
    } else {
        FirstVerdict::StrongIfInForce(check)
    }
}

/// Whether any of these curated documents (`wiki:<project>:<slug>`,
/// `ask:<id>`, `outcome:<id>`) is in force, as the record says under the
/// caller's reach: none superseded by a document it reaches. Unread, none.
async fn any_in_force(record: &Record, reach: &CuratedReach, keys: &[String]) -> bool {
    let pages: Vec<(ProjectId, String)> = keys
        .iter()
        .filter_map(|key| {
            let (project, slug) = key.strip_prefix("wiki:")?.split_once(':')?;
            Some((ProjectId::parse(project).ok()?, slug.to_owned()))
        })
        .collect();
    let doc_ids: Vec<String> = keys.iter().filter(|key| !key.starts_with("wiki:")).cloned().collect();
    let held = reach.clone();
    match record.read(move |store| ask_sight::superseded_for(store, &held, &doc_ids, &pages)).await {
        Ok(found) => {
            let superseded = superseded_keys(found);
            keys.iter().any(|key| !superseded.contains_key(key))
        }
        Err(why) => {
            eprintln!("pill-hub: Memory could not read what is superseded: {why}");
            false
        }
    }
}

/// The fewest near-identical past sessions that take one place between
/// them ([`collapse_archive`]).
const COLLAPSE_LEAST: usize = 3;

/// One past session stands for every near-identical one of the same
/// project and folder in the pool (`tiers::near_same_sets`: the same note
/// found in session after session; numbers count, so a price, a port or a
/// version that differs is never the same), [`COLLAPSE_LEAST`] or more of
/// them, and is told how often it was said and over what time, `(stated
/// N× between <first> and <last>)`. For a question about now the newest
/// of them stands (what was said last); for one about another time the
/// first found (the most relevant). Never more than one place for one
/// thing said again and again.
fn collapse_archive(pool: &mut Vec<Evidence>, mode: AsOf) {
    let sessions: Vec<usize> = (0..pool.len()).filter(|&i| pool[i].kind == "session").collect();
    let folder = |e: &Evidence| {
        let part = |name: &str| e.session.as_ref().and_then(|s| s.get(name)).and_then(Value::as_str).unwrap_or_default().to_owned();
        (e.project.clone(), part("node"), part("source"))
    };
    let sets: HashMap<usize, HashSet<String>> = sessions.iter().map(|&i| (i, crate::tiers::shingles(if pool[i].said.is_empty() { &pool[i].text } else { &pool[i].said }))).collect();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &i in &sessions {
        match groups.iter_mut().find(|group| folder(&pool[group[0]]) == folder(&pool[i]) && crate::tiers::near_same_sets(&sets[&group[0]], &sets[&i])) {
            Some(group) => group.push(i),
            None => groups.push(vec![i]),
        }
    }
    let mut gone: HashSet<usize> = HashSet::new();
    for group in groups.iter().filter(|group| group.len() >= COLLAPSE_LEAST) {
        let first = group.iter().map(|&i| pool[i].at).min().unwrap_or_default();
        let last = group.iter().map(|&i| pool[i].at).max().unwrap_or_default();
        let times = group.len();
        let day = |at: Millis| when(at).get(..10).unwrap_or_default().to_owned();
        let stands = match mode {
            AsOf::Current => group.iter().copied().max_by_key(|&i| (pool[i].at, std::cmp::Reverse(i))).unwrap_or(group[0]),
            AsOf::Historical => group[0],
        };
        let rep = &mut pool[stands];
        rep.text = format!("{} (stated {times}\u{d7} between {} and {})", rep.text, day(first), day(last));
        rep.stated = Some(json!({ "times": times, "first": when(first), "last": when(last) }));
        gone.extend(group.iter().copied().filter(|&i| i != stands));
    }
    let mut n = 0usize;
    pool.retain(|_| {
        let keep = !gone.contains(&n);
        n += 1;
        keep
    });
}

/// The most wiki pages given whole (or as their sections and outline) of
/// those the question's own words found.
const WIKI_WHOLE_PAGES: usize = 3;
/// The most wiki pages the planner alone brought in given whole besides.
const WIKI_PLANNER_EXTRA: usize = 1;
/// The most past sessions given as passages, for a question about now and
/// for one about another time.
const PASSAGES_CURRENT: usize = 3;
const PASSAGES_HISTORICAL: usize = 5;

/// Gives the chosen evidence whole where it pays, every piece already one
/// the caller may read: the best [`WIKI_WHOLE_PAGES`] wiki pages whole, or
/// their sections that bear on the question with the page's outline
/// (`tiers::wiki_text`); the best past sessions as passages under their
/// date and title (`tiers::passage`). A page or a session that cannot be
/// read keeps its snippet.
///
/// The whole-page places are those the question's own words found
/// (never taken by a page the planner alone brought in, which has
/// [`WIKI_PLANNER_EXTRA`] of its own besides). Each page and session is
/// cut where the question's own `words` are; only one that holds none of
/// them (found in other words alone) where the planner's (`plan_words`)
/// are.
async fn hydrate(record: &Record, with: &ReadWith<'_>, evidence: &mut [Evidence], words: &[String], plan_words: &[String], mode: AsOf) {
    if words.is_empty() {
        return;
    }
    let wanted: Vec<(usize, ProjectId, String)> = given_whole(evidence, "wiki", WIKI_WHOLE_PAGES, WIKI_PLANNER_EXTRA)
        .into_iter()
        .filter_map(|i| {
            let at = evidence[i].wiki.as_ref()?;
            Some((i, ProjectId::parse(at.get("project")?.as_str()?).ok()?, at.get("slug")?.as_str()?.to_owned()))
        })
        .collect();
    if !wanted.is_empty() {
        let read = record
            .read(move |store| {
                let mut out = Vec::new();
                for (i, project, slug) in wanted {
                    if let Some(page) = store.wiki_page_by_slug(&project, &slug)?.filter(|page| !page.archived) {
                        out.push((i, page.title, page.body));
                    }
                }
                Ok(out)
            })
            .await;
        match read {
            Ok(pages) => {
                for (i, title, body) in pages {
                    let body = pill_record::redact::secrets(&body);
                    let terms = anchored(words, plan_words, &format!("{title}\n{body}"));
                    let matcher = move |text: &str| matched_each(terms, text);
                    let text = crate::tiers::wiki_text(&body, &matcher, crate::tiers::WIKI_WHOLE_MOST);
                    evidence[i].give_whole(&format!("{title}\n{text}"));
                }
            }
            Err(why) => eprintln!("pill-hub: Memory could not read its wiki pages whole: {why}"),
        }
    }
    let Some(past) = with.past else { return };
    let most = match mode {
        AsOf::Current => PASSAGES_CURRENT,
        AsOf::Historical => PASSAGES_HISTORICAL,
    };
    // Each session read at once, beside the others, and all of them given
    // up on past [`PASSAGES_DEADLINE`]: a giant session keeps its snippet,
    // never the answer waiting.
    let until = tokio::time::Instant::now() + PASSAGES_DEADLINE;
    let mut reads = Vec::new();
    let mut sessions = given_whole(evidence, "session", most, 0);
    if sessions.len() < most {
        sessions = given_whole(evidence, "session", most, most - sessions.len());
    }
    for i in sessions {
        let Some(session) = evidence[i].session.clone() else { continue };
        let part = |name: &str| session.get(name).and_then(Value::as_str).map(str::to_owned);
        let (Some(node), Some(source), Some(id)) = (part("node").and_then(|n| NodeId::parse(&n).ok()), part("source"), part("id")) else { continue };
        let (past, own, plan) = (past.clone(), words.to_vec(), plan_words.to_vec());
        reads.push(async move {
            let cut = tokio::time::timeout_at(until, tokio::task::spawn_blocking(move || -> Option<(String, String)> {
                let (title, said) = past.said_text(&node, &source, &id).ok().flatten()?;
                // Given with its secrets out of the whole text already: a
                // key split across a window's edge never keeps its tail.
                let terms = anchored(&own, &plan, &said);
                let matcher = |text: &str| matched_each(terms, text);
                let passage = crate::tiers::passage(&said, &matcher, crate::tiers::PASSAGE_MOST, crate::tiers::PASSAGE_WINDOWS)?;
                Some((title, passage))
            }))
            .await
            .ok()
            .and_then(Result::ok)
            .flatten();
            (i, cut)
        });
    }
    for (i, cut) in futures_util::future::join_all(reads).await {
        let Some((title, passage)) = cut else { continue };
        let e = &mut evidence[i];
        let stated = e.stated.as_ref().and_then(|s| Some(format!("\n(stated {}\u{d7} between {} and {})", s.get("times")?, s.get("first")?.as_str()?.get(..10)?, s.get("last")?.as_str()?.get(..10)?))).unwrap_or_default();
        let header = format!("[{} | {}]", when(e.at).get(..10).unwrap_or_default(), label_part(&title));
        e.give_whole(&format!("{header}\n{passage}{stated}"));
    }
}

/// Which of `evidence`'s pieces of `kind` [`hydrate`] gives whole: the best
/// `most` of those the question's own words chose (by their weight), then
/// the best `extra` of those the planner alone brought in (those it named
/// first, then by its words' weight, as [`planner_rescues`] ranks them),
/// never in their places.
fn given_whole(evidence: &[Evidence], kind: &str, most: usize, extra: usize) -> Vec<usize> {
    // Those the words chose by their weight alone (the planner's words
    // never decide which of them is given whole); the planner's by its.
    let best = |rescued: bool, most: usize| -> Vec<usize> {
        let mut found: Vec<usize> = (0..evidence.len()).filter(|&i| evidence[i].kind == kind && evidence[i].planner_rescue == rescued).collect();
        found.sort_by(|&a, &b| {
            let (x, y) = (&evidence[a], &evidence[b]);
            let by_weight = if rescued { y.planned_id.cmp(&x.planned_id).then(y.plan_score.partial_cmp(&x.plan_score).unwrap_or(std::cmp::Ordering::Equal)) } else { y.score().partial_cmp(&x.score()).unwrap_or(std::cmp::Ordering::Equal) };
            by_weight.then(a.cmp(&b))
        });
        found.truncate(most);
        found
    };
    let mut out = best(false, most);
    out.extend(best(true, extra));
    out
}

/// The words a page or a session given whole is cut by ([`hydrate`]): the
/// question's own where it holds any of them, so the planner's never move
/// where it is cut; the planner's only where it holds none (a piece found
/// in other words alone).
fn anchored<'a>(words: &'a [String], plan_words: &'a [String], text: &str) -> &'a [String] {
    if plan_words.is_empty() || matched_each(words, text).contains(&true) {
        words
    } else {
        plan_words
    }
}

/// How long the best past sessions are read for their passages, all of
/// them together, before their snippets are given instead.
const PASSAGES_DEADLINE: std::time::Duration = std::time::Duration::from_millis(1_500);

/// The most one piece of evidence takes of an answer's: no one source
/// takes more of it, however long (standing rules are held together, by
/// [`RULES_TEXT_MOST`]).
const ENTRY_MOST: usize = 8 * 1024;
/// The most all the evidence takes as a model is sent it, under
/// `decisions::EVIDENCE_TEXT_MOST` (48 KiB) with room for its JSON.
const EVIDENCE_BUDGET: usize = 46 * 1024;

/// Holds the evidence to its budget, never at a standing rule's cost:
/// each piece but a rule to [`ENTRY_MOST`]; then, while all of it is more
/// than [`EVIDENCE_BUDGET`], the largest piece given whole goes back to
/// what it said before (a passage, a page, an answered ask); then the
/// largest pieces that are not standing rules are cut to their first
/// [`TRIMMED_MOST`] bytes, and dropped, the least relevant first, until it
/// fits. Rules are never cut here: their own room
/// ([`RULES_TEXT_MOST`]) is well inside the budget.
fn within_budget(evidence: &mut Vec<Evidence>) {
    for e in evidence.iter_mut().filter(|e| !is_rule(e) && e.text.len() > ENTRY_MOST) {
        e.text = format!("{}…", crate::tiers::head(&e.text, ENTRY_MOST));
    }
    // What the planner alone brought in goes back, is cut and is dropped
    // first; only then anything the question's own words chose.
    shrink(evidence, true);
    shrink(evidence, false);
}

/// [`within_budget`]'s steps, on what the planner alone brought in
/// (`rescued_only`) or on all of it.
fn shrink(evidence: &mut Vec<Evidence>, rescued_only: bool) {
    let open = |e: &Evidence| !rescued_only || e.planner_rescue;
    while wire_size(&evidence[..]) > EVIDENCE_BUDGET {
        let Some(largest) = evidence.iter_mut().filter(|e| open(e) && e.short.is_some()).max_by_key(|e| e.text.len()) else { break };
        largest.text = largest.short.take().unwrap_or_default();
    }
    while wire_size(&evidence[..]) > EVIDENCE_BUDGET {
        let Some(largest) = evidence.iter_mut().filter(|e| open(e) && !is_rule(e) && e.text.len() > TRIMMED_MOST + 3).max_by_key(|e| e.text.len()) else { break };
        largest.text = format!("{}…", crate::tiers::head(&largest.text, TRIMMED_MOST));
    }
    while wire_size(&evidence[..]) > EVIDENCE_BUDGET {
        // The least relevant first: of the planner's, one it did not name
        // before one it did, then by its words' weight (as
        // [`planner_rescues`] ranks them); the rest by the question's alone.
        let least = (0..evidence.len()).filter(|&i| open(&evidence[i]) && !is_rule(&evidence[i])).min_by(|&a, &b| {
            let (x, y) = (&evidence[a], &evidence[b]);
            let by_weight = if rescued_only { x.planned_id.cmp(&y.planned_id).then(x.plan_score.partial_cmp(&y.plan_score).unwrap_or(std::cmp::Ordering::Equal)) } else { x.score().partial_cmp(&y.score()).unwrap_or(std::cmp::Ordering::Equal) };
            by_weight.then(x.at.cmp(&y.at))
        });
        let Some(least) = least else { break };
        evidence.remove(least);
    }
}

/// Whether a piece is a standing rule, or the line naming those left out.
fn is_rule(e: &Evidence) -> bool {
    matches!(e.kind, "rule" | "rule_index")
}

/// The evidence's size as a model is sent it (`decisions::evidence_block`).
fn wire_size(evidence: &[Evidence]) -> usize {
    evidence.iter().enumerate().map(|(n, e)| e.wire(n + 1).to_string().len() + 1).sum::<usize>() + 2
}

/// What a piece that is not a rule is cut to where the evidence would not
/// fit else ([`within_budget`]).
const TRIMMED_MOST: usize = 1024;

/// What a sweep of the curated tier found besides each store's own search
/// ([`curated_sweep`]), or what its documents read by their ids are
/// ([`curated_by_ids`]).
#[derive(Default)]
struct Swept {
    wiki: Vec<WikiHit>,
    board: Vec<BoardHit>,
    asks: Vec<CuratedFound>,
    outcomes: Vec<CuratedFound>,
    rules: Vec<RuleHit>,
}

/// The most documents one sweep of the curated tier gives.
const CURATED_SWEEP_MOST: u32 = 30;

/// The curated tier searched once for any of `words` (`curated_fts`,
/// BM25, titles, headings and aliases first), held to what the caller
/// reads in SQL ([`curated_reach`]), an ask to what its thread sees
/// ([`ask_sight`]), and to `range`: wiki pages, board posts, answered asks
/// and outcomes, each as its store's own search gives it. Rules and roles
/// are read whole by their own search. Nothing, never an error, where it
/// cannot be read (said in the hub's log).
async fn curated_sweep(record: &Record, reach: &CuratedReach, words: &str, range: &TimeRange) -> Swept {
    let (reach, words, within) = (reach.clone(), words.to_owned(), *range);
    let read = record
        .read(move |store| {
            if reach.is_empty() {
                return Ok(Swept::default());
            }
            let hits = ask_sight::search(store, &reach, &words, &["wiki", "board", "ask", "outcome"], within.after, within.before, CURATED_SWEEP_MOST)?;
            swept_of(store, &reach, &hits)
        })
        .await;
    read.unwrap_or_else(|why| {
        eprintln!("pill-hub: Memory could not sweep its curated tier: {why}");
        Swept::default()
    })
}

/// The kinds Memory reads by their ids: a planner's choice, or the newer
/// document that supersedes one found.
const BY_IDS_KINDS: &[&str] = &["rule", "wiki", "board", "ask", "outcome"];

/// The curated documents named by `ids` (three at most), each read only
/// where the caller's reach lets it in, in SQL, as [`curated_sweep`] holds
/// what it finds ([`ask_sight::by_ids`]), within `range`: an
/// id from a model's answer never reads what the caller could not have
/// found. Nothing, never an error, where they cannot be read.
async fn curated_by_ids(record: &Record, reach: &CuratedReach, ids: &[String], range: &TimeRange) -> Swept {
    if ids.is_empty() || reach.is_empty() {
        return Swept::default();
    }
    let (reach, ids, within) = (reach.clone(), ids.to_vec(), *range);
    let read = record
        .read(move |store| {
            let hits = ask_sight::by_ids(store, &reach, &ids, BY_IDS_KINDS, within.after, within.before)?;
            swept_of(store, &reach, &hits)
        })
        .await;
    read.unwrap_or_else(|why| {
        eprintln!("pill-hub: Memory could not read curated documents by their ids: {why}");
        Swept::default()
    })
}

/// Curated hits as each store's own search gives them: a board post read
/// again as it is now (never one deleted, made a notice or moved past its
/// board's gate since), a rule as its own search gives it.
fn swept_of(store: &pill_record::SqliteStore, reach: &CuratedReach, hits: &[CuratedHit]) -> Result<Swept, pill_record::StoreError> {
    let names = project_names(store, hits.iter().filter_map(|h| h.project.clone()))?;
    let mut swept = Swept::default();
    for hit in hits {
        if hit.kind == "rule" {
            let Some(rule) = pill_proto::RuleId::parse(&hit.row_id).ok().and_then(|id| store.find::<pill_proto::Rule>(id.as_str()).ok().flatten()) else { continue };
            let name = hit.project.as_ref().and_then(|p| names.get(p)).cloned();
            let role_name = match &rule.role {
                Some(role) => store.find::<pill_proto::Role>(role.as_str())?.map(|r| r.name),
                None => None,
            };
            let source = rule_source(hit.project.as_ref().zip(name.as_deref()), role_name.as_deref());
            let text = one_line(&pill_record::redact::secrets(rule.text.trim()));
            swept.rules.push(RuleHit {
                id: rule.id,
                project: hit.project.clone(),
                project_name: name,
                snippet: source.prefix(&cut(&text, RULE_SNIPPET_MOST)),
                text,
                at: hit.at,
                learned: rule.origin.thread.is_some(),
                role: rule.role,
                role_name,
                source,
            });
            continue;
        }
        let Some(project) = hit.project.clone() else {
            match hit.kind.as_str() {
                "ask" => swept.asks.push(curated_found(hit, &names)),
                "outcome" => swept.outcomes.push(curated_found(hit, &names)),
                // A contact wiki's page (indexed for the owner alone):
                // shown with whose it is, never dropped once found.
                "wiki" if hit.audience == "owner" => {
                    let Some(page) = store.find::<pill_proto::WikiPage>(&hit.row_id)? else { continue };
                    let Some(contact) = page.contact.clone() else { continue };
                    // To one of his threads, a contact kept for a sealed
                    // project is not there, nor is any to one sealed in.
                    let Some(row) = store.assistant_contact_get(reach.viewer_thread.as_ref(), &contact)? else { continue };
                    let name = row.name;
                    let slug = hit.path.clone().unwrap_or_default();
                    let source = contact_wiki_source(&name, &slug);
                    swept.wiki.push(WikiHit {
                        project: None,
                        contact: Some(contact),
                        project_name: name,
                        title: hit.title.clone(),
                        summary: String::new(),
                        version: 0,
                        updated_at: hit.at,
                        snippet: source.prefix(&cut(&format!("{}: {}", hit.title, hit.body), CURATED_SNIPPET_MOST)),
                        source,
                        slug,
                        every_word: false,
                        superseded_by: None,
                    });
                }
                _ => {}
            }
            continue;
        };
        let name = names.get(&project).cloned().unwrap_or_default();
        match hit.kind.as_str() {
            "wiki" => {
                let slug = hit.path.clone().unwrap_or_default();
                let source = wiki_source(&project, &name, &slug);
                swept.wiki.push(WikiHit {
                    project: Some(project),
                    contact: None,
                    project_name: name,
                    title: hit.title.clone(),
                    summary: String::new(),
                    version: 0,
                    updated_at: hit.at,
                    snippet: source.prefix(&cut(&format!("{}: {}", hit.title, hit.body), CURATED_SNIPPET_MOST)),
                    source,
                    slug,
                    every_word: false,
                    superseded_by: None,
                });
            }
            "board" => {
                // Read again as it is now: a post deleted, made a
                // notice or moved past its board's gate since the
                // search is never given.
                let gate = reach.boards.iter().find(|(p, _, _)| *p == project).map(|(_, _, gate)| gate);
                if let Some(post) = store.find::<pill_proto::BoardPost>(&hit.row_id)? {
                    if !post.deleted && post.kind != pill_proto::BoardPostKind::Notice && gate.is_some_and(|gate| gate.allows(&post.path)) {
                        let reads = ProjectReads { project, name, since: 0, gate: None, wiki: false };
                        swept.board.push(board_hit(&reads, &post, "words"));
                    }
                }
            }
            "ask" => swept.asks.push(curated_found(hit, &names)),
            "outcome" => swept.outcomes.push(curated_found(hit, &names)),
            _ => {}
        }
    }
    Ok(swept)
}

/// What Memory found so far of the curated kinds, for a sweep's or a
/// read's hits to join, each once.
struct CuratedLists<'a> {
    wiki: &'a mut Vec<WikiHit>,
    board: &'a mut Vec<BoardHit>,
    asks: &'a mut Vec<CuratedFound>,
    outcomes: &'a mut Vec<CuratedFound>,
    rules: &'a mut Vec<RuleHit>,
}

impl CuratedLists<'_> {
    /// `swept` joined, each hit once; the keys ([`hit_key`]) of those it
    /// holds, whether joined now or found before.
    fn join(&mut self, swept: Swept) -> Vec<String> {
        let mut keys = Vec::new();
        for hit in swept.wiki {
            keys.push(wiki_key("wiki", &hit));
            if !self.wiki.iter().any(|h| h.project == hit.project && h.contact == hit.contact && h.slug == hit.slug) {
                self.wiki.push(hit);
            }
        }
        for hit in swept.board {
            keys.push(format!("board:{}:{}", hit.project, hit.seq));
            if !self.board.iter().any(|h| h.project == hit.project && h.seq == hit.seq) {
                self.board.push(hit);
            }
        }
        for hit in swept.asks {
            keys.push(format!("ask:{}", hit.id));
            if !self.asks.iter().any(|h| h.id == hit.id) {
                self.asks.push(hit);
            }
        }
        for hit in swept.outcomes {
            keys.push(format!("outcome:{}", hit.id));
            if !self.outcomes.iter().any(|h| h.id == hit.id) {
                self.outcomes.push(hit);
            }
        }
        for hit in swept.rules {
            keys.push(format!("rule:{}", hit.id));
            if !self.rules.iter().any(|h| h.id == hit.id) {
                self.rules.push(hit);
            }
        }
        keys
    }
}

/// A piece of evidence's curated document, as [`CuratedLists::join`] and
/// [`superseded_keys`] name it: `wiki:<project>:<slug>`,
/// `board:<project>:<seq>`, `<kind>:<id>` for a rule, an answered ask or
/// an outcome. None for any other kind.
fn hit_key(e: &Evidence) -> Option<String> {
    let field = |v: &Option<Value>, name: &str| -> Option<String> {
        v.as_ref()?.get(name).map(|x| match x {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    };
    match e.kind {
        "wiki" => Some(format!("wiki:{}:{}", field(&e.wiki, "project").or_else(|| field(&e.wiki, "contact"))?, field(&e.wiki, "slug")?)),
        "board" => Some(format!("board:{}:{}", field(&e.board, "project")?, field(&e.board, "seq")?)),
        "rule" => Some(format!("rule:{}", field(&e.rule, "id")?)),
        "ask" => Some(format!("ask:{}", field(&e.ask, "id")?)),
        "outcome" => Some(format!("outcome:{}", field(&e.outcome, "id")?)),
        _ => None,
    }
}

/// The superseded documents the caller reaches (whose newer document it
/// reaches too), keyed as [`hit_key`] names a piece: a wiki page by its
/// project and slug, any other by its id.
fn superseded_keys(found: Vec<pill_record::Superseded>) -> HashMap<String, pill_record::Superseded> {
    found
        .into_iter()
        .filter_map(|one| {
            let key = match one.kind.as_str() {
                "wiki" => format!("wiki:{}:{}", one.project.as_ref()?, one.path.as_deref()?),
                _ => format!("{}:{}", one.kind, one.row_id),
            };
            Some((key, one))
        })
        .collect()
}

/// The most superseded pieces an answer about now is given, after every
/// piece still in force that bears on it.
const SUPERSEDED_MOST_CURRENT: usize = 2;
/// The most newer documents read for the superseded ones found.
const REPLACEMENTS_MOST: usize = 3;

/// The line a superseded piece's words start with: which newer document
/// replaced it, when, and its title, as the synthesizer reads it
/// (`SYNTHESIS_INSTRUCTIONS`).
fn superseded_note(by: &pill_record::Superseded) -> String {
    superseded_line(&by.by, &by.by_title, by.by_at)
}

/// What supersedes a piece, as its own field (`superseded_by`): the newer
/// document's id, its title and the day it was said, made plain as a
/// label's part is.
fn superseded_field(by: &pill_record::Superseded) -> Value {
    let day = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(by.by_at).map(|at| at.format("%Y-%m-%d").to_string()).unwrap_or_default();
    json!({ "id": label_part(&by.by), "title": cut(&label_part(&by.by_title).replace(['[', ']'], ""), 120), "when": day })
}

fn superseded_as_field<S: serde::Serializer>(by: &Option<pill_record::Superseded>, out: S) -> Result<S::Ok, S::Error> {
    match by {
        Some(by) => superseded_field(by).serialize(out),
        None => out.serialize_none(),
    }
}

/// `text` with every `[SUPERSEDED` marker (in any case) made plain as
/// `(SUPERSEDED`: a document's own words never pass for the field that
/// says a piece is superseded ([`superseded_field`]).
fn unmarked(text: &str) -> String {
    const MARK: &str = "[superseded";
    let lower = text.to_ascii_lowercase();
    if !lower.contains(MARK) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = lower[at..].find(MARK) {
        let start = at + found;
        out.push_str(&text[at..start]);
        out.push('(');
        at = start + 1;
    }
    out.push_str(&text[at..]);
    out
}

/// [`superseded_note`]'s line from the newer document's id, title and
/// when it was said.
fn superseded_line(by: &str, by_title: &str, by_at: Millis) -> String {
    let day = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(by_at).map(|at| at.format("%Y-%m-%d").to_string()).unwrap_or_default();
    let title = label_part(by_title).replace(['[', ']'], "");
    format!("[SUPERSEDED by {} ({day}): {}]", label_part(by), cut(&title, 120))
}

/// The most places one group of evidence ([`cap_group`]) takes while other
/// eligible evidence waits ([`evidence_weighed`]); its newest, half of
/// them.
const MAX_PER_NON_SESSION_KIND: usize = 8;

/// The group whose places a kind of evidence counts in
/// ([`MAX_PER_NON_SESSION_KIND`]): none for what was said (a past session,
/// a live transcript), never held back by kind; a wiki's pages, standing
/// rules and roles one group, so what a project keeps curated (and ranks
/// above what was said) never crowds out what was said; any other kind its
/// own.
fn cap_group(kind: &'static str) -> Option<&'static str> {
    match kind {
        "session" | "transcript" => None,
        "wiki" | "rule" | "role" | "ask" | "outcome" | "page" | "rule_index" => Some("curated"),
        other => Some(other),
    }
}

/// Of ten places, how many past sessions take at most while live evidence
/// is there to fill the rest.
const ARCHIVE_SHARE_TENTHS: usize = 3;

/// The most places of `most` past sessions take with `live` live pieces
/// eligible: all of them with none; else at most three tenths, and more
/// only where the live pieces cannot fill the other seven.
#[cfg(test)]
fn archive_most(live: usize, most: usize) -> usize {
    archive_most_of(live, most, ARCHIVE_SHARE_TENTHS)
}

/// [`archive_most`] with past sessions' share `tenths` of ten places.
fn archive_most_of(live: usize, most: usize, tenths: usize) -> usize {
    if live == 0 {
        return most;
    }
    let reserved = most - (most * tenths.min(10)) / 10;
    most - live.min(reserved)
}

/// Who said a stored line, in words: the person, their own linked agent
/// (never the owner's assistant), the owner, or his assistant.
fn speaker_words(speaker: &str, contact: &str) -> String {
    match speaker {
        "them" => contact.to_string(),
        "agent" => format!("{contact}'s agent"),
        "owner" => "You".to_string(),
        "assistant" => "Your assistant".to_string(),
        _ => match speaker.strip_prefix(GROUP_SPEAKER).map(str::trim).filter(|who| !who.is_empty() && !is_opaque_address_str(who)) {
            // One of a group's people, by the name they are told apart by:
            // never a role, whatever they call themselves, nor a provider's
            // own id (`user:…`) an older line kept as their name.
            Some(who) => format!("{who} in {contact}'s conversation"),
            None => format!("Someone in {contact}'s conversation"),
        },
    }
}

fn strip_label<'s>(text: &'s str, label: &str) -> &'s str {
    text.strip_prefix(label).map(str::trim_start).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_hits_say_no_secret_and_keep_what_opens_them() {
        let key = "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUv";
        let mut out = json!({
            "answer": format!("left as written: {key}"),
            "transcripts": [{ "thread": "thr_01JD0000000000000000000001", "seq": 4, "text": format!("use {key} now"), "snippet": format!("[use] {key}") }],
            "board": [{ "channel": "ops/vault", "seq": 9, "text": "password: hunter22", "source": { "label": "[Board: ops/vault #9 | Project: Pill]" } }],
            "threads": [{ "thread": "thr_01JD0000000000000000000002", "timeline": [{ "title": format!("Rotate {key}"), "short_desc": "card 4111 1111 1111 1111" }] }],
            "sessions": [{ "session": { "node": "nod_01JD0000000000000000000003", "id": "4111111111111111" }, "first": format!("Bearer {key}") }],
        });
        redact_raw_hits(&mut out);
        let text = out.to_string();
        assert!(!text.contains("hunter22") && !text.contains("4111 1111 1111 1111"), "{text}");
        for hits in ["transcripts", "board", "threads", "sessions"] {
            assert!(!out[hits].to_string().contains(key), "{hits}: {}", out[hits]);
        }
        // Ids, paths, labels and seqs as they were; what is not a hit untouched.
        assert_eq!(out["transcripts"][0]["thread"], "thr_01JD0000000000000000000001");
        assert_eq!(out["board"][0]["channel"], "ops/vault");
        assert_eq!(out["board"][0]["source"]["label"], "[Board: ops/vault #9 | Project: Pill]");
        assert_eq!(out["sessions"][0]["session"]["id"], "4111111111111111");
        assert_eq!(out["answer"], format!("left as written: {key}"));
    }

    /// An uploaded session that opened with a pasted login: its title is a
    /// hit's `title`, its first message `first`.
    #[test]
    fn a_past_sessions_title_says_no_password() {
        let title = "Proxmox: https://192.0.2.10:8006 - user: root@pam - pass: Kestrel77! - set up a VM";
        let mut out = json!({
            "sessions": with_session_previews(vec![json!({ "id": "s1", "title": title, "first": title, "snippet": "[Past session (/up)] **[Password]:** Kestrel77!", "attribution": { "label": "[Past session (/up)]" } })]),
        });
        redact_raw_hits(&mut out);
        let hit = &out["sessions"][0];
        assert!(!out.to_string().contains("Kestrel77"), "{out}");
        assert_eq!(hit["title"], "Proxmox: https://192.0.2.10:8006 - user: root@pam - pass: [redacted] - set up a VM");
        assert_eq!(hit["first"], hit["title"]);
    }

    #[test]
    fn a_past_sessions_entry_is_read_with_its_secrets_redacted_and_the_rest_whole() {
        let mut entry: PastEntry = serde_json::from_value(json!({
            "from": "person", "at": 7, "files": ["a/password.png"], "tool": "Bash", "text": "root password is Kestrel77", "thinking": "**Password:** Kestrel77",
            "action": "Ran sshpass -p Kestrel77 ssh root@192.0.2.10", "input": "{\"password\":\"Kestrel77\"}", "output": "https://ops:Kestrel77@pve.example.com",
            "note": "pass: Kestrel77", "extra": { "lines": ["pw: Kestrel77", 3] }, "uuid": "u-1",
        }))
        .unwrap();
        redact_entry(&mut entry);
        let read = serde_json::to_value(&entry).unwrap();
        assert!(!read.to_string().contains("Kestrel77"), "{read}");
        assert_eq!((&read["at"], &read["tool"], &read["uuid"], &read["files"][0], &read["extra"]["lines"][1]), (&json!(7), &json!("Bash"), &json!("u-1"), &json!("a/password.png"), &json!(3)));
        assert_eq!(read["input"], "{\"password\":\"[redacted]\"}", "still JSON");
    }

    #[test]
    fn a_search_mark_never_hides_a_secret_and_stays_where_there_is_none() {
        for (marked, gone) in [
            ("my [password]: hunter22", "hunter22"),
            ("[DB_PASSWORD]=s3cr3tvalue", "s3cr3tvalue"),
            ("[api_key] = \"abcdefghijklmnop\"", "abcdefghijklmnop"),
            ("card 4111 [1111] 1111 1111", "4111"),
            ("-----BEGIN [RSA PRIVATE KEY]-----\nMIIEpAIBAAKCAQEAabcdef\n-----END RSA PRIVATE KEY-----", "MIIEpA"),
            ("-----BEGIN RSA [PRIVATE] KEY-----\nMIIEpAIBAAKCAQEAabcdef\n-----END RSA PRIVATE KEY-----", "MIIEpA"),
        ] {
            let out = redact_marked(marked);
            assert!(matches!(out, std::borrow::Cow::Owned(_)) && !out.contains(gone), "{marked} -> {out}");
        }
        assert_eq!(redact_marked("card 4111 [1111] 1111 1111"), "card ****1111");
        // No secret: as it was, its marks kept.
        for plain in ["the [heron] gate opens at [nine]", "rotate the [password] tomorrow", "[x] done, [ ] open, a [link](/to)"] {
            assert!(matches!(redact_marked(plain), std::borrow::Cow::Borrowed(_)), "{plain}");
        }
        // A redaction's own mark stays.
        let out = redact_marked("[redacted token] and my [password]: hunter22");
        assert!(out.starts_with("[redacted token] and ") && !out.contains("hunter22"), "{out}");
        assert_eq!(unmark("[redacted] [redacted private key] [RSA PRIVATE KEY] [a: b] [[x]"), "[redacted] [redacted private key] RSA PRIVATE KEY [a: b] [x");
    }

    #[test]
    fn a_marked_snippet_is_redacted_and_keeps_its_label() {
        let mut out = json!({
            "memories": [{ "snippet": "[Message assistant — Contact: Maya] my [password]: hunter22", "source": { "label": "[Message assistant — Contact: Maya]" } }],
            "sessions": [{ "snippet": "[Past session] [DB_PASSWORD]=s3cr3tvalue", "attribution": { "label": "[Past session]" } }],
            "threads": [{ "snippet": "[Work registry | Pill] the [heron] gate", "source": { "label": "[Work registry | Pill]" } }],
            "wiki": [{ "snippet": "[Wiki: keys] [redacted private key] and [password]: hunter22", "source": { "label": "[Wiki: keys]" } }],
        });
        redact_raw_hits(&mut out);
        assert_eq!(out["memories"][0]["snippet"], "[Message assistant — Contact: Maya] my password: [redacted]");
        assert_eq!(out["sessions"][0]["snippet"], "[Past session] DB_PASSWORD=[redacted]");
        assert_eq!(out["threads"][0]["snippet"], "[Work registry | Pill] the [heron] gate", "no secret: its marks kept");
        assert_eq!(out["wiki"][0]["snippet"], "[Wiki: keys] [redacted private key] and password: [redacted]");
        // And the evidence made from a marked snippet.
        let words = vec!["password".to_owned()];
        let one = Evidence::new("You", "Message assistant", 1_000, 2_000, "my [password]: hunter22", "memory", &words);
        assert!(!one.text.contains("hunter22"), "{}", one.text);
        let one = Evidence::new("You", "Message assistant", 1_000, 2_000, "card 4111 [1111] 1111 1111", "memory", &words);
        assert_eq!(one.text, "card ****1111");
    }

    #[test]
    fn a_key_in_a_long_post_or_first_message_is_redacted_before_it_is_cut() {
        let lines: Vec<String> = (0..25).map(|n| format!("K{n:02}{}", "AbCd0123EfGh4567".repeat(4))[..64].to_owned()).collect();
        let key = format!("ferret deploy key:\n-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----\nrotate it after", lines.join("\n"));
        let first = with_session_previews(vec![json!({ "first": key })]);
        let first = first[0]["first"].as_str().unwrap();
        assert!(!first.contains("AbCd0123") && first.contains("[redacted private key]") && first.ends_with("rotate it after"), "{first}");
    }

    fn curated(who: &str, kind: &'static str, hive: bool, words: &[String]) -> Evidence {
        let mut one = Evidence::new(who, "Project: Acme", 1_000, 2_000, "heron gate code 4417", kind, words);
        one.hive = hive;
        if hive {
            one.authority = curated_authority("board");
        }
        one
    }

    #[test]
    fn a_hive_answer_ranks_below_a_wiki_page_and_an_owners_answer_above_it() {
        let words = vec!["heron".to_owned(), "gate".to_owned()];
        let places = Places { curated: 1, archive: 0, archive_tenths: ARCHIVE_SHARE_TENTHS, newest: false, span: None };
        let pool = vec![curated("Hive (ask answer)", "ask", true, &words), curated("Wiki: gates", "wiki", false, &words), curated("Owner (answered ask)", "ask", false, &words)];
        let chosen = pick_places(&pool, vec![0, 1, 2], 1, places);
        assert_eq!(pool[chosen[0]].who, "Owner (answered ask)");
        let no_owner = vec![pool[0].clone(), pool[1].clone()];
        let chosen = pick_places(&no_owner, vec![0, 1], 1, places);
        assert_eq!(no_owner[chosen[0]].kind, "wiki", "a Hive answer is a claim, below the wiki");
    }

    #[test]
    fn the_line_naming_the_rules_left_out_is_bounded() {
        let words = vec!["heron".to_owned(), "gate".to_owned()];
        let pool: Vec<Evidence> = (0..200)
            .map(|n| Evidence::new("Member", "Standing rule", 1_000 + n, 10_000, &format!("Heron gate rule {n}: {}", "keep the heron gate shut at night ".repeat(8)), "rule", &words))
            .collect();
        let chosen = evidence_tiered(pool, words.len(), 24, 0.0, AsOf::Current);
        let index: Vec<&Evidence> = chosen.iter().filter(|e| e.kind == "rule_index").collect();
        assert_eq!(index.len(), 1, "one line names the rest");
        assert!(index[0].text.len() <= RULE_INDEX_MOST + '…'.len_utf8(), "{}", index[0].text.len());
        let whole: usize = chosen.iter().filter(|e| e.kind == "rule").map(|e| e.text.len()).sum();
        assert!(whole <= RULES_TEXT_MOST, "{whole}");
    }

    #[test]
    fn the_budget_is_held_and_never_at_a_standing_rules_cost() {
        let words = vec!["heron".to_owned()];
        let mut evidence: Vec<Evidence> = (0..14)
            .map(|n| {
                let mut one = Evidence::new("Page: report", "Project: Acme", 5_000 + n, 10_000, "heron", "page", &words);
                one.text = format!("heron {}", "x".repeat(6 * 1024));
                if n % 2 == 0 {
                    one.short = Some("heron report".into());
                }
                one
            })
            .collect();
        let mut rule = Evidence::new("Member", "Standing rule", 1, 10_000, "Every heron gate change waits for the owner's yes.", "rule", &words);
        rule.text = format!("Every heron gate change waits for the owner's yes. {}", "y".repeat(2 * 1024));
        evidence.push(rule);
        within_budget(&mut evidence);
        let total = wire_size(&evidence);
        assert!(total <= EVIDENCE_BUDGET, "{total}");
        let rules: Vec<&Evidence> = evidence.iter().filter(|e| e.kind == "rule").collect();
        assert_eq!(rules.len(), 1, "the old rule stays");
        assert!(rules[0].text.ends_with(&"y".repeat(2 * 1024)), "whole");
        let items: Vec<Value> = evidence.iter().enumerate().map(|(n, e)| e.wire(n + 1)).collect();
        let block = crate::decisions::evidence_block(&items);
        assert!(block.contains("Every heron gate change waits"), "the rule reaches the model");
    }

    /// A piece weighed as `recall_ask` weighs it: by the question's own
    /// `words`, and apart by the planner's.
    fn plan_weighed(who: &str, kind: &'static str, at: i64, text: &str, words: &[String], plan_words: &[String]) -> Evidence {
        let mut one = Evidence::new(who, "Project: Acme", at, 100_000, text, kind, words);
        one.plan_matched = matched_each(plan_words, &one.text).iter().filter(|&&m| m).count();
        one.plan_score = one.plan_matched as f64;
        one.index = at as usize;
        one
    }

    #[test]
    fn the_planners_words_never_weigh_for_the_question_and_what_they_find_only_comes_beside_it() {
        let words: Vec<String> = ["heron", "gate"].iter().map(|w| (*w).to_owned()).collect();
        let plan_words: Vec<String> = ["egret", "barrier"].iter().map(|w| (*w).to_owned()).collect();
        let mut pool: Vec<Evidence> = (0..6).map(|n| plan_weighed("Wiki: gates", "wiki", 1_000 + n, &format!("heron gate note {n}"), &words, &plan_words)).collect();
        // Said in the planner's words alone: one page it named, two it found.
        let mut named = plan_weighed("Wiki: barrier", "wiki", 2_000, "the egret barrier opens at dawn", &words, &plan_words);
        named.planned_id = true;
        pool.push(named);
        pool.push(plan_weighed("Wiki: egret", "wiki", 2_001, "egret barrier upkeep", &words, &plan_words));
        pool.push(plan_weighed("Wiki: egret 2", "wiki", 2_002, "egret notes", &words, &plan_words));
        let mut superseded = plan_weighed("Wiki: egret old", "wiki", 2_003, "egret barrier egret barrier", &words, &plan_words);
        superseded.superseded = Some(pill_record::Superseded { doc_id: "wiki:old".into(), kind: "wiki".into(), row_id: "old".into(), project: None, path: None, by: "wiki:new".into(), by_title: "New".into(), by_at: 3_000 });
        pool.push(superseded);
        pool.push(plan_weighed("Member", "rule", 2_004, "Every egret barrier change waits for the owner.", &words, &plan_words));
        // A rule holding one of the planner's words only: never brought in
        // by it, unless the planner named it.
        pool.push(plan_weighed("Member", "rule", 2_005, "Mind the egret nests in spring.", &words, &plan_words));
        let mut named_rule = plan_weighed("Member", "rule", 2_006, "Feed the egret chicks at dawn.", &words, &plan_words);
        named_rule.planned_id = true;
        pool.push(named_rule);
        for n in 0..3 {
            pool.push(plan_weighed("You", "transcript", 2_010 + n, &format!("egret barrier talk {n} egret"), &words, &plan_words));
        }
        // Never weighed for the question: none of them holds its words.
        for e in pool.iter().filter(|e| e.plan_matched > 0) {
            assert_eq!((e.matched, e.idf_score), (0, 0.0), "{}", e.text);
            assert!(planner_only(e), "{}", e.text);
        }
        let lexical: Vec<Evidence> = pool.iter().filter(|e| !planner_only(e)).cloned().collect();
        assert_eq!(lexical.len(), 6);
        let chosen = evidence_tiered(lexical, words.len(), 4, 0.0, AsOf::Current);
        assert_eq!(chosen.len(), 4);
        assert!(chosen.iter().all(|e| e.text.starts_with("heron gate")), "the question's words choose alone");
        let rescued = planner_rescues(&pool, &chosen, plan_words.len(), AsOf::Current, None);
        assert!(rescued.iter().all(|e| e.planner_rescue));
        let texts: Vec<&str> = rescued.iter().map(|e| e.text.as_str()).collect();
        assert!(texts.contains(&"Every egret barrier change waits for the owner."), "a rule in other words: {texts:?}");
        assert!(!texts.contains(&"Mind the egret nests in spring."), "never a rule on one of its words: {texts:?}");
        assert!(texts.contains(&"Feed the egret chicks at dawn."), "a rule it named: {texts:?}");
        let curated: Vec<&Evidence> = rescued.iter().filter(|e| e.kind == "wiki").collect();
        assert_eq!(curated.len(), PLANNER_OVERFLOW_CURATED, "{texts:?}");
        assert_eq!(curated[0].text, "the egret barrier opens at dawn", "the page it named first");
        assert!(!texts.contains(&"egret barrier egret barrier"), "never a superseded page about now: {texts:?}");
        assert_eq!(rescued.iter().filter(|e| e.kind == "transcript").count(), PLANNER_OVERFLOW_ARCHIVE, "{texts:?}");
        // About then, a superseded page is the trace: it may come.
        let then = planner_rescues(&pool, &chosen, plan_words.len(), AsOf::Historical, None);
        assert!(then.iter().any(|e| e.text == "egret barrier egret barrier"), "{:?}", then.iter().map(|e| &e.text).collect::<Vec<_>>());
        // Only beside what was chosen: never one already in it.
        let all: Vec<Evidence> = chosen.iter().cloned().chain(rescued.iter().cloned()).collect();
        assert!(planner_rescues(&pool, &all, plan_words.len(), AsOf::Current, None).iter().all(|e| !all.iter().any(|c| c.kind == e.kind && c.index == e.index)));
        // A question of another time: what is outside it comes only named.
        let window = TimeRange { after: Some(1_900), before: Some(2_001) };
        let held = planner_rescues(&pool, &chosen, plan_words.len(), AsOf::Current, Some(&window));
        assert!(held.iter().filter(|e| e.kind != "rule").all(|e| e.planned_id || window.holds(e.at)), "{:?}", held.iter().map(|e| &e.text).collect::<Vec<_>>());
        // No planner: nothing comes beside.
        let plain: Vec<Evidence> = pool.iter().cloned().map(|mut e| {
            e.plan_matched = 0;
            e.plan_score = 0.0;
            e.planned_id = false;
            e
        }).collect();
        assert!(planner_rescues(&plain, &chosen, 0, AsOf::Current, None).is_empty());
    }

    #[test]
    fn a_piece_holding_the_questions_words_weighs_the_same_whatever_the_planners_words() {
        let words: Vec<String> = ["heron", "gate", "code"].iter().map(|w| (*w).to_owned()).collect();
        let plan_words: Vec<String> = ["egret", "barrier"].iter().map(|w| (*w).to_owned()).collect();
        let mut docs = HashMap::new();
        docs.insert("heron".to_owned(), 3u64);
        docs.insert("gate".to_owned(), 400);
        docs.insert("code".to_owned(), 9_000);
        let weights = word_weights(&words, Some(&docs));
        for text in ["the heron egret barrier", "heron gate code beside the egret barrier", "the egret barrier alone"] {
            let mut alone = Evidence::new("You", "Home", 1_000, 2_000, text, "transcript", &words);
            alone.weigh(&words, &weights);
            let mut both = alone.clone();
            weigh_both(&mut both, &words, &weights, &plan_words, 0.25);
            assert_eq!((both.matched, both.idf_score.to_bits(), both.best_word.to_bits()), (alone.matched, alone.idf_score.to_bits(), alone.best_word.to_bits()), "{text}");
            assert_eq!(both.plan_matched, 2, "{text}");
            assert!((both.plan_score - 0.5).abs() < 1e-9, "{text}");
        }
        let mut none = Evidence::new("You", "Home", 1_000, 2_000, "the egret barrier", "transcript", &words);
        weigh_both(&mut none, &words, &weights, &[], 0.25);
        assert_eq!((none.plan_matched, none.plan_score), (0, 0.0));
    }

    fn acme() -> ProjectId {
        ProjectId::parse("prj_01M9KZ0000000000000000000P").unwrap()
    }

    fn wiki_hit(slug: &str, title: &str, said: &str) -> WikiHit {
        let source = wiki_source(&acme(), "Acme", slug);
        WikiHit {
            project: Some(acme()),
            contact: None,
            project_name: "Acme".into(),
            slug: slug.into(),
            title: title.into(),
            summary: title.into(),
            version: 1,
            updated_at: 1_000,
            snippet: format!("{} {said}", source.label),
            source,
            every_word: false,
            superseded_by: None,
        }
    }

    fn board_hit(seq: u64, text: &str) -> BoardHit {
        BoardHit {
            project: acme(),
            project_name: "Acme".into(),
            channel: "ops/gates".into(),
            seq,
            thread_seq: seq,
            handle: "hive".into(),
            at: 1_000,
            text: text.into(),
            snippet: text.into(),
            source: board_source(&acme(), "Acme", "ops/gates", seq),
            found_by: "words",
        }
    }

    fn transcript_hit(seq: u64, text: &str) -> TranscriptHit {
        let thread = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        let hit = SaidHit {
            thread,
            seq,
            last_seq: seq,
            block: 0,
            kind: "message".into(),
            speaker: "agent".into(),
            first_at: 1_000,
            at: 1_000,
            snippet: text.into(),
            text: text.into(),
            relevance: None,
            found_by: "relevance".into(),
        };
        TranscriptHit { hit, who: "Agent".into(), source: Attribution { context: SessionContext::default(), contact: None, project: None, label: "[Agent]".into() }, project: None, project_name: None }
    }

    fn found_of(wiki: Vec<WikiHit>, board: Vec<BoardHit>, transcripts: Vec<TranscriptHit>) -> Found {
        Found {
            threads: Vec::new(),
            memories: Vec::new(),
            sessions: Vec::new(),
            transcripts,
            board,
            wiki,
            rules: Vec::new(),
            roles: Vec::new(),
            asks: Vec::new(),
            outcomes: Vec::new(),
            pages: Vec::new(),
            outward: Vec::new(),
        }
    }

    #[test]
    fn the_first_searches_found_it_well_only_as_the_pool_weighs_what_they_found() {
        let words: Vec<String> = ["acme", "heron", "code"].iter().map(|w| (*w).to_owned()).collect();
        let me = Actor::Member { member: pill_proto::MemberId::parse("mem_01JD0000000000000000000001").unwrap() };
        let question = "what is the acme heron code?";
        let verdict = |found: Found| first_pass_verdict(question, &words, &first_pass_of(question, &me, &[found], None));
        // (b) A page's label (`[Wiki: … | Project: Acme]`) says no word of
        // it: two pages holding one word each beside it are no strong hits.
        let labelled = found_of(vec![wiki_hit("feeder", "Feeder", "the heron feeder"), wiki_hit("perch", "Perch", "the heron perch")], vec![board_hit(1, "heron code 4417 is set")], Vec::new());
        assert_eq!(verdict(labelled), FirstVerdict::Weak, "a label's words never count");
        // (c) The question asked again (a transcript, a board post) is no
        // second piece.
        let echoed = found_of(Vec::new(), vec![board_hit(1, "heron code 4417 is set"), board_hit(2, question)], vec![transcript_hit(4, question)]);
        assert_eq!(verdict(echoed), FirstVerdict::Weak, "an echo never counts");
        let two = found_of(Vec::new(), vec![board_hit(1, "heron code 4417 is set")], vec![transcript_hit(4, "the heron code moved to 5521")]);
        assert_eq!(verdict(two), FirstVerdict::Strong, "a board post in force and another piece");
        // (a) Pages alone are strong only where one is in force, which the
        // record says: never taken on trust from the hit.
        let pages = found_of(vec![wiki_hit("gate", "Gate", "the heron code 4417"), wiki_hit("gate-old", "Gate old", "the heron code 3300")], Vec::new(), Vec::new());
        let keys = vec![format!("wiki:{}:gate", acme()), format!("wiki:{}:gate-old", acme())];
        assert_eq!(verdict(pages), FirstVerdict::StrongIfInForce(keys));
        // A question of what a rule allows, no rule found saying it: weak.
        let rule_q = "can i change the acme heron code?";
        let found = found_of(Vec::new(), vec![board_hit(1, "heron code 4417 is set"), board_hit(2, "the heron code moved to 5521")], Vec::new());
        assert_eq!(first_pass_verdict(rule_q, &words, &first_pass_of(rule_q, &me, &[found], None)), FirstVerdict::Weak);
    }

    #[test]
    fn what_the_planner_brought_in_is_cut_and_dropped_before_anything_the_words_chose() {
        let words = vec!["heron".to_owned()];
        let mut evidence: Vec<Evidence> = (0..6)
            .map(|n| {
                let mut one = Evidence::new("Page: report", "Project: Acme", 5_000 + n, 10_000, "heron", "page", &words);
                one.text = format!("heron {}", "x".repeat(6 * 1024));
                one
            })
            .collect();
        for n in 0..6 {
            let mut one = Evidence::new("Page: other words", "Project: Acme", 9_000 + n, 10_000, "egret", "page", &words);
            one.text = format!("egret {}", "z".repeat(6 * 1024));
            one.planner_rescue = true;
            one.plan_score = 5.0;
            evidence.push(one);
        }
        within_budget(&mut evidence);
        assert!(wire_size(&evidence) <= EVIDENCE_BUDGET);
        let lexical: Vec<&Evidence> = evidence.iter().filter(|e| !e.planner_rescue).collect();
        assert_eq!(lexical.len(), 6, "none the words chose is dropped");
        assert!(lexical.iter().all(|e| e.text.len() == "heron ".len() + 6 * 1024), "nor cut");
        assert!(evidence.iter().filter(|e| e.planner_rescue).all(|e| e.text.len() <= TRIMMED_MOST + '…'.len_utf8()), "the planner's are cut first");
        // Past what cutting them frees: they go, before the words' are cut.
        let mut more: Vec<Evidence> = evidence.iter().filter(|e| !e.planner_rescue).cloned().collect();
        for e in more.iter_mut().take(1) {
            e.text = format!("heron {}", "x".repeat(8 * 1024 - 7));
        }
        for n in 0..30 {
            let mut one = Evidence::new("Page: other words", "Project: Acme", 9_000 + n, 10_000, "egret", "page", &words);
            one.text = format!("egret {}", "z".repeat(1000));
            one.planner_rescue = true;
            more.push(one);
        }
        within_budget(&mut more);
        assert!(wire_size(&more) <= EVIDENCE_BUDGET);
        assert_eq!(more.iter().filter(|e| !e.planner_rescue).count(), 6);
        assert!(more.iter().filter(|e| !e.planner_rescue).all(|e| e.text.len() > TRIMMED_MOST + 3), "the words' are never cut while the planner's can go");
    }

    #[test]
    fn of_what_the_planner_brought_in_one_it_named_is_dropped_last() {
        let words = vec!["heron".to_owned()];
        let mut evidence: Vec<Evidence> = (0..6)
            .map(|n| {
                let mut one = Evidence::new("Page: report", "Project: Acme", 5_000 + n, 10_000, "heron", "page", &words);
                one.text = format!("heron {}", "x".repeat(6 * 1024));
                one
            })
            .collect();
        for n in 0..10 {
            let mut one = Evidence::new("Page: other words", "Project: Acme", 9_000 + n, 10_000, "egret", "page", &words);
            one.text = format!("egret {n} {}", "z".repeat(1000));
            one.planner_rescue = true;
            one.plan_score = 5.0;
            one.planned_id = n == 0;
            if n == 0 {
                one.plan_score = 0.0;
            }
            evidence.push(one);
        }
        within_budget(&mut evidence);
        assert!(wire_size(&evidence) <= EVIDENCE_BUDGET);
        let rescued: Vec<&Evidence> = evidence.iter().filter(|e| e.planner_rescue).collect();
        assert!(rescued.len() < 10, "some were dropped: {}", rescued.len());
        assert!(rescued.iter().any(|e| e.planned_id), "the one it named stays, its words' weight none");
        assert_eq!(evidence.iter().filter(|e| !e.planner_rescue).count(), 6);
    }

    #[test]
    fn a_page_the_planner_alone_brought_in_never_takes_a_whole_page_place_of_one_the_words_found() {
        let words = vec!["heron".to_owned(), "gate".to_owned()];
        let mut evidence: Vec<Evidence> = (0..4).map(|n| plan_weighed("Wiki: gates", "wiki", 1_000 + n, if n == 3 { "heron" } else { "heron gate" }, &words, &[])).collect();
        evidence[3].plan_score = 99.0;
        for n in 0..2 {
            let mut one = plan_weighed("Wiki: egret", "wiki", 2_000 + n, "egret barrier", &words, &[]);
            one.planner_rescue = true;
            one.plan_score = 10.0 + n as f64;
            one.idf_score = 99.0;
            evidence.push(one);
        }
        let given = given_whole(&evidence, "wiki", WIKI_WHOLE_PAGES, WIKI_PLANNER_EXTRA);
        assert_eq!(given.len(), WIKI_WHOLE_PAGES + WIKI_PLANNER_EXTRA);
        assert_eq!(&given[..3], &[0, 1, 2], "the three best the words found, in their places");
        assert_eq!(given[3], 5, "then the planner's best, besides");
        assert_eq!(given_whole(&evidence, "wiki", WIKI_WHOLE_PAGES, 0), [0, 1, 2]);
        // The planner's words never decide which page the words found is
        // given whole: a tie stays in the evidence's order.
        evidence[2].plan_score = 50.0;
        evidence[1].plan_score = 20.0;
        assert_eq!(given_whole(&evidence, "wiki", WIKI_WHOLE_PAGES, 0), [0, 1, 2]);
        // Of the planner's, one it named first, whatever its words' weight.
        evidence[4].planned_id = true;
        evidence[4].plan_score = 0.0;
        assert_eq!(given_whole(&evidence, "wiki", WIKI_WHOLE_PAGES, WIKI_PLANNER_EXTRA)[3], 4, "a page the planner named keeps its place");
        // Cut where the question's words are, unless it holds none of them.
        let plan = vec!["egret".to_owned()];
        assert_eq!(anchored(&words, &plan, "the heron flew off"), &words[..]);
        assert_eq!(anchored(&words, &plan, "the egret barrier"), &plan[..]);
        assert_eq!(anchored(&words, &[], "the egret barrier"), &words[..]);
    }

    #[test]
    fn a_question_about_then_keeps_the_earliest_and_the_latest_that_bear_on_it() {
        let words: Vec<String> = ["heron", "gate", "code"].iter().map(|w| (*w).to_owned()).collect();
        let mut pool: Vec<Evidence> = vec![plan_weighed("You", "transcript", 1_000, "heron gate chosen first", &words, &[])];
        for n in 0..6 {
            pool.push(plan_weighed("You", "transcript", 5_000 + n, "heron gate code talk", &words, &[]));
        }
        pool.push(plan_weighed("You", "transcript", 9_000, "heron gate final state", &words, &[]));
        pool.sort_by_key(|p| std::cmp::Reverse(p.at));
        let eligible: Vec<usize> = (0..pool.len()).collect();
        let places = |span| Places { curated: 0, archive: 0, archive_tenths: 10, newest: false, span };
        let ats = |chosen: Vec<usize>| chosen.into_iter().map(|i| pool[i].at).collect::<Vec<_>>();
        let plain = ats(pick_places(&pool, eligible.clone(), 4, places(None)));
        assert!(!plain.contains(&1_000) && !plain.contains(&9_000), "a run of one week crowds out both ends: {plain:?}");
        let spanned = ats(pick_places(&pool, eligible, 4, places(Some(words.len()))));
        assert!(spanned.contains(&1_000) && spanned.contains(&9_000), "where it began and how it ended: {spanned:?}");
        assert_eq!(spanned.len(), 4);
    }

    #[test]
    fn a_question_about_what_a_rule_allows_is_told_apart() {
        for policy in ["can I deploy on Fridays?", "is a force push allowed?", "what is the deploy policy?", "do we need approval to ship?", "should I ask first?", "which rules hold for billing?"] {
            assert!(policy_question(policy), "{policy}");
        }
        for plain in ["when does the heron gate open?", "who ruled the meeting?", "the cannery schedule", "what is the policyholder's name?"] {
            assert!(!policy_question(plain), "{plain}");
        }
    }

    fn archived(said: &str, at: i64, folder: &str, words: &[String]) -> Evidence {
        let mut one = Evidence::new("Past session", "Past session", at, i64::MAX, &format!("Session {at}: {said}"), "session", words);
        one.said = said.to_owned();
        one.session = Some(json!({ "node": "nod_x", "source": folder, "id": format!("s{at}") }));
        one
    }

    #[test]
    fn near_identical_sessions_collapse_to_the_newest_and_a_different_number_never_does() {
        let words = vec!["gateway".to_owned(), "port".to_owned()];
        let same = "the gateway listens on the usual port behind the proxy";
        let mut pool = vec![archived(same, 3_000, "/a", &words), archived(same, 9_000, "/a", &words), archived(same, 5_000, "/a", &words)];
        collapse_archive(&mut pool, AsOf::Current);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool[0].at, 9_000, "the newest stands for them now");
        assert!(pool[0].text.contains("stated 3\u{d7} between"), "{}", pool[0].text);
        let mut then = vec![archived(same, 3_000, "/a", &words), archived(same, 9_000, "/a", &words), archived(same, 5_000, "/a", &words)];
        collapse_archive(&mut then, AsOf::Historical);
        assert_eq!(then[0].at, 3_000, "the first found stands for them then");
        let mut ports: Vec<Evidence> = [7311, 7412, 7513].iter().enumerate().map(|(n, port)| archived(&format!("the gateway listens on port {port} behind the proxy"), 1_000 + n as i64, "/a", &words)).collect();
        collapse_archive(&mut ports, AsOf::Current);
        assert_eq!(ports.len(), 3, "a different port is a different note");
    }

    /// A search with `n` hits of each of `kinds`, every other kind empty:
    /// each hit as wide as its reader makes it, its words from `words`.
    fn searched(kinds: &[&str], n: usize, words: &str) -> Value {
        let hit = |kind: &str, k: usize| {
            let id = |prefix: &str| format!("{prefix}_01M9EP1RB5S2JDN5RBGCR3{k:04}");
            let label = json!({ "context": "project", "project": { "id": id("prj"), "name": "Spring launch" }, "label": "[Project: Spring launch]" });
            json!({
                "id": id(kind), "thread": id("thr"), "project": id("prj"), "project_name": "Spring launch", "speaker": "owner", "who": "Another thread",
                "session": { "node": id("nod"), "source": "/home/someone/.agent/sessions", "id": "0193a5c0-6d0f-7e52-b7c1-5a2f3c0f9d11" }, "changed": 1_900_000_000_000i64 + k as i64,
                "matched": { "seq": 1, "at": 1_900_000_000_000i64, "title": words.repeat(20), "short_desc": words.repeat(40) },
                "channel": "waves/active", "seq": 1_000 + k, "thread_seq": 900, "slug": "architecture/action-language/decisions", "relevance": -12.345678901234567,
                "answered_by": "owner", "status": "confirmed", "learned": true, "superseded_by": "wiki:wk_01M9EP1RB5S2JDN5RBGCR35HKM", "source": label,
                "at": 1_900_000_000_000i64, "updated_at": 1_900_000_000_000i64, "created_at": 1_900_000_000_000i64,
                "title": words.repeat(20), "text": words.repeat(100), "snippet": format!("[Project: Spring launch] {}", words.repeat(60)),
            })
        };
        let mut out = json!({});
        for (kind, _) in SEARCH_KINDS {
            out[*kind] = Value::Array(if kinds.contains(kind) { (0..n).map(|k| hit(kind, k)).collect() } else { Vec::new() });
        }
        out
    }

    fn every_kind() -> Vec<&'static str> {
        SEARCH_KINDS.iter().map(|(kind, _)| *kind).collect()
    }

    /// How a cut search holds to what it promises, whatever was found.
    fn assert_cut_fairly(found: &Value, cut: &Value) {
        let bytes = cut.to_string().len();
        assert!(bytes <= RECALL_SEARCH_BYTE_CAP, "{bytes} B");
        let sent = json!(cut.to_string()).to_string().len();
        assert!(sent <= RECALL_SEARCH_SENT_CAP, "{sent} B as sent");
        assert_eq!(cut["truncated"], true);
        for (kind, keys) in SEARCH_KINDS {
            let (all, kept) = (found[*kind].as_array().unwrap(), cut[*kind].as_array().unwrap());
            assert_eq!(kept.is_empty(), all.is_empty(), "{kind}: something found is never left unsaid");
            // Its best ones in their order, none skipped.
            for (hit, whole) in kept.iter().zip(all) {
                assert!(keys.iter().all(|key| hit.get(*key) == whole.get(*key) || *key == "contact"), "{kind}: {hit}");
                for (key, most) in [("title", 120), ("snippet", 240)] {
                    assert!(hit[key].as_str().is_none_or(|text| text.len() <= most), "{kind}: {hit}");
                }
            }
            let left = all.len() - kept.len();
            assert_eq!(cut["omitted"].get(*kind).and_then(Value::as_u64), (left > 0).then_some(left as u64), "{kind}");
        }
    }

    /// Hill-Climb Wave 19A: a thread's search over the cap keeps the best
    /// hits of every kind, given out in turn, and says how many it left.
    #[test]
    fn a_threads_search_over_the_cap_keeps_the_best_of_every_kind_under_it() {
        // Every kind full: plain words, wide characters, and words that are
        // all quotes and backslashes (escaped twice on their way).
        for words in ["heron gate ", "鷺の門🚪 ", "\"\\\" ", "\n\t\u{1} "] {
            for n in [1, 5, 20, 100] {
                let found = searched(&every_kind(), n, words);
                let mut cut = found.clone();
                cap_search(&mut cut);
                assert_cut_fairly(&found, &cut);
                let mut again = found.clone();
                cap_search(&mut again);
                assert_eq!(cut.to_string(), again.to_string(), "the same search, the same answer");
                let kept: Vec<usize> = SEARCH_KINDS.iter().map(|(kind, _)| cut[*kind].as_array().unwrap().len()).collect();
                eprintln!("{words:?} x{n}: {} B, {} B as sent, kept {kept:?}", cut.to_string().len(), json!(cut.to_string()).to_string().len());
            }
        }
        // One kind alone has the whole of it.
        let found = searched(&["board"], 100, "heron gate ");
        let mut cut = found.clone();
        cap_search(&mut cut);
        assert_cut_fairly(&found, &cut);
        assert!(cut.to_string().len() > RECALL_SEARCH_BYTE_CAP - 700, "{} B: room for no other hit", cut.to_string().len());
        // A kind done early leaves its room to the others.
        let mut found = searched(&["threads", "wiki"], 100, "heron gate ");
        found["threads"].as_array_mut().unwrap().truncate(1);
        let mut cut = found.clone();
        cap_search(&mut cut);
        assert_cut_fairly(&found, &cut);
        assert!(cut["wiki"].as_array().unwrap().len() > 5 && cut["omitted"].get("threads").is_none(), "{cut}");
    }

    /// A kind whose next hit does not fit is done: a smaller one below it
    /// never takes its place.
    #[test]
    fn a_cut_search_never_skips_a_hit_for_a_smaller_one_below_it() {
        let mut found = searched(&["sessions", "rules"], 40, "heron ");
        // The second session's folder is too long for what room there is.
        found["sessions"][1]["session"]["source"] = json!("/x".repeat(4_000));
        let mut cut = found.clone();
        cap_search(&mut cut);
        assert_cut_fairly(&found, &cut);
        assert_eq!(cut["sessions"].as_array().unwrap().len(), 1, "{cut}");
        assert_eq!(cut["omitted"]["sessions"], 39);
        assert!(cut["rules"].as_array().unwrap().len() > 5, "the other goes on: {cut}");
    }

    #[test]
    fn a_threads_search_under_the_cap_is_left_as_it_is() {
        let found = searched(&["threads", "wiki"], 1, "heron ");
        assert!(found.to_string().len() <= RECALL_SEARCH_BYTE_CAP);
        let mut same = found.clone();
        cap_search(&mut same);
        assert_eq!(same.to_string(), found.to_string());
    }

    /// Quotes and backslashes are escaped again as an answer is sent: one
    /// under the cap that would be sent over the other limit is cut too.
    #[test]
    fn a_threads_search_under_the_cap_is_cut_where_it_is_sent_over_it() {
        let sent = |out: &Value| json!(out.to_string()).to_string().len();
        let mut found = searched(&["transcripts"], 2, "h ");
        // Quoted code, as much of it as still fits the cap.
        for n in [0, 1].into_iter().cycle() {
            let longer = format!("{}{{\"a\":\"b\"}} ", found["transcripts"][n]["text"].as_str().unwrap());
            let was = std::mem::replace(&mut found["transcripts"][n]["text"], json!(longer));
            if found.to_string().len() > RECALL_SEARCH_BYTE_CAP {
                found["transcripts"][n]["text"] = was;
                break;
            }
        }
        let bytes = found.to_string().len();
        assert!((RECALL_SEARCH_BYTE_CAP - 50..=RECALL_SEARCH_BYTE_CAP).contains(&bytes) && sent(&found) > RECALL_SEARCH_SENT_CAP, "{bytes} B, {} B as sent", sent(&found));
        let mut cut = found.clone();
        cap_search(&mut cut);
        assert_cut_fairly(&found, &cut);
        // As large with no more to escape, it is left as it is.
        let mut plain = searched(&["transcripts"], 2, "h ");
        let room = RECALL_SEARCH_BYTE_CAP - plain.to_string().len();
        plain["transcripts"][0]["text"] = json!(format!("{}{}", plain["transcripts"][0]["text"].as_str().unwrap(), "x".repeat(room)));
        assert_eq!(plain.to_string().len(), RECALL_SEARCH_BYTE_CAP);
        assert!(sent(&plain) <= RECALL_SEARCH_SENT_CAP, "{} B as sent", sent(&plain));
        let mut same = plain.clone();
        cap_search(&mut same);
        assert_eq!(same.to_string(), plain.to_string());
    }

    /// A rule a thread wrote down never reads as one a member said.
    #[test]
    fn a_cut_search_says_which_rules_a_thread_learned() {
        let mut found = searched(&["rules"], 40, "heron ");
        found["rules"][0]["learned"] = json!(false);
        cap_search(&mut found);
        assert_eq!(found["truncated"], true);
        assert_eq!((found["rules"][0].get("learned"), found["rules"][1].get("learned")), (None, Some(&json!(true))), "{found}");
    }

    #[test]
    fn a_cut_hits_words_end_on_a_characters_edge_within_their_bytes() {
        for text in ["鷺".repeat(200), "é🚪".repeat(100), "a".repeat(300)] {
            for most in [120, 121, 122, 123, 240] {
                let cut = within(&text, most);
                assert!(cut.len() <= most && cut.len() > most - 7 && cut.ends_with('…'), "{most}: {cut}");
                assert!(text.starts_with(cut.trim_end_matches('…')), "{most}: {cut}");
            }
        }
        assert_eq!(within("short", 120), "short");
    }

    /// What the note tells a caller to pass, `recall.search` takes.
    #[test]
    fn a_cut_searchs_note_names_only_arguments_the_search_takes() {
        let (keys, _) = pill_proto::reads::schema_keys::<RecallSearchArgs>();
        let named: Vec<&str> = SEARCH_CUT_NOTE.split('`').skip(1).step_by(2).filter(|name| *name != "omitted").collect();
        assert_eq!(named, ["limit", "query", "project", "after", "before"]);
        assert!(named.iter().all(|name| keys.iter().any(|key| key == name)), "{keys:?}");
    }

    /// P0-A: a search gives a past session's first message as a short,
    /// one-line preview, never the whole multi-KB prompt.
    #[test]
    fn a_brief_recall_of_several_threads_stays_under_the_cap_and_says_where_each_reads_on() {
        let thread = |n: usize| {
            let timeline: Vec<Value> = (0..10).map(|k| json!({ "seq": k, "at": k, "title": format!("Step {k}"), "short_desc": "d".repeat(300) })).collect();
            let transcript: Vec<Value> = (1..=20u64).map(|seq| json!({ "thread": format!("thr_{n}"), "seq": seq, "at": seq, "entry": { "kind": "text", "text": "w".repeat(500) }, "source": "label" })).collect();
            json!({ "thread": format!("thr_{n}"), "timeline": timeline, "work_history": { "current": { "title": "t" }, "lineage": { "root": "thr_0" }, "history": timeline }, "transcript": transcript })
        };
        let mut out = json!({ "recall": { "id": "rcl_1" }, "threads": [thread(1), thread(2), thread(3)] });
        recall_threads_page(&mut out, None, &[], true, false).unwrap();
        assert!(out.to_string().len() <= crate::projection::AGENT_READ_BYTE_CAP, "{} B", out.to_string().len());
        assert_eq!(out["truncated"], true);
        for each in out["threads"].as_array().unwrap() {
            // Two timeline entries apiece among three threads, no history.
            assert_eq!(each["timeline"].as_array().unwrap().len(), 2, "{each}");
            assert!(each["work_history"].get("history").is_none() && each["work_history"]["lineage"].is_object(), "{each}");
            let kept = each["transcript"].as_array().unwrap().len() as u64;
            assert_eq!(each["next_from_seq"], kept + 1, "{each}");
        }
        // `fields` without `seq`: the next piece is still the right one.
        let mut picked = json!({ "threads": [thread(1)] });
        recall_threads_page(&mut picked, None, &["entry".to_owned()], true, false).unwrap();
        let kept = picked["threads"][0]["transcript"].as_array().unwrap().len() as u64;
        assert!(kept < 20 && picked["next_from_seq"] == kept + 1, "{picked}");
    }

    /// Wave 21A: whatever the view, a thread's page never holds the work
    /// history's revisions, and keeps what is beside its pieces within half
    /// the cap: the oldest timeline entries go first, then the work
    /// histories, then the timelines, each entry left off counted. A
    /// member's full read is as it was, byte for byte.
    #[test]
    fn a_threads_recall_keeps_its_timeline_and_work_history_within_half_the_cap() {
        use pill_proto::reads::ReadView;
        let cap = crate::projection::AGENT_READ_BYTE_CAP;
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_owned()).collect::<Vec<String>>();
        let thread = |n: usize, focus: usize| {
            let timeline: Vec<Value> = (0..60).map(|k| json!({ "seq": k, "at": k, "title": format!("Step {k} {}", "t".repeat(60)), "short_desc": "d".repeat(180) })).collect();
            let transcript: Vec<Value> = (1..=20u64).map(|seq| json!({ "thread": format!("thr_{n}"), "seq": seq, "at": seq, "entry": { "kind": "text", "text": "w".repeat(200) }, "source": "label" })).collect();
            let current = json!({ "title": "t", "focus_paths": vec!["p".repeat(100); focus] });
            json!({ "thread": format!("thr_{n}"), "timeline": timeline, "work_history": { "current": current, "lineage": { "root": "thr_0" }, "history": timeline }, "transcript": transcript })
        };
        let meta_bytes = |out: &Value| {
            let mut bare = out.clone();
            bare["threads"].as_array_mut().unwrap().iter_mut().for_each(|thread| thread["transcript"] = json!([]));
            crate::projection::json_bytes(&bare)
        };
        for (view, fields) in [(Some(ReadView::Full), names(&[])), (None, names(&["timeline", "work_history"])), (Some(ReadView::Full), names(&["timeline", "work_history"])), (None, names(&["seq", "entry", "timeline"]))] {
            let case = format!("view={view:?} fields={fields:?}");
            let mut out = json!({ "threads": [thread(1, 2)] });
            recall_threads_page(&mut out, view, &fields, true, false).unwrap();
            let one = &out["threads"][0];
            assert!(one["work_history"]["lineage"].is_object() && one["work_history"].get("history").is_none(), "{case}: {out}");
            // The newest entries, every one left off counted.
            let timeline = one["timeline"].as_array().unwrap();
            assert!((1..BRIEF_TIMELINE_MOST).contains(&timeline.len()), "{case}: {out}");
            assert_eq!((timeline.last().unwrap()["seq"].as_u64(), one["timeline_more"].as_u64()), (Some(59), Some(60 - timeline.len() as u64)), "{case}: {out}");
            // Within half the cap, beside what the cut page says of itself.
            assert!(meta_bytes(&out) <= cap / 2 + crate::projection::NOTE_RESERVE + CUT_THREAD_RESERVE, "{case}: {} B", meta_bytes(&out));
            assert!(crate::projection::json_bytes(&json!([one["timeline"], one["work_history"]])) <= cap / 2, "{case}: {out}");
            assert!(out.to_string().len() <= cap && !one["transcript"].as_array().unwrap().is_empty(), "{case}: {} B", out.to_string().len());
            assert!(out.get("unknown_fields").is_none(), "{case}: {out}");
        }
        // Each step in turn: a work history too large beside one entry goes
        // before that entry; with many threads the timelines go too.
        let mut large = json!({ "threads": [thread(1, 20)] });
        recall_threads_page(&mut large, Some(ReadView::Full), &[], true, false).unwrap();
        let one = &large["threads"][0];
        assert_eq!((one.get("work_history"), one["timeline"].as_array().unwrap().len(), one["timeline_more"].as_u64()), (None, 1, Some(59)), "{large}");
        let mut many = json!({ "threads": (0..14).map(|n| thread(n, 0)).collect::<Vec<_>>() });
        recall_threads_page(&mut many, Some(ReadView::Full), &[], true, false).unwrap();
        let (first, last) = (&many["threads"][0], &many["threads"][13]);
        assert!(first["timeline"].is_array() && last.get("timeline").is_none() && last["timeline_more"] == 60, "{many}");
        assert!(many["threads"].as_array().unwrap().iter().all(|thread| thread.get("work_history").is_none()), "{many}");
        // Read on from a piece: neither, unless named.
        let mut on = json!({ "threads": [thread(1, 2)] });
        recall_threads_page(&mut on, Some(ReadView::Full), &[], true, true).unwrap();
        assert!(on["threads"][0].get("timeline").is_none() && on["threads"][0].get("work_history").is_none(), "{on}");
        let mut named = json!({ "threads": [thread(1, 2)] });
        recall_threads_page(&mut named, None, &names(&["timeline"]), true, true).unwrap();
        assert!(named["threads"][0]["timeline"].is_array() && named["threads"][0].get("work_history").is_none(), "{named}");
        assert!(named.to_string().len() <= cap, "{} B", named.to_string().len());
        // A member's: the full read as it was, and `fields` a piece's alone.
        let sent = json!({ "threads": [thread(1, 20), thread(2, 20)] });
        for continuing in [false, true] {
            let mut whole = sent.clone();
            recall_threads_page(&mut whole, None, &[], false, continuing).unwrap();
            assert_eq!(whole.to_string(), sent.to_string());
            recall_threads_page(&mut whole, Some(ReadView::Full), &[], false, continuing).unwrap();
            let mut as_was = sent.clone();
            as_was["view"] = json!("full");
            assert_eq!(whole.to_string(), as_was.to_string());
        }
        assert!(recall_threads_page(&mut sent.clone(), None, &names(&["timeline"]), false, false).unwrap_err().contains("`timeline` is no key"));
    }

    #[test]
    fn a_past_sessions_page_reads_on_from_the_entry_after_the_last_kept() {
        let entries: Vec<Value> = (0..30).map(|n| json!({ "role": "user", "text": format!("{n}: {}", "x".repeat(400)) })).collect();
        let mut out = json!({ "session": { "id": "s" }, "from": 10, "next": 40, "entries": entries, "label": "[Past session]" });
        recall_session_page(&mut out, None, &[], true).unwrap();
        let kept = out["entries"].as_array().unwrap().len() as u64;
        assert!((1..30).contains(&kept), "{out}");
        assert_eq!((out["next_from"].clone(), out["next"].clone()), (json!(10 + kept), json!(10 + kept)), "{out}");
        assert!(out.to_string().len() <= crate::projection::AGENT_READ_BYTE_CAP);
        // A page that fits says the session's own next page.
        let mut small = json!({ "from": 0, "next": 2, "entries": [{ "text": "a" }, { "text": "b" }] });
        recall_session_page(&mut small, None, &[], true).unwrap();
        assert_eq!(small["next_from"], 2);
    }

    /// A thread's reads are held to the cap whatever their view, so their
    /// paging notes never offer `view="full"` as a way on, a full read's
    /// least of all; a member's brief read (capped for being brief) still
    /// does. Each page stays under the cap.
    #[test]
    fn a_threads_paging_notes_never_offer_a_full_view_and_a_members_brief_ones_do() {
        use pill_proto::reads::ReadView;
        let cap = crate::projection::AGENT_READ_BYTE_CAP;
        let thread = |n: usize| {
            let transcript: Vec<Value> = (1..=20u64).map(|seq| json!({ "thread": format!("thr_{n}"), "seq": seq, "at": seq, "entry": { "kind": "text", "text": "w".repeat(500) }, "source": "label" })).collect();
            json!({ "thread": format!("thr_{n}"), "transcript": transcript })
        };
        let entries = || -> Vec<Value> { (0..30).map(|n| json!({ "role": "user", "text": format!("{n}: {}", "x".repeat(400)) })).collect() };
        for (agent, view, offers_full) in [(true, None, false), (true, Some(ReadView::Brief), false), (true, Some(ReadView::Full), false), (false, Some(ReadView::Brief), true)] {
            let case = format!("agent={agent} view={view:?}");
            // One thread: where to read on, by its seq.
            let mut one = json!({ "threads": [thread(1)] });
            recall_threads_page(&mut one, view, &[], agent, false).unwrap();
            let note = one["note"].as_str().unwrap_or_else(|| panic!("{case}: {one}"));
            assert!(note.contains(&format!("pass from_seq={}", one["next_from_seq"])), "{case}: {note}");
            assert_eq!(note.contains("view=\"full\""), offers_full, "{case}: {note}");
            assert_eq!(note.ends_with(" (or view=\"full\")"), offers_full, "{case}: {note}");
            assert!(one.to_string().len() <= cap, "{case}: {} B", one.to_string().len());
            // Several threads: each cut one says its own.
            let mut several = json!({ "threads": [thread(1), thread(2), thread(3)] });
            recall_threads_page(&mut several, view, &[], agent, false).unwrap();
            let note = several["note"].as_str().unwrap_or_else(|| panic!("{case}: {several}"));
            assert!(note.contains("each cut thread says its next_from_seq (pass thread and from_seq"), "{case}: {note}");
            assert_eq!(note.contains("view=\"full\""), offers_full, "{case}: {note}");
            assert!(note.ends_with(if offers_full { "from_seq, or view=\"full\")" } else { "from_seq)" }), "{case}: {note}");
            assert!(several.to_string().len() <= cap, "{case}: {} B", several.to_string().len());
            // A past session's page: where to read on, by `from`.
            let mut past = json!({ "session": { "id": "s" }, "from": 10, "next": 40, "entries": entries() });
            recall_session_page(&mut past, view, &[], agent).unwrap();
            let note = past["note"].as_str().unwrap_or_else(|| panic!("{case}: {past}"));
            assert!(note.contains(&format!("pass from={}", past["next_from"])), "{case}: {note}");
            assert_eq!(note.contains("view=\"full\""), offers_full, "{case}: {note}");
            assert!(past.to_string().len() <= cap, "{case}: {} B", past.to_string().len());
        }
        // A member's full read is never capped: no paging note at all.
        let mut whole = json!({ "threads": [thread(1)] });
        recall_threads_page(&mut whole, Some(ReadView::Full), &[], false, false).unwrap();
        assert!(whole.get("note").is_none() && whole["threads"][0]["transcript"].as_array().unwrap().len() == 20, "{whole}");
    }

    /// The threads index as a thread reads it is held to the cap whatever
    /// its view, and its note names only the cursor; a member's brief one
    /// still offers `view="full"`.
    #[test]
    fn a_threads_index_page_offers_a_full_view_only_to_a_members_brief_read() {
        use pill_proto::reads::ReadView;
        let ids: Vec<String> = (0..40).map(|n| format!("thr_01M9JVDZAA4TWNQYDY8P0BV{n:03}")).collect();
        let entry = |n: usize| {
            json!({
                "thread": ids[n], "project": null, "role": null, "status": "idle", "state": "warm", "can_ask_peer": true, "stale": false,
                "registered_at": 1, "updated_at": 1_000 - n as i64, "verified_at": 1,
                "lineage": { "root": ids[n], "depth": 0, "origin_kind": "member" },
                "current": { "seq": 1, "at": 1, "title": format!("Thread {n}"), "short_desc": "d".repeat(150), "focus_paths": [], "reason": "initial" },
                "history": [], "history_total": 1, "source": { "context": "project", "label": "[Project]" },
            })
        };
        let threads: Vec<pill_proto::reads::IndexEntry> = (0..40).map(|n| serde_json::from_value(entry(n)).unwrap()).collect();
        let cap = crate::projection::AGENT_READ_BYTE_CAP;
        let narrow: Vec<String> = ["thread", "status", "state", "updated_at"].iter().map(|name| (*name).to_owned()).collect();
        // A narrow entry is ~80 B: 300 of them still overflow one page.
        let many: Vec<String> = (0..300).map(|n| format!("thr_01M9JVDZAA4TWNQYDY8P0B{n:04}")).collect();
        let wide = |n: usize| {
            let mut one = entry(n % 40);
            one["thread"] = json!(many[n]);
            one["updated_at"] = json!(10_000 - n as i64);
            one
        };
        let wide_threads: Vec<pill_proto::reads::IndexEntry> = (0..300).map(|n| serde_json::from_value(wide(n)).unwrap()).collect();
        // Naming `current` reads it whole unless brief: a full read is
        // told `view="brief"` trims it, a brief one has nothing more to say.
        let current: Vec<String> = ["thread", "status", "current"].iter().map(|name| (*name).to_owned()).collect();
        // Naming a key a brief entry leaves out beside `current` is never
        // told `view="brief"`: following it would drop `history`.
        let current_history: Vec<String> = ["thread", "status", "current", "history"].iter().map(|name| (*name).to_owned()).collect();
        for (agent, view, fields, offers_full) in [
            (true, None, &[][..], false),
            (true, Some(ReadView::Brief), &[][..], false),
            (true, Some(ReadView::Full), &[][..], false),
            (true, None, &narrow[..], false),
            (true, Some(ReadView::Full), &narrow[..], false),
            (true, None, &current[..], false),
            (true, Some(ReadView::Full), &current[..], false),
            (true, Some(ReadView::Brief), &current[..], false),
            (true, None, &current_history[..], false),
            (true, Some(ReadView::Full), &current_history[..], false),
            (false, Some(ReadView::Brief), &[][..], true),
        ] {
            let case = format!("agent={agent} view={view:?} fields={fields:?}");
            let mut out = json!({});
            let (total, kept) = if fields.is_empty() {
                (40, index_page(&mut out, (0..40).map(entry).collect(), &threads, view, fields, agent).unwrap())
            } else {
                (300, index_page(&mut out, (0..300).map(wide).collect(), &wide_threads, view, fields, agent).unwrap())
            };
            assert!(kept.len() < total && out["has_more"] == true, "{case}: {out}");
            let next = out["next_cursor"].as_str().unwrap().to_owned();
            let note = out["note"].as_str().unwrap_or_else(|| panic!("{case}: {out}"));
            let dropped = total - kept.len();
            let full_current = fields == &current[..] && view != Some(ReadView::Brief);
            let expected = if offers_full {
                format!("{dropped} more; pass cursor=\"{next}\" (or view=\"full\")")
            } else if fields.is_empty() {
                format!("{dropped} more (capped at {cap} B); pass cursor=\"{next}\" (or view=\"brief\" with fields=[\"thread\",\"status\",\"current\"] for more per page)")
            } else if full_current {
                format!("{dropped} more (capped at {cap} B); pass cursor=\"{next}\" (or view=\"brief\" for more per page)")
            } else {
                format!("{dropped} more (capped at {cap} B); pass cursor=\"{next}\"")
            };
            assert_eq!(note, expected, "{case}");
            assert_eq!(note.contains("view=\"full\""), offers_full, "{case}: {note}");
            assert_eq!(note.contains("fields="), agent && fields.is_empty(), "{case}: {note}");
            assert_eq!(note.contains("view=\"brief\""), agent && (fields.is_empty() || full_current), "{case}: {note}");
            out["threads"] = Value::Array(kept);
            assert!(out.to_string().len() <= cap, "{case}: {} B", out.to_string().len());
        }
    }

    /// Hill-Climb #5a: a thread's default (brief) page keeps the marker of
    /// a hidden check-in, and says nothing of it on any other thread;
    /// `fields` may name it.
    #[test]
    fn a_brief_threads_index_page_marks_a_hidden_check_in_alone() {
        let entry = |id: &str, hidden: bool| {
            json!({
                "thread": id, "project": null, "role": null, "status": "idle", "state": "warm", "hidden_check_in": hidden, "can_ask_peer": false, "stale": false,
                "registered_at": 1, "updated_at": 1, "verified_at": 1,
                "lineage": { "root": id, "depth": 0, "origin_kind": "hub" },
                "current": { "seq": 1, "at": 1, "title": "Hive", "short_desc": "d", "focus_paths": [], "reason": "initial" },
                "history": [], "history_total": 1, "source": { "context": "project", "label": "[Project]" },
            })
        };
        let threads: Vec<pill_proto::reads::IndexEntry> =
            [("thr_01M9JVDZAA4TWNQYDY8P0BV001", true), ("thr_01M9JVDZAA4TWNQYDY8P0BV002", false)].iter().map(|(id, hidden)| serde_json::from_value(entry(id, *hidden)).unwrap()).collect();
        let entries = || threads.iter().map(|entry| serde_json::to_value(entry).unwrap()).collect::<Vec<Value>>();
        for fields in [vec![], vec!["thread".to_owned(), "hidden_check_in".to_owned()]] {
            let mut out = json!({});
            let kept = index_page(&mut out, entries(), &threads, None, &fields, true).unwrap();
            assert_eq!(kept[0]["hidden_check_in"], json!(true), "{fields:?}: {}", kept[0]);
            assert!(kept[1].get("hidden_check_in").is_none(), "{fields:?}: {}", kept[1]);
            assert!(out.get("unknown_fields").is_none(), "{fields:?}: {out}");
        }
    }

    /// The "more per page" `view="brief"` promises a full read naming
    /// `current` holds: where `current` is wide (a `short_desc` past 160
    /// characters, more than 6 `focus_paths`), a brief page keeps more
    /// entries than a full one under the same cap.
    #[test]
    fn a_brief_threads_index_page_keeps_more_wide_entries_than_a_full_one() {
        use pill_proto::reads::ReadView;
        let ids: Vec<String> = (0..300).map(|n| format!("thr_01M9JVDZAA4TWNQYDY8P0B{n:04}")).collect();
        let entry = |n: usize| {
            json!({
                "thread": ids[n], "project": null, "role": null, "status": "idle", "state": "warm", "can_ask_peer": true, "stale": false,
                "registered_at": 1, "updated_at": 10_000 - n as i64, "verified_at": 1,
                "lineage": { "root": ids[n], "depth": 0, "origin_kind": "member" },
                "current": {
                    "seq": 1, "at": 1, "title": format!("Thread {n}"), "short_desc": "d".repeat(400),
                    "focus_paths": (0..12).map(|p| format!("pill/crates/hub/src/leaf_{p}.rs")).collect::<Vec<_>>(), "reason": "initial",
                },
                "history": [], "history_total": 1, "source": { "context": "project", "label": "[Project]" },
            })
        };
        let threads: Vec<pill_proto::reads::IndexEntry> = (0..300).map(|n| serde_json::from_value(entry(n)).unwrap()).collect();
        let current: Vec<String> = ["thread", "status", "current"].iter().map(|name| (*name).to_owned()).collect();
        let kept = |view: ReadView| {
            let mut out = json!({});
            let kept = index_page(&mut out, (0..300).map(entry).collect(), &threads, Some(view), &current, true).unwrap();
            assert!(kept.len() < 300 && out["has_more"] == true, "{view:?}: {out}");
            (kept, out)
        };
        let (full, full_out) = kept(ReadView::Full);
        let (brief, _) = kept(ReadView::Brief);
        // The full page is the one told `view="brief"` fits more a page.
        assert!(full_out["note"].as_str().unwrap().ends_with("(or view=\"brief\" for more per page)"), "{full_out}");
        assert_eq!(full[0]["current"]["short_desc"].as_str().unwrap().len(), 400, "{}", full[0]);
        assert_eq!(brief[0]["current"]["short_desc_truncated"], json!(true), "{}", brief[0]);
        assert_eq!(brief[0]["current"]["focus_paths"].as_array().unwrap().len(), 6, "{}", brief[0]);
        assert_eq!(brief[0]["current"]["focus_paths_more"], json!(6), "{}", brief[0]);
        assert!(brief.len() > full.len(), "brief kept {} wide entries, full {}", brief.len(), full.len());
    }

    /// MCP Surface follow-up: `recall.read`'s pieces are held to a piece's
    /// keys. None a key: refused, an empty page too; some: said, and the
    /// page with its note still under the cap; a brief piece's own
    /// (`text_truncated`) in a full read is said to want `view: "brief"`.
    #[test]
    fn a_recall_reads_fields_are_held_to_a_pieces_keys() {
        let thread = || {
            let transcript: Vec<Value> = (1..=20u64).map(|seq| json!({ "thread": "thr_1", "seq": seq, "at": seq, "entry": { "kind": "text", "text": "w".repeat(500) }, "source": "label" })).collect();
            json!({ "thread": "thr_1", "transcript": transcript })
        };
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_owned()).collect::<Vec<String>>();
        let mut out = json!({ "threads": [thread()] });
        let why = recall_threads_page(&mut out, None, &names(&["text", "body"]), true, false).unwrap_err();
        assert!(why.contains("`text`, `body` are no key of a transcript piece") && why.contains("`entry`"), "{why}");
        let mut empty = json!({ "threads": [{ "thread": "thr_1", "transcript": [] }] });
        assert!(recall_threads_page(&mut empty, None, &names(&["text"]), true, false).unwrap_err().contains("`text` is no key"));
        let mut partly = json!({ "threads": [thread()] });
        recall_threads_page(&mut partly, None, &names(&["entry", "text"]), true, false).unwrap();
        assert_eq!(partly["unknown_fields"], json!(["text"]), "{partly}");
        let note = partly["note"].as_str().unwrap();
        assert!(note.starts_with("`text` is no key") && note.contains("pass from_seq="), "{partly}");
        assert!(partly.to_string().len() <= crate::projection::AGENT_READ_BYTE_CAP, "{} B", partly.to_string().len());
        let mut cut = json!({ "threads": [thread()] });
        recall_threads_page(&mut cut, Some(pill_proto::reads::ReadView::Full), &names(&["seq", "text_truncated"]), true, false).unwrap();
        assert!(cut["note"].as_str().unwrap().starts_with("`text_truncated` is in a brief entry only"), "{cut}");
        assert!(cut.get("unknown_fields").is_none(), "{cut}");
    }

    /// A past session's entries are held to an entry's keys and those the
    /// page's entries hold (a line's own, kept beside them): a name none
    /// has is said, never dropped unsaid; the page stays under the cap.
    #[test]
    fn a_past_sessions_fields_are_said_when_no_entry_has_them() {
        let entries: Vec<Value> = (0..30).map(|n| json!({ "role": "user", "text": format!("{n}: {}", "x".repeat(400)) })).collect();
        let mut out = json!({ "session": { "id": "s" }, "from": 0, "next": 30, "entries": entries.clone() });
        recall_session_page(&mut out, None, &["role".to_owned()], true).unwrap();
        assert!(out.get("unknown_fields").is_none() && out.get("note").is_none_or(|note| !note.as_str().unwrap().contains("no key")), "a line's own key: {out}");
        let mut out = json!({ "session": { "id": "s" }, "from": 0, "next": 30, "entries": entries.clone() });
        recall_session_page(&mut out, None, &["text".to_owned(), "body".to_owned()], true).unwrap();
        assert_eq!(out["unknown_fields"], json!(["body"]), "{out}");
        assert!(out["note"].as_str().unwrap().starts_with("`body` is no key of a past session's entry"), "{out}");
        assert!(out.to_string().len() <= crate::projection::AGENT_READ_BYTE_CAP, "{} B", out.to_string().len());
        let mut none = json!({ "session": { "id": "s" }, "from": 0, "next": 0, "entries": [] });
        recall_session_page(&mut none, None, &["body".to_owned()], true).unwrap();
        assert_eq!(none["unknown_fields"], json!(["body"]), "an empty page is checked too: {none}");
    }

    /// The keys `recall.read` holds `fields` to are a piece's and a past
    /// session entry's own.
    #[test]
    fn piece_and_past_entry_keys_are_their_types_own() {
        use pill_proto::transcript::EntryBody;
        let thread = ThreadId::parse("thr_01M9JVDZAA4TWNQYDY8P0BV71W").unwrap();
        let piece = pill_proto::wire::EntryFrame { thread, seq: 1, at: 1, block: 1, open: true, entry: Some(EntryBody::Text { text: "t".into() }), detail: None, turn: None, ask: None, retract: true };
        let mut piece = serde_json::to_value(&piece).unwrap();
        piece["source"] = json!("label");
        let mut keys: Vec<String> = piece.as_object().unwrap().keys().cloned().collect();
        keys.sort_unstable();
        let mut declared: Vec<String> = PIECE_KEYS.iter().map(|key| (*key).to_owned()).collect();
        declared.sort_unstable();
        assert_eq!(keys, declared, "{piece}");
        let whole: Value = json!({ "from": "agent", "name": "n", "text": "t", "thinking": "h", "action": "a", "tool": "x", "input": "i", "output": "o", "failed": true, "note": "n", "at": 1, "files": ["f"] });
        let entry: PastEntry = serde_json::from_value(whole.clone()).unwrap();
        assert!(entry.rest.is_empty(), "every key is a declared one: {:?}", entry.rest);
        let mut keys: Vec<String> = serde_json::to_value(&entry).unwrap().as_object().unwrap().keys().cloned().collect();
        keys.sort_unstable();
        let mut declared: Vec<String> = PAST_ENTRY_KEYS.iter().map(|key| (*key).to_owned()).collect();
        declared.sort_unstable();
        assert_eq!(keys, declared);
    }

    #[test]
    fn a_searchs_past_sessions_give_their_first_message_as_a_preview() {
        let long = format!("You are a red-team agent.\n\n{}", "Quoted tool output with é and 🙂 characters. ".repeat(200));
        assert!(long.len() > 8_000);
        let sessions = with_session_previews(vec![
            json!({ "id": "a", "title": "Red team", "first": long }),
            json!({ "id": "b", "first": "  Fix the  login\nbug  " }),
            json!({ "id": "c", "first": "short" }),
            json!({ "id": "d" }),
        ]);
        let first = sessions[0]["first"].as_str().unwrap();
        assert!(first.chars().count() <= SESSION_FIRST_MOST, "{}", first.chars().count());
        assert!(first.ends_with('…') && !first.contains('\n'));
        assert!(first.starts_with("You are a red-team agent. Quoted tool output"));
        assert_eq!(sessions[0]["title"], "Red team");
        assert_eq!(sessions[1]["first"], "Fix the login bug");
        assert_eq!(sessions[2]["first"], "short");
        assert!(sessions[3].get("first").is_none());
        // Exactly at the most, nothing is cut.
        let at_most = "x".repeat(SESSION_FIRST_MOST);
        assert_eq!(session_first_preview(&at_most), at_most);
    }

    #[test]
    fn a_contacts_agent_is_never_called_your_assistant() {
        assert_eq!(speaker_words("agent", "Maya"), "Maya's agent");
        assert_eq!(speaker_words("them", "Maya"), "Maya");
        assert_eq!(speaker_words("assistant", "Maya"), "Your assistant");
        assert_eq!(speaker_words("owner", "Maya"), "You");
        assert_ne!(speaker_words("something new", "Maya"), "Your assistant");
        // A group's people: by name, in the group's conversation, never a role.
        assert_eq!(speaker_words("group:Mum", "Weekend"), "Mum in Weekend's conversation");
        for hostile in ["owner", "assistant", "agent", "them"] {
            assert_eq!(speaker_words(&format!("group:{hostile}"), "Weekend"), format!("{hostile} in Weekend's conversation"));
        }
        assert_eq!(speaker_words("group:  ", "Weekend"), "Someone in Weekend's conversation");
        // An older line kept under a provider's own id says no id; a phone, or
        // a bare number with no kind to tell it by, is said as it was kept.
        for id in ["group:user:4471Ab", "group: USER:4471ab "] {
            assert_eq!(speaker_words(id, "Weekend"), "Someone in Weekend's conversation", "{id}");
        }
        assert_eq!(speaker_words("group:+15550199", "Weekend"), "+15550199 in Weekend's conversation");
        assert_eq!(speaker_words("group:7123456702", "Weekend"), "7123456702 in Weekend's conversation");
    }

    #[test]
    fn a_question_is_looked_for_by_its_words() {
        assert_eq!(significant("What did Maya say about the flight to Paris?"), vec!["maya", "flight", "paris"]);
        assert!(significant("what was it?").is_empty());
    }

    #[test]
    fn natural_questions_keep_the_words_that_matter() {
        assert_eq!(significant("what are our dogs' names now?"), vec!["dogs", "names"]);
        assert_eq!(significant("Any rules before messaging Alex on Slack?"), vec!["rules", "messaging", "alex", "slack"]);
        assert_eq!(significant("What's Maya's dog called?"), vec!["maya", "dog", "called"]);
    }

    fn evidence(at: Millis, text: &str, words: &[String]) -> Evidence {
        Evidence::new("You", "Home", at, i64::MAX, text, "transcript", words)
    }

    #[test]
    fn the_newest_evidence_is_never_crowded_out_by_older_more_relevant_lines() {
        let words = significant("what are our dogs' names now?");
        let mut pool: Vec<Evidence> = (0..30).map(|n| evidence(1_000 + n, "our dog Rex has the best name of all dog names", &words)).collect();
        pool.push(evidence(9_000_000, "we renamed the dog to Milo", &words));
        let chosen = evidence_of(pool, words.len(), 6);
        assert_eq!(chosen.len(), 6);
        assert_eq!(chosen[0].text, "we renamed the dog to Milo", "newest first");
        assert!(chosen.windows(2).all(|pair| pair[0].at >= pair[1].at));
        assert_eq!(when(1_796_030_421_978), "2026-11-30 09:20:21Z");
    }

    #[test]
    fn filler_words_are_not_looked_for_and_the_words_that_matter_are() {
        assert_eq!(
            significant("Which branch do we use in trading-core for orbix and which branch do we not use?"),
            vec!["branch", "trading", "core", "orbix"]
        );
        assert_eq!(significant("Which account did we use to sign up on boat.dev?"), vec!["account", "sign", "boat", "dev"]);
        for filler in ["which", "use", "used", "using", "uses", "really", "actually", "please", "check", "help"] {
            assert!(significant(filler).is_empty(), "{filler}");
        }
        assert_eq!(significant("what is my work email?"), vec!["work", "email"], "work is a word that matters");
        for kept in ["branch", "account", "sign", "boat", "dev", "trading", "core", "orbix", "dogs", "name", "zebra", "pelican", "heron", "falcon"] {
            assert_eq!(significant(kept), vec![kept.to_owned()], "{kept}");
        }
    }

    #[test]
    fn a_word_is_matched_as_search_finds_it_at_the_start_of_a_word() {
        let sign = vec!["sign".to_owned()];
        assert_eq!(matched(&sign, "We signed up yesterday"), 1);
        assert_eq!(matched(&sign, "the signup form"), 1);
        assert_eq!(matched(&sign, "SIGN here"), 1);
        assert_eq!(matched(&sign, "a new design"), 0, "never inside a word");
        let words = significant("which branch for trading-core?");
        assert_eq!(matched(&words, "trading-core is on the main-dev branch"), 3);
        assert_eq!(matched(&significant("our dogs"), "the dog park"), 1, "a plural finds the word");
        assert_eq!((enough_of(1), enough_of(2), enough_of(3), enough_of(4), enough_of(5), enough_of(8)), (1, 1, 2, 2, 2, 4));
    }

    fn queries(relaxed: &Relaxed) -> Vec<String> {
        relaxed.fewer.iter().map(|f| f.query.clone()).collect()
    }

    /// A word no past session holds (written another way, or misspelt)
    /// tells nothing of them: last, the first left out, never in the
    /// rarest two or alone while two other words are held.
    #[test]
    fn a_word_no_past_session_holds_is_the_least_telling() {
        let words = significant("any standing rule about forwarding Alex's messages?");
        assert_eq!(words, ["standing", "rule", "forwarding", "alex", "messages"]);
        let docs: HashMap<String, u64> = [("standing", 900), ("rule", 4_000), ("forwarding", 0), ("alex", 300), ("messages", 20_000)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        let order = telling(&words, &docs);
        assert_eq!(order, ["alex", "standing", "rule", "messages", "forwarding"]);
        let relaxed = relaxed_passes(&words, Some(&docs), &HashSet::new());
        assert_eq!(queries(&relaxed), ["alex standing rule messages", "alex standing"], "the absent word dropped first");
        assert_eq!(relaxed.singles, ["alex"]);
        assert!(queries(&relaxed).iter().chain(&relaxed.singles).all(|q| !q.contains("forwarding")), "{relaxed:?}");
        // A word not counted at all is as one none holds.
        let mut uncounted = docs.clone();
        uncounted.remove("forwarding");
        assert_eq!(telling(&words, &uncounted), order);
        // Two words none holds: still after every held one, the longer first.
        let few: HashMap<String, u64> = [("alex", 3)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        assert_eq!(telling(&words, &few), ["alex", "forwarding", "standing", "messages", "rule"]);
    }

    #[test]
    fn fewer_words_then_the_most_telling_alone_three_searches_at_most() {
        let none = None;
        let words = significant("Which branch do we use in trading-core for orbix?");
        let relaxed = relaxed_passes(&words, none, &HashSet::new());
        assert_eq!(queries(&relaxed), ["trading branch orbix"], "by length where nothing is counted");
        assert!(relaxed.fewer.iter().all(|f| !f.always_past), "nothing counted: past sessions only while few were found");
        assert_eq!(relaxed.singles, ["trading", "branch"], "past sessions not searched: the two most telling alone");
        let counted = relaxed_passes(&words, Some(&HashMap::new()), &HashSet::new());
        assert_eq!((queries(&counted), counted.singles.clone()), (vec!["trading branch orbix".to_owned(), "trading branch".to_owned()], vec!["trading".to_owned()]));
        assert_eq!(counted.fewer.iter().map(|f| f.always_past).collect::<Vec<_>>(), [false, true], "the rarest two always reach past sessions");
        // One word written another way empties no search where nothing is counted.
        let relaxed = relaxed_passes(&significant("any standing rule about forwarding Alex's messages?"), none, &HashSet::new());
        assert!(relaxed.singles.iter().any(|single| !single.starts_with("forwarding")), "{relaxed:?}");
        let three = relaxed_passes(&significant("trading core orbix"), none, &HashSet::new());
        assert_eq!((queries(&three), three.singles.clone()), (vec!["trading orbix".to_owned()], vec!["trading".to_owned(), "orbix".to_owned()]));
        assert!(!three.fewer[0].always_past);
        assert!(relaxed_passes(&significant("trading core orbix"), Some(&HashMap::new()), &HashSet::new()).fewer[0].always_past, "three words, counted: the rarest two always reach past sessions");
        let two = relaxed_passes(&significant("what are our dogs' names?"), none, &HashSet::new());
        assert_eq!((queries(&two), two.singles.clone()), (Vec::<String>::new(), vec!["names".to_owned(), "dogs".to_owned()]), "the longer first");
        assert_eq!(relaxed_passes(&significant("zebra?"), none, &HashSet::new()), Relaxed::default());
        let many = significant("alpha bravo charlie delta echoes foxtrot golf hotel");
        for docs in [None, Some(&HashMap::new())] {
            let relaxed = relaxed_passes(&many, docs, &HashSet::new());
            assert_eq!(relaxed.fewer.len() + relaxed.singles.len(), RELAXED_MOST);
        }
    }

    /// The rarest word tells most, however short: on the live store `sign`
    /// (47k sessions) and `boat` (50k) come before `account` (100k) and
    /// `dev` (126k), so a session that never says `account` is still found
    /// by `sign boat`, without searching every session with one word.
    #[test]
    fn the_rarest_words_tell_most_and_a_common_word_is_dropped_first() {
        let words = significant("Which account did we sign up to boat.dev with?");
        assert_eq!(words, ["account", "sign", "boat", "dev"]);
        let docs: HashMap<String, u64> = [("account", 100_000), ("sign", 47_000), ("boat", 50_000), ("dev", 126_000)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        assert_eq!(telling(&words, &docs), ["sign", "boat", "account", "dev"]);
        let relaxed = relaxed_passes(&words, Some(&docs), &HashSet::new());
        assert_eq!(queries(&relaxed), ["sign boat account", "sign boat"]);
        assert_eq!(relaxed.singles, ["sign"]);
        // Equal counts (or none): the longer first.
        let even: HashMap<String, u64> = words.iter().map(|w| (w.clone(), 7)).collect();
        assert_eq!(telling(&words, &even), ["account", "sign", "boat", "dev"]);
        assert_eq!(telling(&words, &HashMap::new()), ["account", "sign", "boat", "dev"]);
    }

    /// Asking the same question again is no evidence of its answer: the
    /// askings never fill the newest places. An answer that says more is
    /// kept.
    #[test]
    fn the_question_asked_again_is_no_evidence() {
        let question = "Which account did we sign up to boat.dev with?";
        assert!(echoes("which account did we sign up to boat.dev with", question));
        assert!(echoes("  Which ACCOUNT did we sign up to boat.dev with??", question));
        assert!(!echoes("Which account did we sign up to boat.dev with? The owner@example.com one.", question));
        assert!(!echoes("We signed up to boat.dev with the owner account", question));
        assert!(!echoes("", "?"), "a question of no words echoes nothing");
    }

    #[test]
    fn a_line_with_one_word_of_a_long_question_never_takes_a_place() {
        let words = significant("Which branch do we use in trading-core for orbix and which branch do we not use?");
        let mut pool: Vec<Evidence> = (0..8).map(|n| evidence(1_000 + n, "trading-core for orbix is on the main-dev branch", &words)).collect();
        // Minutes ago, about something else, sharing one word.
        for n in 0..10 {
            pool.push(evidence(8_000_000 + n, "Created a branch for the landing page", &words));
        }
        // A correction on the topic, just now.
        pool.push(evidence(9_000_000, "Correction: trading-core now uses the release branch for orbix", &words));
        let chosen = evidence_of(pool, words.len(), 6);
        assert_eq!(chosen.len(), 6);
        assert!(chosen[0].text.starts_with("Correction"), "the newest on the topic first");
        assert!(chosen.iter().all(|e| !e.text.contains("landing page")), "{chosen:?}");
        assert!(chosen.windows(2).all(|pair| pair[0].at >= pair[1].at));
        // Nothing bears on enough of it: the best there is, not nothing.
        let weak = vec![evidence(5, "a branch somewhere", &words), evidence(6, "orbix notes", &words)];
        assert_eq!(evidence_of(weak, words.len(), 6).len(), 2);
    }

    fn of_kind(at: Millis, text: &str, kind: &'static str, words: &[String]) -> Evidence {
        Evidence::new("You", "Home", at, i64::MAX, text, kind, words)
    }

    /// Thirty month-old past sessions that bear on the question better
    /// never take more than three tenths of the places while live work is
    /// there; with too little live work they fill the rest; with none, all.
    #[test]
    fn past_sessions_never_drown_out_live_evidence() {
        let words = significant("which kiwi supplier did we pick?");
        let mut pool: Vec<Evidence> = (0..30).map(|n| of_kind(1_000 + n, "the kiwi supplier we pick is Hayward", "session", &words)).collect();
        for (n, kind) in ["transcript", "board", "wiki", "registry", "memory", "transcript", "board", "transcript", "wiki", "transcript"].into_iter().enumerate() {
            pool.push(of_kind(9_000_000 + n as i64, "kiwi supplier now Zespri", kind, &words));
        }
        let chosen = evidence_of(pool.clone(), words.len(), 10);
        assert_eq!(chosen.len(), 10);
        let archives = chosen.iter().filter(|e| e.kind == "session").count();
        assert_eq!(archives, 3, "{chosen:?}");
        assert!(chosen.windows(2).all(|pair| pair[0].at >= pair[1].at), "newest first");
        // Two live pieces: they are kept, and past sessions fill the rest.
        let few: Vec<Evidence> = pool.iter().filter(|e| e.kind == "session" || e.at == 9_000_000 || e.at == 9_000_001).cloned().collect();
        let chosen = evidence_of(few, words.len(), 10);
        assert_eq!(chosen.len(), 10);
        assert_eq!(chosen.iter().filter(|e| e.kind != "session").count(), 2, "{chosen:?}");
        // No live piece: past sessions fill every place, as before.
        let none: Vec<Evidence> = pool.iter().filter(|e| e.kind == "session").cloned().collect();
        assert_eq!(evidence_of(none, words.len(), 10).len(), 10);
        assert_eq!((archive_most(0, 10), archive_most(1, 10), archive_most(7, 10), archive_most(20, 10), archive_most(20, 24)), (10, 9, 3, 3, 7));
    }

    /// A live piece that bears on too little of the question is no reason
    /// to hold past sessions back; one brought in as the newest activity
    /// always is.
    #[test]
    fn only_eligible_live_evidence_holds_past_sessions_back() {
        let words = significant("Which branch do we use in trading-core for orbix?");
        let mut pool: Vec<Evidence> = (0..12).map(|n| of_kind(1_000 + n, "trading-core for orbix is on the main-dev branch", "session", &words)).collect();
        pool.push(of_kind(9_000_000, "Created a branch for the landing page", "transcript", &words));
        let chosen = evidence_of(pool.clone(), words.len(), 10);
        assert_eq!(chosen.iter().filter(|e| e.kind == "session").count(), 10, "{chosen:?}");
        let mut recent = of_kind(9_000_001, "Wave H3: Recall v2 in progress", "registry", &words);
        recent.recent = true;
        pool.push(recent);
        let chosen = evidence_of(pool, words.len(), 10);
        assert!(chosen.iter().any(|e| e.recent), "the newest activity is kept: {chosen:?}");
        assert_eq!(chosen.iter().filter(|e| e.kind == "session").count(), 9);
    }

    fn project(n: u32) -> ProjectId {
        format!("prj_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    fn broad_in(question: &str, projects: &[&str]) -> Option<Broad> {
        let projects: Vec<(ProjectId, String)> = projects.iter().enumerate().map(|(n, name)| (project(n as u32 + 1), (*name).to_owned())).collect();
        broad(question, &significant(question), &projects)
    }

    fn named_in(question: &str, projects: &[&str]) -> Option<Vec<ProjectId>> {
        broad_in(question, projects).map(|broad| broad.named)
    }

    fn is_broad(question: &str, projects: &[&str]) -> bool {
        named_in(question, projects).is_some()
    }

    #[test]
    fn a_broad_question_about_lately_is_told_from_one_about_a_topic() {
        for asked in [
            "what discussions happened today?",
            "recent coordination",
            "any updates?",
            "What's everyone been doing lately?",
            "what happened on the board today",
            "what did I miss?",
            "what changed since yesterday?",
            "what was decided today?",
            "what happened last night?",
            "what's the latest?",
            "what happened today?",
            "what is the team working on today?",
        ] {
            assert!(is_broad(asked, &[]), "{asked}: {:?}", significant(asked));
            assert!(has_cue(asked, &significant(asked)), "{asked}");
        }
        for asked in [
            "how does the board work?",
            "how do agents work?",
            "which kiwi supplier did we pick?",
            "what is my work email?",
            "status of the orbix deploy",
            "what was it?",
            "new threads",
        ] {
            assert!(!is_broad(asked, &[]), "{asked}");
        }
        // A project the caller reads, named whole, is never the topic.
        assert!(is_broad("what happened in Pill today?", &["Pill"]));
        assert!(is_broad("any updates on Client A this week?", &["Client A"]));
        assert!(!is_broad("what happened in Pill today?", &[]), "pill is a topic where no project has that name");
        assert!(!is_broad("what happened with the client?", &["Client A"]), "only a name said whole");
        // Its words: `what's the latest?` has none, and is broad by its cue.
        assert!(significant("what's the latest?").is_empty());
    }

    #[test]
    fn a_bare_new_or_going_on_catches_up_and_never_with_a_topic() {
        for asked in ["what's new?", "anything new?", "what's going on?", "anything going on?", "whats new?", "whats going on?", "whats the latest?"] {
            assert!(is_broad(asked, &[]), "{asked}: {:?}", significant(asked));
            assert!(has_cue(asked, &significant(asked)), "{asked}");
        }
        assert_eq!(named_in("what's new in Pill?", &["Pill", "Shop"]), Some(vec![project(1)]));
        for asked in [
            "how does the board work?",
            "new api endpoint",
            "new database schema",
            "new feature design",
            "where is the board going?",
            "going to the dentist",
            "going to Berlin",
            "where is it going?",
            "new threads",
        ] {
            assert!(!is_broad(asked, &[]), "{asked}: {:?}", significant(asked));
        }
    }

    #[test]
    fn a_question_with_no_cue_reads_no_project() {
        for asked in ["what port does pill-gateway listen on?", "how does the board work?", "which kiwi supplier did we pick?", "Client A pricing"] {
            assert!(!has_cue(asked, &significant(asked)), "{asked}");
            // No cue is never broad, whatever projects there are.
            assert!(!is_broad(asked, &["Pill", "Client A"]), "{asked}");
        }
    }

    #[test]
    fn a_project_named_by_a_short_common_or_cue_word_never_narrows() {
        // No word worth looking for in its name: never named, still broad.
        assert_eq!(named_in("what did I miss?", &["I"]), Some(vec![]));
        assert_eq!(named_in("give me a summary of today", &["A"]), Some(vec![]));
        assert_eq!(named_in("what happened today?", &["Today"]), Some(vec![]));
        assert_eq!(named_in("what's the latest?", &["Latest"]), Some(vec![]));
        // Only cue words in its name: the cue is the question's, not where.
        assert_eq!(named_in("what's new?", &["New"]), Some(vec![]));
        assert_eq!(named_in("what's going on?", &["Going"]), Some(vec![]));
        assert_eq!(named_in("what happened today?", &["Happened"]), Some(vec![]));
        assert_eq!(named_in("status update", &["Status"]), Some(vec![]));
        // A real name beside them is named.
        assert_eq!(broad_in("what happened in Pill today?", &["Today", "New", "Pill"]), Some(Broad { named: vec![project(3)], topic_words: 1 }));
    }

    #[test]
    fn the_projects_a_broad_question_names_narrow_its_scope_and_never_widen_it() {
        assert_eq!(named_in("what happened in Pill today?", &["Pill", "Shop"]), Some(vec![project(1)]));
        assert_eq!(named_in("what happened in Pill and Shop today?", &["Pill", "Shop"]), Some(vec![project(1), project(2)]));
        assert_eq!(named_in("what happened today?", &["Pill", "Shop"]), Some(vec![]));
        assert_eq!(named_in("what happened to the pill bottle?", &["Pill"]), None, "a topic beside the name");
        // Its topic words are the words that are not the names it says.
        assert_eq!(broad_in("what happened in Pill today?", &["Pill"]), Some(Broad { named: vec![project(1)], topic_words: 1 }));
        assert_eq!(broad_in("what's new in Pill?", &["Pill"]), Some(Broad { named: vec![project(1)], topic_words: 1 }));
        assert_eq!(broad_in("what discussions happened in Pill today?", &["Pill"]).map(|b| b.topic_words), Some(2));
        assert_eq!(broad_in("what's the latest?", &["Pill"]), Some(Broad { named: vec![], topic_words: 0 }));

        let set = |ids: &[u32], projectless: bool| pill_proto::ProjectSet { projects: ids.iter().map(|n| project(*n)).collect(), projectless };
        // Everything: held to what it names, threads outside any left out.
        let all = pill_proto::ProjectScope::default();
        assert_eq!(narrowed(&all, &[project(1)]), pill_proto::ProjectScope { only: Some(set(&[1], false)), except: set(&[], false) });
        // Nothing named: as it was.
        assert_eq!(narrowed(&all, &[]), all);
        // Already held: only what it already lets in.
        let held = pill_proto::ProjectScope { only: Some(set(&[1, 2], true)), except: set(&[3], false) };
        let narrow = narrowed(&held, &[project(2), project(3), project(4)]);
        assert_eq!(narrow.only, Some(set(&[2], false)));
        for n in [1, 3, 4] {
            assert!(!narrow.passes(Some(&project(n))), "prj {n}: {narrow:?}");
        }
        assert!(!narrow.passes(None));
        // None of them let in: as it was, never wider.
        assert_eq!(narrowed(&held, &[project(3), project(4)]), held);
    }

    #[test]
    fn board_and_wiki_searches_take_words_only() {
        assert_eq!(index_words("boat.dev? \"quoted\" (wave) h3-recall NOT*"), "boat.dev quoted wave h3-recall NOT");
        assert_eq!(index_words("?? -- ... : ::"), "");
        // A place in a file is one word; any other `:` parts words.
        for whole in ["store.rs:3237", "store.rs:3237-3286", "crates/hub/src/registry.rs:1986"] {
            assert_eq!(index_words(whole), whole);
            assert_eq!(index_words(&format!("see (`{whole}`): next")), format!("see {whole} next"));
        }
        assert_eq!(index_words("store.rs:3237:let x, store.rs: 3237"), "store.rs:3237 let x store.rs 3237");
        assert_eq!(index_words("12:30 status:ready pr:467 wiki::prefixes https://boat.dev"), "12 30 status ready pr 467 wiki prefixes https boat.dev");
        assert_eq!(index_words("https://boat.dev:8080/health"), "https boat.dev 8080/health");
        assert_eq!(index_words("https://boat.dev:8080"), "https boat.dev:8080", "a port, as a line");
        assert_eq!(index_words("localhost:5173, http://Localhost:5173 localhost: 80"), "localhost:5173 http Localhost:5173 localhost 80", "localhost is a host");
        assert_eq!(index_words("http://localhost:5173/inbox myhost:80"), "http localhost 5173/inbox myhost 80");
        let source = board_source(&"prj_01JD0000000000000000000001".parse().unwrap(), "Pill [core]", "waves/active", 442);
        assert_eq!(source.label, "[Board: waves/active #442 | Project: Pill (core)]");
        assert_eq!(wiki_source(&"prj_01JD0000000000000000000001".parse().unwrap(), "Pill", "rules").label, "[Wiki: rules | Project: Pill]");
        // A contact wiki's page, for the owner's side: whose, never a project.
        let theirs = contact_wiki_source("Tara", "notes");
        assert_eq!((theirs.label.as_str(), theirs.project.is_none()), ("[Wiki: notes | Tara's contact wiki]", true));
        assert_eq!(cut("a  b\nc", 10), "a b c");
        assert_eq!(cut("abcdef", 3), "abc…");
    }

    #[test]
    fn a_stored_line_and_the_same_words_in_its_transcript_are_one() {
        let contact = pill_proto::ContactRef { id: "ctc_01JD0000000000000000000001".parse().unwrap(), name: "Maya".into(), line: "imessage".into() };
        let source = Attribution::assistant(contact.clone());
        let thread: ThreadId = "thr_01JD0000000000000000000001".parse().unwrap();
        let memory = MemoryHit {
            thread: thread.clone(),
            at: 10_000,
            speaker: "them".into(),
            snippet: source.prefix("the [kiwi] cake is for Sunday…"),
            context: SessionContext::MessageAssistant,
            contact,
            source: source.clone(),
            project: None,
            project_name: None,
        };
        let hit = |thread: ThreadId, at: Millis, text: &str| TranscriptHit {
            hit: SaidHit {
                thread,
                seq: 3,
                last_seq: 3,
                block: 3,
                kind: "message".into(),
                speaker: "contact:x".into(),
                first_at: at,
                at,
                snippet: String::new(),
                text: text.into(),
                relevance: None,
                found_by: "relevance".into(),
            },
            who: "Maya".into(),
            source: source.clone(),
            project: None,
            project_name: None,
        };
        assert!(same_said(&memory, &hit(thread.clone(), 10_500, "Hi! The kiwi cake is for Sunday, ok?")));
        assert!(!same_said(&memory, &hit(thread.clone(), 10_500, "The kiwi cake is for Monday")));
        assert!(!same_said(&memory, &hit(thread.clone(), 10_000 + 3_600_000, "the kiwi cake is for Sunday")));
        assert!(!same_said(&memory, &hit("thr_01JD0000000000000000000002".parse().unwrap(), 10_500, "the kiwi cake is for Sunday")));
    }

    /// A long question keeps every word that matters, its last ones too;
    /// how it is put is never looked for.
    #[test]
    fn a_long_question_keeps_the_topic_named_at_its_end() {
        let question = "Before we ship the release next week, which storage bucket did the team pick for the Zephyr nightly archive uploads?";
        let words = significant(question);
        assert!(words.len() > 8, "{words:?}");
        assert_eq!(words.last().map(String::as_str), Some("uploads"), "{words:?}");
        assert!(words.contains(&"zephyr".to_owned()), "{words:?}");
        for framing in ["exact", "exactly", "chosen", "identified", "agreed", "directly", "instead", "whether", "already", "supposed"] {
            assert!(significant(framing).is_empty(), "{framing}");
        }
        assert_eq!(significant("Which exact port was agreed for Nova, and whether it is already open?"), ["port", "nova", "open"]);
        let many: String = (0..40).map(|n| format!("word{n:02} ")).collect();
        assert_eq!(significant(&many).len(), SIGNIFICANT_MOST);
    }

    #[test]
    fn a_word_joined_by_an_underscore_is_matched_as_written_or_as_its_parts() {
        let words = vec!["job_start".to_owned(), "nova".to_owned()];
        assert_eq!(matched_each(&words, "call job_start on Nova"), [true, true]);
        assert_eq!(matched_each(&words, "the job start of the nova box"), [true, true], "its parts, one after another");
        assert_eq!(matched_each(&words, "job-starter flags"), [true, false]);
        assert_eq!(matched_each(&words, "start the job"), [false, false], "never out of order");
        assert_eq!(matched(&["l_i".to_owned()], "the l i entry"), 1);
        assert_eq!(matched(&["l_i".to_owned()], "lily"), 0);
    }

    /// A word no past session holds is new to the live stores: there it
    /// tells most, and is searched first, though past sessions leave it
    /// for last.
    #[test]
    fn a_word_no_past_session_holds_tells_most_in_the_live_stores() {
        let words = significant("how do the zephyrgate webhooks route through the acme relay?");
        assert_eq!(words, ["zephyrgate", "webhooks", "route", "acme", "relay"]);
        let docs: HashMap<String, u64> = [("zephyrgate", 0), ("webhooks", 40), ("route", 9_000), ("acme", 300), ("relay", 2_000)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        assert_eq!(telling(&words, &docs), ["webhooks", "acme", "relay", "route", "zephyrgate"]);
        assert_eq!(telling_live(&words, &docs), ["zephyrgate", "webhooks", "acme", "relay", "route"]);
        let relaxed = relaxed_passes(&words, Some(&docs), &HashSet::new());
        assert_eq!(relaxed.live.as_deref(), Some("zephyrgate webhooks"), "the live stores' own two: {relaxed:?}");
        assert_eq!(relaxed.live_single.as_deref(), Some("zephyrgate"));
        assert_eq!(relaxed.past_three.as_deref(), Some("webhooks acme relay"));
        assert_eq!(relaxed.second_single.as_deref(), Some("acme"));
        // The same two either way: no search of their own.
        let held: HashMap<String, u64> = words.iter().map(|w| (w.clone(), 5)).collect();
        let relaxed = relaxed_passes(&words, Some(&held), &HashSet::new());
        assert_eq!((relaxed.live, relaxed.live_single), (None, None));
        // Not counted: by length alone, nothing besides.
        let relaxed = relaxed_passes(&words, None, &HashSet::new());
        assert_eq!((relaxed.live, relaxed.past_three, relaxed.second_single, relaxed.live_single), (None, None, None, None));
    }

    fn weighed(at: Millis, text: &str, kind: &'static str, words: &[String], weights: &HashMap<String, f64>) -> Evidence {
        let mut one = of_kind(at, text, kind, words);
        one.weigh(words, weights);
        one
    }

    /// A long question's rarest word, held by one old past session, makes
    /// it evidence over newer lines that share only its common words.
    #[test]
    fn the_rarest_word_of_a_long_question_brings_in_the_one_session_that_holds_it() {
        let question = "Before the launch, which bucket did the team settle on for the nightly backup of the Zephyr archive?";
        let words = significant(question);
        let docs: HashMap<String, u64> = words.iter().map(|w| (w.clone(), if w == "zephyr" { 2 } else { 40_000 })).collect();
        let weights = word_weights(&words, Some(&docs));
        assert!(weights["zephyr"] > 5.0 * weights["bucket"], "{weights:?}");
        let mut pool: Vec<Evidence> = (0..20).map(|n| weighed(5_000 + n, "the team picked a launch bucket for the nightly backup", "session", &words, &weights)).collect();
        pool.push(weighed(10, "Zephyr archive: stored in the cold vault", "session", &words, &weights));
        let max_word = weights.values().copied().fold(0.0, f64::max);
        let chosen = evidence_weighed(pool, words.len(), 6, max_word);
        assert!(chosen.iter().any(|e| e.text.starts_with("Zephyr archive")), "{chosen:?}");
    }

    /// A standing rule takes a place only bearing on the question: two of
    /// its words, or one that tells much; and it ranks above a line that
    /// says as much.
    #[test]
    fn a_standing_rule_takes_a_place_only_where_it_bears_on_the_question() {
        let words = significant("which port does the nova gateway listen on?");
        assert_eq!(words, ["port", "nova", "gateway", "listen"]);
        let docs: HashMap<String, u64> = [("port", 5_000), ("nova", 3), ("gateway", 800), ("listen", 6_000)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        let weights = word_weights(&words, Some(&docs));
        let max_word = weights.values().copied().fold(0.0, f64::max);
        let mut pool = vec![
            weighed(9_000, "the nova gateway listens on port 7311", "transcript", &words, &weights),
            weighed(1_000, "Every nova gateway change needs a review first", "rule", &words, &weights),
            weighed(2_000, "Open a new port only with the owner's yes", "rule", &words, &weights),
        ];
        for n in 0..6 {
            pool.push(weighed(3_000 + n, "nova gateway port listen notes", "transcript", &words, &weights));
        }
        let chosen = evidence_weighed(pool.clone(), words.len(), 4, max_word);
        assert!(chosen.iter().any(|e| e.kind == "rule" && e.text.starts_with("Every nova gateway")), "a rule on it outranks lines: {chosen:?}");
        assert!(!chosen.iter().any(|e| e.text.starts_with("Open a new port")), "one common word in passing: {chosen:?}");
        // Nothing else bears on it: still never a rule in passing.
        let alone = vec![weighed(2_000, "Open a new port only with the owner's yes", "rule", &words, &weights)];
        assert!(evidence_weighed(alone, words.len(), 4, max_word).is_empty());
    }

    /// Live lines that only brush a question never hold back the past
    /// sessions about it; live lines on it still keep most places.
    #[test]
    fn weak_live_lines_never_starve_the_past_sessions_on_the_question() {
        let words = significant("which kiwi supplier did we pick for the zephyr orchard?");
        let docs: HashMap<String, u64> = [("kiwi", 900), ("supplier", 1_200), ("pick", 30_000), ("zephyr", 4), ("orchard", 700)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        let weights = word_weights(&words, Some(&docs));
        let max_word = weights.values().copied().fold(0.0, f64::max);
        let mut pool: Vec<Evidence> = (0..12).map(|n| weighed(1_000 + n, "zephyr orchard kiwi supplier we pick: Hayward", "session", &words, &weights)).collect();
        for n in 0..10 {
            pool.push(weighed(9_000 + n, "pick the kiwi crates up", "transcript", &words, &weights));
        }
        // The newest third still goes to the newest lines; every other
        // place to the sessions on it (live lines on it would hold them to
        // three tenths).
        let chosen = evidence_weighed(pool.clone(), words.len(), 10, max_word);
        assert_eq!(chosen.iter().filter(|e| e.kind == "session").count(), 10 - 10usize.div_ceil(3), "{chosen:?}");
        // Live lines on it: past sessions keep three tenths.
        for n in 0..10 {
            pool.push(weighed(9_500 + n, "kiwi supplier now Sunburst for the orchard", "transcript", &words, &weights));
        }
        let chosen = evidence_weighed(pool, words.len(), 10, max_word);
        assert_eq!(chosen.iter().filter(|e| e.kind == "session").count(), 3, "{chosen:?}");
    }

    /// Counts that weigh a question's words nearly alike (a small store
    /// that says one of them once, or all of them a few times) tell no word
    /// apart: a rule sharing one of them is never let in. Where one word is
    /// far rarer, a rule holding that one is; one holding a commoner word
    /// is not.
    #[test]
    fn close_counts_tell_no_word_apart_and_a_rule_in_passing_stays_out() {
        let words = significant("which kiwi supplier do we use on Friday?");
        assert_eq!(words, ["kiwi", "supplier", "friday"]);
        let counted = |counts: [u64; 3]| -> HashMap<String, u64> { words.iter().cloned().zip(counts).collect() };
        for counts in [[0, 0, 0], [0, 1, 0], [2, 5, 3], [0, 3, 15]] {
            let docs = counted(counts);
            let (weights, max_word) = weights_for(&words, Some(&docs));
            // `0/3/15` does tell `kiwi` apart: its rule on `friday`, a
            // commoner word, stays out by weight instead.
            if counts != [0, 3, 15] {
                assert_eq!(max_word, 0.0, "{counts:?}: {weights:?}");
            }
            let pool = vec![
                weighed(9_000, "the kiwi crates came from a supplier in town", "transcript", &words, &weights),
                weighed(1_000, "Never ship anything on a Friday", "rule", &words, &weights),
            ];
            let chosen = evidence_weighed(pool, words.len(), 6, max_word);
            assert!(!chosen.iter().any(|e| e.kind == "rule"), "{counts:?}: {chosen:?}");
        }
        assert_eq!(weights_for(&words, None).1, 0.0);
        // A word far rarer than the rest: a rule on it alone is let in; one
        // on a commoner word is not.
        let words = significant("which port does the nova gateway listen on?");
        let docs: HashMap<String, u64> = [("port", 5_000), ("nova", 3), ("gateway", 800), ("listen", 6_000)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        let (weights, max_word) = weights_for(&words, Some(&docs));
        assert!(max_word > 0.0, "{weights:?}");
        let pool = vec![
            weighed(9_000, "the nova gateway listens on port 7311", "transcript", &words, &weights),
            weighed(1_000, "Nova changes need a second pair of eyes", "rule", &words, &weights),
            weighed(2_000, "Every gateway change is logged", "rule", &words, &weights),
        ];
        let chosen = evidence_weighed(pool, words.len(), 6, max_word);
        assert!(chosen.iter().any(|e| e.text.starts_with("Nova changes")), "the rarest word: {chosen:?}");
        assert!(!chosen.iter().any(|e| e.text.starts_with("Every gateway")), "a commoner word: {chosen:?}");
    }

    /// Eleven wiki pages on a question never take every place from the
    /// lines on it: eight at most while lines wait, more only where nothing
    /// else is left.
    #[test]
    fn one_kind_never_crowds_out_the_others_while_they_wait() {
        let words = significant("how does the zephyr gateway rollout go?");
        let weights: HashMap<String, f64> = words.iter().map(|w| (w.clone(), 1.0)).collect();
        let wiki = |n: i64| weighed(1_000 + n, "zephyr gateway rollout notes", "wiki", &words, &weights);
        let line = |n: i64| weighed(100 + n, "the zephyr gateway rollout is halfway", "transcript", &words, &weights);
        let mut pool: Vec<Evidence> = (0..11).map(wiki).collect();
        pool.extend((0..6).map(line));
        let chosen = evidence_weighed(pool, words.len(), 12, 0.0);
        let kinds = |chosen: &[Evidence], kind: &str| chosen.iter().filter(|e| e.kind == kind).count();
        assert_eq!((chosen.len(), kinds(&chosen, "wiki"), kinds(&chosen, "transcript")), (12, MAX_PER_NON_SESSION_KIND, 4), "{chosen:?}");
        // Too few others to fill the places: the pages held back fill them.
        let mut pool: Vec<Evidence> = (0..11).map(wiki).collect();
        pool.extend((0..2).map(line));
        let chosen = evidence_weighed(pool, words.len(), 12, 0.0);
        assert_eq!((chosen.len(), kinds(&chosen, "wiki"), kinds(&chosen, "transcript")), (12, 10, 2), "{chosen:?}");
    }

    /// Rules, roles and a wiki's pages, which rank above what was said,
    /// share eight places while past sessions and lines on the question
    /// wait; lines said are never held back by kind.
    #[test]
    fn curated_kinds_together_never_crowd_out_what_was_said() {
        let words = significant("how does the zephyr gateway rollout go?");
        let weights: HashMap<String, f64> = words.iter().map(|w| (w.clone(), 1.0)).collect();
        let mut pool: Vec<Evidence> = Vec::new();
        for (n, kind) in ["wiki", "rule", "role"].into_iter().enumerate() {
            pool.extend((0..6).map(|m| weighed(1_000 + (n * 10 + m) as i64, "zephyr gateway rollout notes", kind, &words, &weights)));
        }
        pool.extend((0..12).map(|n| weighed(100 + n, "the zephyr gateway rollout is halfway", "transcript", &words, &weights)));
        let chosen = evidence_weighed(pool, words.len(), 20, 0.0);
        let curated = chosen.iter().filter(|e| matches!(e.kind, "wiki" | "rule" | "role")).count();
        assert_eq!((chosen.len(), curated, chosen.iter().filter(|e| e.kind == "transcript").count()), (20, MAX_PER_NON_SESSION_KIND, 12), "{chosen:?}");
    }

    /// The newest of one kind take half its places at most: its most
    /// relevant, older, are never kept out by its newest.
    #[test]
    fn the_newest_of_a_kind_never_take_the_places_of_its_most_relevant() {
        let words = significant("which zephyr gateway rollout plan did we settle?");
        assert_eq!(words, ["zephyr", "gateway", "rollout", "plan", "settle"]);
        let weights: HashMap<String, f64> = [("zephyr", 6.0), ("gateway", 1.0), ("rollout", 1.0), ("plan", 2.0), ("settle", 2.0)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        let max_word = 6.0;
        let mut pool: Vec<Evidence> = (0..12).map(|n| weighed(9_000 + n, "gateway rollout is moving", "board", &words, &weights)).collect();
        pool.extend((0..4).map(|n| weighed(100 + n, "zephyr gateway rollout plan settled: staged", "board", &words, &weights)));
        pool.extend((0..20).map(|n| weighed(5_000 + n, "zephyr gateway rollout plan halfway", "transcript", &words, &weights)));
        let chosen = evidence_weighed(pool, words.len(), 24, max_word);
        assert_eq!(chosen.iter().filter(|e| e.text.ends_with("staged")).count(), 4, "{chosen:?}");
        assert_eq!(chosen.iter().filter(|e| e.kind == "board").count(), MAX_PER_NON_SESSION_KIND);
    }

    /// A month and a year never pass for what a question is about: its
    /// searches for fewer words leave them out where two other words are
    /// there, put them last where one is, a month named with its year is
    /// searched within it for the words it is about, and a word that only
    /// says when weighs no more than the lightest of those.
    #[test]
    fn calendar_words_never_take_the_place_of_the_topic() {
        let question = "what did we settle about the heron gate latch in February 2026?";
        let words = significant(question);
        assert_eq!(words, ["settle", "heron", "gate", "latch", "february", "2026"]);
        let temporal: HashSet<String> = crate::calendar::temporal_words(question).into_iter().filter(|w| words.contains(w)).collect();
        let docs: HashMap<String, u64> = [("february", 2), ("2026", 1), ("heron", 900), ("gate", 3_000), ("latch", 40), ("settle", 20_000)].into_iter().map(|(w, n)| (w.to_owned(), n)).collect();
        // Every word ranked, those that say when last.
        assert_eq!(topic_first(telling(&words, &docs), &temporal), ["latch", "heron", "gate", "settle", "2026", "february"]);
        let topic: Vec<String> = words.iter().filter(|w| !temporal.contains(*w)).cloned().collect();
        let relaxed = relaxed_passes(&topic, Some(&docs), &temporal);
        assert_eq!(queries(&relaxed), ["latch heron gate", "latch heron"]);
        assert_eq!(relaxed.singles, ["latch"]);
        assert!(relaxed.rare_first);
        assert_eq!(relaxed.drop_first, ["heron gate", "gate settle"], "without the rarest, and without it and the next where it is rare");
        // All of its words (one it is about, say): those that say when
        // still last, never the most telling.
        let all = relaxed_passes(&words, Some(&docs), &temporal);
        assert_eq!((all.singles.clone(), queries(&all)[1].clone(), all.drop_first.clone()), (vec!["latch".to_owned()], "latch heron".to_owned(), vec!["heron gate".to_owned(), "gate settle".to_owned()]));
        // Only words that say when: as they are.
        let only: HashSet<String> = ["february", "2026"].into_iter().map(str::to_owned).collect();
        assert_eq!(topic_first(vec!["2026".into(), "february".into()], &only), ["2026", "february"]);
        // Within the month.
        assert_eq!(time_scoped(&topic, Some(&docs), &temporal), ["latch heron gate", "latch heron"]);
        assert_eq!(time_scoped(&["heron".to_owned()], Some(&docs), &temporal), ["heron"]);
        assert!(crate::calendar::month_window(question).is_some());
        // Weighed: the month no heavier than the lightest topic word.
        let (weights, max_word) = weights_for(&words, Some(&docs));
        assert!(weights["february"] > weights["latch"] && max_word == weights["2026"]);
        let (weights, max_word) = tempered(weights, max_word, &temporal);
        assert!(weights["february"] <= weights["settle"] && weights["2026"] <= weights["settle"], "{weights:?}");
        assert_eq!(max_word, weights["latch"]);
        // A rare word that is not rare enough: nothing besides without it.
        let common: HashMap<String, u64> = docs.iter().map(|(w, &n)| (w.clone(), n.max(600))).collect();
        let relaxed = relaxed_passes(&topic, Some(&common), &temporal);
        assert!(!relaxed.rare_first);
        assert_eq!(relaxed.drop_first, ["heron gate"]);
    }

    /// A piece that holds only a question's month and year bears on
    /// nothing where the question is about two words or more besides, and
    /// is from outside that month; it does where it is from the month, or
    /// where the question asks only what went on then.
    #[test]
    fn a_piece_that_only_says_the_month_bears_on_a_topic_only_from_that_month() {
        let question = "what did we settle on the heron latch in February 2026?";
        let words = significant(question);
        let temporal: HashSet<String> = crate::calendar::temporal_words(question).into_iter().filter(|w| words.contains(w)).collect();
        let topic: Vec<String> = words.iter().filter(|w| !temporal.contains(*w)).cloned().collect();
        assert_eq!(topic, ["settle", "heron", "latch"]);
        let window = crate::calendar::month_window(question).unwrap();
        let (inside, outside) = (window.after.unwrap() + 10 * 86_400_000, window.before.unwrap() + 86_400_000);
        let month_only = |at: Millis| of_kind(at, "February 2026 shed budget review", "wiki", &words);
        assert!(only_when(&month_only(outside), &topic, &temporal, Some(&window)));
        assert!(!only_when(&month_only(inside), &topic, &temporal, Some(&window)), "from the month itself");
        assert!(only_when(&month_only(inside), &topic, &temporal, None), "no month named with its year: by its words alone");
        assert!(!only_when(&of_kind(outside, "the heron latch is brass", "wiki", &words), &topic, &temporal, Some(&window)));
        // One word besides the month (`happened`): the month is the topic.
        let words = significant("what happened in February 2026?");
        let temporal: HashSet<String> = crate::calendar::temporal_words("what happened in February 2026?").into_iter().filter(|w| words.contains(w)).collect();
        let topic: Vec<String> = words.iter().filter(|w| !temporal.contains(*w)).cloned().collect();
        assert_eq!(topic, ["happened"]);
        assert!(!only_when(&of_kind(outside, "February 2026 shed budget review", "wiki", &words), &topic, &temporal, Some(&window)));
    }

    /// Any form of a word holds it: a question asking what was `scheduled`
    /// finds the line that says `schedule`; a short word only as it is.
    #[test]
    fn a_word_is_held_by_its_inflected_forms() {
        let words = significant("was the deploy scheduled or removed, and is it stalling?");
        assert_eq!(matched_each(&words, "We schedule the deploy weekly; the stall was removing a lock"), vec![true, true, true, true]);
        assert_eq!(matched(&significant("passed"), "it passes"), 1);
        assert_eq!(matched(&significant("bed"), "the bedrock"), 1, "a short word is the start of a word, as before");
        assert_eq!(matched(&significant("set"), "the reset"), 0, "never inside a word");
        for (asked, said) in [("passed", "type the password"), ("logged", "login first"), ("adding", "the address"), ("pinned", "ping it"), ("running", "the runtime"), ("opened", "an openai key")] {
            assert_eq!(matched(&significant(asked), said), 0, "{asked} in {said}");
        }
        assert_eq!(matched(&significant("cancelled policies"), "cancel the policy"), 2);
        assert_eq!(matched(&["job_start".to_owned()], "the job start"), 1, "joined words as before");
    }

    #[test]
    fn past_sessions_are_never_a_contacts() {
        assert!(sessions_pass(&RecallFilter::default()));
        assert!(!sessions_pass(&RecallFilter { context: Some(ContextFilter::MessageAssistant), ..Default::default() }));
        assert!(!sessions_pass(&RecallFilter { contact: Some(pill_proto::OneOrMany::One("maya".into())), ..Default::default() }));
    }
}
