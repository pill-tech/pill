//! What a chip's hover card says of an entity, past its title: a task's
//! status, who has it and what it waits on; a thread's kind, when it last
//! spoke and what; an outcome's tasks by where they stand; a project's,
//! an ask's, a wiki page's, a page's, a routine's, a board post's, a
//! notice's and a View's few facts. `entities.resolve` adds them to each entity it gives, each field
//! left out when there is nothing to say.
//!
//! Nothing here is told past the caller's sight: a waited task, an
//! outcome, a claiming thread or an ask the caller does not see is never
//! named, only said to be there ("Another task"), and a thread is told
//! another's last line only as Memory would tell it (`last_line_told`).

use std::collections::HashMap;

use pill_proto::{
    Actor, Ask, AskState, Hold, Holder, Item, ItemId, ItemState, Member, Notice, Outcome, OutcomeId, Page, ProjectId, ProjectRole, ProofOf, Role, Routine, RoutineWhen, Scope, SidebarPage,
    SidebarPageCustomIcon, Thread,
    ThreadId, ThreadOrigin, ThreadState, WaitOn, WikiPage,
};
use pill_record::{SqliteStore, StoreError};
use serde_json::{json, Map, Value};

use crate::reads::Sight;
use crate::transcripts::ThreadView;

/// What `owned_seen` in `entities.resolve` tells of what a thread and a
/// task own: whether the caller sees it, and the project it shows.
pub(crate) type OwnedSeen<'a> = dyn Fn(Option<&ThreadId>, Option<&ItemId>) -> Result<(bool, Option<ProjectId>), StoreError> + 'a;

/// The longest a snippet runs, in characters, by what it is.
const LINE_MOST: usize = 160;
const ASK_MOST: usize = 180;
const SUMMARY_MOST: usize = 200;

/// Words on one line, at most `most` characters: runs of white space made
/// one, cut at a word where one is near, with an ellipsis when cut.
pub(crate) fn clip(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= most {
        return flat;
    }
    let cut: String = flat.chars().take(most.saturating_sub(1)).collect();
    let at = cut.rfind(' ').filter(|at| cut[..*at].chars().count() + 24 >= most).unwrap_or(cut.len());
    format!("{}\u{2026}", cut[..at].trim_end_matches([' ', ',', ';', ':', '.', '-']))
}

/// A name as a person reads it: the record keeps built-in ones lowercase.
fn cap(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Where a task stands, as the outcome's page sorts it (`Outcome.tsx`'s
/// `stand`), with the states it ends or is put off in first.
pub(crate) fn task_status(row: &Item, actor: &Actor) -> &'static str {
    match row.state {
        ItemState::Closed => return "closed",
        ItemState::Dropped => return "dropped",
        ItemState::Later => return "later",
        ItemState::Open => {}
    }
    if row.stuck.is_some() {
        return "stuck";
    }
    if row.open_waits().next().is_some() || matches!(row.holder, Holder::Outside { .. } | Holder::System { .. } | Holder::Time { .. }) {
        return "waiting";
    }
    if row.claim.is_some() {
        return "in_progress";
    }
    match (&row.holder, actor) {
        (Holder::Member { member }, Actor::Member { member: me }) if member == me => "you",
        // Another member's, for this member: queued, as their outcome page shows it.
        (Holder::Member { .. }, Actor::Member { .. }) => "queued",
        // A member's, for an agent (or a routine, or the hub): it waits on that member, and is never "you" to it.
        (Holder::Member { .. }, _) => "waiting",
        _ => "queued",
    }
}

/// A member's name as a card reads it, or `fallback` when the member has none.
fn member_name(store: &SqliteStore, member: &pill_proto::MemberId, fallback: &str) -> Result<String, StoreError> {
    Ok(store.find::<Member>(member.as_str())?.map(|m| m.name).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| fallback.into()))
}

