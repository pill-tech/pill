//! Items, the things they are about, and holds.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use super::sight::{self, actor_sees_item, item_wall, ItemPlace, Sight, Viewer};
use super::{created, named, rank_at_end};
use crate::check_in_ops::BATCH_START;
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, R};
use crate::file::Candidate;
use crate::{derive, hub, may};

fn owed(item: &Item) -> R<()> {
    if !item.state.owed() {
        return conflict(format!("the item is {}", item.state.as_str()));
    }
    Ok(())
}

fn item_rank(ctx: &Ctx, item: &Item) -> R<Rank> {
    match (&item.outcome, &item.project, &item.thread) {
        (Some(outcome), _, _) => rank_at_end(
            ctx,
            RowKind::Item,
            "outcome = ?",
            &[Sql::Text(outcome.to_string())],
        ),
        // Owed by a thread and under no outcome: among that thread's own.
        (None, _, Some(thread)) => rank_at_end(
            ctx,
            RowKind::Item,
            "thread = ?",
            &[Sql::Text(thread.to_string())],
        ),
        // Unfiled in its project.
        (None, Some(project), None) => rank_at_end(
            ctx,
            RowKind::Item,
            "project = ? AND outcome IS NULL AND thread IS NULL",
            &[Sql::Text(project.to_string())],
        ),
        (None, None, None) => Ok(Rank::first()),
    }
}

/// One result or tag token, trimmed and lowercased: `a-z`, `0-9`, `_` and
/// `-`, plus `.` between two of `a-z`/`0-9` (`v6.2`, `boat.dev`), 1 to
/// [`RESULT_TOKEN_MOST`] characters. Anything else is refused.
pub(crate) fn result_token(what: &str, token: &str) -> R<String> {
    let token = token.trim().to_lowercase();
    if token.is_empty() || token.chars().count() > RESULT_TOKEN_MOST {
        return invalid(format!("{what} `{token}` is not 1 to {RESULT_TOKEN_MOST} characters"));
    }
    let alnum = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let bytes = token.as_bytes();
    let fine = token.char_indices().all(|(i, c)| match c {
        'a'..='z' | '0'..='9' | '_' | '-' => true,
        // ASCII on both sides, so `i` is a byte index either way.
        '.' => i > 0 && alnum(bytes.get(i - 1)) && alnum(bytes.get(i + 1)),
        _ => false,
    });
    if !fine {
        return invalid(format!(
            "{what} `{token}` holds a character other than a-z, 0-9, `_`, `-` and `.` between two of a-z or 0-9"
        ));
    }
    Ok(token)
}

/// Result or tag tokens ([`result_token`]), each once, in the order given:
/// at most [`RESULT_TOKENS_MOST`].
pub(crate) fn result_tokens(what: &str, tokens: &[String]) -> R<Vec<String>> {
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    for token in tokens {
        let token = result_token(what, token)?;
        if !out.contains(&token) {
            out.push(token);
        }
    }
    if out.len() > RESULT_TOKENS_MOST {
        return invalid(format!("at most {RESULT_TOKENS_MOST} of {what}s"));
    }
    Ok(out)
}

/// A wait's condition with each token checked ([`result_tokens`]): none
/// for one that asks nothing.
pub(crate) fn wait_condition(when: Option<&WaitCondition>) -> R<Option<WaitCondition>> {
    let Some(when) = when else { return Ok(None) };
    let checked = WaitCondition {
        result_in: result_tokens("a result", &when.result_in)?,
        result_not_in: result_tokens("a result", &when.result_not_in)?,
        has_tags: result_tokens("a tag", &when.has_tags)?,
        lacks_tags: result_tokens("a tag", &when.lacks_tags)?,
    };
    Ok((!checked.is_empty()).then_some(checked))
}

/// Checks a wait as it is written and turns it into a row's wait.
/// Whose word a task's next worker is started on ([`Item::placed_by`]): the
/// calling thread's or the member's from now; the hub's own, and a
/// routine's, is left as it was.
pub(crate) fn item_placed_by_caller(ctx: &Ctx, item: &mut Item) {
    if matches!(ctx.actor, Actor::Member { .. } | Actor::Thread { .. }) {
        item.placed_by = Some(ctx.actor.clone());
    }
}

/// A wait on a place `item`, filed already, needs, held to what a thread may
/// name for one (`remote::check_task_place`), as its worker is started there.
/// Whether it is such a wait.
pub(crate) fn needed_place_ok(ctx: &Ctx, item: &Item, on: &WaitOn) -> R<bool> {
    let WaitOn::Needs { of: Needs::Place { place } } = on else { return Ok(false) };
    super::remote::check_task_place(ctx, item, super::targets::role_of_holder(&item.holder), place, item.target.as_ref())?;
    Ok(true)
}

pub(crate) fn new_wait(
    ctx: &Ctx,
    item: Option<&ItemId>,
    project: Option<&ProjectId>,
    wait: &NewWait,
) -> R<Wait> {
    // A condition, or a rule for a skip, is about an item's close: only a
    // wait on an item takes one.
    if !matches!(wait.on, WaitOn::Item { .. }) && (wait.when.is_some() || !wait.on_skip.is_default()) {
        return invalid("only a wait on an item takes `when` or `on_skip`");
    }
    let when = wait_condition(wait.when.as_ref())?;
    match &wait.on {
        // What it needs: open while that is down.
        WaitOn::Needs { of } => {
            return super::wait::needs_wait(ctx, of, "", project, wait.stuck_after);
        }
        WaitOn::Item { item: on } => {
            let other: Item = ctx.need(on.as_str())?;
            if !other.state.owed() {
                return conflict(format!(
                    "{on} is {}; there is nothing to wait for",
                    other.state.as_str()
                ));
            }
            if let Some(item) = item {
                // Over the waits the caller sees: a ring closed only
                // through work kept from it is not its to learn of.
                let sight = Sight::of(ctx, &ctx.actor)?;
                if derive::would_ring_seen(ctx, &sight, item, on)? {
                    return conflict(format!("{on} already waits on this item"));
                }
            }
        }
        WaitOn::Hold { hold } => {
            let hold: Hold = ctx.need(hold.as_str())?;
            if hold.state != HoldState::Active {
                return conflict("the hold has been released");
            }
        }
        WaitOn::Capacity { of } => capacity_exists(ctx, of)?,
        WaitOn::Event { pattern } => named(pattern, "the event's name")?,
        WaitOn::Time { .. } => {}
    }
    Ok(Wait {
        on: wait.on.clone(),
        why: String::new(),
        since: Some(ctx.now),
        stuck_after: wait.stuck_after,
        last_looked: None,
        failed_looks: 0,
        resolved: None,
        when,
        on_skip: wait.on_skip,
    })
}

pub(crate) fn capacity_exists(ctx: &Ctx, of: &Capacity) -> R<()> {
    match of {
        Capacity::Place { place } => ctx.need::<Place>(place.as_str()).map(|_| ()),
        Capacity::Role { role } => ctx.need::<Role>(role.as_str()).map(|_| ()),
        Capacity::Model { model } => ctx.need::<Model>(model).map(|_| ()),
        Capacity::Resource { resource } => ctx.need::<Resource>(resource.as_str()).map(|_| ()),
        Capacity::Account { account } => ctx.need::<Account>(account).map(|_| ()),
        Capacity::Reach { .. } => invalid(
            "only the record waits on a reach; wait on a place or an account by its name",
        ),
        Capacity::Sandbox { .. } => invalid("only the record waits for a cloud sandbox to have room"),
    }
}

fn gates_known(project: Option<&Project>, gates: &[String]) -> R<()> {
    for gate in gates {
        let known = match project {
            Some(project) => project.settings.gates.iter().any(|g| &g.name == gate),
            None => BUILT_IN_GATES.contains(&gate.as_str()),
        };
        if !known {
            return invalid(match project {
                Some(_) => format!("`{gate}` is not one of the project's gates"),
                None => format!(
                    "this item has no project, so its gates are among the built-in ones ({}), not `{gate}`: to use a project's gate, leave out `thread` and pass that `project`, or pass an `outcome` of it",
                    built_in_gates()
                ),
            });
        }
    }
    Ok(())
}

/// The gates known outside every project, as a refusal lists them.
pub(crate) fn built_in_gates() -> String {
    BUILT_IN_GATES.map(|gate| format!("`{gate}`")).join(", ")
}

/// A thing the caller reaches: one there, on a wall the caller's sight
/// takes in. One across a wall reads as one that is not there.
pub(crate) fn thing_reached(ctx: &Ctx, id: &ThingId) -> R<Option<Thing>> {
    let Some(thing) = ctx.get::<Thing>(id.as_str())? else {
        return Ok(None);
    };
    Ok(Sight::of(ctx, &ctx.actor)?.reaches_wall(&thing.on_wall()).then_some(thing))
}

/// The refusal for a thing that is not there, or not reached: the same,
/// byte for byte, so nothing tells the two apart.
fn no_thing<T>(id: &ThingId) -> R<T> {
    no(Rejected::not_found(RowRef::new(RowKind::Thing, id.as_str())))
}

/// [`thing_reached`], or refused as a thing that is not there. Every input
/// naming a thing by its id goes through it.
pub(crate) fn need_thing_reached(ctx: &Ctx, id: &ThingId) -> R<Thing> {
    match thing_reached(ctx, id)? {
        Some(thing) => Ok(thing),
        None => no_thing(id),
    }
}

/// A thing a proof about `item` names: one the caller reaches, on the
/// item's own wall, else refused as a thing that is not there.
fn need_thing_on_items_wall(ctx: &Ctx, item: &Item, id: &ThingId) -> R<Thing> {
    let row = need_thing_reached(ctx, id)?;
    if row.on_wall() != item_wall(ctx, item)? {
        return no_thing(id);
    }
    Ok(row)
}

/// A thing as `sight` reaches it: one on another wall reads as none.
pub(crate) fn thing_seen_by(ctx: &Ctx, sight: &Sight, id: &ThingId) -> R<Option<Thing>> {
    Ok(ctx.get::<Thing>(id.as_str())?.filter(|thing| sight.reaches_wall(&thing.on_wall())))
}

/// The row for `key` on `wall`, the lowest id when (by a race of old
/// builds) there are two. Rows on other walls are never found.
pub(crate) fn find_thing(ctx: &Ctx, key: &str, wall: &Wall) -> R<Option<Thing>> {
    Ok(ctx
        .list::<Thing>("key = ?", &[Sql::Text(key.to_owned())])?
        .into_iter()
        .filter(|thing| thing.on_wall() == *wall)
        .min_by(|a, b| a.id.cmp(&b.id)))
}

fn link(ctx: &mut Ctx, item: &ItemId, thing: &ThingId, relation: &str) -> R<bool> {
    let key = item_thing_key(item, thing);
    if ctx.exists(RowKind::ItemThing, &key)? {
        return Ok(false);
    }
    let mut row = ItemThing {
        item: item.clone(),
        thing: thing.clone(),
        relation: relation.to_owned(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.touch::<Thing>(thing.as_str())?;
    ctx.emit(
        EventKind::ThingLinked,
        ctx::row_ref(&row),
        json!({ "item": item, "thing": thing, "relation": relation }),
    );
    Ok(true)
}

/// The rules a decision about an item in `project` may rest on, oldest
/// first: the ways of working a member said that hold for every role
/// there. A standing approval is for the judge and decides nothing here,
/// and a way a thread wrote down on its own is not the member's to decide
/// with, as for the judge.
fn rules_in_scope(ctx: &Ctx, project: Option<&ProjectId>) -> R<Vec<Rule>> {
    let mut rules: Vec<Rule> = ctx
        .list::<Rule>("state = 'active'", &[])?
        .into_iter()
        .filter(|rule| matches!(rule.kind, RuleKind::Way) && rule.role.is_none() && rule.origin.thread.is_none())
        .filter(|rule| match &rule.scope {
            Scope::Workspace => true,
            Scope::Project { project: of } => Some(of) == project,
        })
        .collect();
    rules.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(rules)
}

/// Whether the caller is held from making kept work in `project` while it
/// is paused or stopped: an item under a kept outcome (or one under it)
/// keeps the thread that claims it running through the pause or stop
/// (`derive::kept_thread`), and the hub dispatches it, so which new work is
/// kept is the Hive's to say then, as `thread.link` and `thread.create`
/// with `outcomes` hold it. A thread of the project that is not its writing
/// Hive (`run::project_worker`: a Hive whose role only reads is a worker)
/// and a thread of another project are held; the member, the hub, a
/// routine and a thread outside projects (Home, the owner's assistant) are
/// not. Claiming an item that is already kept stays open to a worker.
fn held_from_keeping(ctx: &Ctx, project: &Project) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(false) };
    let Some(me) = ctx.get::<Thread>(thread.as_str())? else { return Ok(false) };
    match &me.project {
        None => Ok(false),
        Some(own) if *own != project.id => Ok(true),
        Some(_) => super::run::project_worker(ctx),
    }
}

/// What `item.file` does:
///
/// 1. Normalize the things it names and look each up.
/// 2. For each open item on the same thing: merge, queue or yield. The
///    caller's decider chooses, rules first; what nothing covers is recorded
///    as undecided on both items, for Hive.
/// 3. Place it under the outcome given, or unfiled in the project.
/// 4. Set its wakes from `closes_on` and `waits_on`.
///
/// Files an item. A contact's message in a project is Hive's to answer:
/// Hive is told in a hidden check-in (HM-1), never a discussion.
pub(crate) fn file(ctx: &mut Ctx, a: &ItemFile) -> R<Output> {
    if let Some(outcome) = &a.outcome {
        hub::works_on(ctx, outcome, "filing under it")?;
    }
    let (out, again) = file_item_inner(ctx, a, true)?;
    // A thread's blind retry is the filing it repeats: Hive and the plan
    // heard of that one already.
    if again {
        return Ok(out);
    }
    if let Output::Filed { item, how, .. } = &out {
        let row: Item = ctx.need(item.as_str())?;
        match how {
            // A report joined open work: Hive hears of it.
            FiledAs::Merged => {
                hub::tell_hive_of_item(ctx, &row, &format!("A report joined: {}", row.title))?
            }
            FiledAs::New | FiledAs::Queued => hub::plan_changed(ctx, &row, "added", None)?,
            FiledAs::Yielded => {}
        }
        // Filed claimed: its claimer is told what lifted its gates.
        if let Some(claim) = row.claim.as_ref().filter(|_| a.claim.is_some() && matches!(how, FiledAs::New | FiledAs::Queued)) {
            tell_claimer(ctx, &row, &claim.thread)?;
        }
    }
    // A contact's message is Hive's to answer, but only one its project's
    // work sees is named to it ([`hub::seen_by_project_work`]: never one
    // the assistant's conversation owes, or a straddler's), and a filing
    // dropped against open work is not news.
    if let (Some(SourceOf::Message { channel, .. }), Output::Filed { item, how, .. }) = (&a.source, &out)
    {
        let row: Item = ctx.need(item.as_str())?;
        if let Some(project) = row.project.clone() {
            if *how != FiledAs::Yielded && hub::seen_by_project_work(ctx, &project, &row, &mut None)? {
                crate::hub::tell_hive(ctx, &project, ctx::row_ref(&row), &format!("A message on {channel}"))?;
            }
        }
    }
    Ok(out)
}

/// How long after a thread files an item the very same one filed again by it
/// is taken for a retry of the first ([`filed_again`]), as `ask.raise` and
/// board posts take theirs.
const THREAD_RETRY_DEDUP_WINDOW_MS: Millis = 120_000;

/// The open items [`filed_again`] weighs, by where the new one is: under its
/// outcome; owed by its thread, under none; or unfiled in its project. Each
/// bound to that place, the title, and the oldest and newest filing time.
/// Read through `outcome, state`, `thread` and `project, state`, and told
/// apart by title and time before any row is parsed. The `+` keeps `outcome
/// IS NULL` and `thread` from choosing the index: on `outcome, state` it
/// would read every project's unfiled open items.
const FILED_UNDER_OUTCOME: &str = "outcome = ? AND state = 'open' AND json_extract(body, '$.title') = ? AND json_extract(body, '$.sources[0].at') >= ? AND json_extract(body, '$.sources[0].at') <= ?";
const FILED_FOR_THREAD: &str = "thread = ? AND +outcome IS NULL AND +state = 'open' AND json_extract(body, '$.title') = ? AND json_extract(body, '$.sources[0].at') >= ? AND json_extract(body, '$.sources[0].at') <= ?";
const FILED_IN_PROJECT: &str = "project = ? AND +outcome IS NULL AND +thread IS NULL AND state = 'open' AND json_extract(body, '$.title') = ? AND json_extract(body, '$.sources[0].at') >= ? AND json_extract(body, '$.sources[0].at') <= ?";

/// The open item `item`, about to be filed as `a` asks, repeats: one the
/// calling thread filed in every way the same within
/// [`THREAD_RETRY_DEDUP_WINDOW_MS`], and nobody has worked through or sent
/// back since. A blind retry after its call timed out while the record kept
/// it. One the hub has started a worker on meanwhile is still that item, so
/// a retry never starts a second.
///
/// Only a thread's own report (never the member's, a routine's or the
/// hub's, nor one it passes on from elsewhere), with no id chosen and
/// naming no things: a filing about a thing is weighed against the open
/// work on it instead (`FileDecider`).
///
/// `claimant`: the thread `a` claims it for, checked. Its claim must still
/// be on the kept item: one let go of since is not what this files. The
/// `lease` it asks for is never compared: a retry that asks for another is
/// still that item, its claim's lease as it stands, never extended or cut
/// (`item.renew` extends it).
///
/// Whom it is held for, whether the hub is to start it and the routine
/// whose run files it are compared as it was filed, not as it stands
/// ([`as_filed`]).
fn filed_again(ctx: &Ctx, a: &ItemFile, item: &Item, claimant: Option<&ThreadId>) -> R<Option<ItemId>> {
    let Actor::Thread { thread: caller } = &ctx.actor else { return Ok(None) };
    let [source] = item.sources.as_slice() else { return Ok(None) };
    if a.id.is_some() || !a.things.is_empty() || source.from != (SourceOf::Thread { thread: caller.clone() }) {
        return Ok(None);
    }
    let (cond, at) = match (&item.outcome, &item.thread, &item.project) {
        (Some(outcome), _, _) => (FILED_UNDER_OUTCOME, outcome.to_string()),
        (None, Some(thread), _) => (FILED_FOR_THREAD, thread.to_string()),
        (None, None, Some(project)) => (FILED_IN_PROJECT, project.to_string()),
        (None, None, None) => return Ok(None),
    };
    let since = ctx.now.saturating_sub(THREAD_RETRY_DEDUP_WINDOW_MS);
    let mut open = ctx.list::<Item>(cond, &[Sql::Text(at), Sql::Text(item.title.clone()), Sql::Integer(since), Sql::Integer(ctx.now)])?;
    let filed_at = |kept: &Item| kept.sources.first().map(|s| s.at);
    // The newest first, the same way each time.
    open.sort_by(|x, y| (filed_at(y), y.id.as_str()).cmp(&(filed_at(x), x.id.as_str())));

    // As a claim in the same step leaves it.
    let holder = if claimant.is_some() { for_agents(&item.holder) } else { item.holder.clone() };
    let same_waits = |kept: &[Wait], new: &[Wait]| {
        kept.len() == new.len() && kept.iter().zip(new).all(|(k, n)| k.on == n.on && k.why == n.why && k.stuck_after == n.stuck_after && k.when == n.when && k.on_skip == n.on_skip)
    };
    let same = |kept: &Item| {
        kept.state == ItemState::Open
            && matches!(kept.sources.as_slice(), [one] if one.from == source.from && one.at <= ctx.now && ctx.now - one.at <= THREAD_RETRY_DEDUP_WINDOW_MS)
            && kept.project == item.project
            && kept.outcome == item.outcome
            && kept.thread == item.thread
            && kept.title == item.title
            && kept.body == item.body
            && a.rank.as_ref().is_none_or(|rank| kept.rank == *rank)
            && claimant.is_none_or(|thread| kept.claim.as_ref().is_some_and(|claim| claim.thread == *thread))
            && kept.closes_on == item.closes_on
            && same_waits(&kept.waits_on, &item.waits_on)
            && kept.max_runs == item.max_runs
            && kept.place == item.place
            && kept.paths == item.paths
            && kept.repo == item.repo
            && kept.lanes == item.lanes
            && kept.touches == item.touches
            && kept.target == item.target
            && kept.local_key == item.local_key
            // Tainted alike: a tainted retry never comes back as an
            // untainted item, so never drops what a purge takes.
            && kept.retention_sources == item.retention_sources
    };
    // As it was filed, but for a worker started on it.
    let untouched = |kept: &Item| !kept.loops && kept.overlaps.is_empty() && kept.round == 0 && kept.past_count == 0 && kept.held_note.is_none() && kept.stuck.is_none();
    for kept in open {
        if same(&kept)
            && as_filed(ctx, &kept)? == (holder.clone(), item.auto_dispatch, item.from_routine.clone())
            && gated_alike(ctx, &kept, &item.gate)?
            && untouched(&kept)
            && ctx.list::<ItemThing>("item = ?", &[Sql::Text(kept.id.to_string())])?.is_empty()
            && Sight::of(ctx, &ctx.actor)?.sees_item(ctx, &kept)?
        {
            return Ok(Some(kept.id));
        }
    }
    Ok(None)
}

/// Whom `kept` was filed to be held for, whether the hub was to start it,
/// and the routine whose run filed it, as its `item.filed` says. Its row may
/// say otherwise since with nobody having sent it anywhere: a claim makes
/// one held for nobody the agents' ([`for_agents`]), whoever starts a worker
/// on it makes it their own run's or none's, and the hub turns
/// `auto_dispatch` off where it cannot start a worker
/// (`hub::auto_dispatch_off`), in the very step that files it at times. So
/// too where `item.batch` started it in a role ([`only_started`]). Handed on
/// since (any other `item.held`), or with no such event to read, it is as
/// its row says.
fn as_filed(ctx: &Ctx, kept: &Item) -> R<(Holder, bool, Option<RoutineId>)> {
    let as_it_stands = || (kept.holder.clone(), kept.auto_dispatch, kept.from_routine.clone());
    let mut newest_first = ctx.conn.prepare_cached("SELECT kind, detail FROM events WHERE row_kind = ? AND row_id = ? AND kind IN (?, ?) ORDER BY seq DESC")?;
    let mut events = newest_first.query(rusqlite::params![RowKind::Item.as_str(), kept.id.as_str(), EventKind::ItemFiled.as_str(), EventKind::ItemHeld.as_str()])?;
    while let Some(event) = events.next()? {
        let (kind, detail): (String, String) = (event.get(0)?, event.get(1)?);
        let Ok(detail) = serde_json::from_str::<serde_json::Value>(&detail) else { break };
        if kind == EventKind::ItemFiled.as_str() {
            let filed = || Some((serde_json::from_value(detail["holder"].clone()).ok()?, detail["auto_dispatch"].as_bool()?, serde_json::from_value(detail["from_routine"].clone()).ok()?));
            return Ok(filed().unwrap_or_else(as_it_stands));
        }
        if !only_started(&detail) {
            break;
        }
    }
    Ok(as_it_stands())
}

/// Whether an `item.held` only says which role `item.batch` started a worker
/// in, on an item held for nobody or for any agent: that hands it to no one
/// else. Held for one role and started in another, it was handed on.
fn only_started(held: &serde_json::Value) -> bool {
    held[BATCH_START].as_bool() == Some(true) && matches!(serde_json::from_value(held["from"].clone()), Ok(Holder::None | Holder::Agent { role: None }))
}

/// Whether `kept` was filed with `gates`: they are on it still, but for any
/// a standing approval lifted as it was claimed, started or asked about
/// since ([`hub::standing_lifted`]). A gate gone any other way, or another
/// one on it, is another filing.
fn gated_alike(ctx: &Ctx, kept: &Item, gates: &[String]) -> R<bool> {
    let mut left = Vec::with_capacity(gates.len());
    for gate in gates {
        if kept.gate.contains(gate) {
            left.push(gate);
        } else if !hub::standing_lifted(ctx, &kept.id, gate)? {
            return Ok(false);
        }
    }
    Ok(kept.gate.iter().eq(left))
}

/// Files an item, telling no one of it. Never takes one for a retry: a
/// playbook's steps may be alike, in one round and from one to the next.
pub(crate) fn file_item(ctx: &mut Ctx, a: &ItemFile) -> R<Output> {
    Ok(file_item_inner(ctx, a, false)?.0)
}

