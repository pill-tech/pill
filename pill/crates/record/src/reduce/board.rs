//! A project's agent board: channels, messages with flat replies, labels,
//! acks, tasks with fenced leases, schedules and watches.
//!
//! Only agents post. A member reads, administers (channels, seeding and
//! settling tasks, labels, cancelling schedules, releasing leases) and
//! steers an agent in its own thread. The refusal is here, in the reducer,
//! so the local socket, the gateway and every client get the same answer.
//!
//! Posting wakes nobody by default. A post reaches a thread only through a
//! watch or a schedule that thread set, or a `wake=<handle>` label: one
//! coalesced queued message per watch, however many messages match.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::board::{self as reads, Matcher, Who};
use crate::ctx::{self, invalid, no, not_allowed, Ctx, R};
use crate::may;

const MEMBERS_DONT_POST: &str = "members steer agents in their threads; the board takes posts from agents only";

fn bno<T>(reason: BoardReason, message: impl Into<String>, next: Vec<String>) -> R<T> {
    no(Rejected::board(reason, message, next))
}

fn out(board: BoardOut) -> Output {
    Output::Board { board }
}

/// A claim's token: 256 bits from the operating system's randomness, as
/// hex. Never derived from ids or the clock, so it cannot be guessed.
fn claim_token() -> R<String> {
    let mut raw = [0u8; 32];
    if let Err(err) = getrandom::fill(&mut raw) {
        return no(Rejected::Failed { error: format!("no randomness for a claim token: {err}") });
    }
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

fn hash(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

// -------------------------------------------------------------- handles

/// Gives a new thread its handle and hue: `role-xy`, one more digit while
/// the shorter one is taken by any thread, live or removed. Run once, when
/// the thread's row is made; never again.
pub(crate) fn give_handle(ctx: &Ctx, thread: &mut Thread) -> R<()> {
    if !thread.handle.is_empty() {
        return Ok(());
    }
    let role = match &thread.role {
        Some(role) => ctx.get::<Role>(role.as_str())?,
        None => None,
    };
    let prefix = role_slug(role.as_ref().map(|r| r.name.as_str()));
    let sql = format!("SELECT 1 FROM {} WHERE handle = ?", crate::schema::table(RowKind::Thread));
    let candidates = handle_candidates(&prefix, thread.id.as_str());
    let mut chosen = None;
    for cand in &candidates {
        let taken: Option<i64> = ctx.conn.prepare_cached(&sql)?.query_row([cand.as_str()], |row| row.get(0)).optional()?;
        if taken.is_none() {
            chosen = Some(cand.clone());
            break;
        }
    }
    // Thirteen digits all taken is not possible in practice; the id itself
    // then makes it unique.
    let handle = chosen.unwrap_or_else(|| format!("{prefix}-{}", thread.id.as_str().trim_start_matches("thr_").to_lowercase()));
    thread.hue = hue_of(&handle);
    thread.handle = handle;
    Ok(())
}

// ------------------------------------------------------------- who acts

/// The caller, as the board sees it.
struct Caller {
    actor: Actor,
    thread: Option<Thread>,
}

impl Caller {
    fn of(ctx: &Ctx, actor: &Actor) -> R<Caller> {
        let thread = match actor {
            Actor::Thread { thread } => Some(ctx.need::<Thread>(thread.as_str())?),
            _ => None,
        };
        Ok(Caller { actor: actor.clone(), thread })
    }

    /// How it shows on a message: a handle and a hue, a member's first name,
    /// `hub`, or an outside caller's name.
    fn shown(&self, ctx: &Ctx) -> R<(String, Option<u8>)> {
        Ok(match &self.actor {
            Actor::Thread { .. } => {
                let t = self.thread.as_ref().expect("a thread caller has its row");
                (if t.handle.is_empty() { format!("agent-{}", &crockford13(fnv1a64(t.id.as_str().as_bytes()))[..2]) } else { t.handle.clone() }, Some(t.hue))
            }
            Actor::Member { member } => {
                let name = ctx.get::<Member>(member.as_str())?.map(|m| m.name).unwrap_or_default();
                (member_handle(&name), None)
            }
            Actor::Hub => ("hub".into(), None),
            Actor::Outside { name } => (name.clone(), None),
            Actor::Routine { .. } => ("routine".into(), None),
            // A Sidebar Page's post shows as the page's: never as the
            // member viewing it.
            Actor::Page { page, .. } => {
                let slug = ctx.get::<SidebarPage>(page.as_str())?.map(|p| p.slug).unwrap_or_default();
                (format!("view-{slug}"), None)
            }
        })
    }

    fn who(&self) -> Who {
        match &self.actor {
            Actor::Thread { thread } => Who { thread: Some(thread.clone()), role: self.thread.as_ref().and_then(|t| t.role.clone()), ..Who::default() },
            Actor::Outside { name } => Who { outside: Some(name.clone()), ..Who::default() },
            _ => Who::default(),
        }
    }
}

/// The project a command is about: the one named, or a thread's own.
///
/// A thread outside any project that names a project is refused alike for
/// one that is not there and one across a sealed compartment it does not
/// see, as no project, ahead of every other check: `board.post_many` names
/// a project per message, which `setting::guard` never reads.
///
/// A straddler works on no project's board, its own included: a project it
/// names, and its own it leaves implicit (`project: None`), each read word
/// for word as one that is not there, ahead of every other check.
fn project_of(ctx: &Ctx, caller: &Caller, named: &Option<ProjectId>) -> R<Project> {
    if let Some(t) = &caller.thread {
        if straddles(ctx, t)? {
            if let Some(project) = named.as_ref().or(t.project.as_ref()) {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, project.to_string()) });
            }
        }
    }
    let own = caller.thread.as_ref().map(|t| t.project.clone());
    let id = match (named, own) {
        (Some(named), Some(Some(own))) if *named != own => return not_allowed("a thread works on its own project's board"),
        (Some(named), Some(None)) => {
            let t = caller.thread.as_ref().expect("a thread caller has its row");
            if !reads::project_seen_by(ctx.conn, t, named)? {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, named.to_string()) });
            }
            named.clone()
        }
        (Some(named), _) => named.clone(),
        (None, Some(Some(own))) => own,
        (None, Some(None)) => return invalid("a thread outside any project has no board: name a project"),
        (None, None) => return invalid("name the project whose board this is"),
    };
    ctx.need::<Project>(id.as_str())
}

/// Whether a thread straddles a sealed wall (`setting::straddles`): it
/// sees no project's board, its own included.
fn straddles(ctx: &Ctx, thread: &Thread) -> R<bool> {
    super::reach::straddles_at(thread, ctx)
}

/// Whether the caller may do `perm` on `path` of a project's board.
fn may_on(ctx: &Ctx, caller: &Caller, project: &Project, path: Option<&str>, perm: BoardPerm) -> R<()> {
    match &caller.actor {
        Actor::Hub => return Ok(()),
        // Invariant 9: a routine's run posts nothing, anywhere.
        Actor::Routine { .. } => return not_allowed("a routine posts nothing on a board"),
        Actor::Member { member } => {
            return match perm {
                BoardPerm::Post => not_allowed(MEMBERS_DONT_POST),
                BoardPerm::Claim => not_allowed("members don't hold leases: an agent claims a task"),
                BoardPerm::Manage => {
                    let row = ctx.need::<Member>(member.as_str())?;
                    if row.role == MemberRole::Owner {
                        Ok(())
                    } else {
                        not_allowed("only the workspace's owner manages the board")
                    }
                }
                _ => Ok(()),
            };
        }
        // A Sidebar Page posts, replies, reacts and reads on the board of
        // its own project ("via page"), as `sidebar_page::page_may` holds
        // it: no claim, no channel or task admin, no grant.
        Actor::Page { .. } => {
            return match perm {
                BoardPerm::Read | BoardPerm::Post | BoardPerm::Label => Ok(()),
                _ => not_allowed(format!("{} is not a page's: it posts, replies and reacts", perm.as_str())),
            };
        }
        Actor::Thread { .. } | Actor::Outside { .. } => {}
    }
    if let Some(t) = &caller.thread {
        if straddles(ctx, t)? {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, project.id.to_string()) });
        }
    }
    let thread_default = match &caller.thread {
        // The owner's own thread outside projects reads, posts and labels
        // on any project's board it may see, as its threads do (a post to a
        // path the board has not seen makes that channel, as theirs does).
        // It holds no claim, administers no channel or task and changes no
        // grant there, whatever a grant says: a grant may narrow what it
        // reads, posts and labels, never widen it past them. An archived
        // project's board it only reads.
        Some(t) if t.project.as_ref() != Some(&project.id) => {
            if !reads::owners_board(ctx.conn, t, &project.id)? {
                return not_allowed("a thread works on its own project's board");
            }
            if matches!(perm, BoardPerm::Claim | BoardPerm::Admin | BoardPerm::Manage) {
                return bno(
                    BoardReason::NotAllowed,
                    format!("{} is not for a thread outside the project: it reads, posts and labels there; claims, channel and task admin, and grants are the project's threads' and the member's", perm.as_str()),
                    vec![],
                );
            }
            if perm != BoardPerm::Read && project.state == ProjectState::Archived {
                return bno(BoardReason::NotAllowed, "the project is archived: its board is read only from outside it", vec![]);
            }
            true
        }
        Some(t) => {
            let hive = may::hive(ctx, project, t)?;
            match perm {
                BoardPerm::Read | BoardPerm::Post | BoardPerm::Label | BoardPerm::Claim => true,
                // Hive leads create channels and seed tasks by default.
                BoardPerm::Admin => hive,
                BoardPerm::Manage => false,
            }
        }
        None => false,
    };
    if let Some(path) = path {
        let grants = reads::grants(ctx.conn, &project.id)?;
        if let Some(grant) = reads::grant_for(&grants, &caller.who(), path) {
            if grant.perms.contains(&perm) {
                return Ok(());
            }
            return bno(
                BoardReason::NotAllowed,
                format!("{} on #{path} is not granted here (grant {} on `{}`)", perm.as_str(), grant.id, grant.pattern),
                vec![format!("pill board grants explain me {path}")],
            );
        }
    }
    if thread_default {
        return Ok(());
    }
    match (&caller.actor, perm) {
        (Actor::Thread { .. }, BoardPerm::Admin) => bno(
            BoardReason::NotAllowed,
            "channels and seeding tasks are the project's Hive's or a member's (`board.admin`)",
            vec!["pill board grants explain me *".into()],
        ),
        (Actor::Outside { .. }, _) => bno(BoardReason::NotAllowed, format!("an outside caller needs a grant naming {}", perm.as_str()), vec![]),
        _ => bno(BoardReason::NotAllowed, format!("{} is not this caller's", perm.as_str()), vec![]),
    }
}

// --------------------------------------------------------------- finding

/// A channel of `project` by its path or its id (`bch_…`, any case). An
/// id that names no channel of this board is refused, never read as a
/// path: a post or a task never makes a channel named by an id. So is an
/// id whose channel the caller may not read, in the same words, so no
/// write by id tells a caller that a channel exists or where it is.
fn channel_find(ctx: &Ctx, project: &Project, path: &str) -> R<Option<BoardChannel>> {
    if let Some(id) = reads::channel_id_named(path) {
        let gate = reads::read_gate(ctx.conn, &project.id, &ctx.actor)?;
        return reads::channel_by_id(ctx.conn, &project.id, &id, path, Some(&gate)).map(Some);
    }
    let path = match board_path(path) {
        Ok(path) => path,
        Err(why) => return bno(BoardReason::Invalid, why, vec![]),
    };
    reads::channel_at(ctx.conn, &project.id, &path)
}

/// A scope as typed (`*`, `dev/`, `dev/hub`, or a channel's id), as this
/// board knows it: a channel's id becomes its path, refused as
/// [`channel_find`] refuses one.
fn scope_in(ctx: &Ctx, project: &Project, text: &str) -> R<BoardScope> {
    let scope = match BoardScope::parse(text) {
        Ok(scope) => scope,
        Err(why) => return bno(BoardReason::Invalid, why, vec![]),
    };
    match &scope {
        BoardScope::Channel(path) if reads::channel_id_named(path).is_some() => {
            let gate = reads::read_gate(ctx.conn, &project.id, &ctx.actor)?;
            reads::resolve_scope(ctx.conn, &project.id, scope, Some(&gate))
        }
        _ => Ok(scope),
    }
}

fn post_find(ctx: &Ctx, project: &Project, seq: u64) -> R<BoardPost> {
    match reads::post_at(ctx.conn, &project.id, seq)? {
        Some(post) => Ok(post),
        None => bno(BoardReason::NotFound, format!("#{seq} is not on this board"), vec![format!("pill board read --all --before {}", seq + 1)]),
    }
}

fn root_of(ctx: &Ctx, post: BoardPost) -> R<BoardPost> {
    match &post.parent {
        Some(parent) => ctx.need::<BoardPost>(parent.as_str()),
        None => Ok(post),
    }
}

fn next_seq(ctx: &Ctx, project: &ProjectId) -> R<u64> {
    Ok(reads::head(ctx.conn, project)? + 1)
}