/// A role, only when the caller sees the role's scope (a project role: that
/// project; a workspace role: the workspace's own), as `Seer::see` filters
/// role rows; else none, the same as a role that is not there, so a role
/// across a sealed wall is never named, nor its harness or model told, nor
/// told apart from a missing one.
fn role_seen(store: &SqliteStore, sight: &Sight, role: &pill_proto::RoleId) -> Result<Option<Role>, StoreError> {
    Ok(store.find::<Role>(role.as_str())?.filter(|r| match &r.scope {
        Scope::Project { project } => sight.sees_project(project),
        Scope::Workspace => sight.sees_unowned(),
    }))
}

/// A role's name as a card reads it, only when the caller sees it.
fn role_name_seen(store: &SqliteStore, sight: &Sight, role: &pill_proto::RoleId) -> Result<Option<String>, StoreError> {
    Ok(role_seen(store, sight, role)?.map(|r| cap(&r.name)))
}

/// A thread's live state in a word: running, queued, or quiet.
fn live(state: ThreadState) -> &'static str {
    match state {
        ThreadState::Running => "running",
        ThreadState::Queued => "queued",
        _ => "quiet",
    }
}

/// A task's few facts; `behind`, how many wait behind it as the caller
/// sees them (`reads::item_behind_seen`), told only when some do.
pub(crate) fn item(store: &SqliteStore, sight: &Sight, actor: &Actor, owned: &OwnedSeen, row: &Item, behind: u32) -> Result<Map<String, Value>, StoreError> {
    let mut out = Map::new();
    let status = task_status(row, actor);
    out.insert("task_status".into(), json!(status));
    // Who has it: a role, the member, someone outside, a system, or nobody.
    let mut role_name: Option<String> = None;
    let holder = match &row.holder {
        Holder::Member { member } => match actor {
            Actor::Member { member: me } if me == member => "You".to_owned(),
            Actor::Member { .. } => member_name(store, member, "A member")?,
            // An agent is told who it waits on, never "You".
            _ => member_name(store, member, "The member")?,
        },
        Holder::Agent { role: Some(role) } => {
            role_name = role_name_seen(store, sight, role)?;
            role_name.clone().unwrap_or_else(|| "An agent".into())
        }
        Holder::Agent { role: None } => "Any agent".into(),
        Holder::Outside { who } => clip(who, 60),
        Holder::System { name } => clip(name, 60),
        Holder::Time { .. } | Holder::None => "Nobody".into(),
    };
    // The thread that claims it, when the caller sees it: its harness and
    // whether it runs now; its role names the holder when the item names none.
    if let Some(claim) = &row.claim {
        if let Some(thread) = store.find::<Thread>(claim.thread.as_str())? {
            if sight.sees_thread(&thread) {
                if role_name.is_none() {
                    if let Some(role) = &thread.role {
                        role_name = role_name_seen(store, sight, role)?;
                    }
                }
                let harness = thread.harness.clone().or(match &thread.role {
                    Some(role) => role_seen(store, sight, role)?.and_then(|r| r.harness),
                    None => None,
                });
                out.insert("harness".into(), json!(harness));
                out.insert("claim_state".into(), json!(live(thread.state)));
            }
        }
    }
    let holder = match (&row.holder, &role_name) {
        (Holder::Agent { role: None }, Some(name)) if row.claim.is_some() => name.clone(),
        _ => holder,
    };
    out.insert("holder".into(), json!(holder));
    // What it waits on, in words: never the title of what the caller does not see.
    let wait: Option<String> = match status {
        "stuck" => row.stuck.as_ref().map(|s| clip(&s.reason, LINE_MOST)).filter(|s| !s.is_empty()).or(Some("No reason given".into())),
        "you" => Some("Waiting on you".into()),
        "waiting" => match row.open_waits().next().map(|w| &w.on) {
            Some(WaitOn::Item { item }) => {
                let title = match store.find::<Item>(item.as_str())? {
                    Some(on) if owned(None, Some(&on.id))?.0 => Some(on.title),
                    _ => None,
                };
                Some(title.map(|t| clip(&t, LINE_MOST)).unwrap_or_else(|| "Another task".into()))
            }
            Some(WaitOn::Hold { hold }) => {
                // A hold is the workspace's: its reason is the member's to read.
                let reason = if sight.thread.is_none() { store.find::<Hold>(hold.as_str())?.map(|h| h.reason).filter(|r| !r.trim().is_empty()) } else { None };
                Some(reason.map(|r| clip(&r, LINE_MOST)).unwrap_or_else(|| "A hold".into()))
            }
            Some(WaitOn::Time { at }) => {
                out.insert("wait_at".into(), json!(at));
                Some("A date".into())
            }
            Some(WaitOn::Capacity { .. }) => Some("A free place".into()),
            Some(WaitOn::Event { .. }) => Some("Something to happen".into()),
            Some(WaitOn::Needs { .. }) => Some("A connection to come back".into()),
            None => match &row.holder {
                Holder::Member { member } => Some(format!("Waiting on {}", member_name(store, member, "the member")?)),
                Holder::Outside { who } => Some(clip(who, LINE_MOST)),
                Holder::System { name } => Some(clip(name, LINE_MOST)),
                Holder::Time { until } => {
                    out.insert("wait_at".into(), json!(until));
                    Some("A date".into())
                }
                _ => None,
            },
        },
        _ => None,
    };
    out.insert("wait_summary".into(), json!(wait));
    if let Some(outcome) = &row.outcome {
        if let Some(o) = store.find::<Outcome>(outcome.as_str())? {
            if sight.sees_project(&o.project) {
                out.insert("outcome_id".into(), json!(o.id));
                out.insert("outcome_title".into(), json!(o.title));
            }
        }
    }
    // How many wait behind it, as the caller sees them (`behind`, counted
    // by `reads::item_behind_seen`): a thread is told only the waiters it
    // sees, and none at all when it sees none.
    if behind > 0 {
        out.insert("behind".into(), json!(behind));
    }
    out.insert("repo".into(), json!(row.repo.as_ref().filter(|r| !r.trim().is_empty())));
    match row.state {
        ItemState::Closed => {
            if let Some(proof) = &row.proof {
                out.insert("closed_at".into(), json!(proof.at));
                let said = match &proof.what {
                    ProofOf::Manual { note } => clip(note, LINE_MOST),
                    ProofOf::Check { name, .. } => clip(&format!("Check {name} passed"), LINE_MOST),
                    ProofOf::Event { name, .. } => clip(name, LINE_MOST),
                    ProofOf::Answer { .. } => "Answered".into(),
                };
                out.insert("proof_summary".into(), json!(Some(said).filter(|s| !s.is_empty())));
            }
        }
        ItemState::Dropped => {
            if let Some(proof) = &row.proof {
                out.insert("closed_at".into(), json!(proof.at));
            }
            out.insert("proof_summary".into(), json!(row.drop_note.as_deref().map(|n| clip(n, LINE_MOST)).filter(|n| !n.is_empty())));
        }
        _ => {}
    }
    Ok(out)
}