/// [`file_item`], and whether what it gives back is the item a thread's
/// blind retry repeats ([`filed_again`], weighed only with `dedup_retry`):
/// then nothing was written or told.
fn file_item_inner(ctx: &mut Ctx, a: &ItemFile, dedup_retry: bool) -> R<(Output, bool)> {
    named(&a.title, "an item's title")?;
    let outcome: Option<Outcome> = match &a.outcome {
        Some(id) => Some(ctx.need(id.as_str())?),
        None => None,
    };
    // An item under no outcome may be owed by a thread: a thread outside
    // any project, or a discussion whose work has no outcome. It is then
    // in that thread's project, if the thread has one.
    let owed_by: Option<Thread> = match (&outcome, &a.thread) {
        (None, Some(thread)) => Some(ctx.need(thread.as_str())?),
        _ => None,
    };
    if let (Some(project), Some(thread)) = (&a.project, &owed_by) {
        if thread.project.as_ref() != Some(project) {
            return invalid("the thread is not in that project");
        }
    }
    let project_id: Option<ProjectId> = match (&a.project, &outcome) {
        (Some(project), Some(outcome)) if &outcome.project != project => {
            return invalid("the outcome is in another project");
        }
        (Some(project), _) => Some(project.clone()),
        (None, Some(outcome)) => Some(outcome.project.clone()),
        (None, None) => {
            // The owing thread's project; owed by none, the calling
            // thread's own (a project's thread files in its project without
            // naming it). A thread outside every project still names one,
            // and so does one of the assistant's conversations the member
            // moved into a project: held from work, it stays private
            // unless it names `project` itself.
            let me: Option<Thread> = match ctx.actor.thread() {
                Some(caller) => ctx.get::<Thread>(caller.as_str())?,
                None => None,
            };
            let own = match (&owed_by, &me) {
                (Some(thread), _) => thread.project.clone(),
                (None, Some(me)) if me.project.is_some() && !super::assistant::held_from_work(ctx.conn, me)? => me.project.clone(),
                (None, _) => None,
            };
            // A straddler files nothing in a project, its own left implicit
            // included: it reads as one that is not there.
            if let (Some(own), Some(me)) = (&own, &me) {
                if super::reach::straddles_at(me, ctx)? {
                    return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, own.as_str()) });
                }
            }
            own
        }
    };
    let project: Option<Project> = match &project_id {
        Some(id) => Some(ctx.need(id.as_str())?),
        None => None,
    };
    if let Some(project) = &project {
        if project.state == ProjectState::Archived {
            return conflict("the project is archived");
        }
    }
    // Where the new item is, as the item sight reads it: the thread that
    // owes it (held to what the assistant holds from that thread) and its
    // project's work. Only items each of those sees are matched with it.
    let mut sides: Vec<Viewer> = Vec::new();
    if let Some(thread) = &owed_by {
        sides.push(Viewer::thread(ctx, thread)?);
    }
    if project_id.is_some() || owed_by.is_none() {
        sides.push(Viewer::work(ctx, project_id.as_ref())?);
    }
    let new_place = ItemPlace::from_viewers(sides);
    let thread = owed_by.map(|thread| thread.id);
    if project.is_none() && thread.is_none() {
        return invalid("an item belongs to a project, or to the thread that owes it");
    }
    gates_known(project.as_ref(), &a.gate)?;

    let holder = a.holder.clone().unwrap_or(Holder::None);
    holder_exists(ctx, &holder, project_id.as_ref())?;
    // Where the task must run and the files it needs, as Hive says.
    if let Some(place) = &a.place {
        ctx.need::<Place>(place.as_str())?;
        super::remote::check_filed_place(ctx, place, a.target.as_ref())?;
    }
    // A place it needs is one its worker is started at (`hub::item_place`).
    for wait in &a.waits_on {
        if let WaitOn::Needs { of: Needs::Place { place } } = &wait.on {
            super::remote::check_filed_place(ctx, place, a.target.as_ref())?;
        }
    }
    // Where the thread that takes it runs, for this task alone: one that
    // reaches the project's work, and only an Isolated VM from a thread
    // inside one. The role's own target is never changed.
    if let Some(target) = &a.target {
        super::targets::check_task_target(ctx, project_id.as_ref(), target)?;
    }
    // Filed from inside an Isolated VM with none named, it is pinned to the
    // caller's VM unless its worker runs in one anyway (`confine_work`).
    let item_target = super::targets::confine_work(ctx, project_id.as_ref(), super::targets::role_of_holder(&holder), a.target.as_ref())?;
    // A thread's own folder is never an item's: whoever claims it works
    // elsewhere. Say so plainly, ahead of the general refusal.
    if let Some(path) = a.paths.iter().find(|path| pill_proto::thread_workspace_named(path).is_some()) {
        let path = pill_proto::normal_path(path).unwrap_or_else(|| path.trim().to_owned());
        return invalid(format!("an item never names a thread's own folder: `{path}`; leave `paths` out and share the files another way (a page, a board post, the repo), or name a path outside `~/.pill` you already hold; to hand a worker your own folder, start it with `thread_create` `paths` and `claim_item`"));
    }
    let paths = item_paths_ok(&a.paths).or_else(|why| invalid(format!("paths: {why}")))?;
    paths_the_caller_holds(ctx, &paths)?;
    // The wall the new item is on: its owing thread's and its project's
    // work, taken together, as `item_wall` reads it once it is filed.
    let wall = new_place.wall();
    // It closes on an answer only where every side of it sees the ask.
    if let ClosesOn::Answer { ask: Some(ask) } = &a.closes_on {
        let row: Ask = ctx.need(ask.as_str())?;
        answer_seen(ctx, &row, &new_place, "an item never closes on an ask its work does not see (across a sealed compartment's wall from it, or held from it): file it on the ask's side of the wall, or close it another way")?;
    }
    if let ClosesOn::Event { pattern } = &a.closes_on {
        named(pattern, "the event's name")?;
        // An event only the hub fires is never reported, nor proof on
        // `item.close`: an item closing on one could never close. An ask's
        // answer closes an item that closes on that answer.
        if hub::job_named_by(pattern).is_some() || pattern == hub::JOB_ENDED {
            return invalid(format!(
                "an item never closes on the event {}: only the hub fires it, when a job ends; to act when a job ends, wait on it (`item_wait` or `wake_set` with that event)",
                json!(pattern)
            ));
        }
        if hub::is_item_event(pattern) {
            return invalid(format!(
                "an item never closes on the event {}: only the hub fires it, when an item closes; to go on when an item closes, wait on that item (`item_wait`), or wake on it (`wake_set` with `item.closed:<item_id>`)",
                json!(pattern)
            ));
        }
        if hub::is_reserved_event(pattern) {
            return invalid(format!(
                r#"an item never closes on the event {}: only the hub fires it, when an ask is answered; to close the item when an ask is answered, use closes_on: {{"kind": "answer"}} (with "ask" naming the ask)"#,
                json!(pattern)
            ));
        }
    }
    let source = Source {
        from: match (&a.source, &ctx.actor) {
            (Some(source), _) => source.clone(),
            (None, Actor::Member { member }) => SourceOf::Member {
                member: member.clone(),
            },
            (None, Actor::Thread { thread }) => SourceOf::Thread {
                thread: thread.clone(),
            },
            (None, Actor::Routine { routine }) => match super::routine::open_run(ctx, routine)? {
                Some(run) => SourceOf::Run { run },
                None => return invalid("a routine files only during a run"),
            },
            (None, _) => return invalid("say who or what reports the item, in `source`"),
        },
        at: ctx.now,
    };

    // 1. The things it names, each the row on the new item's wall.
    if wall == Wall::Straddle && !a.things.is_empty() {
        return not_allowed("an item whose project and thread sit on two sides of a sealed compartment's wall names no things: file it where they agree, or leave `things` out");
    }
    let mut things: Vec<(Thing, String)> = Vec::new();
    for name in &a.things {
        let key = normalize_key(&name.key);
        if key.is_empty() {
            return invalid("a thing needs a key");
        }
        if things.iter().any(|(thing, _)| thing.key == key) {
            continue;
        }
        let thing = match find_thing(ctx, &key, &wall)? {
            Some(thing) => thing,
            None => {
                let mut thing = Thing {
                    id: ctx.id(),
                    kind: name.kind.clone(),
                    source: name.source.clone(),
                    key,
                    title: name.title.clone().unwrap_or_default(),
                    url: name.url.clone(),
                    state: None,
                    version: None,
                    reported_at: None,
                    wall: wall.compartment().cloned(),
                    rev: Revision::ZERO,
                    created_rev: Revision::ZERO,
                };
                ctx.put(&mut thing)?;
                ctx.emit(
                    EventKind::ThingUpserted,
                    ctx::row_ref(&thing),
                    json!({ "key": thing.key }),
                );
                thing
            }
        };
        things.push((thing, name.relation.clone()));
    }

    // 2. Open items on the same things.
    let candidate = Candidate {
        title: &a.title,
        body: &a.body,
    };
    let mut verdicts: Vec<(Item, ThingId, crate::file::Verdict)> = Vec::new();
    let mut rules: Option<Vec<Rule>> = None;
    // The caller's sight, worked out on the first owed candidate only.
    let mut caller_sight: Option<Sight> = None;
    for (thing, _) in &things {
        let mut links = ctx.list::<ItemThing>("thing = ?", &[Sql::Text(thing.id.to_string())])?;
        links.sort_by(|x, y| x.item.cmp(&y.item));
        for link in links {
            if verdicts.iter().any(|(item, _, _)| item.id == link.item) {
                continue;
            }
            let Some(existing) = ctx.get::<Item>(link.item.as_str())? else {
                continue;
            };
            if !existing.state.owed() {
                continue;
            }
            // An item across a compartment's wall, from the new item or
            // from the caller, is not there for this filing: it is never
            // merged into, marked as overlapping, nor named back.
            let reached = Sight::cached(&mut caller_sight, ctx, &ctx.actor)?.sees_item(ctx, &existing)? && new_place.sees_item(ctx, &existing)?;
            if !reached {
                continue;
            }
            if rules.is_none() {
                rules = Some(rules_in_scope(ctx, project_id.as_ref())?);
            }
            let verdict = ctx.decider.decide(
                &candidate,
                &existing,
                thing,
                rules.as_deref().unwrap_or(&[]),
            );
            verdicts.push((existing, thing.id.clone(), verdict));
        }
    }

    // A merge writes this report onto the existing item: its sources, an
    // `item.joined` event on its row naming what reported it, and Hive told
    // of it. So it is taken only where every side of the existing item's
    // place ([`ItemPlace`]) sees both where this filing is and what reports
    // it. Sight need not run back: one of the assistant's conversations
    // sees open work, while work never sees that conversation nor what it
    // owes. Where it does not, the verdict reads as a yield: the existing
    // item is left as it was (not written, linked, joined nor told of), and
    // this filing is dropped against it, keeping its own side of the
    // overlap.
    let mut downgraded: BTreeSet<ItemId> = BTreeSet::new();
    for (existing, _, verdict) in verdicts.iter_mut() {
        if verdict.decision != Decision::Merge {
            continue;
        }
        let place = ItemPlace::of(ctx, existing)?;
        let symmetric = place.sees_place(ctx, project_id.as_ref(), thread.as_ref())?
            && place.sees_source(ctx, &source.from)?;
        if !symmetric {
            verdict.decision = Decision::Yield;
            downgraded.insert(existing.id.clone());
        }
    }

    // Merge: the same ask. This report becomes a source of the existing
    // item, and no second item is made.
    if let Some(at) = verdicts
        .iter()
        .position(|(_, _, v)| v.decision == Decision::Merge)
    {
        let (mut existing, thing, verdict) = verdicts.swap_remove(at);
        // A thread inside an Isolated VM never joins work that runs
        // outside one.
        super::targets::work_held_to_vm(ctx, existing.project.as_ref(), super::targets::role_of_holder(&existing.holder), existing.target.as_ref())?;
        existing.sources.push(source.clone());
        ctx.put_item(&mut existing)?;
        for (named, relation) in &things {
            link(ctx, &existing.id, &named.id, relation)?;
        }
        ctx.emit(
            EventKind::ItemJoined,
            ctx::row_ref(&existing),
            json!({ "source": source.from, "thing": thing, "rule": verdict.rule, "note": verdict.note }),
        );
        let merged = Output::Filed {
            item: existing.id.clone(),
            how: FiledAs::Merged,
            existing: Some(existing.id),
            undecided: Vec::new(),
        };
        return Ok((merged, false));
    }

    let yields = verdicts
        .iter()
        .position(|(_, _, v)| v.decision == Decision::Yield);
    let how = if yields.is_some() {
        FiledAs::Yielded
    } else if verdicts
        .iter()
        .any(|(_, _, v)| v.decision == Decision::Queue)
    {
        FiledAs::Queued
    } else {
        FiledAs::New
    };

    // Its repository is one of its project's.
    let repo = match a.repo.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        None => None,
        Some(repo) => {
            let project = match &project_id {
                Some(p) => ctx.get::<Project>(p.as_str())?,
                None => None,
            };
            let Some(project) = project else {
                return invalid("an item outside a project names no repository");
            };
            if !project.settings.repos.iter().any(|r| r.repo.trim().eq_ignore_ascii_case(repo)) {
                // Never said back: nothing has checked it, and it may be a key.
                let has = repos_told(ctx, &project)?;
                return invalid(format!("`repo` is not one of {}'s repositories{has}", project.name));
            }
            Some(repo.to_owned())
        }
    };

    // 3. A new item, under the outcome given or unfiled in the project.
    let id = ctx.new_id(RowKind::Item, &a.id)?;
    let mut waits: Vec<Wait> = Vec::new();
    for wait in &a.waits_on {
        waits.push(new_wait(ctx, None, project_id.as_ref(), wait)?);
    }
    if how == FiledAs::Queued {
        for (existing, _, verdict) in &verdicts {
            if verdict.decision == Decision::Queue {
                waits.push(Wait {
                    on: WaitOn::Item {
                        item: existing.id.clone(),
                    },
                    why: String::new(),
                    since: Some(ctx.now),
                    stuck_after: None,
                    last_looked: None,
                    failed_looks: 0,
                    resolved: None,
                    when: None,
                    on_skip: OnSkip::Satisfy,
                });
            }
        }
    }
    let mut item = Item {
        retention_sources: super::retention::sources(&a.retention_sources)?,
        target: item_target,
        id: id.clone(),
        project: project_id.clone(),
        outcome: a.outcome.clone(),
        thread,
        title: a.title.clone(),
        body: a.body.clone(),
        // Left out, it is given below, once this is known to be a new item.
        rank: a.rank.clone().unwrap_or_else(Rank::first),
        holder,
        closes_on: a.closes_on.clone(),
        waits_on: waits,
        state: ItemState::Open,
        wake_due: None,
        round: 0,
        max_runs: a.max_runs,
        helper_runs: 0,
        limit_ask: None,
        loops: false,
        gate: a.gate.clone(),
        lifted: Vec::new(),
        claim: None,
        fenced: None,
        repo,
        sources: vec![source],
        proof: None,
        overlaps: Vec::new(),
        drop_note: None,
        stuck: None,
        behind: 0,
        place: a.place.clone(),
        paths,
        lanes: crate::check_in_ops::lanes_of(&a.lanes)?,
        touches: crate::check_in_ops::touches_of(&a.touches)?,
        auto_dispatch: a.auto_dispatch.unwrap_or(true),
        auto_dispatches: 0,
        held_note: None,
        // Filed on a routine's run's doing: the worker the hub starts on it
        // is that run's too (invariant 9).
        from_routine: super::routine::routine_mark(ctx, &ctx.actor.clone())?,
        local_key: super::direct::by_local_key(ctx)?,
        handoff: None,
        placing: None,
        cut_hold: false,
        placed_by: Some(ctx.actor.clone()).filter(|by| matches!(by, Actor::Member { .. } | Actor::Thread { .. })),
        past_claims: Vec::new(),
        past_count: 0,
        own_rev: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    // Filed waiting on an item it overlaps (`waits_on`): what nobody had
    // decided between the two is settled as a queue at once, on both
    // sides, as `item.wait` would settle it (`settle_queued_overlaps`).
    if yields.is_none() {
        for (existing, _, verdict) in verdicts.iter_mut() {
            let on = WaitOn::Item { item: existing.id.clone() };
            if verdict.decision == Decision::Undecided && item.open_waits().any(|w| w.on == on) {
                verdict.decision = Decision::Queue;
                verdict.note = Some(format!("{id} waits on {}", existing.id));
            }
        }
    }
    for (existing, thing, verdict) in &verdicts {
        item.overlaps.push(Overlap {
            other: existing.id.clone(),
            thing: thing.clone(),
            decision: verdict.decision,
            rule: verdict.rule.clone(),
            note: verdict.note.clone(),
            at: ctx.now,
        });
    }

    let mut existing_id = None;
    // What lifted the gates of an item filed claimed: used once it is written.
    let mut lift: Option<hub::GateLift> = None;
    if let Some(at) = yields {
        // Yield: this one is dropped, with a note why.
        let (existing, _, verdict) = &verdicts[at];
        item.state = ItemState::Dropped;
        item.drop_note = Some(
            verdict
                .note
                .clone()
                .unwrap_or_else(|| format!("yielded to {}", existing.id)),
        );
        existing_id = Some(existing.id.clone());
    } else {
        if how == FiledAs::Queued {
            existing_id = verdicts
                .iter()
                .find(|(_, _, v)| v.decision == Decision::Queue)
                .map(|(existing, _, _)| existing.id.clone());
        }
        // While its project is paused or stopped, a worker files no open
        // item under a kept outcome ([`held_from_keeping`]): it would be
        // kept work no one but the Hive chose. Checked here, after every
        // row it names is found and seen, so a sealed one still reads as a
        // ghost and a merge or yield (which makes no open item) is as
        // before.
        if let Some(project) = &project {
            if derive::held(project)
                && derive::kept_under(ctx.conn, project, item.outcome.as_ref())?
                && held_from_keeping(ctx, project)?
            {
                return not_allowed("a worker files no item under a kept outcome while its project is paused or stopped");
            }
        }
        let mut claimed: Option<(ThreadId, Millis)> = None;
        if let Some(claim) = &a.claim {
            let thread = claimant(ctx, claim.thread.as_ref(), "claim.thread", "claim it for")?;
            let lease_until = claim_checks(ctx, &item, &thread, "claim.thread", claim.lease, ClaimBy::Itself)?;
            claimed = Some((thread, lease_until));
        }
        // Everything that may refuse the filing has passed but the lane's
        // limit, which a retry's own first claim may have filled, and its
        // gates, whose approval that claim may have used up: a blind retry
        // is the item it filed, and nothing is written or told.
        if dedup_retry {
            if let Some(kept) = filed_again(ctx, a, &item, claimed.as_ref().map(|(thread, _)| thread))? {
                let filed = Output::Filed { item: kept, how: FiledAs::New, existing: None, undecided: Vec::new() };
                return Ok((filed, true));
            }
        }
        if let Some((thread, lease_until)) = claimed {
            // Not yet written: a full lane refuses it, and nothing is filed.
            check_lane_wip(ctx, &item)?;
            // A gated item is claimed only once its ask is approved, or
            // where standing approvals lift every gate of it: else, filed
            // gated and claimed in one step, nothing is filed. Filed gated
            // with no claim, it is filed as before, and uses no approval.
            if !item.gate.is_empty() {
                let about: Vec<ThingId> = things.iter().map(|(thing, _)| thing.id.clone()).collect();
                lift = hub::plan_gate_lift(ctx, &item, &about, Some(&thread))?;
                if lift.is_none() {
                    return conflict(format!(
                        "{GATED_CLAIM_REFUSED}; file it without `claim`, raise its gate ask naming the new item, and claim it once approved"
                    ));
                }
                item.lift_gates(|_| true);
            }
            item.holder = for_agents(&item.holder);
            item.claim = Some(Claim::new(thread, lease_until, ctx.rev.0, ctx.now));
        }
        // 4. Its wakes, from what it closes on and what it waits on.
        hub::wakes_for_waits(ctx, &id, &item.waits_on)?;
        if let ClosesOn::Event { pattern } = &item.closes_on {
            hub::add_wake(
                ctx,
                None,
                WakeTarget::Item { item: id.clone() },
                None,
                Some(pattern.clone()),
            )?;
        }
        if let Holder::Time { until } = &item.holder {
            hub::add_wake(
                ctx,
                None,
                WakeTarget::Item { item: id.clone() },
                Some(*until),
                None,
            )?;
        }
        item.wake_due = hub::wake_due_of(ctx, &id)?;
    }
    if a.rank.is_none() {
        item.rank = item_rank(ctx, &item)?;
    }
    ctx.put_item(&mut item)?;
    // Its waits on `ask.answered:<ask>`, checked now the item is written
    // (its project and claim decide what reaches it): a refusal rolls the
    // filing back.
    let answered = if item.state.owed() {
        asks_answered_on(ctx, &id, &item.waits_on)?
    } else {
        Vec::new()
    };
    // Its waits on `job.ended:<job>` alike.
    let ended = if item.state.owed() {
        jobs_ended_on(ctx, &id, &item.waits_on)?
    } else {
        Vec::new()
    };
    // And on `item.closed:<item>`.
    let closed = if item.state.owed() {
        items_closed_on(ctx, &id, &item.waits_on)?
    } else {
        Vec::new()
    };
    for (thing, relation) in &things {
        link(ctx, &id, &thing.id, relation)?;
    }
    if item.state.owed() {
        hub::owed_under(ctx, item.outcome.as_ref())?;
    }
    let mut said = json!({ "how": how, "outcome": item.outcome, "holder": item.holder, "auto_dispatch": item.auto_dispatch });
    // The run's whose doing it is, which the row may not say later
    // ([`as_filed`]).
    if let Some(routine) = &item.from_routine {
        said["from_routine"] = json!(routine);
    }
    ctx.emit(EventKind::ItemFiled, ctx::row_ref(&item), said);
    if let Some(lift) = &lift {
        hub::use_gate_lift(ctx, &item, lift)?;
    }
    for ask in &answered {
        hub::fire_answered_already(ctx, ask)?;
    }
    for job in &ended {
        hub::fire_job_ended_already(ctx, job)?;
    }
    for other in &closed {
        hub::fire_item_closed_already(ctx, other)?;
    }

    // The decision is recorded on both items, but on the existing one only
    // where its own place sees the new one ([`ItemPlace`]): the place the
    // new item is filed in saw the existing one, yet sight need not run
    // back. One of the assistant's conversations sees open work, while
    // work never sees what his conversation owes; so the work item is
    // neither written nor told of it, by an overlap or by an event on its
    // row naming the new item. The new item keeps its side.
    let mut undecided = Vec::new();
    for (mut existing, thing, verdict) in verdicts {
        if verdict.decision == Decision::Undecided {
            undecided.push(existing.id.clone());
        }
        let detail = json!({ "items": [&existing.id, &id], "thing": thing, "decision": verdict.decision, "rule": verdict.rule });
        // A merge read as a yield (above) leaves the existing item as it
        // was: no overlap on it either.
        if !downgraded.contains(&existing.id) && ItemPlace::of(ctx, &existing)?.sees_item(ctx, &item)? {
            existing.overlaps.push(Overlap {
                other: id.clone(),
                thing: thing.clone(),
                decision: verdict.decision,
                rule: verdict.rule.clone(),
                note: verdict.note.clone(),
                at: ctx.now,
            });
            ctx.put_item(&mut existing)?;
            ctx.emit(EventKind::ItemOverlap, ctx::row_ref(&existing), detail.clone());
        }
        ctx.emit(EventKind::ItemOverlap, ctx::row_ref(&item), detail);
    }
    let filed = Output::Filed {
        item: id,
        how,
        existing: existing_id,
        undecided,
    };
    Ok((filed, false))
}

