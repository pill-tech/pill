//! Hive Check-In v2, Slice 3: what Hive manages work with beside the
//! check-in's digest.
//!
//! - An item's lanes and what its work touches (`item.set_scope`), which
//!   the hub's overlap checks ([`hub::Busy`]) and the project's lane WIP
//!   limits read.
//! - How the hub runs a project's check-ins and dispatch
//!   (`project.set_check_in_policy`).
//! - One action on many items (`item.batch`): dispatch, reclaim, close
//!   stale, hold, each item on its own.
//! - Idle claims nudged once, then taken back ([`sweep_idle_claims`]).
//! - Micro check-ins: a focused check-in an event opens (a burst of
//!   closes, much of a role freed, sandbox jobs failing, a new ask for
//!   Hive), its digest at most [`MICRO_DIGEST_MOST_BYTES`].
//!
//! Nothing here names a lane, a role or a channel of its own: every name
//! is the project's.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::command::{BatchAction, ItemBatch, ItemSetScope, ProjectSetCheckInPolicy, SandboxJobFailed, BATCH_ITEMS_MOST};
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::check_in::{claimed_at, cut, fitted, flat, hold_seen, lane_entries, lane_loads_of, project_named, seen_holds, span, stale_floor, AskSight, BehindSight, Line};
use crate::ctx::{self, invalid, not_allowed, Ctx, Stop, R};
use crate::hub::{self, Mark, WorkerStart};
use crate::may;
use crate::reduce::sight::Viewer;
use crate::reduce::why_told;

/// A micro check-in's digest's first line, whole: standing, never news to
/// tell on ([`is_micro_digest`]).
pub const MICRO_DIGEST_HEAD: &str = "Micro check-in digest, counted by the hub for one event (decide from it; the periodic check-in covers the rest):";

/// The most bytes of UTF-8 a micro check-in's digest takes.
pub const MICRO_DIGEST_MOST_BYTES: usize = 2_200;

/// Closes within this long make a burst.
pub const CLOSE_BURST_WINDOW_MS: Millis = 5 * 60 * 1000;
/// How many closes within [`CLOSE_BURST_WINDOW_MS`] make a burst.
pub const CLOSE_BURST_MOST: usize = 3;
/// Sandbox job failures within this long count together.
pub const SANDBOX_FAILURE_WINDOW_MS: Millis = 15 * 60 * 1000;
/// How many sandbox job failures within [`SANDBOX_FAILURE_WINDOW_MS`]
/// open a micro check-in.
pub const SANDBOX_FAILURES_MOST: usize = 3;
/// After a micro check-in for failing sandbox jobs, none again for this long.
pub const SANDBOX_FAILURE_QUIET_MS: Millis = 15 * 60 * 1000;
/// A trigger's last micro check-in is forgotten after this long.
const MARK_KEPT_MS: Millis = 24 * 60 * 60 * 1000;
/// The most items a micro digest names in one line.
const MICRO_NAMED: usize = 6;
/// The most characters of a title a micro digest says.
pub(crate) const TITLE_CHARS: usize = 64;
/// The most characters of a failed turn's reason the hub says on.
pub(crate) const FAILURE_CHARS: usize = 160;
/// The most a lane's limit may be.
const LANE_LIMIT_MOST: u32 = 1_000;
/// The most minutes a policy's timer may be: a year.
const MINUTES_MOST: u32 = 525_600;
/// The most periodic check-ins a claim may stay stalled through.
const CHECK_INS_MOST: u32 = 1_000;
/// The most days before an item is stale: ten years.
const DAYS_MOST: u32 = 3_650;
/// What the idle claim's thread is told as it is nudged, before its item.
pub const NUDGE_HEAD: &str = "Nudge: you hold ";
/// The most characters of a batch's `note`.
const BATCH_NOTE_CHARS_MOST: usize = hub::HOLD_NOTE_CHARS_MOST;
/// The most characters of a batch dispatch's `prompt`.
const BATCH_PROMPT_CHARS_MOST: usize = 8_000;
/// The least time between two sweeps of idle claims on the hub's tick
/// (`SqliteStore::tick`): its timers are counted in minutes.
pub(crate) const IDLE_SWEEP_EVERY_MS: Millis = 60_000;
/// How long after its auto-settle window last started afresh
/// (`settle_after_at`: its background work ending, above all) a thread
/// whose last turn failed keeps its claim from the failed-turn fast
/// reclaim: the seconds before the turn its work ends in starts are a
/// hand-off, not a dead claim. Never more than the project's own
/// `failed_reclaim_mins`. Three minutes: far above a hand-off's seconds,
/// so a claim still dead at its end is taken back here, fenced, as a dead
/// claim (the hub's orphaned-claim watchdog never lets go a live claim of
/// a thread that ran: only its lease lapsing or a reclaim ends it).
/// `item_focus` reads it too: a warm last claimer inside it is in a
/// hand-off.
pub(crate) const FAILED_SETTLE_GRACE_MS: Millis = 3 * 60 * 1000;

fn minutes(mins: u32) -> Millis {
    Millis::from(mins).saturating_mul(60_000)
}

/// Whether a told line is a micro check-in's digest: its first line is
/// [`MICRO_DIGEST_HEAD`], whole (or, folded onto one line, the head and a
/// space).
pub(crate) fn is_micro_digest(line: &str) -> bool {
    line.split('\n').next() == Some(MICRO_DIGEST_HEAD) || line.strip_prefix(MICRO_DIGEST_HEAD).is_some_and(|rest| rest.starts_with(' '))
}

// ------------------------------------------------------------ lanes, touches

/// A lane as kept: trimmed, lower case, `[a-z0-9._/-]`, at most
/// [`LANE_CHARS_MOST`] characters.
pub(crate) fn lane(raw: &str) -> R<String> {
    let lane = raw.trim().to_lowercase();
    if lane.is_empty() {
        return invalid("a lane is empty: name it");
    }
    if lane.chars().count() > LANE_CHARS_MOST {
        return invalid(format!("lane `{}` is over {LANE_CHARS_MOST} characters", cut(&lane, LANE_CHARS_MOST)));
    }
    if !lane.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '/' | '-')) {
        return invalid(format!("lane `{}`: a lane is lower case letters, digits, `.`, `_`, `/` and `-` only", cut(&lane, LANE_CHARS_MOST)));
    }
    Ok(lane)
}

/// An item's lanes as kept: each one [`lane`], each once, in order, at
/// most [`ITEM_LANES_MOST`].
pub(crate) fn lanes_of(raw: &[String]) -> R<Vec<String>> {
    let mut lanes: Vec<String> = Vec::new();
    for named in raw {
        let lane = lane(named)?;
        if !lanes.contains(&lane) {
            lanes.push(lane);
        }
    }
    if lanes.len() > ITEM_LANES_MOST {
        return invalid(format!("an item is in at most {ITEM_LANES_MOST} lanes"));
    }
    Ok(lanes)
}

/// What an item touches, as kept: each trimmed, on one line, at most
/// [`TOUCH_CHARS_MOST`] characters, narrow enough
/// ([`pill_proto::registry::validate_touch_path`]: a specific file, a
/// script or a nested leaf folder, never a crate, app, `src` or feature
/// root), each once, in order, at most [`ITEM_TOUCHES_MOST`]. Only what is
/// written is checked: touches kept before are read as they are.
pub(crate) fn touches_of(raw: &[String]) -> R<Vec<String>> {
    let mut touches: Vec<String> = Vec::new();
    for named in raw {
        let touch = flat(named);
        if touch.is_empty() {
            return invalid("a `touches` path is empty: name specific files or nested leaf folders");
        }
        if touch.chars().count() > TOUCH_CHARS_MOST {
            return invalid(format!("a `touches` path is over {TOUCH_CHARS_MOST} characters"));
        }
        if let Err(why) = pill_proto::registry::validate_touch_path(&touch) {
            return invalid(why);
        }
        if !touches.contains(&touch) {
            touches.push(touch);
        }
    }
    if touches.len() > ITEM_TOUCHES_MOST {
        return invalid(format!("an item names at most {ITEM_TOUCHES_MOST} `touches` paths"));
    }
    Ok(touches)
}

/// Whether the caller is the member or `project`'s own Hive.
fn member_or_hive(ctx: &Ctx, project: &Project) -> R<bool> {
    Ok(match &ctx.actor {
        Actor::Member { .. } => true,
        Actor::Thread { thread } => match ctx.get::<Thread>(thread.as_str())? {
            Some(by) => may::hive(ctx, project, &by)?,
            None => false,
        },
        _ => false,
    })
}

/// `item.set_scope`: the member, the project's own Hive, or the thread
/// holding the item's claim.
pub(crate) fn set_scope(ctx: &mut Ctx, a: &ItemSetScope) -> R<Output> {
    let mut item: Item = ctx.need(a.item.as_str())?;
    if !item.state.owed() {
        return ctx::conflict(format!("the item is {}", item.state.as_str()));
    }
    let Some(project) = item.project.clone() else {
        return invalid("an item in no project has no lanes or touches: its project's policy reads them");
    };
    let project: Project = ctx.need(project.as_str())?;
    let holds_claim = match (&ctx.actor, &item.claim) {
        (Actor::Thread { thread }, Some(claim)) => claim.thread == *thread,
        _ => false,
    };
    if !holds_claim && !member_or_hive(ctx, &project)? {
        return not_allowed("an item's lanes and touches are set by the member, the project's own Hive, or the thread holding its claim");
    }
    if a.lanes.is_none() && a.touches.is_none() {
        return invalid("name `lanes`, `touches` or both");
    }
    if let Some(lanes) = &a.lanes {
        item.lanes = lanes_of(lanes)?;
    }
    if let Some(touches) = &a.touches {
        item.touches = touches_of(touches)?;
    }
    // The claim's own word on its item is activity: idle from now, its
    // nudge and stalled count cleared.
    if holds_claim {
        if let Some(claim) = &mut item.claim {
            claim.touched(ctx.now);
        }
    }
    ctx.put_item(&mut item)?;
    ctx.emit(EventKind::ItemScopeSet, ctx::row_ref(&item), json!({ "lanes": item.lanes, "touches": item.touches, "by": ctx.actor }));
    Ok(Output::Done)
}

// ------------------------------------------------------------------ policy

fn at_most(what: &str, n: Option<u32>, most: u32) -> R<()> {
    match n {
        Some(n) if n > most => invalid(format!("`{what}` is at most {most}")),
        _ => Ok(()),
    }
}

/// `project.set_check_in_policy`: the member, or the project's own Hive.
pub(crate) fn set_policy(ctx: &mut Ctx, a: &ProjectSetCheckInPolicy) -> R<Output> {
    let mut project = project_named(ctx, a.project.as_ref())?;
    if !member_or_hive(ctx, &project)? {
        return not_allowed("a project's check-in policy is set by the member or the project's own Hive");
    }
    let mut policy = project.check_in_policy.clone();
    let mut changed: Vec<&str> = Vec::new();
    if let Some(limits) = &a.lane_limits {
        if limits.len() > LANE_LIMITS_MOST {
            return invalid(format!("at most {LANE_LIMITS_MOST} lanes are limited"));
        }
        let mut kept = BTreeMap::new();
        for (named, limit) in limits {
            let lane = lane(named)?;
            if *limit == 0 || *limit > LANE_LIMIT_MOST {
                return invalid(format!("lane `{lane}`: a limit is 1 to {LANE_LIMIT_MOST} claimed items at once"));
            }
            if kept.insert(lane.clone(), *limit).is_some() {
                return invalid(format!("lane `{lane}` is named twice"));
            }
        }
        policy.lane_limits = kept;
        changed.push("lane_limits");
    }
    at_most("nudge_idle_mins", a.nudge_idle_mins, MINUTES_MOST)?;
    at_most("reclaim_idle_mins", a.reclaim_idle_mins, MINUTES_MOST)?;
    at_most("reclaim_after_check_ins", a.reclaim_after_check_ins, CHECK_INS_MOST)?;
    at_most("stale_item_days", a.stale_item_days, DAYS_MOST)?;
    at_most("failed_reclaim_mins", a.failed_reclaim_mins, MINUTES_MOST)?;
    for (name, given, kept) in [
        ("nudge_idle_mins", a.nudge_idle_mins, &mut policy.nudge_idle_mins),
        ("reclaim_idle_mins", a.reclaim_idle_mins, &mut policy.reclaim_idle_mins),
        ("reclaim_after_check_ins", a.reclaim_after_check_ins, &mut policy.reclaim_after_check_ins),
        ("stale_item_days", a.stale_item_days, &mut policy.stale_item_days),
        ("failed_reclaim_mins", a.failed_reclaim_mins, &mut policy.failed_reclaim_mins),
    ] {
        if given.is_some() {
            *kept = given;
            changed.push(name);
        }
    }
    if let Some(on) = a.micro_check_ins {
        policy.micro_check_ins = on;
        changed.push("micro_check_ins");
    }
    if let Some(on) = a.reactive_stale_work {
        policy.reactive_stale_work = on;
        changed.push("reactive_stale_work");
    }
    if let Some(secs) = a.event_coalesce_secs {
        if secs != 0 && !(EVENT_COALESCE_SECS_LEAST..=EVENT_COALESCE_SECS_MOST).contains(&secs) {
            return invalid(format!("`event_coalesce_secs` is {EVENT_COALESCE_SECS_LEAST} to {EVENT_COALESCE_SECS_MOST}, or 0 for the least"));
        }
        policy.event_coalesce_secs = Some(secs);
        changed.push("event_coalesce_secs");
    }
    if let Some(on) = a.route_item_events_to_owner {
        policy.route_item_events_to_owner = on;
        changed.push("route_item_events_to_owner");
    }
    if let Some(mode) = a.stale_work_idle_wakes {
        policy.stale_work_idle_wakes = mode;
        changed.push("stale_work_idle_wakes");
    }
    if let Some(mins) = a.empty_micro_backoff_mins {
        if mins != 0 && !(EMPTY_MICRO_BACKOFF_MINS_LEAST..=EMPTY_MICRO_BACKOFF_MINS_MOST).contains(&mins) {
            return invalid(format!("`empty_micro_backoff_mins` is {EMPTY_MICRO_BACKOFF_MINS_LEAST} to {EMPTY_MICRO_BACKOFF_MINS_MOST}, or 0 to never hold check-ins back"));
        }
        policy.empty_micro_backoff_mins = Some(mins);
        changed.push("empty_micro_backoff_mins");
    }
    if let Some(roles) = &a.path_conflict_exempt_roles {
        policy.path_conflict_exempt_roles = exempt_roles(ctx, &project.id, roles)?;
        changed.push("path_conflict_exempt_roles");
    }
    // Last, after who may set it: a caller it is not theirs to set is
    // refused alike whatever it names.
    if changed.is_empty() {
        return invalid(
            "name at least one field of the policy to set: `lane_limits`, `nudge_idle_mins`, `reclaim_idle_mins`, `reclaim_after_check_ins`, `stale_item_days`, `micro_check_ins`, `failed_reclaim_mins`, `reactive_stale_work`, `path_conflict_exempt_roles`, `event_coalesce_secs`, `route_item_events_to_owner`, `stale_work_idle_wakes`, or `empty_micro_backoff_mins`",
        );
    }
    project.check_in_policy = policy;
    ctx.put(&mut project)?;
    ctx.emit(EventKind::ProjectCheckInPolicySet, ctx::row_ref(&project), json!({ "changed": changed, "policy": project.check_in_policy, "by": ctx.actor }));
    if a.lane_limits.is_none() {
        return Ok(Output::Done);
    }
    let over_limit_lanes = over_limit_lanes(ctx, &project)?;
    if over_limit_lanes.is_empty() {
        return Ok(Output::Done);
    }
    Ok(Output::CheckInPolicy { over_limit_lanes, note: OVER_LIMIT_NOTE.to_owned() })
}