/// What kind of thread it is, as the sidebar sorts them: a project's
/// discussion (its Hive's, or the member's own there), a worker in one of
/// its other roles, or a thread outside every project.
fn thread_kind(row: &Thread, role: Option<&Role>) -> &'static str {
    if row.project.is_none() {
        return "thread";
    }
    match role {
        Some(role) if role.project_role == Some(ProjectRole::Hive) => "discussion",
        Some(_) => "worker",
        None if matches!(row.origin, ThreadOrigin::Member { .. }) => "discussion",
        None if row.role.is_none() => "discussion",
        None => "worker",
    }
}

/// A thread's few facts. `memory`: each project's memory, for a thread
/// reading another's last line (none for the member). `live`: what the
/// transcripts hold of it now, whose last line and time are told as
/// `record.rows` tells them; without it, the record's, which its last
/// turn's end may be ahead of.
pub(crate) fn thread(store: &SqliteStore, sight: &Sight, memory: Option<&HashMap<ProjectId, Option<pill_proto::Millis>>>, live: Option<&ThreadView>, row: &Thread) -> Result<Map<String, Value>, StoreError> {
    let live_at = live.and_then(|view| view.last_at);
    let (row, said_at) = ThreadView::laid_over(live.cloned(), row.clone());
    let row = &row;
    let mut out = Map::new();
    let role = match &row.role {
        Some(role) => role_seen(store, sight, role)?,
        None => None,
    };
    out.insert("thread_kind".into(), json!(thread_kind(row, role.as_ref())));
    out.insert("role_name".into(), json!(role.as_ref().map(|r| cap(&r.name)).filter(|n| !n.is_empty())));
    out.insert("harness".into(), json!(row.harness.clone().or_else(|| role.as_ref().and_then(|r| r.harness.clone()))));
    out.insert("model".into(), json!(row.model.clone().or_else(|| role.as_ref().and_then(|r| r.model.clone()))));
    let last_at = live_at.or(row.last_turn.as_ref().map(|t| t.at)).or(row.last_at);
    out.insert("last_at".into(), json!(last_at));
    if let Some(at) = row.running_since {
        out.insert("running_since".into(), json!(at));
    }
    let told = match (&sight.thread, memory) {
        (Some(me), Some(memory)) => {
            let seen = json!({ "id": row.id, "project": row.project });
            crate::reads::last_line_told(me, &seen, said_at, memory)
        }
        (Some(_), None) => false,
        (None, _) => true,
    };
    if told && !row.last_line.trim().is_empty() {
        out.insert("last_line".into(), json!(clip(&row.last_line, LINE_MOST)));
    }
    // Only an ask the caller sees, by every draft merged into it and what
    // its setting and sign-in parts name, weighed at once.
    let needs = !crate::reads::asks_seen(store, sight, store.open_asks_of_thread(&row.id)?)?.is_empty();
    if needs {
        out.insert("needs_you".into(), json!(true));
    }
    Ok(out)
}