/// The member or the role a holder names is there, and a project's role
/// holds only that project's items.
fn holder_exists(ctx: &Ctx, holder: &Holder, project: Option<&ProjectId>) -> R<()> {
    match holder {
        Holder::Member { member } => {
            ctx.need::<Member>(member.as_str())?;
        }
        Holder::Agent { role: Some(role) } => {
            let role: Role = ctx.need(role.as_str())?;
            if let Scope::Project { project: of } = &role.scope {
                if Some(of) != project {
                    return invalid(format!(
                        "the role `{}` belongs to another project",
                        role.name
                    ));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// The paths an item names, as [`pill_proto::task_paths_ok`] puts them
/// right. Where one given is relative, the refusal also names `touches`,
/// which takes the repo's files the task edits.
fn item_paths_ok(given: &[String]) -> Result<Vec<String>, String> {
    pill_proto::task_paths_ok(given).map_err(|why| {
        let relative = given.iter().filter_map(|path| pill_proto::normal_path(path)).any(|path| !(path.starts_with('/') || path == "~" || path.starts_with("~/")));
        if relative {
            format!("{why}; for repo-relative files the task edits, use `touches` instead")
        } else {
            why
        }
    })
}

/// The paths a command names for a task (`thread.create`, `item.file`)
/// that its caller may name. The member and the hub name any. Every thread
/// of the owner's (a project's, Hive's, a worker's, his own assistant's)
/// names any path a task may name, as it reads any file on any node
/// (`files.read_from_node`, unrestricted): what reaches here was put right
/// first (`task_paths_ok`, `task_paths_ok_of`), so never a whole machine,
/// home or system folder, nor a folder of keys, logins or Pill's state.
/// Two kinds stay narrow, passed on only when the thread was given them
/// (inside its task's paths, [`held_paths`]; for a volume or a folder of
/// logins, also inside the folder the member set it to work in or one its
/// project sends with its work, `sent.folders`): a thread's own folder in Pill's state (its own, or one
/// of its line's, never another's), and a whole volume or a folder holding
/// logins ([`pill_proto::folder_sent_only_when_asked`]). Those a sandbox
/// job sends unasked only from the thread's own paths, so a thread naming
/// one for itself (an item it files then claims, a thread it starts) would
/// skip the member's ask. A contact's conversation names only paths it
/// holds, so it can never widen its reach; a thread the record does not
/// have names only its own folder in Pill's state; anyone else names none.
pub(crate) fn paths_the_caller_holds(ctx: &Ctx, paths: &[String]) -> R<()> {
    if paths.is_empty() {
        return Ok(());
    }
    match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => Ok(()),
        Actor::Thread { thread } => {
            let row = ctx.get::<Thread>(thread.as_str())?;
            let (held, mut folders) = match &row {
                Some(row) => (held_paths(ctx, row)?, pill_proto::task_paths_kept_for(row.folder.as_slice(), Some(thread.as_str()))),
                None => (Vec::new(), Vec::new()),
            };
            // The folders its project sends with its work: the member's to
            // add (a thread's change is asked), so given as its own are.
            if let Some(project) = row.as_ref().and_then(|row| row.project.as_ref()) {
                if let Some(project) = ctx.get::<Project>(project.as_str())? {
                    // One bound to another machine than the thread's is none
                    // of its own there.
                    folders.extend(pill_proto::sent_folder_paths_on_node(&project.settings.sent.folders, row.as_ref().and_then(|row| row.node.as_ref())));
                }
            }
            let threads_dir = match &row {
                Some(row) => threads_dir_of(ctx, row)?,
                None => None,
            };
            let given = |path: &String| pill_proto::path_within(path, &held) || pill_proto::own_thread_workspace_path_under(path, thread.as_str(), threads_dir.as_deref());
            let Some(row) = row else {
                return match paths.iter().find(|path| !given(path)) {
                    None => Ok(()),
                    Some(path) => not_allowed(format!("a thread the record does not have passes on only its own folder in Pill's state: `{path}` is not in it")),
                };
            };
            if row.contact_conversation() {
                return match paths.iter().find(|path| !given(path)) {
                    None => Ok(()),
                    Some(path) => not_allowed(format!("a contact's conversation passes on only the file paths it already has: `{path}` is not one of its own")),
                };
            }
            // Its own folder in Pill's state is its own to pass on; no other
            // thread's is, unless it was given it: under a home, or where
            // its machine said it keeps them (there the folder it works in,
            // its starter's perhaps, was given it too).
            let line_gave: Vec<String> = held.iter().chain(&folders).cloned().collect();
            let anothers = |path: &String| (!given(path) && pill_proto::thread_workspace_named(path).is_some()) || pill_proto::anothers_thread_folder(path, thread.as_str(), threads_dir.as_deref(), &line_gave);
            if let Some(path) = paths.iter().find(|path| anothers(path)) {
                return not_allowed(format!("of a thread's folders in Pill's state, only its own or a folder its line gave it is passed on: `{path}` is neither; share the files another way (a page, a board post, the repo)"));
            }
            // A whole volume, or a folder holding logins: only one it was given.
            let given_or_its_folder = |path: &String| given(path) || pill_proto::path_within(path, &folders);
            match paths.iter().find(|path| !given_or_its_folder(path) && pill_proto::folder_sent_only_when_asked(path)) {
                None => Ok(()),
                Some(path) => not_allowed(format!(
                    "a whole volume, or a folder holding logins, is passed on only by a thread the member gave it: `{path}` is not one of this thread's; name a folder inside it, or ask the owner for it (`thread_allow_paths`)"
                )),
            }
        }
        _ => not_allowed("only the member, the hub or a thread passing on its own paths names the files a task needs"),
    }
}

/// The most repositories [`repos_told`] names.
const REPOS_TOLD_MOST: usize = 8;

/// The end of the refusal of a `repo` that is none of `project`'s: those it
/// has, so the caller names one next. Told only to the member and to a
/// thread that sees the project's work (a contact's conversation files
/// nothing): anyone else is told no more than that it is not one of them.
/// One that reads as holding a key ([`super::git::repo_ok`],
/// [`crate::redact`]) is counted, not named, also where every one does.
fn repos_told(ctx: &Ctx, project: &Project) -> R<String> {
    let told = match &ctx.actor {
        Actor::Member { .. } => true,
        Actor::Thread { thread } => match ctx.get::<Thread>(thread.as_str())? {
            Some(row) => Viewer::thread(ctx, &row)?.sees_project(ctx, &project.id)?,
            None => false,
        },
        _ => false,
    };
    if !told {
        return Ok(String::new());
    }
    let all = &project.settings.repos;
    if all.is_empty() {
        return Ok("; this project has no configured repositories".into());
    }
    let named: Vec<&str> = all
        .iter()
        .map(|link| link.repo.trim())
        .filter(|repo| super::git::repo_ok(repo).is_ok() && crate::redact::secrets(repo) == *repo)
        .take(REPOS_TOLD_MOST)
        .collect();
    if named.is_empty() {
        return Ok(format!("; configured: {}, not named here", all.len()));
    }
    let more = match all.len() - named.len() {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    Ok(format!("; configured: {}{more}", named.join(", ")))
}

/// The machine `thread` runs on: its own, else its place's.
pub(crate) fn runs_on(ctx: &Ctx, thread: &Thread) -> R<Option<NodeId>> {
    Ok(match (&thread.node, &thread.place) {
        (Some(node), _) => Some(node.clone()),
        (None, Some(place)) => ctx.get::<Place>(place.as_str())?.and_then(|place| place.node),
        (None, None) => None,
    })
}

/// Where the machine `thread` runs on ([`runs_on`]) keeps its threads' own
/// folders, as that machine said ([`pill_proto::Node::threads_dir`]): the
/// thread's own is the one folder there named by its id
/// ([`pill_proto::own_thread_workspace_path_under`]). None for a thread on
/// no machine, or on one that is gone or said none.
pub(crate) fn threads_dir_of(ctx: &Ctx, thread: &Thread) -> R<Option<String>> {
    match runs_on(ctx, thread)? {
        Some(node) => Ok(ctx.get::<Node>(node.as_str())?.filter(|node| !node.revoked).and_then(|node| node.threads_dir)),
        None => Ok(None),
    }
}

/// The threads whose own folders in Pill's state a thread may hold among
/// its paths: its own and its line's ([`crate::workspace_lineage`]).
pub(crate) fn workspace_lineage(ctx: &Ctx, thread: &Thread) -> R<Vec<String>> {
    crate::workspace_lineage(thread, |id| ctx.get::<Thread>(id.as_str()))
}

/// A thread's own task's paths, as it holds them: each still one a task may
/// name, keeping the folders in Pill's state of its line it was given
/// ([`workspace_lineage`]).
pub(crate) fn held_paths(ctx: &Ctx, thread: &Thread) -> R<Vec<String>> {
    let line = workspace_lineage(ctx, thread)?;
    let line: Vec<&str> = line.iter().map(String::as_str).collect();
    Ok(pill_proto::task_paths_kept_of(&thread.paths, &line))
}

/// The holder of an item a thread has claimed: agents, of the role the
/// item was for if it was for one.
fn for_agents(holder: &Holder) -> Holder {
    match holder {
        Holder::Agent { role } => Holder::Agent { role: role.clone() },
        _ => Holder::Agent { role: None },
    }
}

/// What must hold before a thread may claim an item.
/// An item that needs a place is claimed only by a thread running there,
/// or after handing off there. A thread whose role may not use the place
/// is refused, with the roles that may.
/// What Hive said a task needs, given to the thread that claims it: the
/// place it must run on (pinned, when the thread has no pin of its own and
/// its role may use that place; a thread claiming it for itself that would
/// run past the pin is set to run on that place's machine, or its VM for a
/// task held to one, `targets::follow_pin`) and the files it needs (added to what the thread
/// may read on other nodes).
fn task_reaches(ctx: &mut Ctx, item: &Item, thread: &ThreadId, by: ClaimBy) -> R<()> {
    if item.place.is_none() && item.paths.is_empty() {
        return Ok(());
    }
    let mut row: Thread = ctx.need(thread.as_str())?;
    let mut changed = false;
    if let Some(place) = &item.place {
        super::remote::place_reached(ctx, place)?;
        let held = super::direct::held(ctx, &row)?;
        if row.pinned_place.as_ref() != Some(place) {
            if row.pinned_place.is_some() {
                let name = ctx.get::<Place>(place.as_str())?.map_or_else(|| place.to_string(), |p| p.name);
                return conflict(format!("the task runs on {name}, and the thread is pinned to another place"));
            }
            may::place(ctx, row.role.as_ref(), place)?;
            row.pinned_place = Some(place.clone());
            changed = true;
            ctx.emit(EventKind::ThreadPlacePinned, ctx::row_ref(&row), json!({ "place": place, "item": item.id }));
        }
        // Claimed by a thread already there that runs past the pin (a cloud
        // sandbox of its own, another machine or another machine's VM): it
        // runs on the place's machine from its next turn, as one started on
        // the task does, once the place is seen to reach it. A task whose
        // own target isolates it (an Isolated VM, as one filed from inside
        // one is, or a sandbox) is never followed out of isolation: the
        // place's machine's VM is taken, anything else refused. A thread
        // started on it (`thread.create`) was given its target already, or
        // the one named for it, which wins as a task's own target does
        // (`targets::place_target`).
        if by == ClaimBy::Itself {
            super::reach::used_by(ctx, &ReachTarget::Place { place: place.clone() }, &row)?;
            let was = Thread { pinned_place: None, ..row.clone() };
            let moved = match item.target.as_ref().filter(|t| super::targets::isolating(t)) {
                Some(task) => super::targets::follow_isolated_task_pin(ctx, &mut row, place, task)?,
                None => super::targets::follow_pin(ctx, &mut row, place)?,
            };
            if moved.is_some() {
                changed = true;
                // Onto another machine: held to the gate every such move
                // meets. A claim is never asked of the member, so a thread
                // whose approvals ask everything moves itself first, which
                // is.
                super::remote::check_move(ctx, Some(&was), &row)?;
                if super::remote::asks_everything(ctx, &row)? && super::remote::crossing(ctx, &row, Some(&was), &row)?.is_some() {
                    return not_allowed("the task runs on another machine: move there first with `thread_set_target`, which asks the member, then claim it");
                }
            }
        }
        if changed {
            super::direct::moved(ctx, held, &mut row)?;
        }
    }
    let mut added = Vec::new();
    for path in pill_proto::task_paths_kept(&item.paths) {
        if !pill_proto::path_within(&path, &row.paths) {
            row.paths.push(path.clone());
            added.push(path);
        }
    }
    if !added.is_empty() {
        // Any folder of its line's in Pill's state it was given is kept.
        row.paths = held_paths(ctx, &row)?;
        changed = true;
        ctx.emit(EventKind::ThreadPathsSet, ctx::row_ref(&row), json!({ "added": added, "paths": row.paths, "item": item.id, "by": ctx.actor }));
    }
    if changed {
        ctx.put(&mut row)?;
    }
    Ok(())
}

fn needs_place(ctx: &Ctx, item: &Item, thread: &ThreadId) -> R<()> {
    let places: Vec<&PlaceId> = item
        .waits_on
        .iter()
        .filter_map(|w| match &w.on {
            WaitOn::Needs {
                of: Needs::Place { place },
            } => Some(place),
            _ => None,
        })
        .collect();
    if places.is_empty() {
        return Ok(());
    }
    let row: Thread = ctx.need(thread.as_str())?;
    for place in places {
        let name = ctx
            .get::<Place>(place.as_str())?
            .map_or_else(|| place.to_string(), |p| p.name);
        if may::place(ctx, row.role.as_ref(), place).is_err() {
            let mut may_use = Vec::new();
            for role in ctx.list::<Role>("1", &[])? {
                let mine = match (&role.scope, &item.project) {
                    (Scope::Project { project }, Some(of)) => project == of,
                    (Scope::Project { .. }, None) => false,
                    _ => true,
                };
                if mine && may::place(ctx, Some(&role.id), place).is_ok() {
                    may_use.push(role.name);
                }
            }
            return conflict(format!(
                "it needs {name}, which this thread's role may not use; {} may",
                if may_use.is_empty() {
                    "no role".to_owned()
                } else {
                    may_use.join(", ")
                }
            ));
        }
        if row.place.as_ref() != Some(place) {
            return conflict(format!(
                "it needs {name}: claim it from a thread running there, or hand off there first"
            ));
        }
    }
    Ok(())
}

/// The lease a thread made with `claim_item` gets when none is named: the
/// same as an `item.claim` that names none.
pub(crate) const DEFAULT_CLAIM_LEASE_MS: Millis = DEFAULT_ITEM_LEASE_MS;

/// Who brings an item parked for later back, as a claim or a renewal of
/// one is told.
const LATER_BROUGHT_BACK: &str = "its project's Hive or the member brings it back with `item_resume`";

/// Who sends a claim: the claiming thread itself (`item.claim`), or the
/// starter of a thread it is making (`thread.create` with `claim_item`),
/// already let start it by `create_thread`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClaimBy {
    Itself,
    Starter,
}

// The longest lease outlasts the default idle reclaim, so a governed idle
// claim is taken back by its check-in before its lease could lapse.
const _: () = assert!(MAX_ITEM_LEASE_MS > DEFAULT_RECLAIM_IDLE_MINS as Millis * 60_000);

/// When a lease taken now lapses: refused when it lasts nothing or runs
/// past the end of time; one longer than [`MAX_ITEM_LEASE_MS`] is cut to
/// it, so no claim outlives its holder's word for long on one lease.
pub(crate) fn checked_lease_until(ctx: &Ctx, lease: Millis) -> R<Millis> {
    if lease <= 0 {
        return invalid("a lease lasts longer than nothing");
    }
    if ctx.now.checked_add(lease).is_none() {
        return invalid("the lease is too long");
    }
    Ok(ctx.now + lease.min(MAX_ITEM_LEASE_MS))
}

/// The thread a claim or a renewal is for: the one it names, or, left
/// out, the calling thread. Any caller that is not a thread (a member,
/// the hub, a routine, someone outside) names it. `field` is where the
/// command names it (`thread`, or `claim.thread` on `item.file`, whose own
/// `thread` is the thread an item is owed by), so a refusal points at it.
fn claimant(ctx: &Ctx, named: Option<&ThreadId>, field: &str, what: &str) -> R<ThreadId> {
    match (named, ctx.actor.thread()) {
        (Some(thread), _) => Ok(thread.clone()),
        (None, Some(me)) => Ok(me.clone()),
        (None, None) => invalid(format!("name the thread to {what}: `{field}`")),
    }
}

/// What a thread that named another thread to claim for is told. It is
/// shown only then, so it leads with the ways that do put another thread
/// on an item, and says plainly what leaving `field` out does instead.
fn claims_for_itself(named: &ThreadId, field: &str) -> String {
    format!(
        "a thread claims only for itself, not for {named}: start the worker with `claim_item` on `thread_create`, or let it claim the item; leaving `{field}` out claims it for you"
    )
}

/// The thread a claim puts on an item must see the item, whoever sends the
/// claim. A member, the hub or a routine naming a thread that may not see
/// it is told the thread may not hold it: that `NotAllowed` branch is the
/// live guard, which nothing before it checks. A thread claiming for itself
/// is told the item is not there (`NotFound`), but that branch is only a
/// backstop: `setting::guard` already answers so, more strictly
/// (`Viewer::sees_item`), before the reducer runs, so `apply` never reaches
/// it today; it is kept in case that guard's scope changes. That a thread of
/// a project claims its own project's items only, with any role or none, is
/// `may::pick_up`'s, checked next.
fn claimant_sees(ctx: &Ctx, row: &Thread, item: &Item) -> R<()> {
    if !Viewer::thread(ctx, row)?.sees_item(ctx, item)? {
        if ctx.actor.thread() == Some(&row.id) {
            return no(Rejected::NotFound { row: ctx::row_ref(item) });
        }
        return not_allowed("a thread claims only items it may see");
    }
    Ok(())
}

/// A thread of a project acts on its own project's items only: one of
/// another project, or outside projects, is not its to change, unless it
/// owes the item, holds its claim or is a helper of the thread that holds
/// it (as `fence` and `may_close_by_hand` let that helper through). A thread
/// outside projects (Home, or a Home thread's helper), a member and the hub
/// are not held to a project here (what a thread may see is
/// `setting::guard`'s, and a routine's run is checked by
/// `routine::may_act`). Checked after `fence`, so a stale run is still told
/// it is stale. Used by every command a thread changes an item with:
/// `item.hold`, `wait`, `rank`, `park`, `reopen`, `drop` and `move`,
/// `wait.add`/`remove`, `hold.set`/`release` and `wake.set`/`cancel` on an
/// item, and `item.close` with any proof but the holder's word on an item
/// that closes by hand (which `may_close_by_hand` weighs, in its own
/// words).
pub(crate) fn own_project(ctx: &Ctx, item: &Item, verb: &str) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(()) };
    if thread_owns(ctx, thread, item)? {
        return Ok(());
    }
    not_allowed(format!(
        "this item is not in this thread's project: a thread {verb} items of its own project only"
    ))
}

/// [`own_project`]'s test for a thread, as a yes or no: the thread owes
/// the item, holds its claim or helps the thread that holds it, or is
/// outside projects, or the item is of the thread's own project. A thread
/// whose row is gone is refused as `own_project` refuses it (not there).
fn thread_owns(ctx: &Ctx, thread: &ThreadId, item: &Item) -> R<bool> {
    if item.thread.as_ref() == Some(thread) {
        return Ok(true);
    }
    if let Some(claim) = &item.claim {
        if claim.thread == *thread || helps(ctx, thread, &claim.thread)? {
            return Ok(true);
        }
    }
    // Its project is its work's (`Reaching::own`): a helper outside
    // projects started under a project's thread is that project's, so it
    // changes no other project's item; only Home and a Home thread's
    // helper are outside projects here.
    let by: Thread = ctx.need(thread.as_str())?;
    let Some(own) = super::reach::reaching(ctx, &by)?.own.project else {
        return Ok(true);
    };
    // An item in no project owed by a thread is that thread's work's, read
    // the same way: a fellow helper of the same project's work changes it,
    // and no other project's thread or helper does.
    let theirs = item_work_project(ctx, item)?;
    Ok(theirs.as_ref() == Some(&own))
}

/// The project an item's work is in: its own project; else, for an item in
/// no project owed by a thread, that thread's work's (`Reaching::own`, so a
/// project-less helper's item is the project of the thread it helps); else
/// none (an item outside projects, or one whose owing thread is gone).
/// Read alike by [`thread_owns`] for changing an item and by
/// `may::pick_up` for claiming one.
pub(crate) fn item_work_project(ctx: &Ctx, item: &Item) -> R<Option<ProjectId>> {
    Ok(match (&item.project, &item.thread) {
        (Some(project), _) => Some(project.clone()),
        (None, Some(owner)) => match ctx.get::<Thread>(owner.as_str())? {
            Some(owner) => super::reach::reaching(ctx, &owner)?.own.project,
            None => None,
        },
        (None, None) => None,
    })
}

/// Whether a thing's report (`thing.report` with an event or a passed
/// check) closes `item` for its reporter, `actor` (`hub::reported`, by
/// `event.actor`): held to the project as `item.close` is. The same test
/// holds a new version's re-pin of a check pinned to a version, an event's
/// wake on the item and an event wait it resolves. (A new version still
/// reopens what the reporter sees on the thing's wall otherwise, quietly
/// when it may not change the item: see `hub::reported`.) A thread passes as
/// [`own_project`] lets it through (it owes the item, holds its claim or
/// helps the thread that holds it, is outside projects, or the item is of
/// its own project); a routine scoped to a project changes that project's
/// items only, as `routine::may_act` holds its `item.reopen`; a
/// workspace routine, a member, someone outside and the hub are not held to
/// a project here. What the reporter may see is `sight::Sight`'s, weighed
/// beside this, and a gone thread or routine sees nothing there. Never an
/// error: an item it may not change is passed over, as one it may not see.
pub(crate) fn reporter_owns(ctx: &Ctx, actor: &Actor, item: &Item) -> R<bool> {
    match actor {
        Actor::Thread { thread } => {
            if ctx.get::<Thread>(thread.as_str())?.is_none() {
                return Ok(false);
            }
            thread_owns(ctx, thread, item)
        }
        Actor::Routine { routine } => Ok(match ctx.get::<Routine>(routine.as_str())? {
            Some(row) => match &row.scope {
                Scope::Project { project } => item.project.as_ref() == Some(project),
                Scope::Workspace => true,
            },
            None => false,
        }),
        Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } | Actor::Page { .. } => Ok(true),
    }
}

/// Whether a thing's report (`thing.report` with an event) by `actor`
/// (`hub::reported`, by `event.actor`) may fire a wake on `target`, a
/// thread: [`reporter_owns`] for a thread. A thread wakes itself, a helper
/// under it or a thread it helps, and else only threads whose work is of
/// its own work's project (`Reaching::own`, as `item.close` reads a
/// thread's project); a thread outside projects (Home, or a Home thread's
/// helper) is not held to a project; a contact's conversation wakes none.
/// A routine scoped to a project wakes that project's threads only; a
/// workspace routine, a member, someone outside, the hub and a sidebar page
/// (as `reporter_owns` has it; a page sends no `thing.*` under
/// `SIDEBAR_PAGE_SENDS` today, and must be held to its page's project if
/// it ever does) are not held to a project. The thing's wall and the
/// reporter's sight are weighed beside this, and a gone thread or routine
/// wakes nothing. Never an error: a wake
/// it may not fire stays pending, as one across the wall does.
pub(crate) fn reporter_owns_thread(ctx: &Ctx, actor: &Actor, target: &Thread) -> R<bool> {
    match actor {
        Actor::Thread { thread } => {
            let Some(by) = ctx.get::<Thread>(thread.as_str())? else {
                return Ok(false);
            };
            if by.contact_conversation() {
                return Ok(false);
            }
            if *thread == target.id || helps(ctx, thread, &target.id)? || helps(ctx, &target.id, thread)? {
                return Ok(true);
            }
            let Some(own) = super::reach::reaching(ctx, &by)?.own.project else {
                return Ok(true);
            };
            Ok(super::reach::reaching(ctx, target)?.own.project.as_ref() == Some(&own))
        }
        Actor::Routine { routine } => Ok(match ctx.get::<Routine>(routine.as_str())? {
            Some(row) => match &row.scope {
                Scope::Project { project } => super::reach::reaching(ctx, target)?.own.project.as_ref() == Some(project),
                Scope::Workspace => true,
            },
            None => false,
        }),
        // As `reporter_owns`: a page acts for its member. A page sends no
        // `thing.*` today (`SIDEBAR_PAGE_SENDS`); one that ever does must be
        // held to its page's project first.
        Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } | Actor::Page { .. } => Ok(true),
    }
}

/// What must hold before a thread claims an item; when its lease lapses.
/// `field` is where the command names the thread, for a refusal.
fn claim_checks(ctx: &Ctx, item: &Item, thread: &ThreadId, field: &str, lease: Millis, by: ClaimBy) -> R<Millis> {
    let until = checked_lease_until(ctx, lease)?;
    if by == ClaimBy::Itself {
        if let Actor::Thread { thread: actor } = &ctx.actor {
            if actor != thread {
                return not_allowed(claims_for_itself(thread, field));
            }
        }
    }
    let row: Thread = ctx.need(thread.as_str())?;
    if row.state == ThreadState::Archived {
        return conflict("the thread is archived");
    }
    // A thread claims only an item it sees.
    claimant_sees(ctx, &row, item)?;
    // A thread claims only what its role picks up, whoever sends the claim:
    // its own project's items only, whatever its role's scope.
    may::pick_up(ctx, &row, item)?;
    // A paused or stopped project starts nothing that is not kept.
    if let Some(project) = hub::holding_back(ctx, item)? {
        return no(Rejected::ProjectHeld {
            project: project.id,
            state: project.state,
        });
    }
    Ok(until)
}

/// Who an item is held for, in words, for a refusal.
fn holder_in_words(ctx: &Ctx, holder: &Holder) -> R<String> {
    Ok(match holder {
        Holder::Agent { role: Some(role) } => {
            let name = ctx.get::<Role>(role.as_str())?.map_or_else(|| role.to_string(), |r| r.name);
            format!("the role `{name}`")
        }
        Holder::Agent { role: None } => "agents of any role".to_owned(),
        Holder::None => "no one".to_owned(),
        Holder::Member { .. } => "a member".to_owned(),
        Holder::Time { .. } => "a timer".to_owned(),
        Holder::Outside { .. } => "someone outside".to_owned(),
        Holder::System { .. } => "the system".to_owned(),
    })
}

/// A lane at its WIP limit starts nothing more, however the item is claimed
/// (Hive Check-In v2: `item.claim`, `thread.create {claim_item}`,
/// `item.file {claim}`): the item itself never counts against it.
fn check_lane_wip(ctx: &Ctx, item: &Item) -> R<()> {
    if let Some(full) = hub::lane_wip_full(ctx, item)? {
        return conflict(format!("{}: the project's lane limit holds it back until a claim in that lane ends", full.words()));
    }
    Ok(())
}

/// An item that waits on something still open gets no new worker started
/// on it (`thread.create {claim_item}`), as no dispatch pass starts it
/// (`hub::placeable`). A thread may still claim one for itself
/// (`item.claim`: work queued behind an overlap, or taken up before its
/// wait resolves), its live holder renews it, and `item.file {claim,
/// waits_on}` files a waiting item claimed. Checked after `claim_checks`,
/// so a caller who may not see the item is told it is not there first;
/// said without naming what it waits on.
fn check_open_waits(item: &Item) -> R<()> {
    if item.open_waits().next().is_some() {
        return conflict("the item waits on something still open; resolve or remove its open waits before claiming it");
    }
    Ok(())
}

/// Why a gated item is neither started nor claimed: said as it is by an
/// `item.batch`'s `dispatch`. `thread.create {claim_item}` and `item.claim`
/// lead with it, then say what it waits on ([`gated_refusal`]);
/// `item.file {claim}` leads with it, then says how to go on (file it
/// unclaimed, raise its gate ask, claim it once approved).
pub(crate) const GATED_CLAIM_REFUSED: &str = "the item takes a gated action: its ask goes first";

/// A gated item (its `gate` not yet lifted by an approval) gets no new
/// claim, however it is claimed, as no dispatch pass starts it
/// (`hub::auto_dispatch`, `Pass::dispatch`): its ask goes first. One whose
/// every gate an answered ask or an active standing approval lifts now is
/// ungated here, those approvals used ([`hub::lift_every_gate`]); one with
/// any gate left is refused with nothing written. Checked after
/// `claim_checks`, so a caller who may not see the item, or whose role may
/// not pick it up, is told that first; a live holder renewing or claiming
/// again is never held back.
fn check_gated(ctx: &mut Ctx, item: &mut Item, claimant: &ThreadId) -> R<()> {
    if !item.gate.is_empty() && !hub::lift_every_gate(ctx, item, Some(claimant))? {
        return conflict(gated_refusal(ctx, item, claimant)?);
    }
    Ok(())
}

/// The most gates a refused claim, or a refused wait on an ask
/// ([`hub::ask_answered_on_set`]), names; the rest are counted.
pub(crate) const GATES_NAMED: usize = 3;

/// Why `claimant` may not claim the gated `item` yet, and what to do: wait
/// on the open ask for one of the gates still to lift
/// ([`hub::unlifted_gates`]), or, with none, raise one. Only an ask the
/// caller and the claimant both see counts ([`Sight::sees_ask`]): one kept
/// from either (across a sealed wall, or in a conversation the assistant
/// holds from work) never tells of itself, so the refusal reads word for
/// word as with no ask open.
fn gated_refusal(ctx: &Ctx, item: &Item, claimant: &ThreadId) -> R<String> {
    let gates = hub::unlifted_gates(ctx, item, claimant)?;
    if gates.is_empty() {
        return Ok(GATED_CLAIM_REFUSED.to_owned());
    }
    let mut asks = ctx.list::<Ask>(crate::schema::OPEN_ASKS_OF_ITEM, &[Sql::Text(item.id.to_string())])?;
    asks.retain(|ask| gates.iter().any(|gate| hub::may_ask_for_gate(ask, gate)));
    if !asks.is_empty() {
        // The first raised of those seen, so a caller asking again is told
        // of the same one.
        asks.sort_by(|a, b| (a.raised.at, &a.id).cmp(&(b.raised.at, &b.id)));
        let caller = Sight::of(ctx, &ctx.actor)?;
        let claimant = Sight::of(ctx, &Actor::Thread { thread: claimant.clone() })?;
        for ask in &asks {
            if caller.sees_ask(ctx, ask)? && claimant.sees_ask(ctx, ask)? {
                return Ok(format!("{GATED_CLAIM_REFUSED} (waiting on open approval ask `{}`)", ask.id));
            }
        }
    }
    let mut named: Vec<String> = gates.iter().take(GATES_NAMED).map(|gate| hub::as_data(gate)).collect();
    if gates.len() > GATES_NAMED {
        named.push(format!("+{} more", gates.len() - GATES_NAMED));
    }
    Ok(format!("{GATED_CLAIM_REFUSED} (unlifted gates: {}; raise an approval ask with `ask_raise` naming this item and its `gate`)", named.join(", ")))
}

/// An item held for a member's go (an active hold that `Releases::Go`) is
/// claimed by no thread for itself until that hold is released, as only a
/// member clears it (`may_clear_go_hold`): its live holder renews it all
/// the same. A member who may give that go is told to release the hold
/// first (a claim never stands in for `hold.release`); anyone else is told
/// to wait, without naming the hold or the member. Checked after
/// `claim_checks`.
fn check_go_hold(ctx: &Ctx, item: &Item) -> R<()> {
    for wait in item.open_waits() {
        let WaitOn::Hold { hold } = &wait.on else { continue };
        if ctx
            .get::<Hold>(hold.as_str())?
            .is_some_and(|row| row.state == HoldState::Active && matches!(row.releases, Releases::Go { .. }))
        {
            if matches!(ctx.actor, Actor::Member { .. }) && may_clear_go_hold(ctx, &wait.on).is_ok() {
                return conflict("this item is held waiting for your go; release the hold first before claiming it");
            }
            return conflict("the item is held waiting for a member's go; wait for the hold to be released before claiming it");
        }
    }
    Ok(())
}

/// Said after who is placing an item ([`check_placing`]). A refused caller is
/// not woken when the placing ends, so it is told to move on, never to wait.
const PLACING_REFUSAL: &str = "is placing this item right now; do not retry this turn — claim a different item";

/// An item another Hive thread is placing mid-turn ([`hub::placing_active`])
/// is that thread's: no other thread starts a worker on it, hands it on,
/// parks it (`item.park`, which would clear the placing), sets or clears
/// its waits (`item.wait`, `wait.add`, `wait.remove`, a `hold.set` parking
/// it, a `hold.release` letting it go), nor (a Hive thread) claims it for
/// itself meanwhile, as no dispatch pass does (`Pass::dispatch`). The placing
/// thread itself and its helpers go on; a member, the hub, a routine or
/// anyone else not a thread is never held back by an agent's turn. The
/// refusal names the placing thread as [`placing_blocker_named`] does.
pub(crate) fn check_placing(ctx: &Ctx, item: &Item) -> R<()> {
    let Some(who) = placing_blocker_named(ctx, item)? else { return Ok(()) };
    conflict(format!("{who} {PLACING_REFUSAL}"))
}

/// Who holds the acting thread back from an item placed mid-turn
/// ([`placing_blocker`]), if anyone, in the words a refusal may say: the
/// placing thread's id only to a caller that sees it
/// ([`Sight::sees_thread_row`]). One kept from it by a sealed wall, or by
/// the assistant's own conversations, is told only that there is one. The
/// one answer `check_placing` and an `item.batch`'s `dispatch` and `hold`
/// give alike.
pub(crate) fn placing_blocker_named(ctx: &Ctx, item: &Item) -> R<Option<String>> {
    let Some(placing) = placing_blocker(ctx, item)? else { return Ok(None) };
    Ok(Some(if caller_sees_thread(ctx, &placing)? { placing.to_string() } else { "another Hive thread".to_owned() }))
}

/// Whether a refusal may name `thread` to the caller: one it sees
/// ([`Sight::sees_thread_row`]), as its reads of an item's row name one.
/// The member and the hub are told every one; a thread or a routine, none
/// across a sealed wall, held by the assistant from it, or gone. The one
/// exception: a helper claiming or renewing as itself, by name or with
/// `thread` left out, is told its parent's id, seen or not
/// ([`covered_by_parent`], [`renew`]), as it renews the claim by naming it.
fn caller_sees_thread(ctx: &Ctx, thread: &ThreadId) -> R<bool> {
    let sight = Sight::of(ctx, &ctx.actor)?;
    match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => sight.sees_thread_row(ctx, &row),
        None => Ok(matches!(sight, Sight::All)),
    }
}

/// Who holds a claim, in the words a refusal may say: the thread's id only
/// to a caller that sees it ([`caller_sees_thread`]), else only that one
/// does.
fn claim_holder_named(ctx: &Ctx, claim: &Claim) -> R<String> {
    Ok(if caller_sees_thread(ctx, &claim.thread)? { claim.thread.to_string() } else { ANOTHER_THREAD.to_owned() })
}

/// What a refusal, or an item's focus (`hub::item_focus`), calls a claim's
/// holder its reader does not see.
pub(crate) const ANOTHER_THREAD: &str = "another thread";

/// The Hive thread placing an item mid-turn ([`hub::placing_active`]) that
/// holds the acting thread back, if one does: never the acting thread
/// itself nor one it helps, and never anyone not a thread (a member, the
/// hub, a routine). Its id is unchecked: a refusal says
/// [`placing_blocker_named`].
fn placing_blocker(ctx: &Ctx, item: &Item) -> R<Option<ThreadId>> {
    let Actor::Thread { thread: actor } = &ctx.actor else { return Ok(None) };
    let Some(placing) = &item.placing else { return Ok(None) };
    if actor != placing && !helps(ctx, actor, placing)? && hub::placing_active(ctx, item)? {
        return Ok(Some(placing.clone()));
    }
    Ok(None)
}

/// How the refusal of a helper claiming an item `parent`, which it works
/// under, holds the live claim of begins (`claim_core`). The hub answers a
/// helper's own `item_claim` refused so as covered already
/// (`pill_hub::refused_calls`): refused, it wrote nothing.
pub fn covered_by_parent(parent: &ThreadId) -> String {
    format!("this thread's parent {parent} already holds the live claim until ")
}