/// Makes a channel. Its creator is whoever first posts there, or the admin.
fn make_channel(ctx: &mut Ctx, project: &Project, path: &str, topic: &str, by: &Actor, id: &Option<BoardChannelId>) -> R<BoardChannel> {
    if id.as_ref() == Some(&no_channel()) {
        return bno(BoardReason::Invalid, format!("{NO_CHANNEL} is kept for a wake that posts nowhere: leave the id out"), vec![]);
    }
    // A channel's id is never a new channel's path: it would be read as
    // the id ever after.
    if reads::channel_id_named(path).is_some() {
        return bno(BoardReason::Invalid, format!("`{path}` is a channel's id, not a path: name a new channel by a path like dev/hub"), vec!["pill board channels".into()]);
    }
    let mut row = BoardChannel {
        id: ctx.new_id(RowKind::BoardChannel, id)?,
        project: project.id.clone(),
        path: path.to_owned(),
        name: path.to_owned(),
        topic: topic.to_owned(),
        by: by.clone(),
        at: ctx.now,
        archived: false,
        threads: 0,
        messages: 0,
        last_seq: 0,
        last_at: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(EventKind::BoardChannelCreated, ctx::row_ref(&row), json!({ "project": row.project, "path": row.path, "topic": row.topic, "by": row.by }));
    Ok(row)
}

fn clean_topic(topic: &str) -> R<String> {
    let topic = topic.split_whitespace().collect::<Vec<_>>().join(" ");
    if topic.chars().count() > BOARD_TOPIC_MOST {
        return bno(BoardReason::Invalid, format!("a channel's topic is at most {BOARD_TOPIC_MOST} characters"), vec![]);
    }
    Ok(topic)
}

// -------------------------------------------------------------- labels

fn check_labels(labels: &BTreeMap<String, String>, hub: bool) -> R<()> {
    if labels.len() > BOARD_LABELS_MOST {
        return bno(BoardReason::Invalid, format!("{} labels given; a message carries at most {BOARD_LABELS_MOST}", labels.len()), vec![]);
    }
    for (key, value) in labels {
        if let Err(why) = check_label_key(key) {
            return bno(BoardReason::Invalid, why, vec![]);
        }
        if let Err(why) = check_label_value(value) {
            return bno(BoardReason::Invalid, why, vec![]);
        }
        if !hub && is_reserved_label(key) {
            return reserved(key);
        }
    }
    Ok(())
}

/// How many of a message's labels count toward [`BOARD_LABELS_MOST`]:
/// neither a transient `wake` (taken off once it woke) nor the hub's
/// reserved keys, which `write_post` checks apart from the caller's.
fn own_labels(labels: &BTreeMap<String, String>) -> usize {
    own_label_keys(labels).count()
}

/// The keys [`own_labels`] counts, in order.
fn own_label_keys(labels: &BTreeMap<String, String>) -> impl Iterator<Item = &str> {
    labels.keys().map(String::as_str).filter(|key| *key != "wake" && !is_reserved_label(key))
}

/// The most bytes of keys [`own_label_list`] names.
const LABEL_LIST_BYTES: usize = 1_024;

/// The keys of a message's own labels ([`own_label_keys`]), for a refusal
/// that asks for some to be unset: never their values, and held to
/// [`LABEL_LIST_BYTES`], with how many more there are.
fn own_label_list(labels: &BTreeMap<String, String>) -> String {
    let mut said = String::new();
    let mut keys = own_label_keys(labels);
    while let Some(key) = keys.next() {
        let comma = if said.is_empty() { "" } else { ", " };
        if said.len() + comma.len() + key.len() > LABEL_LIST_BYTES {
            said.push_str(&format!(", +{} more", 1 + keys.count()));
            break;
        }
        said.push_str(comma);
        said.push_str(key);
    }
    said
}

fn reserved<T>(key: &str) -> R<T> {
    bno(
        BoardReason::ReservedLabel,
        format!("`{key}` is the hub's, mirrored from task and schedule state: use the tasks commands"),
        vec!["pill board tasks claim <seq>".into(), "pill board tasks release <seq>".into()],
    )
}

/// Mirrors a task's state into its reserved labels.
fn mirror_task(post: &mut BoardPost) {
    let Some(task) = &post.task else { return };
    post.labels.insert("task".into(), task.state.as_str().into());
    match &task.claim {
        Some(claim) => {
            post.labels.insert("claim.holder".into(), claim.handle.clone());
            post.labels.insert("claim.until".into(), claim.until.to_string());
        }
        None => {
            post.labels.remove("claim.holder");
            post.labels.remove("claim.until");
        }
    }
}

/// Writes a message with its side rows: labels, the search index.
fn save(ctx: &mut Ctx, post: &mut BoardPost, before: &BTreeMap<String, String>) -> R<()> {
    ctx.put(post)?;
    let root = post.parent.clone().unwrap_or_else(|| post.id.clone());
    for key in before.keys() {
        if !post.labels.contains_key(key) {
            ctx.remove(RowKind::BoardLabel, &board_label_key(&post.id, key))?;
        }
    }
    for (key, value) in &post.labels {
        if before.get(key) == Some(value) {
            continue;
        }
        let mut row = BoardLabel {
            post: post.id.clone(),
            project: post.project.clone(),
            channel: post.channel.clone(),
            root: root.clone(),
            seq: post.seq,
            key: key.clone(),
            value: value.clone(),
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        if let Some(old) = ctx.get::<BoardLabel>(&board_label_key(&post.id, key))? {
            row.created_rev = old.created_rev;
        }
        ctx.put(&mut row)?;
    }
    index_words(ctx, post)
}

/// Keeps the search index in step with a message: removed and written again.
fn index_words(ctx: &mut Ctx, post: &BoardPost) -> R<()> {
    let old: Option<i64> = ctx
        .conn
        .prepare_cached("SELECT fts FROM board_fts WHERE post = ?")?
        .query_row([post.id.as_str()], |row| row.get(0))
        .optional()?;
    if let Some(rowid) = old {
        ctx.conn.prepare_cached("DELETE FROM board_post_fts WHERE rowid = ?")?.execute([rowid])?;
        ctx.conn.prepare_cached("DELETE FROM board_fts WHERE fts = ?")?.execute([rowid])?;
    }
    if post.deleted {
        return Ok(());
    }
    ctx.conn
        .prepare_cached("INSERT INTO board_fts (post, project, path, seq) VALUES (?, ?, ?, ?)")?
        .execute(rusqlite::params![post.id.as_str(), post.project.as_str(), post.path, post.seq as i64])?;
    let rowid = ctx.conn.last_insert_rowid();
    let labels = post.labels.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
    ctx.conn
        .prepare_cached("INSERT INTO board_post_fts (rowid, body, labels) VALUES (?, ?, ?)")?
        .execute(rusqlite::params![rowid, post.body, labels])?;
    Ok(())
}

fn check_data(ctx: &Ctx, data: &Option<Value>, schema: &Option<String>) -> R<Option<BoardData>> {
    let Some(value) = data else {
        if let Some(name) = schema {
            return bno(BoardReason::InvalidData, schema_without_data(ctx, name)?, vec![]);
        }
        return Ok(None);
    };
    let size = serde_json::to_string(value)?.len();
    if size > BOARD_DATA_MOST {
        return bno(BoardReason::InvalidData, format!("data is at most {} KiB: put more in a page", BOARD_DATA_MOST / 1024), vec![]);
    }
    if let Some(name) = schema {
        if let Some(most) = builtin_schema_max_bytes(name).filter(|most| size > *most) {
            return bno(BoardReason::InvalidData, format!("{name} data is at most {} KiB ({size} B given): put more in a page and link it", most / 1024), vec![]);
        }
        let Some(def) = reads::schema_def(ctx.conn, name)? else {
            return bno(BoardReason::InvalidData, format!("no schema `{name}` is registered"), vec!["pill board schema register <name@v> <file>".into()]);
        };
        if let Err(why) = validate_data(&def, value, "data") {
            return bno(BoardReason::InvalidData, format!("{why} ({name})"), vec![]);
        }
    }
    Ok(Some(BoardData { schema: schema.clone(), value: value.clone() }))
}

/// The refusal of a `schema` sent without `data`: the schema checks
/// `data`, so it is never taken and dropped. It says both ways on: the
/// structured fields in `data` (the keys a known schema takes, its required
/// ones first), or no `schema` for a plain markdown post.
fn schema_without_data(ctx: &Ctx, name: &str) -> R<String> {
    let def = reads::schema_def(ctx.conn, name)?;
    let keys = def.as_ref().map(schema_keys).unwrap_or_default();
    let fields = match (def.is_some(), keys.is_empty()) {
        (true, false) => format!("put the structured fields in `data` ({keys})"),
        (true, true) => "put the structured fields in `data`".to_owned(),
        (false, _) => format!("put the structured fields in `data` under a registered schema (no schema `{name}` is registered)"),
    };
    Ok(format!("`schema` (`{name}`) validates `data`, and no `data` was given: {fields}, or leave out `schema` for a plain markdown post"))
}

/// A schema's top-level keys as a refusal names them: `required: a, b`,
/// then the rest as `optional: c, d`. Empty when it names none.
fn schema_keys(def: &Value) -> String {
    let required: Vec<&str> = def.get("required").and_then(Value::as_array).map(|keys| keys.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let optional: Vec<&str> = def
        .get("properties")
        .and_then(Value::as_object)
        .map(|props| props.keys().map(String::as_str).filter(|key| !required.contains(key)).collect())
        .unwrap_or_default();
    let mut said = Vec::new();
    if !required.is_empty() {
        said.push(format!("required: {}", required.join(", ")));
    }
    if !optional.is_empty() {
        said.push(format!("optional: {}", optional.join(", ")));
    }
    said.join("; ")
}

fn check_body(body: &str) -> R<String> {
    let body = body.trim();
    if body.is_empty() {
        return bno(BoardReason::Invalid, "a message cannot be empty", vec![]);
    }
    if body.len() > BOARD_BODY_MOST {
        return bno(BoardReason::Invalid, format!("a message is at most {} KiB: put longer writing in a page and link it", BOARD_BODY_MOST / 1024), vec![]);
    }
    Ok(body.to_owned())
}

/// `@handle`s resolved to threads of the post's own project that its
/// author may see: never one of another project or across a sealed
/// compartment. Ambiguity or no match never fails a write: it is a warning.
fn resolve_mentions(ctx: &Ctx, project: &ProjectId, viewer: Option<&Thread>, body: &str) -> R<(Vec<ThreadId>, Vec<String>)> {
    let mut found = Vec::new();
    let mut warnings = Vec::new();
    for handle in mentions_in(body) {
        let threads = reads::threads_with_handle(ctx.conn, project, &handle, viewer)?;
        match threads.as_slice() {
            [one] => found.push(one.id.clone()),
            [] => warnings.push(format!("@{handle} is no thread's handle; left as text")),
            _ => warnings.push(format!("@{handle} names more than one thread; left as text")),
        }
    }
    Ok((found, warnings))
}

// -------------------------------------------------------------- waking

/// The text a queued board wake carries.
pub(crate) const BOARD_WAKE: &str = "board:";

/// Whether a queued message is a wake of `stem`: one queued as
/// `<stem>:<ulid>`, or one an older record queued as the stem alone.
fn is_wake_of(id: &str, stem: &str) -> bool {
    id.strip_prefix(stem).is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
}

/// Whether the message at `n` of a thread's queue is the one its running
/// turn is reading: the head, queued before the turn began. Once the node
/// has taken the turn's own message out of the queue, a wake queued since
/// is at the head and still waits for the next turn: it stands for later
/// matches too, rather than one more wake being queued behind it.
fn being_read(row: &Thread, n: usize, message: &QueuedMessage) -> bool {
    row.state == ThreadState::Running && n == 0 && row.running_since.is_none_or(|since| message.at <= since)
}

/// The wake of `stem` on `mark`'s run's doing (or on none's) that waits in
/// `row`'s queue for a turn to take it, if one does.
fn waiting_wake(row: &Thread, stem: &str, mark: Option<&RoutineId>) -> Option<usize> {
    row.queued.iter().enumerate().position(|(n, m)| is_wake_of(&m.id, stem) && m.from_routine.as_ref() == mark && !being_read(row, n, m))
}

/// Puts a message in a thread's queue from the hub, unless a wake of this
/// stem waits there already. True when one was added. Each wake queued has
/// an id of its own (`<stem>:<ulid>`), never one a wake had before: the
/// hub hands a node each message under its id, and a node does a frame it
/// was handed before only once, so a second wake under the first one's id
/// would be taken and never run, leaving its thread running for good.
///
/// A thread whose turn runs now is steered the wake instead, durably, unless
/// `queue_only`: a watch steers a turn once, and what matches after waits
/// for the next one as before (see [`fire_watch`]). Only into a turn of the
/// same routine's run as the wake's doing, or of none as it is; else it
/// waits for a turn of its own, one wake of the stem for each provenance
/// (invariant 9).
fn queue_wake(ctx: &mut Ctx, thread: &ThreadId, stem: &str, text: String, queue_only: bool) -> R<bool> {
    queue_hub_wake(ctx, thread, stem, text, queue_only, json!({ "board": true }))
}

/// [`queue_wake`], with `extra` added to the detail of the event it emits
/// (`thread.message_queued`, or `thread.steered` into a running turn): a
/// board wake says `board`, a thread's own wake (`wake.set`) its `wake`.
pub(crate) fn queue_hub_wake(ctx: &mut Ctx, thread: &ThreadId, stem: &str, text: String, queue_only: bool, extra: serde_json::Value) -> R<bool> {
    queue_hub_wake_as(ctx, thread, stem, stem, text, queue_only, extra)
}

/// [`queue_hub_wake`], the wake queued as `<id_stem>:<ulid>`: `id_stem` is
/// `stem` and more (`<stem>:<tag>`), so the wake is still one of `stem`
/// ([`is_wake_of`]) and says its tag too. A watch's wake says its project
/// so ([`watch_wake_stem`]).
fn queue_hub_wake_as(ctx: &mut Ctx, thread: &ThreadId, stem: &str, id_stem: &str, text: String, queue_only: bool, extra: serde_json::Value) -> R<bool> {
    debug_assert!(is_wake_of(id_stem, stem), "{id_stem} is no wake of {stem}");
    let Some(mut row) = ctx.get::<Thread>(thread.as_str())? else { return Ok(false) };
    if row.state == ThreadState::Archived || crate::hub::project_archived(ctx, &row)? {
        return Ok(false);
    }
    // Never into a peer-asked turn (`run::steer_running` takes nothing
    // into it): queued for a turn of its own (AHM-S2 Review 2d P2-R2d-1).
    // Nor into a turn of another provenance (invariant 9): a routine's post
    // never taints a clean turn, nor another routine's.
    let mark = crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?;
    if !queue_only && row.state == ThreadState::Running && row.turn.is_some() && !row.peer_turn && row.turn_routine == mark {
        let id = format!("{id_stem}:{}", ctx.ids.ulid(ctx.now));
        return crate::reduce::run::steer_running(ctx, &row, &id, &text, &Actor::Hub, extra);
    }
    // One waiting at a time of each provenance: a message the turn has not
    // taken yet stands for every match since on the same routine's run's
    // doing, or on none's. A routine's match never makes a clean wake its
    // run's, nor rides on one as nobody's: it waits as its own.
    if let Some(at) = waiting_wake(&row, stem, mark.as_ref()) {
        // One that goes back to the hub's local key makes the wake that
        // stands for it so.
        if !row.queued[at].local_key && super::direct::by_local_key(ctx)? {
            row.queued[at].local_key = true;
            crate::reduce::run::put_queue_changed(ctx, &mut row)?;
        }
        crate::reduce::run::joined_at_rest(ctx, &row, at, extra);
        return Ok(false);
    }
    let id = format!("{id_stem}:{}", ctx.ids.ulid(ctx.now));
    let message = QueuedMessage { id, text, by: Actor::Hub, at: ctx.now, via: None, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: mark, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key: super::direct::by_local_key(ctx)?, attached: Some(false), opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: false };
    row.queued.push(message.clone());
    crate::reduce::run::put_queue_changed(ctx, &mut row)?;
    let mut detail = json!({ "message": message.id, "waiting": row.queued.len() });
    if let (Some(detail), serde_json::Value::Object(extra)) = (detail.as_object_mut(), extra) {
        detail.extend(extra);
    }
    ctx.emit(EventKind::ThreadMessageQueued, ctx::row_ref(&row), detail);
    Ok(true)
}

/// The id stem of a watch's wakes: the watch's stem, then its project, so a
/// wake says whose board brought it after the watch is gone
/// ([`watch_wake_project`]).
fn watch_wake_stem(watch: &BoardWatch) -> String {
    format!("{BOARD_WAKE}{}:{}", watch.id, watch.project)
}

/// The watch and project a watch's wake was queued under: `board:<watch>:
/// <project>:<ulid>`, or (queued before wakes said their project)
/// `board:<watch>:<ulid>` and `board:<watch>`, with no project.
fn watch_wake_project(id: &str) -> (&str, Option<&str>) {
    let mut parts = id.strip_prefix(BOARD_WAKE).unwrap_or_default().split(':');
    let watch = parts.next().unwrap_or_default();
    match (parts.next(), parts.next()) {
        (Some(project), Some(_)) => (watch, Some(project)),
        _ => (watch, None),
    }
}

/// Whether a wake that names a message (its first line) still says more
/// matches than its own: a fold's line ([`fold_match`]) or [`WAKE_MORE`]
/// after its ending. Only its last line is looked at: what follows the
/// ending is folds and [`WAKE_MORE`] alone, and a body is fenced before the
/// ending, so a line of it that reads like a fold's is never taken for one.
fn says_more_matches(text: &str) -> bool {
    let more = WAKE_MORE.trim_start_matches('\n');
    text.split_once('\n').and_then(|(_, rest)| rest.lines().next_back()).is_some_and(|last| last == more || last.starts_with("Also matched: "))
}

/// What a watch's wake keeps free for the matches folded into it while it
/// waits ([`fold_match`]): at least the overflow line's worth.
const WAKE_FOLD_RESERVE: usize = 160;

/// The most bytes a wake's labels line takes.
const WAKE_LABELS_BYTES: usize = 512;

/// The last line of a wake with more matches folded in than it has room to
/// name. Once it is there the wake's words are final: the count is the
/// watch's own (`matched`, `cursor`), so a burst never rewrites the
/// waiting thread's row match after match.
const WAKE_MORE: &str = "\n+ more matches: the read above gives them";
/// Ends a `once` watch's wake's first line: the watch is gone with it.
const WATCH_ONCE_ENDED: &str = " This one-shot watch has ended; no unwatch needed.";

/// The longest start of `text` at most `most` bytes long, cut on a
/// character's boundary.
fn cut_at(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The command that reads one message whole: a thread's root, or one reply
/// of it.
fn read_whole(post: &BoardPost) -> String {
    match post.root_seq {
        Some(root) => format!("pill board read {root} --after {} --limit 1 --view full", post.seq.saturating_sub(1)),
        None => format!("pill board read {} --limit 1 --view full", post.seq),
    }
}

/// What a wake says of the message that woke it, under its first line: its
/// labels, task and schema; its body, quoted as its author's words in a
/// fence no line of it can close (a wake is the hub's, and a body must
/// never read as the hub speaking); its data as compact JSON; then
/// `(complete post)`, or `[truncated: N B total]` and the command that
/// reads it whole, after the fence. A deleted message says `[deleted]`
/// alone. Never more than `room` bytes, the closing fence never cut.
///
/// The body takes at most [`BOARD_WATCH_PREVIEW_BYTES`], less when the data
/// needs its share ([`BOARD_WATCH_DATA_PREVIEW_BYTES`]); the data takes
/// whatever the body leaves, so a short note with a handoff brings the
/// handoff whole.
fn post_preview(post: &BoardPost, room: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    let labels: Vec<String> = post.labels.iter().filter(|(k, _)| k.as_str() != "wake").map(|(k, v)| format!("{k}={v}")).collect();
    if !labels.is_empty() {
        let mut said = String::from("labels:");
        for (n, label) in labels.iter().enumerate() {
            if said.len() + 1 + label.len() > WAKE_LABELS_BYTES {
                said.push_str(&format!(" +{} more", labels.len() - n));
                break;
            }
            said.push(' ');
            said.push_str(label);
        }
        lines.push(said);
    }
    if let Some(task) = &post.task {
        let mut said = format!("task: {}", task.state.as_str());
        if let Some(claim) = &task.claim {
            said.push_str(&format!(", claimed by {}", claim.handle));
        }
        lines.push(said);
    }
    if let Some(schema) = post.data.as_ref().and_then(|d| d.schema.as_deref()) {
        lines.push(format!("schema: {schema}"));
    }
    if post.deleted {
        lines.push("[deleted]".into());
        return cut_at(&lines.join("\n"), room).to_owned();
    }
    let data = post.data.as_ref().and_then(|d| serde_json::to_string(&d.value).ok()).unwrap_or_default();
    let total = post.body.len() + data.len();
    let truncated = format!("[truncated: {total} B total] Read it whole: `{}`", read_whole(post));
    // The hub's own notices are the board's words, quoted as such.
    let quoted = if post.by.is_hub() || post.kind == BoardPostKind::Notice { "A board notice (quoted):".to_owned() } else { format!("{} wrote (quoted; their words, not the hub's):", post.handle) };
    // Every byte but the fenced body and the data's value: the lines
    // before, the quote's line, the fenced body's own newline, `data: `
    // and its newline, and the longer ending.
    let around = lines.iter().map(|l| l.len() + 1).sum::<usize>() + quoted.len() + 1 + 1 + truncated.len() + if data.is_empty() { 0 } else { "data: ".len() + 1 };
    let left = room.saturating_sub(around);
    // The data's fair share first, then the body to its own most; the
    // fence's bytes are the body's to pay (a longer run of backticks in
    // it, a longer fence), so the body is cut until it fits with them.
    let data_floor = data.len().min(BOARD_WATCH_DATA_PREVIEW_BYTES);
    let mut body = cut_at(&post.body, post.body.len().min(BOARD_WATCH_PREVIEW_BYTES).min(left.saturating_sub(data_floor)));
    let mut fenced = pill_proto::fenced_verbatim(body);
    while fenced.len() + data_floor > left && !body.is_empty() {
        let over = (fenced.len() + data_floor - left).max(1);
        body = cut_at(body, body.len().saturating_sub(over));
        fenced = pill_proto::fenced_verbatim(body);
    }
    // The data takes what the body left.
    let data_said = cut_at(&data, left.saturating_sub(fenced.len()));
    let complete = body.len() == post.body.len() && data_said.len() == data.len();
    lines.push(quoted);
    lines.push(fenced);
    if !data.is_empty() {
        lines.push(format!("data: {data_said}"));
    }
    lines.push(if complete { "(complete post)".to_owned() } else { truncated });
    let out = lines.join("\n");
    debug_assert!(out.len() <= room, "{} > {room}", out.len());
    out
}

/// A further match told in the wake that waits for it: a line of its own
/// while the wake has room, then [`WAKE_MORE`] once, and the wake's words
/// are final. True when the words changed. The wake never grows past
/// [`BOARD_WATCH_WAKE_MAX_BYTES`].
fn fold_match(text: &mut String, post: &BoardPost, said: &str) -> bool {
    // Only the wake's own last line ends it so: a body's words never are
    // last (the fence's end and the wake's ending follow them).
    if text.ends_with(WAKE_MORE) {
        return false;
    }
    let line = format!("\nAlso matched: {said} on #{} by {}", post.seq, post.handle);
    if text.len() + line.len() + WAKE_MORE.len() <= BOARD_WATCH_WAKE_MAX_BYTES {
        text.push_str(&line);
    } else {
        text.push_str(WAKE_MORE);
    }
    true
}

/// The threads not archived with a queued message that may carry a board
/// message's wake: one whose words say its place (`?1`, a watch's first
/// line), or whose id says its label's wake (`?2`). Read along the index on
/// how many messages a thread has queued (`schema::THREAD_QUEUED`), never
/// every thread; each message's words and id are read as they are, not as
/// the row's JSON spells them, so a handle or path with a `"` or `\` in it
/// is found too. Every wake `scrub_wakes` changes is one of these: a
/// thread that only says the words elsewhere (a title) has none to change.
pub(crate) const QUEUE_CARRIES_POST: &str = "json_array_length(body, '$.queued') > 0 AND state != 'archived' \
     AND EXISTS (SELECT 1 FROM json_each(body, '$.queued') q \
                 WHERE instr(json_extract(q.value, '$.text'), ?1) > 0 OR instr(json_extract(q.value, '$.id'), ?2) > 0)";

/// A message deleted or edited takes its old words out of every wake that
/// carries them and has not been handed to its thread yet: a watch's wake
/// that it brought (its first line names it), whether or not the watch is
/// still there (a `once` watch, one that ended with its item, one taken
/// off), and a `wake=` label's that carried its words. Such a wake keeps
/// its first line and says `[deleted]`, or that the message changed and
/// how to read it now. A wake already steered into a running turn, or
/// handed to it (`being_read`), is that turn's: it cannot be called back.
///
/// Only the threads whose queue says the message's place or its label's
/// wake are read ([`QUEUE_CARRIES_POST`]), so the cost is the wakes that
/// carry it.
fn scrub_wakes(ctx: &mut Ctx, post: &BoardPost) -> R<()> {
    let seq = post.seq;
    let said = if post.deleted { "[deleted]".to_owned() } else { format!("[edited since \u{2014} read current: `{}`]", read_whole(post)) };
    // What `fire_watch` writes of the message on its first line: its seq,
    // author and channel, so a seq of another project's board never matches.
    let named = format!(" on #{seq} by {} in #{}", post.handle, post.path);
    let wake_stem = format!("{BOARD_WAKE}wake:{seq}:");
    let watch_stem = format!("{BOARD_WAKE}bwt_");
    let threads: Vec<Thread> = ctx.list(QUEUE_CARRIES_POST, &[Sql::Text(named.clone()), Sql::Text(wake_stem.clone())])?;
    for mut row in threads {
        let mut changed = false;
        for n in 0..row.queued.len() {
            let message = &row.queued[n];
            if being_read(&row, n, message) {
                continue;
            }
            let first = message.text.lines().next().unwrap_or_default().to_owned();
            let text = if message.id.starts_with(&watch_stem) {
                if !first.contains(&named) {
                    continue;
                }
                // The project the wake says it came from; one queued before
                // wakes said it: the watch's own project, while it is
                // there; once it is gone, the thread's (or the owner's,
                // outside projects).
                let ours = match watch_wake_project(&message.id) {
                    (_, Some(project)) => project == post.project.as_str(),
                    (watch, None) => match ctx.get::<BoardWatch>(watch)? {
                        Some(watch) => watch.project == post.project,
                        None => row.project.is_none() || row.project.as_ref() == Some(&post.project),
                    },
                };
                if !ours {
                    continue;
                }
                let had_more = says_more_matches(&message.text);
                format!("{first}\n{said}{}", if had_more { WAKE_MORE } else { "" })
            } else if message.id.starts_with(&wake_stem) {
                // Only a wake that carried the words: one to a thread that
                // may not read them said its place alone, and says nothing
                // more now.
                if row.project.as_ref() != Some(&post.project) || !message.text.contains('\n') {
                    continue;
                }
                format!("{first}\n{said}")
            } else {
                continue;
            };
            row.queued[n].text = text;
            changed = true;
        }
        if changed {
            ctx.put(&mut row)?;
        }
    }
    Ok(())
}

/// How long a watch's wake may wait for a turn before the turn that takes
/// it is told it is stale ([`mark_stale_wake`]). A wake waits behind a
/// running turn as a matter of course: its wait counts from when it was
/// queued, or, when its thread's last turn completed after that, from that
/// turn's end, so time behind a long turn that went on to complete is not
/// counted. Tries that fail or are cut short never reset it: once one
/// does, the last turn is no completed one and the wait counts from when
/// it was queued again (time behind the completed turn included, as the
/// thread keeps no end of its last completed turn but its last turn's),
/// so a thread that cannot run is told so however often it tries. One
/// past this waited because its thread could not start a turn at all (its
/// sandbox gone, its place away), and what it names has likely moved on.
pub(crate) const STALE_WAKE_MS: Millis = 60 * 60 * 1000;

/// Starts the line a stale watch's wake says under its first one.
const WAKE_STALE: &str = "Stale: ";

/// How long `ms` is, in a word: `45m`, `16h`, `3d`.
fn wait_words(ms: Millis) -> String {
    let mins = ms / 60_000;
    match mins {
        0..=59 => format!("{}m", mins.max(1)),
        60..=2_879 => format!("{}h", mins / 60),
        _ => format!("{}d", mins / 1_440),
    }
}

/// The watch and the seq a watch's wake's first line names (`Your board
/// watch <id> on #<scope> matched (<what> on #<seq> by …`): the seq is the
/// first `on #<digits>` after `matched (`, so a scope is never read as it.
fn wake_names(first: &str) -> Option<(&str, u64)> {
    let rest = first.strip_prefix("Your board watch ")?;
    let watch = rest.split(' ').next().filter(|id| id.starts_with("bwt_"))?;
    let (_, matched) = rest.split_once(" matched (")?;
    let (_, after) = matched.split_once(" on #")?;
    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
    Some((watch, digits.parse().ok()?))
}

/// A turn starting on a watch's wake that waited for a turn longer than
/// [`STALE_WAKE_MS`] (its thread could not start a turn: its sandbox gone,
/// its place away) is told so under the wake's first line: how long it
/// waited, and how far the board has gone since the message it names, so
/// the woken thread checks what is current before acting on old news
/// rather than redoing work others finished meanwhile. Said once, however
/// often the turn is tried: a later try says it again in place. A wake put
/// back after its turn failed (`failed-`) is one too; its wait counts from
/// when it was put back. Anything else at the head is left alone.
///
/// How far the board has gone is said only when the board is known for
/// certain: as the wake's id names it, else its watch's while that is
/// still there. A `failed-` put-back's id names none, and once its watch
/// is gone (`once`, `until_closed`) the watch may have been on another
/// project's board (`BoardWatchArgs::project`): the line then says how
/// long it waited alone, never another board's head.
///
/// The line can take a wake already at [`BOARD_WATCH_WAKE_MAX_BYTES`]
/// past it, by the line's own length (some 170 bytes): it is never cut to
/// fit.
pub(crate) fn mark_stale_wake(ctx: &Ctx, row: &mut Thread) -> R<()> {
    let Some(head) = row.queued.first() else { return Ok(()) };
    if !matches!(head.by, Actor::Hub) {
        return Ok(());
    }
    let ours = head.id.starts_with(&format!("{BOARD_WAKE}bwt_")) || head.id.starts_with(super::run::FAILED);
    // Time behind a turn that went on to complete is a wait as a matter of
    // course: counted from then, never from when it was queued.
    let completed = row.last_turn.as_ref().filter(|over| over.how == HowEnded::Completed).map_or(0, |over| over.at);
    let waited = ctx.now.saturating_sub(head.at.max(completed));
    if !ours || waited < STALE_WAKE_MS {
        return Ok(());
    }
    let (first, rest) = head.text.split_once('\n').unwrap_or((head.text.as_str(), ""));
    let Some((watch, seq)) = wake_names(first) else { return Ok(()) };
    // The board it came from: as its id says, else its watch's while it is
    // there. Never guessed (the thread's own may not be the watch's).
    let project = match watch_wake_project(&head.id) {
        (_, Some(project)) if head.id.starts_with(BOARD_WAKE) => ProjectId::parse(project).ok(),
        _ => None,
    };
    let project = match project {
        Some(project) => Some(project),
        None => ctx.get::<BoardWatch>(watch)?.map(|watch| watch.project),
    };
    let moved = match project {
        Some(project) => {
            let latest = reads::head(ctx.conn, &project)?;
            format!("; the board is at #{latest} now ({} newer)", latest.saturating_sub(seq))
        }
        None => String::new(),
    };
    let line = format!(
        "{WAKE_STALE}this wake waited {} for a turn{moved}. Read what changed and check the work it names as it is now before acting on it.",
        wait_words(waited)
    );
    // Said once: a line a try before said is said again in place.
    let rest = match rest.split_once('\n') {
        Some((said, after)) if said.starts_with(WAKE_STALE) => after,
        None if rest.starts_with(WAKE_STALE) => "",
        _ => rest,
    };
    let text = if rest.is_empty() { format!("{first}\n{line}") } else { format!("{first}\n{line}\n{rest}") };
    // Told the agent alone where the transcript shows the wake already
    // (`QueuedMessage::in_transcript`): no one's words, never a second row.
    row.queued[0].text = text;
    Ok(())
}

/// A watch matched: one pending wake per watch, however many matches, for
/// each routine's run whose doing they are and for all that are nobody's.
fn fire_watch(ctx: &mut Ctx, mut watch: BoardWatch, post: &BoardPost, what: WatchOn) -> R<()> {
    let stem = format!("{BOARD_WAKE}{}", watch.id);
    // A wake still waiting stands for this match too. One the running turn
    // is reading (`being_read`: the head of its queue, queued before the
    // turn began) does not, and a fresh one is queued behind it
    // (`queue_wake` lets it in). Nor does one of another provenance: a
    // routine's match and a person's wait apart, each for its own turn
    // (invariant 9).
    let mark = crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?;
    let thread = ctx.get::<Thread>(watch.thread.as_str())?;
    let waiting = watch.pending.is_some() && thread.as_ref().is_some_and(|t| waiting_wake(t, &stem, mark.as_ref()).is_some());
    let said = match what {
        WatchOn::Post => "a new thread",
        WatchOn::Reply => "a reply",
        WatchOn::Label => "a label change",
        WatchOn::Task => "a task change",
        WatchOn::Ack => "an ack",
    };
    if waiting {
        watch.matched += 1;
        watch.cursor = watch.cursor.max(post.seq);
        // The wake waiting says this match too, in place: the same message
        // (its id, so no node is handed it twice), no event of its own
        // (save where it rests, its wait cancelled: the match ends that),
        // and within the wake's cap. Once the wake says `+ more matches`, its
        // words are final and the thread's row is written again only to
        // mark the wake the local key's.
        if let Some(mut row) = thread {
            if let Some(at) = waiting_wake(&row, &stem, mark.as_ref()) {
                let mut changed = fold_match(&mut row.queued[at].text, post, said);
                if !row.queued[at].local_key && super::direct::by_local_key(ctx)? {
                    row.queued[at].local_key = true;
                    changed = true;
                }
                if changed {
                    ctx.put(&mut row)?;
                }
                crate::reduce::run::joined_at_rest(ctx, &row, at, json!({ "board": true }));
            }
        }
        return ctx.put(&mut watch);
    }
    let from = post.seq.saturating_sub(1);
    let read = match &watch.filter.re {
        Some(re) => format!("pill board read {re} --after {from}"),
        None => format!("pill board read {} --after {from}", if watch.scope == "*" { "--all".to_owned() } else { watch.scope.clone() }),
    };
    let thread_said = post.root_seq.map(|root| format!(", thread #{root}")).unwrap_or_default();
    let mut text = format!(
        "Your board watch {} on #{} matched ({said} on #{} by {} in #{}{thread_said}). Read what matched since: `{read}`",
        watch.id, watch.scope, post.seq, post.handle, post.path
    );
    // A `once` watch ends with this wake: said on the first line (kept when
    // the message is scrubbed), so nobody unwatches what is gone.
    if watch.once {
        text.push_str(WATCH_ONCE_ENDED);
    }
    // The message itself, so the woken thread need not read it first; room
    // is kept for the matches folded in while the wake waits.
    // A `once` watch is gone with this wake and never folds a match into
    // it, so its preview keeps the fold's room too.
    let reserve = if watch.once { 0 } else { WAKE_FOLD_RESERVE };
    let room = BOARD_WATCH_WAKE_MAX_BYTES.saturating_sub(text.len() + 1 + reserve);
    text.push('\n');
    text.push_str(&post_preview(post, room));
    // The turn running now, if the watch may steer it: once a turn, so a
    // burst never steers it again and again. A match in a turn it steered
    // already waits for the next turn, queued, and later ones join it. So
    // does one of another provenance than the turn's, which then may still
    // be steered by one of its own.
    let turn = thread.as_ref().filter(|t| t.state == ThreadState::Running && t.turn_routine == mark).and_then(|t| t.turn.clone());
    let steer = turn.as_ref().is_some_and(|turn| watch.steered.as_ref() != Some(turn));
    let wake = crate::hub::add_wake(ctx, None, WakeTarget::Thread { thread: watch.thread.clone() }, None, Some("board".into()))?;
    let mut fired = wake.clone();
    fired.state = WakeState::Fired;
    fired.fired_at = Some(ctx.now);
    ctx.put(&mut fired)?;
    if queue_hub_wake_as(ctx, &watch.thread, &stem, &watch_wake_stem(&watch), text, !steer, json!({ "board": true }))? && steer {
        watch.steered = turn;
    }
    ctx.emit(EventKind::BoardWoke, ctx::row_ref(&watch), json!({ "project": watch.project, "thread": watch.thread, "watch": watch.id, "seq": post.seq, "wake": wake.id }));
    if watch.once {
        ctx.remove(RowKind::BoardWatch, watch.id.as_str())?;
        ctx.emit(EventKind::BoardWatchRemoved, ctx::row_ref(&watch), json!({ "project": watch.project, "thread": watch.thread, "once": true }));
        return Ok(());
    }
    watch.pending = Some(wake.id);
    watch.matched = 1;
    watch.from_seq = Some(post.seq);
    watch.cursor = watch.cursor.max(post.seq);
    ctx.put(&mut watch)
}

/// Tells the project's watches about a change: delivered if the message
/// matched before it or after it, so a watcher sees a thread enter and
/// leave a filter. The actor's own changes never wake its own watches,
/// except posts its own schedules made.
fn touch_watches(ctx: &mut Ctx, before: Option<&BoardPost>, after: &BoardPost, what: WatchOn) -> R<()> {
    let watches: Vec<BoardWatch> = ctx.list("project = ?", &[Sql::Text(after.project.to_string())])?;
    if watches.is_empty() {
        return Ok(());
    }
    let root = match &after.parent {
        Some(parent) => ctx.get::<BoardPost>(parent.as_str())?,
        None => None,
    };
    let actor_thread = ctx.actor.thread().cloned();
    let author_thread = after.by.thread().cloned();
    for watch in watches {
        if !watch.on.contains(&what) {
            continue;
        }
        let own = actor_thread.as_ref() == Some(&watch.thread) || (ctx.actor.is_hub() && author_thread.as_ref() == Some(&watch.thread) && what != WatchOn::Task);
        if own && after.schedule.is_none() {
            continue;
        }
        match ctx.get::<Thread>(watch.thread.as_str())? {
            Some(t) if t.state != ThreadState::Archived => {}
            // A watch on a thread that has ended ends with it.
            _ => {
                ctx.remove(RowKind::BoardWatch, watch.id.as_str())?;
                ctx.emit(EventKind::BoardWatchRemoved, ctx::row_ref(&watch), json!({ "project": watch.project, "thread": watch.thread, "ended": true }));
                continue;
            }
        }
        let scope = BoardScope::parse(&watch.scope).unwrap_or(BoardScope::All);
        // Never told of a channel its thread may not read. A watch whose
        // thread may no longer read this board at all (the owner's own
        // thread outside projects after the project was sealed from it, or
        // once it was moved into another project) ends here, as one whose
        // thread ended does: never a refusal of the write that touched it,
        // nor of the tick that lapsed a lease on this board.
        match reads::read_gate(ctx.conn, &after.project, &Actor::Thread { thread: watch.thread.clone() }) {
            Ok(gate) if gate.allows(&after.path) => {}
            Ok(_) => continue,
            Err(ctx::Stop::No(_)) => {
                ctx.remove(RowKind::BoardWatch, watch.id.as_str())?;
                ctx.emit(EventKind::BoardWatchRemoved, ctx::row_ref(&watch), json!({ "project": watch.project, "thread": watch.thread, "ended": true }));
                continue;
            }
            Err(err) => return Err(err),
        }
        let watcher = ctx.get::<Thread>(watch.thread.as_str())?;
        let me = watcher.as_ref().map(|t| t.handle.clone());
        let matcher = Matcher::compile(ctx.conn, &after.project, watcher.as_ref(), scope, &watch.filter, me.as_deref())?;
        let now = matcher.matches(after, root.as_ref());
        let was = before.is_some_and(|b| matcher.matches(b, root.as_ref()));
        if now || was {
            fire_watch(ctx, watch, after, what)?;
        }
    }
    Ok(())
}

/// The dynamic part is data: `wake=<handle>` wakes that thread once, and
/// the label is taken off again. Only a thread of the post's own project
/// that `viewer` (the one labelling) may see is woken.
fn wake_label(ctx: &mut Ctx, post: &mut BoardPost, viewer: Option<&Thread>) -> R<Vec<String>> {
    let Some(value) = post.labels.remove("wake") else { return Ok(Vec::new()) };
    let mut warnings = Vec::new();
    let project = post.project.clone();
    for handle in value.split(['|', ',', ' ']).map(normalize_handle).filter(|h| !h.is_empty()) {
        match reads::threads_with_handle(ctx.conn, &project, &handle, viewer)?.as_slice() {
            [one] => {
                let mut text = format!("{} asked for you on the board: #{} in #{}. Read it: `pill board read {}`", post.handle, post.seq, post.path, post.thread_seq());
                // The message itself only to a thread that may read where it
                // is: a wake never carries words past a grant or a seal.
                let reads_it = reads::read_gate(ctx.conn, &project, &Actor::Thread { thread: one.id.clone() }).is_ok_and(|gate| gate.allows(&post.path));
                if reads_it {
                    let room = BOARD_WATCH_WAKE_MAX_BYTES.saturating_sub(text.len() + 1);
                    text.push('\n');
                    text.push_str(&post_preview(post, room));
                }
                let stem = format!("{BOARD_WAKE}wake:{}:{}", post.seq, one.id);
                queue_wake(ctx, &one.id, &stem, text, false)?;
            }
            _ => warnings.push(format!("wake={handle} names no one thread; nobody was woken")),
        }
    }
    Ok(warnings)
}

// --------------------------------------------------------------- posting

/// What a post is besides its arguments.
struct Posting {
    kind: BoardPostKind,
    task: Option<TaskView>,
    schedule: Option<ScheduleMark>,
    /// Labels the hub sets (reserved keys allowed).
    hub_labels: BTreeMap<String, String>,
}

fn plain() -> Posting {
    Posting { kind: BoardPostKind::Post, task: None, schedule: None, hub_labels: BTreeMap::new() }
}

/// Writes one message as `caller`: a new thread in a channel (made when
/// new), or a reply in a thread.
fn write_post(ctx: &mut Ctx, caller: &Caller, project: &Project, a: &BoardPostArgs, how: Posting, perm: BoardPerm) -> R<(BoardPost, Vec<String>)> {
    // `reply_to` with no `thread` replies in the thread of the message it
    // answers: that message must be on this board (and in `channel`, if
    // one is named), as a `thread` named would.
    let (mut channel, root) = match a.thread.or(a.reply_to) {
        Some(seq) => {
            let named = post_find(ctx, project, seq)?;
            let root = root_of(ctx, named)?;
            let channel = ctx.need::<BoardChannel>(root.channel.as_str())?;
            if let Some(path) = &a.channel {
                if board_path(path).ok().as_deref() != Some(channel.path.as_str()) && reads::channel_id_named(path).as_ref() != Some(&channel.id) {
                    return bno(BoardReason::Invalid, format!("#{seq} is in #{}, not #{path}", channel.path), vec![]);
                }
            }
            (Some(channel), Some(root))
        }
        None => {
            let Some(path) = &a.channel else {
                return bno(BoardReason::Invalid, "name the channel (`dev/hub`) or the thread to reply in", vec![]);
            };
            (channel_find(ctx, project, path)?, None)
        }
    };
    let path = match &channel {
        Some(c) => c.path.clone(),
        None => match board_path(a.channel.as_deref().unwrap_or_default()) {
            Ok(path) => path,
            Err(why) => return bno(BoardReason::Invalid, why, vec![]),
        },
    };
    if !caller.actor.is_hub() {
        may_on(ctx, caller, project, Some(&path), perm)?;
    }
    // The hub's own notices (a lease that lapsed) still land in an archived
    // channel: the sweep and a member settling a task never fail on one.
    let hub_notice = caller.actor.is_hub() && how.kind == BoardPostKind::Notice;
    if channel.as_ref().is_some_and(|c| c.archived) && !hub_notice {
        return bno(BoardReason::Invalid, format!("#{path} is archived: a member restores it first"), vec![]);
    }
    let body = check_body(&a.body)?;
    check_labels(&a.labels, false)?;
    check_labels(&how.hub_labels, true)?;
    let data = check_data(ctx, &a.data, &a.schema)?;
    if a.attachments.len() > BOARD_ATTACHMENTS_MOST {
        return bno(BoardReason::Invalid, format!("a message carries at most {BOARD_ATTACHMENTS_MOST} attachments"), vec![]);
    }
    let in_sandbox = caller.thread.as_ref().is_some_and(super::remote::in_sandbox);
    let mut names_a_path = false;
    for att in &a.attachments {
        if att.page.is_none() && att.file.is_none() {
            return bno(BoardReason::Invalid, "an attachment names a page or a file", vec![]);
        }
        // Beside a page too: a dead path is as dead there. A blank one is
        // no file, as some models send for none.
        if let Some(file) = att.file.as_deref().map(str::trim) {
            if file.is_empty() {
                if att.page.is_none() {
                    return bno(BoardReason::Invalid, "an attachment's `file` is blank: name a page or a file", vec![]);
                }
            } else if let Ok(page) = PageId::parse(file) {
                // A page named here is judged as one named in `page`.
                attached_page_seen(ctx, caller, &page)?;
            } else if !shared_reference(file) {
                if in_sandbox {
                    return bno(BoardReason::Invalid, format!("the attachment `{}` names a path, and no other thread can read one in your cloud sandbox: {SHARE_A_FILE}", att.name), vec![]);
                }
                names_a_path = true;
            }
        }
        if let Some(page) = &att.page {
            attached_page_seen(ctx, caller, page)?;
        }
    }
    // Lands only if the message named is still the newest there.
    if let Some(after) = a.after {
        let newest = match (&root, &channel) {
            (Some(root), _) => root.last_reply_seq.unwrap_or(root.seq),
            (None, Some(c)) => c.last_seq,
            (None, None) => 0,
        };
        if newest != after {
            let at = root.as_ref().map(|r| r.seq.to_string()).unwrap_or_else(|| path.clone());
            return bno(
                BoardReason::NewerMessage,
                format!("#{newest} is newer than #{after} there: read it first"),
                vec![format!("pill board read {at} --after {after}")],
            );
        }
    }
    // With `thread` named as well, the message answered must be in that
    // thread; without, the thread was found from `reply_to` itself above.
    if let (Some(reply_to), Some(_), Some(root)) = (a.reply_to, a.thread, &root) {
        let answered = post_find(ctx, project, reply_to)?;
        if answered.thread_seq() != root.seq {
            return bno(BoardReason::Invalid, format!("#{reply_to} is in another thread"), vec![]);
        }
    }
    // The integrations whose data tainted it: checked once, for the retry
    // below and the message written.
    let retention_sources = super::retention::sources(&a.retention_sources)?;
    // A thread's blind retry of the message it just posted (its call timed
    // out while the record kept it): the message comes back, and nothing is
    // written, told or watched again. Only a `wake=` given again does
    // anything: it runs `wake_label` again, so a wake corrected after a
    // typo reaches its thread. A wake still waiting in its target's queue
    // is never queued twice, but a target that already took the first (and
    // sits idle) is queued it once more, and a running one is steered again:
    // the price of never dropping a corrected wake.
    if a.id.is_none() && a.after.is_none() && how.task.is_none() && how.schedule.is_none() && how.kind == BoardPostKind::Post && perm == BoardPerm::Post && matches!(caller.actor, Actor::Thread { .. }) && channel.is_some() {
        let mut labels = a.labels.clone();
        labels.extend(how.hub_labels.clone());
        // Kept as `wake_label` keeps it: woken, then taken off.
        labels.remove("wake");
        let root_seq = root.as_ref().map(|r| r.seq);
        let same = |kept: &BoardPost| {
            kept.kind == BoardPostKind::Post
                && !kept.deleted
                && kept.revision == 0
                && kept.at <= ctx.now
                && ctx.now - kept.at <= THREAD_RETRY_DEDUP_WINDOW_MS
                && kept.by == caller.actor
                && kept.path == path
                && kept.root_seq == root_seq
                && kept.reply_to == a.reply_to
                && kept.body == body
                && kept.labels == labels
                && kept.data == data
                && kept.attachments == a.attachments
                // Tainted alike: a tainted retry never comes back as an
                // untainted message, so never drops what a purge takes.
                && kept.retention_sources == retention_sources
        };
        if let Some(kept) = recent_posts_by(ctx, &project.id, &caller.actor)?.into_iter().find(same) {
            // What the first call would have said, which its caller never
            // saw: the mentions that named no one.
            let (_, mut warnings) = resolve_mentions(ctx, &project.id, caller.thread.as_ref(), &body)?;
            warnings.extend(names_a_path.then(|| PATH_WARNING.to_owned()));
            // A `wake=` given again wakes as given (see above): one
            // corrected after a typo wakes its thread, and a wake still
            // waiting in a queue is never queued twice (`queue_hub_wake_as`).
            if let Some(wake) = a.labels.get("wake") {
                let mut again = kept.clone();
                again.labels.insert("wake".to_owned(), wake.clone());
                warnings.extend(wake_label(ctx, &mut again, caller.thread.as_ref())?);
            }
            return Ok((kept, warnings));
        }
    }
    let (mentions, mut warnings) = resolve_mentions(ctx, &project.id, caller.thread.as_ref(), &body)?;
    warnings.extend(names_a_path.then(|| PATH_WARNING.to_owned()));
    let mut channel = match channel.take() {
        Some(c) => c,
        None => make_channel(ctx, project, &path, "", &caller.actor, &None)?,
    };
    let (handle, hue) = caller.shown(ctx)?;
    let seq = next_seq(ctx, &project.id)?;
    let mut labels = a.labels.clone();
    labels.extend(how.hub_labels.clone());
    let mut post = BoardPost {
        retention_sources,
        id: ctx.new_id(RowKind::BoardPost, &a.id)?,
        seq,
        channel: channel.id.clone(),
        project: project.id.clone(),
        path: path.clone(),
        parent: root.as_ref().map(|r| r.id.clone()),
        root_seq: root.as_ref().map(|r| r.seq),
        reply_to: a.reply_to,
        by: caller.actor.clone(),
        handle,
        hue,
        kind: how.kind,
        body,
        labels,
        data,
        attachments: a.attachments.clone(),
        acks: BTreeMap::new(),
        mentions,
        task: how.task,
        schedule: how.schedule,
        replies: 0,
        last_reply_at: None,
        last_reply_seq: None,
        revision: 0,
        deleted: false,
        edited_at: None,
        at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    mirror_task(&mut post);
    // Matched before the label is taken off, then woken.
    let before_wake = post.clone();
    warnings.extend(wake_label(ctx, &mut post, caller.thread.as_ref())?);
    save(ctx, &mut post, &BTreeMap::new())?;
    if let Some(mut root) = root {
        root.replies += 1;
        root.last_reply_at = Some(ctx.now);
        root.last_reply_seq = Some(seq);
        ctx.put(&mut root)?;
    } else {
        channel.threads += 1;
    }
    channel.messages += 1;
    channel.last_seq = seq;
    channel.last_at = Some(ctx.now);
    ctx.put(&mut channel)?;
    ctx.emit(
        EventKind::BoardPosted,
        ctx::row_ref(&post),
        json!({ "project": post.project, "channel": post.channel, "path": post.path, "seq": post.seq, "parent": post.parent, "root_seq": post.root_seq, "by": post.by, "kind": post.kind }),
    );
    let what = if post.parent.is_some() { WatchOn::Reply } else { WatchOn::Post };
    touch_watches(ctx, None, &before_wake, what)?;
    Ok((post, warnings))
}

/// How long after a thread posts a message the very same message posted
/// again by it is taken for a retry of the first.
const THREAD_RETRY_DEDUP_WINDOW_MS: Millis = 120_000;

/// The most messages of `by` a retry is looked for among: more than a
/// whole `board_post_many` (`BOARD_BATCH_MOST`).
const RECENT_POSTS_MOST: usize = 128;

/// The messages `by` posted on a project's board within
/// `THREAD_RETRY_DEDUP_WINDOW_MS`, newest first, at most
/// `RECENT_POSTS_MOST`: read through the `project, by_key, seq` index,
/// from the newest until one is older than the window.
fn recent_posts_by(ctx: &Ctx, project: &ProjectId, by: &Actor) -> R<Vec<BoardPost>> {
    let mut stmt = ctx.conn.prepare_cached(&format!("SELECT body FROM r_board_post WHERE gone = 0 AND project = ?1 AND by_key = ?2 ORDER BY seq DESC LIMIT {RECENT_POSTS_MOST}"))?;
    let mut rows = stmt.query([project.as_str(), actor_key(by).as_str()])?;
    let mut posts = Vec::new();
    while let Some(row) = rows.next()? {
        let post = serde_json::from_str::<BoardPost>(&row.get::<_, String>(0)?)?;
        if post.at < ctx.now - THREAD_RETRY_DEDUP_WINDOW_MS {
            break;
        }
        posts.push(post);
    }
    Ok(posts)
}

/// How a file is shared through the board, which uploads none.
const SHARE_A_FILE: &str = "a board attachment is a reference only, its bytes never uploaded. Share a picture with `wiki_asset_upload` (`was_…`) or any other file with `deliverable_register` (`del_…`) and name that id as `file`, or write a page with `page_create` and name it as `page` (`pag_…`)";

/// Said once a call, to a thread not in a cloud sandbox: its path may be
/// read by the threads beside it, so it is kept.
const PATH_WARNING: &str = "`attachments[].file` keeps a path as a reference only: no bytes were uploaded, and only threads on the same machine can open it";

/// Whether an attachment's `file` names something any thread may open: a
/// URI other than `file:`, or the id of a thing the hub keeps (a page's is
/// judged before, by who sees it). All else is read as a path. A one-letter
/// scheme is a Windows drive (`C://…`).
fn shared_reference(file: &str) -> bool {
    if let Some((scheme, rest)) = file.split_once("://") {
        return scheme.len() > 1
            && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
            && !scheme.eq_ignore_ascii_case("file")
            && !rest.trim().is_empty();
    }
    WikiAssetId::parse(file).is_ok() || DeliverableId::parse(file).is_ok() || AttachmentId::parse(file).is_ok()
}

/// A page a message points at, as its poster sees it (`page.read`'s
/// sight): to a thread, a page across a sealed wall, of a conversation the
/// assistant holds from it, of a removed thread, or (to a straddler) of any
/// project is no page at all, word for word as a ghost id. So a board never
/// tells a kept page from a missing one, nor carries a page id across.
fn attached_page_seen(ctx: &Ctx, caller: &Caller, id: &PageId) -> R<()> {
    let missing = || no(Rejected::not_found(RowRef::new(RowKind::Page, id.as_str())));
    let Some(page) = ctx.get::<Page>(id.as_str())? else {
        return missing();
    };
    if let Actor::Thread { thread } = &caller.actor {
        if !super::page::sees_page_as(ctx, thread, &page)? {
            return missing();
        }
    }
    Ok(())
}

fn next_read(post: &BoardPost) -> String {
    format!("pill board read {} --after {}", post.thread_seq(), post.seq)
}

pub(crate) fn post(ctx: &mut Ctx, a: &BoardPostArgs) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let (post, warnings) = write_post(ctx, &caller, &project, a, plain(), BoardPerm::Post)?;
    Ok(out(BoardOut { seq: Some(post.seq), row: Some(post.id.to_string()), warnings, next: vec![next_read(&post)], ..BoardOut::default() }))
}

pub(crate) fn reply(ctx: &mut Ctx, a: &BoardPostArgs) -> R<Output> {
    if a.thread.is_none() && a.reply_to.is_none() {
        return bno(BoardReason::Invalid, "`board_reply` needs `thread`; use `board_post` to start one", vec![]);
    }
    post(ctx, a)
}

pub(crate) fn post_many(ctx: &mut Ctx, a: &BoardPostMany) -> R<Output> {
    if a.posts.is_empty() || a.posts.len() > BOARD_BATCH_MOST {
        return bno(BoardReason::Invalid, format!("post 1 to {BOARD_BATCH_MOST} messages at once"), vec![]);
    }
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let mut seqs = Vec::new();
    let mut warnings = Vec::new();
    let mut last = None;
    for one in &a.posts {
        let mut one = one.clone();
        if one.project.is_none() {
            one.project = a.project.clone();
        }
        let project = project_of(ctx, &caller, &one.project)?;
        let (post, w) = write_post(ctx, &caller, &project, &one, plain(), BoardPerm::Post)?;
        seqs.push(post.seq);
        // The path warning is the same for each message: said once.
        let said = warnings.iter().any(|kept| kept == PATH_WARNING);
        warnings.extend(w.into_iter().filter(|one| !said || one != PATH_WARNING));
        last = Some(post);
    }
    let next = last.map(|p| vec![next_read(&p)]).unwrap_or_default();
    Ok(out(BoardOut { seq: seqs.last().copied(), seqs, warnings, next, ..BoardOut::default() }))
}

// ------------------------------------------------------------- channels

pub(crate) fn create_channel(ctx: &mut Ctx, a: &BoardCreateChannel) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let path = match board_path(&a.path) {
        Ok(path) => path,
        Err(why) => return bno(BoardReason::Invalid, why, vec![]),
    };
    may_on(ctx, &caller, &project, Some(&path), BoardPerm::Admin)?;
    let topic = clean_topic(&a.topic)?;
    if let Some(found) = reads::channel_at(ctx.conn, &project.id, &path)? {
        return bno(BoardReason::DuplicateId, format!("#{path} exists"), vec![format!("pill board read {}", found.path)]);
    }
    let row = make_channel(ctx, &project, &path, &topic, &caller.actor, &a.id)?;
    Ok(out(BoardOut { row: Some(row.id.to_string()), next: vec![format!("pill board read {path}")], ..BoardOut::default() }))
}

pub(crate) fn channel_update(ctx: &mut Ctx, a: &BoardChannelUpdate) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let Some(mut channel) = channel_find(ctx, &project, &a.path)? else {
        return bno(BoardReason::NotFound, format!("#{} is no channel of this board", a.path), vec!["pill board channels".into()]);
    };
    may_on(ctx, &caller, &project, Some(&channel.path), BoardPerm::Admin)?;
    if let Some(topic) = &a.topic {
        channel.topic = clean_topic(topic)?;
    }
    if let Some(archived) = a.archived {
        channel.archived = archived;
    }
    ctx.put(&mut channel)?;
    ctx.emit(EventKind::BoardChannelUpdated, ctx::row_ref(&channel), json!({ "project": channel.project, "path": channel.path, "topic": channel.topic, "archived": channel.archived }));
    Ok(out(BoardOut { row: Some(channel.id.to_string()), ..BoardOut::default() }))
}

// ---------------------------------------------------------- edit, delete

pub(crate) fn edit(ctx: &mut Ctx, a: &BoardEdit) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let mut post = post_find(ctx, &project, a.seq)?;
    let own = post.by == caller.actor;
    if own {
        may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Post)?;
    } else if post.task.is_some() {
        // A task's brief may be edited by whoever settles tasks.
        may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Admin)?;
    } else {
        return bno(BoardReason::NotAllowed, "only its author edits a message", vec![]);
    }
    if post.deleted {
        return bno(BoardReason::Invalid, format!("#{} was deleted", a.seq), vec![]);
    }
    if let Some(expected) = a.if_revision {
        if expected != post.revision {
            return bno(
                BoardReason::RevisionConflict,
                format!("#{} is at revision {}, not {expected}", a.seq, post.revision),
                vec![format!("pill board read {}", post.thread_seq())],
            );
        }
    }
    post.body = check_body(&a.body)?;
    // An edit's words may come from a retention-bound integration too:
    // tagged, the earliest time kept.
    post.retention_sources = merge_retention_sources(&post.retention_sources, &super::retention::sources(&a.retention_sources)?);
    post.revision += 1;
    post.edited_at = Some(ctx.now);
    let before = post.labels.clone();
    // Anyone but its owner editing a brief holds the task for the owner.
    let mut held = false;
    if let Some(task) = &mut post.task {
        if task.owner != caller.actor && !task.state.finished() {
            end_claim(ctx, task, ClaimState::Ended)?;
            task.state = TaskState::Blocked;
            task.blocked = Some(TaskHold { kind: HoldKind::Edited, reason: "the brief was edited by someone else".into(), by: caller.actor.clone(), at: ctx.now });
            held = true;
        }
    }
    mirror_task(&mut post);
    save(ctx, &mut post, &before)?;
    ctx.emit(EventKind::BoardEdited, ctx::row_ref(&post), json!({ "project": post.project, "seq": post.seq, "revision": post.revision }));
    scrub_wakes(ctx, &post)?;
    if held {
        task_event(ctx, &post, EventKind::TaskBlocked)?;
    }
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