/// The tasks of an outcome and its parts, by where each stands.
pub(crate) fn outcome(store: &SqliteStore, actor: &Actor, row: &Outcome) -> Result<Map<String, Value>, StoreError> {
    let mut out = Map::new();
    let mut ids: Vec<OutcomeId> = vec![row.id.clone()];
    ids.extend(store.outcome_parts(&row.id)?.into_iter().map(|p| p.id));
    let (mut in_progress, mut queued, mut waiting, mut stuck, mut closed, mut dropped) = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
    for item in store.items_of_outcomes(&ids)? {
        match task_status(&item, actor) {
            "in_progress" => in_progress += 1,
            "queued" => queued += 1,
            // On the member, or put off until later: both counted as waiting here. (The outcome's page has no
            // Later lane: it sorts a parked task by its holder and claim, so it may show it as Queued.)
            "waiting" | "you" | "later" => waiting += 1,
            "stuck" => stuck += 1,
            "closed" => closed += 1,
            _ => dropped += 1,
        }
    }
    out.insert("counts".into(), json!({ "in_progress": in_progress, "queued": queued, "waiting": waiting, "stuck": stuck, "closed": closed, "dropped": dropped }));
    if ids.len() > 1 {
        out.insert("parts".into(), json!(ids.len() - 1));
    }
    out.insert("statement".into(), json!(row.statement.as_ref().map(|s| clip(&s.text, SUMMARY_MOST)).filter(|s| !s.is_empty())));
    Ok(out)
}