/// The one claim both `item.claim` and `thread.create` with `claim_item`
/// make: the same checks, in the same order, and the same writes.
/// `expected`: the role the item must be held for.
fn claim_core(
    ctx: &mut Ctx,
    mut item: Item,
    thread: &ThreadId,
    lease: Millis,
    by: ClaimBy,
    expected: Option<&RoleId>,
) -> R<()> {
    if let Some(outcome) = &item.outcome {
        hub::works_on(ctx, outcome, "claiming its items")?;
    }
    if item.state == ItemState::Later {
        return conflict(format!("the item is later (parked): {LATER_BROUGHT_BACK}"));
    }
    if item.state != ItemState::Open {
        return conflict(format!("the item is {}", item.state.as_str()));
    }
    if let Some(expected) = expected {
        if !matches!(&item.holder, Holder::Agent { role: Some(actual) } if actual == expected) {
            let want = holder_in_words(ctx, &Holder::Agent { role: Some(expected.clone()) })?;
            let have = holder_in_words(ctx, &item.holder)?;
            return conflict(format!("the item is held for {have}, not {want}"));
        }
    }
    let mut took_over = None;
    match (&item.holder, &item.claim) {
        (Holder::None | Holder::Agent { .. }, None) => {}
        (Holder::None | Holder::Agent { .. }, Some(claim))
            if claim.thread == *thread || claim.lease_until <= ctx.now =>
        {
            if claim.thread != *thread {
                took_over = Some(claim.thread.clone());
            }
        }
        (Holder::None | Holder::Agent { .. }, Some(claim)) => {
            // The holder, or a helper under it, asking for its own live
            // claim again is told how to work under it, not that someone
            // else holds the item.
            if let Some(actor) = ctx.actor.thread() {
                if *actor == claim.thread {
                    return conflict(format!(
                        "this thread already holds the live claim until {}; start the helper without `claim_item`: a helper works under its parent's claim and renews it with `item_renew`",
                        claim.lease_until
                    ));
                }
                if helps(ctx, actor, &claim.thread)? {
                    return conflict(format!(
                        "{}{}; work under its claim instead of claiming again, renewing it with `item_renew` naming `thread: {}`",
                        covered_by_parent(&claim.thread),
                        claim.lease_until,
                        claim.thread
                    ));
                }
            }
            return claim_conflict(ctx, &item, claim);
        }
        (other, _) => {
            return conflict(format!(
                "it is held by {}; its holder hands it over with `item_hold`",
                other.kind()
            ));
        }
    }
    let asked_until = claim_checks(ctx, &item, thread, "thread", lease, by)?;
    needs_place(ctx, &item, thread)?;
    task_reaches(ctx, &item, thread, by)?;
    // A claim its own thread holds live already starts nothing new: kept
    // even past a lane limit lowered since.
    let live_own = matches!(&item.claim, Some(claim) if claim.thread == *thread && claim.lease_until > ctx.now);
    if !live_own {
        check_lane_wip(ctx, &item)?;
        match by {
            ClaimBy::Starter => {
                check_open_waits(&item)?;
                check_gated(ctx, &mut item, thread)?;
                check_placing(ctx, &item)?;
            }
            ClaimBy::Itself => {
                check_go_hold(ctx, &item)?;
                check_gated(ctx, &mut item, thread)?;
                // A rival Hive thread claiming for itself would clear the
                // placing thread's reservation and hand the item on past
                // it: refused alike. A worker claiming for itself goes on.
                if is_project_hive(ctx, &item, thread)? {
                    check_placing(ctx, &item)?;
                }
            }
        }
    }
    item.holder = for_agents(&item.holder);
    // Claimed again for its live holder (by a member or the hub; the
    // holder's own `item.claim` renews in `claim`), it is renewed, not
    // claimed anew: the same claim, epoch and all, so the holder's later
    // word on the item is never fenced off as a stale run's. Its lease is
    // never shortened, and, as a claim does, it clears the item's wait for
    // a place and its stuck note.
    if live_own {
        if item.fenced.as_ref().is_some_and(|f| f.thread == *thread) {
            item.fenced = None;
        }
        item.placing = None;
        item.cut_hold = false;
        item.stuck = None;
        return renew_tail(ctx, item, thread, asked_until, true);
    }
    // The run whose lease lapsed and was taken over is fenced off: what it
    // says of the item later is refused.
    if let (Some(from), Some(old)) = (&took_over, &item.claim) {
        item.fenced = Some(Fenced { thread: from.clone(), epoch: old.epoch, why: "its lease lapsed and another thread took the item".into(), tried: Vec::new() });
    }
    // Its lease lapsed before the hub's own sweep ended it: it ran out of
    // time all the same.
    if let Some(from) = &took_over {
        if let Some(old) = &item.claim {
            let claimed_at = old.claimed_at;
            hub::note_past_claim(ctx, &mut item, from, claimed_at, ClaimEndReason::TimedOut);
        }
    }
    if item.fenced.as_ref().is_some_and(|f| f.thread == *thread) {
        item.fenced = None;
    }
    item.claim = Some(Claim::new(thread.clone(), asked_until, ctx.rev.0, ctx.now));
    item.placing = None;
    item.cut_hold = false;
    item.stuck = None;
    // The note it was handed on with is its claimer's now (told in its
    // first message): no longer what holds it back.
    item.held_note = None;
    // Whose doing the worker started on it is: whoever starts it now, a
    // routine's run's or none (invariant 9), as `item.batch` says it, so a
    // lapse or a failure of a clean worker is never told as an old run's.
    // A thread claiming for itself leaves it: that never launders what a
    // run filed.
    if by == ClaimBy::Starter {
        item.from_routine = super::routine::routine_mark(ctx, &ctx.actor.clone())?;
    }
    ctx.put_item(&mut item)?;
    ctx.emit(
        EventKind::ItemClaimed,
        ctx::row_ref(&item),
        json!({ "thread": thread, "lease_until": asked_until, "took_over_from": took_over }),
    );
    // The thread whose lapsed lease was taken over hears of it while it
    // is still at work.
    if let Some(from) = &took_over {
        hub::notify_claim_revoked(ctx, &item, from, "its lease lapsed and another thread took the item")?;
    }
    Ok(())
}

/// HM-3: another thread's live claim, said whole so the caller stops: who
/// holds it, whether that thread runs, idles or is parked, whether the hub
/// started it for the item (`auto`) or someone else did (`manual`), when
/// its lease ends, and that it is not to be retried. A caller that does not
/// see that thread ([`caller_sees_thread`]) is told only that one holds it,
/// until when, and not to retry: not who, nor what it is doing.
fn claim_conflict<T>(ctx: &Ctx, item: &Item, claim: &Claim) -> R<T> {
    if !caller_sees_thread(ctx, &claim.thread)? {
        return conflict(format!(
            "{} is claimed by {ANOTHER_THREAD} until {}. Do not retry; take another item",
            item.id, claim.lease_until
        ));
    }
    let holder = ctx.get::<Thread>(claim.thread.as_str())?;
    let holder_state = match holder.as_ref().map(|t| &t.state) {
        Some(ThreadState::Running | ThreadState::Queued) => ClaimHolderState::Running,
        Some(ThreadState::Parked | ThreadState::Archived) => ClaimHolderState::Parked,
        Some(ThreadState::Warm | ThreadState::Asleep) | None => ClaimHolderState::Idle,
    };
    // `auto` only when the hub started the holder for this very item: a
    // dispatched worker that claimed another item by hand holds it `manual`.
    let dispatched = if holder.as_ref().is_some_and(|t| {
        t.origin.is_dispatched_worker()
            && matches!(t.origin.hub_scope(), Some(ReactionScope::Item { item: scoped }) if *scoped == item.id)
    }) {
        ClaimDispatch::Auto
    } else {
        ClaimDispatch::Manual
    };
    no(Rejected::claim_conflict(item.id.clone(), claim.thread.clone(), holder_state, dispatched, claim.lease_until))
}

/// A claim is held by at most one thread, and a lapsed lease is never
/// honoured: whoever claims after it lapsed takes the item. The thread that
/// holds the live claim claiming it again keeps it: its lease is refreshed
/// (never shortened) and its claim, epoch and all, is the same one.
pub(crate) fn claim(ctx: &mut Ctx, a: &ItemClaim) -> R<Output> {
    let thread = claimant(ctx, a.thread.as_ref(), "thread", "claim it for")?;
    let mut item: Item = ctx.need(a.item.as_str())?;
    let held_by_caller = item.state == ItemState::Open
        && ctx.actor.thread() == Some(&thread)
        && item.claim.as_ref().is_some_and(|claim| claim.thread == thread && claim.lease_until > ctx.now);
    if held_by_caller {
        // Claiming again takes up the item's outcome as a first claim does:
        // one handed to a keeper since links this thread to it now.
        if let Some(outcome) = &item.outcome {
            hub::works_on(ctx, outcome, "claiming its items")?;
        }
        let asked_until = checked_lease_until(ctx, a.lease)?;
        // As a renewal: a claim its role no longer picks up runs to its
        // lease and no further.
        let holder: Thread = ctx.need(thread.as_str())?;
        may::pick_up(ctx, &holder, &item)?;
        // As a claim: claiming again clears the item's wait for a place
        // and its stuck note, as a first claim does (a bare `item_renew`
        // keeps both: a heartbeat does not un-stick an item).
        item.placing = None;
        item.cut_hold = false;
        item.stuck = None;
        renew_tail(ctx, item, &thread, asked_until, true)?;
        return Ok(Output::Done);
    }
    // A live claim claimed again for its holder is a renewal: told already.
    let live = item.claim.as_ref().is_some_and(|claim| claim.thread == thread && claim.lease_until > ctx.now);
    claim_core(ctx, item, &thread, a.lease, ClaimBy::Itself, None)?;
    if !live {
        let item: Item = ctx.need(a.item.as_str())?;
        tell_claimer(ctx, &item, &thread)?;
    }
    Ok(Output::Done)
}

/// Tells `thread`, which just claimed `item` for itself, of the standing
/// approvals that lifted its gates, and their terms, as a worker started on
/// it reads them in its first message; nothing where none did.
fn tell_claimer(ctx: &mut Ctx, item: &Item, thread: &ThreadId) -> R<()> {
    match hub::standing_approvals_block(ctx, item, thread)? {
        Some(note) => hub::tell_standing_approvals(ctx, thread, &note),
        None => Ok(()),
    }
}

/// `thread.create` with `claim_item`: the thread just made claims the item
/// in the same revision, sent by its starter. Every check of `item.claim`
/// holds but the one that a thread claims for itself; the item must be in
/// the thread's project, and, with `expected_holder_role`, held for that
/// role. Any refusal refuses the whole create.
pub(crate) fn claim_for_new_thread(
    ctx: &mut Ctx,
    item_id: &ItemId,
    thread: &ThreadId,
    lease: Millis,
    expected_holder_role: Option<&RoleId>,
) -> R<()> {
    // A bad lease is refused as such, whoever holds the item.
    checked_lease_until(ctx, lease)?;
    let item: Item = ctx.need(item_id.as_str())?;
    let row: Thread = ctx.need(thread.as_str())?;
    if row.project != item.project {
        // An item a sealed compartment keeps from its starter is not there
        // for it: refused as a missing one is, so nothing tells them apart.
        if let (Actor::Thread { thread: by }, Some(project)) = (&ctx.actor, &item.project) {
            if let Some(by) = ctx.get::<Thread>(by.as_str())? {
                let work = super::reach::of_work(ctx, Some(project))?;
                if work.sealed() && !sees_thread(&super::reach::reaching(ctx, &by)?, &work) {
                    return no(Rejected::NotFound { row: ctx::row_ref(&item) });
                }
            }
        }
        return not_allowed("a thread claims items of its own project only");
    }
    claim_core(ctx, item, thread, lease, ClaimBy::Starter, expected_holder_role)
}

pub(crate) fn renew(ctx: &mut Ctx, a: &ItemClaim) -> R<Output> {
    let renewed = claimant(ctx, a.thread.as_ref(), "thread", "renew the claim of")?;
    let mut item: Item = ctx.need(a.item.as_str())?;
    let lease_until = checked_lease_until(ctx, a.lease)?;
    if let Actor::Thread { thread } = &ctx.actor {
        // A thread that neither holds the claim nor helps its holder is
        // told so once, named or left out, so it does not retry the other.
        if let Some(claim) = &item.claim {
            if *thread != claim.thread && !helps(ctx, thread, &claim.thread)? {
                let who = if caller_sees_thread(ctx, &claim.thread)? {
                    format!("{}, which holds the claim,", claim.thread)
                } else {
                    "the thread that holds the claim".to_owned()
                };
                return not_allowed(format!(
                    "only {who} or its helper renews it; naming a thread or leaving `thread` out does not change that"
                ));
            }
        }
        if *thread != renewed && !helps(ctx, thread, &renewed)? {
            return not_allowed("a thread renews its own claim (leave `thread` out), or its parent's as its helper");
        }
    }
    let Some(claim) = &mut item.claim else {
        return conflict(unclaimed_for(&item, &renewed));
    };
    if claim.thread != renewed {
        // A helper that left `thread` out, or named itself, renews its own
        // claim, which it has not: it names its parent, the claim's holder.
        // Told its id whether it sees it or not, as [`covered_by_parent`]
        // tells it: it cannot name it otherwise.
        if ctx.actor.thread() == Some(&renewed) && helps(ctx, &renewed, &claim.thread)? {
            return conflict(format!("{} holds the claim; a helper renews it by naming it in `thread`", claim.thread));
        }
        return conflict(format!("{} holds the claim", claim_holder_named(ctx, claim)?));
    }
    if claim.lease_until <= ctx.now {
        return conflict(format!(
            "the lease lapsed at {}; a lapsed lease is never honoured",
            claim.lease_until
        ));
    }
    // A claim its role no longer picks up runs to its lease and no further.
    let holder: Thread = ctx.need(renewed.as_str())?;
    may::pick_up(ctx, &holder, &item)?;
    // The hub's renewal (a keepalive while its thread waits: on a limit or
    // an overload, on a job whose end wakes it, on its role's room) is no
    // word from the holder: its lease runs on, its idle marks stay.
    let touch = !matches!(ctx.actor, Actor::Hub);
    renew_tail(ctx, item, &renewed, lease_until, touch)?;
    Ok(Output::Done)
}

/// Why `renewed` cannot renew `item`, which has no claim. An item no
/// longer open (closed, dropped or parked for later) says so, with how
/// its own last claim ended, and never asks it to claim the item again.
/// An open one names its own last claim's end, when and how it ended
/// (fenced off, timed out, released, stopped or finished), so it knows to
/// claim the item again. Anything else (never claimed, or last held by
/// another thread) says only that, naming nothing of another thread's
/// claim.
fn unclaimed_for(item: &Item, renewed: &ThreadId) -> String {
    let own = item.past_claims.last().filter(|last| last.thread == *renewed);
    let how = |reason: ClaimEndReason| match reason {
        ClaimEndReason::TimedOut => "timed out",
        ClaimEndReason::HandedBack => "was released",
        ClaimEndReason::Stopped => "was stopped",
        ClaimEndReason::Finished => "finished",
    };
    if item.state != ItemState::Open {
        let state = item.state.as_str();
        let ended = own.map(|last| format!("your previous claim {} at {}", how(last.ended_how), last.ended_at));
        // Parked for later: said as `claim_core` says it, with who brings
        // it back.
        return match (item.state, ended) {
            (ItemState::Later, Some(ended)) => format!("the item is later (parked; {ended}): {LATER_BROUGHT_BACK}"),
            (ItemState::Later, None) => format!("the item is later (parked): {LATER_BROUGHT_BACK}"),
            (_, Some(ended)) => format!("the item is {state} ({ended})"),
            (_, None) => format!("the item is {state}"),
        };
    }
    let Some(last) = own else {
        return "the item is not claimed".into();
    };
    if let Some(fenced) = item.fenced.as_ref().filter(|fenced| fenced.thread == *renewed) {
        return format!(
            "the item is not claimed (your previous claim ended at {}: {}; reclaim with `item_claim` if you are resuming work)",
            last.ended_at, fenced.why
        );
    }
    if last.ended_how == ClaimEndReason::Finished {
        return format!("the item is not claimed (your previous claim finished at {})", last.ended_at);
    }
    format!(
        "the item is not claimed (your previous claim {} at {}; reclaim with `item_claim` if you are resuming work)",
        how(last.ended_how),
        last.ended_at
    )
}

/// The tail every renewal shares, `item.renew`, the holder's own
/// `item.claim` and `item.claim` by a member or the hub for the live
/// holder alike: the lease refreshed, written and told, its epoch kept.
/// `asked_until`: when the renewal asks the lease to end. `touch`: the
/// claim is touched too (activity: idle from now, its nudge and stalled
/// count cleared); the hub's own `item.renew` keepalive, and its renewal for
/// a thread blocked on an ask (`hub::lapse_leases`), are not, leaving
/// `active_at`, `nudged_at` and `idle_check_ins` as they were.
pub(crate) fn renew_tail(ctx: &mut Ctx, mut item: Item, thread: &ThreadId, asked_until: Millis, touch: bool) -> R<()> {
    let Some(claim) = &mut item.claim else {
        return conflict("the item is not claimed");
    };
    // A renewal never shortens the lease it renews: one that names less
    // time than is left (or leaves `lease` out, 30 minutes) keeps the
    // claim's own end.
    let lease_until = claim.lease_until.max(asked_until);
    claim.lease_until = lease_until;
    // A renewal is activity: the claim is idle from now, nudged again
    // only after another stretch idle.
    if touch {
        claim.touched(ctx.now);
    }
    ctx.put_item(&mut item)?;
    ctx.emit(
        EventKind::ItemRenewed,
        ctx::row_ref(&item),
        json!({ "thread": thread, "lease_until": lease_until }),
    );
    Ok(())
}

/// Whether a thread is a helper of another, directly or through helpers:
/// a helper working its parent's item keeps the parent's claim alive.
fn helps(ctx: &Ctx, helper: &ThreadId, parent: &ThreadId) -> R<bool> {
    let mut at = helper.clone();
    for _ in 0..8 {
        let Some(row) = ctx.get::<Thread>(at.as_str())? else {
            return Ok(false);
        };
        match row.parent {
            Some(under) if under.parent_as == ParentAs::Helper => {
                if under.thread == *parent {
                    return Ok(true);
                }
                at = under.thread;
            }
            _ => return Ok(false),
        }
    }
    Ok(false)
}

pub(crate) fn release(ctx: &mut Ctx, a: &ItemRelease) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    // A closed or dropped item says so first, as `hold` and `close` do.
    owed(&item)?;
    let Some(claim) = item.claim.clone() else {
        // Most often a handoff that already ran `item.hold`, which clears
        // the claim itself: say so, so the caller stops there.
        return conflict("the item is not claimed; `item_hold` already clears any claim, so no `item_release` is needed after it");
    };
    if let Actor::Thread { thread } = &ctx.actor {
        if *thread != claim.thread {
            // After a hand-on the hub may already have started another
            // thread on it (auto-dispatch), so this claim is that thread's.
            return not_allowed("only the thread that holds a claim, or a member, releases it; if you handed it on with `item_hold`, that already cleared your claim");
        }
    }
    hub::clear_claim(ctx, &mut item, ClaimEndReason::HandedBack);
    item.stuck = None;
    item.held_note = None;
    ctx.put_item(&mut item)?;
    ctx.emit(
        EventKind::ItemReleased,
        ctx::row_ref(&item),
        json!({ "thread": claim.thread, "note": a.note }),
    );
    Ok(Output::Done)
}

/// Whether the caller may hand an item on at all (`item.hold`), whoever to:
/// it is still owed, the caller is no stale run of it, it is of the
/// caller's project, and no other Hive thread is placing it. What `item.hold`
/// itself holds a caller to first, and what [`may_close_by_hand`] asks
/// before it points a Hive there.
fn may_hand_on(ctx: &Ctx, item: &Item, epoch: Option<u64>) -> R<()> {
    owed(item)?;
    // A run that no longer holds it hands nobody's work on.
    fence(ctx, item, epoch)?;
    own_project(ctx, item, "hands on")?;
    check_placing(ctx, item)
}

pub(crate) fn hold(ctx: &mut Ctx, a: &ItemHold) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    may_hand_on(ctx, &item, a.epoch)?;
    holder_exists(ctx, &a.holder, item.project.as_ref())?;
    // Letting the hub start it again is Hive's or the member's alone. A
    // worker that asks for it hands the item on as if it had left
    // `auto_dispatch` out (never turned on, its count of starts never
    // reset, nor turned off), and its answer says so
    // (`auto_dispatch_ignored` in the event). Anyone else is refused, a
    // routine and a Hive whose role only reads among them.
    let (hive_or_member, worker_asks) = match &ctx.actor {
        Actor::Member { .. } => (true, false),
        Actor::Thread { thread } => (is_project_hive(ctx, &item, thread)?, !has_hive_role(ctx, &item, thread)?),
        _ => (false, false),
    };
    let auto_dispatch_ignored = a.auto_dispatch == Some(true) && worker_asks;
    if a.auto_dispatch == Some(true) && !hive_or_member && !worker_asks {
        return not_allowed("only the project's Hive or the member lets the hub start an item again; leave `auto_dispatch` out, or pass false");
    }
    let auto_dispatch = if auto_dispatch_ignored { None } else { a.auto_dispatch };
    // A one-off target for the thread that takes it next: set, cleared, or
    // (neither named) kept as it is.
    if a.target.is_some() && a.clear_target {
        return invalid("name `target` or `clear_target`, not both");
    }
    // Bounded as `item.batch` bounds its `note`.
    if a.note.as_ref().is_some_and(|n| n.chars().count() > hub::HOLD_NOTE_CHARS_MOST) {
        return invalid(format!("`note` is at most {} characters", hub::HOLD_NOTE_CHARS_MOST));
    }
    if let Some(target) = &a.target {
        super::targets::check_task_target(ctx, item.project.as_ref(), target)?;
    }
    // From inside an Isolated VM, work handed to an agent runs in one: by
    // the target it ends with, else its new role's, its project's or the
    // workspace's (never cleared, nor handed to a role, out of the VM).
    if matches!(a.holder, Holder::Agent { .. }) {
        let then = match (&a.target, a.clear_target) {
            (Some(target), _) => Some(target),
            (None, true) => None,
            (None, false) => item.target.as_ref(),
        };
        // A task that must run at a machine's place runs on that machine,
        // never in a VM: refused so too.
        let role = super::targets::role_of_holder(&a.holder);
        for resolved in hub::place_targets(ctx, &item, role, then)? {
            super::targets::work_held_to_vm(ctx, item.project.as_ref(), role, resolved.as_ref())?;
        }
        // Where the task already says it runs is its hander's word now: held
        // to it as one it names.
        // One only handed back is not held up; the start is weighed again.
        if auto_dispatch == Some(true) {
            super::targets::task_places_ok(ctx, &item, role, then)?;
        }
    } else if a.clear_target && item.target.is_some() && super::targets::actor_in_isolated_vm(ctx)? {
        return not_allowed(super::targets::VM_CONFINED);
    }
    // Who hands it on: a worker of the project (a thread not its Hive), and
    // that worker's role.
    let worker: Option<Option<RoleId>> = match &ctx.actor {
        Actor::Thread { thread } if !is_project_hive(ctx, &item, thread)? => Some(ctx.need::<Thread>(thread.as_str())?.role),
        _ => None,
    };
    // Parking and holds until a time are its project's Hive's: only a wake
    // firing ends either. A worker handing on a time-held item would end
    // the hold early, and one holding a parked item until a time would set
    // a wake that brings it back early (`run::project_worker`, as
    // `wake.set` and `wake.cancel` hold it).
    if super::run::project_worker(ctx)? {
        if matches!(item.holder, Holder::Time { .. }) {
            return not_allowed("a time-held item is handed on by the project's Hive, not a worker");
        }
        if item.state == ItemState::Later && matches!(a.holder, Holder::Time { .. }) {
            return not_allowed("a parked item is held until a time by the project's Hive, not a worker");
        }
    }
    // Another thread's claim (not the caller's own, nor its parent's for a
    // helper) that this hand-on would clear.
    let other_claim = match (&item.claim, &ctx.actor) {
        (None, _) => None,
        (Some(claim), Actor::Thread { thread }) if *thread == claim.thread || helps(ctx, thread, &claim.thread)? => None,
        (Some(claim), _) => Some(claim.clone()),
    };
    // The project's Hive never hands on a claim out from under a thread at
    // work on it, set to be woken, or just started on it, nor one its
    // check-in does not govern (as `item.batch`'s reclaim refuses both): a
    // claim it may take is one whose thread is idle, parked, archived or
    // gone. The member's word stands over any.
    if let (Some(claim), Actor::Thread { thread: by }) = (&other_claim, &ctx.actor) {
        if is_project_hive(ctx, &item, by)? {
            if let Some(holder) = ctx.get::<Thread>(claim.thread.as_str())? {
                // Governed by the project's check-in and seen by this Hive
                // thread, as `item.batch`'s reclaim reads it, before
                // anything of the holder is said; a thread gone is no one's.
                let governed = match &item.project {
                    Some(project) => crate::check_in_ops::claim_governed_by_project(ctx, project, &item, &holder)?,
                    None => true,
                };
                let caller: Thread = ctx.need(by.as_str())?;
                if !governed || !Viewer::thread(ctx, &caller)?.sees_other(ctx, &holder)? {
                    return conflict("its claim is held from another project or across a wall and runs to its lease");
                }
                if let Some(work) = crate::check_in_ops::claim_kept_by(ctx, &item, &holder)? {
                    let first = match work {
                        crate::check_in_ops::ActiveWork::WakeToCome => crate::check_in_ops::WAKE_TO_COME_FIRST,
                        _ => "stop it first, or let it finish, then hand it on",
                    };
                    return conflict(format!("{} holds a live claim on it and {} now: {first}", holder.id, work.words()));
                }
                if let Some(opening) = hub::opening_comes(ctx, &holder)? {
                    return conflict(crate::check_in_ops::opening_comes_words(&holder.id, opening));
                }
            }
        }
    }
    // Its handoff for this round: a board message the caller and the role
    // it goes to may both read (`handoff::resolve`); none passed clears the
    // last round's, so no worker is told a stale one.
    let to = match &a.holder {
        Holder::Agent { role } => Some(crate::handoff::Recipient::ToBe { thread: None, role: role.clone() }),
        _ => None,
    };
    let handoff = crate::handoff::resolve(ctx.conn, item.project.as_ref(), &ctx.actor, to.as_ref(), a.handoff.as_ref(), a.handoff_post)?;
    let from = item.holder.clone();
    // A claim it clears is said in its event: a check-in that took work
    // back from a thread is scored for it (`check_in::done_by`).
    let cleared = hub::end_claim(ctx, &mut item, ClaimEndReason::HandedBack);
    // Another thread's claim handed on fences that thread off: what it says
    // of the item later is refused until it claims it again. A thread (or
    // its helper) handing on its own claim is never fenced.
    let revoked = match (&other_claim, &cleared) {
        (Some(_), Some(cleared)) => {
            let why = match a.note.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(note) => format!("handed on by `item_hold`: {}", crate::check_in::cut(note, 160)),
                None => "handed on by `item_hold`".to_owned(),
            };
            let tried = super::targets::thread_runs_at(ctx, &cleared.thread)?;
            item.fenced = Some(Fenced { thread: cleared.thread.clone(), epoch: cleared.epoch, why: why.clone(), tried });
            Some((cleared.thread.clone(), why))
        }
        _ => None,
    };
    item.placing = None;
    item.cut_hold = false;
    item.holder = a.holder.clone();
    let target_was = item.target.clone();
    if let Some(target) = &a.target {
        item.target = Some(target.clone());
    } else if a.clear_target {
        item.target = None;
    }
    let target_changed = item.target != target_was;
    // Whose doing the next worker started on it is: whoever handed it on
    // last, a routine's run's or none (invariant 9); and whose work it is.
    item.from_routine = super::routine::routine_mark(ctx, &ctx.actor.clone())?;
    // The note and handoff are the caller's; the words it was filed with
    // stay whose they were.
    item.local_key |= super::direct::by_local_key(ctx)?;
    item_placed_by_caller(ctx, &mut item);
    item.handoff = handoff;
    if auto_dispatch == Some(true) {
        item.auto_dispatch = true;
        item.auto_dispatches = 0;
    }
    if let Holder::Time { until } = &a.holder {
        hub::add_wake(
            ctx,
            None,
            WakeTarget::Item {
                item: item.id.clone(),
            },
            Some(*until),
            None,
        )?;
        item.wake_due = hub::wake_due_of(ctx, &item.id)?;
    }
    item.stuck = None;
    item.held_note = hub::note_kept(a.note.as_deref());
    ctx.put_item(&mut item)?;
    // An item whose gated ask was approved before the hub cleared gates on
    // an answer is ungated now, so the hub may start it once it is handed
    // on.
    hub::sync_satisfied_gates(ctx, &mut item)?;
    // Turned off by hand: said so (`item.auto_dispatch_off`).
    if auto_dispatch == Some(false) {
        hub::auto_dispatch_off(ctx, &mut item, "turned off as it was handed on")?;
    }
    // No item goes round and round between workers: one handed back to the
    // worker's own role (or to the role it was already held for), or handed
    // on once the hub has started it as often as it may, is Hive's to place
    // from now on, and Hive is told why (a routine's run's is left to the
    // project's own check-in where that would take it:
    // `hub::delegate_routine_placement`).
    if let (Some(role), Holder::Agent { role: Some(to) }) = (&worker, &a.holder) {
        let back = role.as_ref() == Some(to) || matches!(&from, Holder::Agent { role: Some(was) } if was == to);
        let runs = item.round.saturating_add(item.helper_runs).saturating_add(item.auto_dispatches);
        let why = if back {
            Some("it was handed back to the same role")
        } else if item.auto_dispatches >= MAX_AUTO_DISPATCHES {
            Some("the hub has started it as often as it may")
        } else if item.max_runs.is_some_and(|most| runs >= most) {
            Some("it has run as often as its step allows")
        } else {
            None
        };
        if let (Some(why), true) = (why, item.auto_dispatch) {
            hub::auto_dispatch_off(ctx, &mut item, why)?;
            // Only work its project's work sees is named to Hive: a
            // straddler's, whose owing thread moved behind a sealed wall,
            // is turned off all the same but never told by title and id.
            if let Some(project) = item.project.clone() {
                if hub::seen_by_project_work(ctx, &project, &item, &mut None)? && !hub::delegate_routine_placement(ctx, &project, &item)? {
                    hub::tell_hive(ctx, &project, ctx::row_ref(&item), &format!("Handed on, for Hive to place: {} (`{}`): {why}", item.title, item.id))?;
                }
            }
        }
    }
    // Its `auto_dispatch` as it stands once handed on (as `item.filed`
    // says it), never only what was asked: one left as it was, or turned
    // off for going round, says so, and a check-in's scorecard never counts
    // a hold the hub will not start as placed.
    let mut said = json!({ "from": from, "to": a.holder, "note": a.note, "auto_dispatch": item.auto_dispatch, "cleared": cleared, "has_handoff": item.handoff.is_some(), "handoff_post": a.handoff_post });
    if auto_dispatch_ignored {
        said["auto_dispatch_ignored"] = json!(true);
    }
    ctx.emit(EventKind::ItemHeld, ctx::row_ref(&item), said);
    if let Some((thread, why)) = &revoked {
        hub::notify_claim_revoked(ctx, &item, thread, why)?;
    }
    if target_changed {
        ctx.emit(EventKind::ItemTargetSet, ctx::row_ref(&item), json!({ "target": item.target, "was": target_was }));
    }
    hub::plan_changed(ctx, &item, "held", a.note.as_deref())?;
    Ok(Output::Done)
}