/// What `project.set_check_in_policy` says beside lanes left over a limit.
pub const OVER_LIMIT_NOTE: &str = "Lane limits block new starts only; active claims over a limit stay claimed until they finish or are reclaimed. Where excess claims are stalled or conflicting, reclaim them (`item_batch` `reclaim`) and sequence their restart (`wait_add`) now to clear the lane; let healthy unblocked claims finish.";

/// The most claimed items an over-limit lane names.
const OVER_LIMIT_ITEMS_MOST: usize = 16;

/// The lanes `project`'s policy limits that hold more open claimed items
/// than their limit, in lane order, each with those items by id (at most
/// [`OVER_LIMIT_ITEMS_MOST`]). Counted as the limit is enforced
/// (`hub::lane_wip_full`): only claims the project's work sees
/// (`BehindSight`), so a claim across a sealed wall takes no room and is
/// neither named nor counted, for the member too. A Hive thread further
/// counts only what it sees itself (`Viewer::sees_item`).
fn over_limit_lanes(ctx: &Ctx, project: &Project) -> R<Vec<OverLimitLane>> {
    let limits = &project.check_in_policy.lane_limits;
    if limits.is_empty() {
        return Ok(Vec::new());
    }
    let mut behind = BehindSight::new(&project.id, None);
    let viewer = match &ctx.actor {
        Actor::Thread { thread } => {
            let by: Thread = ctx.need(thread.as_str())?;
            Some(crate::reduce::sight::Viewer::thread(ctx, &by)?)
        }
        _ => None,
    };
    let mut claimed: Vec<Item> = Vec::new();
    for item in ctx.list::<Item>("project = ? AND state = 'open' AND claim_thread IS NOT NULL", &[Sql::Text(project.id.to_string())])? {
        if item.claim.is_none() || !item.lanes.iter().any(|lane| limits.contains_key(lane)) {
            continue;
        }
        if !behind.sees(ctx, &item)? {
            continue;
        }
        if let Some(viewer) = &viewer {
            if !viewer.sees_item(ctx, &item)? {
                continue;
            }
        }
        claimed.push(item);
    }
    let mut out = Vec::new();
    for (lane, limit) in limits {
        let mut items: Vec<ItemId> = claimed.iter().filter(|i| i.lanes.contains(lane)).map(|i| i.id.clone()).collect();
        let active = u32::try_from(items.len()).unwrap_or(u32::MAX);
        if active <= *limit {
            continue;
        }
        items.sort();
        items.truncate(OVER_LIMIT_ITEMS_MOST);
        out.push(OverLimitLane { lane: lane.clone(), active, limit: *limit, items });
    }
    Ok(out)
}

/// The roles a policy exempts from path overlaps
/// (`CheckInPolicy::path_conflict_exempt_roles`), checked: each a role
/// there is, of `project` or of the workspace; each once, in the order
/// given; at most [`EXEMPT_ROLES_MOST`].
fn exempt_roles(ctx: &Ctx, project: &ProjectId, roles: &[RoleId]) -> R<Vec<RoleId>> {
    /// The most roles a policy exempts from path overlaps.
    const EXEMPT_ROLES_MOST: usize = 64;
    let mut kept: Vec<RoleId> = Vec::with_capacity(roles.len().min(EXEMPT_ROLES_MOST));
    for role in roles {
        if kept.contains(role) {
            continue;
        }
        let Some(row) = ctx.get::<Role>(role.as_str())? else {
            return invalid(format!("path_conflict_exempt_roles: no role `{role}`"));
        };
        let in_scope = match &row.scope {
            Scope::Workspace => true,
            Scope::Project { project: of } => of == project,
        };
        if !in_scope {
            return invalid(format!("path_conflict_exempt_roles: role `{role}` is another project's"));
        }
        if row.built_in.is_some() {
            return invalid(format!("path_conflict_exempt_roles: role `{role}` is one of the hub's built-in jobs, which start no project work"));
        }
        kept.push(role.clone());
    }
    if kept.len() > EXEMPT_ROLES_MOST {
        return invalid(format!("path_conflict_exempt_roles: at most {EXEMPT_ROLES_MOST} roles"));
    }
    Ok(kept)
}

// ------------------------------------------------------------------- batch

/// One item's answer in a batch.
fn refused(item: &ItemId, code: &str, error: impl Into<String>) -> BatchResult {
    BatchResult { item: item.clone(), ok: false, thread: None, code: Some(code.to_owned()), error: Some(error.into()) }
}

/// A refusal's kind as its code: `not_found`, `conflict`, `invalid`, ...
fn rejection_code(rejected: &Rejected) -> String {
    serde_json::to_value(rejected).ok().and_then(|v| v["why"].as_str().map(str::to_owned)).unwrap_or_else(|| "refused".to_owned())
}

fn went(item: &ItemId, thread: Option<ThreadId>) -> BatchResult {
    BatchResult { item: item.clone(), ok: true, thread, code: None, error: None }
}

/// A role of `project` an item may be handed to and started in: one that
/// takes handed work and is not its Hive.
fn worker_role(ctx: &Ctx, project: &ProjectId, role: &RoleId) -> R<Option<Role>> {
    Ok(ctx.get::<Role>(role.as_str())?.filter(|r| {
        r.takes_handovers() && r.project_role != Some(ProjectRole::Hive) && matches!(&r.scope, Scope::Project { project: of } if of == project)
    }))
}

/// A role of `project` an item may be held for: one of its workers
/// ([`worker_role`]), or its Hive (the gate's hand-back to Hive).
fn hold_role(ctx: &Ctx, project: &ProjectId, role: &RoleId) -> R<Option<Role>> {
    if let Some(worker) = worker_role(ctx, project, role)? {
        return Ok(Some(worker));
    }
    Ok(may::project_role(ctx, project, ProjectRole::Hive)?.filter(|hive| hive.id == *role))
}

/// `item.batch`: the member, or the project's own Hive. Each item is
/// checked and done on its own, in its own savepoint: a refused item
/// changes nothing and never undoes another. A hold's words over their
/// bound are cut at a word and an `auto_dispatch` the action has no use
/// for is ignored, each said in `warnings`, never the batch refused. So
/// are the items held already in the same words: held on, nothing renewed.
pub(crate) fn batch(ctx: &mut Ctx, a: &ItemBatch) -> R<Output> {
    let project = project_named(ctx, a.project.as_ref())?;
    if !member_or_hive(ctx, &project)? {
        return not_allowed("`item.batch` is the member's or the project's own Hive's");
    }
    if a.items.is_empty() || a.items.len() > BATCH_ITEMS_MOST {
        return invalid(format!("name 1 to {BATCH_ITEMS_MOST} items"));
    }
    let mut items: Vec<ItemId> = Vec::new();
    for item in &a.items {
        if !items.contains(item) {
            items.push(item.clone());
        }
    }
    let role = match (&a.role, a.action) {
        (Some(id), BatchAction::Hold) => match hold_role(ctx, &project.id, id)? {
            Some(role) => Some(role),
            None => return invalid(format!("{id} is no role of this project an item may be held for")),
        },
        (Some(id), _) => match worker_role(ctx, &project.id, id)? {
            Some(role) => Some(role),
            // Its own Hive's role, named to hand items to Hive: `hold` does.
            None if a.action == BatchAction::Dispatch && hold_role(ctx, &project.id, id)?.is_some() => {
                return invalid(format!("{id} is this project's Hive role, which takes no dispatched work: to park items or hand them to Hive, use `action: \"hold\"` with this `role`"))
            }
            None => return invalid(format!("{id} is no role of this project that takes handed work (its Hive aside)")),
        },
        (None, _) => None,
    };
    if a.action != BatchAction::Hold && (a.reason.is_some() || a.recheck_condition.is_some()) {
        return invalid("`reason` and `recheck_condition` are for `hold`");
    }
    let mut warnings: Vec<String> = Vec::new();
    // `false` asks for what these actions do anyway: nothing to say.
    if !matches!(a.action, BatchAction::Hold | BatchAction::Reclaim) && a.auto_dispatch == Some(true) {
        warnings.push(format!("`auto_dispatch` ignored: it is for `hold` and `reclaim`, not `{}`", a.action.as_str()));
    }
    if a.action != BatchAction::Dispatch && (a.lease_ms.is_some() || a.prompt.is_some() || a.target.is_some()) {
        return invalid("`lease_ms`, `prompt` and `target` are for `dispatch`");
    }
    // Where these workers run, for this dispatch alone: checked once,
    // whole, before any thread is made (reach, and an Isolated VM's hold).
    if let Some(target) = &a.target {
        crate::reduce::targets::check_task_target(ctx, Some(&project.id), target)?;
    }
    if !matches!(a.action, BatchAction::Dispatch | BatchAction::Hold) && a.role.is_some() {
        return invalid("`role` is for `dispatch` and `hold`");
    }
    let hold_words = match (&a.reason, &a.recheck_condition) {
        (Some(reason), Some(recheck)) => {
            let mut fit = |name: &str, text: &str| -> R<String> {
                let (text, cut) = fitted(&format!("`{name}`"), || name.to_owned(), text, CHECK_IN_HOLD_WORDS_MOST)?;
                if let Some(cut) = cut {
                    warnings.push(format!("`{}` cut from {} to {} characters (at most {CHECK_IN_HOLD_WORDS_MOST})", cut.path, cut.was, cut.now));
                }
                Ok(text)
            };
            Some((fit("reason", reason)?, fit("recheck_condition", recheck)?))
        }
        (None, None) => None,
        _ => return invalid("a hold kept in the ledger names both `reason` and `recheck_condition`"),
    };
    if a.note.as_ref().is_some_and(|n| n.chars().count() > BATCH_NOTE_CHARS_MOST) {
        return invalid(format!("`note` is at most {BATCH_NOTE_CHARS_MOST} characters"));
    }
    if a.prompt.as_ref().is_some_and(|p| p.chars().count() > BATCH_PROMPT_CHARS_MOST) {
        return invalid(format!("`prompt` is at most {BATCH_PROMPT_CHARS_MOST} characters"));
    }
    // A bad lease is refused once, whole, before any thread is made for it.
    if let Some(lease) = a.lease_ms {
        crate::reduce::item::checked_lease_until(ctx, lease)?;
    }
    let note = a.note.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
    let caller = match &ctx.actor {
        Actor::Thread { thread } => ctx.get::<Thread>(thread.as_str())?,
        _ => None,
    };
    let mut pass = Pass::new(ctx, &project, a.action)?;
    let mut results = Vec::with_capacity(items.len());
    for id in &items {
        // An item the caller may not see (gone, or across a sealed wall)
        // is one it never named: the same code for both.
        if let Some(by) = &caller {
            if crate::reduce::sight::Viewer::thread(ctx, by)?.item_seen(ctx, id).is_err() {
                results.push(refused(id, "not_found", format!("there is no item {id} this caller may see")));
                continue;
            }
        }
        let Some(item) = ctx.get::<Item>(id.as_str())? else {
            results.push(refused(id, "not_found", format!("there is no item {id}")));
            continue;
        };
        if item.project.as_ref() != Some(&project.id) {
            results.push(refused(id, "not_in_project", "the item is not in this project"));
            continue;
        }
        let mark = Mark::take(ctx)?;
        let done = match a.action {
            BatchAction::Dispatch => pass.dispatch(ctx, item, role.as_ref(), a.lease_ms, a.prompt.as_deref(), a.target.as_ref()),
            BatchAction::Reclaim => reclaim_one(ctx, &project, caller.as_ref(), item, a.auto_dispatch.unwrap_or(false), note.as_deref()),
            BatchAction::CloseStale => close_stale_one(ctx, &project, item, note.as_deref()),
            BatchAction::Hold => pass.hold(ctx, item, role.as_ref(), a.auto_dispatch.unwrap_or(false), hold_words.as_ref(), note.as_deref()),
        };
        match done {
            Ok(result) if result.ok => {
                mark.keep(ctx)?;
                results.push(result);
            }
            Ok(result) => {
                mark.undo(ctx)?;
                results.push(result);
            }
            Err(Stop::No(rejected)) => {
                mark.undo(ctx)?;
                results.push(refused(id, &rejection_code(&rejected), rejected.to_string()));
            }
            Err(other) => {
                mark.undo(ctx)?;
                return Err(other);
            }
        }
    }
    pass.finish(ctx, &project.id)?;
    if !pass.same_words.is_empty() {
        let items = pass.same_words.iter().map(|id| format!("`{id}`")).collect::<Vec<_>>().join(", ");
        warnings.push(format!("same_words: {items} held already in these words: check-ins left not renewed (new words renew them)"));
    }
    let succeeded = u32::try_from(results.iter().filter(|r| r.ok).count()).unwrap_or(u32::MAX);
    let attempted = u32::try_from(results.len()).unwrap_or(u32::MAX);
    Ok(Output::Batched { action: a.action.as_str().to_owned(), attempted, succeeded, failed: attempted - succeeded, results, warnings })
}