/// A project's open outcomes, threads running and asks waiting, as the
/// caller sees them.
pub(crate) fn project(store: &SqliteStore, sight: &Sight, owned: &OwnedSeen, project: &ProjectId) -> Result<Map<String, Value>, StoreError> {
    let outcomes_open = store.open_outcomes_of(project)?.iter().filter(|o| o.parent.is_none()).count();
    let threads_running = store.running_threads_of(project)?.iter().filter(|t| sight.sees_thread(t) && !t.origin.is_hidden_hub()).count();
    // Counted in its thread's project, else its item's, else its own; seen
    // by every draft merged into it and what its setting and sign-in parts
    // name, weighed at once for the project's asks.
    let mut here = Vec::new();
    for ask in store.open_asks()? {
        let (_, of) = owned(ask.thread.as_ref(), ask.item.as_ref())?;
        if of.as_ref().or(ask.project.as_ref()) == Some(project) {
            here.push(ask);
        }
    }
    let asks_open = crate::reads::asks_seen(store, sight, here)?.len();
    let mut out = Map::new();
    out.insert("counts".into(), json!({ "outcomes_open": outcomes_open, "threads_running": threads_running, "asks_open": asks_open }));
    Ok(out)
}

/// An ask's few facts: what it rests on, when it was raised and answered.
pub(crate) fn ask(row: &Ask) -> Map<String, Value> {
    let mut out = Map::new();
    let context = row.brief.context.trim();
    let summary = if !context.is_empty() {
        Some(clip(context, ASK_MOST))
    } else {
        serde_json::to_value(&row.parts)
            .ok()
            .and_then(|parts| parts.as_array()?.iter().find_map(|p| p["spec"]["question"].as_str().or(p["question"].as_str()).map(str::to_owned)))
            .map(|q| clip(&q, ASK_MOST))
            .filter(|q| !q.is_empty() && q != &row.title)
    };
    out.insert("summary".into(), json!(summary));
    out.insert("created_at".into(), json!(row.raised.at));
    if row.state == AskState::Answered {
        out.insert("answered_at".into(), json!(row.parts.iter().filter_map(|p| p.answer.as_ref().map(|a| a.at)).max()));
    }
    out
}

/// A notice's few facts, and the project it is filed in, as the Inbox files
/// it (the app's `noticeProject.ts`): its own, else that of the thread that
/// posted it, else (the hub's, a member's) of the one it is about; a hidden
/// check-in's the hub has swept too, never named itself. `rest`: its words
/// after its title. That thread is named only when the caller sees it, its
/// role never else.
pub(crate) fn notice(store: &SqliteStore, sight: &Sight, row: &Notice, rest: &str) -> Result<(Option<ProjectId>, Map<String, Value>), StoreError> {
    let seen = |id: Option<&ThreadId>| -> Result<Option<Thread>, StoreError> {
        match id {
            Some(id) => Ok(store.find::<Thread>(id.as_str())?.filter(|thread| sight.sees_thread(thread))),
            None => Ok(None),
        }
    };
    let poster = seen(row.from.thread())?;
    let about = match &row.thread {
        Some(_) => seen(row.thread.as_ref())?,
        None => poster.clone(),
    };
    let filed_by = if row.from.thread().is_some() { &poster } else { &about };
    let project = match row.project.clone().or_else(|| filed_by.as_ref()?.project.clone()) {
        Some(project) => Some(project),
        None => sight.swept_project_of(store, row.from.thread().or(row.thread.as_ref()))?,
    }
    .filter(|p| sight.sees_project(p));
    let author = match &row.from {
        Actor::Thread { .. } => match &poster {
            Some(thread) => {
                let role = match &thread.role {
                    Some(role) => role_name_seen(store, sight, role)?,
                    None => None,
                };
                Some(role.unwrap_or_else(|| if thread.project.is_some() { "Hive" } else { "Assistant" }.into()))
            }
            None => None,
        },
        Actor::Hub => Some("Pill".into()),
        Actor::Routine { .. } => Some("Routine".into()),
        Actor::Member { member } => Some(member_name(store, member, "Member")?),
        Actor::Page { .. } => Some("Member".into()),
        Actor::Outside { name } => Some(clip(&if sight.thread.is_some() { pill_proto::outside_name_told(name) } else { name.clone() }, 60)).filter(|name| !name.is_empty()).or(Some("Outside".into())),
    };
    let about = match about {
        Some(thread) if sight.thread.is_some() => Some(store.title_for(&Actor::Hub, &thread)?),
        other => other.map(|thread| thread.title),
    };
    let mut out = Map::new();
    out.insert("author".into(), json!(author));
    out.insert("thread_title".into(), json!(about.map(|title| clip(&pill_proto::plain_markdown::plain_title(&title), 80)).filter(|title| !title.is_empty())));
    out.insert("summary".into(), json!(Some(clip(rest, SUMMARY_MOST)).filter(|s| !s.is_empty())));
    out.insert("created_at".into(), json!(row.at));
    if row.pinned_deliverables_count > 0 {
        out.insert("deliverables_count".into(), json!(row.pinned_deliverables_count));
    }
    Ok((project, out))
}