pub(crate) fn wait(ctx: &mut Ctx, a: &ItemWait) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    owed(&item)?;
    own_project(ctx, &item, "sets waits on")?;
    // Another Hive thread placing it mid-turn keeps its waits as it set
    // them: a rival dropping them would leave the item free to start once
    // that turn ends.
    check_placing(ctx, &item)?;
    // A replace drops every open wait not in `on`: one on a hold that waits
    // for a member's go is the member's to clear, checked before anything
    // changes so a refusal leaves the item and its wakes as they were.
    if a.replace {
        for wait in item.open_waits() {
            if !a.on.iter().any(|keep| keep.on == wait.on) {
                may_clear_go_hold(ctx, &wait.on)?;
            }
        }
    }
    // Any wake on an item brings it back from a park when it fires, and a
    // wait on a time or an event is one: parking is its project's Hive's, so
    // a worker adds none to a parked item (as `wake.set` holds it). Nor does
    // a worker's replace drop one from a parked or time-held item: the wake
    // that goes with it is matched by its time or event alone, so it may be
    // the one that ends the park or the hold (as `wake.cancel` holds it).
    // Checked before anything changes, after the member's go above.
    if super::run::project_worker(ctx)? {
        let wakes = |on: &WaitOn| matches!(on, WaitOn::Time { .. } | WaitOn::Event { .. });
        let adds = a
            .on
            .iter()
            .any(|w| wakes(&w.on) && !item.open_waits().any(|open| open.on == w.on));
        if item.state == ItemState::Later && adds {
            return not_allowed("a parked item's waits on a time or an event are set by the project's Hive, not a worker");
        }
        let drops = a.replace
            && item
                .open_waits()
                .any(|open| wakes(&open.on) && !a.on.iter().any(|keep| keep.on == open.on));
        if drops && (item.state == ItemState::Later || matches!(item.holder, Holder::Time { .. })) {
            return not_allowed("a parked or time-held item's waits on a time or an event are cleared by the project's Hive, not a worker");
        }
    }
    let mut added = Vec::new();
    // A wait on an item it waits on already takes the condition and skip
    // rule given now, never dropped for being there.
    let mut reconditioned = Vec::new();
    for wait in &a.on {
        if !matches!(wait.on, WaitOn::Item { .. }) && (wait.when.is_some() || !wait.on_skip.is_default()) {
            return invalid("only a wait on an item takes `when` or `on_skip`");
        }
        if let (WaitOn::Item { .. }, Some(at)) = (&wait.on, item.waits_on.iter().position(|w| w.on == wait.on && w.open())) {
            let when = wait_condition(wait.when.as_ref())?;
            let existing = &mut item.waits_on[at];
            if existing.when != when || existing.on_skip != wait.on_skip {
                existing.when = when;
                existing.on_skip = wait.on_skip;
                reconditioned.push(wait.on.clone());
            }
            continue;
        }
        let standing = matches!(wait.on, WaitOn::Needs { .. });
        if item
            .waits_on
            .iter()
            .any(|w| w.on == wait.on && (w.open() || standing))
        {
            continue;
        }
        if needed_place_ok(ctx, &item, &wait.on)? {
            item_placed_by_caller(ctx, &mut item);
        }
        let checked = new_wait(ctx, Some(&item.id), item.project.as_ref(), wait)?;
        added.push(checked);
    }
    // On `ask.answered:<ask>`: an ask whose answer reaches the item, fired
    // at once below when it is answered already.
    let answered = asks_answered_on(ctx, &item.id, &added)?;
    let ended = jobs_ended_on(ctx, &item.id, &added)?;
    let closed = items_closed_on(ctx, &item.id, &added)?;
    let mut let_go = false;
    if a.replace {
        let now = ctx.now;
        let mut dropped = Vec::new();
        for wait in item.waits_on.iter_mut().filter(|w| w.open()) {
            if !a.on.iter().any(|keep| keep.on == wait.on) {
                wait.resolved = Some(Resolved {
                    at: now,
                    how: "cleared".into(),
                    rev: Some(ctx.rev),
                });
                dropped.push(wait.on.clone());
            }
        }
        let_go = dropped.iter().any(|on| !matches!(on, WaitOn::Needs { .. }));
        // The wakes set for waits that are gone go with them.
        for on in dropped {
            let wakes = ctx.list::<Wake>(
                "target_id = ? AND state = 'pending'",
                &[Sql::Text(item.id.to_string())],
            )?;
            for mut wake in wakes {
                let same = match &on {
                    WaitOn::Time { at } => wake.due_at == Some(*at),
                    WaitOn::Event { pattern } => wake.event.as_ref() == Some(pattern),
                    _ => false,
                };
                if same {
                    wake.state = WakeState::Cancelled;
                    ctx.put(&mut wake)?;
                    ctx.emit(EventKind::WakeCancelled, ctx::row_ref(&wake), json!({}));
                    break;
                }
            }
        }
    }
    hub::wakes_for_waits(ctx, &item.id, &added)?;
    let on: Vec<WaitOn> = added.iter().map(|w| w.on.clone()).collect();
    item.waits_on.extend(added);
    item.wake_due = hub::wake_due_of(ctx, &item.id)?;
    item.stuck = None;
    if a.replace {
        hub::drop_outlived_note(ctx, &mut item, let_go)?;
    }
    ctx.put_item(&mut item)?;
    let mut detail = json!({ "on": on, "replace": a.replace });
    if !reconditioned.is_empty() {
        detail["reconditioned"] = json!(reconditioned);
    }
    ctx.emit(EventKind::ItemWaits, ctx::row_ref(&item), detail);
    for ask in &answered {
        hub::fire_answered_already(ctx, ask)?;
    }
    for job in &ended {
        hub::fire_job_ended_already(ctx, job)?;
    }
    for other in &closed {
        hub::fire_item_closed_already(ctx, other)?;
    }
    // Each item it waits on now, among those named (added or kept): what
    // was undecided between the two is settled as a queue.
    let targets: Vec<ItemId> = item
        .open_waits()
        .filter(|w| a.on.iter().any(|named| named.on == w.on))
        .filter_map(|w| match &w.on {
            WaitOn::Item { item } => Some(item.clone()),
            _ => None,
        })
        .collect();
    for target in &targets {
        settle_queued_overlaps(ctx, &item.id, target)?;
    }
    Ok(Output::Done)
}

/// Whether an overlap names `other`, and is about `thing` where one is
/// named.
fn overlap_with(overlap: &Overlap, other: &ItemId, thing: Option<&ThingId>) -> bool {
    overlap.other == *other && thing.is_none_or(|thing| overlap.thing == *thing)
}

/// Sets each overlap `row` names with `other` (about `thing`, where one is
/// named; only the undecided ones when `undecided_only`) to `decision`,
/// decided now by no rule, and answers the things they are about. None is
/// ever added: an item that names no such overlap (its place never saw the
/// other) keeps naming none.
fn set_overlaps(
    ctx: &Ctx,
    row: &mut Item,
    other: &ItemId,
    thing: Option<&ThingId>,
    decision: Decision,
    note: Option<&str>,
    undecided_only: bool,
) -> Vec<ThingId> {
    let mut things = Vec::new();
    for overlap in row
        .overlaps
        .iter_mut()
        .filter(|o| overlap_with(o, other, thing) && (!undecided_only || o.decision == Decision::Undecided))
    {
        overlap.decision = decision;
        overlap.rule = None;
        overlap.note = note.map(str::to_owned);
        overlap.at = ctx.now;
        things.push(overlap.thing.clone());
    }
    things
}

/// Tells of an overlap decided on `row`; `settled`: what it held from
/// dispatch may start now, as the hub reads it.
fn tell_overlap(ctx: &mut Ctx, row: &Item, items: [&ItemId; 2], things: &[ThingId], decision: Decision, note: Option<&str>, settled: bool) {
    let mut detail = json!({ "items": items, "things": things, "decision": decision, "rule": null, "note": note });
    if settled {
        detail["settled"] = json!(true);
    }
    ctx.emit(EventKind::ItemOverlap, ctx::row_ref(row), detail);
}

/// An open wait of `waiter` on `target` (`item.wait`, `wait.add`) settles
/// what nobody had decided between the two: each `undecided` overlap
/// either names with the other reads `queue` (the waiter goes after it),
/// on each side that names one, never added to a side that names none.
/// What it held from dispatch may start now (the `target`).
pub(crate) fn settle_queued_overlaps(ctx: &mut Ctx, waiter: &ItemId, target: &ItemId) -> R<()> {
    if waiter == target {
        return Ok(());
    }
    let (Some(mut first), Some(mut then)) = (ctx.get::<Item>(waiter.as_str())?, ctx.get::<Item>(target.as_str())?) else {
        return Ok(());
    };
    let note = format!("{waiter} waits on {target}");
    let mine = set_overlaps(ctx, &mut first, target, None, Decision::Queue, Some(&note), true);
    let theirs = set_overlaps(ctx, &mut then, waiter, None, Decision::Queue, Some(&note), true);
    if !mine.is_empty() {
        ctx.put_item(&mut first)?;
        tell_overlap(ctx, &first, [waiter, target], &mine, Decision::Queue, Some(&note), true);
    }
    if !theirs.is_empty() {
        ctx.put_item(&mut then)?;
        tell_overlap(ctx, &then, [waiter, target], &theirs, Decision::Queue, Some(&note), true);
    }
    if (!mine.is_empty() || !theirs.is_empty()) && then.state.owed() {
        hub::plan_changed(ctx, &then, "overlap_settled", Some(&note))?;
    }
    Ok(())
}

/// Who decides an overlap: the member, or the item's project's own Hive
/// (one that writes), as `item.batch` is theirs.
fn may_decide_overlap(ctx: &Ctx, item: &Item) -> R<()> {
    let may = match &ctx.actor {
        Actor::Member { .. } => true,
        Actor::Thread { thread } => is_project_hive(ctx, item, thread)?,
        _ => false,
    };
    if may {
        Ok(())
    } else {
        not_allowed("`item.decide_overlap` is the member's or the item's project's own Hive's")
    }
}

/// `item.decide_overlap`: what nobody decided at `item.file` (an
/// `undecided` overlap holds both items from dispatch), or a decision
/// changed. `parallel` lets both run side by side; `queue` makes `item`
/// wait on `other`; `yield` drops `item` as `item.drop` does. Each side
/// that names the other is set (`other`'s only while it is owed, and for
/// `parallel` only by who may decide for it too); none is added to a side
/// whose place never saw the other.
pub(crate) fn decide_overlap(ctx: &mut Ctx, a: &ItemDecideOverlap) -> R<Output> {
    if a.item == a.other {
        return invalid("an item never overlaps itself: name the item it overlaps as `other`");
    }
    let mut item: Item = ctx.need(a.item.as_str())?;
    may_decide_overlap(ctx, &item)?;
    owed(&item)?;
    let mut other: Item = ctx.need(a.other.as_str())?;
    let note = a.note.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
    if note.as_ref().is_some_and(|n| n.chars().count() > OVERLAP_NOTE_CHARS_MOST) {
        return invalid(format!("`note` is at most {OVERLAP_NOTE_CHARS_MOST} characters"));
    }
    let thing = a.thing.as_ref();
    if !item.overlaps.iter().any(|o| overlap_with(o, &other.id, thing)) && !other.overlaps.iter().any(|o| overlap_with(o, &item.id, thing)) {
        return conflict(match thing {
            Some(thing) => format!("{} and {} are recorded as overlapping about nothing named {thing}", item.id, other.id),
            None => format!("{} and {} are not recorded as overlapping", item.id, other.id),
        });
    }
    let decision = match a.decision {
        OverlapResolution::Parallel => Decision::Parallel,
        OverlapResolution::Queue => Decision::Queue,
        OverlapResolution::Yield => Decision::Yield,
    };
    // A queue's wait, checked whole before anything changes: on an owed
    // item, closing no ring of waits.
    let on = WaitOn::Item { item: other.id.clone() };
    let mut wait = None;
    if a.decision == OverlapResolution::Queue {
        if !other.state.owed() {
            return conflict(format!("{} is {}; there is nothing to queue behind", other.id, other.state.as_str()));
        }
        if !item.open_waits().any(|w| w.on == on) {
            let mut new = new_wait(
                ctx,
                Some(&item.id),
                item.project.as_ref(),
                &NewWait {
                    on: on.clone(),
                    stuck_after: None,
                    when: None,
                    on_skip: OnSkip::Satisfy,
                },
            )?;
            new.why = note.clone().unwrap_or_else(|| format!("queued behind {}, which it overlaps", other.id));
            wait = Some(new);
        }
    }
    // The other side is written only while it is owed (a closed or
    // dropped item's record of what was decided stays as it was), and a
    // `parallel` there only by who may decide for it too: another
    // project's Hive never lets the other project's item start beside it.
    // A `queue` or `yield` only ever holds this item back, so it settles
    // the other side whoever decides.
    let write_theirs = other.state.owed() && (a.decision != OverlapResolution::Parallel || may_decide_overlap(ctx, &other).is_ok());
    let mine = set_overlaps(ctx, &mut item, &other.id, thing, decision, note.as_deref(), false);
    let theirs = if write_theirs {
        set_overlaps(ctx, &mut other, &item.id, thing, decision, note.as_deref(), false)
    } else {
        Vec::new()
    };
    if mine.is_empty() && theirs.is_empty() && a.decision != OverlapResolution::Yield {
        return conflict(format!(
            "nothing to decide here: the overlap with {} is recorded on its side alone, which this decision leaves as it is",
            other.id
        ));
    }
    if !theirs.is_empty() {
        ctx.put_item(&mut other)?;
    }
    let items = [&a.item, &a.other];
    match a.decision {
        OverlapResolution::Yield => {
            // An item that does not name the other (its place never saw
            // it) is never told its id in its drop note either.
            let dropped = note.clone().unwrap_or_else(|| {
                if mine.is_empty() {
                    "yielded to overlapping work".to_owned()
                } else {
                    format!("yielded to {}", other.id)
                }
            });
            let id = item.id.clone();
            drop_owed(ctx, item, &dropped)?;
            item = ctx.need(id.as_str())?;
        }
        OverlapResolution::Queue | OverlapResolution::Parallel => {
            let added = wait.is_some();
            if let Some(wait) = wait {
                hub::wakes_for_waits(ctx, &item.id, std::slice::from_ref(&wait))?;
                item.waits_on.push(wait);
                item.wake_due = hub::wake_due_of(ctx, &item.id)?;
                item.stuck = None;
            }
            if !mine.is_empty() || added {
                ctx.put_item(&mut item)?;
            }
            if added {
                ctx.emit(EventKind::ItemWaits, ctx::row_ref(&item), json!({ "on": [on], "replace": false }));
            }
        }
    }
    // A yielded item's drop starts what it held already (`item.dropped`):
    // its own overlap is told, not swept for again.
    if !mine.is_empty() {
        tell_overlap(ctx, &item, items, &mine, decision, note.as_deref(), a.decision != OverlapResolution::Yield);
    }
    if !theirs.is_empty() {
        tell_overlap(ctx, &other, items, &theirs, decision, note.as_deref(), true);
    }
    if item.state.owed() {
        hub::plan_changed(ctx, &item, "overlap_decided", note.as_deref())?;
    }
    if !theirs.is_empty() {
        hub::plan_changed(ctx, &other, "overlap_decided", note.as_deref())?;
    }
    Ok(Output::Done)
}

/// Checks an item's event waits on `job.ended:<job>` (see
/// [`hub::job_ended_on_set`]), and returns the jobs among them that have
/// ended already, each once.
fn jobs_ended_on(ctx: &Ctx, item: &ItemId, waits: &[Wait]) -> R<Vec<Job>> {
    let mut ended: Vec<Job> = Vec::new();
    for wait in waits {
        let WaitOn::Event { pattern } = &wait.on else {
            continue;
        };
        let target = WakeTarget::Item { item: item.clone() };
        if let Some(job) = hub::job_ended_on_set(ctx, pattern, &target)? {
            if !ended.iter().any(|j| j.id == job.id) {
                ended.push(job);
            }
        }
    }
    Ok(ended)
}

/// Checks an item's event waits on `ask.answered:<ask>` (see
/// [`hub::ask_answered_on_set`]), and returns the asks among them that are
/// answered already, each once.
fn asks_answered_on(ctx: &Ctx, item: &ItemId, waits: &[Wait]) -> R<Vec<Ask>> {
    let mut answered: Vec<Ask> = Vec::new();
    for wait in waits {
        let WaitOn::Event { pattern } = &wait.on else {
            continue;
        };
        let target = WakeTarget::Item { item: item.clone() };
        if let Some(ask) = hub::ask_answered_on_set(ctx, pattern, &target)? {
            if !answered.iter().any(|a| a.id == ask.id) {
                answered.push(ask);
            }
        }
    }
    Ok(answered)
}

/// Checks an item's event waits on `item.closed:<item>` (see
/// [`hub::item_closed_on_set`]), and returns the items among them that are
/// closed already, each once.
fn items_closed_on(ctx: &Ctx, item: &ItemId, waits: &[Wait]) -> R<Vec<Item>> {
    let mut closed: Vec<Item> = Vec::new();
    for wait in waits {
        let WaitOn::Event { pattern } = &wait.on else {
            continue;
        };
        let target = WakeTarget::Item { item: item.clone() };
        if let Some(other) = hub::item_closed_on_set(ctx, pattern, &target)? {
            if !closed.iter().any(|i| i.id == other.id) {
                closed.push(other);
            }
        }
    }
    Ok(closed)
}

pub(crate) fn rank(ctx: &mut Ctx, a: &ItemRank) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    own_project(ctx, &item, "ranks")?;
    item.rank = a.rank.clone();
    ctx.put_item(&mut item)?;
    ctx.emit(
        EventKind::ItemRanked,
        ctx::row_ref(&item),
        json!({ "rank": a.rank }),
    );
    Ok(Output::Done)
}

pub(crate) fn park(ctx: &mut Ctx, a: &ItemPark) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    owed(&item)?;
    // A run that no longer holds it never parks the new holder's work.
    fence(ctx, &item, a.epoch)?;
    own_project(ctx, &item, "parks")?;
    // Nor does a rival Hive thread park an item another is placing
    // mid-turn: the park clears its claim, and the placing with it.
    check_placing(ctx, &item)?;
    // A parked item's wakes, and those of one held until a time, are its
    // project's Hive's: parked again, the earlier park's wakes go, so a
    // worker would cancel them (as `wake.cancel`, `wake.set` and
    // `item.resume` refuse it). A worker still parks open work of its own.
    if (item.state == ItemState::Later || matches!(item.holder, Holder::Time { .. })) && super::run::project_worker(ctx)? {
        return not_allowed("a parked or time-held item is parked by the project's Hive, not a worker");
    }
    if a.until.is_none() && a.event.is_none() {
        return invalid(
            "say when it comes back: `until` a time, or the `event` that brings it back",
        );
    }
    if let Some(event) = &a.event {
        named(event, "the event's name")?;
        // The bare names are refused before anything is written (and before
        // any ask or job is read, so nothing is told of a row out of
        // sight): parked on either, the item comes back only when some
        // other ask its claim reached is answered, or some other job its
        // claim ran ends, and the park has just cleared that claim, so it
        // most likely never does. `item.wait` and `wake.set` keep them, but
        // for the bare `item.closed`, which nothing fires anywhere.
        if event.trim() == hub::ASK_ANSWERED {
            return invalid(
                "bare `ask.answered` on item.park misses asks on other items and already-answered races; name the ask as `ask.answered:<ask_id>`",
            );
        }
        if event.trim() == hub::JOB_ENDED {
            return invalid(
                "bare `job.ended` on item.park misses jobs after the claim is cleared; name the job as `job.ended:<job_id>`",
            );
        }
        if event.trim() == hub::ITEM_CLOSED {
            return invalid("bare `item.closed` on item.park names no item; name it as `item.closed:<item_id>`");
        }
    }
    let target = WakeTarget::Item {
        item: item.id.clone(),
    };
    hub::clear_claim(ctx, &mut item, ClaimEndReason::HandedBack);
    // A park replaces the one before it: its wakes go, so an earlier time
    // or event never brings the item back before the park just set; so do
    // the `wake.set` wakes on it, of a parked item or an open one. What its
    // open waits, a time hold and what it closes on need stays, one for one
    // ([`hub::park_wakes_of`]). A park refused below rolls this back with
    // the rest, leaving the earlier park as it was.
    let was_later = item.state == ItemState::Later;
    let why = if was_later { "reparked" } else { "parked" };
    for mut wake in hub::park_wakes_of(ctx, &item)? {
        wake.state = WakeState::Cancelled;
        ctx.put(&mut wake)?;
        ctx.emit(EventKind::WakeCancelled, ctx::row_ref(&wake), json!({ "why": why }));
    }
    item.state = ItemState::Later;
    hub::add_wake(ctx, None, target.clone(), a.until, a.event.clone())?;
    item.wake_due = hub::wake_due_of(ctx, &item.id)?;
    item.stuck = None;
    ctx.put_item(&mut item)?;
    // On `ask.answered:<ask>`, checked as `wake.set`, `item.wait` and
    // `item.file` check it, and only now the parked item is written: its
    // project, and the claim the park has just cleared, decide what reaches
    // it, so a claim given up here never lets an ask reach it that its answer
    // could not fire. An unknown, out-of-reach or withdrawn ask is refused,
    // which rolls the whole park back; one answered already brings the item
    // back at once.
    let answered = match &a.event {
        Some(event) => hub::ask_answered_on_set(ctx, event, &target)?,
        None => None,
    };
    let ended = match &a.event {
        Some(event) => hub::job_ended_on_set(ctx, event, &target)?,
        None => None,
    };
    let closed = match &a.event {
        Some(event) => hub::item_closed_on_set(ctx, event, &target)?,
        None => None,
    };
    ctx.emit(
        EventKind::ItemParked,
        ctx::row_ref(&item),
        json!({ "until": a.until, "event": a.event }),
    );
    if let Some(ask) = answered {
        hub::fire_answered_already(ctx, &ask)?;
    }
    if let Some(job) = ended {
        hub::fire_job_ended_already(ctx, &job)?;
    }
    if let Some(other) = closed {
        hub::fire_item_closed_already(ctx, &other)?;
    }
    Ok(Output::Done)
}

/// Brings a parked item (`Later`) back to open before its park ends: only
/// the park's wakes are cancelled ([`hub::park_wakes_of`]). A wake that
/// backs one of its open waits (a time or an event), its hold until a time
/// (`Holder::Time`) or the event it closes on (`ClosesOn::Event`) is kept,
/// one for one, so each still comes when it is due: `item.resume` undoes a
/// park, never a hold. Parking is its project's Hive's, so a worker resumes
/// nothing; the member, the project's Hive and a thread outside projects
/// (Home, the owner's assistant) do. A routine's run is refused before
/// this (`routine::A_RUN_MAY`).
/// Woken, nobody holding it, the hub starts it or tells Hive
/// ([`hub`]'s `item_woken`); a Hive thread resuming it mid-turn has it
/// reserved, to claim it in the same turn.
pub(crate) fn resume(ctx: &mut Ctx, a: &OnItem) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    own_project(ctx, &item, "resumes")?;
    if super::run::project_worker(ctx)? {
        return not_allowed("a parked item is resumed by the project's Hive, not a worker");
    }
    if item.state != ItemState::Later {
        return conflict("the item is not parked");
    }
    // Only the park's wakes go: what its open waits, a time hold and what
    // it closes on need stay, one for one.
    for mut wake in hub::park_wakes_of(ctx, &item)? {
        wake.state = WakeState::Cancelled;
        ctx.put(&mut wake)?;
        ctx.emit(EventKind::WakeCancelled, ctx::row_ref(&wake), json!({ "why": "resumed" }));
    }
    item.state = ItemState::Open;
    item.stuck = None;
    item.wake_due = hub::wake_due_of(ctx, &item.id)?;
    hub::drop_outlived_note(ctx, &mut item, false)?;
    ctx.put_item(&mut item)?;
    ctx.emit(EventKind::ItemWoken, ctx::row_ref(&item), json!({ "resumed": true }));
    Ok(Output::Done)
}

/// The version an item needs its proof to have been made for: the one it
/// names, or else the version of a thing it is about.
fn needed_version(
    ctx: &Ctx,
    item: &Item,
    named: &Option<String>,
    thing: Option<&ThingId>,
) -> R<Option<String>> {
    // A thing the proof names is checked first, whatever version the item
    // names: only one on the item's own wall is there for it.
    let named_thing = match thing {
        Some(thing) => Some(need_thing_on_items_wall(ctx, item, thing)?),
        None => None,
    };
    if named.is_some() {
        return Ok(named.clone());
    }
    if let Some(row) = named_thing {
        return Ok(row.version);
    }
    // Only a thing on the item's own wall speaks for its version: a link
    // left across it (before a rewall) is passed over.
    let wall = item_wall(ctx, item)?;
    let links = ctx.list::<ItemThing>("item = ?", &[Sql::Text(item.id.to_string())])?;
    for link in links {
        if let Some(version) = ctx
            .get::<Thing>(link.thing.as_str())?
            .filter(|t| t.on_wall() == wall)
            .and_then(|t| t.version)
        {
            return Ok(Some(version));
        }
    }
    Ok(None)
}

/// Whether a thread is the Hive of the project an item belongs to, with a
/// role that writes: a Hive that only reads has no say over another
/// thread's item. One answer for fencing, closing by hand, handing on and
/// saying stuck, so they never drift.
fn is_project_hive(ctx: &Ctx, item: &Item, thread: &ThreadId) -> R<bool> {
    Ok(has_hive_role(ctx, item, thread)? && !super::ask::reads_only(ctx, thread)?)
}

/// Whether a thread is the Hive of the project an item belongs to, whether
/// its role writes or only reads ([`is_project_hive`] asks for one that
/// writes).
fn has_hive_role(ctx: &Ctx, item: &Item, thread: &ThreadId) -> R<bool> {
    let Some(project) = &item.project else { return Ok(false) };
    let Some(project) = ctx.get::<Project>(project.as_str())? else {
        return Ok(false);
    };
    let by: Thread = ctx.need(thread.as_str())?;
    Ok(by.project.as_ref() == Some(&project.id) && may::hive(ctx, &project, &by)?)
}