/// What one batch carries from item to item: what is under way (counted up
/// as workers start), each role's room, and the ledger's holds to write
/// once. Nothing caps how many one pass starts: role room, lane limits and
/// overlaps bound it.
struct Pass {
    busy: Option<hub::Busy>,
    room: BTreeMap<RoleId, (Option<u32>, i64)>,
    ledger: Option<CheckInLedger>,
    /// For a `hold` by a Hive thread, what it sees of the ledger's holds
    /// (`check_in::hold_seen`): its own sight and its digest's. None for
    /// the member, who sees every hold.
    hive: Option<(crate::reduce::sight::Viewer, BehindSight<'static>)>,
    /// The items a `hold` went through on that the ledger holds already in
    /// the same words, as `project.set_check_in_ledger` skips them.
    same_words: Vec<ItemId>,
}

impl Pass {
    fn new(ctx: &Ctx, project: &Project, action: BatchAction) -> R<Pass> {
        let dispatch = action == BatchAction::Dispatch;
        let hive = match (&ctx.actor, action) {
            (Actor::Thread { thread }, BatchAction::Hold) => match ctx.get::<Thread>(thread.as_str())? {
                Some(by) => Some((crate::reduce::sight::Viewer::thread(ctx, &by)?, BehindSight::new(&project.id, None))),
                None => None,
            },
            _ => None,
        };
        Ok(Pass {
            busy: if dispatch { Some(hub::Busy::of(ctx, &project.id)?) } else { None },
            room: BTreeMap::new(),
            ledger: None,
            hive,
            same_words: Vec::new(),
        })
    }

    /// Starts a worker on one ready item, in `role` or the one it is held
    /// for, if nothing holds it back.
    fn dispatch(&mut self, ctx: &mut Ctx, mut item: Item, role: Option<&Role>, lease: Option<Millis>, prompt: Option<&str>, target: Option<&ExecTarget>) -> R<BatchResult> {
        let id = item.id.clone();
        if item.state != ItemState::Open {
            return Ok(refused(&id, "not_open", format!("the item is {}", item.state.as_str())));
        }
        if item.claim.is_some() {
            return Ok(refused(&id, "claimed", "the item is claimed already"));
        }
        if item.open_waits().next().is_some() {
            return Ok(refused(&id, "blocked", "the item waits on something still open"));
        }
        if item.stuck.is_some() {
            return Ok(refused(&id, "stuck", "the item is said to be stuck: settle that first"));
        }
        // One whose every gate an answered ask or a standing approval lifts
        // goes on, judged for the role it is started in; its gates are
        // lifted, and the approvals used, only as it starts (below), so a
        // refusal before then writes nothing.
        if !item.gate.is_empty() {
            let mut started = item.clone();
            if let Some(role) = role {
                started.holder = Holder::Agent { role: Some(role.id.clone()) };
            }
            if !hub::gates_would_lift(ctx, &started, &mut None)? {
                return Ok(refused(&id, "gated", crate::reduce::item::GATED_CLAIM_REFUSED));
            }
        }
        if !matches!(item.holder, Holder::None | Holder::Agent { .. }) {
            return Ok(refused(&id, "held_elsewhere", format!("the item is held by {}", item.holder.kind())));
        }
        if !hub::outcome_open(ctx, &item)? {
            return Ok(refused(&id, "outcome_closed", "its outcome, or one above it, is not open"));
        }
        if let Some(who) = crate::reduce::item::placing_blocker_named(ctx, &item)? {
            return Ok(refused(&id, "placing", format!("{who} is placing it now")));
        }
        let busy = self.busy.as_mut().expect("a dispatch pass reads what is under way");
        if busy.undecided(ctx, &item)? {
            return Ok(refused(&id, "overlap_undecided", "it overlaps open work nobody has decided about: `item_decide_overlap` decides it"));
        }
        let role = match (role, &item.holder) {
            (Some(role), _) => role.clone(),
            (None, Holder::Agent { role: Some(held) }) => match worker_role(ctx, item.project.as_ref().expect("in the project"), held)? {
                Some(role) => role,
                None => return Ok(refused(&id, "no_role", "the role it is held for takes no handed work here: name `role`")),
            },
            (None, _) => return Ok(refused(&id, "no_role", "it is held for no role: name `role`")),
        };
        // A run of this role handed it on, away from the role (to Hive, to
        // a reviewer, with `auto_dispatch` off), and starting the role on it
        // again by naming `role` overrode that, worker after worker. Only
        // the member does that in one step; Hive hands it back to the role
        // first (`item_hold`, with a note of what is new), and the start
        // reads that hand-on.
        if !matches!(ctx.actor, Actor::Member { .. }) {
            if let Some(back) = hub::handed_back(ctx, &item)?.filter(|back| back.by(&role)) {
                return Ok(refused(
                    &id,
                    "handed_back",
                    format!(
                        "a `{}` run handed it on {} ago: do the next step, or hand it back to `{}` first with `item_hold` (a note of what is new)",
                        flat(&role.name),
                        span(ctx.now.saturating_sub(back.at).max(0)),
                        flat(&role.name)
                    ),
                ));
            }
        }
        if let Some(why) = busy.conflict_reason_for(&item, Some(&role.id)) {
            return Ok(refused(&id, why.code(), why.words()));
        }
        // From inside an Isolated VM, each worker runs in one: by this
        // dispatch's target, else the item's, else its role's, project's or
        // the workspace's.
        // A task that must run at a machine's place runs on that machine,
        // never in a VM: refused so too.
        for resolved in hub::place_targets(ctx, &item, Some(&role.id), target.or(item.target.as_ref()))? {
            crate::reduce::targets::work_held_to_vm(ctx, item.project.as_ref(), Some(&role.id), resolved.as_ref())?;
        }
        let (limit, used) = match self.room.get(&role.id) {
            Some(had) => *had,
            None => {
                let had = (role.at_once, hub::role_used(ctx, &role)?);
                self.room.insert(role.id.clone(), had);
                had
            }
        };
        if limit.is_some_and(|limit| used >= i64::from(limit)) {
            return Ok(refused(&id, "role_full", format!("`{}` has no room ({used}/{})", flat(&role.name), limit.unwrap_or_default())));
        }
        // Held for any role, or another: handed to this one first, in the
        // same savepoint as the start.
        let from = item.holder.clone();
        let to = Holder::Agent { role: Some(role.id.clone()) };
        // Whose doing the worker started on it is: whoever starts it now, a
        // routine's run's or none (invariant 9), as `item.hold` says it of
        // whoever hands it on last. A routine's Hive turn starts the run's
        // worker; a person's start of an item a run filed starts theirs.
        let mark = crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?;
        let marked = item.from_routine != mark;
        item.from_routine = mark;
        if from != to || marked {
            item.holder = to;
            ctx.put_item(&mut item)?;
        }
        if from != item.holder {
            // Handed on as it starts: said, as any hand-over is (undone
            // with the savepoint if the start is refused).
            ctx.emit(
                EventKind::ItemHeld,
                ctx::row_ref(&item),
                json!({ "from": from, "to": item.holder, "note": null, "auto_dispatch": item.auto_dispatch, "cleared": null, "batch": true, BATCH_START: true }),
            );
        }
        // Lifted here, as the caller, before the start runs as the hub; a
        // start refused undoes it with the savepoint.
        if !item.gate.is_empty() && !hub::lift_every_gate(ctx, &mut item, None)? {
            return Ok(refused(&id, "gated", crate::reduce::item::GATED_CLAIM_REFUSED));
        }
        match hub::try_start_worker(ctx, &item, &role, "item.batch", &WorkerStart::Batch { lease, prompt, target })? {
            Ok(thread) => {
                self.room.insert(role.id.clone(), (limit, used + 1));
                if let Some(claimed) = ctx.get::<Item>(id.as_str())? {
                    busy.add_claimed(claimed);
                }
                Ok(went(&id, Some(thread)))
            }
            Err(why) => Ok(refused(&id, "claim_refused", why)),
        }
    }

    /// Keeps one open, unclaimed item from the hub (and hands it to `role`),
    /// its hold kept in the ledger when the words are given.
    fn hold(&mut self, ctx: &mut Ctx, mut item: Item, role: Option<&Role>, auto: bool, words: Option<&(String, String)>, note: Option<&str>) -> R<BatchResult> {
        let id = item.id.clone();
        let mut same_words = false;
        // An item whose hold a Hive would not see (its digest leaves it
        // out) is one it never named, ahead of its state and the ledger's
        // room, as `project.set_check_in_ledger` refuses it.
        if let Some((viewer, work)) = self.hive.as_mut() {
            if !hold_seen(ctx, viewer, work, &id)? {
                return Ok(refused(&id, "not_found", format!("there is no item {id} this caller may see")));
            }
        }
        // Held for a role from inside an Isolated VM: that role's worker
        // runs in one. So does the worker of whoever holds it already, once
        // it is handed on to be started.
        if role.is_some() || (auto && matches!(item.holder, Holder::Agent { .. })) {
            worker_held_to_vm(ctx, &item, role.map(|role| &role.id))?;
        }
        // Handed on to be started where it says: this caller's word now.
        if auto {
            let role = role.map(|role| &role.id).or_else(|| crate::reduce::targets::role_of_holder(&item.holder));
            crate::reduce::targets::task_places_ok(ctx, &item, role, item.target.as_ref())?;
        }
        if item.state != ItemState::Open {
            return Ok(refused(&id, "not_open", format!("the item is {}", item.state.as_str())));
        }
        if item.claim.is_some() {
            return Ok(refused(&id, "claimed", "the item is claimed: reclaim it first"));
        }
        // Another Hive thread placing it mid-turn keeps it, as `item.hold`
        // and a `dispatch` leave it: refused before the ledger or the item
        // changes.
        if let Some(who) = crate::reduce::item::placing_blocker_named(ctx, &item)? {
            return Ok(refused(&id, "placing", format!("{who} is placing it now")));
        }
        if let Some((reason, recheck)) = words {
            let project = item.project.clone().expect("in the project");
            if self.ledger.is_none() {
                self.ledger = Some(ctx.need::<Project>(project.as_str())?.check_in_ledger);
            }
            let ledger = self.ledger.as_mut().expect("read above");
            // A Hive's room counts only the holds it sees, never the
            // member's it is kept from (`project.set_check_in_ledger`).
            let full = match self.hive.as_mut() {
                Some((viewer, work)) => seen_holds(ctx, viewer, work, &ledger.holds)? >= CHECK_IN_HOLDS_MOST,
                None => ledger.holds.len() >= CHECK_IN_HOLDS_MOST,
            };
            match ledger.holds.iter_mut().find(|hold| hold.item == id) {
                // The same words renew nothing: kept as it is, and said.
                Some(hold) if hold.reason == *reason && hold.recheck_condition == *recheck => same_words = true,
                Some(hold) => {
                    hold.reason = reason.clone();
                    hold.recheck_condition = recheck.clone();
                    hold.remaining_check_ins = CHECK_IN_HOLD_CHECK_INS;
                    hold.updated_at = ctx.now;
                }
                None if full => {
                    return Ok(refused(&id, "ledger_full", format!("the check-in ledger holds {CHECK_IN_HOLDS_MOST} items already: place or release some first")));
                }
                None => ledger.holds.push(CheckInHold {
                    item: id.clone(),
                    reason: reason.clone(),
                    recheck_condition: recheck.clone(),
                    remaining_check_ins: CHECK_IN_HOLD_CHECK_INS,
                    updated_at: ctx.now,
                    release_item: None,
                }),
            }
        }
        let from = item.holder.clone();
        if let Some(role) = role {
            item.holder = Holder::Agent { role: Some(role.id.clone()) };
        }
        item.placing = None;
        item.cut_hold = false;
        // A batch hold names no handoff: as `item.hold` with none, the last
        // round's is cleared, so no next worker is told a stale one.
        let had_handoff = item.handoff.take().is_some();
        if auto && !item.auto_dispatch {
            item.auto_dispatch = true;
            item.auto_dispatches = 0;
        }
        // Whose doing the next worker started on it is: whoever handed it
        // on last, a routine's run's or none, as `item.hold` (invariant 9).
        item.from_routine = crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?;
        crate::reduce::item::item_placed_by_caller(ctx, &mut item);
        // What the next run is told, and the check-in says while it is
        // held back (`Item::held_note`).
        item.held_note = hub::note_kept(note);
        ctx.put_item(&mut item)?;
        // An item whose gated ask was approved before the hub cleared gates
        // on an answer is ungated now, as `item.hold` does, so the hub may
        // start it once it is handed on.
        hub::sync_satisfied_gates(ctx, &mut item)?;
        if !auto {
            hub::auto_dispatch_off(ctx, &mut item, "held back by `item.batch`")?;
        }
        let mut said = json!({ "from": from, "to": item.holder, "note": note, "auto_dispatch": item.auto_dispatch, "cleared": null, "batch": true, "has_handoff": false, "handoff_cleared": had_handoff });
        // Held in the ledger alone, until that hold runs out: handed to no
        // role, nor to the hub to start.
        if words.is_some() && role.is_none() && !auto {
            said[LEDGER_HOLD] = json!(true);
        }
        ctx.emit(EventKind::ItemHeld, ctx::row_ref(&item), said);
        if same_words {
            self.same_words.push(id.clone());
        }
        Ok(went(&id, None))
    }