/// A wiki page's few facts, its slug among them (where it opens).
pub(crate) fn wiki(row: &WikiPage) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("slug".into(), json!(row.slug));
    out.insert("summary".into(), json!(Some(clip(&row.summary, SUMMARY_MOST)).filter(|s| !s.is_empty())));
    out.insert("version".into(), json!(row.version));
    out.insert("pinned".into(), json!(row.pinned));
    out.insert("stale".into(), json!(row.stale_reason.is_some()));
    if row.needs_review {
        out.insert("needs_review".into(), json!(true));
    }
    out.insert("updated_at".into(), json!(row.updated_at));
    out
}

/// A page's last version and when it was written.
pub(crate) fn page(row: &Page) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(last) = row.versions.iter().max_by_key(|v| v.number) {
        out.insert("version".into(), json!(last.number));
        out.insert("updated_at".into(), json!(last.at));
    }
    out
}

/// A View's few facts: where it opens (its slug, and what a pin points at),
/// its icon, its live version (none for a pin, which keeps none), what fills
/// it, and when it last changed. Only of the row the caller already sees:
/// its actions by how many, never their scripts or machines.
///
/// `own`: whether its own icon is told too, only where the hub offers those
/// ([`crate::sidebar_pages::VIEW_BADGES_FEATURE`]). `drawn`: whether the
/// reader draws it (the app); a thread is told an SVG is one, never its text,
/// as `sidebar_page.list` tells it.
pub(crate) fn view(row: &SidebarPage, own: bool, drawn: bool) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("slug".into(), json!(row.slug));
    out.insert("icon".into(), json!(row.icon));
    match row.icon_custom.as_ref().filter(|_| own) {
        Some(SidebarPageCustomIcon::Svg { .. }) if !drawn => {
            out.insert("icon_custom".into(), json!({ "kind": "svg" }));
        }
        Some(icon) => {
            out.insert("icon_custom".into(), json!(icon));
        }
        None => {}
    }
    if let Some(pinned) = &row.deliverable {
        out.insert("deliverable".into(), json!(pinned));
    }
    if let Some(doc) = &row.wiki_page {
        out.insert("wiki_page".into(), json!(doc));
    }
    if !row.is_pin() {
        out.insert("version".into(), json!(row.version));
        let datasets = row.actions.iter().filter_map(|a| a.dataset.as_deref()).collect::<std::collections::BTreeSet<_>>().len();
        for (key, count) in [("actions_count", row.actions.len()), ("datasets_count", datasets)] {
            if count > 0 {
                out.insert(key.into(), json!(count));
            }
        }
    }
    out.insert("updated_at".into(), json!(row.updated_at));
    out
}