/// Who may say an item that closes by hand is done: a member or the hub;
/// the project's Hive, for an item held for agents or no one; and the
/// thread whose claim it is, or a helper of it. `fence` has already refused
/// a rival's claim, an epoch that is not the claim's and a claim handed on.
/// A claim whose lease lapsed is still its thread's to close until the hub's
/// next tick takes it (`hub::lapse_leases`, which fences nothing); after that
/// the item is unclaimed and the thread claims it again first, then closes
/// it. An item held by a member, someone outside, a system or a time is
/// never a thread's to close. The project's Hive that may take a system's
/// item over (`may_hand_on`) is told how; never a member's, someone
/// outside's or a timer's, which wait on more than an agent's word.
fn may_close_by_hand(ctx: &Ctx, item: &Item) -> R<()> {
    let thread = match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => return Ok(()),
        Actor::Thread { thread } => thread,
        _ => return not_allowed("an item that closes by hand is closed by its holder"),
    };
    let for_agents = matches!(item.holder, Holder::None | Holder::Agent { .. });
    if for_agents && is_project_hive(ctx, item, thread)? {
        return Ok(());
    }
    match &item.claim {
        Some(claim) if claim.thread == *thread || helps(ctx, thread, &claim.thread)? => Ok(()),
        // Kept in case the order above changes: today `fence` refuses a
        // rival's claim first, and the Hive gets past it only for items held
        // for agents, which returned above.
        Some(claim) => not_allowed(format!(
            "an item that closes by hand is closed by its holder; {} holds this one",
            claim_holder_named(ctx, claim)?
        )),
        None if !for_agents => {
            let takes_over = matches!(item.holder, Holder::System { .. }) && is_project_hive(ctx, item, thread)? && may_hand_on(ctx, item, None).is_ok();
            not_allowed(format!(
                "an item that closes by hand is closed by its holder; this one is held by {}{}",
                holder_in_words(ctx, &item.holder)?,
                if takes_over { "; if you mean to close it by hand, take hold with item_hold first" } else { "" }
            ))
        }
        None => {
            // Only a thread that may rightly claim it is told to: one that
            // sees the item (never one a sealed compartment keeps from it,
            // `Viewer::sees_item`) and that `may::pick_up` lets claim it
            // (its role, and its work's project read by `Reaching::own`
            // against the item's, `item_work_project`). Both checks only
            // read. Any other thread is told the holder closes it, and,
            // when the item's work is in a project its own is not, that it
            // is not in that project: never "not in its project" to a
            // thread of the same work that its role keeps from the item,
            // nor of an item whose work is in no project.
            let by: Thread = ctx.need(thread.as_str())?;
            let own = super::reach::reaching(ctx, &by)?.own.project;
            let theirs = item_work_project(ctx, item)?;
            let may_claim = Viewer::thread(ctx, &by)?.sees_item(ctx, item)? && may::pick_up(ctx, &by, item).is_ok();
            if may_claim {
                not_allowed("this item is unclaimed; claim it first (`item_claim`), then close it")
            } else if theirs.is_none() || own == theirs {
                // An item whose work is in no project, or in the thread's
                // own: no project to say the thread is outside of.
                not_allowed("an item that closes by hand is closed by its holder")
            } else {
                not_allowed("an item that closes by hand is closed by its holder; this thread is not in its project")
            }
        }
    }
}

/// An item closes only when its proof arrives, and the proof must be what
/// the item closes on. A proof made for one version never closes an item at
/// another.
/// A run that no longer holds the item never closes, fails or drops it:
/// another thread's claim is newer work, a claim handed on fences the run
/// it was taken from, and an epoch named that is not the claim's is an
/// earlier run's. The member, the hub, the project's Hive and a helper of
/// the holder are not fenced.
pub(crate) fn fence(ctx: &Ctx, item: &Item, epoch: Option<u64>) -> R<()> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(()) };
    if let (Some(epoch), Some(claim)) = (epoch, &item.claim) {
        if claim.epoch != epoch {
            return conflict(format!(
                "a stale run: claim {epoch} of this item is over; {} holds it now (claim {})",
                claim_holder_named(ctx, claim)?,
                claim.epoch
            ));
        }
    }
    if is_project_hive(ctx, item, thread)? {
        return Ok(());
    }
    match &item.claim {
        Some(claim) if claim.thread != *thread && !helps(ctx, thread, &claim.thread)? => conflict(format!(
            "a stale run: {} holds this item now (claim {}); newer work is never overwritten",
            claim_holder_named(ctx, claim)?,
            claim.epoch
        )),
        None if item.fenced.as_ref().is_some_and(|f| f.thread == *thread) => conflict(format!(
            "a stale run: this thread's claim was handed on ({}); claim the item again first",
            item.fenced.as_ref().map(|f| f.why.as_str()).unwrap_or_default()
        )),
        _ => Ok(()),
    }
}

/// The refusal of a close on an item no longer owed: a closed one says
/// when and by whom (a kind, never an id), so the caller stops retrying.
fn owed_to_close(ctx: &Ctx, item: &Item) -> R<()> {
    if item.state != ItemState::Closed {
        return owed(item);
    }
    let Some(proof) = &item.proof else { return owed(item) };
    let by = match &proof.by {
        by if *by == ctx.actor => "this caller",
        Actor::Member { .. } | Actor::Page { .. } => "a member",
        Actor::Thread { .. } => "another thread",
        Actor::Routine { .. } => "a routine",
        Actor::Outside { .. } => "an outside caller",
        Actor::Hub => "the hub",
    };
    let secs = (ctx.now - proof.at).max(0) / 1000;
    let ago = match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    };
    conflict(format!("the item is closed already: closed {ago} ago by {by}; a close is never redone"))
}

pub(crate) fn close(ctx: &mut Ctx, a: &ItemClose) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    owed_to_close(ctx, &item)?;
    fence(ctx, &item, a.epoch)?;
    let result = a.result.as_deref().map(|r| result_token("a result", r)).transpose()?;
    let tags = result_tokens("a tag", &a.tags)?;
    // `item.close` with a check, an event or an answered ask is held to
    // the thread's own project (`own_project`: a thread outside projects,
    // the thread that owes the item, the claim's holder and a helper of it
    // still close it), and a proof of the wrong kind is refused as another
    // project's before `proof_kind_mismatch` names how the item closes.
    // Closing by hand with the holder's word is `may_close_by_hand`'s,
    // which holds a thread to its project in its own words. (A thing's
    // report closes linked items through `hub::reported`, held to the
    // thing's wall and, by `reporter_owns`, to the same project.)
    if !matches!((&item.closes_on, &a.proof), (ClosesOn::Manual, ProofOf::Manual { .. })) {
        own_project(ctx, &item, "closes")?;
    }
    let mut proved_by: Option<AskId> = None;
    match (&item.closes_on, &a.proof) {
        (ClosesOn::Manual, ProofOf::Manual { note }) => {
            named(note, "the note that says it is done")?;
            // The holder, a helper of it, the project's Hive or a member
            // says so: see `may_close_by_hand`.
            may_close_by_hand(ctx, &item)?;
        }
        (ClosesOn::Answer { ask }, ProofOf::Answer { ask: given }) => {
            if ask.as_ref().is_some_and(|named| named != given) {
                return conflict("the item closes on another ask");
            }
            let row: Ask = ctx.need(given.as_str())?;
            if ask.is_none() && row.item.as_ref() != Some(&item.id) {
                return conflict("that ask is not about this item");
            }
            // Only an answer that reaches the item's work proves it, as only
            // one that does closes it (`hub::answered`).
            answer_seen(ctx, &row, &ItemPlace::of(ctx, &item)?, "an answer to an ask the item's work does not see (across a sealed compartment's wall from it, or held from it) never proves it closed")?;
            if row.state != AskState::Answered {
                return conflict("the ask has not been answered");
            }
            proved_by = Some(given.clone());
        }
        (ClosesOn::Event { pattern }, ProofOf::Event { name, thing }) => {
            // An event only the hub fires is never reported, here as on
            // `thing.report`: an unanswered ask is never passed off as
            // answered.
            hub::reject_reserved_event(Some(name))?;
            if let Some(thing) = thing {
                need_thing_on_items_wall(ctx, &item, thing)?;
            }
            if pattern != name {
                return conflict(format!("the item closes on the event `{pattern}`"));
            }
        }
        (ClosesOn::Check { name, version }, ProofOf::Check { name: given, thing }) => {
            if name != given {
                return conflict(format!("the item closes on the check `{name}`"));
            }
            let needs = needed_version(ctx, &item, version, thing.as_ref())?;
            if needs.is_some() && needs != a.version {
                return conflict(format!(
                    "the proof was made for version {}; the item needs it for {}",
                    a.version.as_deref().unwrap_or("none"),
                    needs.as_deref().unwrap_or("none")
                ));
            }
        }
        (wanted, given) => {
            return conflict(proof_kind_mismatch(ctx, &item, wanted, given)?);
        }
    }
    let proof = Proof {
        what: a.proof.clone(),
        at: ctx.now,
        by: ctx.actor.clone(),
        version: a.version.clone(),
        result,
        tags,
    };
    hub::close_item(ctx, &mut item, proof)?;
    if let Some(ask) = proved_by {
        let mut row: Ask = ctx.need(ask.as_str())?;
        if !row.proved.contains(&item.id) {
            row.proved.push(item.id.clone());
            ctx.put(&mut row)?;
        }
    }
    Ok(Output::Done)
}

/// Why a proof of the wrong kind is refused, and how the item does close:
/// the `proof` to send where the record checks what it proves (the
/// holder's word, an answered ask, a passed check and the version it needs),
/// never one for an event, which closes the item when it is reported.
fn proof_kind_mismatch(ctx: &Ctx, item: &Item, wanted: &ClosesOn, given: &ProofOf) -> R<String> {
    let sent = match given {
        ProofOf::Manual { .. } => "manual",
        ProofOf::Answer { .. } => "answer",
        ProofOf::Event { .. } => "event",
        ProofOf::Check { .. } => "check",
    };
    // Each name the caller must send back is written as a JSON string,
    // quoted and escaped; `kind` first, as the tools document it.
    let (kind, how) = match wanted {
        ClosesOn::Manual => ("its holder's word", r#"use proof: {"kind": "manual", "note": "..."}"#.to_owned()),
        ClosesOn::Answer { ask: Some(ask) } => (
            "an answer",
            format!(r#"it closes once ask {ask} is answered, with proof: {{"kind": "answer", "ask": {}}}"#, json!(ask.as_str())),
        ),
        ClosesOn::Answer { ask: None } => (
            "an answer",
            "it closes once an ask raised on this item is answered, with an `answer` proof naming that ask".to_owned(),
        ),
        ClosesOn::Event { pattern } => ("an event", format!("it closes by itself when the event `{pattern}` is reported")),
        ClosesOn::Check { name, version } => {
            let mut how = format!(r#"once the check `{name}` passes, report it with proof: {{"kind": "check", "name": {}}}"#, json!(name));
            if let Some(needs) = needed_version(ctx, item, version, None)? {
                how.push_str(&format!(r#" and top-level "version": {}"#, json!(needs)));
            }
            ("a check", how)
        }
    };
    Ok(format!("the item closes on {kind}; this proof is of another kind (`{sent}`): {how}"))
}

pub(crate) fn reopen(ctx: &mut Ctx, a: &ItemNote) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    if item.state.owed() {
        return conflict(format!("the item is {}", item.state.as_str()));
    }
    own_project(ctx, &item, "reopens")?;
    if let Some(out) = past_its_limit(ctx, &mut item)? {
        return Ok(out);
    }
    hub::reopen_item(ctx, &mut item, &a.note)?;
    Ok(Output::Done)
}

/// An item that has run as many times as its step allows runs again only
/// on the member's word: the first time it is sent back past its limit,
/// he is asked; while that ask is open, it is refused, naming the limit.
pub(crate) fn past_its_limit(ctx: &mut Ctx, item: &mut Item) -> R<Option<Output>> {
    let Some(most) = item.max_runs else {
        return Ok(None);
    };
    if item.runs() < most {
        return Ok(None);
    }
    if let Some(ask) = &item.limit_ask {
        if ctx
            .get::<Ask>(ask.as_str())?
            .is_some_and(|a| a.state == AskState::Open)
        {
            return conflict(format!(
                "it runs at most {most} times, and has; the member is asked ({ask})"
            ));
        }
    }
    let runs = item.runs();
    let outcome_title = match &item.outcome {
        Some(outcome) => ctx.get::<Outcome>(outcome.as_str())?.map(|o| o.title).unwrap_or_default(),
        None => String::new(),
    };
    let raise = AskRaise {
        deliverables: Vec::new(),
        // It names the item by its title: where those words came from, it
        // says too.
        retention_sources: item.retention_sources.clone(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.id.clone()),
        thread: None,
        to: None,
        title: format!("Run {} once more?", item.title),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: None,
            spec: PartSpec::Approve {
                action: "Run it once more".into(),
                does: format!(
                    "{} has run {runs} times; its step allows {most}. Yes sends it back for one more.",
                    item.title
                ),
                place: "This item".into(),
                undo: "Drop it if the extra run is not wanted".into(),
            },
            required: true,
            recommended: None,
            on: None,
            blocks: super::native_ask_blocks::item_limit(&item.title, runs, most, &outcome_title),
            when: None,
        }],
        together: false,
        brief: Default::default(),
        blocks: Vec::new(),
    };
    let out = super::ask::raise_checked(ctx, &raise)?;
    if let Output::Raised { ask } = &out {
        item.limit_ask = Some(ask.id.clone());
        ctx.put_item(item)?;
        ctx.emit(
            EventKind::ItemLimitReached,
            ctx::row_ref(&*item),
            json!({ "max_runs": most, "runs": runs, "ask": ask.id }),
        );
    }
    Ok(Some(out))
}

/// The member's word on an item past its limit: yes gives it one more run
/// and sends it back; no leaves it as it is.
pub(crate) fn limit_answered(ctx: &mut Ctx, ask: &Ask, value: &AnswerValue) -> R<()> {
    let Some(id) = &ask.item else {
        return Ok(());
    };
    let Some(mut item) = ctx.get::<Item>(id.as_str())? else {
        return Ok(());
    };
    if item.limit_ask.as_ref() != Some(&ask.id) {
        return Ok(());
    }
    item.limit_ask = None;
    if *value == AnswerValue::Yes && !item.state.owed() {
        let most = item.max_runs.unwrap_or(0) + 1;
        item.max_runs = Some(most);
        ctx.emit(
            EventKind::ItemLimitRaised,
            ctx::row_ref(&item),
            json!({ "max_runs": most, "ask": ask.id }),
        );
        hub::reopen_item(ctx, &mut item, "the member allowed one more run")?;
    } else {
        ctx.put_item(&mut item)?;
    }
    Ok(())
}

pub(crate) fn drop(ctx: &mut Ctx, a: &ItemNote) -> R<Output> {
    let item: Item = ctx.need(a.item.as_str())?;
    owed(&item)?;
    fence(ctx, &item, None)?;
    own_project(ctx, &item, "drops")?;
    named(&a.note, "the note that says why it is dropped")?;
    drop_owed(ctx, item, &a.note)
}

/// [`drop`] once its checks pass: the owed `item` dropped with `note`, its
/// claim handed back, its wakes cancelled and the asks it releases
/// ([`asks_released_by`]) withdrawn. `item.decide_overlap`'s `yield` drops alike.
fn drop_owed(ctx: &mut Ctx, mut item: Item, note: &str) -> R<Output> {
    // A drop is never the task done: whoever drops it (its holder, a
    // helper of it, Hive or a member), the claim reads handed back.
    hub::clear_claim(ctx, &mut item, ClaimEndReason::HandedBack);
    hub::cancel_item_wakes(ctx, &item.id)?;
    item.wake_due = None;
    item.state = ItemState::Dropped;
    item.drop_note = Some(note.to_owned());
    item.stuck = None;
    item.held_note = None;
    // Its open asks go with it, as a thread's do when it settles
    // (`thread.archive`): nobody acts on an answer about dropped work, and
    // one left open lingers in Needs you or with a Hive thread for good.
    // Only an ask no other item it names still needs ([`asks_released_by`]:
    // one shared goes with the last of them, in whatever order they are
    // dropped), and only one the dropper may withdraw
    // ([`super::ask::actor_may_withdraw`]): a drop never withdraws what
    // `ask.withdraw` would refuse it. Answered and withdrawn asks, and every
    // other, stay as they are; reopening brings none back.
    let why = format!("its item was dropped: {}", note.trim());
    let mut going = Vec::new();
    for ask in asks_released_by(ctx, &item)? {
        if !super::ask::actor_may_withdraw(ctx, &ask)? {
            continue;
        }
        if item.limit_ask.as_ref() == Some(&ask.id) {
            item.limit_ask = None;
        }
        going.push(ask);
    }
    // Written dropped first: what a withdrawal resolves (another item's
    // wait on the answer) reads the record, never this row as it was.
    ctx.put_item(&mut item)?;
    for mut ask in going {
        hub::withdraw_ask_telling_asker(ctx, &mut ask, &why)?;
    }
    hub::touch_things(ctx, &item.id)?;
    ctx.emit(
        EventKind::ItemDropped,
        ctx::row_ref(&item),
        json!({ "note": note }),
    );
    hub::plan_changed(ctx, &item, "dropped", Some(note))?;
    Ok(Output::Done)
}

/// The open asks that go with `item` as it is dropped or skipped: each that
/// names it ([`super::setting::ask_items`]) or whose answer it closes on,
/// once no other item still needs it ([`ask_released_by`]).
pub(crate) fn asks_released_by(ctx: &Ctx, item: &Item) -> R<Vec<Ask>> {
    let mut asks = ctx.list::<Ask>(crate::schema::OPEN_ASKS_NAMING_ITEM, &[Sql::Text(item.id.to_string())])?;
    asks.retain(|ask| super::setting::ask_items(ask).any(|named| *named == item.id));
    if let ClosesOn::Answer { ask: Some(closing) } = &item.closes_on {
        if !asks.iter().any(|ask| ask.id == *closing) {
            asks.extend(ctx.get::<Ask>(closing.as_str())?.filter(|ask| ask.state == AskState::Open));
        }
    }
    let mut released = Vec::new();
    for ask in asks {
        if ask_released_by(ctx, &ask, &item.id)? {
            released.push(ask);
        }
    }
    Ok(released)
}

/// Whether nothing but `item`, going now, still needs `ask`. The items it is
/// about (its own, and each merged draft's) must each be `item`, dropped or
/// gone. One closed still needs it: closing an item leaves its open drafts
/// for the member to send (`item.close`). A draft about no item is nobody's
/// to let go here. An item it would only close (`Draft.then`, or one that
/// closes on its answer) needs it while it is owed, and no longer.
fn ask_released_by(ctx: &Ctx, ask: &Ask, item: &ItemId) -> R<bool> {
    for about in std::iter::once(ask.item.as_ref()).chain(ask.merged.iter().map(|m| m.item.as_ref())) {
        let Some(about) = about else { return Ok(false) };
        if about != item && ctx.get::<Item>(about.as_str())?.is_some_and(|other| other.state != ItemState::Dropped) {
            return Ok(false);
        }
    }
    for then in ask.parts.iter().filter_map(|p| super::setting::draft_then(&p.spec)) {
        if then != item && ctx.get::<Item>(then.as_str())?.is_some_and(|other| other.state.owed()) {
            return Ok(false);
        }
    }
    let closing = ctx.list::<Item>("closes_ask = ?", &[Sql::Text(ask.id.to_string())])?;
    Ok(!closing.iter().any(|other| other.id != *item && other.state.owed()))
}

/// Refuses an item at `place` that closes on `ask`'s answer, unless that
/// answer reaches it ([`sight::answer_reaches`]: every side of the place
/// sees the ask, and the ask is seen from one wall alone), as an answer
/// reaches no work across a sealed wall, nor held from it
/// (`ask.answered:<ask>`), so it never closes, nor proves closed, an item
/// there. The member (every wall in sight) is told why; any other caller
/// is refused as by an ask that is not there, the same as one out of its
/// sight (`Viewer::ask_seen`).
fn answer_seen(ctx: &Ctx, ask: &Ask, place: &ItemPlace, why: &str) -> R<()> {
    if sight::answer_reaches(ctx, place, ask, sight::ask_on_one_wall(ctx, ask)?)? {
        return Ok(());
    }
    match Sight::of(ctx, &ctx.actor)? {
        Sight::All => not_allowed(why),
        Sight::None | Sight::Only(_) => no(Rejected::not_found(RowRef::new(RowKind::Ask, ask.id.as_str()))),
    }
}

/// The asks whose answer would close an owed item (the one it names,
/// else each open ask about it) that reach it where it is now
/// ([`sight::answer_reaches`]), read before a move lets go of its place.
/// A withdrawn ask is never answered, nor is one that is gone, so neither
/// is weighed; nor is one that never reached the item (across a wall, or
/// held from it): its answer closes nothing there before the move or
/// after, so it never holds a move back nor is named to a caller that
/// does not see it.
fn answers_reaching(ctx: &Ctx, item: &Item) -> R<Vec<Ask>> {
    if !item.state.owed() {
        return Ok(Vec::new());
    }
    let asks: Vec<Ask> = match &item.closes_on {
        ClosesOn::Answer { ask: Some(ask) } => ctx.get::<Ask>(ask.as_str())?.into_iter().collect(),
        ClosesOn::Answer { ask: None } => ctx.list::<Ask>(crate::schema::OPEN_ASKS_OF_ITEM, &[Sql::Text(item.id.to_string())])?,
        _ => return Ok(Vec::new()),
    };
    let place = ItemPlace::of(ctx, item)?;
    let mut reaching = Vec::with_capacity(asks.len());
    for ask in asks {
        if ask.state != AskState::Withdrawn && sight::answer_reaches(ctx, &place, &ask, sight::ask_on_one_wall(ctx, &ask)?)? {
            reaching.push(ask);
        }
    }
    Ok(reaching)
}

/// An owed item moved: every ask whose answer reached it before the move
/// ([`answers_reaching`]) must still reach it where it is now
/// ([`answer_seen`]), or the move is refused. An open ask is read where
/// the hub places it again in this same change (`hub::keep_asks`, by
/// `derive::ask_place`): one about the item, with no asking thread to
/// keep it behind, follows the item, while one a thread asked stays that
/// thread's.
///
/// An ask the mover does not see ([`Viewer::sees_ask`], read where the
/// ask is before the move) still holds the move back, so no caller strands
/// an item where its answer no longer reaches it, but is never named to
/// the mover: the move is refused as one whose answer would not reach the
/// item, with no ask's id. A thread of one project whose root is in
/// another of the same compartment sees the item, yet not an ask about it
/// on a key kept for that project alone.
fn answers_follow_move(ctx: &Ctx, item: &Item, reaching: Vec<Ask>) -> R<()> {
    if reaching.is_empty() {
        return Ok(());
    }
    let place = ItemPlace::of(ctx, item)?;
    let mover = Sight::of(ctx, &ctx.actor)?;
    for mut ask in reaching {
        let named = match &mover {
            Sight::All => true,
            Sight::None => false,
            Sight::Only(viewer) => viewer.sees_ask(ctx, &ask)?,
        };
        if ask.state == AskState::Open {
            ask.project = crate::derive::ask_place(ctx.conn, &ask)?.0;
        }
        if !named {
            if !sight::answer_reaches(ctx, &place, &ask, sight::ask_on_one_wall(ctx, &ask)?)? {
                return not_allowed(UNSEEN_ANSWER_LEFT_BEHIND);
            }
            continue;
        }
        answer_seen(ctx, &ask, &place, "the item closes on an ask's answer, and its work there would not see the ask (across a sealed compartment's wall from it, held from it, or its key or connection is kept for other work): move it on the ask's side of the wall, or close it another way first")?;
    }
    Ok(())
}

/// Why a move is refused to a mover that does not see the ask whose answer
/// would no longer reach the item: it names no ask.
const UNSEEN_ANSWER_LEFT_BEHIND: &str =
    "the item closes on an answer its work there would not be told of: move it where that answer still reaches it, or close it another way first";

pub(crate) fn move_(ctx: &mut Ctx, a: &ItemMove) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    // Where it is now is the thread's own project: no thread pulls another
    // project's item into its own.
    own_project(ctx, &item, "moves")?;
    let (project, outcome) = match (&a.outcome, &a.project) {
        (Some(outcome), project) => {
            let row: Outcome = ctx.need(outcome.as_str())?;
            if project.as_ref().is_some_and(|p| *p != row.project) {
                return invalid("the outcome is in another project");
            }
            (row.project.clone(), Some(outcome.clone()))
        }
        (None, Some(project)) => (project.clone(), None),
        (None, None) => return invalid("say where it moves: an `outcome`, or a `project`"),
    };
    let target: Project = ctx.need(project.as_str())?;
    if target.state == ProjectState::Archived {
        return conflict("the project is archived");
    }
    gates_known(Some(&target), &item.gate)?;
    // While the project it moves to is paused or stopped, a worker moves no
    // item there that would be newly kept ([`held_from_keeping`]): kept
    // where it lands (under a kept outcome, or kept by name) and not kept
    // there already. A kept item moved between kept outcomes, or one kept
    // by name moved within its project, is as before; one kept by name
    // moved out and back is not kept there already, so it is refused.
    let already_kept = item.project.as_ref() == Some(&target.id) && derive::kept_item(ctx.conn, &target, &item)?;
    let would_be_kept = target.pause.as_ref().is_some_and(|pause| pause.keep.items.contains(&item.id))
        || derive::kept_under(ctx.conn, &target, outcome.as_ref())?;
    if derive::held(&target) && !already_kept && would_be_kept && held_from_keeping(ctx, &target)? {
        return not_allowed("a worker moves no item under a kept outcome while its project is paused or stopped");
    }
    let from = (item.project.clone(), item.outcome.clone());
    // The wall it is on before it moves, the thread that owes it with its
    // project: a sealed helper's item in no project is on its compartment's
    // wall, never the open one its lack of a project would say.
    let from_wall = item_wall(ctx, &item)?;
    // The asks whose answer reaches it where it is, read before the move
    // lets go of the thread that owes it.
    let reaching = answers_reaching(ctx, &item)?;
    // Whether the thread that owes it was carried into a project (or is
    // gone) since it was filed, read before the move lets go of it.
    let owner_carried = super::git::owner_carried(ctx, &item)?;
    item.project = Some(project);
    item.outcome = outcome;
    // One there is let go of, and so is one removed that work sees. One
    // removed behind a wall, or held, is kept: it holds nothing of the item,
    // its project's alone by then, but an ask raised while it was there stays
    // out of the sight it kept it from (`setting::owner_since_removed`), and
    // moving the item never lifts that.
    let kept = match &item.thread {
        Some(owner) => super::setting::removed_owner_keeps(ctx, owner, [from.0.as_ref(), item.project.as_ref()])?,
        None => false,
    };
    if !kept {
        item.thread = None;
    }
    item.rank = match &a.rank {
        Some(rank) => rank.clone(),
        None => item_rank(ctx, &item)?,
    };
    item.stuck = None;
    let from_holder = item.holder.clone();
    let mut target_gone = None;
    if from.0 != item.project {
        item.holder = holder_moved(ctx, &item)?;
        // Its one-off target goes where its reach no longer covers the
        // work (one gone or unavailable is kept, to fail loudly where it
        // starts); and from inside an Isolated VM it never moves out of one.
        if let Some(was) = item.target.clone() {
            if !super::targets::moved_target_reaches(ctx, item.project.as_ref(), &was)? {
                // Never cleared to run less isolated there: that is the
                // member's or Hive's to choose, before the move.
                let fallback = super::targets::work_target(ctx, item.project.as_ref(), super::targets::role_of_holder(&item.holder), None)?;
                let vm = pill_proto::targets::is_vm_target(&was) && !fallback.as_ref().is_some_and(pill_proto::targets::is_vm_target);
                let isolation = super::targets::isolating(&was) && !fallback.as_ref().is_some_and(super::targets::isolating);
                if vm || isolation {
                    return conflict(format!(
                        "{} runs at {was}, which does not reach that project, and there it would run less isolated: change or clear its target first",
                        item.title
                    ));
                }
                item.target = None;
                target_gone = Some(was);
            }
        }
        super::targets::work_held_to_vm(ctx, item.project.as_ref(), super::targets::role_of_holder(&item.holder), item.target.as_ref())?;
        // What it inherits is another project's from now: whoever moved it
        // there.
        item_placed_by_caller(ctx, &mut item);
    }
    ctx.put_item(&mut item)?;
    // An owed item that closes on an answer moves only where each answer
    // that reached it still does (read with the item where it moves).
    answers_follow_move(ctx, &item, reaching)?;
    if let Some(was) = target_gone {
        ctx.emit(EventKind::ItemTargetSet, ctx::row_ref(&item), json!({ "target": null, "was": was, "why": "moved to another project" }));
    }
    if item.state.owed() {
        hub::owed_under(ctx, item.outcome.as_ref())?;
    }
    // Its project changed, or the thread that owed it went: its things
    // follow it onto its wall, and its overlaps with items now across a
    // sealed wall from it are dropped on both sides.
    rewall_links(ctx, Rewall::Item(&item.id))?;
    // Its pull requests' ties follow it on one wall; across a sealed wall
    // they stay pinned to the side they were made on.
    super::git::follow_move(
        ctx,
        super::git::Moved::Item {
            item: &item.id,
            from: from.0.as_ref(),
            from_wall,
            to: item.project.as_ref(),
            owner_carried,
        },
    )?;
    let mut detail = json!({ "from": { "project": from.0, "outcome": from.1 }, "to": { "project": item.project, "outcome": item.outcome } });
    // A holder the move changed ([`holder_moved`]) is said with it.
    if from_holder != item.holder {
        detail["holder"] = json!({ "from": from_holder, "to": item.holder });
    }
    ctx.emit(EventKind::ItemMoved, ctx::row_ref(&item), detail);
    // An open ask about the item, moved into a sealed project, may leave
    // the Hive it was raised to seeing no ask: the member's then.
    super::ask::reroute_unseen(ctx)?;
    Ok(Output::Done)
}

/// Who holds an item moved into another project: one held for a role
/// scoped to another project (the one it left) is for no role there,
/// which none of the new project's agents could pick up nor its Hive
/// dispatch. While its claim
/// runs it is any agent's (a claimed item stays held for agents); once
/// unclaimed it is nobody's. A workspace role, any agent, and every holder
/// that is not an agent's stay as they were.
fn holder_moved(ctx: &Ctx, item: &Item) -> R<Holder> {
    let Holder::Agent { role: Some(role) } = &item.holder else { return Ok(item.holder.clone()) };
    let stale = ctx
        .get::<Role>(role.as_str())?
        .is_some_and(|row| matches!(&row.scope, Scope::Project { project } if Some(project) != item.project.as_ref()));
    Ok(match (stale, item.claim.is_some()) {
        (false, _) => item.holder.clone(),
        (true, true) => Holder::Agent { role: None },
        (true, false) => Holder::None,
    })
}

/// An item is said to be stuck by its holder (the thread with the claim, or
/// the thread that owes it), by its project's Hive, or by the member. The
/// reason is shown as the cause until the item next moves.
pub(crate) fn stuck(ctx: &mut Ctx, a: &ItemStuck) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    if item.state != ItemState::Open {
        return conflict(format!("the item is {}", item.state.as_str()));
    }
    named(&a.reason, "the reason it is stuck")?;
    match &ctx.actor {
        Actor::Member { .. } => {}
        Actor::Thread { thread } => {
            let holds = item
                .claim
                .as_ref()
                .is_some_and(|c| c.thread == *thread && c.lease_until > ctx.now);
            let owes = item.thread.as_ref() == Some(thread);
            let hive = is_project_hive(ctx, &item, thread)?;
            if !(holds || owes || hive) {
                // A run whose claim was taken over is told so: it is stale.
                if a.epoch.is_some() || item.fenced.as_ref().is_some_and(|f| f.thread == *thread) {
                    fence(ctx, &item, a.epoch)?;
                }
                return not_allowed(
                    "an item is said to be stuck by its holder or by its project's Hive",
                );
            }
        }
        _ => {
            return not_allowed(
                "an item is said to be stuck by its holder or by its project's Hive",
            )
        }
    }
    // A run that no longer holds it says nothing of the new holder's work.
    fence(ctx, &item, a.epoch)?;
    item.stuck = Some(StuckSaid {
        reason: a.reason.clone(),
        by: ctx.actor.clone(),
        at: ctx.now,
    });
    ctx.put_item(&mut item)?;
    ctx.emit(
        EventKind::ItemStuck,
        ctx::row_ref(&item),
        json!({ "reason": a.reason }),
    );
    // Its holder is a thread a parent waits on: one that asked to be woken
    // on a block is woken now (`thread.wait_helpers` `wake_on_blocked`).
    if let Some(holder) = item.claim.as_ref().map(|claim| claim.thread.clone()) {
        super::run::helper_blocked(ctx, &holder, &format!("it said its item {} is stuck: {}", item.id, a.reason))?;
    }
    if let Some(project) = item.project.clone() {
        let by_hive = match &ctx.actor {
            Actor::Thread { thread } => {
                let project: Project = ctx.need(project.as_str())?;
                let by: Thread = ctx.need(thread.as_str())?;
                crate::may::hive(ctx, &project, &by)?
            }
            _ => false,
        };
        // A straddler's is stuck all the same, but never named to Hive.
        if !by_hive && hub::seen_by_project_work(ctx, &project, &item, &mut None)? {
            crate::hub::tell_hive(ctx, &project, ctx::row_ref(&item), &format!("Stuck: {}", item.title))?;
        }
    }
    Ok(Output::Done)
}