    /// The ledger's holds a `hold` batch changed, written once.
    fn finish(&mut self, ctx: &mut Ctx, project: &ProjectId) -> R<()> {
        let Some(ledger) = self.ledger.take() else { return Ok(()) };
        let mut row: Project = ctx.need(project.as_str())?;
        if row.check_in_ledger.holds == ledger.holds {
            return Ok(());
        }
        row.check_in_ledger.holds = ledger.holds;
        forget_left_held(&mut row);
        row.check_in_ledger.updated_at = Some(ctx.now);
        ctx.put(&mut row)?;
        let l = &row.check_in_ledger;
        ctx.emit(
            EventKind::ProjectCheckInLedgerSet,
            ctx::row_ref(&row),
            json!({ "holds": l.holds.len(), "commitments": l.commitments.len(), "pending_asks": l.pending_asks.len(), "by": ctx.actor }),
        );
        Ok(())
    }
}

/// Refused to a thread inside an Isolated VM where the worker started on
/// `item`, in `role` or else the role it is held for, would run outside one,
/// at a machine's place it must run at too (`targets::work_held_to_vm`), as
/// `item.hold` and a dispatch hold it.
fn worker_held_to_vm(ctx: &Ctx, item: &Item, role: Option<&RoleId>) -> R<()> {
    let role = role.or_else(|| crate::reduce::targets::role_of_holder(&item.holder));
    for resolved in hub::place_targets(ctx, item, role, item.target.as_ref())? {
        crate::reduce::targets::work_held_to_vm(ctx, item.project.as_ref(), role, resolved.as_ref())?;
    }
    Ok(())
}

/// Why a claim whose thread was just started on it is not taken, naming
/// the `opening` that waits ([`hub::opening_comes`]): a reclaim and
/// `item.hold` both say it.
pub(crate) fn opening_comes_words(thread: &ThreadId, opening: &QueuedMessage) -> String {
    format!("{thread} was just started on it and its first turn is about to run: let it run, or cancel its queued message `{}` first (`thread.queued_cancel`)", opening.id)
}

/// Takes one item's claim back from a thread that runs no turn now, nor
/// was just started on it with its first turn still to come.
///
/// For any caller but the member, a claim the project's check-in does not
/// govern (its thread another project's work, across a sealed wall, one of
/// the assistant's conversations, gone, or one the calling thread does not
/// see) is refused the same way before anything of its thread is read: it
/// runs to its lease, and the refusal says nothing of that thread.
fn reclaim_one(ctx: &mut Ctx, project: &Project, caller: Option<&Thread>, item: Item, auto: bool, note: Option<&str>) -> R<BatchResult> {
    let id = item.id.clone();
    if item.state != ItemState::Open {
        return Ok(refused(&id, "not_open", format!("the item is {}", item.state.as_str())));
    }
    let Some(claim) = &item.claim else {
        return Ok(refused(&id, "not_claimed", "the item is not claimed"));
    };
    if !matches!(ctx.actor, Actor::Member { .. }) {
        let governed = match AskSight::new(&project.id, None).governed_claim_thread(ctx, &item, &claim.thread)? {
            Some(thread) => match caller {
                Some(by) => crate::reduce::sight::Viewer::thread(ctx, by)?.sees_other(ctx, &thread)?,
                None => true,
            },
            None => false,
        };
        if !governed {
            return Ok(refused(&id, "ungoverned_claim", "its claim is held from another project or across a wall and runs to its lease"));
        }
    }
    if let Some(thread) = ctx.get::<Thread>(claim.thread.as_str())? {
        match claim_kept_by(ctx, &item, &thread)? {
            Some(ActiveWork::Running) => {
                return Ok(refused(&id, "thread_running", format!("{} is running a turn on it now (or waiting for room): stop it first, or let it finish", thread.id)));
            }
            Some(work @ ActiveWork::WakeToCome) => {
                return Ok(refused(&id, "thread_busy", format!("{} {} now: {WAKE_TO_COME_FIRST}", thread.id, work.words())));
            }
            Some(work) => {
                return Ok(refused(&id, "thread_busy", format!("{} {} now: let it finish, or stop it first", thread.id, work.words())));
            }
            None => {
                if let Some(opening) = hub::opening_comes(ctx, &thread)? {
                    return Ok(refused(&id, "thread_running", opening_comes_words(&thread.id, opening)));
                }
            }
        }
    }
    // Handed on to be started where it says: this caller's word now, held to
    // where it may put work before the claim is taken, as a hold's is.
    if auto {
        if matches!(item.holder, Holder::Agent { .. }) {
            worker_held_to_vm(ctx, &item, None)?;
        }
        crate::reduce::targets::task_places_ok(ctx, &item, crate::reduce::targets::role_of_holder(&item.holder), item.target.as_ref())?;
    }
    let why = note.map_or_else(|| "reclaimed by `item.batch`".to_owned(), |n| format!("reclaimed by `item.batch`: {}", cut(n, 160)));
    // Taken back for the hub to start again: handed on by whoever took it,
    // as `item.hold` (invariant 9). Kept from the hub otherwise, its mark
    // stays until the next hand-on.
    let mut item = item;
    if auto {
        item.from_routine = crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?;
    }
    reclaim_claim(ctx, item, &why, auto, ClaimEndReason::Stopped, json!({}))?;
    Ok(went(&id, None))
}

/// Closes one item untouched past the project's stale age, as `item.close`
/// would by hand: only one that closes by hand, in no outcome (a stale
/// outcome step is re-planned, never closed under what waits on it), and,
/// unless the member asks, held for agents or no one.
fn close_stale_one(ctx: &mut Ctx, project: &Project, mut item: Item, note: Option<&str>) -> R<BatchResult> {
    let id = item.id.clone();
    if item.state != ItemState::Open {
        return Ok(refused(&id, "not_open", format!("the item is {}", item.state.as_str())));
    }
    if item.claim.is_some() {
        return Ok(refused(&id, "claimed", "the item is claimed"));
    }
    if item.open_waits().next().is_some() {
        return Ok(refused(&id, "blocked", "the item waits on something still open"));
    }
    if !matches!(item.closes_on, ClosesOn::Manual) {
        return Ok(refused(&id, "closes_on_mismatch", "the item closes on an answer, an event or a check, never by hand"));
    }
    if !matches!(ctx.actor, Actor::Member { .. }) && !matches!(item.holder, Holder::None | Holder::Agent { .. }) {
        return Ok(refused(&id, "held_elsewhere", format!("the item is held by {}: never a thread's to close", item.holder.kind())));
    }
    if item.outcome.is_some() {
        return Ok(refused(&id, "has_outcome", "the item is a step of an outcome: re-plan it there, or close it by hand"));
    }
    let days = project.check_in_policy.stale_days();
    if days == 0 {
        return Ok(refused(&id, "not_stale", "the project's policy has no stale age (`stale_item_days` 0)"));
    }
    match stale_floor(ctx, days)? {
        None => return Ok(refused(&id, "not_stale", format!("the record keeps no history {days}+ days old yet (none, or let go of): nothing in it reads as stale"))),
        // Touched as of its own last write (`Item::own_revision`), as the
        // digest's Stale reads it: never the record's recount of what waits
        // behind it, which a waiter across a wall moves.
        Some(before) if item.own_revision().0 > before => return Ok(refused(&id, "not_stale", format!("it was touched within {days} days"))),
        Some(_) => {}
    }
    let said = note.map_or_else(|| format!("closed as stale: untouched {days}+ days"), |n| cut(n, 400));
    let proof = Proof { what: ProofOf::Manual { note: said }, at: ctx.now, by: ctx.actor.clone(), version: None, result: None, tags: Vec::new() };
    hub::close_item(ctx, &mut item, proof)?;
    Ok(went(&id, None))
}

/// Takes an item's claim back: the claim cleared, its thread fenced off
/// (what it says of the item later is refused until it claims it again),
/// the hub starting it again only with `auto`, and `item.claim_reclaimed`
/// said.
/// `how`: how the claim reads in the item's `past_claims`.
pub(crate) fn reclaim_claim(ctx: &mut Ctx, mut item: Item, why: &str, auto: bool, how: ClaimEndReason, extra: serde_json::Value) -> R<()> {
    let Some(claim) = item.claim.clone() else { return Ok(()) };
    let tried = crate::reduce::targets::thread_runs_at(ctx, &claim.thread)?;
    item.fenced = Some(Fenced { thread: claim.thread.clone(), epoch: claim.epoch, why: why.to_owned(), tried });
    hub::clear_claim(ctx, &mut item, how);
    item.stuck = None;
    if auto && !item.auto_dispatch {
        item.auto_dispatch = true;
        item.auto_dispatches = 0;
    }
    if auto {
        crate::reduce::item::item_placed_by_caller(ctx, &mut item);
    }
    ctx.put_item(&mut item)?;
    if !auto {
        hub::auto_dispatch_off(ctx, &mut item, why)?;
    }
    let mut detail = json!({ "thread": claim.thread, "epoch": claim.epoch, "why": why, "auto_dispatch": auto, "by": ctx.actor });
    if let (Some(detail), serde_json::Value::Object(extra)) = (detail.as_object_mut(), extra) {
        detail.extend(extra);
    }
    ctx.emit(EventKind::ItemClaimReclaimed, ctx::row_ref(&item), detail);
    hub::notify_claim_revoked(ctx, &item, &claim.thread, why)?;
    Ok(())
}

// -------------------------------------------------------------- idle claims

/// The mark in an `item.held` event's detail of an `item.batch` hold kept in
/// the check-in's ledger alone, until it runs out there: it hands the item
/// on to no one (`check_in::handed_on_since_lost`).
pub(crate) const LEDGER_HOLD: &str = "ledger_hold";

/// The mark in an `item.held` event's detail of the hand-over an
/// `item.batch` dispatch makes as it starts a worker in a role
/// (`reduce::item::only_started`), never one of its holds.
pub(crate) const BATCH_START: &str = "batch_start";

/// What keeps a claim's thread at work while no turn of its own may run:
/// the one answer the idle sweep, a reclaim, the digest's stalled claims
/// and `item.hold` ([`claim_kept_by`]), and a role's room
/// ([`thread_active_work`]) all read. A revocation notice reads it with the
/// thread's own turn left out ([`work_beside_turn`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActiveWork {
    /// It runs a turn, or waits for room to run one.
    Running,
    /// It holds background work (`thread.holds_work`).
    HoldsWork,
    /// A job it started, or whose end wakes it, is queued or running.
    LiveJob,
    /// It waits on its helpers, or a helper under it is at work.
    ActiveHelper,
    /// It waits on a peer's answer (`thread.waiting_on`).
    WaitingOnPeer,
    /// At rest, with something set to wake it: a pending wake, a board
    /// watch or a live board schedule. It keeps its claim, and is no work
    /// under way: said by [`claim_kept_by`] alone.
    WakeToCome,
}

/// What whoever would take a claim kept by [`ActiveWork::WakeToCome`] does
/// first: there is no turn or job of it to stop.
pub(crate) const WAKE_TO_COME_FIRST: &str = "let it wake, or tell it to hand the item on (`thread_send`), first";

impl ActiveWork {
    /// What the thread does, as a refusal says it after the thread's id.
    pub(crate) fn words(self) -> &'static str {
        match self {
            ActiveWork::Running => "is running a turn (or waiting for room)",
            ActiveWork::HoldsWork => "holds background work running",
            ActiveWork::LiveJob => "has a job queued or running",
            ActiveWork::ActiveHelper => "has a helper at work (or waits on its helpers)",
            ActiveWork::WaitingOnPeer => "waits on a peer's answer",
            ActiveWork::WakeToCome => "waits on a wake, a board watch or a board schedule set to wake it",
        }
    }

    /// The same in a word or two, as the digest marks a discussion with it
    /// (`(at work: helpers running)`).
    pub(crate) fn mark(self) -> &'static str {
        match self {
            ActiveWork::Running => "turn under way",
            ActiveWork::HoldsWork => "background work running",
            ActiveWork::LiveJob => "job running",
            ActiveWork::ActiveHelper => "helpers running",
            ActiveWork::WaitingOnPeer => "waiting on a peer",
            ActiveWork::WakeToCome => "wake to come",
        }
    }
}

/// A queued or running job's filter, the thread bound to `?1`: one it
/// started or one whose end wakes it. Found through the job index on
/// [`crate::schema::JOB_ACTIVE`] among the live jobs alone, never by
/// reading every job the workspace ever ran.
pub(crate) fn live_job_of_thread_sql() -> String {
    format!("({}) = 1 AND (json_extract(body, '$.thread') = ?1 OR json_extract(body, '$.notify_thread') = ?1)", crate::schema::JOB_ACTIVE)
}

/// The most helpers deep [`thread_active_work`] reads under a thread.
const HELPER_DEPTH_MOST: usize = 8;

/// What keeps `thread` at work now, if anything ([`ActiveWork`]): a turn
/// running or waiting for room; background work it holds (even parked);
/// else, unless it is archived or parked, a queued or running job of its
/// own or one whose end wakes it, helpers it waits on by name or a helper
/// under it at work, or a wait on a peer's answer. A helper idle with none
/// of these (warm, asleep, parked) keeps nothing at work, nor does a wait
/// on helpers with no end while none is at work. A message queued for it
/// alone is no work: a nudged idle thread has its nudge queued.
/// Every read is through an index: the live jobs, a thread's helpers.
pub(crate) fn thread_active_work(ctx: &Ctx, thread: &Thread) -> R<Option<ActiveWork>> {
    let mut seen = std::collections::HashSet::new();
    active_work_within(ctx, thread, &mut seen, 0)
}

/// What keeps `thread` at work beside a turn of its own, if anything:
/// [`thread_active_work`] with the turn it runs, or waits for room to run,
/// left out. What is still under way once that turn is over.
pub(crate) fn work_beside_turn(ctx: &Ctx, thread: &Thread) -> R<Option<ActiveWork>> {
    let mut seen = std::collections::HashSet::from([thread.id.clone()]);
    work_beside_turn_within(ctx, thread, &mut seen, 0)
}

fn active_work_within(ctx: &Ctx, thread: &Thread, seen: &mut std::collections::HashSet<ThreadId>, depth: usize) -> R<Option<ActiveWork>> {
    seen.insert(thread.id.clone());
    if matches!(thread.state, ThreadState::Running | ThreadState::Queued) {
        return Ok(Some(ActiveWork::Running));
    }
    work_beside_turn_within(ctx, thread, seen, depth)
}

fn work_beside_turn_within(ctx: &Ctx, thread: &Thread, seen: &mut std::collections::HashSet<ThreadId>, depth: usize) -> R<Option<ActiveWork>> {
    if thread.state == ThreadState::Archived {
        return Ok(None);
    }
    if thread.holds_work {
        return Ok(Some(ActiveWork::HoldsWork));
    }
    if thread.state == ThreadState::Parked {
        return Ok(None);
    }
    if ctx.count(RowKind::Job, &live_job_of_thread_sql(), &[Sql::Text(thread.id.to_string())])? > 0 {
        return Ok(Some(ActiveWork::LiveJob));
    }
    // Helpers it waits on, named (let go of as each settles). A wait with
    // no end (`helper_wait_indefinite`) stays set after its helpers settle:
    // it is work only while a helper under it is, as read below.
    if !thread.waits_on_helpers.is_empty() {
        return Ok(Some(ActiveWork::ActiveHelper));
    }
    if depth < HELPER_DEPTH_MOST {
        for helper in ctx.list::<Thread>(crate::reduce::check_ins::HELPER_LIVE, &[Sql::Text(thread.id.to_string())])? {
            if seen.contains(&helper.id) {
                continue;
            }
            if active_work_within(ctx, &helper, seen, depth + 1)?.is_some() {
                return Ok(Some(ActiveWork::ActiveHelper));
            }
        }
    }
    if thread.waiting_on.is_some() {
        return Ok(Some(ActiveWork::WaitingOnPeer));
    }
    Ok(None)
}

/// A thread's pending wakes, its board watches and its live board
/// schedules, the thread bound to `?`: each by the index on its column. A
/// watch or a schedule counts only while its board's project is active: a
/// paused or stopped one holds its schedules, and nobody works on its board.
const WAKES_OF_THREAD: [(RowKind, &str); 3] = [
    (RowKind::Wake, "target_id = ? AND state = 'pending'"),
    (RowKind::BoardWatch, "thread = ? AND EXISTS (SELECT 1 FROM r_project p WHERE p.id = r_board_watch.project AND p.gone = 0 AND p.state = 'active')"),
    (RowKind::BoardSchedule, "by = ? AND state = 'live' AND EXISTS (SELECT 1 FROM r_project p WHERE p.id = r_board_schedule.project AND p.gone = 0 AND p.state = 'active')"),
];