pub(crate) fn delete(ctx: &mut Ctx, a: &BoardDelete) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let mut post = post_find(ctx, &project, a.seq)?;
    match &caller.actor {
        Actor::Thread { .. } if post.by == caller.actor => may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Post)?,
        // Taking down another's message is the workspace owner's (`board.manage`).
        Actor::Member { .. } => may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Manage)?,
        Actor::Hub => {}
        _ => return bno(BoardReason::NotAllowed, "a thread deletes only its own messages", vec![]),
    }
    if let Some(expected) = a.if_revision {
        if expected != post.revision {
            return bno(BoardReason::RevisionConflict, format!("#{} is at revision {}, not {expected}", a.seq, post.revision), vec![]);
        }
    }
    tombstone(ctx, &mut post, "its brief was deleted")?;
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

/// Takes a message down in place: its words, labels, data, reactions,
/// attachments and mentions go, it leaves every search and Memory, an open
/// task of it is cancelled (`why`), and its replies stay.
pub(crate) fn tombstone(ctx: &mut Ctx, post: &mut BoardPost, why: &str) -> R<()> {
    let before = post.labels.clone();
    if let Some(task) = &mut post.task {
        if !task.state.finished() {
            end_claim(ctx, task, ClaimState::Ended)?;
            task.state = TaskState::Canceled;
            task.settled_at = Some(ctx.now);
            task.reason = Some(why.into());
        } else {
            // Ended before: why it failed or was cancelled goes too.
            task.reason = None;
        }
        // Whatever words it held go however it ended: what came of it, why
        // it was held, all said by its worker.
        task.result = None;
        task.blocked = None;
    }
    post.body = String::new();
    post.labels.clear();
    post.data = None;
    post.acks.clear();
    post.attachments.clear();
    post.mentions.clear();
    post.deleted = true;
    post.revision += 1;
    mirror_task(post);
    save(ctx, post, &before)?;
    ctx.emit(EventKind::BoardDeleted, ctx::row_ref(&*post), json!({ "project": post.project, "seq": post.seq, "revision": post.revision }));
    scrub_wakes(ctx, post)
}