/// Who edits an open item's title and body (`item.update`), in words.
const UPDATE_BY: &str = "an item's title and body are edited by the member, the project's Hive, the thread that owes it, the thread holding its active claim (or a helper of it), or a thread outside every project (Home)";

/// An open (or parked) item's title or body, edited in place: a spec written
/// into the item, or amended. By the member, the project's Hive, the thread
/// that owes it, the thread holding its active claim (or a helper of it),
/// or a thread outside every project. A run whose claim is over is told it
/// is stale, and newer work on the item is never overwritten (`fence`).
pub(crate) fn update(ctx: &mut Ctx, a: &ItemUpdate) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    owed(&item)?;
    let holds_claim = match &ctx.actor {
        Actor::Member { .. } => false,
        Actor::Thread { thread } => {
            let by: Thread = ctx.need(thread.as_str())?;
            if by.contact_conversation() {
                return not_allowed("a contact's conversation cannot edit an item's title or body");
            }
            if super::ask::reads_only(ctx, thread)? {
                return not_allowed("a thread that only reads cannot edit an item's title or body");
            }
            let holds_claim = match &item.claim {
                Some(c) if c.lease_until > ctx.now => c.thread == *thread || helps(ctx, thread, &c.thread)?,
                _ => false,
            };
            let owes = item.thread.as_ref() == Some(thread);
            let hive = match &item.project {
                Some(project) => {
                    let project: Project = ctx.need(project.as_str())?;
                    crate::may::hive(ctx, &project, &by)?
                }
                None => false,
            };
            let home = !(holds_claim || owes || hive)
                && super::reach::reaching(ctx, &by)?.own.project.is_none()
                && !super::reach::straddles_at(&by, ctx)?;
            if !(holds_claim || owes || hive || home) {
                // A run whose claim was taken over is told so: it is stale.
                if a.epoch.is_some() || item.fenced.as_ref().is_some_and(|f| f.thread == *thread) {
                    fence(ctx, &item, a.epoch)?;
                }
                return not_allowed(UPDATE_BY);
            }
            holds_claim
        }
        _ => return not_allowed(UPDATE_BY),
    };
    // A run that no longer holds it never overwrites the new holder's work.
    fence(ctx, &item, a.epoch)?;
    if a.title.is_none() && a.body.is_none() {
        return invalid("give `title`, `body` or both");
    }
    if let Some(title) = &a.title {
        named(title, "an item's title")?;
    }
    let title_changed = a.title.as_ref().is_some_and(|t| *t != item.title);
    let body_changed = a.body.as_ref().is_some_and(|b| *b != item.body);
    if !title_changed && !body_changed {
        return Ok(Output::Skipped { reason: "it is already so".into() });
    }
    let mut changed: Vec<&str> = Vec::new();
    if title_changed {
        item.title = a.title.clone().unwrap_or_default();
        changed.push("title");
    }
    if body_changed {
        item.body = a.body.clone().unwrap_or_default();
        changed.push("body");
    }
    // The claim's own word on its item is activity: idle from now, its
    // nudge and stalled count cleared.
    if holds_claim {
        if let Some(claim) = &mut item.claim {
            claim.touched(ctx.now);
        }
    }
    ctx.put_item(&mut item)?;
    let mut detail = json!({ "changed": changed, "by": ctx.actor });
    if title_changed {
        detail["title"] = json!(item.title);
    }
    if body_changed {
        detail["body_bytes"] = json!(item.body.len());
    }
    ctx.emit(EventKind::ItemUpdated, ctx::row_ref(&item), detail);
    // Only words this edit wrote tag the item: one sent as it already was
    // (the title beside a cleared body) is not this thread's.
    if (title_changed && super::retention::worded(&item.title)) || (body_changed && super::retention::worded(&item.body)) {
        super::retention::tag_items(ctx, [&a.item], &a.retention_sources)?;
    }
    Ok(Output::Done)
}

// -------------------------------------------------------------------- holds

pub(crate) fn hold_set(ctx: &mut Ctx, a: &HoldSet) -> R<Output> {
    named(&a.reason, "a hold's reason")?;
    if a.items.is_empty() {
        return invalid("a hold parks at least one item");
    }
    match &a.releases {
        Releases::Item { item } => {
            let row: Item = ctx.need(item.as_str())?;
            owed(&row)?;
            // Over the waits the caller sees, as `new_wait` reads them.
            let sight = Sight::of(ctx, &ctx.actor)?;
            for parked in &a.items {
                // The item that releases the hold must not itself wait on
                // what the hold parks.
                if derive::would_ring_seen(ctx, &sight, parked, item)? {
                    return conflict(format!(
                        "{item} waits on {parked}; the hold would never release"
                    ));
                }
            }
        }
        Releases::Go {
            member: Some(member),
        } => {
            ctx.need::<Member>(member.as_str())?;
        }
        _ => {}
    }
    // Every item the hold parks is checked before the hold is written: a
    // thread of a project parks its own project's items only. The item that
    // releases the hold is only read, never changed, so it may be any the
    // caller sees. Nor does a rival Hive thread park an item another is
    // placing mid-turn (`check_placing`): refused before anything is
    // written, so no hold is made and no item waits.
    for parked in &a.items {
        let item: Item = ctx.need(parked.as_str())?;
        owed(&item)?;
        own_project(ctx, &item, "puts holds on")?;
        check_placing(ctx, &item)?;
    }
    let id = ctx.new_id(RowKind::Hold, &a.id)?;
    let mut row = Hold {
        id: id.clone(),
        reason: a.reason.clone(),
        releases: a.releases.clone(),
        set: ctx.stamp(),
        state: HoldState::Active,
        released: None,
        retention_sources: super::retention::sources(&a.retention_sources)?,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::HoldSet,
        ctx::row_ref(&row),
        json!({ "reason": a.reason, "items": a.items }),
    );
    for parked in &a.items {
        let mut item: Item = ctx.need(parked.as_str())?;
        owed(&item)?;
        let on = WaitOn::Hold { hold: id.clone() };
        if item.open_waits().any(|w| w.on == on) {
            continue;
        }
        item.waits_on.push(Wait {
            on: on.clone(),
            why: String::new(),
            since: Some(ctx.now),
            stuck_after: None,
            last_looked: None,
            failed_looks: 0,
            resolved: None,
            when: None,
            on_skip: OnSkip::Satisfy,
        });
        ctx.put_item(&mut item)?;
        ctx.emit(
            EventKind::ItemWaits,
            ctx::row_ref(&item),
            json!({ "on": [on] }),
        );
    }
    Ok(created(&row))
}

/// Whether the caller may clear a wait: one on an active hold that waits
/// for a member's go (`Releases::Go`) is cleared only as `hold.release`
/// would release it, by a member, and the one named if one is. Every other
/// wait, a released or unknown hold, and a hold on an item or a time may be
/// cleared. A caller who is no member is told the same whether a member is
/// named or not, so it learns nothing of who. Nor is that go the hub's local
/// key's once a device is paired, or a thread's its message set off
/// (`direct::by_local_key`), as `hold.release` is not.
pub(crate) fn may_clear_go_hold(ctx: &Ctx, on: &WaitOn) -> R<()> {
    let WaitOn::Hold { hold } = on else { return Ok(()) };
    let Some(row) = ctx.get::<Hold>(hold.as_str())? else { return Ok(()) };
    if row.state != HoldState::Active {
        return Ok(());
    }
    let Releases::Go { member } = &row.releases else { return Ok(()) };
    if super::direct::by_local_key(ctx)? {
        return not_allowed(match &ctx.actor {
            Actor::Thread { .. } => super::direct::LOCAL_KEY_REFUSED,
            _ => super::direct::DEVICE_ONLY,
        });
    }
    match &ctx.actor {
        Actor::Member { member: actor } => {
            if member.as_ref().is_some_and(|named| named != actor) {
                return not_allowed("this hold waits for another member's go");
            }
            Ok(())
        }
        Actor::Thread { .. } | Actor::Hub | Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => {
            not_allowed("only a member clears a hold that waits for a member's go")
        }
    }
}

pub(crate) fn hold_release(ctx: &mut Ctx, a: &OnHold) -> R<Output> {
    let mut row: Hold = ctx.need(a.hold.as_str())?;
    if row.state != HoldState::Active {
        return Ok(Output::Skipped {
            reason: "already released".into(),
        });
    }
    if let Releases::Go { member } = &row.releases {
        // Released by a member's go: only a member gives it, and the one
        // named if one is.
        let actor = ctx.member("hold.release")?;
        if member.as_ref().is_some_and(|named| *named != actor) {
            return not_allowed("this hold waits for another member's go");
        }
    }
    // Releasing a hold lets every item it holds go on: a thread of a
    // project releases a hold only when each item that waits or waited on
    // it (an open wait or one cleared since, as the sight guard reads a
    // hold's items) and the item that releases it are its project's (or
    // one it owes, holds the claim of or helps the claim's thread with).
    // So a hold another project's item releases, or one whose wait was
    // taken off, is still that project's to let go.
    // Only a thread is held to a project here (`own_project` lets every
    // other caller through), so no other caller pays for the read.
    if matches!(ctx.actor, Actor::Thread { .. }) {
        let held = ctx.list::<Item>(crate::store::HELD_BY, &[Sql::Text(row.id.to_string())])?;
        for item in &held {
            own_project(ctx, item, "releases holds on")?;
        }
        // Nor does a rival Hive thread clear the wait of an item another
        // is placing mid-turn (`check_placing`), as `wait.remove` never
        // does: only the items the release lets go on (an owed item with
        // an open wait on the hold, as `hub::release_hold` reads them from
        // `wait_edge`) are looked at. A hold for a member's go never gets here
        // from a thread (refused above), and a member or the hub is never
        // held back.
        let on = WaitOn::Hold { hold: row.id.clone() };
        for item in held.iter().filter(|item| item.state.owed() && item.open_waits().any(|w| w.on == on)) {
            check_placing(ctx, item)?;
        }
        if let Releases::Item { item } = &row.releases {
            if let Some(item) = ctx.get::<Item>(item.as_str())? {
                own_project(ctx, &item, "releases holds on")?;
            }
        }
    }
    hub::release_hold(ctx, &mut row)?;
    Ok(Output::Done)
}

// ------------------------------------------------------------------- things

/// The wall a `thing.upsert` writes on: a thread's or routine's own (a
/// project it names must be on it, else that project reads as not there);
/// for a member, an outside caller or the hub, the named project's, else
/// the open one. Work that straddles a wall keeps no things.
fn upsert_wall(ctx: &Ctx, project: Option<&ProjectId>) -> R<Wall> {
    let named = |ctx: &Ctx, project: &ProjectId| -> R<Option<Wall>> {
        Ok(match ctx.get::<Project>(project.as_str())? {
            Some(_) => Some(wall_of(&super::reach::of_work(ctx, Some(project))?)),
            None => None,
        })
    };
    let missing = |project: &ProjectId| no(Rejected::not_found(RowRef::new(RowKind::Project, project.as_str())));
    match Sight::of(ctx, &ctx.actor)? {
        Sight::None => not_allowed("a caller the record does not have keeps no things"),
        Sight::All => match project {
            None => Ok(Wall::Open),
            Some(project) => match named(ctx, project)? {
                Some(wall) => Ok(wall),
                None => missing(project),
            },
        },
        Sight::Only(viewer) => {
            let mine = wall_of(&viewer.mine);
            if mine == Wall::Straddle {
                return not_allowed("work that straddles a sealed compartment's wall keeps no things: record it from a thread wholly on one side");
            }
            if let Some(project) = project {
                if named(ctx, project)?.as_ref() != Some(&mine) {
                    return missing(project);
                }
            }
            Ok(mine)
        }
    }
}