/// When a routine runs, in words, as the routines' page writes it.
pub(crate) fn schedule(when: &RoutineWhen) -> String {
    const MIN: i64 = 60_000;
    match when {
        RoutineWhen::Every { interval } => {
            let ms = *interval;
            if ms > 0 && ms % (24 * 60 * MIN) == 0 {
                let days = ms / (24 * 60 * MIN);
                if days == 1 { "Every day".into() } else { format!("Every {days} days") }
            } else if ms > 0 && ms % (60 * MIN) == 0 {
                let hours = ms / (60 * MIN);
                if hours == 1 { "Every hour".into() } else { format!("Every {hours} h") }
            } else {
                format!("Every {} min", (ms as f64 / MIN as f64).round() as i64)
            }
        }
        RoutineWhen::At { at } => {
            let times = at.times.iter().map(|m| format!("{:02}:{:02}", m / 60, m % 60)).collect::<Vec<_>>().join(", ");
            if at.days.is_empty() {
                format!("Daily at {times}")
            } else {
                let days = at.days.iter().map(|d| cap(&serde_json::to_value(d).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default())).collect::<Vec<_>>().join(", ");
                format!("{days} at {times}")
            }
        }
        RoutineWhen::On { event, .. } => clip(&format!("On {event}"), LINE_MOST),
        RoutineWhen::Watch(_) => "Watching".into(),
        RoutineWhen::IntegrationTrigger(trigger) => clip(&format!("On {} from {}", trigger.trigger_id, trigger.integration_id), LINE_MOST),
        RoutineWhen::Manual => "By hand".into(),
    }
}

/// A routine's few facts.
pub(crate) fn routine(row: &Routine) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("schedule_summary".into(), json!(schedule(&row.when)));
    out.insert("last_run_at".into(), json!(row.last_started));
    out.insert("next_at".into(), json!(row.next_at.filter(|_| matches!(row.state, pill_proto::RoutineState::On))));
    if row.running.is_some() {
        out.insert("running".into(), json!(true));
    }
    out
}