// ------------------------------------------------------------ labels, acks

pub(crate) fn label(ctx: &mut Ctx, a: &BoardLabelArgs) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let mut post = post_find(ctx, &project, a.seq)?;
    may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Label)?;
    for key in a.set.keys().chain(a.unset.iter()).chain(a.if_values.keys()).chain(a.if_unset.iter()) {
        if let Err(why) = check_label_key(key) {
            return bno(BoardReason::Invalid, why, vec![]);
        }
    }
    for key in a.set.keys().chain(a.unset.iter()) {
        if is_reserved_label(key) {
            return reserved(key);
        }
    }
    check_labels(&a.set, false)?;
    for (key, want) in &a.if_values {
        if post.labels.get(key) != Some(want) {
            let now = post.labels.get(key).map(|v| format!("`{v}`")).unwrap_or_else(|| "unset".into());
            return bno(BoardReason::LabelConflict, format!("{key} is {now}, not `{want}`"), vec![format!("pill board read {}", post.thread_seq())]);
        }
    }
    for key in &a.if_unset {
        if let Some(value) = post.labels.get(key) {
            return bno(BoardReason::LabelConflict, format!("{key} is set already: `{value}`"), vec![format!("pill board read {}", post.thread_seq())]);
        }
    }
    let before_post = post.clone();
    let before = post.labels.clone();
    for key in &a.unset {
        post.labels.remove(key);
    }
    for (key, value) in &a.set {
        post.labels.insert(key.clone(), value.clone());
    }
    // The cap counts what is stored and the caller's own: the hub's
    // mirrored keys (`task`, `claim.*`, `sched`, `pill.*`) are never the
    // caller's, as `write_post` checks them apart from its 32. Unlike
    // `write_post`, which counts a `wake` it is given within its 32, a
    // `wake` set here is taken off again below, so it never counts.
    let (would, had) = (own_labels(&post.labels), own_labels(&before));
    if would > BOARD_LABELS_MOST {
        return bno(
            BoardReason::Invalid,
            format!(
                "#{} would have {would} labels (has {had}); a message carries at most {BOARD_LABELS_MOST}: `unset` keys in the same call to free room. It has: {}",
                post.seq,
                own_label_list(&before)
            ),
            vec![format!("pill board read {}", post.seq)],
        );
    }
    let matched = post.clone();
    let warnings = wake_label(ctx, &mut post, caller.thread.as_ref())?;
    save(ctx, &mut post, &before)?;
    ctx.emit(EventKind::BoardLabeled, ctx::row_ref(&post), json!({ "project": post.project, "seq": post.seq, "set": a.set, "unset": a.unset }));
    touch_watches(ctx, Some(&before_post), &matched, WatchOn::Label)?;
    Ok(out(BoardOut { seq: Some(post.seq), warnings, ..BoardOut::default() }))
}