/// A thread's, a routine's or an outside caller's chosen id is refused
/// before this runs (`setting::guard`, `CHOSEN_ID_REFUSED`), as for every
/// new row: whether one is taken would tell that a thing kept from it (on
/// another wall) is there.
pub(crate) fn thing_upsert(ctx: &mut Ctx, a: &ThingUpsert) -> R<Output> {
    let key = normalize_key(&a.key);
    if key.is_empty() {
        return invalid("a thing needs a key");
    }
    let wall = upsert_wall(ctx, a.project.as_ref())?;
    match find_thing(ctx, &key, &wall)? {
        Some(mut thing) => {
            if !a.kind.is_empty() {
                thing.kind = a.kind.clone();
            }
            if !a.source.is_empty() {
                thing.source = a.source.clone();
            }
            if let Some(title) = &a.title {
                thing.title = title.clone();
            }
            if a.url.is_some() {
                thing.url = a.url.clone();
            }
            if a.state.is_some() {
                thing.state = a.state.clone();
            }
            let version_changed = a.version.is_some() && a.version != thing.version;
            if a.version.is_some() {
                thing.version = a.version.clone();
            }
            if a.state.is_some() || a.version.is_some() {
                thing.reported_at = Some(ctx.now);
            }
            ctx.put(&mut thing)?;
            // A version named that the row is at already (a neighbour's
            // report got there first) is no report, but its caller's
            // pinned checks still catch up to it (`hub::upserted`).
            ctx.emit(
                EventKind::ThingUpserted,
                ctx::row_ref(&thing),
                json!({
                    "key": thing.key,
                    "version_named": a.version.is_some(),
                    "version_changed": version_changed,
                }),
            );
            if version_changed {
                // A new version is a report, however it arrives.
                ctx.emit(
                    EventKind::ThingReported,
                    ctx::row_ref(&thing),
                    json!({ "version": thing.version, "version_changed": true, "version_named": true }),
                );
            }
            Ok(created(&thing))
        }
        None => {
            let id = ctx.new_id(RowKind::Thing, &a.id)?;
            let mut thing = Thing {
                id,
                kind: a.kind.clone(),
                source: a.source.clone(),
                key,
                title: a.title.clone().unwrap_or_default(),
                url: a.url.clone(),
                state: a.state.clone(),
                version: a.version.clone(),
                reported_at: (a.state.is_some() || a.version.is_some()).then_some(ctx.now),
                wall: wall.compartment().cloned(),
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            ctx.put(&mut thing)?;
            ctx.emit(
                EventKind::ThingUpserted,
                ctx::row_ref(&thing),
                json!({ "key": thing.key }),
            );
            Ok(created(&thing))
        }
    }
}

pub(crate) fn thing_link(ctx: &mut Ctx, a: &ThingLink) -> R<Output> {
    // An item the caller may not see is refused as one that is not there,
    // ahead of the thing, so nothing tells the two apart.
    let item: Item = ctx.need(a.item.as_str())?;
    if !actor_sees_item(ctx, &item)? {
        return no(Rejected::not_found(RowRef::new(RowKind::Item, a.item.as_str())));
    }
    // A thing the caller does not reach, or one on another wall than the
    // item's, is refused as one that is not there.
    let thing = need_thing_reached(ctx, &a.thing)?;
    if thing.on_wall() != item_wall(ctx, &item)? {
        return no_thing(&a.thing);
    }
    if link(ctx, &a.item, &a.thing, &a.relation)? {
        Ok(Output::Done)
    } else {
        Ok(Output::Skipped {
            reason: "already linked".into(),
        })
    }
}

pub(crate) fn thing_unlink(ctx: &mut Ctx, a: &ThingUnlink) -> R<Output> {
    let key = item_thing_key(&a.item, &a.thing);
    // A link to an item the caller may not see is refused as a link that
    // is not there.
    if let Some(item) = ctx.get::<Item>(a.item.as_str())? {
        if !actor_sees_item(ctx, &item)? {
            return no(Rejected::not_found(RowRef::new(RowKind::ItemThing, key)));
        }
    }
    if !ctx.remove(RowKind::ItemThing, &key)? {
        return no(Rejected::not_found(RowRef::new(RowKind::ItemThing, key)));
    }
    ctx.touch::<Thing>(a.thing.as_str())?;
    ctx.emit(
        EventKind::ThingUnlinked,
        RowRef::new(RowKind::ItemThing, key),
        json!({ "item": a.item, "thing": a.thing }),
    );
    prune_thing_overlaps(ctx, &a.item, &a.thing)?;
    Ok(Output::Done)
}

/// The things an item is linked to now, in order.
fn linked_things(ctx: &Ctx, item: &ItemId) -> R<BTreeSet<ThingId>> {
    Ok(ctx.list::<ItemThing>("item = ?", &[Sql::Text(item.to_string())])?.into_iter().map(|link| link.thing).collect())
}

/// An item no longer about `thing` overlaps nothing about it. Each overlap
/// about it, on the item and on each other item naming it (found as
/// [`NAMING_ITEM`] finds them, so a side that alone names the other is
/// reached too), is moved onto another thing the pair still share (the
/// lowest by id), its decision kept; with none left to share it goes, and
/// what it held from dispatch (any but a `parallel` one) may start now.
fn prune_thing_overlaps(ctx: &mut Ctx, id: &ItemId, thing: &ThingId) -> R<()> {
    let mine = linked_things(ctx, id)?;
    // What each other item still shares with this one, read once.
    let mut shared: BTreeMap<ItemId, Option<ThingId>> = BTreeMap::new();
    let mut still_shared = |ctx: &Ctx, other: &ItemId| -> R<Option<ThingId>> {
        if let Some(found) = shared.get(other) {
            return Ok(found.clone());
        }
        let found = linked_things(ctx, other)?.intersection(&mine).next().cloned();
        shared.insert(other.clone(), found.clone());
        Ok(found)
    };
    // Each changed row, the items it stopped naming, and whether any of
    // those overlaps held work back (all but `parallel` may).
    let mut changed: Vec<(Item, Vec<ItemId>, bool)> = Vec::new();
    let mut rows: Vec<Item> = ctx.get::<Item>(id.as_str())?.into_iter().collect();
    let mut naming = ctx.list::<Item>(NAMING_ITEM, &[Sql::Text(id.to_string()), Sql::Text(id.to_string())])?;
    naming.sort_by(|a, b| a.id.cmp(&b.id));
    rows.extend(naming);
    for mut row in rows {
        let own = row.id == *id;
        let mut removed: Vec<ItemId> = Vec::new();
        let mut held = false;
        let mut touched = false;
        let mut kept: Vec<Overlap> = Vec::with_capacity(row.overlaps.len());
        for mut overlap in std::mem::take(&mut row.overlaps) {
            let pair = if own { overlap.other.clone() } else { row.id.clone() };
            if overlap.thing != *thing || (!own && overlap.other != *id) {
                kept.push(overlap);
                continue;
            }
            touched = true;
            match still_shared(ctx, &pair)? {
                Some(other_thing) => {
                    // Still about the same thing as each other: kept as
                    // decided. A side names a pair once (filing records
                    // one overlap a pair), so it meets no other of its own.
                    overlap.thing = other_thing;
                    kept.push(overlap);
                }
                None => {
                    held |= overlap.decision != Decision::Parallel;
                    removed.push(overlap.other);
                }
            }
        }
        row.overlaps = kept;
        if touched {
            changed.push((row, removed, held));
        }
    }
    for (mut row, removed, held) in changed {
        ctx.put_item(&mut row)?;
        if removed.is_empty() {
            continue;
        }
        // Settled (what it held may start now) only when an overlap gone
        // held anything back: one decided `parallel` never did.
        let mut detail = json!({ "items": std::iter::once(&row.id).chain(removed.iter()).collect::<Vec<_>>(), "things": [thing], "removed": true });
        if held {
            detail["settled"] = json!(true);
        }
        ctx.emit(EventKind::ItemOverlap, ctx::row_ref(&row), detail);
        if row.state.owed() {
            hub::plan_changed(ctx, &row, "overlap_removed", None)?;
        }
    }
    Ok(())
}

/// A report of a thing's state, its version, an event, or the result of a
/// check. What follows from it (items closing, items reopening for a new
/// version, wakes firing) is the hub's own doing.
pub(crate) fn thing_report(ctx: &mut Ctx, a: &ThingReport) -> R<Output> {
    // A thing across the caller's wall reads as one that is not there.
    let mut thing = need_thing_reached(ctx, &a.thing)?;
    let version_changed = a.version.is_some() && a.version != thing.version;
    if a.state.is_some() {
        thing.state = a.state.clone();
    }
    if a.version.is_some() {
        thing.version = a.version.clone();
    }
    thing.reported_at = Some(ctx.now);
    ctx.put(&mut thing)?;
    let check = a.check.as_ref().map(|check| {
        json!({
            "name": check.name,
            "passed": check.passed,
            "version": check.version.clone().or_else(|| thing.version.clone()),
        })
    });
    ctx.emit(
        EventKind::ThingReported,
        ctx::row_ref(&thing),
        json!({
            "state": a.state,
            "version": thing.version,
            "version_changed": version_changed,
            "version_named": a.version.is_some(),
            "event": a.event,
            "check": check,
        }),
    );
    Ok(Output::Done)
}

// -------------------------------------------------------------- thing walls

/// Which links a rewall looks at.
pub(crate) enum Rewall<'a> {
    /// Every link: a compartment sealed, unsealed or removed, a project
    /// moved between compartments, or the pass on upgrade.
    All,
    /// One item's: it moved.
    Item(&'a ItemId),
    /// Those of items owed by a thread or a thread under it: it moved.
    OwedUnder(&'a ThreadId),
}

/// Puts each link on the row of its item's wall, once where an item is
/// changed. What becomes of a row is decided once, from the walls of all
/// its links as the pass starts (never from links an earlier step of the
/// same pass moved), so the outcome does not hang on the order of ids:
///
/// - a link to a row of another wall goes to the row of the key on the
///   item's wall when there is one;
/// - else, when every link of the row was on that one other wall, the row
///   itself moves there, its words kept;
/// - else (the row was shared across walls) a new row is made there with
///   the key, kind and source alone.
///
/// A row that gave up a link to another wall is blanked (title, address,
/// state, version and when it was reported): which side wrote its words is
/// not known, so they are kept on no side. A link of an item that
/// straddles is left as it is: every reader passes it over. Nothing is
/// done when every link is on its wall already, so running it again is
/// free. Readers never rest on it: they check the wall themselves.
pub(crate) fn rewall_links(ctx: &mut Ctx, which: Rewall) -> R<()> {
    let mut links = match &which {
        Rewall::Item(item) => ctx.list::<ItemThing>("item = ?", &[Sql::Text(item.to_string())])?,
        Rewall::All | Rewall::OwedUnder(_) => ctx.list::<ItemThing>("1", &[])?,
    };
    let under = match &which {
        Rewall::OwedUnder(thread) => Some(super::reach::threads_under(ctx, thread)?),
        Rewall::All | Rewall::Item(_) => None,
    };
    links.sort_by(|a, b| (&a.item, &a.thing).cmp(&(&b.item, &b.thing)));
    // The links off their wall, and the walls each of their rows was
    // linked on, all read before anything moves.
    let mut off: Vec<(ItemThing, Wall)> = Vec::new();
    let mut linked_on: BTreeMap<ThingId, BTreeSet<Wall>> = BTreeMap::new();
    for link in links {
        let Some(item) = ctx.get::<Item>(link.item.as_str())? else {
            continue;
        };
        if let Some(under) = &under {
            if !item.thread.as_ref().is_some_and(|thread| under.contains(thread)) {
                continue;
            }
        }
        let wall = item_wall(ctx, &item)?;
        if wall == Wall::Straddle {
            continue;
        }
        let Some(thing) = ctx.get::<Thing>(link.thing.as_str())? else {
            continue;
        };
        if thing.on_wall() == wall {
            continue;
        }
        if !linked_on.contains_key(&thing.id) {
            linked_on.insert(thing.id.clone(), walls_linked(ctx, &thing.id)?);
        }
        off.push((link, wall));
    }
    let mut gave_up: BTreeSet<ThingId> = BTreeSet::new();
    for (link, wall) in off {
        let Some(mut thing) = ctx.get::<Thing>(link.thing.as_str())? else {
            continue;
        };
        if thing.on_wall() == wall {
            // Moved there in place by an earlier link of the same row.
            continue;
        }
        let only_there = linked_on.get(&thing.id).is_some_and(|walls| walls.len() == 1 && walls.contains(&wall));
        let to = match find_thing(ctx, &thing.key, &wall)? {
            Some(row) => row.id,
            None if only_there => {
                thing.wall = wall.compartment().cloned();
                ctx.put(&mut thing)?;
                ctx.emit(
                    EventKind::ThingUpserted,
                    ctx::row_ref(&thing),
                    json!({ "key": thing.key, "rewalled": true }),
                );
                continue;
            }
            None => {
                let mut row = Thing {
                    id: ctx.id(),
                    kind: thing.kind.clone(),
                    source: thing.source.clone(),
                    key: thing.key.clone(),
                    title: String::new(),
                    url: None,
                    state: None,
                    version: None,
                    reported_at: None,
                    wall: wall.compartment().cloned(),
                    rev: Revision::ZERO,
                    created_rev: Revision::ZERO,
                };
                ctx.put(&mut row)?;
                ctx.emit(
                    EventKind::ThingUpserted,
                    ctx::row_ref(&row),
                    json!({ "key": row.key, "rewalled": true }),
                );
                row.id
            }
        };
        repoint(ctx, &link, &to)?;
        gave_up.insert(thing.id.clone());
    }
    for id in gave_up {
        blank(ctx, &id)?;
    }
    prune_cross_wall_overlaps(ctx, &which, under.as_ref())?;
    Ok(())
}

/// Whether two items' walls let them name each other as overlapping: the
/// same wall, open or one sealed compartment, and neither straddling.
fn same_wall(a: &Wall, b: &Wall) -> bool {
    *a != Wall::Straddle && *b != Wall::Straddle && a == b
}

/// Drops the overlaps a rewall left across a sealed wall, on both items:
/// an overlap names the other item, its id and whether it is still owed,
/// so one kept across a wall would say what the other side holds, and
/// would hold work back (or leave it Hive's to decide) on what its
/// project may not see. Every decision goes, and closed items' too, so
/// none comes back when one is reopened. Overlaps on one wall are kept,
/// but on an item whose own place ([`ItemPlace`]) does not see the other:
/// a work item never keeps one naming an item the assistant's conversation
/// owes (`item.file` writes none, and a record from before loses it), while
/// that item keeps its side. An overlap naming an item that is gone is
/// kept. Waits are left as they are. Readers never rest on it: they check
/// sight themselves.
fn prune_cross_wall_overlaps(ctx: &mut Ctx, which: &Rewall, under: Option<&BTreeSet<ThreadId>>) -> R<()> {
    match which {
        Rewall::Item(id) => prune_item_overlaps(ctx, id),
        Rewall::OwedUnder(_) => {
            let mut ids: BTreeSet<ItemId> = BTreeSet::new();
            for thread in under.into_iter().flatten() {
                for item in ctx.list::<Item>("thread = ?", &[Sql::Text(thread.to_string())])? {
                    ids.insert(item.id);
                }
            }
            for id in &ids {
                prune_item_overlaps(ctx, id)?;
            }
            Ok(())
        }
        Rewall::All => prune_every_overlap(ctx),
    }
}

/// [`prune_cross_wall_overlaps`] over the whole record: every item that
/// names another keeps only what it may (`keeps_overlap`).
fn prune_every_overlap(ctx: &mut Ctx) -> R<()> {
    let mut items = ctx.list::<Item>("json_array_length(body, '$.overlaps') > 0", &[])?;
    items.sort_by(|a, b| a.id.cmp(&b.id));
    // Every wall and place read before anything is written, so both sides
    // of a pair are weighed the same. Neither reads an item's overlaps.
    let mut walls: std::collections::HashMap<ItemId, Option<(Item, Wall)>> = std::collections::HashMap::new();
    let mut pruned: Vec<Item> = Vec::new();
    for mut item in items {
        let mine = item_wall(ctx, &item)?;
        let place = ItemPlace::of(ctx, &item)?;
        let before = item.overlaps.len();
        let mut kept = Vec::with_capacity(before);
        for overlap in std::mem::take(&mut item.overlaps) {
            if !walls.contains_key(&overlap.other) {
                let found = match ctx.get::<Item>(overlap.other.as_str())? {
                    Some(other) => {
                        let wall = item_wall(ctx, &other)?;
                        Some((other, wall))
                    }
                    None => None,
                };
                walls.insert(overlap.other.clone(), found);
            }
            let keep = match walls.get(&overlap.other).and_then(Option::as_ref) {
                Some((other, theirs)) => keeps_overlap(ctx, &mine, &place, other, theirs)?,
                None => true,
            };
            if keep {
                kept.push(overlap);
            }
        }
        item.overlaps = kept;
        if item.overlaps.len() != before {
            pruned.push(item);
        }
    }
    for mut item in pruned {
        ctx.put_item(&mut item)?;
    }
    Ok(())
}

/// Whether an item on `mine`, at `place`, keeps naming `other` (on
/// `theirs`) as overlapping: both on one wall, and its place sees it.
fn keeps_overlap(ctx: &Ctx, mine: &Wall, place: &ItemPlace, other: &Item, theirs: &Wall) -> R<bool> {
    Ok(same_wall(mine, theirs) && place.sees_item(ctx, other)?)
}

/// The items but `?` that name item `?` as overlapping, as a condition
/// `ctx::list` reads: only the items that name any are opened up, found
/// through the index on how many they name (`schema::ITEM_OVERLAPS`,
/// written exactly so), never every item.
pub(crate) const NAMING_ITEM: &str = "json_array_length(body, '$.overlaps') > 0 AND id != ? \
     AND EXISTS (SELECT 1 FROM json_each(body, '$.overlaps') o WHERE json_extract(o.value, '$.other') = ?)";

/// [`prune_cross_wall_overlaps`] for one item: each item it names, and
/// each that names it (a record from before may keep one side alone), on
/// another wall than its own loses the overlap on both sides; on one wall,
/// a side whose place does not see the other loses its own entry alone.
fn prune_item_overlaps(ctx: &mut Ctx, id: &ItemId) -> R<()> {
    let Some(mut item) = ctx.get::<Item>(id.as_str())? else {
        return Ok(());
    };
    let wall = item_wall(ctx, &item)?;
    let place = ItemPlace::of(ctx, &item)?;
    let mut others: BTreeSet<ItemId> = item.overlaps.iter().map(|o| o.other.clone()).collect();
    let naming = ctx.list::<Item>(NAMING_ITEM, &[Sql::Text(id.to_string()), Sql::Text(id.to_string())])?;
    others.extend(naming.into_iter().map(|other| other.id));
    others.remove(id);
    // What this item stops naming, and the others that stop naming it.
    let mut dropped: BTreeSet<ItemId> = BTreeSet::new();
    let mut theirs: Vec<Item> = Vec::new();
    for other in others {
        let Some(mut row) = ctx.get::<Item>(other.as_str())? else {
            continue;
        };
        let their_wall = item_wall(ctx, &row)?;
        if !keeps_overlap(ctx, &wall, &place, &row, &their_wall)? {
            dropped.insert(other);
        }
        if row.overlaps.iter().any(|o| o.other == *id) && !keeps_overlap(ctx, &their_wall, &ItemPlace::of(ctx, &row)?, &item, &wall)? {
            row.overlaps.retain(|o| o.other != *id);
            theirs.push(row);
        }
    }
    let before = item.overlaps.len();
    item.overlaps.retain(|o| !dropped.contains(&o.other));
    if item.overlaps.len() != before {
        ctx.put_item(&mut item)?;
    }
    for mut row in theirs {
        ctx.put_item(&mut row)?;
    }
    Ok(())
}

/// The walls of the items a thing is linked to (those still there), but
/// for items that straddle, which no wall claims.
fn walls_linked(ctx: &Ctx, thing: &ThingId) -> R<BTreeSet<Wall>> {
    let mut walls = BTreeSet::new();
    for link in ctx.list::<ItemThing>("thing = ?", &[Sql::Text(thing.to_string())])? {
        if let Some(item) = ctx.get::<Item>(link.item.as_str())? {
            let wall = item_wall(ctx, &item)?;
            if wall != Wall::Straddle {
                walls.insert(wall);
            }
        }
    }
    Ok(walls)
}

/// Clears what was reported of a row whose words may have come from
/// another wall: its key, kind and source stay.
fn blank(ctx: &mut Ctx, id: &ThingId) -> R<()> {
    let Some(mut thing) = ctx.get::<Thing>(id.as_str())? else {
        return Ok(());
    };
    let said = !thing.title.is_empty() || thing.url.is_some() || thing.state.is_some() || thing.version.is_some() || thing.reported_at.is_some();
    if !said {
        return Ok(());
    }
    thing.title = String::new();
    thing.url = None;
    thing.state = None;
    thing.version = None;
    thing.reported_at = None;
    ctx.put(&mut thing)?;
    ctx.emit(
        EventKind::ThingUpserted,
        ctx::row_ref(&thing),
        json!({ "key": thing.key, "rewalled": true, "blanked": true }),
    );
    Ok(())
}

/// Moves a link to the row `to`, keeping its relation; a proof the item
/// closed on, and the item's overlaps, naming the old row name the new one.
fn repoint(ctx: &mut Ctx, from: &ItemThing, to: &ThingId) -> R<()> {
    let old = item_thing_key(&from.item, &from.thing);
    ctx.remove(RowKind::ItemThing, &old)?;
    ctx.touch::<Thing>(from.thing.as_str())?;
    ctx.emit(
        EventKind::ThingUnlinked,
        RowRef::new(RowKind::ItemThing, old),
        json!({ "item": from.item, "thing": from.thing, "rewalled": true }),
    );
    if !ctx.exists(RowKind::ItemThing, &item_thing_key(&from.item, to))? {
        let mut row = ItemThing {
            item: from.item.clone(),
            thing: to.clone(),
            relation: from.relation.clone(),
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        };
        ctx.put(&mut row)?;
        ctx.touch::<Thing>(to.as_str())?;
        ctx.emit(
            EventKind::ThingLinked,
            ctx::row_ref(&row),
            json!({ "item": from.item, "thing": to, "relation": from.relation, "rewalled": true }),
        );
    }
    let Some(mut item) = ctx.get::<Item>(from.item.as_str())? else {
        return Ok(());
    };
    let mut changed = false;
    let named = match item.proof.as_mut().map(|proof| &mut proof.what) {
        Some(ProofOf::Event { thing: Some(of), .. }) | Some(ProofOf::Check { thing: Some(of), .. }) if *of == from.thing => Some(of),
        _ => None,
    };
    if let Some(of) = named {
        *of = to.clone();
        changed = true;
    }
    // Its overlaps about the old row are about the new one now, decided as
    // they were, so a later `thing.unlink` of it still finds them
    // ([`prune_thing_overlaps`]). Each side moves with its own link: the
    // other item's, moved to the same row on the same wall, moves its side
    // then; one left on another wall loses the overlap to
    // [`prune_cross_wall_overlaps`].
    for overlap in item.overlaps.iter_mut().filter(|o| o.thing == from.thing) {
        overlap.thing = to.clone();
        changed = true;
    }
    if changed {
        ctx.put_item(&mut item)?;
    }
    Ok(())
}

/// Once, on upgrade: every link of a record from before goes on its
/// item's wall, then the workspace says so. A build that drops the mark
/// runs it again, which changes nothing. Its rewall prunes overlaps too
/// ([`wall_overlaps`]'s pass), so it marks that done as well.
pub(crate) fn wall_things(ctx: &mut Ctx) -> R<()> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(());
    };
    if workspace.things_walled {
        return Ok(());
    }
    rewall_links(ctx, Rewall::All)?;
    workspace.things_walled = true;
    workspace.overlaps_walled = true;
    ctx.put(&mut workspace)?;
    Ok(())
}

/// Once, on upgrade: a record whose things were already walled
/// ([`wall_things`]) by a build that pruned no overlaps, or only those
/// across a wall, still keeps them: across a sealed wall (from before any
/// rewall pruned them), and on a work item naming an item the assistant's
/// conversation owes (written live by `item.file` before it held to the
/// existing item's place). Every overlap is weighed as a rewall weighs it
/// ([`prune_cross_wall_overlaps`]), with no link moved, then the workspace
/// says so. A build that drops the mark runs it again, which changes
/// nothing.
pub(crate) fn wall_overlaps(ctx: &mut Ctx) -> R<()> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(());
    };
    if workspace.overlaps_walled {
        return Ok(());
    }
    prune_cross_wall_overlaps(ctx, &Rewall::All, None)?;
    workspace.overlaps_walled = true;
    ctx.put(&mut workspace)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    //! The checks behind `item.file` and `thread.create` for a caller the
    //! public commands never let through: a thread the record does not
    //! have is refused before any reducer runs, so these call the check
    //! straight.

    use pill_proto::*;

    use super::{check_placing, claim_holder_named, item_paths_ok, may_close_by_hand, paths_the_caller_holds, FILED_FOR_THREAD, FILED_IN_PROJECT, FILED_UNDER_OUTCOME, PLACING_REFUSAL};
    use crate::ctx::{Stop, R};
    use crate::SqliteStore;

    /// What a filing is weighed against as a retry is found through the
    /// index of where it is: its outcome's or its project's open items, or
    /// what its thread owes. Never by reading every item, nor (as `outcome,
    /// state` would for one under no outcome) every project's unfiled ones.
    /// So with no statistics, and with those of a record of many outcomes
    /// and few threads and projects, which can tempt SQLite to another index
    /// for the last two but for their `+`. Each is asked about a place that is
    /// there, as a filing's is: SQLite weighs the value bound (`STAT4`), and
    /// for a `NULL` one would read the whole table.
    #[test]
    fn a_filings_retry_is_looked_for_through_the_index_of_its_place() {
        let mut store = SqliteStore::in_memory().unwrap();
        store.init("A workspace", "The owner", 1_000).unwrap();
        let table = crate::schema::table(RowKind::Item);
        let places = [
            (FILED_UNDER_OUTCOME, "out_10", "(outcome=? AND state=?)"),
            (FILED_FOR_THREAD, "thr_0", "(thread=?)"),
            (FILED_IN_PROJECT, "prj_1", "(project=? AND state=?)"),
        ];
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                let plan = |cond: &str, at: &str| -> R<Vec<String>> {
                    // The same text `ctx::list` makes.
                    let sql = format!("EXPLAIN QUERY PLAN SELECT body FROM {table} WHERE gone = 0 AND ({cond})");
                    let mut stmt = ctx.conn.prepare(&sql)?;
                    let plan = stmt.query_map(rusqlite::params![at, "A title", 1_000, 121_000], |row| row.get::<_, String>(3))?.collect::<Result<Vec<_>, _>>()?;
                    Ok(plan)
                };
                let sought = |plan: &[String], seeks: &str| matches!(plan, [one] if one.starts_with("SEARCH ") && one.contains(" USING INDEX ") && one.ends_with(seeks));
                for (cond, at, seeks) in places {
                    let plan = plan(cond, at)?;
                    assert!(sought(&plan, seeks), "no statistics: {cond}: {plan:?}");
                }

                // Of every twenty items one is owed by one of 2 threads, one
                // unfiled and the rest under one of 1000 outcomes, in 3
                // projects; an eighth are open.
                ctx.conn.execute_batch(&format!(
                    "WITH RECURSIVE n(n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM n WHERE n < 1999) \
                     INSERT INTO {table} (id, rev, created_rev, body, project, outcome, thread, state) \
                     SELECT printf('itm_%05d', n), n, n, '{{}}', 'prj_' || (n % 3), iif(n % 20 < 2, NULL, 'out_' || (n % 1000)), \
                       iif(n % 20 = 0, 'thr_' || (n / 20 % 2), NULL), iif(n / 20 % 8 = 0, 'open', 'closed') FROM n; \
                     ANALYZE;"
                ))?;
                for (cond, at, seeks) in places {
                    let said = plan(cond, at)?;
                    assert!(sought(&said, seeks), "with statistics: {cond}: {said:?}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// B98 follow-up (M6): a thread the record does not have passes on only
    /// its own folder in Pill's state, and is told so in its own words,
    /// never a contact's.
    #[test]
    fn a_thread_the_record_does_not_have_passes_on_only_its_own_folder() {
        let mut store = SqliteStore::in_memory().unwrap();
        store.init("A workspace", "The owner", 1_000).unwrap();
        let missing = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        store
            .in_test_ctx(Actor::Thread { thread: missing.clone() }, |ctx| {
                for path in ["/mnt/archive", "~/.config", "/Volumes/External"] {
                    match paths_the_caller_holds(ctx, &[path.to_owned()]) {
                        Err(Stop::No(Rejected::NotAllowed { reason })) => {
                            assert!(reason.contains("a thread the record does not have passes on only its own folder in Pill's state"), "{path}: {reason}");
                            assert!(!reason.contains("contact"), "{path}: {reason}");
                        }
                        other => panic!("{path}: not refused: {:?}", other.map_err(Stop::into_rejected)),
                    }
                }
                paths_the_caller_holds(ctx, &[format!("~/.pill/node/threads/{missing}/repo")]).unwrap();
                Ok(())
            })
            .unwrap();
    }

    /// Hill-Climb Wave 27B: an item given a repo-relative file in `paths`
    /// is pointed to `touches`; any other path refused is told what
    /// [`task_paths_ok`] says, word for word.
    #[test]
    fn a_relative_item_path_is_pointed_to_touches() {
        use crate::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut send = |name: &str, args: serde_json::Value| {
            sent += 1;
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 1_000)
        };
        let project = match send("project.create", serde_json::json!({ "name": "Film" })).unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let mut refused = |paths: &[&str]| match send("item.file", serde_json::json!({ "project": project, "title": "Grade", "paths": paths })) {
            Err(Rejected::Invalid { reason }) => reason,
            other => panic!("{paths:?}: {other:?}"),
        };
        assert_eq!(
            refused(&["crates/hub/src/wiki.rs"]),
            "paths: a task's path is absolute (`/srv/data`) or under the home folder (`~/notes`): `crates/hub/src/wiki.rs` is not; for repo-relative files the task edits, use `touches` instead"
        );
        for paths in [&["./src/lib.rs"][..], &[" src/lib.rs "], &["/srv/footage", "src/lib.rs"]] {
            assert!(refused(paths).ends_with("; for repo-relative files the task edits, use `touches` instead"), "{paths:?}");
        }

        // One character past the most a path may have.
        let long = format!("/{}", "x".repeat(1_024));
        let many: Vec<String> = (0..=TASK_PATHS_MOST).map(|n| format!("/srv/{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        for paths in [&["/"][..], &["~"], &["~/"], &["/a/../b"], &[""], &["  "], &["/srv/a\nb"], &["~/.ssh"], &[long.as_str()], &many] {
            let given: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
            let reason = refused(paths);
            assert_eq!(reason, format!("paths: {}", task_paths_ok(&given).unwrap_err()), "{paths:?}");
            assert!(!reason.contains("touches"), "{paths:?}: {reason}");
        }
        assert_eq!(item_paths_ok(&["/srv/footage/".into(), "~/notes".into()]).unwrap(), ["/srv/footage", "~/notes"]);
    }

    /// The thread placing an item is named to a caller that sees it, and
    /// only to that one: placed by a thread behind a sealed wall, the
    /// refusal is word for word what it says of no thread in particular.
    /// Either way a turn that ended holds nobody back. And the Hive a
    /// placing thread holds back is never told to take a system's item over
    /// with an `item_hold` that would be refused.
    #[test]
    fn a_placing_thread_is_named_only_to_a_caller_that_sees_it() {
        use crate::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut send = |name: &str, args: serde_json::Value| {
            sent += 1;
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 1_000).unwrap_or_else(|why| panic!("{name}: {why:?}")).output
        };
        let made = |output: Output| match output {
            Output::Created { row } => row.id,
            Output::Filed { item, .. } => item.to_string(),
            other => panic!("{other:?}"),
        };
        let open = made(send("project.create", serde_json::json!({ "name": "Spring launch" })));
        let vault = made(send("project.create", serde_json::json!({ "name": "Vault" })));
        let sealed = made(send("compartment.create", serde_json::json!({ "name": "A", "sealed": true })));
        send("project.set_compartment", serde_json::json!({ "project": vault, "compartment": sealed }));
        let mut thread = |project: &str, title: &str| -> ThreadId { made(send("thread.create", serde_json::json!({ "project": project, "title": title }))).parse().unwrap() };
        let (hive, rival, unseen) = (thread(&open, "Hive"), thread(&open, "Hive, too"), thread(&vault, "Hive, sealed"));
        let item: ItemId = made(send("item.file", serde_json::json!({ "project": open, "title": "Merge the kit", "holder": { "kind": "system", "name": "ci" } }))).parse().unwrap();

        let nobody = format!("another Hive thread {PLACING_REFUSAL}");
        const HELD: &str = "an item that closes by hand is closed by its holder; this one is held by the system";
        for (placing, named) in [(&rival, true), (&unseen, false)] {
            store
                .in_test_ctx(Actor::Thread { thread: hive.clone() }, |ctx| {
                    let mut row: Item = ctx.need(item.as_str())?;
                    row.placing = Some(placing.clone());
                    let closes = |ctx: &crate::ctx::Ctx, row: &Item| may_close_by_hand(ctx, row).map_err(Stop::into_rejected).unwrap_err().to_string();
                    let mut by: Thread = ctx.need(placing.as_str())?;
                    by.state = ThreadState::Running;
                    ctx.put(&mut by)?;
                    let refused = check_placing(ctx, &row).map_err(Stop::into_rejected).unwrap_err();
                    let wanted = if named { format!("{placing} {PLACING_REFUSAL}") } else { nobody.clone() };
                    assert!(matches!(&refused, Rejected::Conflict { reason } if *reason == wanted), "{refused:?}");
                    assert!(closes(ctx, &row).ends_with(HELD), "no way over it while it is being placed: {}", closes(ctx, &row));
                    // Its turn over, whatever the row still says.
                    by.state = ThreadState::Warm;
                    ctx.put(&mut by)?;
                    assert!(check_placing(ctx, &row).is_ok(), "{placing}: its turn ended");
                    assert!(closes(ctx, &row).ends_with("; if you mean to close it by hand, take hold with item_hold first"), "{}", closes(ctx, &row));
                    Ok(())
                })
                .unwrap();
        }
    }

    /// A claim's holder is named in a refusal by what its caller sees: a
    /// thread, one it sees, itself too, and never one across a sealed wall
    /// or gone; a routine's run, by its scope's work; the member and the hub,
    /// every one. The words of a close by hand, which `fence` answers before
    /// today, go by it too.
    #[test]
    fn a_claims_holder_is_named_by_what_its_caller_sees() {
        use crate::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut send = |name: &str, args: serde_json::Value| {
            sent += 1;
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 1_000).unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => row.id,
                Output::Filed { item, .. } => item.to_string(),
                _ => String::new(),
            }
        };
        let open = send("project.create", serde_json::json!({ "name": "Spring launch" }));
        let vault = send("project.create", serde_json::json!({ "name": "Vault" }));
        let sealed = send("compartment.create", serde_json::json!({ "name": "A", "sealed": true }));
        send("project.set_compartment", serde_json::json!({ "project": vault, "compartment": sealed }));
        let mut thread = |project: &str, title: &str| -> ThreadId { send("thread.create", serde_json::json!({ "project": project, "title": title })).parse().unwrap() };
        let (me, peer, unseen) = (thread(&open, "Writer"), thread(&open, "Proofs"), thread(&vault, "Term sheet"));
        let item: ItemId = send("item.file", serde_json::json!({ "project": open, "title": "Merge the kit", "holder": { "kind": "system", "name": "ci" } })).parse().unwrap();
        let routine: RoutineId = send(
            "routine.create",
            serde_json::json!({ "scope": { "kind": "project", "project": open }, "name": "Sweep", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up" } }),
        )
        .parse()
        .unwrap();
        let gone: ThreadId = "thr_01JD0000000000000000000099".parse().unwrap();

        for (holder, seen) in [(&me, true), (&peer, true), (&unseen, false), (&gone, false)] {
            for (actor, named) in [
                (Actor::Thread { thread: me.clone() }, seen),
                (Actor::Routine { routine: routine.clone() }, seen),
                (member.clone(), true),
                (Actor::Hub, true),
            ] {
                store
                    .in_test_ctx(actor.clone(), |ctx| {
                        let claim = Claim::new(holder.clone(), 9_000, 7, 1_000);
                        let who = if named { holder.as_str() } else { "another thread" };
                        assert_eq!(claim_holder_named(ctx, &claim)?, who, "{actor:?}");
                        if holder != &me && matches!(actor, Actor::Thread { .. }) {
                            let mut row: Item = ctx.need(item.as_str())?;
                            row.claim = Some(claim);
                            let refused = may_close_by_hand(ctx, &row).map_err(Stop::into_rejected).unwrap_err();
                            assert!(matches!(&refused, Rejected::NotAllowed { reason } if *reason == format!("an item that closes by hand is closed by its holder; {who} holds this one")), "{refused:?}");
                        }
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    /// Every input naming a thing by id (an ask part, a standing approval's
    /// `never`, a proof) goes through `need_thing_reached`: for a thread, a
    /// row across its wall is refused exactly as a missing id, and a
    /// version read of one reads as none.
    #[test]
    fn another_walls_thing_is_refused_as_a_missing_one() {
        use crate::RecordStore;
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut send = |store: &mut SqliteStore, actor: Actor, name: &str, args: serde_json::Value| -> String {
            sent += 1;
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{sent}"), actor, command), 1_000).unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => row.id,
                other => panic!("{name}: {other:?}"),
            }
        };
        let vault = send(&mut store, member.clone(), "project.create", serde_json::json!({ "name": "Vault" }));
        let a = send(&mut store, member.clone(), "compartment.create", serde_json::json!({ "name": "A", "sealed": true }));
        store
            .apply(
                &Envelope::new("move", member.clone(), serde_json::from_value(serde_json::json!({ "name": "project.set_compartment", "args": { "project": vault, "compartment": a } })).unwrap()),
                1_000,
            )
            .unwrap();
        let sealed: ThingId = send(&mut store, member.clone(), "thing.upsert", serde_json::json!({ "key": "k", "project": vault })).parse().unwrap();
        let open: ThingId = send(&mut store, member.clone(), "thing.upsert", serde_json::json!({ "key": "k" })).parse().unwrap();
        let outside: ThreadId = send(&mut store, member.clone(), "thread.create", serde_json::json!({ "title": "Outside" })).parse().unwrap();
        let inside: ThreadId = send(&mut store, member.clone(), "thread.create", serde_json::json!({ "title": "Inside", "project": vault })).parse().unwrap();
        let missing: ThingId = "thg_01JD0000000000000000000000".parse().unwrap();
        for (by, across, own) in [(&outside, &sealed, &open), (&inside, &open, &sealed)] {
            store
                .in_test_ctx(Actor::Thread { thread: by.clone() }, |ctx| {
                    let refused = super::need_thing_reached(ctx, across).map(|_| ()).map_err(Stop::into_rejected).unwrap_err();
                    let gone = super::need_thing_reached(ctx, &missing).map(|_| ()).map_err(Stop::into_rejected).unwrap_err();
                    assert_eq!(
                        serde_json::to_string(&refused).unwrap().replace(across.as_str(), "<id>"),
                        serde_json::to_string(&gone).unwrap().replace(missing.as_str(), "<id>")
                    );
                    assert_eq!(format!("{refused}").replace(across.as_str(), "<id>"), format!("{gone}").replace(missing.as_str(), "<id>"));
                    assert!(super::thing_reached(ctx, across)?.is_none());
                    assert_eq!(super::need_thing_reached(ctx, own)?.id, *own);
                    Ok(())
                })
                .unwrap();
        }
        // The member and the hub reach every wall.
        for actor in [member, Actor::Hub] {
            store
                .in_test_ctx(actor, |ctx| {
                    super::need_thing_reached(ctx, &sealed)?;
                    super::need_thing_reached(ctx, &open)?;
                    Ok(())
                })
                .unwrap();
        }
    }
}