/// Whether a wake is pending on `item` that is told to the thread at work on
/// it as it fires (`hub::fire_wake_into`): one of its own waits on a time or
/// an event, a hold until a time, a park, or one set on it by hand. All but
/// the one for the event it closes on, which comes to close it, never to
/// wake its worker (as `run::claimed_item_wakes` reads them).
fn wake_to_come_on(ctx: &Ctx, item: &Item) -> R<bool> {
    let mut pending = ctx.list::<Wake>("target_id = ? AND state = 'pending'", &[Sql::Text(item.id.to_string())])?;
    if let ClosesOn::Event { pattern } = &item.closes_on {
        if let Some(at) = pending.iter().position(|wake| wake.due_at.is_none() && wake.event.as_ref() == Some(pattern)) {
            pending.remove(at);
        }
    }
    Ok(!pending.is_empty())
}

/// What keeps `thread`'s claim on `item` its own now, if anything: its work
/// under way ([`thread_active_work`]), or else something set to wake it
/// ([`ActiveWork::WakeToCome`]), as one that waits on something outside the
/// hub leaves. The idle sweep, a reclaim, `item.hold` and the digest's
/// stalled claims go by this; a role's room goes by the work alone, so a
/// thread asleep until its wake takes no slot.
///
/// Never for a thread whose last turn failed ([`failed_turn`]): a dead
/// claim is no less dead for a wake, as it is none for the member's answer.
/// Nor for a claim nudged and not renewed since: only its own word on its
/// item clears a nudge ([`Claim::touched`]), and its clock, frozen as it was
/// nudged ([`last_active`]), would have it taken back the moment the wake
/// fires, before the turn that brings.
/// The claim still ends with its lease, however long the wait.
pub(crate) fn claim_kept_by(ctx: &Ctx, item: &Item, thread: &Thread) -> R<Option<ActiveWork>> {
    if let Some(work) = thread_active_work(ctx, thread)? {
        return Ok(Some(work));
    }
    let nudged = item.claim.as_ref().is_some_and(|claim| claim.nudged_at.is_some());
    if nudged || !matches!(thread.state, ThreadState::Warm | ThreadState::Asleep) || failed_turn(thread).is_some() {
        return Ok(None);
    }
    for (kind, of_thread) in WAKES_OF_THREAD {
        if ctx.count(kind, of_thread, &[Sql::Text(thread.id.to_string())])? > 0 {
            return Ok(Some(ActiveWork::WakeToCome));
        }
    }
    // One on the item is told to that thread only if it sees the item.
    if wake_to_come_on(ctx, item)? && Viewer::thread(ctx, thread)?.sees_item(ctx, item)? {
        return Ok(Some(ActiveWork::WakeToCome));
    }
    Ok(None)
}

/// Whether `thread` does nothing now that keeps its claim on `item` from
/// idling: nothing keeps the claim its own ([`claim_kept_by`]: a turn
/// running or waiting for room, background work, a live job, a helper at
/// work, a wait on a peer, something set to wake it), it is not blocked on
/// an ask, waits on no open ask of the member's it raised, and is none of
/// the project's own Hive threads.
pub(crate) fn idle(ctx: &Ctx, item: &Item, thread: &Thread) -> R<bool> {
    if claim_kept_by(ctx, item, thread)?.is_some() || hives_own(ctx, thread)? {
        return Ok(false);
    }
    let asks = ctx.list::<Ask>("thread = ? AND state = 'open'", &[Sql::Text(thread.id.to_string())])?;
    Ok(!asks.iter().any(own_ask_holds))
}

/// Whether a thread is one of its project's own Hive threads (a check-in, a
/// discussion): a claim it holds is Hive's to manage, never nudged or taken
/// back by the hub.
pub(crate) fn hives_own(ctx: &Ctx, thread: &Thread) -> R<bool> {
    let Some(project) = &thread.project else { return Ok(false) };
    let Some(hive) = may::project_role(ctx, project, ProjectRole::Hive)? else { return Ok(false) };
    Ok(thread.role.as_ref() == Some(&hive.id) || hub::is_check_in(thread))
}

/// Whether an open ask keeps the thread that raised it from idling: it
/// blocks it, whoever it is for, or is for the member (not `for_hive`).
/// Read here alone for the sweep ([`idle`]) and for what the digest says
/// the sweep will do, so they agree.
pub(crate) fn own_ask_holds(ask: &Ask) -> bool {
    ask.blocking || ask.for_hive.is_none()
}

/// The turn a thread's last turn failed in, while it runs nothing since
/// (warm or asleep): a thread whose provider is down, or whose harness
/// cannot start, rather than one at work. The digest's failed claims, the
/// idle clock and the fast reclaim of a dead claim all read it here, so
/// they agree.
pub(crate) fn failed_turn(thread: &Thread) -> Option<&TurnOver> {
    if !matches!(thread.state, ThreadState::Warm | ThreadState::Asleep) {
        return None;
    }
    thread.last_turn.as_ref().filter(|turn| turn.how == HowEnded::Failed)
}

/// The last wake fired on a row (a thread, or an item), the row bound to
/// `?`: a wake set for it, or one a board watch or schedule made as it woke
/// its thread. By the index on what a wake is for.
fn last_fired_sql() -> String {
    format!("SELECT MAX(json_extract(body, '$.fired_at')) FROM {} WHERE gone = 0 AND target_id = ? AND state = 'fired'", crate::schema::table(RowKind::Wake))
}

/// When a wake last fired on `thread` or on the `item` it claims, if one
/// did.
fn last_woken(ctx: &Ctx, item: &Item, thread: &Thread) -> R<Option<Millis>> {
    let mut statement = ctx.conn.prepare_cached(&last_fired_sql())?;
    let mut last = None;
    for id in [thread.id.as_str(), item.id.as_str()] {
        last = last.max(statement.query_row([id], |row| row.get::<_, Option<Millis>>(0))?);
    }
    Ok(last)
}

/// When a claim was last active. Not nudged yet: the latest of its claim,
/// its own word on its item, its thread's last doing and the last wake that
/// fired for it ([`last_woken`]: it kept the claim until then, and the turn
/// it brings starts on a fresh clock, never swept before it). Nudged: the
/// activity frozen as it was nudged (else its claim's time), whatever its
/// thread did since, so the nudge's own turn never restarts the clock;
/// only the claim's own word on its item does ([`Claim::touched`]), or the
/// ask that blocked its thread or held its item settling
/// (`hub::top_up_unblocked_claims`, `hub::top_up_held_claim`). A thread
/// whose last turn failed ([`failed_turn`]) did nothing for its claim in
/// it: neither that turn's end nor its last progress counts.
pub(crate) fn last_active(ctx: &Ctx, item: &Item, claim: &Claim, thread: &Thread) -> R<Option<Millis>> {
    if claim.nudged_at.is_some() {
        return Ok(match claim.active_at {
            Some(at) => Some(at),
            None => claimed_at(ctx, claim)?,
        });
    }
    if failed_turn(thread).is_some() {
        return Ok([claimed_at(ctx, claim)?, claim.active_at, thread.running_since].into_iter().flatten().max());
    }
    Ok([claimed_at(ctx, claim)?, claim.active_at, thread.last_turn.as_ref().map(|turn| turn.at), thread.running_since, thread.last_at, last_woken(ctx, item, thread)?]
        .into_iter()
        .flatten()
        .max())
}

/// How long a claim has been idle: since it was last active ([`last_active`]).
fn idle_for(ctx: &Ctx, item: &Item, claim: &Claim, thread: &Thread) -> R<Millis> {
    Ok(last_active(ctx, item, claim, thread)?.map_or(0, |at| ctx.now.saturating_sub(at).max(0)))
}

/// Whether an item's claim is out of the idle sweep: one said to be stuck,
/// or waiting on something still open, waits on purpose. Its stuck reason
/// is never wiped by a reclaim, nor its thread nudged over it.
pub(crate) fn waits_on_purpose(item: &Item) -> bool {
    item.stuck.is_some() || item.open_waits().next().is_some()
}

/// The turn a thread's last turn failed in ([`failed_turn`]) once the claim
/// it holds is due back as a dead one: `failed_reclaim_mins` after that
/// failure, or after the claim when it was made since (a thread started on
/// it that failed at once is given the same time). Not while its
/// auto-settle window started afresh moments ago
/// ([`FAILED_SETTLE_GRACE_MS`], at most the policy's own time): background
/// work outliving the failure just ended, and the turn it ends in is about
/// to start. Once that grace is over with no new turn, it is due. Read here
/// alone for the idle sweep and for what the digest says the sweep will do,
/// so they agree.
pub(crate) fn failed_claim_due<'t>(ctx: &Ctx, policy: &CheckInPolicy, claim: &Claim, thread: &'t Thread) -> R<Option<&'t TurnOver>> {
    let mins = policy.failed_reclaim_mins();
    let Some(turn) = failed_turn(thread).filter(|_| mins > 0) else { return Ok(None) };
    let since = turn.at.max(claimed_at(ctx, claim)?.unwrap_or(Millis::MIN));
    let grace = FAILED_SETTLE_GRACE_MS.min(minutes(mins));
    let handing_off = thread.settle_after_at.is_some_and(|at| ctx.now.saturating_sub(at) < grace);
    Ok((ctx.now.saturating_sub(since) >= minutes(mins) && !handing_off).then_some(turn))
}

/// Whether an open `ask` about `item` holds it for the member's answer: one
/// for the member (not `for_hive`), blocking, or any on a gated item.
pub(crate) fn holds_for_member(ask: &Ask, item: &Item) -> bool {
    ask.for_hive.is_none() && (ask.blocking || !item.gate.is_empty())
}