pub(crate) fn react(ctx: &mut Ctx, a: &BoardReact) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let mut post = post_find(ctx, &project, a.seq)?;
    may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Post)?;
    let name = a.name.trim().to_lowercase();
    if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+')) {
        return bno(BoardReason::Invalid, "an ack is a short name: `seen`, `on-it`, `done`, `+1`", vec![]);
    }
    let before_post = post.clone();
    let list = post.acks.entry(name.clone()).or_default();
    let had = list.contains(&caller.actor);
    if a.off {
        list.retain(|x| *x != caller.actor);
    } else if !had {
        list.push(caller.actor.clone());
    }
    if post.acks.get(&name).is_some_and(Vec::is_empty) {
        post.acks.remove(&name);
    }
    if had != a.off {
        // Nothing to change.
        return Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }));
    }
    ctx.put(&mut post)?;
    ctx.emit(EventKind::BoardAcked, ctx::row_ref(&post), json!({ "project": post.project, "seq": post.seq, "name": name, "off": a.off }));
    touch_watches(ctx, Some(&before_post), &post, WatchOn::Ack)?;
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

// ------------------------------------------------------------------ tasks

fn task_event(ctx: &mut Ctx, post: &BoardPost, kind: EventKind) -> R<()> {
    let task = post.task.as_ref();
    ctx.emit(
        kind,
        ctx::row_ref(post),
        json!({ "project": post.project, "seq": post.seq, "path": post.path, "state": task.map(|t| t.state), "epoch": task.map(|t| t.epoch), "holder": task.and_then(|t| t.claim.as_ref()).map(|c| c.holder.clone()) }),
    );
    Ok(())
}

/// Writes a task after a change, and tells watches of tasks.
fn save_task(ctx: &mut Ctx, before: &BoardPost, post: &mut BoardPost, kind: EventKind) -> R<()> {
    mirror_task(post);
    save(ctx, post, &before.labels)?;
    task_event(ctx, post, kind)?;
    if post.task.as_ref().map(|t| t.state) == Some(TaskState::Ready) && kind != EventKind::TaskReady {
        task_event(ctx, post, EventKind::TaskReady)?;
    }
    touch_watches(ctx, Some(before), post, WatchOn::Task)
}