/// One line of markdown as words: its heading, list, quote or table marks dropped (a table's rule line entirely).
fn plain_line(line: &str) -> String {
    let line = line.trim();
    if !line.is_empty() && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
        return String::new();
    }
    let mut rest = line.trim_start_matches('#').trim_start_matches('>').trim_start();
    for mark in ["- ", "* ", "+ "] {
        if let Some(after) = rest.strip_prefix(mark) {
            rest = after;
        }
    }
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 {
        if let Some(after) = rest[digits..].strip_prefix(". ").or_else(|| rest[digits..].strip_prefix(") ")) {
            rest = after;
        }
    }
    rest.split('|').map(str::trim).filter(|cell| !cell.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A board post's few facts, its channel and seq among them (where it opens).
pub(crate) fn board_post(row: &pill_proto::BoardPost) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("channel".into(), json!(row.path));
    out.insert("seq".into(), json!(row.seq));
    out.insert("author".into(), json!(Some(row.handle.trim()).filter(|h| !h.is_empty())));
    out.insert("created_at".into(), json!(row.at));
    // The words past its first line, which is its title: each line without its markdown marks (a heading's `#`, a
    // list's or a quote's mark, a table's pipes and its rule), so a card reads words, not markup.
    let mut lines = row.body.lines().map(str::trim).skip_while(|l| l.is_empty());
    lines.next();
    let rest = lines.map(plain_line).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    out.insert("summary".into(), json!(Some(clip(&rest, LINE_MOST)).filter(|s| !s.is_empty())));
    if row.replies > 0 {
        out.insert("replies".into(), json!(row.replies));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_keeps_short_words_and_cuts_long_ones_at_a_word() {
        assert_eq!(clip("  Fix   the\n drag  ", 160), "Fix the drag");
        let long = "word ".repeat(60);
        let cut = clip(&long, 40);
        assert!(cut.chars().count() <= 40, "{cut}");
        assert!(cut.ends_with('\u{2026}'), "{cut}");
        assert!(!cut.contains("  "));
        // One long word with no space near the end is cut where it reaches.
        let solid = "a".repeat(100);
        assert_eq!(clip(&solid, 10).chars().count(), 10);
    }

    fn thread_row(origin: Value, project: Option<&str>, role: Option<&str>) -> Thread {
        let mut row = json!({ "id": "thr_01JD0000000000000000000001", "title": "A thread", "state": "warm", "origin": origin, "rev": 0, "created_rev": 0 });
        if let Some(project) = project {
            row["project"] = json!(project);
        }
        if let Some(role) = role {
            row["role"] = json!(role);
        }
        serde_json::from_value(row).unwrap()
    }

    /// A hub's one-shot check-in is never a chip; any other thread may be.
    #[test]
    fn a_hidden_check_in_is_hidden() {
        assert!(thread_row(json!({ "kind": "hub", "why": "place ready work", "hidden": true }), Some("prj_01JD0000000000000000000001"), None).origin.is_hidden_hub());
        assert!(!thread_row(json!({ "kind": "hub", "why": "a discussion" }), Some("prj_01JD0000000000000000000001"), None).origin.is_hidden_hub());
        assert!(!thread_row(json!({ "kind": "member", "member": "mem_01JD0000000000000000000001" }), None, None).origin.is_hidden_hub());
    }

    /// Home's threads are threads; a project's are its discussions, or
    /// workers in its other roles.
    #[test]
    fn a_threads_kind_follows_its_project_and_role() {
        let project_id = "prj_01JD0000000000000000000001";
        let project = Some(project_id);
        let member = json!({ "kind": "member", "member": "mem_01JD0000000000000000000001" });
        assert_eq!(thread_kind(&thread_row(member.clone(), None, None), None), "thread");
        assert_eq!(thread_kind(&thread_row(member.clone(), project, None), None), "discussion");
        let role = |project_role: Option<&str>| -> Role {
            let mut row = json!({ "id": "rol_01JD0000000000000000000001", "scope": { "kind": "project", "project": project_id }, "name": "x", "rev": 0, "created_rev": 0 });
            if let Some(r) = project_role {
                row["project_role"] = json!(r);
            }
            serde_json::from_value(row).unwrap()
        };
        let roled = thread_row(member, project, Some("rol_01JD0000000000000000000001"));
        assert_eq!(thread_kind(&roled, Some(&role(Some("hive")))), "discussion");
        assert_eq!(thread_kind(&roled, Some(&role(Some("workhorse")))), "worker");
        assert_eq!(thread_kind(&roled, Some(&role(None))), "worker");
    }

    #[test]
    fn a_board_posts_lines_lose_their_markdown_marks() {
        assert_eq!(plain_line("## Step 1 done"), "Step 1 done");
        assert_eq!(plain_line("- **Branch** on main"), "**Branch** on main");
        assert_eq!(plain_line("12. twelfth"), "twelfth");
        assert_eq!(plain_line("> quoted"), "quoted");
        assert_eq!(plain_line("| step | result |"), "step result");
        assert_eq!(plain_line("|---|:---:|"), "");
        assert_eq!(plain_line("2026 was a year"), "2026 was a year");
    }

    #[test]
    fn a_schedule_reads_as_the_routines_page_writes_it() {
        assert_eq!(schedule(&RoutineWhen::Every { interval: 86_400_000 }), "Every day");
        assert_eq!(schedule(&RoutineWhen::Every { interval: 2 * 3_600_000 }), "Every 2 h");
        assert_eq!(schedule(&RoutineWhen::Every { interval: 15 * 60_000 }), "Every 15 min");
        assert_eq!(schedule(&RoutineWhen::Manual), "By hand");
        let at: RoutineWhen = serde_json::from_value(json!({ "kind": "at", "at": { "times": [540, 1050], "days": ["mon", "fri"] } })).unwrap();
        assert_eq!(schedule(&at), "Mon, Fri at 09:00, 17:30");
        let daily: RoutineWhen = serde_json::from_value(json!({ "kind": "at", "at": { "times": [480] } })).unwrap();
        assert_eq!(schedule(&daily), "Daily at 08:00");
    }
}