/// Whether an open ask for the member, whoever raised it, is about `item`
/// and holds it ([`holds_for_member`]). Only one that `sees` takes in
/// counts. Read here alone for the idle sweep and for what the digest says
/// the sweep will do, so they agree.
pub(crate) fn member_ask_holds(ctx: &Ctx, item: &Item, mut sees: impl FnMut(&Ask) -> R<bool>) -> R<bool> {
    for ask in ctx.list::<Ask>(crate::schema::OPEN_ASKS_OF_ITEM, &[Sql::Text(item.id.to_string())])? {
        if holds_for_member(&ask, item) && sees(&ask)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// [`member_ask_holds`] as `project`'s digest sees asks ([`AskSight`], read
/// for no caller): one across a sealed wall never keeps a claim, nor tells
/// of itself by keeping it. Nor does one a draft of a thread since removed
/// was merged into: whose that was cannot be told, so the sweep and the
/// digest both take it as not there.
pub(crate) fn waits_on_member(ctx: &Ctx, project: &ProjectId, item: &Item) -> R<bool> {
    let mut sight = AskSight::new(project, None);
    member_ask_holds(ctx, item, |ask| sight.sees(ctx, ask))
}

/// How long idle a claim is stalled, for `reclaim_after_check_ins`: the
/// nudge's time, or its default when nudges are off.
pub(crate) fn stalled_after(policy: &CheckInPolicy) -> Millis {
    match policy.nudge_mins() {
        0 => minutes(DEFAULT_NUDGE_IDLE_MINS),
        mins => minutes(mins),
    }
}

/// What a claim's thread is told as it is nudged.
fn nudge_line(item: &Item, idle_ms: Millis) -> String {
    format!(
        "{NUDGE_HEAD}`{}` ({}) and have done nothing on it for {}. Carry on and renew the claim (`item_renew`), say why it is stuck (`item_stuck`), or let it go (`item_release`).",
        item.id,
        cut(&item.title, TITLE_CHARS),
        span(idle_ms)
    )
}

/// Each active project's idle claims, on the hub's tick: one whose thread's
/// last turn failed `failed_reclaim_mins` ago or more ([`failed_turn`]), one
/// idle past `reclaim_idle_mins`, or one stalled through
/// `reclaim_after_check_ins` periodic check-ins, is taken back
/// ([`reclaim_claim`]: a dead one is never started again and Hive is told;
/// a stalled one the hub may start is started again, Hive told only when
/// it is not); else
/// one idle past `nudge_idle_mins` and not nudged yet has its thread told
/// once. A claim whose thread is at work or to be woken ([`claim_kept_by`]:
/// it runs or waits for room, holds background work, has a job queued or
/// running, a helper at work or helpers it waits on, waits on a peer's
/// answer, or has a wake, a board watch or a board schedule set to wake it)
/// or waits on an ask is never idle, and one whose item the member's answer
/// holds ([`waits_on_member`]), whoever asked, is left alone, but for a
/// dead one: no answer brings its thread back. Each claim is swept in its
/// own savepoint: one that cannot be swept is left as it was and never
/// stops the tick.
pub(crate) fn sweep_idle_claims(ctx: &mut Ctx) -> R<()> {
    if ctx.get::<Workspace>(WORKSPACE_KEY)?.is_some_and(|w| w.hub_state != HubState::Running) {
        return Ok(());
    }
    for project in ctx.list::<Project>("state = 'active'", &[])? {
        if hub::held(&project) {
            continue;
        }
        let policy = &project.check_in_policy;
        let soonest = [policy.nudge_mins(), policy.reclaim_mins()].into_iter().filter(|m| *m > 0).min();
        let on_failure = policy.failed_reclaim_mins() > 0;
        if soonest.is_none() && policy.reclaim_check_ins() == 0 && !on_failure {
            continue;
        }
        // Only claims made long enough ago to be past a timer, counted
        // stalled at a check-in, or whose thread's last turn failed (however
        // fresh the claim), are read whole.
        let cutoff = soonest.map_or(Millis::MIN, |mins| ctx.now.saturating_sub(minutes(mins)));
        let candidates = ctx.list::<Item>(
            &format!(
                "project = ? AND state = 'open' AND claim_thread IS NOT NULL \
                 AND (IFNULL(json_extract(body, '$.claim.claimed_at'), 0) <= ? OR IFNULL(json_extract(body, '$.claim.idle_check_ins'), 0) > 0 \
                 OR (? AND EXISTS (SELECT 1 FROM {} t WHERE t.id = claim_thread AND t.gone = 0 AND t.state IN ('warm', 'asleep') \
                     AND json_extract(t.body, '$.last_turn.how') = 'failed')))",
                crate::schema::table(RowKind::Thread)
            ),
            &[Sql::Text(project.id.to_string()), Sql::Integer(cutoff), Sql::Integer(i64::from(on_failure))],
        )?;
        for item in candidates {
            let mark = Mark::take(ctx)?;
            let id = item.id.clone();
            match sweep_one(ctx, &project, item) {
                Ok(()) => mark.keep(ctx)?,
                Err(why) => {
                    mark.undo(ctx)?;
                    eprintln!("pill-record: the idle claim on {id} was not swept ({why:?}); left as it was");
                }
            }
        }
    }
    Ok(())
}

fn sweep_one(ctx: &mut Ctx, project: &Project, mut item: Item) -> R<()> {
    let Some(claim) = item.claim.clone() else { return Ok(()) };
    if waits_on_purpose(&item) {
        return Ok(());
    }
    // A thread that is gone holds its claim until its lease lapses.
    let Some(thread) = ctx.get::<Thread>(claim.thread.as_str())? else { return Ok(()) };
    // One the project does not govern (the item moved here from the
    // thread's own project, or across a sealed wall) runs to its lease:
    // never nudged, never taken back, its thread never told of the item.
    if !claim_governed_by_project(ctx, &project.id, &item, &thread)? {
        return Ok(());
    }
    if !idle(ctx, &item, &thread)? {
        return Ok(());
    }
    let policy = &project.check_in_policy;
    // A thread whose last turn failed holds a dead claim: taken back soon
    // after that failure ([`failed_claim_due`]), whatever the idle timers
    // say, so an outage never pins its items for a day. Nor does another
    // thread's ask about the item keep it: the answer wakes the thread that
    // asked, never this one, and the item stays held back without a claim
    // (`hub::item_has_blocking_ask`).
    if let Some(turn) = failed_claim_due(ctx, policy, &claim, &thread)? {
        let failed_ms = ctx.now.saturating_sub(turn.at).max(0);
        // Why it failed is said to the project's Hive alone, as it may be
        // told it (`why_told`). The item and its events are read by threads
        // of other projects too: they say that it failed, and which turn.
        let reason = why_told::last_turn(ctx, &why_told::Reader::check_in(ctx, &project.id), &thread).map(|r| cut(&r, FAILURE_CHARS)).filter(|r| !r.is_empty());
        let why = format!("its thread failed {} ago", span(failed_ms));
        let title = item.title.clone();
        reclaim_claim(
            ctx,
            item.clone(),
            &format!("reclaimed by the hub: {why}"),
            false,
            ClaimEndReason::TimedOut,
            json!({ "failed_ms": failed_ms, "failed_turn": turn.turn }),
        )?;
        // Told to the project's check-in, never a worker of its own per
        // item: an outage takes back many at once, and they fold.
        let about = RowRef::new(RowKind::Project, project.id.to_string());
        hub::tell_hive(ctx, &project.id, about, &format!("A dead claim was taken back: {} (`{}`): {why}{}", cut(&title, TITLE_CHARS), item.id, reason.map_or_else(String::new, |r| format!(": {r}"))))?;
        return Ok(());
    }
    if waits_on_member(ctx, &project.id, &item)? {
        return Ok(());
    }
    // The idle timers need no such grace: background work ending is
    // activity on each claim not nudged yet (`auto_settle::holds_work`), so
    // its clock starts again from then. A nudged claim's clock moves only
    // on its own word (`last_active`), work ending or not.
    let last = last_active(ctx, &item, &claim, &thread)?;
    let idle_ms = last.map_or(0, |at| ctx.now.saturating_sub(at).max(0));
    let by_time = policy.reclaim_mins() > 0 && idle_ms >= minutes(policy.reclaim_mins());
    let by_count = policy.reclaim_check_ins() > 0 && claim.idle_check_ins >= policy.reclaim_check_ins();
    if by_time || by_count {
        let why = if by_time {
            format!("its thread was idle {}", span(idle_ms))
        } else {
            format!("it stayed stalled through {} check-ins", claim.idle_check_ins)
        };
        // The item keeps its `auto_dispatch`: one the hub may start is
        // started again at once, by a fresh worker (the hub's starts stay
        // capped), and Hive is told only when the hub does not start it
        // (`hub::react`, on `ItemClaimReclaimed`).
        let auto = item.auto_dispatch;
        reclaim_claim(
            ctx,
            item,
            &format!("reclaimed by the hub: {why}"),
            auto,
            ClaimEndReason::TimedOut,
            json!({ "idle_ms": idle_ms, "idle_check_ins": claim.idle_check_ins, "stalled": why }),
        )?;
        return Ok(());
    }
    let nudge = policy.nudge_mins();
    if nudge > 0 && idle_ms >= minutes(nudge) && claim.nudged_at.is_none() {
        hub::queue_told(ctx, &claim.thread, &nudge_line(&item, idle_ms))?;
        if let Some(kept) = &mut item.claim {
            // Idle from its last activity before the nudge, from now on.
            kept.nudged_at = Some(ctx.now);
            kept.active_at = last.or(kept.active_at);
        }
        ctx.put_item(&mut item)?;
        ctx.emit(EventKind::ItemClaimNudged, ctx::row_ref(&item), json!({ "thread": claim.thread, "idle_ms": idle_ms }));
    }
    Ok(())
}

/// Whether `project`'s check-in policy governs `thread`'s claim on `item`:
/// never for one of the assistant's conversations (`held_from_work`: the
/// owner's assistant thread or a contact's conversation, whose turns are
/// private and never a project's to nudge, count, take back or read), nor
/// for another project's work (a thread of another project, or a helper
/// outside projects under one: neither renews a claim here, its item moved
/// in from that project); else only when the thread still sees the item,
/// across no sealed wall either way (an ordinary Home thread on an open
/// project's item is governed; one whose item moved behind a sealed wall
/// is not).
pub(crate) fn claim_governed_by_project(ctx: &Ctx, project: &ProjectId, item: &Item, thread: &Thread) -> R<bool> {
    if crate::reduce::assistant::held_from_work(ctx.conn, thread)? {
        return Ok(false);
    }
    let viewer = Viewer::thread(ctx, thread)?;
    if viewer.mine.own.project.as_ref().is_some_and(|p| p != project) {
        return Ok(false);
    }
    viewer.sees_item(ctx, item)
}

/// A turn of `thread` ended: each claim it holds not nudged yet is active
/// now, its stalled count cleared. A nudged one is left as it was: the
/// turn the nudge woke (or any other) is no word on its item, so it is
/// still taken back on time; only the claim's own word on its item
/// (a renewal, its scope set) clears a nudge.
///
/// A claim on an item the thread no longer sees (moved across a sealed
/// wall) is left as it was: a turn on one side is no word on the other.
/// Nor is a turn of one of the assistant's conversations (`held_from_work`)
/// any word on a project's item: its turns are private.
pub(crate) fn claim_activity(ctx: &mut Ctx, thread: &str) -> R<()> {
    let items = ctx.list::<Item>("state = 'open' AND claim_thread = ?", &[Sql::Text(thread.to_owned())])?;
    if items.is_empty() {
        return Ok(());
    }
    let Some(row) = ctx.get::<Thread>(thread)? else { return Ok(()) };
    if crate::reduce::assistant::held_from_work(ctx.conn, &row)? {
        return Ok(());
    }
    let viewer = Viewer::thread(ctx, &row)?;
    for mut item in items {
        let now = ctx.now;
        if item.claim.as_ref().is_none_or(|c| c.nudged_at.is_some() || (c.active_at == Some(now) && c.idle_check_ins == 0)) {
            continue;
        }
        if !viewer.sees_item(ctx, &item)? {
            continue;
        }
        let Some(claim) = &mut item.claim else { continue };
        claim.active_at = Some(now);
        claim.idle_check_ins = 0;
        ctx.put_item(&mut item)?;
    }
    Ok(())
}

/// A periodic check-in of `project` opened: each claim stalled now (idle
/// at least [`stalled_after`]) counts one more check-in through which it
/// stayed so. Never one the sweep leaves alone: it would be taken back by
/// its count as soon as its wait is over.
pub(crate) fn count_stalled(ctx: &mut Ctx, project: &ProjectId) -> R<()> {
    let row: Project = ctx.need(project.as_str())?;
    for mut item in stalled_to_count(ctx, &row)? {
        if let Some(kept) = &mut item.claim {
            kept.idle_check_ins = kept.idle_check_ins.saturating_add(1);
        }
        ctx.put_item(&mut item)?;
    }
    Ok(())
}

/// The items whose claims [`count_stalled`] counts one more check-in of.
/// Reads only.
pub(crate) fn stalled_to_count(ctx: &Ctx, row: &Project) -> R<Vec<Item>> {
    let mut counted = Vec::new();
    if row.check_in_policy.reclaim_check_ins() == 0 {
        return Ok(counted);
    }
    let after = stalled_after(&row.check_in_policy);
    for item in ctx.list::<Item>("project = ? AND state = 'open' AND claim_thread IS NOT NULL", &[Sql::Text(row.id.to_string())])? {
        let Some(claim) = item.claim.clone() else { continue };
        if waits_on_purpose(&item) {
            continue;
        }
        let Some(thread) = ctx.get::<Thread>(claim.thread.as_str())? else { continue };
        if !claim_governed_by_project(ctx, &row.id, &item, &thread)? {
            continue;
        }
        if !idle(ctx, &item, &thread)? || idle_for(ctx, &item, &claim, &thread)? < after || waits_on_member(ctx, &row.id, &item)? {
            continue;
        }
        counted.push(item);
    }
    Ok(counted)
}

// ---------------------------------------------------------- micro check-ins

/// A micro digest: its head, then its lines, within [`MICRO_DIGEST_MOST_BYTES`].
fn micro_digest(lines: Vec<Line>) -> String {
    crate::check_in::fit_lines(MICRO_DIGEST_HEAD, lines, None, MICRO_DIGEST_MOST_BYTES)
}

/// Whether a hold of `project`'s check-in ledger still holds its item back:
/// check-ins it lasts are left. The periodic check-in counts them down; with
/// it off nothing would, so each lasts as long as the default interval, from
/// when the hold was written.
pub(crate) fn hold_lasts(project: &Project, hold: &CheckInHold, now: Millis) -> bool {
    let left = Millis::from(hold.remaining_check_ins);
    left > 0 && (hive_heartbeat_ms(project).is_some() || now.saturating_sub(hold.updated_at) < left * Millis::from(DEFAULT_HIVE_HEARTBEAT_MINS) * 60_000)
}

/// The items `project`'s check-in ledger holds back now: each on purpose,
/// with why and until what. A hold run out ([`hold_lasts`]), or whose
/// `release_item` closed (what it waited for came), holds nothing any more.
pub(crate) fn ledger_held(ctx: &Ctx, project: &Project) -> R<BTreeSet<ItemId>> {
    let mut work = None;
    let mut held = BTreeSet::new();
    for hold in project.check_in_ledger.holds.iter().filter(|hold| hold_lasts(project, hold, ctx.now)) {
        if !crate::check_in::released_by_close(ctx, &project.id, hold, &mut work)? {
            held.insert(hold.item.clone());
        }
    }
    Ok(held)
}

/// What the ledger holds now is no longer among what the empty check-ins
/// left (`MicroCheckInMarks::left`): however its hold ends, the item is news
/// then ([`backs_off`]).
pub(crate) fn forget_left_held(project: &mut Project) {
    let holds = &project.check_in_ledger.holds;
    project.micro_check_in_marks.left.retain(|left| !holds.iter().any(|hold| hold.item == *left));
}

/// The ready items only Hive places (the hub starts none of them itself)
/// that the project's work sees, held back in the ledger or not.
fn hives_ready(ctx: &Ctx, project: &ProjectId, busy: Option<&hub::Busy>) -> R<Vec<Item>> {
    let mut work = None;
    let mut out = Vec::new();
    for item in hub::ready_now_with_busy(ctx, project, busy)? {
        if !hub::hub_starts(ctx, &item)? && hub::seen_by_project_work(ctx, project, &item, &mut work)? {
            out.push(item);
        }
    }
    Ok(out)
}

/// Whether `project`'s event check-ins are held back now: the last
/// [`EMPTY_MICRO_CHECK_INS_MOST`] or more in a row placed nothing, the last
/// of them within the policy's `empty_micro_backoff_mins`, and nothing is
/// ready for Hive that they were not shown and left (held in the ledger
/// aside, unless what it waited for came since: `MicroCheckInMarks::readied`).
/// New ready work ends it at once: what was counted is forgotten. An ask for
/// Hive is never held back: it does not come through here.
pub(crate) fn backs_off(ctx: &mut Ctx, project: &ProjectId) -> R<bool> {
    let Some(mut row) = ctx.get::<Project>(project.as_str())? else { return Ok(false) };
    let Some(backoff) = row.check_in_policy.empty_micro_backoff_ms() else { return Ok(false) };
    let marks = &row.micro_check_in_marks;
    if marks.empty_in_a_row < EMPTY_MICRO_CHECK_INS_MOST || marks.empty_at.is_none_or(|at| ctx.now.saturating_sub(at) >= backoff) {
        return Ok(false);
    }
    let held = ledger_held(ctx, &row)?;
    let old = |id: &ItemId| marks.left.contains(id) || (held.contains(id) && !marks.readied.contains(id));
    if hives_ready(ctx, project, None)?.iter().all(|item| old(&item.id)) {
        return Ok(true);
    }
    row.micro_check_in_marks.placed();
    ctx.put(&mut row)?;
    Ok(false)
}

/// Hive placed work of `project` itself: the empty event check-ins counted
/// so far count no more.
pub(crate) fn hive_placed(ctx: &mut Ctx, project: &ProjectId) -> R<()> {
    let Some(mut row) = ctx.get::<Project>(project.as_str())? else { return Ok(()) };
    if row.micro_check_in_marks.placed() {
        ctx.put(&mut row)?;
    }
    Ok(())
}

/// An event opened `thread`, the project's check-in, or was told to it:
/// whether its turn places anything counts ([`event_check_in_scored`]).
/// Never a periodic check-in, which has the whole project to look at, nor
/// one with a question to answer ([`asked`]).
pub(crate) fn event_opened(ctx: &mut Ctx, project: &ProjectId, thread: &ThreadId) -> R<()> {
    let Some(mut row) = ctx.get::<Project>(project.as_str())? else { return Ok(()) };
    if row.check_in.as_ref() != Some(thread) || row.periodic_pending.as_ref().is_some_and(|pending| pending.thread == *thread) || row.micro_check_in_marks.opened.as_ref() == Some(thread) {
        return Ok(());
    }
    if ctx.get::<Thread>(thread.as_str())?.is_some_and(|t| hub::question_waits(&t)) {
        return Ok(());
    }
    row.micro_check_in_marks.opened = Some(thread.clone());
    row.micro_check_in_marks.named.clear();
    ctx.put(&mut row)
}

/// `thread`, a check-in, was told an agent's question, or an ask for Hive:
/// its turn has that to answer, so placing nothing says nothing of the
/// events that opened it ([`event_opened`]).
pub(crate) fn asked(ctx: &mut Ctx, thread: &ThreadId) -> R<()> {
    let Some(project) = ctx.get::<Thread>(thread.as_str())?.and_then(|t| t.project) else { return Ok(()) };
    let Some(mut row) = ctx.get::<Project>(project.as_str())? else { return Ok(()) };
    if row.micro_check_in_marks.opened.as_ref() != Some(thread) {
        return Ok(());
    }
    row.micro_check_in_marks.opened = None;
    row.micro_check_in_marks.named.clear();
    ctx.put(&mut row)
}

/// A turn of `thread`, a check-in of `project`, was scored (`outcome`;
/// `acted`: it placed, took back or closed work, or raised or answered an
/// ask). Acting forgets the empty check-ins counted. Completed without, one
/// an event opened ([`event_opened`]) counts one more, with the ready items
/// it was shown and left, beside those the empty ones before it did: all
/// that was ready (`Project::check_in_shown`), or only what its micro digest
/// named (`MicroCheckInMarks::named`: a burst of closes, failing sandbox
/// jobs). Never one it was not shown, nor one held in the ledger, news once
/// its hold ends. One failed or cut short read nothing out: it counts
/// neither way.
pub(crate) fn event_check_in_scored(ctx: &Ctx, project: &mut Project, thread: &ThreadId, outcome: &str, acted: bool) -> R<()> {
    let marks = &mut project.micro_check_in_marks;
    let by_event = marks.opened.as_ref() == Some(thread);
    let mut shown = Vec::new();
    if by_event {
        marks.opened = None;
        shown = std::mem::take(&mut marks.named);
    }
    if acted {
        marks.placed();
    } else if by_event && outcome == "completed" {
        marks.empty_in_a_row = marks.empty_in_a_row.saturating_add(1);
        marks.empty_at = Some(ctx.now);
        shown.append(&mut marks.left);
        if project.check_in.as_ref() == Some(thread) {
            shown.extend(project.check_in_shown.iter().cloned());
        }
        let held = ledger_held(ctx, project)?;
        let ready = hives_ready(ctx, &project.id, None)?.into_iter().map(|item| item.id);
        project.micro_check_in_marks.left = ready.filter(|id| shown.contains(id) && !held.contains(id)).take(MICRO_LEFT_KEPT).collect();
    }
    Ok(())
}

/// Opens (or tells) a micro check-in for `trigger` ([`hub::micro_dispatch`]),
/// unless the project turned them off, `key` fired within `quiet_ms` or
/// event check-ins are held back ([`backs_off`]).
/// Never stops what triggered it: one that cannot open is left undone.
/// `named`: the ready items the digest names. Whether one opened or was told.
fn micro_check_in(ctx: &mut Ctx, project: &ProjectId, trigger: &str, key: &str, quiet_ms: Millis, digest: String, named: &[ItemId]) -> R<bool> {
    let Some(row) = ctx.get::<Project>(project.as_str())? else { return Ok(false) };
    if !may_fire(ctx, &row, key, quiet_ms) || backs_off(ctx, project)? {
        return Ok(false);
    }
    let mark = Mark::take(ctx)?;
    let lines = [digest.as_str(), hub::MICRO_CHECK_IN_LINE];
    let thread = match hub::micro_dispatch(ctx, project, &lines) {
        Ok(Some(thread)) => thread,
        Ok(None) => {
            mark.keep(ctx)?;
            return Ok(false);
        }
        Err(why) => {
            mark.undo(ctx)?;
            eprintln!("pill-record: the {trigger} micro check-in of {project} did not open ({why:?})");
            return Ok(false);
        }
    };
    mark.keep(ctx)?;
    fired(ctx, project, trigger, Some(key), &thread, digest.len())?;
    if !named.is_empty() {
        let mut row: Project = ctx.need(project.as_str())?;
        if row.micro_check_in_marks.opened.as_ref() == Some(&thread) {
            row.micro_check_in_marks.named.extend(named.iter().cloned());
            row.micro_check_in_marks.named.truncate(MICRO_LEFT_KEPT);
            ctx.put(&mut row)?;
        }
    }
    Ok(true)
}

/// Whether `project` takes a micro check-in for `key` now: on, and `key`
/// has not fired within `quiet_ms`.
fn may_fire(ctx: &Ctx, project: &Project, key: &str, quiet_ms: Millis) -> bool {
    project.check_in_policy.micro_check_ins && project.micro_check_in_marks.last_fired.get(key).is_none_or(|at| ctx.now.saturating_sub(*at) >= quiet_ms)
}

/// A micro digest went to `thread` for `trigger`: `key`, if any, is marked
/// as fired now (marks older than a day let go of) and
/// `project.micro_check_in` said. A trigger that fires once by its nature
/// (an ask) marks no key: the project's row never grows with them.
pub(crate) fn fired(ctx: &mut Ctx, project: &ProjectId, trigger: &str, key: Option<&str>, thread: &ThreadId, bytes: usize) -> R<()> {
    let mut row: Project = ctx.need(project.as_str())?;
    if let Some(key) = key {
        let now = ctx.now;
        row.micro_check_in_marks.last_fired.retain(|_, at| now.saturating_sub(*at) < MARK_KEPT_MS);
        row.micro_check_in_marks.last_fired.insert(key.to_owned(), now);
        ctx.put(&mut row)?;
        event_opened(ctx, project, thread)?;
    } else {
        asked(ctx, thread)?;
    }
    ctx.emit(EventKind::ProjectMicroCheckIn, ctx::row_ref(&row), json!({ "trigger": trigger, "thread": thread, "bytes": bytes }));
    Ok(())
}

/// A ready item as a micro digest names it.
fn ready_words(ctx: &Ctx, busy: &hub::Busy, item: &Item) -> R<String> {
    let role = match &item.holder {
        Holder::Agent { role: Some(id) } => ctx.get::<Role>(id.as_str())?.map_or_else(|| id.to_string(), |r| flat(&r.name)),
        _ => "any role".to_owned(),
    };
    let mut text = format!("{} `{}` ({role}", cut(&item.title, TITLE_CHARS), item.id);
    if !item.lanes.is_empty() {
        text.push_str(&format!("; lanes {}", item.lanes.join(",")));
    }
    let (conflict, for_a_writer) = crate::check_in::conflicts_to_place(ctx, busy, item)?;
    if let Some(why) = conflict {
        text.push_str(&format!("; waits: {}", why.words()));
    }
    if let Some(why) = for_a_writer {
        text.push_str(&format!("; a writer waits: {}", why.words()));
    }
    text.push(')');
    Ok(text)
}

/// The free room of the project's bounded roles, Hive aside: `name free/limit`.
fn free_room(ctx: &Ctx, project: &ProjectId) -> R<Vec<String>> {
    let mut out = Vec::new();
    let mut roles = ctx.list::<Role>(&format!("{} = ?", crate::schema::SCOPE_PROJECT), &[Sql::Text(project.to_string())])?;
    roles.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    for role in roles.iter().filter(|r| r.takes_handovers() && r.project_role != Some(ProjectRole::Hive)) {
        let (_, said) = hub::role_room(ctx, role)?;
        out.push(flat(&said));
    }
    Ok(out)
}

/// An item of `project` was closed: three within [`CLOSE_BURST_WINDOW_MS`]
/// open a micro check-in naming them, what they unblocked and the room
/// free now. The closes are counted afresh after it opens. Only closes the
/// project's work sees ([`hub::seen_by_project_work`]) are kept or
/// counted: one it does not see never opens a micro check-in, nor counts
/// towards one. As it opens, only what it still sees is named or counted,
/// the newest closes first (this one always named, first). None opens while
/// everything ready for Hive is held back in the ledger ([`ledger_held`]):
/// there is nothing to place. Nor does one open with nothing to do about
/// the burst: nothing it unblocked, nothing ready for Hive, and no outcome
/// ready to close that was not yet at the last periodic check-in
/// ([`hub::outcome_ready_since`]). Its closes are then done with, counted
/// towards no later burst, and this close is told as any close is.
/// Whether a micro check-in opened, or was told, for this burst: then it is
/// the one Hive thread the close wakes (`hub::item_done`).
pub(crate) fn note_closed(ctx: &mut Ctx, item: &str) -> R<bool> {
    let Some(closed) = ctx.get::<Item>(item)? else { return Ok(false) };
    let Some(project) = closed.project.clone() else { return Ok(false) };
    let Some(mut row) = ctx.get::<Project>(project.as_str())? else { return Ok(false) };
    if !row.check_in_policy.micro_check_ins || row.state != ProjectState::Active {
        return Ok(false);
    }
    // The project's own Hive closing items (a stale sweep, a merge's
    // closes) is no news to it: neither counted nor a check-in opened.
    if hub::hive_acting(ctx, &project)? {
        return Ok(false);
    }
    let mut work = None;
    if !hub::seen_by_project_work(ctx, &project, &closed, &mut work)? {
        return Ok(false);
    }
    let now = ctx.now;
    let marks = &mut row.micro_check_in_marks;
    marks.recent_closes.retain(|c| now.saturating_sub(c.at) < CLOSE_BURST_WINDOW_MS && c.item != closed.id);
    marks.recent_closes.push(ClosedLately { item: closed.id.clone(), at: now });
    let over = marks.recent_closes.len().saturating_sub(MICRO_CLOSES_KEPT);
    marks.recent_closes.drain(..over);
    let burst: Vec<ItemId> = marks.recent_closes.iter().map(|c| c.item.clone()).collect();
    ctx.put(&mut row)?;
    // Counted only when one may open: never read for nothing.
    let quiet_ms = row.check_in_policy.event_coalesce_ms();
    if burst.len() < CLOSE_BURST_MOST || !may_fire(ctx, &row, "close_burst", quiet_ms) {
        return Ok(false);
    }
    // Each still there and still seen (one moved out of sight since it
    // closed is neither named nor counted): too few, none opens.
    let mut closes = Vec::new();
    let mut named = Vec::new();
    for id in &burst {
        if let Some(item) = ctx.get::<Item>(id.as_str())? {
            if hub::seen_by_project_work(ctx, &project, &item, &mut work)? {
                named.push(format!("{} `{}`", cut(&item.title, TITLE_CHARS), item.id));
                closes.push(item.id);
            }
        }
    }
    if closes.len() < CLOSE_BURST_MOST {
        return Ok(false);
    }
    // Ready now, seen, and waiting on one of them before: unblocked by the
    // burst.
    let busy = hub::Busy::of(ctx, &project)?;
    let held = ledger_held(ctx, &row)?;
    let ready = hives_ready(ctx, &project, Some(&busy))?;
    let to_place = ready.iter().any(|item| !held.contains(&item.id));
    if !ready.is_empty() && !to_place {
        return Ok(false);
    }
    let (mut unblocked, mut ready_named) = (Vec::new(), Vec::new());
    for item in hub::ready_now_with_busy(ctx, &project, Some(&busy))? {
        let waited = item.waits_on.iter().any(|w| matches!(&w.on, WaitOn::Item { item: on } if closes.contains(on)));
        if waited && !held.contains(&item.id) && hub::seen_by_project_work(ctx, &project, &item, &mut work)? {
            unblocked.push(ready_words(ctx, &busy, &item)?);
            if ready_named.len() < MICRO_NAMED {
                ready_named.push(item.id);
            }
        }
    }
    // With neither, only an outcome come ready to close opens one, named.
    let outcomes = if unblocked.is_empty() && !to_place { hub::outcomes_ready_since(ctx, &project, row.last_check_in_rev)? } else { Vec::new() };
    if unblocked.is_empty() && !to_place && outcomes.is_empty() {
        let mut row: Project = ctx.need(project.as_str())?;
        row.micro_check_in_marks.recent_closes.clear();
        ctx.put(&mut row)?;
        return Ok(false);
    }
    let (named_total, unblocked_total) = (named.len(), unblocked.len());
    let room = free_room(ctx, &project)?;
    let room_total = room.len();
    let mut lines = vec![Line::of("Why", vec![format!("{} items closed within {}", closes.len(), span(CLOSE_BURST_WINDOW_MS))], 1)];
    // The newest closes, newest first: the one this close fires for (the
    // last to close) leads, kept by the line's floor while any other entry
    // may be given up to fit the digest's bytes.
    lines.push(Line::of("Closed", named.into_iter().rev().take(MICRO_NAMED).collect(), named_total).with_floor(1));
    lines.push(Line::of("Newly unblocked", unblocked.into_iter().take(MICRO_NAMED).collect(), unblocked_total));
    if !outcomes.is_empty() {
        let named = outcomes.iter().take(MICRO_NAMED).map(|o| format!("{} `{}`", o.title, o.id)).collect();
        lines.push(Line::of("Ready to close", named, outcomes.len()).with_floor(1));
    }
    lines.push(Line::of("Free capacity", room, room_total));
    let fired = micro_check_in(ctx, &project, "close_burst", "close_burst", quiet_ms, micro_digest(lines), &ready_named)?;
    if fired {
        let mut row: Project = ctx.need(project.as_str())?;
        row.micro_check_in_marks.recent_closes.clear();
        ctx.put(&mut row)?;
    }
    Ok(fired)
}

/// A turn of a thread in `role` ended and the hub started what it could:
/// when the role, bounded, has at least `max(2, ceil(at_once / 4))` free
/// and ready work only Hive places waits for it, the micro digest that
/// names that work, with the key it fires under (`capacity:<role>`). The
/// caller tells it with the wake it sends anyway (`hub::slot_freed`), then
/// marks it [`fired`]. Work held back in the check-in ledger waits for no
/// one: it is neither named nor counted ([`ledger_held`]). None: off, too
/// soon after the last, or not enough.
pub(crate) fn capacity_digest(ctx: &Ctx, project: &ProjectId, role: &RoleId) -> R<Option<(String, String)>> {
    let Some(row) = ctx.get::<Project>(project.as_str())? else { return Ok(None) };
    let key = format!("capacity:{role}");
    if !may_fire(ctx, &row, &key, row.check_in_policy.event_coalesce_ms()) {
        return Ok(None);
    }
    let Some(role) = ctx.get::<Role>(role.as_str())? else { return Ok(None) };
    let Some(at_once) = role.at_once.filter(|n| *n > 0) else { return Ok(None) };
    if role.project_role == Some(ProjectRole::Hive) {
        return Ok(None);
    }
    let used = hub::role_used(ctx, &role)?;
    let free = i64::from(at_once).saturating_sub(used);
    let enough = i64::from(at_once.div_ceil(4).max(2));
    if free < enough {
        return Ok(None);
    }
    // Ready work Hive places (the hub starts none of it itself) that could
    // go to this role: held for it, for any role, or for no one; and only
    // what the project's work sees (`hub::seen_by_project_work`), so none
    // opens while only work it does not see waits.
    let busy = hub::Busy::of(ctx, project)?;
    let held = ledger_held(ctx, &row)?;
    let mut waiting = Vec::new();
    for item in hives_ready(ctx, project, Some(&busy))? {
        let fits = match &item.holder {
            Holder::Agent { role: Some(held) } => *held == role.id,
            Holder::Agent { role: None } | Holder::None => true,
            _ => false,
        };
        if fits && !held.contains(&item.id) {
            waiting.push(ready_words(ctx, &busy, &item)?);
        }
    }
    if waiting.is_empty() {
        return Ok(None);
    }
    let total = waiting.len();
    let lanes = lane_entries(&lane_loads_of(ctx, &row, &busy, None)?);
    let lanes_total = lanes.len();
    let mut lines = vec![
        Line::of("Why", vec![format!("`{}` has {free} of {at_once} free", flat(&role.name))], 1),
        Line::of("Ready for Hive to place", waiting.into_iter().take(MICRO_NAMED).collect(), total),
    ];
    if lanes_total > 0 {
        lines.push(Line::of("Lanes", lanes, lanes_total));
    }
    Ok(Some((key, micro_digest(lines))))
}

/// `hub.sandbox_job_failed`: kept on the project (the last
/// [`SANDBOX_FAILURES_KEPT`]); [`SANDBOX_FAILURES_MOST`] within
/// [`SANDBOX_FAILURE_WINDOW_MS`] open a micro check-in, at most once every
/// [`SANDBOX_FAILURE_QUIET_MS`].
pub(crate) fn sandbox_job_failed(ctx: &mut Ctx, a: &SandboxJobFailed) -> R<Output> {
    let Some(mut row) = ctx.get::<Project>(a.project.as_str())? else {
        return Ok(Output::Skipped { reason: "the project is gone".into() });
    };
    row.recent_sandbox_failures.push(ctx.now);
    let over = row.recent_sandbox_failures.len().saturating_sub(SANDBOX_FAILURES_KEPT);
    row.recent_sandbox_failures.drain(..over);
    let now = ctx.now;
    let recent: Vec<Millis> = row.recent_sandbox_failures.iter().copied().filter(|at| now.saturating_sub(*at) < SANDBOX_FAILURE_WINDOW_MS).collect();
    ctx.put(&mut row)?;
    ctx.emit(EventKind::ProjectSandboxJobFailed, ctx::row_ref(&row), json!({ "job": a.job, "recent": recent.len() }));
    if recent.len() >= SANDBOX_FAILURES_MOST && row.state == ProjectState::Active {
        let first = recent.first().copied().unwrap_or(now);
        let mut lines = vec![Line::of("Why", vec![format!("{} sandbox jobs failed within {}", recent.len(), span(now.saturating_sub(first).max(1_000)))], 1)];
        if let Some(job) = &a.job {
            lines.push(Line::of("Last failed", vec![format!("`{job}`")], 1));
        }
        if let Some(queue) = a.queue.as_deref().map(flat).filter(|q| !q.is_empty()) {
            lines.push(Line::of("Sandbox queue", vec![cut(&queue, 600)], 1));
        }
        micro_check_in(ctx, &a.project, "sandbox_failures", "sandbox_failures", SANDBOX_FAILURE_QUIET_MS, micro_digest(lines), &[])?;
    }
    Ok(Output::Done)
}

/// An ask was raised for a project's Hive (`for_hive`) that its work
/// sees: the hidden check-in it was raised to, already told "A question
/// from ..." and not yet running it, is told a micro digest beside that
/// line naming the ask, the item and thread it came from, and any hold
/// the ledger keeps on that item. Never a second check-in: the one the ask
/// went to answers it. Once per ask.
pub(crate) fn ask_raised(ctx: &mut Ctx, event: &Event) -> R<()> {
    if event.detail["for_hive"].is_null() {
        return Ok(());
    }
    let Some(ask) = ctx.get::<Ask>(&event.row.id)? else { return Ok(()) };
    let (Some(project), Some(to)) = (ask.project.clone(), ask.for_hive.clone()) else { return Ok(()) };
    if ask.state != AskState::Open {
        return Ok(());
    }
    let Some(row) = ctx.get::<Project>(project.as_str())? else { return Ok(()) };
    if row.state == ProjectState::Archived || !row.check_in_policy.micro_check_ins {
        return Ok(());
    }
    let Some(check_in) = ctx.get::<Thread>(to.as_str())? else { return Ok(()) };
    if !hub::is_check_in(&check_in) || check_in.project.as_ref() != Some(&project) || check_in.state == ThreadState::Running || check_in.queued.is_empty() {
        return Ok(());
    }
    // A check-in told its fill already hears of no more.
    if !hub::may_fold(&check_in) {
        return Ok(());
    }
    // Only one the project's own work sees, as the digest's asks are.
    let mut sight = AskSight::new(&project, None);
    if !sight.sees(ctx, &ask)? {
        return Ok(());
    }
    let mut lines = vec![Line::of("Why", vec![format!("a new ask for Hive: `{}` {}", ask.id, cut(&ask.title, TITLE_CHARS))], 1)];
    if let Some(thread) = &ask.thread {
        let title = match ctx.get::<Thread>(thread.as_str())? {
            Some(t) => cut(&crate::reduce::assistant::title_for(ctx.conn, &Actor::Hub, &t)?, TITLE_CHARS),
            None => String::new(),
        };
        lines.push(Line::of("From", vec![format!("`{thread}` {title}")], 1));
    }
    if let Some(id) = &ask.item {
        if let Some(item) = ctx.get::<Item>(id.as_str())?.filter(|i| i.project.as_ref() == Some(&project)) {
            // Its claim's thread only when the check-in governs that claim:
            // a far side's thread is never named.
            let claim = match &item.claim {
                None => "unclaimed".to_owned(),
                Some(c) if sight.governed_claim_thread(ctx, &item, &c.thread)?.is_some() => format!("claimed by `{}`", c.thread),
                Some(_) => "held from another project or across a wall".to_owned(),
            };
            lines.push(Line::of("Item", vec![format!("{} `{}` ({}, {claim})", cut(&item.title, TITLE_CHARS), item.id, item.state.as_str())], 1));
            let holds: Vec<String> = row
                .check_in_ledger
                .holds
                .iter()
                .filter(|h| h.item == item.id)
                .map(|h| format!("`{}` because {}; until {}", h.item, cut(&h.reason, 120), cut(&h.recheck_condition, 120)))
                .collect();
            let total = holds.len();
            if total > 0 {
                lines.push(Line::of("Held", holds, total));
            }
        }
    }
    let digest = micro_digest(lines);
    // Once per ask: an `ask.raised` reacts once, and a digest that waits
    // to be told already is never told twice.
    if hub::waits_to_be_told_text(ctx, &to, &digest)? {
        return Ok(());
    }
    hub::queue_told_queued(ctx, &to, &digest)?;
    fired(ctx, &project, "ask_for_hive", None, &to, digest.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What keeps a claim's thread at work, or is set to wake it, is read
    /// through indexes alone: its live jobs through the job index on
    /// [`crate::schema::JOB_ACTIVE`], its helpers through the index on a
    /// thread's parent, its wakes, board watches and board schedules through
    /// those on whose they are, never by reading every row of a kind
    /// (`claim_kept_by` runs on every sweep, reclaim and hand-on). So is the
    /// last wake that fired for it.
    #[test]
    fn a_threads_live_work_is_read_through_indexes() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schema::create(&conn).unwrap();
        let counted = |(kind, cond): (RowKind, String)| {
            let table = crate::schema::table(kind);
            (table, format!("SELECT COUNT(*) FROM {table} WHERE gone = 0 AND ({cond})"))
        };
        let mut reads = vec![counted((RowKind::Job, live_job_of_thread_sql())), counted((RowKind::Thread, crate::reduce::check_ins::HELPER_LIVE.to_owned()))];
        reads.extend(WAKES_OF_THREAD.map(|(kind, cond)| counted((kind, cond.to_owned()))));
        reads.push((crate::schema::table(RowKind::Wake), last_fired_sql()));
        for (table, sql) in reads {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let nulls = vec![rusqlite::types::Null; stmt.parameter_count()];
            let plan = stmt
                .query_map(rusqlite::params_from_iter(nulls), |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
                .join("; ");
            assert!(plan.contains(&format!("SEARCH {table}")) && plan.contains("USING INDEX") && !plan.contains("SCAN r_"), "a search, not a scan: {sql}: {plan}");
        }
    }

    /// A batch's `dispatch` and `hold` name the thread placing an item only
    /// to a Hive that sees it, as `check_placing` does: placed by a thread
    /// behind a sealed wall, or by the owner's assistant, the refusal says
    /// only that there is one, its id nowhere in the answer.
    #[test]
    fn a_batch_names_the_placing_thread_only_to_a_hive_that_sees_it() {
        use crate::{RecordStore, SqliteStore};
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let mut sent = 0;
        let mut send = |name: &str, args: serde_json::Value| -> String {
            sent += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{sent}"), member.clone(), command), 1_000).unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => row.id,
                Output::Filed { item, .. } => item.to_string(),
                other => panic!("{name}: {other:?}"),
            }
        };
        let open = send("project.create", json!({ "name": "Spring launch" }));
        let vault = send("project.create", json!({ "name": "Vault" }));
        let sealed = send("compartment.create", json!({ "name": "A", "sealed": true }));
        let mut thread = |project: &str, title: &str| -> ThreadId { send("thread.create", json!({ "project": project, "title": title })).parse().unwrap() };
        let (hive, rival, walled) = (thread(&open, "Hive"), thread(&open, "Hive, too"), thread(&vault, "Hive, sealed"));
        let item: ItemId = send("item.file", json!({ "project": open, "title": "Merge the kit", "holder": { "kind": "agent" }, "auto_dispatch": false })).parse().unwrap();
        store
            .apply(&Envelope::new("seal", member.clone(), serde_json::from_value(json!({ "name": "project.set_compartment", "args": { "project": vault, "compartment": sealed } })).unwrap()), 1_000)
            .unwrap();

        // None: the owner's assistant, made in the test's own change.
        for (placing, named) in [(Some(&rival), true), (Some(&walled), false), (None, false)] {
            store
                .in_test_ctx(Actor::Thread { thread: hive.clone() }, |ctx| {
                    let placing = match placing {
                        Some(placing) => placing.clone(),
                        // Made by the hub: a thread's own threads come from it.
                        None => {
                            let hive = std::mem::replace(&mut ctx.actor, Actor::Hub);
                            let made = crate::reduce::assistant::ensure_assistant_thread(ctx, None)?.expect("the owner has an assistant");
                            ctx.actor = hive;
                            made
                        }
                    };
                    let mut by: Thread = ctx.need(placing.as_str())?;
                    by.state = ThreadState::Running;
                    ctx.put(&mut by)?;
                    let mut row: Item = ctx.need(item.as_str())?;
                    row.placing = Some(placing.clone());
                    ctx.put(&mut row)?;
                    let who = if named { placing.as_str() } else { "another Hive thread" };
                    for action in ["dispatch", "hold"] {
                        let asked: ItemBatch = serde_json::from_value(json!({ "project": open, "action": action, "items": [item] })).unwrap();
                        let output = batch(ctx, &asked)?;
                        let Output::Batched { results, .. } = &output else { panic!("{action}: {output:?}") };
                        assert_eq!(*results, [refused(&item, "placing", format!("{who} is placing it now"))], "{action}");
                        let said = serde_json::to_string(&output).unwrap();
                        assert_eq!(said.contains(placing.as_str()), named, "{action}: {said}");
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    #[test]
    fn lanes_are_kept_lower_case_once_and_bounded() {
        assert_eq!(lanes_of(&[" Hot/Runner ".into(), "hot/runner".into(), "jobs.rs".into()]).unwrap(), vec!["hot/runner".to_owned(), "jobs.rs".to_owned()]);
        assert!(lane("").is_err() && lane("two words").is_err() && lane("émoji").is_err());
        assert!(lane(&"a".repeat(LANE_CHARS_MOST)).is_ok() && lane(&"a".repeat(LANE_CHARS_MOST + 1)).is_err());
        let nine: Vec<String> = (0..9).map(|n| format!("l{n}")).collect();
        assert!(lanes_of(&nine).is_err() && lanes_of(&nine[..8]).is_ok());
    }

    #[test]
    fn touches_are_one_line_once_and_bounded() {
        assert_eq!(touches_of(&["crates/hub\n/src/lib.rs".into(), "crates/hub /src/lib.rs".into()]).unwrap(), vec!["crates/hub /src/lib.rs".to_owned()]);
        assert!(touches_of(&[" ".into()]).is_err());
        assert!(touches_of(&["x".repeat(TOUCH_CHARS_MOST + 1)]).is_err());
        // A broad folder is refused, saying why and what would do.
        let said = format!("{:?}", touches_of(&["src/a.rs".into(), "pill/crates/hub/src".into()]).unwrap_err());
        assert!(said.contains("pill/crates/hub/src") && said.contains("touches: []"), "{said}");
        assert!(touches_of(&[]).unwrap().is_empty());
        let many: Vec<String> = (0..=ITEM_TOUCHES_MOST).map(|n| format!("t{n}.rs")).collect();
        assert!(touches_of(&many).is_err() && touches_of(&many[..ITEM_TOUCHES_MOST]).is_ok());
    }

    #[test]
    fn a_micro_digest_is_standing_by_its_whole_head_only() {
        let digest = micro_digest(vec![Line::of("Why", vec!["x".into()], 1)]);
        assert!(is_micro_digest(&digest) && is_micro_digest(MICRO_DIGEST_HEAD));
        assert!(is_micro_digest(&digest.split_whitespace().collect::<Vec<_>>().join(" ")), "folded onto one line");
        assert!(!is_micro_digest("Micro check-in digest weekly failed") && !is_micro_digest(&format!("{MICRO_DIGEST_HEAD}x")));
    }

    #[test]
    fn a_micro_digest_never_passes_its_bytes_on_a_character() {
        let long: Vec<String> = (0..200).map(|n| format!("é{n} {}", "ü".repeat(40))).collect();
        let total = long.len();
        let digest = micro_digest(vec![Line::of("Closed", long, total), Line::of("Why", vec!["ä".repeat(3_000)], 1)]);
        assert!(digest.len() <= MICRO_DIGEST_MOST_BYTES, "{}", digest.len());
        assert!(digest.starts_with(MICRO_DIGEST_HEAD));
    }
}