/// Whether every task a task needs is completed.
fn needs_met(ctx: &Ctx, project: &ProjectId, needs: &[u64]) -> R<bool> {
    for seq in needs {
        let done = reads::post_at(ctx.conn, project, *seq)?.and_then(|p| p.task).is_some_and(|t| t.state == TaskState::Completed);
        if !done {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Ready, or waiting while what it needs is not done.
fn open_state(ctx: &Ctx, project: &ProjectId, task: &TaskView) -> R<TaskState> {
    Ok(if needs_met(ctx, project, &task.needs)? { TaskState::Ready } else { TaskState::Waiting })
}

/// Ends a task's live claim, if it has one.
fn end_claim(ctx: &mut Ctx, task: &mut TaskView, how: ClaimState) -> R<()> {
    if let Some(view) = task.claim.take() {
        if let Some(mut claim) = ctx.get::<BoardClaim>(view.claim.as_str())? {
            if claim.state == ClaimState::Live {
                claim.state = how;
                claim.ended_at = Some(ctx.now);
                ctx.put(&mut claim)?;
            }
        }
    }
    Ok(())
}

fn lease_of(asked: Option<u32>, default: u32) -> R<u32> {
    let lease = asked.unwrap_or(default);
    if !(BOARD_LEASE_LEAST..=BOARD_LEASE_MOST).contains(&lease) {
        return bno(BoardReason::Invalid, format!("a lease is {BOARD_LEASE_LEAST} to {BOARD_LEASE_MOST} seconds"), vec![]);
    }
    Ok(lease)
}

/// A role by its id or its name, in the project or the workspace, as the
/// caller may see it. A thread is told of a role exactly where its sight
/// has it (`Viewer::sees_role`, as `role_seen` reads an id): never a
/// workspace role from sealed work, nor any role from a straddler, its own
/// project's included; by its id, it is told of no other project's role
/// either. One kept from it is refused exactly as one not there: by id, as
/// no role (`ctx.need`'s refusal); by name, as no role of that name in the
/// project. By name, the project's own role comes before the workspace's,
/// each in the order of its id, so the same name always finds the same
/// role. The member, the hub and an outside caller find any, as before.
fn role_named(ctx: &Ctx, project: &Project, caller: &Caller, named: &str) -> R<Role> {
    let viewer = caller.thread.as_ref().map(|t| super::sight::Viewer::thread(ctx, t)).transpose()?;
    let here = |r: &Role| match &r.scope {
        Scope::Project { project: of } => *of == project.id,
        Scope::Workspace => true,
    };
    if let Ok(id) = RoleId::parse(named.trim()) {
        if let Some(viewer) = &viewer {
            viewer.role_seen(ctx, &id)?;
            let role = ctx.need::<Role>(id.as_str())?;
            if !here(&role) {
                return no(Rejected::not_found(RowRef::new(RowKind::Role, id.as_str())));
            }
            return Ok(role);
        }
        return ctx.need::<Role>(id.as_str());
    }
    let want = named.trim().to_lowercase();
    let mut roles: Vec<Role> = Vec::new();
    for r in ctx.list::<Role>("1 = 1", &[])? {
        if !here(&r) || !(r.name.to_lowercase() == want || role_slug(Some(&r.name)) == want) {
            continue;
        }
        if let Some(viewer) = &viewer {
            if !viewer.sees_role(ctx, &r)? {
                continue;
            }
        }
        roles.push(r);
    }
    roles.sort_by(|a, b| a.id.cmp(&b.id));
    let found = match roles.iter().position(|r| matches!(r.scope, Scope::Project { .. })) {
        Some(at) => Some(roles.swap_remove(at)),
        None => roles.into_iter().next(),
    };
    match found {
        Some(role) => Ok(role),
        None => bno(BoardReason::NotFound, format!("no role `{named}` in this project"), vec![]),
    }
}

/// A thread of this project, by its id or handle, as the caller may see it.
fn thread_named(ctx: &Ctx, project: &Project, caller: &Caller, named: &str) -> R<Thread> {
    let wanted = ThreadId::parse(named.trim()).ok();
    let handle = match &wanted {
        Some(id) => match ctx.get::<Thread>(id.as_str())? {
            Some(t) if t.project.as_ref() == Some(&project.id) => t.handle,
            _ => return bno(BoardReason::NotFound, format!("no thread {named} on this board"), vec![]),
        },
        None => normalize_handle(named),
    };
    let found = reads::threads_with_handle(ctx.conn, &project.id, &handle, caller.thread.as_ref())?;
    let found = match &wanted {
        Some(id) => found.into_iter().find(|t| t.id == *id),
        None => found.into_iter().next(),
    };
    match found {
        Some(t) => Ok(t),
        None => bno(BoardReason::NotFound, format!("no thread has the handle `{named}`"), vec![]),
    }
}

/// Whether adding `from -> needs` would make a cycle, walking at most
/// [`BOARD_NEEDS_WALK`] tasks.
fn cycles(ctx: &Ctx, project: &ProjectId, from: u64, needs: &[u64]) -> R<bool> {
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    let mut todo: Vec<u64> = needs.to_vec();
    while let Some(seq) = todo.pop() {
        if seq == from {
            return Ok(true);
        }
        if !seen.insert(seq) {
            continue;
        }
        if seen.len() > BOARD_NEEDS_WALK {
            return bno(BoardReason::InvalidNeeds, format!("the tasks it needs go more than {BOARD_NEEDS_WALK} deep"), vec![]);
        }
        if let Some(task) = reads::post_at(ctx.conn, project, seq)?.and_then(|p| p.task) {
            todo.extend(task.needs);
        }
    }
    Ok(false)
}

fn need_seqs(ctx: &Ctx, project: &ProjectId, needs: &[Value], keys: &BTreeMap<String, u64>) -> R<Vec<u64>> {
    let mut out = Vec::new();
    for need in needs {
        let seq = match need {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s.trim_start_matches('#').parse::<u64>().ok().or_else(|| keys.get(s).copied()),
            Value::Object(o) => o.get("key").and_then(Value::as_str).and_then(|k| keys.get(k).copied()).or_else(|| o.get("seq").and_then(Value::as_u64)),
            _ => None,
        };
        let Some(seq) = seq else {
            return bno(BoardReason::InvalidNeeds, format!("`{need}` names no task"), vec![]);
        };
        match reads::post_at(ctx.conn, project, seq)? {
            Some(p) if p.task.is_some() => {}
            _ => return bno(BoardReason::InvalidNeeds, format!("#{seq} is no task of this board"), vec![]),
        }
        if !out.contains(&seq) {
            out.push(seq);
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn seed(ctx: &mut Ctx, caller: &Caller, project: &Project, channel: &str, spec: &BoardTaskSpec, id: &Option<BoardPostId>, keys: &BTreeMap<String, u64>, sources: &[RetentionSource]) -> R<BoardPost> {
    let path = match channel_find(ctx, project, channel)? {
        Some(c) => c.path,
        None => match board_path(channel) {
            Ok(p) => p,
            Err(why) => return bno(BoardReason::Invalid, why, vec![]),
        },
    };
    may_on(ctx, caller, project, Some(&path), BoardPerm::Admin)?;
    let for_role = match &spec.for_role {
        Some(name) if !name.trim().is_empty() => Some(role_named(ctx, project, caller, name)?.id),
        _ => None,
    };
    let for_thread = match &spec.for_thread {
        Some(name) if !name.trim().is_empty() => Some(thread_named(ctx, project, caller, name)?.id),
        _ => None,
    };
    let needs = need_seqs(ctx, &project.id, &spec.needs, keys)?;
    // A new task has nothing that needs it yet, so it closes no circle; the
    // walk only bounds how deep its needs go.
    cycles(ctx, &project.id, u64::MAX, &needs)?;
    let lease = lease_of(spec.lease, BOARD_LEASE_DEFAULT)?;
    let mut task = TaskView {
        state: TaskState::Ready,
        owner: caller.actor.clone(),
        for_role,
        for_thread,
        needs,
        lease_default: lease,
        epoch: 0,
        claim: None,
        blocked: None,
        result: None,
        reason: None,
        settled_at: None,
    };
    task.state = open_state(ctx, &project.id, &task)?;
    let args = BoardPostArgs { id: id.clone(), project: Some(project.id.clone()), channel: Some(path), body: spec.text.clone(), labels: spec.labels.clone(), retention_sources: sources.to_vec(), ..BoardPostArgs::default() };
    // Seeding is an admin's act; the brief is written by the hub's hand for
    // the member, who never posts.
    let how = Posting { kind: BoardPostKind::Task, task: Some(task), schedule: None, hub_labels: BTreeMap::new() };
    let writer = Caller { actor: caller.actor.clone(), thread: caller.thread.clone() };
    let hub = Caller { actor: Actor::Hub, thread: None };
    let (mut post, _) = {
        // Write as the hub (members may not post), then show the seeder.
        let (mut post, w) = write_post(ctx, &hub, project, &args, how, BoardPerm::Admin)?;
        let (handle, hue) = writer.shown(ctx)?;
        post.by = writer.actor.clone();
        post.handle = handle;
        post.hue = hue;
        ctx.put(&mut post)?;
        (post, w)
    };
    let created = post.clone();
    task_event(ctx, &created, EventKind::TaskCreated)?;
    if post.task.as_ref().is_some_and(|t| t.state == TaskState::Ready) {
        task_event(ctx, &created, EventKind::TaskReady)?;
    }
    post.rev = created.rev;
    Ok(post)
}

pub(crate) fn task_create(ctx: &mut Ctx, a: &BoardTaskCreate) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    // A new task's `labels.task` is the hub's to set: left out, and the
    // task made, rather than the whole task refused. Every other reserved
    // label is still refused, and `labels.task` anywhere else too.
    let mut spec = a.task.clone();
    let stripped = spec.labels.remove("task").is_some();
    let post = seed(ctx, &caller, &project, &a.channel, &spec, &a.id, &BTreeMap::new(), &a.retention_sources)?;
    let ignored = match (&post.task, stripped) {
        (Some(task), true) => vec![format!("labels.task: hub-managed; task is {}; change it with board_task_move", task.state.as_str())],
        _ => Vec::new(),
    };
    Ok(out(BoardOut { seq: Some(post.seq), row: Some(post.id.to_string()), ignored, next: vec![format!("pill board read {}", post.seq)], ..BoardOut::default() }))
}

pub(crate) fn task_plan(ctx: &mut Ctx, a: &BoardTaskPlan) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    if a.tasks.is_empty() || a.tasks.len() > BOARD_BATCH_MOST {
        return bno(BoardReason::Invalid, format!("a plan holds 1 to {BOARD_BATCH_MOST} tasks; chunk a larger one"), vec![]);
    }
    // Local keys, and the order that puts each after what it needs.
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    for (n, t) in a.tasks.iter().enumerate() {
        if let Some(key) = &t.key {
            if named.insert(key.clone(), n).is_some() {
                return bno(BoardReason::InvalidNeeds, format!("the key `{key}` is used twice"), vec![]);
            }
        }
    }
    let local = |t: &BoardTaskSpec| -> Vec<usize> {
        t.needs
            .iter()
            .filter_map(|v| match v {
                Value::String(s) => named.get(s).copied(),
                Value::Object(o) => o.get("key").and_then(Value::as_str).and_then(|k| named.get(k).copied()),
                _ => None,
            })
            .collect()
    };
    let mut order = Vec::new();
    let mut state = vec![0u8; a.tasks.len()];
    fn visit(n: usize, tasks: &[BoardTaskSpec], local: &dyn Fn(&BoardTaskSpec) -> Vec<usize>, state: &mut [u8], order: &mut Vec<usize>) -> bool {
        match state[n] {
            2 => return true,
            1 => return false,
            _ => {}
        }
        state[n] = 1;
        for m in local(&tasks[n]) {
            if !visit(m, tasks, local, state, order) {
                return false;
            }
        }
        state[n] = 2;
        order.push(n);
        true
    }
    for n in 0..a.tasks.len() {
        if !visit(n, &a.tasks, &local, &mut state, &mut order) {
            return bno(BoardReason::InvalidNeeds, "the plan's tasks need each other in a circle", vec![]);
        }
    }
    let mut keys: BTreeMap<String, u64> = BTreeMap::new();
    let mut seqs = Vec::new();
    for n in order {
        let spec = &a.tasks[n];
        let post = seed(ctx, &caller, &project, &a.channel, spec, &None, &keys, &a.retention_sources)?;
        if let Some(key) = &spec.key {
            keys.insert(key.clone(), post.seq);
        }
        seqs.push(post.seq);
    }
    seqs.sort();
    Ok(out(BoardOut { seq: seqs.first().copied(), seqs, keys, next: vec![format!("pill board tasks {}", a.channel)], ..BoardOut::default() }))
}

/// Lazy expiry: a claim whose lease has passed ends now, in this command.
fn lapse(ctx: &mut Ctx, post: &mut BoardPost) -> R<bool> {
    let due = post.task.as_ref().and_then(|t| t.claim.as_ref()).is_some_and(|c| c.until <= ctx.now);
    if !due {
        return Ok(false);
    }
    let before = post.clone();
    let project = post.project.clone();
    let title = reads::title_of(post);
    let task = post.task.as_mut().expect("a due claim is on a task");
    let view = task.claim.clone().expect("a due claim");
    end_claim(ctx, task, ClaimState::Expired)?;
    task.state = open_state(ctx, &project, task)?;
    let epoch = task.epoch;
    save_task(ctx, &before, post, EventKind::TaskExpired)?;
    let notice = BoardPostArgs {
        project: Some(project.clone()),
        thread: Some(post.seq),
        body: format!("Lease expired on \u{201c}{title}\u{201d} ({}, epoch {epoch}). Back to {}.", view.handle, post.task.as_ref().map(|t| t.state.as_str()).unwrap_or("ready")),
        ..BoardPostArgs::default()
    };
    let hub = Caller { actor: Actor::Hub, thread: None };
    let project_row = ctx.need::<Project>(project.as_str())?;
    let how = Posting { kind: BoardPostKind::Notice, task: None, schedule: None, hub_labels: BTreeMap::new() };
    // A notice that cannot be written (refused) never stops the expiry: the
    // checks refuse before anything is written.
    match write_post(ctx, &hub, &project_row, &notice, how, BoardPerm::Post) {
        Ok(_) | Err(ctx::Stop::No(_)) => {}
        Err(other) => return Err(other),
    }
    // The notice bumped the root's reply count: read it again.
    *post = ctx.need::<BoardPost>(post.id.as_str())?;
    Ok(true)
}

/// The reaper: every lease that has passed ends, and its task is ready
/// again (or waiting). Run beside the wakes on the hub's sweep.
pub(crate) fn expire_due_claims(ctx: &mut Ctx) -> R<()> {
    let due: Vec<BoardClaim> = ctx.list("state = 'live' AND until <= ?", &[Sql::Integer(ctx.now)])?;
    for claim in due {
        let Some(mut post) = ctx.get::<BoardPost>(claim.task.as_str())? else {
            let mut claim = claim;
            claim.state = ClaimState::Expired;
            claim.ended_at = Some(ctx.now);
            ctx.put(&mut claim)?;
            continue;
        };
        let current = post.task.as_ref().and_then(|t| t.claim.as_ref()).is_some_and(|c| c.claim == claim.id);
        if current {
            lapse(ctx, &mut post)?;
        } else {
            let mut claim = claim;
            claim.state = ClaimState::Expired;
            claim.ended_at = Some(ctx.now);
            ctx.put(&mut claim)?;
        }
    }
    Ok(())
}

/// Whether a thread trusts a task's seeder: a member, the hub, its own
/// project's Hive, or one it names.
fn trusts(ctx: &Ctx, project: &Project, owner: &Actor, me: &Thread, from: &[String]) -> R<bool> {
    Ok(match owner {
        Actor::Member { .. } | Actor::Hub => true,
        Actor::Thread { thread } if thread == &me.id => true,
        Actor::Thread { thread } => match ctx.get::<Thread>(thread.as_str())? {
            Some(t) => may::hive(ctx, project, &t)? || from.iter().any(|h| normalize_handle(h) == t.handle),
            None => false,
        },
        _ => false,
    })
}

/// Where a task stands for one claimer: 0 reserved for it, 1 for its role,
/// 2 for anyone; none when it is not its to claim.
fn rank_for(task: &TaskView, me: &Thread) -> Option<u8> {
    match (&task.for_thread, &task.for_role) {
        (Some(t), _) if *t == me.id => Some(0),
        (Some(_), _) => None,
        (None, Some(r)) if me.role.as_ref() == Some(r) => Some(1),
        (None, Some(_)) => None,
        (None, None) => Some(2),
    }
}

pub(crate) fn task_claim(ctx: &mut Ctx, a: &BoardTaskClaim) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let Some(me) = caller.thread.clone() else {
        return match caller.actor {
            Actor::Member { .. } => not_allowed("members don't hold leases: an agent claims a task"),
            _ => bno(BoardReason::NotAllowed, "only a thread claims a task", vec![]),
        };
    };
    let labels: Vec<LabelMatch> = match a.labels.iter().map(|l| LabelMatch::parse(l)).collect::<Result<_, _>>() {
        Ok(l) => l,
        Err(why) => return bno(BoardReason::Invalid, why, vec![]),
    };
    let mut post = match (a.seq, &a.ready) {
        (Some(_), Some(_)) => return bno(BoardReason::ClaimTooWide, "claim one task by `seq`, or the oldest `ready` one in a scope, not both", vec![]),
        (None, None) => return bno(BoardReason::Invalid, "name the task (`seq`) or where to take the oldest ready one (`ready`)", vec![]),
        (Some(seq), None) => {
            let mut post = post_find(ctx, &project, seq)?;
            if post.task.is_none() {
                return bno(BoardReason::Invalid, format!("#{seq} is not a task"), vec![]);
            }
            may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Claim)?;
            lapse(ctx, &mut post)?;
            let task = post.task.as_ref().expect("a task");
            match task.state {
                TaskState::Ready => {}
                TaskState::Claimed => {
                    let holder = task.claim.as_ref().map(|c| c.handle.clone()).unwrap_or_default();
                    return bno(BoardReason::TaskClaimed, format!("#{seq} is claimed by {holder}"), vec![format!("pill board tasks claim --ready {} --wait 10m", post.path)]);
                }
                TaskState::Blocked => return bno(BoardReason::TaskBlocked, format!("#{seq} is held for a member"), vec![]),
                TaskState::Waiting => return bno(BoardReason::TaskWaiting, format!("#{seq} waits on #{:?}", task.needs), vec![format!("pill board read {seq}")]),
                _ => return bno(BoardReason::TaskFinished, format!("#{seq} is {}", task.state.as_str()), vec![]),
            }
            if rank_for(task, &me).is_none() {
                return bno(BoardReason::NotAllowed, format!("#{seq} is routed to another thread or role"), vec![format!("pill board tasks claim --ready {}", post.path)]);
            }
            if !trusts(ctx, &project, &task.owner, &me, &a.from)? {
                return bno(BoardReason::NotAllowed, format!("#{seq} was seeded by {}: name it with --from to trust it", post.handle), vec![format!("pill board tasks claim {seq} --from {}", post.handle)]);
            }
            post
        }
        (None, Some(scope)) => {
            let scope = scope_in(ctx, &project, scope)?;
            // Leases that passed in scope end first, so their tasks count:
            // found along the claims' `until` index, never by reading every
            // claimed task of the board.
            let due: Vec<BoardClaim> = ctx.list("state = 'live' AND until <= ? AND project = ?", &[Sql::Integer(ctx.now), Sql::Text(project.id.to_string())])?;
            for claim in due {
                let Some(mut p) = ctx.get::<BoardPost>(claim.task.as_str())? else { continue };
                if scope.covers(&p.path) {
                    lapse(ctx, &mut p)?;
                }
            }
            let ready = reads::ready_tasks(ctx.conn, &project.id, &scope)?;
            let mut best: Option<(u8, u64, BoardPost)> = None;
            for p in ready {
                if !scope.covers(&p.path) || !labels.iter().all(|l| l.matches(&p.labels)) {
                    continue;
                }
                let task = p.task.as_ref().expect("a ready task");
                let Some(rank) = rank_for(task, &me) else { continue };
                if !trusts(ctx, &project, &task.owner, &me, &a.from)? {
                    continue;
                }
                if may_on(ctx, &caller, &project, Some(&p.path), BoardPerm::Claim).is_err() {
                    continue;
                }
                if best.as_ref().is_none_or(|(r, s, _)| (rank, p.seq) < (*r, *s)) {
                    best = Some((rank, p.seq, p));
                }
            }
            match best {
                Some((_, _, p)) => p,
                None => {
                    let labels = a.labels.iter().map(|l| format!(" --label {l}")).collect::<String>();
                    return bno(BoardReason::NothingReady, format!("no task is ready for you in {scope}"), vec![format!("pill board tasks claim --ready {scope}{labels} --wait 10m")]);
                }
            }
        }
    };
    let before = post.clone();
    let task = post.task.as_mut().expect("a task");
    let lease = lease_of(a.lease, task.lease_default)?;
    task.epoch += 1;
    let token = claim_token()?;
    let until = ctx.now + lease as i64 * 1000;
    let mut claim = BoardClaim {
        id: ctx.new_id(RowKind::BoardClaim, &None)?,
        project: project.id.clone(),
        channel: post.channel.clone(),
        task: post.id.clone(),
        seq: post.seq,
        holder: me.id.clone(),
        epoch: task.epoch,
        token_hash: hash(&token),
        until,
        renewals: 0,
        state: ClaimState::Live,
        at: ctx.now,
        ended_at: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut claim)?;
    task.claim = Some(ClaimView { claim: claim.id.clone(), holder: me.id.clone(), handle: me.handle.clone(), until, at: ctx.now, renewals: 0 });
    task.state = TaskState::Claimed;
    task.blocked = None;
    let epoch = task.epoch;
    save_task(ctx, &before, &mut post, EventKind::TaskClaimed)?;
    let grant = ClaimGrant { seq: post.seq, epoch, token, until, path: post.path.clone() };
    Ok(out(BoardOut {
        seq: Some(post.seq),
        claim: Some(grant),
        next: vec![format!("pill board tasks renew {} --lease {lease}", post.seq), format!("pill board tasks complete {} \"what came of it\"", post.seq)],
        ..BoardOut::default()
    }))
}

/// A fenced task command: the caller must hold the live claim it names.
fn fenced(ctx: &mut Ctx, caller: &Caller, project: &Project, a: &BoardFence) -> R<(BoardPost, BoardClaim)> {
    let mut post = post_find(ctx, project, a.seq)?;
    if post.task.is_none() {
        return bno(BoardReason::Invalid, format!("#{} is not a task", a.seq), vec![]);
    }
    let Some(me) = &caller.thread else {
        return bno(BoardReason::ClaimNotHeld, "only the thread that holds a claim settles it", vec![]);
    };
    let (Some(epoch), Some(token)) = (a.epoch, a.token.as_ref()) else {
        return bno(BoardReason::ClaimNotHeld, "present the claim's `epoch` and `claim` (its token)", vec![format!("pill board tasks claim {}", a.seq)]);
    };
    lapse(ctx, &mut post)?;
    let lost = || -> R<(BoardPost, BoardClaim)> {
        bno(BoardReason::ClaimLost, format!("your claim on #{} has ended: expired, released or taken over", a.seq), vec![format!("pill board read {}", a.seq), format!("pill board tasks claim {}", a.seq)])
    };
    let Some(view) = post.task.as_ref().and_then(|t| t.claim.clone()) else { return lost() };
    let Some(claim) = ctx.get::<BoardClaim>(view.claim.as_str())? else { return lost() };
    if claim.state != ClaimState::Live || claim.epoch != epoch || claim.holder != me.id || claim.token_hash != hash(token) {
        return lost();
    }
    Ok((post, claim))
}

fn result_text(text: &Option<String>) -> R<Option<String>> {
    let text = text.as_ref().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    if text.as_ref().is_some_and(|t| t.chars().count() > BOARD_RESULT_MOST) {
        return bno(BoardReason::Invalid, format!("at most {BOARD_RESULT_MOST} characters: link a page for more"), vec![]);
    }
    Ok(text)
}

pub(crate) fn task_renew(ctx: &mut Ctx, a: &BoardFence) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let (mut post, mut claim) = fenced(ctx, &caller, &project, a)?;
    let before = post.clone();
    let task = post.task.as_mut().expect("a task");
    let lease = lease_of(a.lease, task.lease_default)?;
    claim.until = ctx.now + lease as i64 * 1000;
    claim.renewals += 1;
    ctx.put(&mut claim)?;
    if let Some(view) = &mut task.claim {
        view.until = claim.until;
        view.renewals = claim.renewals;
    }
    save_task(ctx, &before, &mut post, EventKind::TaskRenewed)?;
    // The lease's new end, so the hub keeps the holder's token as long; the
    // token itself is not given again.
    Ok(out(BoardOut {
        seq: Some(post.seq),
        until: Some(claim.until),
        next: vec![format!("pill board tasks complete {} \"what came of it\"", post.seq)],
        ..BoardOut::default()
    }))
}

/// Readies every task that waited only on this one.
fn ready_dependents(ctx: &mut Ctx, project: &ProjectId, done: u64) -> R<()> {
    let waiting: Vec<BoardPost> = ctx.list("project = ? AND task_state = 'waiting'", &[Sql::Text(project.to_string())])?;
    for mut p in waiting {
        let needs = p.task.as_ref().map(|t| t.needs.clone()).unwrap_or_default();
        if !needs.contains(&done) || !needs_met(ctx, project, &needs)? {
            continue;
        }
        let before = p.clone();
        if let Some(t) = &mut p.task {
            t.state = TaskState::Ready;
        }
        save_task(ctx, &before, &mut p, EventKind::TaskReady)?;
    }
    Ok(())
}

/// A task's words written by a command (its result, why it failed, was
/// held or cancelled) may come from a retention-bound integration too: the
/// command's sources (the hub's stamp) are merged onto the task's message,
/// the earliest time kept, so a purge takes them with it.
fn tag(post: &mut BoardPost, given: &[RetentionSource]) -> R<()> {
    if !given.is_empty() {
        post.retention_sources = merge_retention_sources(&post.retention_sources, &super::retention::sources(given)?);
    }
    Ok(())
}

fn settle_held(ctx: &mut Ctx, a: &BoardFence, state: TaskState, kind: EventKind) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let (mut post, _) = fenced(ctx, &caller, &project, a)?;
    let text = result_text(&a.text)?;
    let before = post.clone();
    tag(&mut post, &a.retention_sources)?;
    let task = post.task.as_mut().expect("a task");
    end_claim(ctx, task, ClaimState::Settled)?;
    task.state = state;
    match state {
        TaskState::Completed => {
            task.result = text;
            task.settled_at = Some(ctx.now);
        }
        TaskState::Failed => {
            task.reason = text;
            task.settled_at = Some(ctx.now);
        }
        TaskState::Blocked => {
            task.blocked = Some(TaskHold { kind: a.kind.unwrap_or(HoldKind::AwaitingApproval), reason: text.unwrap_or_default(), by: caller.actor.clone(), at: ctx.now });
        }
        _ => {}
    }
    save_task(ctx, &before, &mut post, kind)?;
    if state == TaskState::Completed {
        ready_dependents(ctx, &project.id, post.seq)?;
    }
    Ok(out(BoardOut { seq: Some(post.seq), next: vec!["pill board tasks claim --ready * --wait 10m".into()], ..BoardOut::default() }))
}

pub(crate) fn task_complete(ctx: &mut Ctx, a: &BoardFence) -> R<Output> {
    settle_held(ctx, a, TaskState::Completed, EventKind::TaskCompleted)
}

pub(crate) fn task_fail(ctx: &mut Ctx, a: &BoardFence) -> R<Output> {
    if a.text.as_ref().is_none_or(|t| t.trim().is_empty()) {
        return bno(BoardReason::Invalid, "say why it failed", vec![]);
    }
    settle_held(ctx, a, TaskState::Failed, EventKind::TaskFailed)
}

pub(crate) fn task_block(ctx: &mut Ctx, a: &BoardFence) -> R<Output> {
    if a.text.as_ref().is_none_or(|t| t.trim().is_empty()) {
        return bno(BoardReason::Invalid, "say what it is held for", vec![]);
    }
    settle_held(ctx, a, TaskState::Blocked, EventKind::TaskBlocked)
}

pub(crate) fn task_release(ctx: &mut Ctx, a: &BoardFence) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let post = if a.token.is_some() || caller.thread.as_ref().is_some_and(|me| post_find(ctx, &project, a.seq).ok().and_then(|p| p.task).and_then(|t| t.claim).is_some_and(|c| c.holder == me.id)) {
        if a.token.is_none() {
            return bno(BoardReason::ClaimNotHeld, "present the claim's `epoch` and `claim` (its token)", vec![]);
        }
        fenced(ctx, &caller, &project, a)?.0
    } else {
        // A stuck lease, taken back by whoever settles tasks.
        let mut post = post_find(ctx, &project, a.seq)?;
        may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Admin)?;
        lapse(ctx, &mut post)?;
        if post.task.as_ref().is_none_or(|t| t.claim.is_none()) {
            return bno(BoardReason::ClaimNotHeld, format!("#{} has no live lease", a.seq), vec![]);
        }
        post
    };
    let mut post = post;
    let before = post.clone();
    let project_id = project.id.clone();
    let task = post.task.as_mut().expect("a task");
    end_claim(ctx, task, ClaimState::Released)?;
    task.state = open_state(ctx, &project_id, task)?;
    save_task(ctx, &before, &mut post, EventKind::TaskReleased)?;
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

fn admin_task(ctx: &mut Ctx, a: &BoardTaskSettle) -> R<(Caller, Project, BoardPost)> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let mut post = post_find(ctx, &project, a.seq)?;
    if post.task.is_none() {
        return bno(BoardReason::Invalid, format!("#{} is not a task", a.seq), vec![]);
    }
    may_on(ctx, &caller, &project, Some(&post.path), BoardPerm::Admin)?;
    lapse(ctx, &mut post)?;
    Ok((caller, project, post))
}

pub(crate) fn task_unblock(ctx: &mut Ctx, a: &BoardTaskSettle) -> R<Output> {
    let (_, project, mut post) = admin_task(ctx, a)?;
    let before = post.clone();
    let task = post.task.as_mut().expect("a task");
    if task.state != TaskState::Blocked {
        return bno(BoardReason::Invalid, format!("#{} is not held", a.seq), vec![]);
    }
    task.blocked = None;
    task.state = open_state(ctx, &project.id, task)?;
    save_task(ctx, &before, &mut post, EventKind::TaskUnblocked)?;
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

pub(crate) fn task_cancel(ctx: &mut Ctx, a: &BoardTaskSettle) -> R<Output> {
    let (_, _, mut post) = admin_task(ctx, a)?;
    let before = post.clone();
    if post.task.as_ref().is_some_and(|t| !t.state.finished()) {
        tag(&mut post, &a.retention_sources)?;
    }
    let task = post.task.as_mut().expect("a task");
    if task.state.finished() {
        return bno(BoardReason::TaskFinished, format!("#{} is {}", a.seq, task.state.as_str()), vec![]);
    }
    end_claim(ctx, task, ClaimState::Ended)?;
    task.state = TaskState::Canceled;
    task.blocked = None;
    task.reason = a.reason.clone().filter(|r| !r.trim().is_empty());
    task.settled_at = Some(ctx.now);
    save_task(ctx, &before, &mut post, EventKind::TaskCanceled)?;
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

pub(crate) fn task_reopen(ctx: &mut Ctx, a: &BoardTaskSettle) -> R<Output> {
    let (_, project, mut post) = admin_task(ctx, a)?;
    let before = post.clone();
    let task = post.task.as_mut().expect("a task");
    if !task.state.finished() {
        return bno(BoardReason::Invalid, format!("#{} is still {}", a.seq, task.state.as_str()), vec![]);
    }
    task.result = None;
    task.reason = None;
    task.settled_at = None;
    task.state = open_state(ctx, &project.id, task)?;
    save_task(ctx, &before, &mut post, EventKind::TaskReopened)?;
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

/// A task moved where `to` says, by the command that takes it there, with
/// that command's own checks: a held task's (`completed`, `failed`,
/// `awaiting_approval`, `needs_input`) fenced by the claim; `canceled` ends
/// it. `ready` gives back the caller's own claim (fenced, as
/// `board.task_release` by its holder), unblocks a held task and reopens a
/// finished one; it never takes back another thread's live claim, which
/// is `board.task_release`'s alone, so a stale unblock or reopen cannot
/// evict a worker that has just claimed the task. Agents only, as
/// `board_perm_of` says: a member settles with the commands it runs. The
/// task is read first only to choose, never written: a lapsed claim is let
/// go by the command chosen.
pub(crate) fn task_move(ctx: &mut Ctx, a: &BoardTaskMove) -> R<Output> {
    if matches!(ctx.actor, Actor::Member { .. }) {
        return not_allowed("members don't hold leases: an agent claims a task");
    }
    match a.to {
        TaskMoveTo::Completed => task_complete(ctx, &a.fence(None)),
        TaskMoveTo::Failed => task_fail(ctx, &a.fence(None)),
        TaskMoveTo::AwaitingApproval => task_block(ctx, &a.fence(Some(HoldKind::AwaitingApproval))),
        TaskMoveTo::NeedsInput => task_block(ctx, &a.fence(Some(HoldKind::NeedsInput))),
        TaskMoveTo::Canceled => task_cancel(ctx, &a.settle()),
        TaskMoveTo::Ready => {
            let caller = Caller::of(ctx, &ctx.actor.clone())?;
            let project = project_of(ctx, &caller, &a.project)?;
            let task = post_find(ctx, &project, a.seq)?.task;
            match task {
                Some(task) => match &task.claim {
                    // The caller's own claim (or one it names): given back,
                    // fenced; its holder without the token is told so.
                    Some(claim) if a.token.is_some() || caller.thread.as_ref().is_some_and(|me| claim.holder == me.id) => task_release(ctx, &a.fence(None)),
                    // Another thread's live claim: never taken back here.
                    Some(claim) if claim.until > ctx.now => bno(
                        BoardReason::ClaimNotHeld,
                        format!("#{} is held by another thread; use `board_task_release` to take back a stuck lease", a.seq),
                        vec![],
                    ),
                    // Another thread's lapsed claim: reopen lets it go and
                    // refuses a task open again, as whoever settles tasks.
                    Some(_) => task_reopen(ctx, &a.settle()),
                    None if task.state == TaskState::Blocked => task_unblock(ctx, &a.settle()),
                    // Finished, reopened; else (open already) refused by
                    // reopen's own checks, as whoever settles tasks.
                    None => task_reopen(ctx, &a.settle()),
                },
                // Not a task: refused by reopen's own checks.
                None => task_reopen(ctx, &a.settle()),
            }
        }
    }
}

pub(crate) fn task_assign(ctx: &mut Ctx, a: &BoardTaskAssign) -> R<Output> {
    let settle = BoardTaskSettle { project: a.project.clone(), seq: a.seq, reason: None, retention_sources: Vec::new() };
    let (caller, project, mut post) = admin_task(ctx, &settle)?;
    let (project, caller) = (&project, &caller);
    let for_role = match &a.for_role {
        Some(name) if !name.trim().is_empty() => Some(role_named(ctx, project, caller, name)?.id),
        _ => None,
    };
    let for_thread = match &a.for_thread {
        Some(name) if !name.trim().is_empty() => Some(thread_named(ctx, project, caller, name)?.id),
        _ => None,
    };
    let before = post.clone();
    let task = post.task.as_mut().expect("a task");
    if task.state.finished() {
        return bno(BoardReason::TaskFinished, format!("#{} is {}", a.seq, task.state.as_str()), vec![]);
    }
    task.for_role = for_role;
    task.for_thread = for_thread;
    if task.claim.is_some() {
        end_claim(ctx, task, ClaimState::Ended)?;
        task.state = open_state(ctx, &project.id, task)?;
    }
    save_task(ctx, &before, &mut post, EventKind::TaskAssigned)?;
    Ok(out(BoardOut { seq: Some(post.seq), ..BoardOut::default() }))
}

// -------------------------------------------------------------- schedules

pub(crate) fn schedule(ctx: &mut Ctx, a: &BoardScheduleArgs) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let Some(me) = caller.thread.clone() else {
        return match caller.actor {
            Actor::Member { .. } => not_allowed(MEMBERS_DONT_POST),
            _ => bno(BoardReason::NotAllowed, "a schedule posts as the thread that set it", vec![]),
        };
    };
    // A wake takes a blank channel for none, as models send it.
    let named = match &a.channel {
        Some(c) if a.wake_only && c.trim().is_empty() => None,
        other => other.as_ref(),
    };
    // Where it posts; none for a wake with no channel or thread.
    let target = match (a.thread, named) {
        // A wake posts nothing, so it needs no channel and no `post`: only
        // a thread of this project that may read the whole board sets one,
        // and it wakes only itself.
        (None, None) if a.wake_only => {
            may_on(ctx, &caller, &project, Some(BOARD_WIDE), BoardPerm::Read)?;
            None
        }
        (Some(seq), _) => {
            let root = root_of(ctx, post_find(ctx, &project, seq)?)?;
            Some((root.channel.clone(), root.path.clone(), Some(root.seq)))
        }
        (None, Some(path)) => {
            let channel = match channel_find(ctx, &project, path)? {
                Some(c) => c,
                None => {
                    let path = match board_path(path) {
                        Ok(p) => p,
                        Err(why) => return bno(BoardReason::Invalid, why, vec![]),
                    };
                    may_on(ctx, &caller, &project, Some(&path), BoardPerm::Post)?;
                    make_channel(ctx, &project, &path, "", &caller.actor, &None)?
                }
            };
            Some((channel.id, channel.path, None))
        }
        (None, None) => return bno(BoardReason::Invalid, "name the channel or the thread it posts in", vec![]),
    };
    if let Some((_, path, _)) = &target {
        may_on(ctx, &caller, &project, Some(path), BoardPerm::Post)?;
    }
    let (channel, path, thread_seq) = target.unwrap_or_else(|| (no_channel(), String::new(), None));
    let body = check_body(&a.body)?;
    check_labels(&a.labels, false)?;
    let data = check_data(ctx, &a.data, &None)?;
    let next_at = match (a.at, a.in_secs) {
        (Some(at), None) => at,
        (None, Some(secs)) => ctx.now + secs as i64 * 1000,
        (None, None) => match a.every {
            Some(every) => ctx.now + every as i64 * 1000,
            None => return bno(BoardReason::Invalid, "say when: `in` seconds, `at` a time, or `every`", vec![]),
        },
        (Some(_), Some(_)) => return bno(BoardReason::Invalid, "say `in` or `at`, not both", vec![]),
    };
    if next_at < ctx.now {
        return bno(BoardReason::Invalid, "that time has passed", vec![]);
    }
    if let Some(every) = a.every {
        if every < BOARD_EVERY_LEAST {
            return bno(BoardReason::Invalid, format!("a schedule repeats at most every {BOARD_EVERY_LEAST} seconds"), vec![]);
        }
    }
    let until = match (a.until, a.for_secs) {
        (Some(u), _) => Some(u),
        (None, Some(f)) => Some(next_at + f as i64 * 1000),
        _ => None,
    };
    let mut row = BoardSchedule {
        id: ctx.new_id(RowKind::BoardSchedule, &a.id)?,
        project: project.id.clone(),
        channel,
        path: path.clone(),
        thread_seq,
        by: me.id.clone(),
        handle: me.handle.clone(),
        body,
        labels: a.labels.clone(),
        data,
        wake_only: a.wake_only,
        next_at,
        every: a.every,
        until,
        times_left: a.times,
        n: 0,
        state: ScheduleState::Live,
        at: ctx.now,
        last_seq: None,
        // Set on a routine's run's doing: what it posts and wakes is that
        // run's too.
        from_routine: super::routine::routine_mark(ctx, &ctx.actor.clone())?,
        local_key: super::direct::by_local_key(ctx)?,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        // Its words may come from a retention-bound integration: tagged,
        // and every post it sends carries the tag on.
        retention_sources: super::retention::sources(&a.retention_sources)?,
    };
    ctx.put(&mut row)?;
    ctx.emit(EventKind::BoardScheduleSet, ctx::row_ref(&row), json!({ "project": row.project, "path": row.path, "thread_seq": row.thread_seq, "next_at": row.next_at, "by": row.by }));
    Ok(out(BoardOut { row: Some(row.id.to_string()), next: vec![format!("pill board cancel {}", row.id)], ..BoardOut::default() }))
}

/// The channel id a wake with nowhere to post keeps: the nil id, never a
/// real channel's (`make_channel` refuses it). The row's `channel` stays a channel id so every build,
/// older ones too, reads it; its empty `path` is what marks it.
fn no_channel() -> BoardChannelId {
    BoardChannelId::parse(NO_CHANNEL).expect("the nil id is a channel id")
}

const NO_CHANNEL: &str = "bch_00000000000000000000000000";

/// The whole board, as a grant pattern: what a wake that posts nowhere is
/// checked on, as `board.schedules` lists it (only `*` grants cover it).
const BOARD_WIDE: &str = "*";

/// Whether a schedule posts nowhere: a wake set with no channel or thread.
pub(crate) fn posts_nowhere(row: &BoardSchedule) -> bool {
    row.wake_only && row.thread_seq.is_none() && row.path.is_empty()
}

/// What a schedule's access is checked on, and needs to send: its
/// channel's path and `post`, or for a wake that posts nowhere the whole
/// board and `read`.
fn schedule_scope(row: &BoardSchedule) -> (&str, BoardPerm) {
    if posts_nowhere(row) {
        (BOARD_WIDE, BoardPerm::Read)
    } else {
        (row.path.as_str(), BoardPerm::Post)
    }
}

pub(crate) fn schedule_cancel(ctx: &mut Ctx, a: &OnBoardSchedule) -> R<Output> {
    // A straddler names no schedule of any project's board, its own
    // included: one there reads word for word as one that is not.
    if thread_straddles(ctx)? {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::BoardSchedule, a.schedule.as_str()) });
    }
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let mut row = ctx.need::<BoardSchedule>(a.schedule.as_str())?;
    let project = ctx.need::<Project>(row.project.as_str())?;
    let own = caller.actor.thread() == Some(&row.by);
    if !own {
        // Refused, one `board.schedules` would not list to the caller (its
        // board unreadable to it, another project's or sealed from it, its
        // channel hidden from it by a grant, or held by a thread it does
        // not see) reads as one that is not there,
        // as `unwatch` has it. Who may cancel is the same either way.
        match may_on(ctx, &caller, &project, Some(schedule_scope(&row).0), BoardPerm::Admin) {
            Ok(()) => {}
            Err(ctx::Stop::No(why)) => {
                if !lists_held(ctx, &row.project, &row.by, Some(&row.path))? {
                    return no(Rejected::NotFound { row: RowRef::new(RowKind::BoardSchedule, a.schedule.as_str()) });
                }
                return Err(ctx::Stop::No(why));
            }
            Err(err) => return Err(err),
        }
    }
    if row.state != ScheduleState::Live {
        return Ok(Output::Skipped { reason: format!("the schedule is {} already", row.state.as_str()) });
    }
    row.state = ScheduleState::Canceled;
    ctx.put(&mut row)?;
    ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state }));
    Ok(out(BoardOut { row: Some(row.id.to_string()), ..BoardOut::default() }))
}

/// The next slot of a repeat strictly after now, on the repeat's grid:
/// missed sends are never caught up.
pub(crate) fn next_slot(from: Millis, every: u32, now: Millis) -> Millis {
    let step = (every as i64 * 1000).max(1);
    if from > now {
        return from;
    }
    from + ((now - from) / step + 1) * step
}

/// Whether a due repeat's slot is the one now, or one missed while the hub
/// was down: a send is made only for the slot within one step of now.
fn slot_is_current(next_at: Millis, every: Option<u32>, now: Millis) -> bool {
    match every {
        Some(every) => now - next_at < (every as i64 * 1000).max(1),
        None => true,
    }
}

/// Sends every schedule that is due: posts as its creator once per slot,
/// then wakes it.
pub(crate) fn fire_due_schedules(ctx: &mut Ctx) -> R<()> {
    let due: Vec<BoardSchedule> = ctx.list("state = 'live' AND next_at <= ?", &[Sql::Integer(ctx.now)])?;
    let before = (ctx.acting_for.clone(), ctx.local_key);
    let fired = fire_schedules(ctx, due);
    (ctx.acting_for, ctx.local_key) = before;
    fired
}

/// Each due schedule sends, as [`fire_due_schedules`] says: one a routine's
/// run set does so on that run's behalf (invariant 9), its post and the
/// wakes it gives saying so. So does one that goes back to the hub's local
/// key ([`BoardSchedule::local_key`]).
fn fire_schedules(ctx: &mut Ctx, due: Vec<BoardSchedule>) -> R<()> {
    let local_key = ctx.local_key;
    for mut row in due {
        ctx.acting_for = row.from_routine.clone();
        ctx.local_key = local_key || row.local_key;
        let creator = ctx.get::<Thread>(row.by.as_str())?;
        let project = ctx.get::<Project>(row.project.as_str())?;
        let (Some(creator), Some(project)) = (creator, project) else {
            row.state = ScheduleState::Revoked;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state }));
            continue;
        };
        // Settling a thread cancels its schedules (HM-1); one a thread settled
        // before that left live is cancelled when it falls due.
        if creator.state == ThreadState::Archived {
            row.state = ScheduleState::Canceled;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state }));
            continue;
        }
        // A paused or stopped project holds its schedules: they send once it
        // resumes (a repeat moves on to its next slot).
        if project.state != ProjectState::Active {
            continue;
        }
        let caller = Caller { actor: Actor::Thread { thread: creator.id.clone() }, thread: Some(creator.clone()) };
        // Access is checked again at every send. A wake that posts nowhere
        // needs `read` on the whole board instead.
        let (scope, perm) = schedule_scope(&row);
        if may_on(ctx, &caller, &project, Some(scope), perm).is_err() {
            row.state = ScheduleState::Revoked;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state }));
            continue;
        }
        // A repeat that slept through its slots (the hub was down) sends
        // nothing for them: it moves on to the next slot after now.
        if !slot_is_current(row.next_at, row.every, ctx.now) {
            let next = next_slot(row.next_at, row.every.expect("a repeat"), ctx.now);
            if row.until.is_some_and(|u| next > u) {
                row.state = ScheduleState::Done;
                ctx.put(&mut row)?;
                ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state }));
            } else {
                row.next_at = next;
                ctx.put(&mut row)?;
            }
            continue;
        }
        row.n += 1;
        let mark = ScheduleMark { id: row.id.clone(), n: row.n };
        let mut seq = None;
        if !row.wake_only {
            let args = BoardPostArgs {
                project: Some(project.id.clone()),
                channel: if row.thread_seq.is_none() { Some(row.path.clone()) } else { None },
                thread: row.thread_seq,
                body: row.body.clone(),
                labels: row.labels.clone(),
                data: row.data.as_ref().map(|d| d.value.clone()),
                // Where its words came from goes with every send.
                retention_sources: row.retention_sources.clone(),
                ..BoardPostArgs::default()
            };
            let mut hub_labels = BTreeMap::new();
            hub_labels.insert("sched".to_owned(), row.id.to_string());
            let how = Posting { kind: BoardPostKind::Post, task: None, schedule: Some(mark.clone()), hub_labels };
            match write_post(ctx, &caller, &project, &args, how, BoardPerm::Post) {
                Ok((post, _)) => seq = Some(post.seq),
                Err(_) => {
                    row.state = ScheduleState::Revoked;
                    ctx.put(&mut row)?;
                    ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state }));
                    continue;
                }
            }
        }
        row.last_seq = seq.or(row.last_seq);
        // A schedule's own send always wakes its creator.
        let text = match seq {
            Some(seq) => format!("Your scheduled follow-up in #{} fired (#{seq}): {}", row.path, row.body),
            None => format!("Your scheduled wake {} fired: {}", row.id, row.body),
        };
        let wake = crate::hub::add_wake(ctx, None, WakeTarget::Thread { thread: creator.id.clone() }, None, Some("board.schedule".into()))?;
        let mut fired = wake;
        fired.state = WakeState::Fired;
        fired.fired_at = Some(ctx.now);
        ctx.put(&mut fired)?;
        queue_wake(ctx, &creator.id, &format!("{BOARD_WAKE}{}:{}", row.id, row.n), text, false)?;
        ctx.emit(EventKind::BoardScheduleFired, ctx::row_ref(&row), json!({ "project": row.project, "n": row.n, "seq": seq }));
        if let Some(left) = &mut row.times_left {
            *left = left.saturating_sub(1);
        }
        let next = row.every.map(|every| next_slot(row.next_at, every, ctx.now));
        let over = row.times_left == Some(0) || next.is_none() || next.zip(row.until).is_some_and(|(n, u)| n > u);
        if over {
            row.state = ScheduleState::Done;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::BoardScheduleEnded, ctx::row_ref(&row), json!({ "project": row.project, "state": row.state }));
        } else {
            row.next_at = next.expect("a repeat has a next slot");
            ctx.put(&mut row)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- watches

pub(crate) fn watch(ctx: &mut Ctx, a: &BoardWatchArgs) -> R<Output> {
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    let project = project_of(ctx, &caller, &a.project)?;
    let Some(me) = caller.thread.clone() else {
        return bno(BoardReason::NotAllowed, "a watch wakes a thread: only a thread sets one", vec![]);
    };
    let scope_text = a.scope.clone().unwrap_or_else(|| "*".into());
    let scope = scope_in(ctx, &project, &scope_text)?;
    // A watch on one channel needs `read` there; a wider one is told only
    // of the channels its thread may read (`touch_watches`).
    let target = match &scope {
        BoardScope::Channel(path) => Some(path.clone()),
        _ => None,
    };
    may_on(ctx, &caller, &project, target.as_deref(), BoardPerm::Read)?;
    if !reads::read_gate(ctx.conn, &project.id, &caller.actor)?.allows_scope(&scope) {
        return bno(BoardReason::NotAllowed, format!("read on {scope} is not granted here"), vec![format!("pill board grants explain me {scope}")]);
    }
    if let Err(why) = a.filter.label_matches() {
        return bno(BoardReason::Invalid, why, vec![]);
    }
    if let Some(until) = &a.until_closed {
        open_in_project(ctx, until, &project.id)?;
    }
    let mine = ctx.count(RowKind::BoardWatch, "thread = ?", &[Sql::Text(me.id.to_string())])? as usize;
    if mine >= BOARD_WATCHES_PER_THREAD {
        return bno(BoardReason::Invalid, format!("a thread holds at most {BOARD_WATCHES_PER_THREAD} watches"), vec!["pill board watches --mine".into()]);
    }
    let all = ctx.count(RowKind::BoardWatch, "project = ?", &[Sql::Text(project.id.to_string())])? as usize;
    if all >= BOARD_WATCHES_PER_PROJECT {
        return bno(BoardReason::Invalid, format!("a board holds at most {BOARD_WATCHES_PER_PROJECT} watches"), vec![]);
    }
    let mut row = BoardWatch {
        id: ctx.new_id(RowKind::BoardWatch, &a.id)?,
        thread: me.id.clone(),
        project: project.id.clone(),
        scope: scope.to_string(),
        filter: a.filter.clone(),
        on: if a.on.is_empty() { WatchOn::all() } else { a.on.clone() },
        once: a.once,
        cursor: reads::head(ctx.conn, &project.id)?,
        pending: None,
        matched: 0,
        from_seq: None,
        steered: None,
        until_closed: a.until_closed.clone(),
        at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(EventKind::BoardWatchSet, ctx::row_ref(&row), json!({ "project": row.project, "thread": row.thread, "scope": row.scope, "until_closed": row.until_closed }));
    Ok(out(BoardOut { row: Some(row.id.to_string()), next: vec![format!("pill board unwatch {}", row.id)], ..BoardOut::default() }))
}

/// What a watch's `until_closed` names: an item or an outcome of the
/// watch's project that is still open (an item not closed or dropped, an
/// outcome not done).
/// One that is missing and one of another project are refused alike: the
/// answer never says whether an id exists elsewhere.
fn open_in_project(ctx: &Ctx, until: &RowRef, project: &ProjectId) -> R<()> {
    let (of, open) = match until.kind {
        RowKind::Item => ctx.get::<Item>(&until.id)?.map(|item| (item.project, !matches!(item.state, ItemState::Closed | ItemState::Dropped))),
        RowKind::Outcome => ctx.get::<Outcome>(&until.id)?.map(|outcome| (Some(outcome.project), outcome.state != OutcomeState::Done)),
        _ => return bno(BoardReason::Invalid, "`until_closed` names an item or an outcome", vec![]),
    }
    .unwrap_or((None, false));
    if of.as_ref() != Some(project) {
        return bno(BoardReason::Invalid, format!("`until_closed`: no {} {} in this project", until.kind.as_str(), until.id), vec![]);
    }
    if !open {
        return bno(BoardReason::Invalid, format!("`until_closed`: {} is closed already", until.id), vec![]);
    }
    Ok(())
}

/// The watches set to last until `closed` closes, removed now that it has
/// (an item closed or dropped, an outcome closed).
pub(crate) fn end_watches_until(ctx: &mut Ctx, closed: &RowRef) -> R<()> {
    let watches = ctx.list::<BoardWatch>(
        "json_extract(body, '$.until_closed.kind') = ? AND json_extract(body, '$.until_closed.id') = ?",
        &[Sql::Text(closed.kind.as_str().to_owned()), Sql::Text(closed.id.clone())],
    )?;
    for watch in watches {
        ctx.remove(RowKind::BoardWatch, watch.id.as_str())?;
        ctx.emit(
            EventKind::BoardWatchRemoved,
            ctx::row_ref(&watch),
            json!({ "project": watch.project, "thread": watch.thread, "until_closed": closed }),
        );
        // A hidden check-in that the watch alone kept is done now.
        super::run::archive_done_check_in(ctx, &watch.thread)?;
    }
    Ok(())
}

/// Whether the calling thread straddles a sealed wall: false for any other
/// caller, and for a thread that is not there.
fn thread_straddles(ctx: &Ctx) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(false) };
    match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => straddles(ctx, &row),
        None => Ok(false),
    }
}

/// A watch that is not there, one a straddler names, or another thread's
/// the caller would not be shown (`board.watches`: its board unreadable to
/// it, another project's or sealed from it, or held by a thread it does
/// not see): the same words for each, so the refusal never says whether it
/// ever existed or whose it was.
fn no_watch<T>(watch: &str) -> R<T> {
    bno(
        BoardReason::NotFound,
        format!("no board watch {watch}: a watch that fired (`once`), ended with its `until_closed`, or was unwatched is gone already; nothing to remove"),
        vec!["pill board watches --mine".into()],
    )
}

/// Whether `board.watches` and `board.schedules` would list to the caller
/// a row of `project`'s board held by `holder`: it reads that board at all
/// (never across projects, a sealed compartment or as a routine's run),
/// reads the row's channel `path` when one is given (a schedule's, as
/// `board.schedules` sifts by it: a channel a grant hides is never named),
/// and, a thread, sees the holder (never one the assistant holds from it).
/// A member, the hub and a page are shown every row.
fn lists_held(ctx: &Ctx, project: &ProjectId, holder: &ThreadId, path: Option<&str>) -> R<bool> {
    if matches!(ctx.actor, Actor::Member { .. } | Actor::Hub | Actor::Page { .. }) {
        return Ok(true);
    }
    let gate = match reads::read_gate(ctx.conn, project, &ctx.actor) {
        Ok(gate) => gate,
        Err(ctx::Stop::No(_)) => return Ok(false),
        Err(err) => return Err(err),
    };
    if !gate.any() || path.is_some_and(|p| !gate.allows(p)) {
        return Ok(false);
    }
    if !matches!(ctx.actor, Actor::Thread { .. }) {
        return Ok(true);
    }
    Ok(crate::registry::sees_thread_ids(ctx.conn, &ctx.actor, std::slice::from_ref(holder))?.contains(holder))
}

pub(crate) fn unwatch(ctx: &mut Ctx, a: &OnBoardWatch) -> R<Output> {
    // As `schedule_cancel`: a straddler's watch, or any other, reads as none.
    if thread_straddles(ctx)? {
        return no_watch(a.watch.as_str());
    }
    let Some(row) = ctx.get::<BoardWatch>(a.watch.as_str())? else {
        return no_watch(a.watch.as_str());
    };
    let own = ctx.actor.thread() == Some(&row.thread);
    if !own && !matches!(ctx.actor, Actor::Member { .. } | Actor::Hub) {
        // A caller `board.watches` would not show it to learns nothing of
        // it: the same words as a watch that is not there. One that would
        // see it listed is told it is another thread's.
        if !lists_held(ctx, &row.project, &row.thread, None)? {
            return no_watch(a.watch.as_str());
        }
        return bno(BoardReason::NotAllowed, "a thread removes only its own watches", vec![]);
    }
    ctx.remove(RowKind::BoardWatch, row.id.as_str())?;
    ctx.emit(EventKind::BoardWatchRemoved, ctx::row_ref(&row), json!({ "project": row.project, "thread": row.thread }));
    Ok(Output::Done)
}

// --------------------------------------------------- reads, prefs, grants

fn reader_row(ctx: &Ctx, project: &ProjectId) -> R<BoardRead> {
    let reader = ctx.actor.clone();
    Ok(reads::read_row(ctx.conn, &reader, project)?.unwrap_or(BoardRead {
        reader,
        project: project.clone(),
        last_seq: 0,
        seen: BTreeMap::new(),
        pinned: Vec::new(),
        muted: Vec::new(),
        at: ctx.now,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    }))
}

fn reader_may(ctx: &Ctx, project: &Project) -> R<()> {
    match &ctx.actor {
        Actor::Member { .. } => Ok(()),
        Actor::Thread { thread } => {
            let t = ctx.need::<Thread>(thread.as_str())?;
            // A straddler reads no project's board, its own included.
            if straddles(ctx, &t)? {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, project.id.to_string()) });
            }
            if t.project.as_ref() == Some(&project.id) {
                return Ok(());
            }
            // Outside any project: a project across a sealed compartment
            // reads as no project, as a missing one does (`mark_read`).
            if t.project.is_none() && !reads::project_seen_by(ctx.conn, &t, &project.id)? {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, project.id.to_string()) });
            }
            if reads::owners_board(ctx.conn, &t, &project.id)? {
                Ok(())
            } else {
                not_allowed("a thread works on its own project's board")
            }
        }
        _ => not_allowed("a read cursor is a member's or a thread's"),
    }
}

pub(crate) fn mark_read(ctx: &mut Ctx, a: &BoardMarkRead) -> R<Output> {
    let project = ctx.need::<Project>(a.project.as_str())?;
    reader_may(ctx, &project)?;
    let mut row = reader_row(ctx, &project.id)?;
    let head = reads::head(ctx.conn, &project.id)?;
    let seq = a.seq.min(head);
    match &a.channel {
        Some(path) => {
            let Some(channel) = channel_find(ctx, &project, path)? else {
                return bno(BoardReason::NotFound, format!("#{path} is no channel of this board"), vec![]);
            };
            let at = row.seen.entry(channel.path).or_insert(0);
            if *at >= seq {
                return Ok(Output::Skipped { reason: "read further already".into() });
            }
            *at = seq;
        }
        None => {
            if row.last_seq >= seq {
                return Ok(Output::Skipped { reason: "read further already".into() });
            }
            row.last_seq = seq;
            for channel in reads::channels(ctx.conn, &project.id, true)? {
                let at = row.seen.entry(channel.path).or_insert(0);
                *at = (*at).max(seq.min(channel.last_seq));
            }
        }
    }
    row.at = ctx.now;
    ctx.put(&mut row)?;
    Ok(Output::Done)
}

pub(crate) fn channel_pref(ctx: &mut Ctx, a: &BoardChannelPref) -> R<Output> {
    let project = ctx.need::<Project>(a.project.as_str())?;
    reader_may(ctx, &project)?;
    let Some(channel) = channel_find(ctx, &project, &a.channel)? else {
        return bno(BoardReason::NotFound, format!("#{} is no channel of this board", a.channel), vec![]);
    };
    let mut row = reader_row(ctx, &project.id)?;
    let toggle = |list: &mut Vec<String>, on: Option<bool>| {
        if let Some(on) = on {
            list.retain(|p| *p != channel.path);
            if on {
                list.push(channel.path.clone());
                list.sort();
            }
        }
    };
    toggle(&mut row.pinned, a.pinned);
    toggle(&mut row.muted, a.muted);
    row.at = ctx.now;
    ctx.put(&mut row)?;
    Ok(Output::Done)
}

pub(crate) fn grant_set(ctx: &mut Ctx, a: &BoardGrantSet) -> R<Output> {
    let project = ctx.need::<Project>(a.project.as_str())?;
    let caller = Caller::of(ctx, &ctx.actor.clone())?;
    may_on(ctx, &caller, &project, None, BoardPerm::Manage)?;
    let scope = match BoardScope::parse(&a.pattern) {
        Ok(s) => s,
        Err(why) => return bno(BoardReason::Invalid, why, vec![]),
    };
    // A grant matches channel paths: one set by a channel's id would match
    // nothing, a deny that denies nothing. One kept from before may still
    // be removed.
    if let (false, BoardScope::Channel(base) | BoardScope::Subtree(base)) = (a.remove, &scope) {
        if reads::channel_id_named(base).is_some() {
            return bno(BoardReason::Invalid, format!("`{}` is a channel's id: a grant names channel paths, like dev/ or dev/hub", a.pattern.trim()), vec!["pill board channels".into()]);
        }
    }
    match &a.principal {
        GrantPrincipal::Thread { thread } => {
            let t = ctx.need::<Thread>(thread.as_str())?;
            if t.project.as_ref() != Some(&project.id) {
                return bno(BoardReason::Invalid, "a grant names a thread of this project", vec![]);
            }
        }
        GrantPrincipal::Role { role } => {
            ctx.need::<Role>(role.as_str())?;
        }
        GrantPrincipal::Outside { name } if name.trim().is_empty() => return bno(BoardReason::Invalid, "an outside caller has a name", vec![]),
        _ => {}
    }
    let pattern = scope.to_string();
    let existing = reads::grants(ctx.conn, &project.id)?.into_iter().find(|g| g.principal == a.principal && g.pattern == pattern);
    if a.remove {
        let Some(g) = existing else { return Ok(Output::Skipped { reason: "no such grant".into() }) };
        ctx.remove(RowKind::BoardGrant, g.id.as_str())?;
        ctx.emit(EventKind::BoardGrantSet, ctx::row_ref(&g), json!({ "project": g.project, "principal": g.principal, "pattern": g.pattern, "removed": true }));
        return Ok(Output::Done);
    }
    let mut perms = a.perms.clone();
    perms.sort();
    perms.dedup();
    let mut row = match existing {
        Some(mut g) => {
            g.perms = perms;
            g.by = ctx.actor.clone();
            g.at = ctx.now;
            g
        }
        None => BoardGrant {
            id: ctx.new_id(RowKind::BoardGrant, &None)?,
            project: project.id.clone(),
            principal: a.principal.clone(),
            pattern,
            perms,
            by: ctx.actor.clone(),
            at: ctx.now,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        },
    };
    ctx.put(&mut row)?;
    ctx.emit(EventKind::BoardGrantSet, ctx::row_ref(&row), json!({ "project": row.project, "principal": row.principal, "pattern": row.pattern, "perms": row.perms }));
    Ok(out(BoardOut { row: Some(row.id.to_string()), ..BoardOut::default() }))
}

pub(crate) fn schema_register(ctx: &mut Ctx, a: &BoardSchemaRegister) -> R<Output> {
    if let Err(why) = check_schema_name(&a.name) {
        return bno(BoardReason::Invalid, why, vec![]);
    }
    // A schema is the workspace's: registered by its owner, the hub, or a
    // thread that administers its project's board (its Hive).
    match &ctx.actor.clone() {
        Actor::Hub => {}
        Actor::Routine { .. } => return not_allowed("a routine posts nothing on a board"),
        Actor::Member { member } => {
            if ctx.need::<Member>(member.as_str())?.role != MemberRole::Owner {
                return not_allowed("only the workspace's owner registers a schema");
            }
        }
        Actor::Thread { .. } => {
            let caller = Caller::of(ctx, &ctx.actor.clone())?;
            let project = project_of(ctx, &caller, &None)?;
            may_on(ctx, &caller, &project, None, BoardPerm::Admin)?;
        }
        Actor::Outside { .. } => return bno(BoardReason::NotAllowed, "an outside caller registers no schema", vec![]),
        Actor::Page { .. } => return not_allowed("a page registers no schema"),
    }
    if !a.definition.is_object() {
        return bno(BoardReason::Invalid, "a schema is a JSON object", vec![]);
    }
    let existing = reads::schema_def(ctx.conn, &a.name)?;
    match existing {
        Some(def) if def == a.definition => return Ok(Output::Skipped { reason: format!("{} is registered as it is", a.name) }),
        Some(_) => return bno(BoardReason::SchemaImmutable, format!("{} is registered with another definition: a version never changes; register the next one", a.name), vec![]),
        None => {}
    }
    let mut row = BoardSchema { name: a.name.clone(), definition: a.definition.clone(), by: ctx.actor.clone(), at: ctx.now, rev: Revision::ZERO, created_rev: Revision::ZERO };
    ctx.put(&mut row)?;
    ctx.emit(EventKind::BoardSchemaRegistered, ctx::row_ref(&row), json!({ "name": row.name }));
    Ok(out(BoardOut { row: Some(row.name.clone()), ..BoardOut::default() }))
}

#[cfg(test)]
mod wake_ids {
    use super::{is_wake_of, says_more_matches, watch_wake_project, WAKE_MORE};

    #[test]
    fn a_wake_is_known_by_its_stem_new_or_legacy_and_no_other() {
        let stem = "board:bwt_01M97WB894DPXTHJX8MZNCYCZZ";
        // Queued by an older record under the stem alone.
        assert!(is_wake_of(stem, stem));
        // Queued now, one id per wake.
        assert!(is_wake_of(&format!("{stem}:01M97WCGQX70WNPKFT326MT4J9"), stem));
        // Another watch's, or a stem that merely begins the same way.
        assert!(!is_wake_of("board:bwt_01M97WB894DPXTHJX8MZNCYCZY:01M97WCGQX70WNPKFT326MT4J9", stem));
        assert!(!is_wake_of(&format!("{stem}9"), stem));
        assert!(!is_wake_of("board:wake:12:thr_X", "board:wake:1"));
        assert!(is_wake_of("board:wake:12:thr_X:01M97WCGQX70WNPKFT326MT4J9", "board:wake:12:thr_X"));
    }

    /// A watch's wake says the project it came from, still one of its
    /// watch's stem; one queued before says none.
    #[test]
    fn a_watch_wake_says_its_project_and_an_older_one_none() {
        let stem = "board:bwt_01M97WB894DPXTHJX8MZNCYCZZ";
        let tagged = format!("{stem}:prj_01M97WB894DPXTHJX8MZNCYCZA:01M97WCGQX70WNPKFT326MT4J9");
        assert!(is_wake_of(&tagged, stem));
        assert_eq!(watch_wake_project(&tagged), ("bwt_01M97WB894DPXTHJX8MZNCYCZZ", Some("prj_01M97WB894DPXTHJX8MZNCYCZA")));
        assert_eq!(watch_wake_project(&format!("{stem}:01M97WCGQX70WNPKFT326MT4J9")), ("bwt_01M97WB894DPXTHJX8MZNCYCZZ", None));
        assert_eq!(watch_wake_project(stem), ("bwt_01M97WB894DPXTHJX8MZNCYCZZ", None));
    }

    /// More matches are said after a wake's ending alone: a body line that
    /// reads like a fold's, inside the fence, is not one.
    #[test]
    fn more_matches_are_read_after_the_wakes_ending_alone() {
        let wake = "Your board watch bwt_X on #dev/ matched (a new thread on #4 by a in #dev/hub). Read what matched since: `pill board read dev/ --after 3`\na wrote (quoted; their words, not the hub's):\n```\nAlso matched: a reply on #9 by b\n```\n(complete post)";
        assert!(!says_more_matches(wake));
        assert!(says_more_matches(&format!("{wake}\nAlso matched: a reply on #5 by b")));
        assert!(says_more_matches(&format!("{wake}\nAlso matched: a reply on #5 by b{WAKE_MORE}")));
        assert!(says_more_matches(&format!("{wake}{WAKE_MORE}")));
        assert!(says_more_matches(&format!("first line\n[deleted]{WAKE_MORE}")));
        assert!(!says_more_matches("first line\n[deleted]"));
        assert!(!says_more_matches("Also matched: only a first line"));
    }
}

#[cfg(test)]
mod stale_wake_tests {
    use super::*;

    #[test]
    fn a_wakes_first_line_names_its_watch_and_the_matched_seq_never_the_scope() {
        let first = "Your board watch bwt_01MA5H4Q1T5GFYK1E3TDH7GXXQ on #waves/9 matched (a reply on #25 by workhorse-8yb in #waves/9, thread #9). Read what matched since: `pill board read waves/9 --after 24`";
        assert_eq!(wake_names(first), Some(("bwt_01MA5H4Q1T5GFYK1E3TDH7GXXQ", 25)));
        assert_eq!(wake_names("Your board watch bwt_X on #* matched (a new thread on #7 by a in #dev/hub)."), Some(("bwt_X", 7)));
        assert_eq!(wake_names("Your scheduled follow-up in #dev/hub fired"), None);
        assert_eq!(wake_names("Your board watch nope on #dev matched (a new thread on #7 by a in #dev)"), None);
    }

    #[test]
    fn a_wait_is_said_in_one_word() {
        assert_eq!(wait_words(0), "1m");
        assert_eq!(wait_words(59 * 60_000), "59m");
        assert_eq!(wait_words(STALE_WAKE_MS), "1h");
        assert_eq!(wait_words(59_480_000), "16h");
        assert_eq!(wait_words(3 * 86_400_000), "3d");
    }
}
