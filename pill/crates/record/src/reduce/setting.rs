//! A member's setting, sent by a thread. Every setting is a tool a thread
//! may call; the record decides what the call does by who the thread's turn
//! is for. A turn on the member's direct word ([`DirectAuth`]: his own
//! message, or the same request carried on, `15a35edd89`) applies a setting
//! at once as him wherever the thread may reach it, short of the hard
//! floor, a secret he must type, the `directed_allows` guards (which hold
//! a thread in an Isolated VM or a cloud sandbox to it) and sealed walls,
//! and only while the thread's approvals ask nothing first
//! (`direct::asks_first`). A turn on his own message that carries no
//! `DirectAuth` (e.g. a routine's thread or a turn a routine steered)
//! applies at once only what is in the thread's scope and not
//! `always_ask`, under the same approvals; any other turn (a routine's, a
//! contact's, a timer's, an unsolicited peer's) raises a `change` ask, and
//! his yes applies it as him. Either way a
//! `setting.changed` line says which thread changed it, who asked, and where.

use pill_proto::command::*;
use pill_proto::*;
use rusqlite::OptionalExtension;
use serde_json::json;

use super::sight::Viewer;
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, Stop, R};

fn change(spec: &PartSpec) -> Option<&Command> {
    match spec {
        PartSpec::Change {
            of: Some(ChangeOf::Setting { command }),
            ..
        } => Some(command),
        _ => None,
    }
}

/// Whether an ask part is a setting a thread asked to change.
pub(crate) fn asks(spec: &PartSpec) -> bool {
    change(spec).is_some()
}

/// Whether an ask part is the member's alone to answer: every setting a
/// thread asked to change is, but a sandbox job (`job.start`) asked by a
/// thread under its project's Hive, which Hive may decide
/// (`hive_may_decide`): that is Hive's. Anything else is not a setting, and not the member's
/// for being one.
pub(crate) fn asks_member(ctx: &Ctx, spec: &PartSpec, asking: Option<&ThreadId>) -> R<bool> {
    let Some(command) = change(spec) else {
        return Ok(false);
    };
    let Command::JobStart(job) = command else {
        return Ok(true);
    };
    let Some(asker) = asking.map(|id| ctx.get::<Thread>(id.as_str())).transpose()?.flatten() else {
        return Ok(true);
    };
    Ok(!hive_may_decide(ctx, &asker, job)?)
}

/// Whether a job `asker` asked for is its project's Hive's to decide, as
/// its project stands now: `asker` is a thread of a project, not its Hive;
/// the job is one Hive could run unasked itself ([`job_for_hive`]); and the
/// project's Hive does not only read and its approvals ask nothing first. Which Hive thread takes it is checked again once it
/// is found ([`hive_decides`]).
fn hive_may_decide(ctx: &Ctx, asker: &Thread, job: &JobStart) -> R<bool> {
    let Some(project) = &asker.project else {
        return Ok(false);
    };
    if !job_for_hive(ctx, asker, job)? || super::job::is_hive(ctx, asker)? {
        return Ok(false);
    }
    let Some(role) = crate::may::project_role(ctx, project, ProjectRole::Hive)? else {
        return Ok(false);
    };
    // A Hive whose role runs in an Isolated VM starts nothing that touches
    // a machine (`job::check`): such a job is the member's, never asked of
    // a Hive whose yes could not start it. A cloud sandbox job touching no
    // machine is still Hive's.
    if job.sandbox.as_ref().is_none_or(JobSandbox::on_machine)
        && (super::targets::role_in_isolated_vm(ctx, project, &role.id)? || !super::containment::hive_acts_for(ctx, project, &role.id, &job.thread)?)
    {
        return Ok(false);
    }
    let workspace = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.asks_first).unwrap_or_default();
    Ok(!role.reads_only && role.asks_first.unwrap_or(workspace) == AsksFirst::Nothing)
}

/// What of a job `asker` asked for lets Hive decide it, whoever Hive is:
/// only a job in a new sandbox, destroyed once it ends (a command on a
/// machine, one in a sandbox already running, which may be another
/// project's, and one kept, which runs and bills until someone destroys
/// it, are the member's); for a thread of `asker`'s project; neither
/// `asker` nor that thread a contact's conversation or one that only
/// reads; sending only a folder `asker` may send for it unasked
/// (`job::folder_sent_for_target`); on nothing kept from `asker`'s work
/// (a place whose reach does not cover it).
fn job_for_hive(ctx: &Ctx, asker: &Thread, job: &JobStart) -> R<bool> {
    job_for_hive_kept(ctx, asker, job, None)
}

/// [`job_for_hive`], with a cloud sandbox an ask to Hive kept from the
/// turn it was raised in ([`Ask::for_hive_sandbox`]): its workspace is one
/// the files it brings back may land in too, while it still holds for the
/// thread ([`kept_sandbox_workspace`]).
fn job_for_hive_kept(ctx: &Ctx, asker: &Thread, job: &JobStart, kept: Option<&HiveSandbox>) -> R<bool> {
    let Some(sandbox) = &job.sandbox else {
        return Ok(false);
    };
    if sandbox.sandbox.is_some() || sandbox.keep || asker.contact_conversation() {
        return Ok(false);
    }
    let Some(target) = ctx.get::<Thread>(job.thread.as_str())? else {
        return Ok(false);
    };
    if target.contact_conversation() || target.project != asker.project {
        return Ok(false);
    }
    // One that packs or unpacks on a machine its asker, kept in a cloud
    // sandbox, may not act on is the member's.
    if !super::containment::allows(ctx, asker, &Command::JobStart(job.clone()))? {
        return Ok(false);
    }
    if super::ask::reads_only(ctx, &asker.id)? || super::ask::reads_only(ctx, &target.id)? {
        return Ok(false);
    }
    if !super::job::upload_unasked(ctx, asker, &target, sandbox)? {
        return Ok(false);
    }
    // Files a job brings back are written on the thread's machine: Hive
    // decides only those that land where the thread may write.
    if sandbox.pull.is_some() {
        let workspace = match super::job::turn_workspace(ctx, &target)? {
            Some(workspace) => Some(workspace),
            None => match kept {
                Some(kept) => kept_sandbox_workspace(ctx, &target, kept)?,
                None => None,
            },
        };
        // And only those folder access lets land there, on a machine: past
        // it the hub takes the member's own yes alone (`Job::folder_in`).
        let in_workspace = sandbox.pull_to().zip(workspace.as_ref()).is_some_and(|(to, workspace)| pill_proto::path_within(to, std::slice::from_ref(workspace)));
        if !super::job::pull_lands_unasked_in(ctx, &target, sandbox, workspace)? || !(in_workspace || super::folder_access::lands_allowed(ctx, &target, sandbox)?) {
            return Ok(false);
        }
    }
    if let Some(reach) = reach_target_of(&Command::JobStart(job.clone())) {
        let (_, reach) = super::reach::reach_of(ctx, &reach)?;
        if !super::reach::reaching(ctx, asker)?.covers(&reach) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The workspace of a cloud sandbox an ask to Hive kept ([`Ask::for_hive_sandbox`]),
/// while it still holds for `target`: given no folder, at no node or place,
/// not a contact's conversation, still allowed to run in a sandbox of that
/// provider (itself, or a parent it helps: `job::may_run_in`), and the
/// workspace one a sandbox's may be ([`pill_proto::sandbox_workspace_ok`]).
/// So a retarget to a machine, a provider removed or a folder given since
/// fails closed.
fn kept_sandbox_workspace(ctx: &Ctx, target: &Thread, kept: &HiveSandbox) -> R<Option<String>> {
    let given = target.folder.as_deref().is_some_and(|f| !f.trim().is_empty());
    if given || target.node.is_some() || target.place.is_some() || target.contact_conversation() {
        return Ok(None);
    }
    if !super::job::may_run_in(ctx, target, &kept.provider)? {
        return Ok(None);
    }
    Ok(pill_proto::sandbox_workspace_ok(&kept.workspace))
}

/// The cloud sandbox to keep with an ask to Hive for `job`
/// ([`Ask::for_hive_sandbox`]): the one the thread it runs for works in now,
/// when the job brings files back.
pub(crate) fn hive_sandbox_of(ctx: &Ctx, job: &JobStart) -> R<Option<HiveSandbox>> {
    if job.sandbox.as_ref().is_none_or(|s| s.pull.is_none()) {
        return Ok(None);
    }
    let Some(target) = ctx.get::<Thread>(job.thread.as_str())? else {
        return Ok(None);
    };
    super::job::turn_sandbox(ctx, &target)
}

/// Whether `hive` decides the jobs the threads under it ask for, as it
/// stands now: there and not archived, its project's Hive, not only
/// reading, and with approvals that ask nothing first.
pub(crate) fn hive_decides(ctx: &Ctx, hive: &ThreadId) -> R<bool> {
    let Some(row) = ctx.get::<Thread>(hive.as_str())? else {
        return Ok(false);
    };
    Ok(row.state != ThreadState::Archived
        && !row.contact_conversation()
        && super::job::is_hive(ctx, &row)?
        && !super::ask::reads_only(ctx, hive)?
        && super::job::asks_nothing_first(ctx, &row)?)
}

/// What Hive is told when its yes to a job asked of it is refused: it may
/// no longer decide that job, so the worker's ask is closed with a no and
/// the worker asks again, which reaches the member.
pub(crate) const HIVE_MAY_NOT_DECIDE: &str = "you can no longer decide this job (your role now only reads or asks first, or the job is no longer one Hive decides): answer it `no` with a note telling the thread to call `job_start` again, and the member will be asked";

/// What the thread that asked is told when Hive's yes can no longer start
/// its job.
pub(crate) use pill_proto::sandbox_jobs::WORKER_ASKS_AGAIN;

/// Whether Hive thread `hive` may start `job` from where it is itself kept,
/// as the record stands now. Its role's place alone says nothing of it: one
/// thread may be moved, or left, apart from its role. Asked before an ask
/// goes to a Hive thread already there (`run::hive_waiting_on`), and again
/// of its yes ([`hive_may_start`]), so neither gives it a job the other
/// refuses.
pub(crate) fn hive_reaches_job(ctx: &Ctx, hive: &Thread, job: &JobStart) -> R<bool> {
    // A Hive moved into an Isolated VM (its own target, or its role's)
    // since it was asked, or whose last turn was left in one, or that helps a
    // thread in one, starts nothing
    // that touches a machine: its start would be refused (`job::check`). A
    // cloud sandbox job touching no machine it still starts.
    if job.sandbox.as_ref().is_none_or(JobSandbox::on_machine) && super::targets::caller_in_vm(ctx, hive)? {
        return Ok(false);
    }
    // Nor does one kept in a cloud sandbox say yes for a machine it may not
    // act on itself.
    super::containment::allows(ctx, hive, &Command::JobStart(job.clone()))
}

/// Whether Hive thread `hive` may still start the job of an ask raised to
/// Hive (`for_hive`), as the record stands now. Checked when Hive says
/// yes, and again when the hub starts it, so a Hive made to only read, or
/// to ask first, since (or a job moved out of its reach) is never started
/// on that yes.
pub(crate) fn hive_may_start(ctx: &Ctx, ask: &Ask, hive: &ThreadId, job: &JobStart) -> R<bool> {
    if ask.for_hive.is_none() {
        return Ok(false);
    }
    let asker = ask.thread.clone().or_else(|| match &ask.raised.by {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    });
    let Some(asker) = asker.map(|id| ctx.get::<Thread>(id.as_str())).transpose()?.flatten() else {
        return Ok(false);
    };
    if !hive_decides(ctx, hive)? {
        return Ok(false);
    }
    let Some(hive_row) = ctx.get::<Thread>(hive.as_str())? else {
        return Ok(false);
    };
    if !hive_reaches_job(ctx, &hive_row, job)? {
        return Ok(false);
    }
    let same_project = hive_row.project.is_some() && hive_row.project == asker.project;
    Ok(same_project && job_for_hive_kept(ctx, &asker, job, ask.for_hive_sandbox.as_ref())?)
}

/// The hub starts a job Hive said yes to (`setting-approved:<ask>:<part>`,
/// from `hub_finishes`): only for an ask raised to Hive, whose part asks
/// for this very job and was said yes to by a Hive thread and not used
/// yet, and only while that Hive may still start it ([`hive_may_start`]).
/// The job is kept as that Hive thread's.
pub(crate) fn hive_approved_job(ctx: &mut Ctx, id: &str, job: &JobStart) -> R<Output> {
    let refused = || not_allowed("the hub starts a job only on Hive's yes to a job asked of it");
    let Some((ask, part)) = id.strip_prefix("setting-approved:").and_then(|rest| rest.rsplit_once(':')) else {
        return refused();
    };
    let Some(ask) = ctx.get::<Ask>(ask)? else {
        return refused();
    };
    let Some(slot) = ask.parts.iter().find(|p| p.id == part) else {
        return refused();
    };
    let asked = matches!(change(&slot.spec), Some(Command::JobStart(kept)) if kept == job);
    let hive = match &slot.answer {
        Some(given) if asked && given.value == AnswerValue::Yes && given.used.is_none() && given.by.is_none() => given.hive.clone(),
        _ => None,
    };
    let Some(hive) = hive else {
        return refused();
    };
    // A copy of the hub that moved away starts nothing more, as for the
    // member's own job (`store`).
    if let Some(to) = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.moved_to) {
        return not_allowed(format!("the hub moved to {to}: this copy takes no more commands"));
    }
    if !hive_may_start(ctx, &ask, &hive, job)? {
        return not_allowed(WORKER_ASKS_AGAIN);
    }
    // The job's id the record minted with the ask (`by_thread`,
    // `answered`), checked free here as the hub, whose word starts it: as
    // the Hive thread, `Ctx::new_id` refuses any id named
    // (`CHOSEN_ID_REFUSED`).
    let id = ctx.new_id(RowKind::Job, &job.id)?;
    // Whose doing it is (invariant 9): the run that raised the ask, or the
    // run Hive's yes was given on, as of then; never the turn Hive is on
    // now, as the hub starts it.
    let from_routine = match super::routine::ask_routine_provenance(ctx, &ask)? {
        Some(routine) => Some(routine),
        None => super::routine::approval_routine(ctx, &ask.id, part, Some(&hive))?,
    };
    let by = std::mem::replace(&mut ctx.actor, Actor::Thread { thread: hive });
    let out = super::job::start_with(ctx, job, Some(id), Some(ask.id.clone()), from_routine);
    ctx.actor = by;
    out
}

/// The ask a job the member's yes starts answers, sent again as him by the
/// hub (`setting-approved:<ask>:<part>`, from `finish_held`, which sends
/// the kept job as it is): one whose part asks for this very job and was
/// said yes to; with the routine whose run raised it
/// ([`super::routine::ask_routine_provenance`]), or whose run the owner's
/// assistant thread said yes on for him
/// ([`super::routine::approval_routine`]), so the job stays that run's
/// (invariant 9). None for any other job the member starts.
pub(crate) fn member_approved_job_routine(ctx: &Ctx, id: &str, job: &JobStart) -> R<Option<(AskId, Option<RoutineId>)>> {
    let Some((ask, part)) = id.strip_prefix("setting-approved:").and_then(|rest| rest.rsplit_once(':')) else {
        return Ok(None);
    };
    let Some(ask) = ctx.get::<Ask>(ask)? else {
        return Ok(None);
    };
    let Some(slot) = ask.parts.iter().find(|p| p.id == part) else {
        return Ok(None);
    };
    let asked = matches!(change(&slot.spec), Some(Command::JobStart(kept)) if kept == job);
    if !asked || !slot.answer.as_ref().is_some_and(|given| approves(&given.value)) {
        return Ok(None);
    }
    let routine = match super::routine::ask_routine_provenance(ctx, &ask)? {
        Some(routine) => Some(routine),
        None => super::routine::approval_routine(ctx, &ask.id, part, None)?,
    };
    Ok(Some((ask.id, routine)))
}

/// The routine whose run a setting the hub finishes on the member's yes is
/// (`setting-approved:<ask>:<part>`, from `finish_held`, sent again as
/// him): any but a job, which [`member_approved_job_routine`] settles. Only
/// for a part that asks for this very setting and was said yes to
/// ([`same_as_kept`]). The routine whose run raised the ask
/// ([`super::routine::ask_routine_provenance`]), or whose run the yes was
/// given on ([`super::routine::approval_routine`]), so what it does stays
/// that run's (invariant 9). None for anything else the member sends.
pub(crate) fn member_approved_setting_routine(ctx: &Ctx, id: &str, command: &Command) -> R<Option<RoutineId>> {
    let Some((ask, part)) = id.strip_prefix("setting-approved:").and_then(|rest| rest.rsplit_once(':')) else {
        return Ok(None);
    };
    let Some(ask) = ctx.get::<Ask>(ask)? else {
        return Ok(None);
    };
    let Some(slot) = ask.parts.iter().find(|p| p.id == part) else {
        return Ok(None);
    };
    if !slot.answer.as_ref().is_some_and(|given| given.value == AnswerValue::Yes) {
        return Ok(None);
    }
    let Some(kept) = change(&slot.spec) else {
        return Ok(None);
    };
    if !same_as_kept(kept, command) {
        return Ok(None);
    }
    if let Some(routine) = super::routine::ask_routine_provenance(ctx, &ask)? {
        return Ok(Some(routine));
    }
    if let Some(routine) = super::routine::approval_routine(ctx, &ask.id, part, None)? {
        return Ok(Some(routine));
    }
    // A change asked with another part it needs (a key account's key, a
    // `private` part): the run any of its answers was given on, as the
    // record's own apply of such an ask reads it ([`answered_routine`]), so
    // a key given on a routine's turn keeps the change that run's however
    // the hub finishes it (invariant 9).
    answered_routine(ctx, &ask)
}

/// Whether `command` is the setting an ask kept: the same as its caller
/// sent it (`Command::as_sent`, which leaves out the hub's own word, where
/// its words may have come from too), or but for the fields only the hub
/// fills in (`pill_proto::hub_filled`). Nothing else may differ.
fn same_as_kept(kept: &Command, command: &Command) -> bool {
    let refilled = || kept.name() == command.name() && !pill_proto::hub_filled(command.name()).is_empty() && matches!((strip_hub_filled(kept), strip_hub_filled(command)), (Some(a), Some(b)) if a == b);
    kept.as_sent() == command.as_sent() || refilled()
}

/// A command as JSON without what only the hub fills in, so a setting the
/// hub sends again with it filled reads as the one the ask kept: what it
/// clears of a command as sent (`Command::as_sent`), the fields
/// `pill_proto::hub_filled` names, and for a custom sandbox provider also
/// its setup page and tier, which the hub takes from the plugin's own
/// description (`places::before`). None when it is not an object of
/// arguments: compared as nothing, it matches nothing.
fn strip_hub_filled(command: &Command) -> Option<serde_json::Value> {
    let mut sent = command.as_sent().into_owned();
    if let Command::SandboxProviderAdd(a) = &mut sent {
        if a.kind == SandboxKind::Custom {
            a.setup_url = None;
            a.tier = None;
        }
    }
    let mut value = serde_json::to_value(&sent).ok()?;
    let args = value.get_mut("args")?.as_object_mut()?;
    for field in pill_proto::hub_filled(command.name()) {
        args.remove(*field);
    }
    Some(value)
}

/// The project a setting command is about, when its arguments name one:
/// its `project`, or its scope's.
fn project_of(command: &Command) -> Option<ProjectId> {
    let value = serde_json::to_value(command).ok()?;
    let args = &value["args"];
    args["project"]
        .as_str()
        .or_else(|| args["scope"]["project"].as_str())
        .or_else(|| args["to_project"].as_str())
        .and_then(|project| project.parse().ok())
}

/// A row a command names by its id that belongs to a project, or to the
/// workspace: a routine, a role, a rule, a playbook, a folder of past
/// sessions or a contact. `found` is false when there is no such row, so
/// the caller refuses it as one about nothing, exactly as one kept from it
/// across a sealed wall, either way.
pub(crate) struct Named {
    pub row: RowRef,
    pub found: bool,
    /// The projects it is tied to: one for a project's routine, role, rule,
    /// playbook or folder; any number for a contact; none for the
    /// workspace's own.
    pub projects: Vec<ProjectId>,
}

/// The row a command names by its id, with the projects it is tied to.
pub(crate) fn named_row(ctx: &Ctx, command: &Command) -> R<Option<Named>> {
    use Command as C;
    fn scoped(scope: Scope) -> Vec<ProjectId> {
        match scope {
            Scope::Project { project } => vec![project],
            Scope::Workspace => Vec::new(),
        }
    }
    let named = |kind: RowKind, id: &str, projects: Option<Vec<ProjectId>>| Named {
        row: RowRef::new(kind, id),
        found: projects.is_some(),
        projects: projects.unwrap_or_default(),
    };
    Ok(Some(match command {
        C::RoleUpdate(RoleUpdate { role, .. }) | C::RoleRemove(OnRole { role }) => {
            named(RowKind::Role, role.as_str(), ctx.get::<Role>(role.as_str())?.map(|r| scoped(r.scope)))
        }
        C::RuleEdit(RuleEdit { rule, .. }) | C::RuleRemove(OnRule { rule }) => {
            named(RowKind::Rule, rule.as_str(), ctx.get::<Rule>(rule.as_str())?.map(|r| scoped(r.scope)))
        }
        C::PlaybookUpdate(PlaybookUpdate { playbook, .. }) | C::PlaybookRemove(OnPlaybook { playbook }) | C::PlaybookCopy(PlaybookCopy { playbook, .. }) => named(
            RowKind::Playbook,
            playbook.as_str(),
            ctx.get::<Playbook>(playbook.as_str())?.map(|p| scoped(p.scope)),
        ),
        // A use of a rule marked wrong is about that rule, a project's own
        // where it is one; a View deleted is about its project's sidebar
        // (TP-3): across a sealed wall, refused as one not there.
        C::RuleMark(RuleMark { rule, .. }) => named(RowKind::Rule, rule.as_str(), ctx.get::<Rule>(rule.as_str())?.map(|r| scoped(r.scope))),
        C::SidebarPageDelete(SidebarPageOn { page }) | C::SidebarPageAllowPaths(SidebarPageAllowPaths { page, .. }) => named(
            RowKind::SidebarPage,
            page.as_str(),
            ctx.get::<SidebarPage>(page.as_str())?.map(|p| p.project.into_iter().collect()),
        ),
        C::SourceRemove(SourceRemove { node, path }) | C::SourceRescan(SourceRescan { node, path, .. }) => {
            let key = super::setup::source_key(node, path);
            let row = ctx.get::<SessionSource>(&key)?;
            named(RowKind::SessionSource, &key, row.map(|s| s.project.into_iter().collect()))
        }
        C::ContactUpdate(ContactUpdate { contact, .. })
        | C::ContactRemove(OnContact { contact })
        | C::ContactChannelStyleSet(ContactChannelStyleSet { contact, .. })
        | C::ContactChannelVoiceSet(ContactChannelVoiceSet { contact, .. })
        | C::ContactChannelCardsSet(ContactChannelCardsSet { contact, .. }) => {
            named(RowKind::Contact, contact.as_str(), ctx.get::<Contact>(contact.as_str())?.map(|c| c.projects))
        }
        _ => {
            let value = serde_json::to_value(command).unwrap_or_default();
            let Some(routine) = value["args"]["routine"].as_str() else {
                return Ok(None);
            };
            named(RowKind::Routine, routine, ctx.get::<Routine>(routine)?.map(|r| scoped(r.scope)))
        }
    }))
}

/// Whether `row`'s thread sees the View a command names, where it sits on
/// Home's sidebar and so in no project whose wall would hold it: as the
/// reads show it (`crate::sidebar_page::sees_page`), never to a thread with
/// a sealed side, a straddler or a contact's conversation. Any other row:
/// its projects' walls say.
fn home_view_seen(ctx: &Ctx, row: &Thread, named: &Named) -> R<bool> {
    if named.row.kind != RowKind::SidebarPage || !named.projects.is_empty() {
        return Ok(true);
    }
    let Some(page) = ctx.get::<SidebarPage>(&named.row.id)? else { return Ok(false) };
    match crate::sidebar_page::caller_of(ctx.conn, &Actor::Thread { thread: row.id.clone() }) {
        Ok(caller) => crate::sidebar_page::sees_page(ctx.conn, &caller, &page),
        Err(Stop::No(_)) => Ok(false),
        Err(other) => Err(other),
    }
}

/// The one project a row named by its id belongs to: a project's routine,
/// role, rule, playbook or folder of past sessions. A contact tied to
/// projects is the workspace's, checked against each of them.
fn owned_by(named: &Named) -> Option<ProjectId> {
    match named.row.kind {
        RowKind::Contact => None,
        _ => named.projects.first().cloned(),
    }
}

/// The project a setting is about, read from the rows it names as well: a
/// routine, role, rule, playbook or folder named by its id is its project's.
/// A row of a project is that project's setting, never the workspace's, so
/// changing or removing it is checked against the project as any of its
/// settings is.
pub(crate) fn project_in(ctx: &Ctx, command: &Command) -> R<Option<ProjectId>> {
    if let Some(project) = project_of(command) {
        return Ok(Some(project));
    }
    Ok(named_row(ctx, command)?.as_ref().and_then(owned_by))
}

/// The connection a command anyone may send names by its id: a new reader,
/// or a test.
fn connection_of(command: &Command) -> Option<&ConnectionId> {
    match command {
        Command::ConnectionUpdate(a) => Some(&a.connection),
        Command::ConnectionTest(a) => Some(&a.connection),
        _ => None,
    }
}

/// The resource a workspace setting names by its id, whose reach says what
/// work it serves: an account, a place, a connection, a Git account, a
/// line or something only so many may hold; for `reach.set`, its target.
fn reach_target_of(command: &Command) -> Option<ReachTarget> {
    // `reach.set` names its resource under `target`, not at the top.
    if let Command::ReachSet(a) = command {
        return Some(a.target.clone());
    }
    let value = serde_json::to_value(command).ok()?;
    let args = &value["args"];
    let text = |key: &str| args[key].as_str().map(str::to_owned);
    if let Some(account) = text("account") {
        return Some(ReachTarget::Account { account });
    }
    if let Some(place) = text("place").and_then(|p| p.parse().ok()) {
        return Some(ReachTarget::Place { place });
    }
    if let Some(connection) = text("connection").and_then(|c| c.parse().ok()) {
        return Some(ReachTarget::Connection { connection });
    }
    if let Some(git_account) = text("git_account").and_then(|g| g.parse().ok()) {
        return Some(ReachTarget::GitAccount { git_account });
    }
    if let Some(channel) = text("channel") {
        return Some(ReachTarget::Channel { channel });
    }
    if let Some(resource) = text("resource").and_then(|r| r.parse().ok()) {
        return Some(ReachTarget::Resource { resource });
    }
    None
}

/// Whether a reach names anything sealed: a sealed compartment, a project
/// in one (reached, or left out by `except`), a thread whose work is in
/// one (itself, a parent or its root: a thread reach never reaches into a
/// sealed compartment, but its id is still that compartment's), or a line
/// whose channel is kept for one (its own reach names one, as
/// `routine::reach_seen` reads it). The resource is then that
/// compartment's, and work it does not cover is not told of it: refused
/// as a row that is not there, its row not shown. The hub reads it the
/// same way (`pill_hub::scope::names_sealed`).
///
/// A line's channel is read for what it is kept for, not what it leaves
/// out: the resource's row holds the line's name, never the channel's
/// `except`, so a channel for everything but a sealed project
/// (`everywhere except [vault]`) seals nothing. One kept for sealed work
/// and open work alike (`only [open, vault]`) is the sealed
/// compartment's for every resource on it, the open work's threads not
/// on the line included: it fails closed, as one viewer-blind answer the
/// hub's offers can hold (`scope::Named::sealed`).
pub(crate) fn names_sealed(ctx: &Ctx, reach: &Reach) -> R<bool> {
    names_sealed_on(ctx.conn, reach)
}

/// [`names_sealed`], on a connection: what the owner's assistant's walls
/// (`assistant::open_channel_on`) read too, said in one place.
pub(crate) fn names_sealed_on(conn: &rusqlite::Connection, reach: &Reach) -> R<bool> {
    names_sealed_through_on(conn, reach, true, &mut Vec::new())
}

/// Whether work reaching as `mine` is told of a resource kept for
/// `reach`: one it covers, or (for work with no side in a sealed
/// compartment) one that names nothing sealed. So the wall holds both
/// ways: open work is told of nothing a sealed compartment keeps, and
/// sealed work (a straddler included) of nothing outside it that it may
/// not use. A resource it is not told of is refused as one not there, and
/// its row is not shown, so no answer tells the two apart.
pub(crate) fn reach_seen(ctx: &Ctx, mine: &Reaching, reach: &Reach) -> R<bool> {
    Ok(mine.covers(reach) || (!mine.sealed() && !names_sealed(ctx, reach)?))
}

/// [`names_sealed_on`], each line's channel followed once (`lines_seen`),
/// so lines that name each other end; `excepting` when the reach's own
/// `except` counts (the resource's, not a line's channel's).
fn names_sealed_through_on(conn: &rusqlite::Connection, reach: &Reach, excepting: bool, lines_seen: &mut Vec<String>) -> R<bool> {
    let project_sealed = |project: &ProjectId| -> R<bool> { Ok(!super::assistant::open_work_on(conn, Some(project))?) };
    match &reach.projects {
        ProjectReach::Only { projects } => {
            for project in projects {
                if project_sealed(project)? {
                    return Ok(true);
                }
            }
        }
        ProjectReach::Compartments { compartments } => {
            for compartment in compartments {
                if ctx::get::<Compartment>(conn, compartment.as_str())?.is_some_and(|c| c.sealed) {
                    return Ok(true);
                }
            }
        }
        ProjectReach::None | ProjectReach::All => {}
    }
    if excepting {
        for project in &reach.except {
            if project_sealed(project)? {
                return Ok(true);
            }
        }
    }
    if let ThreadReach::Only { threads } = &reach.threads {
        for thread in threads {
            if let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? {
                if !super::assistant::open_thread_on(conn, &row)? {
                    return Ok(true);
                }
            }
        }
    }
    for line in &reach.lines {
        if lines_seen.contains(line) {
            continue;
        }
        lines_seen.push(line.clone());
        if let Some(channel) = ctx::get::<Channel>(conn, line)? {
            if names_sealed_through_on(conn, &channel.reach, false, lines_seen)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// A project's setting anyone may send, named by a thread for a project
/// other than its own: projects are walls for settings, so another
/// project's name, icon, places, pause or archive, its roles, rules and
/// playbooks are never the thread's to change itself. It proposes them,
/// and the member is asked ([`routes_through`], [`by_thread`]).
fn elsewhere(ctx: &Ctx, command: &Command) -> R<Option<(Option<ProjectId>, ProjectId)>> {
    let Actor::Thread { thread } = &ctx.actor else {
        return Ok(None);
    };
    if command.caller() != Caller::Anyone || !pill_proto::is_setting(command.name()) {
        return Ok(None);
    }
    let Some(project) = project_in(ctx, command)? else {
        return Ok(None);
    };
    let own = ctx.get::<Thread>(thread.as_str())?.and_then(|t| t.project);
    Ok((own.as_ref() != Some(&project)).then_some((own, project)))
}

/// What the member is told when a thread with a sealed side asks for a new
/// project ([`routes_through`], [`by_thread`]): his yes makes it open, never
/// in the compartment it was asked from.
pub const NEW_PROJECT_IS_OPEN: &str =
    "An open project, outside any sealed compartment: every open thread can read its name.";

/// Whether a thread's command goes through [`by_thread`] though anyone may
/// send it: another project's setting, from a thread outside every project
/// or of another project, which the member is asked, never applied by the
/// thread (a project's own threads change its settings as before; one
/// across a sealed compartment, either way, is refused as nothing by
/// [`guard`]); a thread put on another machine by one whose approvals ask
/// everything first (`remote::moves_threads`, [`exec_by_thread`]); a folder
/// sent with a project's work; a role's change that is the member's alone
/// (its model, harness, effort, fallbacks, limits or permissions: always
/// asked, `always_asked`) or one to a workspace role's words; and a
/// playbook's change that is the member's to say.
pub(crate) fn routes_through(ctx: &Ctx, command: &Command) -> R<bool> {
    if elsewhere(ctx, command)?.is_some() {
        return Ok(true);
    }
    // A thread whose approvals ask everything first puts none on another
    // machine before the member said so.
    if asks_to_move(ctx, command)? {
        return Ok(true);
    }
    // A folder a project would send with its work is one every thread of
    // it may then read on every node: a thread never adds or changes one
    // itself, even its own project's, but asks the member.
    if matches!(ctx.actor, Actor::Thread { .. }) && sends_new_folders(ctx, command)? {
        return Ok(true);
    }
    // A new project is always the member's to say yes to: a thread
    // proposes it, with what its Hive and workhorse would run on, and the
    // yes makes it, whatever his message said ("let's build an app" asks
    // for the work, not for a project unseen). One from a thread with a
    // side in a sealed compartment says besides that it is open work, so
    // its name is known to cross the wall (`by_thread` always asks:
    // `hard_floor_always_asked`).
    if matches!((&ctx.actor, command), (Actor::Thread { .. }, Command::ProjectCreate(_))) {
        return Ok(true);
    }
    // A role's model, harness, effort, fallbacks, limits and permissions
    // are the member's alone: a thread proposes them, and the change is
    // asked of him (always, `always_asked`), so his yes applies it as him.
    // A workspace role's
    // words (its text, its name) are every project's threads' instructions,
    // in every compartment: a thread never rewrites them itself, wherever it
    // is, but asks the member, as for any other setting of the workspace's.
    if let (Actor::Thread { .. }, Command::RoleUpdate(update)) = (&ctx.actor, command) {
        if super::setup::role_update_members_alone(update)
            || ctx.get::<Role>(update.role.as_str())?.is_some_and(|role| role.scope == Scope::Workspace)
        {
            return Ok(true);
        }
    }
    // A thread changes a playbook of its own project on its own (Section
    // 10), but never the workspace's, and never so it loosens a guard the
    // member's steps put on the work: a cap on how often a step runs taken
    // off or raised, or a side-by-side step (and its Keep) dropped. Those
    // are asked of the member, whose yes applies them.
    if matches!(ctx.actor, Actor::Thread { .. }) && playbook_asked(ctx, command)? {
        return Ok(true);
    }
    if let Actor::Thread { thread } = &ctx.actor {
        if let Some(row) = ctx.get::<Thread>(thread.as_str())? {
            // A standing approval the member told a thread to add or change
            // is asked of him, never made on his word ([`names_standing_rule`]).
            // Unasked for, or one for remote commands, it is refused as his
            // own to make (`rule::add`, `rule::edit`).
            if names_standing_rule(ctx, command)? && !names_remote_rule(ctx, command)? && super::direct::told(ctx, &row)?.is_some() {
                return Ok(true);
            }
            // What a thread kept in an Isolated VM or a cloud sandbox may
            // not say from there, though anyone may send it.
            if super::containment::asks_for_kept(ctx, &row, command)? {
                return Ok(true);
            }
        }
    }
    // A new version of a connection that serves other work is asked by
    // `connection.update` itself, once it is checked.
    Ok(false)
}

/// Whether a thread's command may put a thread on another machine while its
/// approvals ask everything first: tried by [`exec_by_thread`], and asked
/// where it would.
fn asks_to_move(ctx: &Ctx, command: &Command) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(false) };
    if !super::remote::moves_threads(command) {
        return Ok(false);
    }
    match ctx.get::<Thread>(thread.as_str())? {
        Some(row) => super::remote::asks_everything(ctx, &row),
        None => Ok(false),
    }
}

/// Whether a thread's command run on a machine (`job.start` with no
/// sandbox) is asked of the member each time, whatever its turn acts on:
/// its approvals ask everything first. No direct word and no standing
/// approval carries it.
fn asks_each_command(ctx: &Ctx, row: &Thread, command: &Command) -> R<bool> {
    Ok(matches!(command, Command::JobStart(JobStart { sandbox: None, .. })) && super::remote::asks_everything(ctx, row)?)
}

/// Whether a thread's `playbook.update` is the member's to say: one of a
/// workspace playbook, or one that loosens a guard its steps put on the
/// work ([`super::playbook::loosens_guards`]). Asked on a turn without
/// [`DirectAuth`] (`always_ask`), so a guard is never dropped in passing;
/// on his direct word (`15a35edd89`) it may apply as him.
pub(crate) fn playbook_asked(ctx: &Ctx, command: &Command) -> R<bool> {
    let Command::PlaybookUpdate(update) = command else {
        return Ok(false);
    };
    let Some(row) = ctx.get::<Playbook>(update.playbook.as_str())? else {
        return Ok(false);
    };
    Ok(row.scope == Scope::Workspace
        || update.steps.as_ref().is_some_and(|steps| super::playbook::loosens_guards(&row.steps, steps)))
}

/// Whether a `project.set_sent` names a folder its project does not send
/// now (one added, or one changed): what a thread never applies itself.
/// Folders no task may name (`/`, `~`, a keys folder) are refused here, as
/// nothing to ask about. Only dropping folders, or narrowing one from any
/// machine to one, is not a new one ([`widened_folders`]).
pub(crate) fn sends_new_folders(ctx: &Ctx, command: &Command) -> R<bool> {
    let Command::ProjectSetSent(a) = command else {
        return Ok(false);
    };
    let held = ctx.get::<Project>(a.project.as_str())?.map(|p| p.settings.sent.folders).unwrap_or_default();
    let wanted = super::project::sent_folders_given(&held, &a.sent.folders).or_else(invalid)?;
    let had = pill_proto::sent_folders_kept(&held);
    // A machine the caller may not bind a folder to is refused now, never
    // asked about: the member could not say yes to it, and the ask would
    // name a machine the thread may not see.
    super::project::sent_folder_machines_ok(ctx, &had, &wanted, super::project::asking_thread(ctx)?.as_ref())?;
    Ok(!widened_folders(&had, &wanted).is_empty())
}

/// The folders of `wanted` that `had` does not already send: a path new to
/// it, one moved to another machine, or one widened from a machine to any.
/// A folder `had` sends on any machine covers it on each one.
pub(crate) fn widened_folders<'a>(had: &[SentFolder], wanted: &'a [SentFolder]) -> Vec<&'a SentFolder> {
    wanted.iter().filter(|w| !had.contains(w) && !had.contains(&SentFolder::unbound(w.path.clone()))).collect()
}

/// What a caller other than a member or the hub is told when it names the
/// id of a new row, whatever the id ([`guard`], and `Ctx::new_id` behind
/// it): whether one is taken would tell a row kept from it (a sealed
/// compartment's, a held conversation's, a removed one's marker) from one
/// that is not there.
pub const CHOSEN_ID_REFUSED: &str = "only a member or the hub may choose an id for a new row: leave out `id`, and the record gives it one";

/// What a thread is told when it names the id of a connection or a Git
/// account it makes: [`CHOSEN_ID_REFUSED`], as for every new row.
pub const MADE_ID_REFUSED: &str = CHOSEN_ID_REFUSED;

/// The commands that make an integration under an `id` their caller may
/// name, among the ones a thread's chosen id is refused for
/// ([`names_chosen_id`]). The hub lets the made id of exactly these
/// through to the record (`pill_hub::tools::makes_integration`, pinned to
/// this list by its tests), where it meets [`CHOSEN_ID_REFUSED`].
pub const MADE_ID_COMMANDS: [&str; 2] = ["connection.make", "git_account.add"];

/// Whether a command names the id of a new row it makes: an id only a
/// member or the hub may choose ([`CHOSEN_ID_REFUSED`]). Every command is
/// named, none by a wildcard, so a new one is classified when it is added;
/// a test holds this to every command whose arguments carry a typed `id`.
pub(crate) fn names_chosen_id(command: &Command) -> bool {
    match command {
        // A new row's id, its caller's choice.
        Command::ProjectCreate(a) => a.id.is_some() || a.setup_thread.is_some(),
        Command::OutcomePropose(a) => a.id.is_some(),
        Command::OutcomeCreate(a) => a.id.is_some(),
        Command::ItemFile(a) => a.id.is_some(),
        Command::PlaybookCreate(a) => a.id.is_some(),
        Command::PlaybookCopy(a) => a.id.is_some(),
        Command::HoldSet(a) => a.id.is_some(),
        Command::ThingUpsert(a) => a.id.is_some(),
        Command::AskRaise(a) => a.id.is_some(),
        Command::NoticePost(a) => a.id.is_some(),
        Command::RuleAdd(a) => a.id.is_some(),
        Command::RoleCreate(a) => a.id.is_some(),
        Command::ThreadCreate(a) => a.id.is_some(),
        // The hub's own, chosen before it copies the conversation in.
        Command::ThreadFork(a) => a.id.is_some(),
        Command::WakeSet(a) => a.id.is_some(),
        Command::RoutinePropose(a) => a.id.is_some(),
        Command::RoutineCreate(a) => a.id.is_some(),
        Command::ConnectionMake(a) => a.id.is_some(),
        Command::GitAccountAdd(a) => a.id.is_some(),
        Command::PrLink(a) => a.id.is_some(),
        Command::ResourceAdd(a) => a.id.is_some(),
        Command::PlaceAdd(a) => a.id.is_some(),
        Command::JobStart(a) => a.id.is_some(),
        Command::PageCreate(a) => a.id.is_some(),
        Command::NoteAdd(a) => a.id.is_some(),
        Command::BoardCreateChannel(a) => a.id.is_some(),
        Command::BoardPost(a) => a.id.is_some(),
        Command::BoardReply(a) => a.id.is_some(),
        Command::BoardPostMany(a) => a.posts.iter().any(|post| post.id.is_some()),
        Command::BoardTaskCreate(a) => a.id.is_some(),
        Command::BoardSchedule(a) => a.id.is_some(),
        Command::BoardWatch(a) => a.id.is_some(),
        Command::ContactAdd(a) => a.id.is_some(),
        Command::CompartmentCreate(a) => a.id.is_some(),
        Command::DevicePair(a) => a.id.is_some(),
        Command::NodePair(a) => a.id.is_some(),
        Command::HubNodeJoined(a) => a.id.is_some(),
        Command::HubDeviceJoined(a) => a.id.is_some(),
        Command::HubHelperWanted(a) => a.id.is_some(),
        Command::SkillCreate(a) => a.id.is_some(),
        Command::McpServerAdd(a) => a.id.is_some(),
        Command::HubRecalled(a) => a.id.is_some(),
        Command::HubRunStarted(a) => a.id.is_some(),
        Command::AssistantContactPreapprove(a) => a.id.is_some(),
        Command::AssistantA2aSend(a) => a.id.is_some(),
        // Audited: its `id` names a live subscription to change; a new row's id still meets `Ctx::new_id`.
        Command::AssistantSubscriptionUpsert(_) => false,
        // Audited: its `id` names a live outward action to change (`may_touch`, else not there); a new one always takes `ctx.id()`.
        Command::OutwardRecord(_) => false,
        // A new page's id, its caller's choice; `page` names a live one.
        Command::SidebarPageUpsert(a) => a.id.is_some(),
        // No `id` of a new row at all: each names a live page.
        Command::SidebarPageUpdateMeta(_)
        | Command::SidebarPageArchive(_)
        | Command::SidebarPageUnarchive(_)
        | Command::SidebarPageDelete(_)
        | Command::SidebarPageAllowPaths(_)
        | Command::SidebarPageRevert(_)
        | Command::SidebarPageReadyAck(_)
        | Command::SidebarPageReportError(_)
        | Command::SidebarPageStoreSet(_)
        | Command::SidebarPageDatasetPut(_)
        | Command::SidebarPageSetBadge(_)
        | Command::SidebarPageCustomize(_)
        | Command::SidebarPageActionApprove(_)
        | Command::HubSidebarPageRefresh(_)
        | Command::HubSidebarPageCalled(_) => false,
        // Audited: a deliverable's new rows (deliverables, revisions,
        // notes) always take the id the record mints; `deliverable.register`
        // names an existing deliverable to fetch it, never to choose one.
        Command::DeliverableRegister(_)
        | Command::DeliverableCommitRevision(_)
        | Command::DeliverableResolveProposal(_)
        | Command::DeliverableNoteAdd(_)
        | Command::DeliverableNoteUpdate(_)
        | Command::DeliverableNoteSendBatch(_)
        | Command::DeliverableNoteDiscard(_)
        | Command::DeliverableArchive(_)
        | Command::DeliverablePromote(_)
        | Command::DeliverablePinRefs(_)
        | Command::DeliverableAnswerReview(_) => false,
        Command::DecisionRecord(_) | Command::DecisionRetract(_) => false,
        // Audited: a note's new row always takes the id the record mints.
        Command::AssistantNoteWrite(_) | Command::AssistantNoteResolve(_) => false,
        // Audited: a snippet's `id` names a live one to change
        // (`snippet::seen`, else not there); a new one takes the id the
        // record mints. A draft is kept under its member and composer.
        Command::SnippetSave(_) | Command::SnippetRemove(_) | Command::ComposerDraftPut(_) | Command::ComposerDraftClear(_) | Command::ComposerDraftTransfer(_) => false,
        // Audited: its `id` is the provider's model id, no row's.
        Command::AccountSetModel(_) => false,
        // Audited: its `id` is the channel's message id, no row's.
        Command::HubChannelReceived(_) => false,
        // No `id` of a new row at all.
        Command::ProjectRename(_)
        | Command::ProjectSetIcon(_)
        | Command::ProjectSetDescription(_)
        | Command::ProjectRank(_)
        | Command::ProjectSetPlaces(_)
        | Command::ProjectSetDiscussionTarget(_)
        | Command::ProjectSetRule(_)
        | Command::ProjectSetSent(_)
        | Command::ProjectSetFolderAccess(_)
        | Command::ProjectSetGates(_)
        | Command::ProjectSetStuckIfSilent(_)
        | Command::ProjectSetHiveHeartbeat(_)
        | Command::ProjectSetRepos(_)
        | Command::ProjectSetCompartment(_)
        | Command::ProjectSetMemory(_)
        | Command::ProjectSetMemoryFilters(_)
        | Command::ProjectPause(_)
        | Command::ProjectResume(_)
        | Command::ProjectStop(_)
        | Command::ProjectStart(_)
        | Command::ProjectArchive(_)
        | Command::ProjectSetTarget(_)
        | Command::ProjectSetVmNetwork(_)
        | Command::PictureUpload(_)
        | Command::AttachmentUpload(_)
        | Command::OutcomeRename(_)
        | Command::OutcomeRank(_)
        | Command::OutcomeReorder(_)
        | Command::OutcomeHandOver(_)
        | Command::OutcomeMove(_)
        | Command::OutcomePark(_)
        | Command::OutcomeResume(_)
        | Command::OutcomeState(_)
        | Command::OutcomeClose(_)
        | Command::ItemClaim(_)
        | Command::ItemRenew(_)
        | Command::ItemRelease(_)
        | Command::ItemHold(_)
        | Command::ItemWait(_)
        | Command::ItemStuck(_)
        | Command::ItemUpdate(_)
        | Command::ItemRank(_)
        | Command::ItemPark(_)
        | Command::ItemResume(_)
        | Command::ItemClose(_)
        | Command::ItemReopen(_)
        | Command::ItemDrop(_)
        | Command::ItemMove(_)
        | Command::PlaybookUpdate(_)
        | Command::PlaybookRemove(_)
        | Command::PlaybookFile(_)
        | Command::HoldRelease(_)
        | Command::WaitAdd(_)
        | Command::WaitRemove(_)
        | Command::ThingLink(_)
        | Command::ThingUnlink(_)
        | Command::ThingReport(_)
        | Command::AskAnswer(_)
        | Command::AskAnswerMany(_)
        | Command::AskTakeBack(_)
        | Command::AskUpdate(_)
        | Command::AskCombine(_)
        | Command::AskEdit(_)
        | Command::ProjectPropose(_)
        | Command::SettingsPropose(_)
        | Command::AskSplit(_)
        | Command::AskWithdraw(_)
        | Command::AskEscalate(_)
        | Command::NoticeDismiss(_)
        | Command::NoticeWithdraw(_)
        | Command::RuleEdit(_)
        | Command::RuleRemove(_)
        | Command::RuleMark(_)
        | Command::RuleUsed(_)
        | Command::RoleUpdate(_)
        | Command::RoleRemove(_)
        | Command::ModelAdd(_)
        | Command::ModelUpdate(_)
        | Command::ModelRemove(_)
        | Command::AccountAdd(_)
        | Command::AccountSignIn(_)
        | Command::AccountFinishSignIn(_)
        | Command::AccountTurnOff(_)
        | Command::AccountTurnOn(_)
        | Command::AccountSpendReset(_)
        | Command::AccountSpendWhenBest(_)
        | Command::AccountWarmUp(_)
        | Command::AccountRemove(_)
        | Command::AccountUpdate(_)
        | Command::AccountCancelSignIn(_)
        | Command::AccountDiscoverModels(_)
        | Command::AccountRemoveModel(_)
        | Command::ApiProviderAdd(_)
        | Command::ApiProviderUpdate(_)
        | Command::ApiProviderSetModel(_)
        | Command::ApiProviderRemoveModel(_)
        | Command::ApiProviderTest(_)
        | Command::ApiProviderRemove(_)
        | Command::PillRouterConnect(_)
        | Command::PillRouterUpdate(_)
        | Command::PillRouterSync(_)
        | Command::PillRouterSetModel(_)
        | Command::PillRouterDisconnect(_)
        | Command::HarnessAdd(_)
        | Command::HarnessSet(_)
        | Command::HarnessSetIcon(_)
        | Command::HarnessSetVersion(_)
        | Command::HarnessRemove(_)
        | Command::HarnessSetAuth(_)
        | Command::HarnessSetSources(_)
        | Command::HarnessSetModel(_)
        | Command::HarnessSetModels(_)
        | Command::ThreadSend(_)
        | Command::ThreadSendAttached(_)
        | Command::ThreadSteer(_)
        | Command::ThreadInterrupt(_)
        | Command::ThreadRespond(_)
        | Command::ThreadAskPeer(_)
        | Command::ThreadAnswerPeer(_)
        | Command::ThreadRename(_)
        | Command::ThreadLink(_)
        | Command::ThreadMove(_)
        | Command::ThreadHandoff(_)
        | Command::ThreadCompact(_)
        | Command::ThreadRotate(_)
        | Command::ThreadRestore(_)
        | Command::ThreadPinPlace(_)
        | Command::ThreadWaitHelpers(_)
        | Command::ThreadAllowPaths(_)
        | Command::ThreadPin(_)
        | Command::ThreadSetAutoSettle(_)
        | Command::ThreadSetPromptCacheTtl(_)
        | Command::ThreadReorder(_)
        | Command::ThreadSnooze(_)
        | Command::ThreadEdit(_)
        | Command::ThreadRewind(_)
        | Command::ThreadQueuedEdit(_)
        | Command::ThreadQueuedMove(_)
        | Command::ThreadQueuedCancel(_)
        | Command::ThreadQueuedClear(_)
        | Command::ThreadArchive(_)
        | Command::ThreadUnarchive(_)
        | Command::ThreadRemove(_)
        | Command::ThreadSeen(_)
        | Command::ThreadIntegrationChoose(_)
        | Command::ThreadRegister(_)
        | Command::ThreadSetTarget(_)
        | Command::ThreadSetVmNetwork(_)
        | Command::ThreadCuaStop(_)
        | Command::ThreadsSettleIdle(_)
        | Command::DiscussionCreate(_)
        | Command::WakeCancel(_)
        | Command::RoutineUpdate(_)
        | Command::RoutineTurnOn(_)
        | Command::RoutineTurnOff(_)
        | Command::RoutineTest(_)
        | Command::RoutineRunNow(_)
        | Command::RoutineResetPosition(_)
        | Command::RoutineRemove(_)
        | Command::ConnectionUpdate(_)
        | Command::ConnectionTest(_)
        | Command::ConnectionSignIn(_)
        | Command::ConnectionRemove(_)
        | Command::GitAccountUpdate(_)
        | Command::GitAccountRemove(_)
        | Command::PrUnlink(_)
        | Command::SourceAdd(_)
        | Command::SourceRemove(_)
        | Command::SourceRescan(_)
        | Command::ResourceUpdate(_)
        | Command::ResourceRemove(_)
        | Command::ResourceTake(_)
        | Command::ResourceGiveBack(_)
        | Command::PlaceUpdate(_)
        | Command::PlaceRemove(_)
        | Command::ProviderInstall(_)
        | Command::ProviderAdd(_)
        | Command::ProviderRemove(_)
        | Command::QueueRunNext(_)
        | Command::QueueMove(_)
        | Command::QueueCancel(_)
        | Command::JobStop(_)
        | Command::HubJobState(_)
        | Command::HubJobObserved(_)
        | Command::HubSandboxDestroying(_)
        | Command::HubCancelPeer(_)
        | Command::HubCardAction(_)
        | Command::HubPeerObserved(_)
        | Command::HubPeerReading(_)
        | Command::PageAddVersion(_)
        | Command::PageSignOff(_)
        | Command::NoteAddress(_)
        | Command::BoardChannelUpdate(_)
        | Command::BoardEdit(_)
        | Command::BoardDelete(_)
        | Command::BoardLabel(_)
        | Command::BoardReact(_)
        | Command::BoardTaskPlan(_)
        | Command::BoardTaskClaim(_)
        | Command::BoardTaskRenew(_)
        | Command::BoardTaskComplete(_)
        | Command::BoardTaskFail(_)
        | Command::BoardTaskBlock(_)
        | Command::BoardTaskRelease(_)
        | Command::BoardTaskUnblock(_)
        | Command::BoardTaskCancel(_)
        | Command::BoardTaskReopen(_)
        | Command::BoardTaskMove(_)
        | Command::BoardTaskAssign(_)
        | Command::BoardScheduleCancel(_)
        | Command::BoardUnwatch(_)
        | Command::BoardMarkRead(_)
        | Command::BoardChannelPref(_)
        | Command::BoardGrantSet(_)
        | Command::BoardSchemaRegister(_)
        | Command::WikiWrite(_)
        | Command::WikiFlagStale(_)
        | Command::WikiVerify(_)
        | Command::WikiPin(_)
        | Command::WikiArchive(_)
        | Command::WikiUnarchive(_)
        | Command::WikiReviewStart(_)
        | Command::WikiReviewScheduleSet(_)
        | Command::WikiCheckWatchPaths(_)
        | Command::WikiClearReview(_)
        | Command::WikiMove(_)
        | Command::WikiSplit(_)
        | Command::WikiAssetUpload(_)
        | Command::ChannelAdd(_)
        | Command::ChannelCheck(_)
        | Command::ChannelUpdate(_)
        | Command::ChannelRemove(_)
        | Command::ChannelStyleSet(_)
        | Command::ChannelSend(_)
        | Command::ChannelEdit(_)
        | Command::ChannelUnsend(_)
        | Command::ChannelPairStart(_)
        | Command::ChannelPairFinish(_)
        | Command::ChannelPairCancel(_)
        | Command::ChannelReact(_)
        | Command::ChannelInAppSend(_)
        | Command::ChannelInAppReact(_)
        | Command::ChannelLocationRequest(_)
        | Command::ChannelRuleSet(_)
        | Command::ContactUpdate(_)
        | Command::ContactRemove(_)
        | Command::ContactChannelStyleSet(_)
        | Command::ContactChannelVoiceSet(_)
        | Command::ContactChannelCardsSet(_)
        | Command::PluginInstall(_)
        | Command::PluginAttach(_)
        | Command::PluginUpdate(_)
        | Command::PluginRemove(_)
        | Command::CompartmentUpdate(_)
        | Command::CompartmentRemove(_)
        | Command::ReachSet(_)
        | Command::WorkspaceRename(_)
        | Command::WorkspaceNameAssistant(_)
        | Command::WorkspaceSetAssistantPicture(_)
        | Command::WorkspaceSetReadAloud(_)
        | Command::WorkspaceSetTimezone(_)
        | Command::WorkspaceSetRulesBudget(_)
        | Command::WorkspaceSetAsksFirst(_)
        | Command::WorkspaceSetDecisionModel(_)
        | Command::WorkspaceSetDraftsWindow(_)
        | Command::WorkspaceSetAutoSettle(_)
        | Command::WorkspaceSetIdleCompact(_)
        | Command::WorkspaceSetSessionRotation(_)
        | Command::WorkspaceMoveHub(_)
        | Command::WorkspaceSetHubNode(_)
        | Command::WorkspaceSetDefaultModel(_)
        | Command::WorkspaceSetAssistantModel(_)
        | Command::WorkspacePauseHub(_)
        | Command::WorkspaceResumeHub(_)
        | Command::WorkspaceTurnOffHub(_)
        | Command::WorkspaceSetConnection(_)
        | Command::WorkspaceSetReleaseChannel(_)
        | Command::WorkspaceSetAutoUpdate(_)
        | Command::WorkspaceSetFolderAccess(_)
        | Command::WorkspaceSetTarget(_)
        | Command::FleetUpdateStart(_)
        | Command::FleetUpdatePause(_)
        | Command::FleetUpdateResume(_)
        | Command::FleetUpdateCancel(_)
        | Command::FleetDesktopRestart(_)
        | Command::FleetDesktopUpdate(_)
        | Command::FleetDesktopCancelRestart(_)
        | Command::UsageSetSettings(_)
        | Command::MemberRename(_)
        | Command::MemberSeen(_)
        | Command::MemberWhatsNewSeen(_)
        | Command::MemberMarkInAppRead(_)
        | Command::MemberSetUiPrefs(_)
        | Command::MemberSetNotificationPrefs(_)
        | Command::ProjectSetNotifications(_)
        | Command::CardSetPublicLinks(_)
        | Command::DeviceSetPushMeta(_)
        | Command::HubDevicePush(_)
        | Command::NotificationsTest(_)
        | Command::DeviceRename(_)
        | Command::DeviceSetNode(_)
        | Command::DeviceRevoke(_)
        | Command::DevicePairLink(_)
        | Command::DeviceApprovePairing(_)
        | Command::DeviceDenyPairing(_)
        | Command::NodeRename(_)
        | Command::NodeRevoke(_)
        | Command::NodeSetSkills(_)
        | Command::NodeSetMcpServers(_)
        | Command::NodePause(_)
        | Command::NodeResume(_)
        | Command::NodeTurnOff(_)
        | Command::NodeEnableOnHub(_)
        | Command::NodeDisableOnHub(_)
        | Command::NodeVmConfigure(_)
        | Command::NodeVmStop(_)
        | Command::NodeCuaConfigure(_)
        | Command::NodeRemoteCommandsConfigure(_)
        | Command::NodeSetFolderAccess(_)
        | Command::NodeCuaRestart(_)
        | Command::NodeCuaReleaseLease(_)
        | Command::NodeCuaRefresh(_)
        | Command::NodeCuaPermissionOpen(_)
        | Command::NodeCuaPermissionRequest(_)
        | Command::NodeRetentionConfigure(_)
        | Command::NodeStorageRefresh(_)
        | Command::NodeGcRun(_)
        | Command::NodeSpotlightConfigure(_)
        | Command::NodeSpotlightRefresh(_)
        | Command::NodeJoinToken(_)
        | Command::TokenRevoke(_)
        | Command::SandboxProviderAdd(_)
        | Command::SandboxProviderUpdate(_)
        | Command::SandboxProviderReorder(_)
        | Command::SandboxProviderRemove(_)
        | Command::SandboxStop(_)
        | Command::SandboxWake(_)
        | Command::HubLocalNode(_)
        | Command::HubMoved(_)
        | Command::HubPairingRequested(_)
        | Command::HubReviewPairing(_)
        | Command::HubPairingEnded(_)
        | Command::HubDeviceSeen(_)
        | Command::HubNodeSeen(_)
        | Command::HubConnectionFound(_)
        | Command::HubNodeReported(_)
        | Command::HubNodeVmReported(_)
        | Command::HubNodeCuaReported(_)
        | Command::HubNodeStorageReported(_)
        | Command::HubNodeSpotlightReported(_)
        | Command::HubFleetProgress(_)
        | Command::HubUpdateChecked(_)
        | Command::HubDesktopUpdate(_)
        | Command::HubFleetAutoStart(_)
        | Command::HubSandboxCounted(_)
        | Command::HubSandboxDescribed(_)
        | Command::HubSandboxPaused(_)
        | Command::HubSandboxRoutingExpire(_)
        | Command::HubSandboxStatus(_)
        | Command::HubLeaseWait(_)
        | Command::HubTurnSandboxWait(_)
        | Command::HubSandboxAdmit(_)
        | Command::HubLegacyAsksFirst(_)
        | Command::HubLegacyJoinedAt(_)
        | Command::HubServersLetGo(_)
        | Command::HubThreadsRelined(_)
        | Command::HubAntigravityBroker(_)
        | Command::HubDemoted(_)
        | Command::HubTurnWanted(_)
        | Command::HubTurnBegun(_)
        | Command::HubTurnStarted(_)
        | Command::HubTurnTaken(_)
        | Command::HubTurnStranded(_)
        | Command::HubTurnEnd(_)
        | Command::HubTurnCut(_)
        | Command::HubProgress(_)
        | Command::HubThreadHoldsWork(_)
        | Command::HubSessionRotation(_)
        | Command::HubThreadCompacted(_)
        | Command::HubTurnAbandoned(_)
        | Command::HubNudged(_)
        | Command::HubRegistryNudged(_)
        | Command::HubStuck(_)
        | Command::HubDelegation(_)
        | Command::HubTurnEnded(_)
        | Command::HubAnswerUsed(_)
        | Command::HubQueuedSent(_)
        | Command::HubDirectedStep(_)
        | Command::HubSteerFolded(_)
        | Command::HubSteerQueuedChannels(_)
        | Command::HubAccountLearned(_)
        | Command::HubAccountRead(_)
        | Command::HubResetSpend(_)
        | Command::HubSignInResult(_)
        | Command::HubApiProviderTested(_)
        | Command::HubPillRouterSynced(_)
        | Command::HubModelsDiscovered(_)
        | Command::HubHarnessModelsDiscovered(_)
        | Command::HubThreadBound(_)
        | Command::HubSourceRead(_)
        | Command::HubModelState(_)
        | Command::HubRunEnded(_)
        | Command::HubRunMissed(_)
        | Command::HubRunHeld(_)
        | Command::HubRoutineTriggerEvent(_)
        | Command::HubRoutineGateFinished(_)
        | Command::HubRoutineScriptFinished(_)
        | Command::HubRoutineWatchStateChanged(_)
        | Command::AssistantContactApprove(_)
        | Command::AssistantContactSetTier(_)
        | Command::AssistantContactUpdate(_)
        | Command::AssistantContactBlock(_)
        | Command::AssistantContactAddOwnerLine(_)
        | Command::AssistantContactRemoveOwnerLine(_)
        | Command::AssistantContactUpdatePreapproval(_)
        | Command::AssistantContactRevokePreapproval(_)
        | Command::AssistantRequestReplyOnce(_)
        | Command::AssistantRequestDismissMatch(_)
        | Command::AssistantRequestReveal(_)
        | Command::AssistantPolicySetUnknown(_)
        | Command::AssistantLineUpdate(_)
        | Command::AssistantRoutineUpsert(_)
        | Command::AssistantRoutineToggle(_)
        | Command::AssistantA2aReply(_)
        | Command::AssistantSubscriptionRemove(_)
        | Command::AssistantAuditUndo(_)
        | Command::HubAssistantRevealed(_)
        | Command::HubLineCounted(_)
        | Command::HubAssistantAttached(_)
        | Command::HubAssistantFlush(_)
        | Command::HubGitAccountChecked(_)
        | Command::HubPrChecked(_)
        | Command::HubIntegrationAsk(_)
        | Command::HubReplySent(_)
        | Command::HubChannelDelivered(_)
        | Command::HubChannelSendFailed(_)
        | Command::HubPluginBuiltIn(_)
        | Command::HubHealthChecked(_)
        | Command::HubConnectionChecked(_)
        | Command::DictationSetTranscription(_)
        | Command::DictationSetCleanup(_)
        | Command::DictationVocabAdd(_)
        | Command::DictationVocabRemove(_)
        | Command::DictationVocabImportCsv(_)
        | Command::DictationLocalModelDownload(_)
        | Command::DictationLocalModelRemove(_)
        | Command::TtsSetConfig(_)
        | Command::TtsLocalModelDownload(_)
        | Command::TtsLocalModelRemove(_)
        | Command::ProjectSetCheckInLedger(_)
        | Command::SkillUpdate(_)
        | Command::SkillPutFiles(_)
        | Command::SkillSetAccess(_)
        | Command::SkillDelete(_)
        | Command::McpServerUpdate(_)
        | Command::McpServerSetAccess(_)
        | Command::McpServerRemove(_)
        | Command::McpServerTest(_)
        | Command::IntegrationConnect(_)
        | Command::IntegrationUpdate(_)
        | Command::IntegrationDisconnect(_)
        | Command::IntegrationProfileAdd(_)
        | Command::IntegrationProfileUpdate(_)
        | Command::IntegrationProfileRemove(_)
        | Command::IntegrationSetAccess(_)
        | Command::IntegrationRevokeOnce(_)
        | Command::HubAskSpendStatus(_)
        | Command::HubAskSecretLeaseStatus(_)
        | Command::HubAskUnlockKind(_)
        | Command::IntegrationResolveAccessRequest(_)
        | Command::IntegrationInstall(_)
        | Command::IntegrationProfileSecretSet(_)
        | Command::IntegrationProfileSecretClear(_)
        | Command::IntegrationPluginAdd(_)
        | Command::IntegrationPluginApprove(_)
        | Command::IntegrationPluginRemove(_)
        | Command::HubIntegrationRequestAccess(_)
        | Command::HubIntegrationProfileChecked(_)
        | Command::HubIntegrationGrantsExpire(_)
        | Command::HubIntegrationMigrateGit(_)
        | Command::HubIntegrationSyncCatalog(_)
        | Command::HubRetentionPurge(_)
        // NI-P4: the hub names its own session's id; the member's stop
        // names a live one.
        | Command::IntegrationSessionStop(_)
        | Command::IntegrationSuggestDismiss(_)
        | Command::HubIntegrationSessionUpsert(_)
        | Command::HubIntegrationSessionHeartbeat(_)
        | Command::HubIntegrationSessionStop(_)
        | Command::HubIntegrationVaultLock(_)
        | Command::HubIntegrationMigrateProxyDefault(_)
        | Command::ConsultCancel(_)
        | Command::ConsultPause(_)
        | Command::SecretSave(_)
        | Command::SecretDelete(_)
        | Command::SecretSetPolicy(_)
        | Command::SecretStore(_)
        | Command::SecretRestoreVersion(_)
        | Command::SecretSetOwner(_)
        | Command::HubVaultPolicyFirst(_)
        | Command::SecretIntakeLink(_)
        | Command::SecretTotpCode(_)
        | Command::SecretCardFill(_)
        // VS-1: a source's id is the hub's own (`hub_filled`), never a
        // caller's; the rest name rows already made.
        | Command::SecretLoginFill(_)
        | Command::VaultSourceProbe(_)
        | Command::VaultSourceAdd(_)
        | Command::VaultSourceUpdate(_)
        | Command::VaultSourceDelete(_)
        | Command::VaultSourceSync(_)
        | Command::VaultConflictResolve(_)
        | Command::VaultItemRetake(_)
        | Command::HubVaultSourceStatus(_)
        // VP-1: the password and what it unlocks are the hub's alone.
        | Command::VaultLockStatus(_)
        | Command::VaultPasswordEnable(_)
        | Command::VaultPasswordChange(_)
        | Command::VaultPasswordDisable(_)
        | Command::VaultPasswordSetOptions(_)
        | Command::VaultSettingsUnlock(_)
        | Command::VaultSettingsLock(_)
        | Command::VaultUnlockForAsk(_)
        | Command::VaultReplaceSecretForAsk(_)
        | Command::HubVaultLock(_)
        | Command::ItemSetScope(_)
        | Command::ItemBatch(_)
        | Command::ItemDecideOverlap(_)
        | Command::ProjectSetCheckInPolicy(_)
        | Command::HubSandboxJobFailed(_)
        | Command::HubCheckInScored(_)
        | Command::NodeDetachAgentManaged(_)
        | Command::AgentNodeAttach(_)
        | Command::AgentNodeDetach(_)
        // No row made: each acts on a machine or on what the hub keeps.
        | Command::HarnessSignIn(_)
        | Command::HarnessUpdate(_)
        | Command::SidebarPageAuthDisconnect(_) => false,
    }
}

/// What a thread's command meets before any of the command's own checks
/// (its fields, its caller's rights), so none of them can tell a row that
/// is not there from one kept from the thread:
/// - a row it names by its id (`named_row`) that is not there, or that a
///   project the thread does not see holds (`sees_thread`, both ways: a
///   sealed compartment's from outside it, an open project's from inside
///   one), is refused as that row not being there;
/// - a project it names other than its own that is not there, or that the
///   thread does not see (both ways across a sealed wall, as above), is
///   refused as no project, the same `NotFound(Project)` for both. Its own
///   project is its own,
///   unless it straddles a sealed wall ([`straddles`]): a straddler names
///   no project, its own included, and no row of one, each refused as not
///   being there;
/// - every other project it names in a list or a reach (a contact's
///   projects, the projects a reach names or leaves out: `targets_of`) is
///   refused the same way when it is not there or the thread may not see
///   it, by the same two-way rule as above, as it may read it
///   (`targets_seen`);
/// - a machine it names (itself, or where runs, a connection or a sign-in
///   would be on it) that the thread is not told of is refused as that
///   machine not being there (`machines_seen`);
/// - a compartment, thread or line a reach names is refused as that row
///   not being there when it is not there or kept from the thread
///   (`reach_rows_seen`).
/// - a thread a notice is posted to, other than its own, that is not
///   there, or that the thread does not see (`sees_thread`, both ways
///   across a sealed wall), is refused as no thread
///   (`notice_thread_seen`).
///
/// `thread.create` and `discussion.create` meet the project refusal in
/// their reducers instead (`run::create_thread`, `run::discussion_create`),
/// after checks that answer alike for both, and are not refused here.
///
/// A thread whose own row is gone (removed while a turn of it still sends)
/// is refused as itself not being there, whatever the command names: it
/// fails closed, and its answer says nothing of the rows it named.
///
/// No caller but a member or the hub names the id of a new row
/// ([`CHOSEN_ID_REFUSED`]): whether one is taken would tell a sealed, held
/// or removed row is there. A thread or a routine whose own row is gone is
/// refused as that first; then any id it chose, before any other row is
/// read; an outside caller's, before anything.
///
/// Last, a removal a thread makes itself is refused where what still uses
/// the row is not all the thread's to be told ([`removal_told`]).
pub(crate) fn guard(ctx: &Ctx, command: &Command) -> R<()> {
    rows_guarded(ctx, command)?;
    if let Actor::Thread { thread } = &ctx.actor {
        removal_told(ctx, &ctx.need(thread.as_str())?, command)?;
    }
    Ok(())
}

/// [`guard`], but for what holds up a removal: every row the command names is
/// one the caller sees.
fn rows_guarded(ctx: &Ctx, command: &Command) -> R<()> {
    let thread = match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => return Ok(()),
        Actor::Outside { .. } | Actor::Page { .. } => return chosen_id_refused(command),
        Actor::Routine { routine } => {
            if ctx.get::<Routine>(routine.as_str())?.is_none() {
                return no(Rejected::NotFound {
                    row: RowRef::new(RowKind::Routine, routine.as_str()),
                });
            }
            // Before what its run may send (`routine::may_act`), so no
            // answer of that tells one id from another either.
            return chosen_id_refused(command);
        }
        Actor::Thread { thread } => thread,
    };
    let Some(row) = ctx.get::<Thread>(thread.as_str())? else {
        return no(Rejected::NotFound {
            row: RowRef::new(RowKind::Thread, thread.as_str()),
        });
    };
    // A new row a thread makes takes the id the record mints. One the
    // thread chose would be told apart by whether it is taken, a sealed
    // compartment's row too, so it is refused before any row is read: the
    // same words whatever id it names, free, its own, another's, removed
    // or sealed. Before `project.create` goes on, and before
    // `by_thread` asks the member or mints a job's id.
    chosen_id_refused(command)?;
    // A machine it names is one the thread is told of, or is not there:
    // before any other row is read, so whether one of those is there (a
    // folder of past sessions on that machine) tells nothing of it either.
    machines_seen(ctx, &row, command)?;
    // A new project names no row: it is asked of the member
    // (`routes_through`).
    if matches!(command, Command::ProjectCreate(_)) {
        return Ok(());
    }
    // A thread that only reads makes, changes and fills no View, nor asks
    // for one to be: a View's page and its actions run for the member after
    // the thread is done. Held here, where every command of a thread's
    // comes in and an asked one is weighed again, whatever its tools were.
    if changes_views(command) && super::ask::reads_only(ctx, &row.id)? {
        return not_allowed(READER_VIEWS);
    }
    let own = row.project.as_ref();
    // A row named by its id (a role, a rule, a playbook, a routine, a
    // folder, a contact) that is not there, or that a project the thread
    // does not see holds (one across a sealed wall in either direction:
    // a sealed compartment's from outside it, an open project's from
    // inside one), is refused here as that row not being there, ahead of
    // any project the command also names
    // (`playbook.copy`'s `to_project`): the same answer for both, so
    // nothing tells the two apart. `by_thread` gives the same answer.
    if let Some(named) = named_row(ctx, command)? {
        if !named.found || !home_view_seen(ctx, &row, &named)? {
            return no(Rejected::NotFound { row: named.row });
        }
        // A routine (run now, tested, turned on or off, changed) is seen as
        // a wait's waiter is ([`Viewer::sees_routine`]): one held from the
        // thread (the owner's assistant's, one proposed in or turning in a
        // conversation held from it) or across a sealed wall reads as no
        // routine, ahead of the command's own who-may refusal.
        if named.row.kind == RowKind::Routine && !Viewer::thread(ctx, &row)?.sees_routine_id(ctx, &named.row.id)? {
            return no(Rejected::NotFound { row: named.row });
        }
        // A role (changed or removed) is seen as an item's holder is
        // ([`Viewer::role_seen`]): a workspace role from open work only,
        // so a sealed thread or a straddler never learns one is there, nor
        // is told it is the member's to change.
        if let Command::RoleUpdate(RoleUpdate { role, .. }) | Command::RoleRemove(OnRole { role }) = command {
            Viewer::thread(ctx, &row)?.role_seen(ctx, role)?;
        }
        // A playbook (changed, copied or removed) is seen as one an outcome
        // starts from is ([`Viewer::playbook_seen`]): a legacy workspace
        // playbook from open work only, so a sealed thread or a straddler
        // never learns one is there, nor asks the member about it.
        if let Command::PlaybookUpdate(PlaybookUpdate { playbook, .. })
        | Command::PlaybookRemove(OnPlaybook { playbook })
        | Command::PlaybookCopy(PlaybookCopy { playbook, .. }) = command
        {
            Viewer::thread(ctx, &row)?.playbook_seen(ctx, playbook)?;
        }
        let mine = super::reach::reaching(ctx, &row)?;
        // A straddler sees no project's work, its own included: every row
        // of a project is kept from it.
        let quarantined = straddles(&mine);
        for project in &named.projects {
            if own == Some(project) && !quarantined {
                continue;
            }
            let work = super::reach::of_work(ctx, Some(project))?;
            if quarantined || !sees_thread(&mine, &work) {
                return no(Rejected::NotFound { row: named.row });
            }
        }
    }
    // An ask named by its id (answered, changed, combined, taken back,
    // passed on or withdrawn) that the thread does not see is refused as
    // no ask at all, word for word as one that is not there, before any
    // check of the ask's own (its state, who may act on it): one across a
    // sealed wall either way, or raised, merged or on an item in a
    // conversation the assistant holds from the thread (`Viewer::ask_seen`,
    // as a filing that closes on an ask reads it). Every ask a command
    // names.
    let asks = asks_named(command);
    if !asks.is_empty() {
        let viewer = Viewer::thread(ctx, &row)?;
        for ask in asks {
            viewer.ask_seen(ctx, ask)?;
        }
    }
    notice_thread_seen(ctx, &row, command)?;
    // A notice dismissed or withdrawn by its id, or superseded by a new
    // one, that is of work the thread does not see, either way across a
    // sealed wall, is refused as no notice at all, as an ask is: before
    // any check of its own (who may withdraw it, whether it is past), and
    // before the new notice is posted. A post naming more than it may is
    // refused first, on its length alone, so no list past the cap is read
    // notice by notice on the record's one writer.
    if let Command::NoticePost(a) = command {
        if a.supersedes.len() > NOTICE_SUPERSEDES_MOST {
            return invalid(format!("a notice supersedes at most {NOTICE_SUPERSEDES_MOST} notices"));
        }
    }
    for notice in notices_named(command) {
        if notice_sealed_from(ctx, &row, notice)? {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Notice, notice.as_str()) });
        }
    }
    targets_seen(ctx, &row, command)?;
    reach_rows_seen(ctx, &row, command)?;
    git_accounts_seen(ctx, &row, command)?;
    integration_rows_seen(ctx, &row, command)?;
    // Each place a project's places for threads or for jobs name: one not
    // there and one across a sealed wall (either way) read alike, before
    // the project is looked at, asked about, or told it does not reach it.
    project_places_seen(ctx, &row, command)?;
    // A resource a `resource.*` command names by its id, and the thread or
    // job it is taken or given back for: one not there and one the thread
    // does not see read alike, as that row not being there, before the
    // command's own checks (its name, its room, its stock, who holds it).
    resource_rows_seen(ctx, &row, command)?;
    // A place a thread removes itself: one it is not told of reads as one
    // that is not there.
    removal_seen(ctx, &row, command)?;
    // Every outcome, parent, thread handed to, playbook and step role an
    // `outcome.*` command, `playbook.file`, `playbook.create` or
    // `playbook.update` names must be one the thread may see: one across a
    // sealed compartment (or a straddler's own project's) reads as one not
    // there, ahead of the command's own checks.
    outcome_and_playbook_seen(ctx, &row, command)?;
    // Every row a rule a thread adds, changes or removes names (the rule
    // itself, the asks it answers, where the member said its words, its
    // role and the rules it replaces) must be one the thread may see: one
    // that is not there and one across a sealed compartment (either way, a
    // workspace rule from sealed work too) or held from it read alike, as
    // that row not being there. Checked after `named_row`, and ahead of
    // the project it is scoped to, of asking the member, and of the rule's
    // own checks, so an ask is never withdrawn, a member's words never
    // matched, and a rule never changed or asked about, across a wall.
    rule_rows_seen(ctx, &row, command)?;
    // Every item a command names by its id, and every row an item is filed
    // or moved under (its project, outcome, owing thread, claiming thread,
    // holder's role, place and the ask it closes on), must be one the
    // thread may see: one that is not there and one across a sealed
    // compartment, or owed by a conversation the assistant holds from it,
    // are refused alike, as that row not being there. So is every row a
    // routine names (its connection, places, outcome, threads, roles and
    // task). Checked ahead of a routine's precheck and proposal, and ahead
    // of the project the command names, so moving a sealed item into the
    // thread's own project is refused too.
    items_and_placement_seen(ctx, &row, command)?;
    // The thread a new page is in, and the page or note a version, a
    // sign-off or a note is written on, must be one the thread may see:
    // one that is not there and one kept from it read alike, ahead of the
    // project the command names and of the page's own checks.
    page_rows_seen(ctx, &row, command)?;
    // A thread's new thread or discussion is checked against its project
    // where a missing one is refused (`run::create_thread`,
    // `run::discussion_create`), after the checks that come first, so a
    // sealed project and a missing one read alike there; filtering them
    // out here keeps a sealed project from answering ahead of those checks.
    // An outward action is checked first of all against its project in its
    // own reducer (`outward::record`): a project's thread naming any other
    // project is refused in the same words before it is looked up, sealed,
    // open or not there, and a thread outside projects is refused a sealed
    // one and a missing one alike. So is a sidebar page's
    // (`sidebar_page::scope_for`). A deliverable's project is checked the
    // same way in `deliverable::register`, and a
    // decision's and a snippet's in their own reducers
    // (`decision::record`, `snippet::save`).
    let mut own_named = false;
    if let Some(project) = project_of(command).filter(|_| !matches!(command, Command::ThreadCreate(_) | Command::DiscussionCreate(_) | Command::OutwardRecord(_) | Command::SidebarPageUpsert(_) | Command::SidebarPageUpdateMeta(_) | Command::DeliverableRegister(_) | Command::DecisionRecord(_) | Command::SnippetSave(_))) {
        let mine = super::reach::reaching(ctx, &row)?;
        if own == Some(&project) && !straddles(&mine) {
            // Its own project is its own, unless it straddles: then it is
            // refused as any other project it may not see.
            own_named = true;
        } else if !project_seen(ctx, &mine, &project)? {
            // Every other command is refused here, before its own checks
            // (a routine's precheck too), for a project that is not there
            // exactly as for one across a sealed compartment: letting a
            // missing one through to the command would make its next
            // answer (an invalid field or schedule, a Hive-only refusal)
            // tell the two apart.
            return no(Rejected::NotFound {
                row: RowRef::new(RowKind::Project, project.to_string()),
            });
        }
    }
    // A routine a thread makes, changes, turns on or tests is checked as the
    // member's yes would check it, before anything is asked or applied: what
    // would be refused (a program ill-formed, or placed where its work may
    // not run, or may no longer) is refused now, never asked, and in the
    // thread's words, not in those the member is refused with.
    if matches!(command, Command::RoutineCreate(_) | Command::RoutineUpdate(_) | Command::RoutineTurnOn(_) | Command::RoutineTest(_)) {
        super::routine::precheck(ctx, command)?;
    }
    // A connection the thread is not told of ([`reach_seen`]: one kept for
    // a sealed compartment it is outside, or, from a thread with a side in
    // a sealed compartment, a straddler included, any it does not cover)
    // is refused as nothing, exactly as one not there. One it is told of
    // but that serves other work is not the thread's to test; a new
    // version of it is asked of the member (`connection.update` asks),
    // from a thread of another open project as from one outside every
    // project. A helper outside projects working for a project's thread is
    // that project's work here, as its reach is.
    if let Some(connection) = connection_of(command) {
        if let Some(found) = ctx.get::<Connection>(connection.as_str())? {
            let mine = super::reach::reaching(ctx, &row)?;
            if !reach_seen(ctx, &mine, &found.reach)? {
                return no(Rejected::NotFound {
                    row: RowRef::new(RowKind::Connection, connection.as_str()),
                });
            }
            if !mine.covers(&found.reach) && !matches!(command, Command::ConnectionUpdate(_)) {
                return ctx::not_allowed("the connection serves other work than this thread's: its member's to change");
            }
        }
    }
    // Its own project's settings are its own to change.
    if own_named {
        return Ok(());
    }
    // Another project's setting is proposed, never applied: the member is
    // asked (`routes_through`, `by_thread`). One the thread may not see,
    // across a sealed compartment either way (a sealed thread sees no open
    // project, an open one no sealed project, nor one sealed compartment
    // another), is refused as nothing, exactly as one not there and as
    // `by_thread` refuses it: named through a row of its own (a role, a
    // rule, a playbook), that row is what is not there.
    if let Some((_, project)) = elsewhere(ctx, command)? {
        let seen = ctx.get::<Project>(project.as_str())?.is_some()
            && sees_thread(&super::reach::reaching(ctx, &row)?, &super::reach::of_work(ctx, Some(&project))?);
        if !seen {
            let missing = match (project_of(command), named_row(ctx, command)?) {
                (None, Some(named)) => named.row,
                _ => RowRef::new(RowKind::Project, project.to_string()),
            };
            return no(Rejected::NotFound { row: missing });
        }
    }
    Ok(())
}

/// Whether one of `routine`'s programs (its watcher, gate or script) is
/// pinned to `node`.
fn runs_a_program_on(routine: &Routine, node: &NodeId) -> bool {
    let watch = match &routine.when {
        RoutineWhen::Watch(watch) => Some(&watch.runs_on),
        _ => None,
    };
    let script = match &routine.does {
        RoutineDoes::Script { runs_on, .. } => Some(runs_on),
        _ => None,
    };
    let gate = routine.gate.as_ref().map(|gate| &gate.runs_on);
    [watch, script, gate].into_iter().flatten().any(|on| matches!(on, RoutineRunsOn::Node { node: pinned } if pinned == node))
}

/// Why a thread that only reads is refused every change to a View.
const READER_VIEWS: &str = "this thread only reads: it makes and changes no View";

/// Whether a command a thread may send changes a View, what it keeps or
/// what it may reach (`sidebar_page.*`). By name, so one added later is
/// held too.
fn changes_views(command: &Command) -> bool {
    command.name().starts_with("sidebar_page.")
}

/// [`CHOSEN_ID_REFUSED`], for a command that names a new row's id.
fn chosen_id_refused(command: &Command) -> R<()> {
    if names_chosen_id(command) {
        return invalid(CHOSEN_ID_REFUSED);
    }
    Ok(())
}

/// Whether a project other than the calling thread's own is one it may
/// name: there, and on the thread's own side of every sealed wall
/// (`sees_thread`, both ways): a thread outside a sealed compartment names
/// none of its projects, and a thread wholly inside one names only that
/// compartment's projects, never an open one, so sealed work neither
/// writes into open work nor learns which open projects are there. A
/// straddler names none, its own included ([`straddles`]).
fn project_seen(ctx: &Ctx, mine: &Reaching, project: &ProjectId) -> R<bool> {
    if ctx.get::<Project>(project.as_str())?.is_none() || straddles(mine) {
        return Ok(false);
    }
    let work = super::reach::of_work(ctx, Some(project))?;
    Ok(sees_thread(mine, &work))
}

/// Whether a thread straddles a sealed wall: a side in a sealed
/// compartment and another outside it (an open project's, or another
/// sealed compartment's), so that it does not see its own work
/// (`sees_thread`). It bridges nothing, so it sees no project's work, not
/// even its own project's, as the hub's sight (`sight_from`) and
/// [`Viewer::sees_project`] have it: no shortcut for its own project
/// applies to it. Every other thread sees its own project's work, so this
/// changes nothing for it.
pub(crate) fn straddles(mine: &Reaching) -> bool {
    !sees_thread(mine, mine)
}

// The guard's half of [`Viewer`]: the core sight (who it is, the projects,
// threads and items it sees) is `reduce::sight`'s, shared with `item.file`'s
// merge, `thing.*` and the hub's reactions to a thing's report.
impl Viewer {
    /// Whether the viewer sees an ask: its project (`sees_project`); the
    /// thread that raised it and each merged draft's thread (`sees_other`,
    /// so one raised in a conversation the assistant holds from the viewer
    /// is held too); the item it is on, each merged draft's item and each
    /// item a draft of it closes once sent (`Draft.then`, `sees_item`); and
    /// nothing a setting it changes or a sign-in part names across a
    /// sealed wall (`ask_sealed_for`); a sign-in's account or connection
    /// that is gone (removed, or never was) fails closed, the ask seen by
    /// nobody but the member, its own thread included. One in no project
    /// raised by, or on an item of, a thread or an item that is gone is
    /// seen by nobody but the member (it fails closed), never read as the
    /// workspace's. One placed by nothing (`ask_sealed_for`: in no project,
    /// on no thread or item, naming no project or thread) is the
    /// workspace's, seen from open work only, as an item is, unless a
    /// resource it names is kept for a sealed compartment: then by work
    /// that resource covers alone, as `routine::ask_in_reach` sets routines
    /// off.
    ///
    /// A thread an ask of a project names keeps the ask from whom it did
    /// once it is removed: it is read as it was kept (`registry::any_thread`),
    /// its wall and whose conversation it was with it, whether it went in
    /// this change or long before. So is the thread that owed an item the ask
    /// names, where it was removed since the ask was raised
    /// ([`owner_since_removed`]): the item alone is its project's from then
    /// on (`sees_item`), and an ask raised about it after is too.
    pub(crate) fn sees_ask(&self, ctx: &Ctx, ask: &Ask) -> R<bool> {
        if let Some(project) = &ask.project {
            if !self.sees_project(ctx, project)? {
                return Ok(false);
            }
        }
        let threads = ask.thread.iter().chain(ask.merged.iter().filter_map(|m| m.thread.as_ref()));
        for thread in threads {
            let other = match ctx.get::<Thread>(thread.as_str())? {
                None if ask.project.is_none() => return Ok(false),
                None => super::registry::any_thread(ctx.conn, thread.as_str())?,
                there => there,
            };
            if let Some(other) = other {
                if !self.sees_other(ctx, &other)? {
                    return Ok(false);
                }
            }
        }
        for item in ask_items(ask) {
            match ctx.get::<Item>(item.as_str())? {
                Some(item) => {
                    if !self.sees_item(ctx, &item)? {
                        return Ok(false);
                    }
                    if let Some(owner) = owner_since_removed(ctx, ask, &item)? {
                        if !self.sees_other(ctx, &owner)? {
                            return Ok(false);
                        }
                    }
                }
                None if ask.project.is_none() => return Ok(false),
                None => {}
            }
        }
        let (me, own) = match &self.asker {
            Some(asker) => (Some(&asker.id), asker.project.as_ref()),
            None => (None, self.mine.own.project.as_ref()),
        };
        Ok(!ask_sealed_for(ctx, &self.mine, me, own, ask)?)
    }

    /// An ask named by its id (the one a filing closes on, the one whose
    /// answer proves an item closed): refused as no ask when it is not
    /// there or not seen, the same either way.
    pub(crate) fn ask_seen(&self, ctx: &Ctx, id: &AskId) -> R<()> {
        let seen = match ctx.get::<Ask>(id.as_str())? {
            Some(ask) => self.sees_ask(ctx, &ask)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Ask, id.as_str()) });
        }
        Ok(())
    }

    /// Whether the viewer sees a routine: by its project, else as the
    /// workspace's own (open work only); an assistant's routine (the
    /// owner's or a contact's) only from the owner's own; not one whose
    /// last run went to, or that was proposed in, a thread the viewer does
    /// not see; and not one that turns in a named thread the viewer does
    /// not see, or one that is gone (it fails closed). Each thread is
    /// checked with `sees_other`, held and sealed alike: across a sealed
    /// wall, or a conversation the assistant holds from the viewer. That
    /// is as strict as the hub's `Sight::sees_routine` or stricter (the
    /// hub hides a `last_thread`/`proposed_in` only when it is held), so a
    /// routine the hub shows may still read as missing here, never the
    /// other way round.
    pub(crate) fn sees_routine(&self, ctx: &Ctx, routine: &Routine) -> R<bool> {
        let scoped = match &routine.scope {
            Scope::Project { project } => self.sees_project(ctx, project)?,
            Scope::Workspace => sees_thread(&self.mine, &super::reach::of_work(ctx, None)?),
        };
        if !scoped {
            return Ok(false);
        }
        if routine.assistant.is_some() {
            let owners = match &self.asker {
                Some(asker) => super::assistant::Owners::of(ctx.conn)?.whose(asker)?.owners(),
                None => self.owners,
            };
            if !owners {
                return Ok(false);
            }
        }
        for thread in [&routine.last_thread, &routine.proposed_in].into_iter().flatten() {
            let held = match ctx.get::<Thread>(thread.as_str())? {
                Some(other) => !self.sees_other(ctx, &other)?,
                // Removed: held as it was, whose it was told through its
                // removed row (as the hub's `held` keeps it).
                None => match super::registry::any_thread(ctx.conn, thread.as_str())? {
                    None => false,
                    Some(gone) if self.is(&gone.id) => false,
                    Some(gone) => match &self.asker {
                        Some(asker) => super::assistant::holds_removed_from(ctx.conn, &asker.id, &gone)?,
                        None => match super::assistant::Owners::through_removed(ctx.conn)?.whose(&gone)? {
                            super::assistant::Whose::Work => false,
                            whose => !(self.owners && whose.owners()),
                        },
                    },
                },
            };
            if held {
                return Ok(false);
            }
        }
        // The one thread it always turns in (a script's, where its errors
        // go): one held or sealed from the viewer hides the routine, and
        // one that is gone does too, as the hub's sight has it. It is set
        // before any run, so `last_thread` alone would miss it.
        if let Some(thread) = routine.does.named_thread() {
            let seen = match ctx.get::<Thread>(thread.as_str())? {
                Some(other) => self.sees_other(ctx, &other)?,
                None => false,
            };
            if !seen {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether a routine named by its id is there and seen.
    fn sees_routine_id(&self, ctx: &Ctx, id: &str) -> R<bool> {
        match ctx.get::<Routine>(id)? {
            Some(routine) => self.sees_routine(ctx, &routine),
            None => Ok(false),
        }
    }

    /// A routine named by its id (one a wait is put on or taken off):
    /// refused as no routine when it is not there or not seen, the same
    /// either way.
    fn routine_seen(&self, ctx: &Ctx, id: &RoutineId) -> R<()> {
        if !self.sees_routine_id(ctx, id.as_str())? {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Routine, id.as_str()) });
        }
        Ok(())
    }

    /// Whether the viewer sees an outcome: by its project.
    pub(crate) fn sees_outcome(&self, ctx: &Ctx, outcome: &Outcome) -> R<bool> {
        self.sees_project(ctx, &outcome.project)
    }

    /// An outcome an item is filed or moved under, or a thread a routine's
    /// run starts is linked to (`routine::may_act`, `run::create_thread`).
    pub(crate) fn outcome_seen(&self, ctx: &Ctx, id: &OutcomeId) -> R<()> {
        let seen = match ctx.get::<Outcome>(id.as_str())? {
            Some(outcome) => self.sees_outcome(ctx, &outcome)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Outcome, id.as_str()) });
        }
        Ok(())
    }

    /// Whether the viewer sees a playbook named by its id: a project's by
    /// its project (`sees_project`), a legacy workspace playbook from open
    /// work only (`sees_unowned`), and one not there as unseen (fails
    /// closed). Matches the hub's sight (`Seer::about_seen`).
    pub(crate) fn sees_playbook(&self, ctx: &Ctx, id: &PlaybookId) -> R<bool> {
        Ok(match ctx.get::<Playbook>(id.as_str())? {
            Some(Playbook { scope: Scope::Project { project }, .. }) => self.sees_project(ctx, &project)?,
            Some(Playbook { scope: Scope::Workspace, .. }) => self.sees_unowned(ctx)?,
            None => false,
        })
    }

    /// A playbook named by its id (started from, changed, copied or
    /// removed): a project's across a sealed wall (or a straddler's own
    /// project's) and the workspace's from work with a side in a sealed
    /// compartment are refused alike with one not there, as no playbook.
    fn playbook_seen(&self, ctx: &Ctx, id: &PlaybookId) -> R<()> {
        if !self.sees_playbook(ctx, id)? {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Playbook, id.as_str()) });
        }
        Ok(())
    }

    /// A project an item is filed or moved into, or a routine's run starts
    /// a thread in (`routine::may_act`, `run::create_thread`).
    pub(crate) fn project_seen(&self, ctx: &Ctx, id: &ProjectId) -> R<()> {
        let seen = ctx.get::<Project>(id.as_str())?.is_some() && self.sees_project(ctx, id)?;
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, id.as_str()) });
        }
        Ok(())
    }

    /// Whether a thread named by its id is there and seen.
    pub(crate) fn sees_thread_id(&self, ctx: &Ctx, id: &ThreadId) -> R<bool> {
        match ctx.get::<Thread>(id.as_str())? {
            Some(target) => self.sees_other(ctx, &target),
            None => Ok(false),
        }
    }

    /// The thread an item is filed to be owed by, or a thread a routine's
    /// run starts one under (`routine::may_act`, `run::create_thread`).
    pub(crate) fn thread_seen(&self, ctx: &Ctx, id: &ThreadId) -> R<()> {
        if !self.sees_thread_id(ctx, id)? {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, id.as_str()) });
        }
        Ok(())
    }

    /// Whether the viewer sees a pull request's tie: by its project, the
    /// thread and the item it is tied to, and the Git account it is read
    /// with (one kept for a sealed compartment the viewer is outside hides
    /// it). One tied to a thread or an item that is gone, in no project, is
    /// seen by nobody but the member (it fails closed), and so is one whose
    /// Git account is gone (removed once its pull requests closed): what it
    /// was kept for cannot be told; one in no project tied to nothing is
    /// the workspace's, seen from open work only, as an item is. One in no
    /// project is seen only from the wall it is pinned to
    /// ([`Viewer::sees_wall_pin`]), wherever its item or thread has moved
    /// since. One from before walls were pinned (no project, no pin) whose
    /// thread or item is itself in a project now was carried there by a
    /// move (`pr.link` copies the project of either into the tie), from a
    /// wall that cannot be told: it is the member's alone (fails closed).
    /// So is one whose item, in no project, is owed by a thread that is in
    /// a project now or is gone (`git::owner_carried`): `item.file` gives
    /// an owed item its owner's project, so that owner was moved after the
    /// item was filed, and the tie with it, from a wall that cannot be told.
    /// One whose item, its owner and thread are still in no project is read
    /// as before.
    pub(crate) fn sees_pr_link(&self, ctx: &Ctx, link: &PrLink) -> R<bool> {
        if let Some(pin) = &link.wall {
            if !self.sees_wall_pin(ctx, pin)? {
                return Ok(false);
            }
        }
        if let Some(project) = &link.project {
            if !self.sees_project(ctx, project)? {
                return Ok(false);
            }
        }
        let unpinned = link.project.is_none() && link.wall.is_none();
        if let Some(thread) = &link.thread {
            match ctx.get::<Thread>(thread.as_str())? {
                Some(other) => {
                    if unpinned && other.project.is_some() {
                        return Ok(false);
                    }
                    if !self.sees_other(ctx, &other)? {
                        return Ok(false);
                    }
                }
                None if link.project.is_none() => return Ok(false),
                None => {}
            }
        }
        if let Some(item) = &link.item {
            match ctx.get::<Item>(item.as_str())? {
                Some(item) => {
                    if unpinned && (item.project.is_some() || super::git::owner_carried(ctx, &item)?) {
                        return Ok(false);
                    }
                    if !self.sees_item(ctx, &item)? {
                        return Ok(false);
                    }
                }
                None if link.project.is_none() => return Ok(false),
                None => {}
            }
        }
        if link.project.is_none()
            && link.thread.is_none()
            && link.item.is_none()
            && !sees_thread(&self.mine, &super::reach::of_work(ctx, None)?)
        {
            return Ok(false);
        }
        let Some(account) = ctx.get::<GitAccount>(link.git_account.as_str())? else {
            return Ok(false);
        };
        reach_seen(ctx, &self.mine, &account.reach)
    }

    /// Whether the viewer is on the wall a project-less tie is pinned to
    /// (`PrLink.wall`, as `git::pinned_wall` reads it now). A pin to a
    /// compartment that is gone is seen by nobody but the member (it fails
    /// closed). A tie made across a wall is seen from no wall: only, as
    /// before, by the straddler it was tied on, which sees nothing else (a
    /// straddler is on no wall, so it sees no tie pinned to one).
    pub(crate) fn sees_wall_pin(&self, ctx: &Ctx, pin: &WallPin) -> R<bool> {
        let mine = wall_of(&self.mine);
        Ok(super::git::pinned_wall(ctx, pin)?.is_some_and(|wall| wall == mine))
    }

    /// A pull request's tie named by its id (one untied): refused as no
    /// tie when it is not there or not seen, the same either way.
    fn pr_link_seen(&self, ctx: &Ctx, id: &PrLinkId) -> R<()> {
        let seen = match ctx.get::<PrLink>(id.as_str())? {
            Some(link) => self.sees_pr_link(ctx, &link)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::PrLink, id.as_str()) });
        }
        Ok(())
    }

    /// The role an item is held for ([`Viewer::role_seen`]): a project's
    /// role across a sealed wall is refused as no role, so its name is
    /// never said back.
    fn holder_seen(&self, ctx: &Ctx, holder: &Holder) -> R<()> {
        let Holder::Agent { role: Some(role) } = holder else {
            return Ok(());
        };
        self.role_seen(ctx, role)
    }

    /// A role named by its id (an item's holder, the room a wait is for,
    /// the role a routine's turn runs as or a failed script wakes, a role
    /// changed or removed, a new thread's, one a message tags): one not
    /// there and a project's role across a sealed wall are refused alike,
    /// as no role. A workspace's role is the workspace's, seen from open
    /// work only ([`Viewer::sees_unowned`]), as the hub's sight has it: a
    /// sealed thread or a straddler is told of none.
    pub(crate) fn role_seen(&self, ctx: &Ctx, role: &RoleId) -> R<()> {
        let seen = match ctx.get::<Role>(role.as_str())? {
            Some(found) => self.sees_role(ctx, &found)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Role, role.as_str()) });
        }
        Ok(())
    }

    /// Whether the viewer sees a role: a project's across no sealed wall
    /// ([`Viewer::sees_project`], so a straddler sees not even its own
    /// project's), a workspace's from open work only
    /// ([`Viewer::sees_unowned`]). What [`Viewer::role_seen`] and every
    /// lookup of a role by name (`board::role_named`, `run::role_named`)
    /// read, so a role is found by its name exactly where it is by its id.
    pub(crate) fn sees_role(&self, ctx: &Ctx, role: &Role) -> R<bool> {
        match &role.scope {
            Scope::Project { project } => self.sees_project(ctx, project),
            Scope::Workspace => self.sees_unowned(ctx),
        }
    }

    /// Whether the viewer sees a contact: one kept for projects where it sees
    /// every one of them, any other (a personal one) from open work only, as
    /// the hub tells a contact's row (`reads.rs`, `C::Contacts`).
    pub(crate) fn sees_contact(&self, ctx: &Ctx, contact: &Contact) -> R<bool> {
        if contact.projects.is_empty() {
            return self.sees_unowned(ctx);
        }
        for project in &contact.projects {
            if !self.sees_project(ctx, project)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// A place named by its id (where a routine's threads or programs run,
    /// or a place `project.set_places` lists for threads or for jobs):
    /// [`Viewer::target_seen`], refused as no place.
    pub(crate) fn place_seen(&self, ctx: &Ctx, place: &PlaceId) -> R<()> {
        self.target_seen(ctx, &ReachTarget::Place { place: place.clone() })
    }

    /// A connection named by its id (the one a routine reads through):
    /// [`Viewer::target_seen`], refused as no connection, so neither its
    /// name nor what it reads is said back. Not `routine::connection_seen`,
    /// which a thread's own `connection.*` command goes through: that one
    /// answers a missing connection the same way, then also refuses one
    /// that serves other work than the thread's.
    fn connection_seen(&self, ctx: &Ctx, connection: &ConnectionId) -> R<()> {
        self.target_seen(ctx, &ReachTarget::Connection { connection: connection.clone() })
    }

    /// Where a routine's program (watcher, gate or script) runs, when it
    /// names a place ([`Viewer::place_seen`]) or a machine
    /// ([`Viewer::machine_to_run_on_seen`]). A machine the routine's programs
    /// run on already (`was`, the routine a change is to) is no new word of
    /// the thread's, though it sends it again: the member may have pinned it
    /// there. Whether what it names serves the routine's own work is
    /// `routine::runs_on_serves`'s to say.
    fn routine_runs_on_seen(&self, ctx: &Ctx, runs_on: &RoutineRunsOn, was: Option<&Routine>) -> R<()> {
        match runs_on {
            RoutineRunsOn::Place { place } => self.place_seen(ctx, place),
            RoutineRunsOn::Node { node } if was.is_some_and(|was| runs_a_program_on(was, node)) => Ok(()),
            RoutineRunsOn::Node { node } => self.machine_to_run_on_seen(ctx, node, false),
            RoutineRunsOn::ProjectDefault | RoutineRunsOn::Kind { .. } => Ok(()),
        }
    }

    /// A machine (or, `isolated`, the one an Isolated VM is on) a routine's
    /// program or its threads are to run on: one the thread is not told of
    /// (`plain::machine_seen`) is refused as one that is not there, as every
    /// other setting naming one is ([`machines_seen`]): the member is never
    /// asked to run anything on a machine his ask could not name to him, and
    /// nothing is put on it on his direct word.
    fn machine_to_run_on_seen(&self, ctx: &Ctx, node: &NodeId, isolated: bool) -> R<()> {
        let told = match super::plain::Sight::of_viewer(self) {
            Some(mine) => super::plain::machine_seen(ctx, node.as_str(), isolated, Some(&mine))?.is_some(),
            None => false,
        };
        if !told {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Node, node.as_str()) });
        }
        Ok(())
    }

    /// Every row a routine a thread proposes, makes or changes names by
    /// its id: the connection it reads, where its watcher, gate and script
    /// run (a place or a machine), the outcome it files under, the thread it turns in, the role it
    /// runs as, where its runs go (a thread, an outcome or a task), the
    /// thread and role a failed script wakes, and the place, or the machine
    /// or Isolated VM (`settings.target`), its threads run. One that is not there and one kept from the thread (across a
    /// sealed wall, or a conversation the assistant holds from it) are
    /// refused alike, as that row not being there, before the routine's own
    /// checks (`routine::check`) say anything of it.
    ///
    /// `was` is the routine a change is to, which the thread sees
    /// ([`guard`]): a machine its programs run on, or the target its threads
    /// start on, stays though the thread is not told of it.
    ///
    /// Not looked up here, on purpose: the sandbox providers in
    /// `settings.target` and `when.on.filter.channel`, which
    /// `routine::check` never resolves. Should it start to, they belong here
    /// too.
    #[allow(clippy::too_many_arguments)]
    fn routine_refs_seen(
        &self,
        ctx: &Ctx,
        reads: Option<&Reads>,
        when: Option<&RoutineWhen>,
        does: Option<&RoutineDoes>,
        settings: Option<&RoutineSettings>,
        gate: Option<&RoutineGate>,
        was: Option<&Routine>,
    ) -> R<()> {
        if let Some(reads) = reads {
            self.connection_seen(ctx, &reads.connection)?;
        }
        if let Some(RoutineWhen::Watch(watch)) = when {
            self.routine_runs_on_seen(ctx, &watch.runs_on, was)?;
        }
        match does {
            Some(RoutineDoes::File { outcome: Some(outcome) }) => self.outcome_seen(ctx, outcome)?,
            Some(RoutineDoes::Turn { thread, role, to, .. }) => {
                if let Some(thread) = thread {
                    self.thread_seen(ctx, thread)?;
                }
                if let Some(role) = role {
                    self.role_seen(ctx, role)?;
                }
                match to {
                    RoutineTarget::Thread { thread } => self.thread_seen(ctx, thread)?,
                    RoutineTarget::NewTask { outcome: Some(outcome) } | RoutineTarget::SameTask { outcome: Some(outcome) } => {
                        self.outcome_seen(ctx, outcome)?
                    }
                    RoutineTarget::Task { item } => self.item_seen(ctx, item)?,
                    RoutineTarget::NewThread
                    | RoutineTarget::SameThread
                    | RoutineTarget::NewTask { outcome: None }
                    | RoutineTarget::SameTask { outcome: None } => {}
                }
            }
            Some(RoutineDoes::Script { runs_on, on_error, .. }) => {
                self.routine_runs_on_seen(ctx, runs_on, was)?;
                if let Some(wake) = on_error {
                    if let Some(thread) = &wake.thread {
                        self.thread_seen(ctx, thread)?;
                    }
                    if let Some(role) = &wake.role {
                        self.role_seen(ctx, role)?;
                    }
                }
            }
            Some(RoutineDoes::Check { .. } | RoutineDoes::File { outcome: None }) | None => {}
        }
        if let Some(gate) = gate {
            self.routine_runs_on_seen(ctx, &gate.runs_on, was)?;
        }
        if let Some(place) = settings.and_then(|s| s.place.as_ref()) {
            self.place_seen(ctx, place)?;
        }
        if let Some(target) = settings.and_then(|s| s.target.as_ref()).filter(|target| was.is_none_or(|was| was.settings.target.as_ref() != Some(*target))) {
            if let Some(node) = target.node() {
                self.machine_to_run_on_seen(ctx, node, target.isolated())?;
            }
        }
        Ok(())
    }

    /// Whether the viewer sees what a reach names (an account, a place, a
    /// connection, a Git account, a channel): one there that its reach
    /// covers, or (for a viewer with no side in a sealed compartment) one
    /// kept for no sealed compartment. One not there is not seen. The one
    /// rule [`Viewer::target_seen`] refuses by.
    pub(crate) fn sees_target(&self, ctx: &Ctx, target: &ReachTarget) -> R<bool> {
        Ok(match super::reach::reach_if_there(ctx, target)? {
            Some(reach) => reach_seen(ctx, &self.mine, &reach)?,
            None => false,
        })
    }

    /// What a reach names (an account, a place, a connection, a Git
    /// account, a channel): one not there, one kept for a sealed
    /// compartment the viewer is outside, and (for a viewer with a side in
    /// a sealed compartment) one that does not cover it are refused alike,
    /// as that row not being there, as an item's place is. So the wall
    /// holds both ways: sealed work is told of nothing outside it that it
    /// may not use.
    fn target_seen(&self, ctx: &Ctx, target: &ReachTarget) -> R<()> {
        if !self.sees_target(ctx, target)? {
            return no(Rejected::NotFound { row: target.row() });
        }
        Ok(())
    }

    /// A hold named by its id (one waited on, one released): one not there
    /// and one kept from the viewer ([`Viewer::sees_hold`]) are refused
    /// alike, as no hold, before its state, what releases it or whose
    /// project it parks is read. So a hold kept from a thread is never
    /// waited on nor released by it, and no answer (`Skipped`,
    /// `MembersOnly`, `NotAllowed`, "the hold has been released") tells it
    /// is there.
    fn hold_seen(&self, ctx: &Ctx, id: &HoldId) -> R<()> {
        let seen = match ctx.get::<Hold>(id.as_str())? {
            Some(hold) => self.sees_hold(ctx, &hold)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Hold, id.as_str()) });
        }
        Ok(())
    }

    /// What reports an item (its `source`): a thread, an item, a routine's
    /// run (by its routine, as [`Viewer::sees_routine`] sees it), a note
    /// (as its page is seen, [`Viewer::note_seen`]) or a channel's message
    /// (by the channel). One not there and one kept from the viewer are
    /// refused alike, as that row not being there. A member is the
    /// workspace's.
    fn source_seen(&self, ctx: &Ctx, source: &SourceOf) -> R<()> {
        match source {
            SourceOf::Thread { thread } => self.thread_seen(ctx, thread),
            SourceOf::Item { item } => self.item_seen(ctx, item),
            SourceOf::Run { run } => {
                if !self.sees_source(ctx, source)? {
                    return no(Rejected::NotFound { row: RowRef::new(RowKind::Run, run.as_str()) });
                }
                Ok(())
            }
            SourceOf::Note { note } => self.note_seen(ctx, note),
            SourceOf::Message { channel, .. } => self.target_seen(ctx, &ReachTarget::Channel { channel: channel.clone() }),
            SourceOf::Member { .. } => Ok(()),
        }
    }

    /// Whether the viewer sees what reports an item, by the one rule
    /// [`Viewer::source_seen`] refuses by: a thread or an item there and
    /// seen, a run whose routine is there and seen, a note whose page is
    /// seen, a channel's message by the channel; a member always. One that
    /// is gone is not seen (it fails closed).
    pub(crate) fn sees_source(&self, ctx: &Ctx, source: &SourceOf) -> R<bool> {
        match source {
            SourceOf::Thread { thread } => self.sees_thread_id(ctx, thread),
            SourceOf::Item { item } => match ctx.get::<Item>(item.as_str())? {
                Some(row) => self.sees_item(ctx, &row),
                None => Ok(false),
            },
            SourceOf::Run { run } => match ctx.get::<Run>(run.as_str())? {
                Some(row) => self.sees_routine_id(ctx, row.routine.as_str()),
                None => Ok(false),
            },
            SourceOf::Note { note } => match ctx.get::<Note>(note.as_str())? {
                Some(row) => self.sees_note(ctx, &row),
                None => Ok(false),
            },
            SourceOf::Message { channel, .. } => self.sees_target(ctx, &ReachTarget::Channel { channel: channel.clone() }),
            SourceOf::Member { .. } => Ok(true),
        }
    }

    /// Whether the viewer sees a page, as `page.read` decides: a calling
    /// thread as [`super::page::sees_page_on`] has it; a routine's run a
    /// page of a thread it sees ([`Viewer::sees_other`]; a removed thread's
    /// page is the member's alone, but for a hidden check-in the hub swept,
    /// `swept::sees_swept_hidden_worker`), then of a project it sees, that project
    /// still there; a page of neither is the workspace's
    /// ([`Viewer::sees_unowned`]). Each fails closed: an owning thread or a
    /// project that is gone is no page.
    fn sees_page(&self, ctx: &Ctx, page: &Page) -> R<bool> {
        if let Some(asker) = &self.asker {
            return super::page::sees_page_on(ctx.conn, &asker.id, page);
        }
        if let Some(of) = &page.thread {
            let seen = match ctx.get::<Thread>(of.as_str())? {
                Some(other) => self.sees_other(ctx, &other)?,
                None => super::swept::sees_swept_hidden_worker(ctx.conn, None, &self.mine, of)?.is_some(),
            };
            if !seen {
                return Ok(false);
            }
        }
        match (&page.thread, &page.project) {
            (_, Some(project)) => {
                if ctx.get::<Project>(project.as_str())?.is_none() {
                    return Ok(false);
                }
                self.sees_project(ctx, project)
            }
            (Some(_), None) => Ok(true),
            (None, None) => self.sees_unowned(ctx),
        }
    }

    /// Whether the viewer sees a note: as it sees the note's page now
    /// ([`Viewer::sees_page`]), never where the page was when the note was
    /// added. A note whose page is gone is no note.
    fn sees_note(&self, ctx: &Ctx, note: &Note) -> R<bool> {
        match ctx.get::<Page>(note.page.as_str())? {
            Some(page) => self.sees_page(ctx, &page),
            None => Ok(false),
        }
    }

    /// A note named by its id (one an item reports, one a thread
    /// addresses): one not there and one kept from the viewer
    /// ([`Viewer::sees_note`]: its page gone, of a removed thread, of a
    /// project gone, or kept) are refused alike, as no note, before the
    /// command's own checks.
    fn note_seen(&self, ctx: &Ctx, id: &NoteId) -> R<()> {
        let seen = match ctx.get::<Note>(id.as_str())? {
            Some(note) => self.sees_note(ctx, &note)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Note, id.as_str()) });
        }
        Ok(())
    }

    /// What a list of waits names: an item, a hold, the room it waits for
    /// ([`Viewer::capacity_seen`]), and what is needed that names an
    /// account, a place, a connection, a Git account or a channel. One not
    /// there and one kept from the viewer are refused alike, as that row
    /// not being there. A model, a provider, an event, a time and a reach
    /// are the workspace's, checked by the command.
    fn waits_seen<'w>(&self, ctx: &Ctx, waits: impl IntoIterator<Item = &'w WaitOn>) -> R<()> {
        for on in waits {
            match on {
                WaitOn::Item { item } => self.item_seen(ctx, item)?,
                WaitOn::Hold { hold } => self.hold_seen(ctx, hold)?,
                WaitOn::Capacity { of } => self.capacity_seen(ctx, of)?,
                WaitOn::Needs { of } => match of {
                    Needs::Provider { .. } => {}
                    needs => {
                        if let Some(target) = super::reach::target_of(needs) {
                            self.target_seen(ctx, &target)?;
                        }
                    }
                },
                WaitOn::Event { .. } | WaitOn::Time { .. } => {}
            }
        }
        Ok(())
    }

    /// The room a wait or a queue entry is for, when it names a row: a
    /// role ([`Viewer::role_seen`]), a place or an account
    /// ([`Viewer::target_seen`]), or a resource ([`Viewer::resource_seen`]).
    /// One not there and one kept from the viewer are refused alike, as
    /// that row not being there. A model and a reach name none.
    pub(crate) fn capacity_seen(&self, ctx: &Ctx, of: &Capacity) -> R<()> {
        match of {
            Capacity::Role { role } => self.role_seen(ctx, role),
            Capacity::Place { place } => self.target_seen(ctx, &ReachTarget::Place { place: place.clone() }),
            Capacity::Account { account } => self.target_seen(ctx, &ReachTarget::Account { account: account.clone() }),
            Capacity::Resource { resource } => self.resource_seen(ctx, resource),
            Capacity::Model { .. } | Capacity::Reach { .. } | Capacity::Sandbox { .. } => Ok(()),
        }
    }

    /// A resource named by its id (taken, given back, changed, removed,
    /// waited on): seen only when its reach covers the viewer, so one not
    /// there and one kept for other work (across a sealed wall either way,
    /// a straddler's, another project's) are refused alike, as no
    /// resource, before its name, room, stock or holders are said.
    pub(crate) fn resource_seen(&self, ctx: &Ctx, id: &ResourceId) -> R<()> {
        if !ctx.get::<Resource>(id.as_str())?.is_some_and(|r| self.mine.covers(&r.reach)) {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Resource, id.as_str()) });
        }
        Ok(())
    }

    /// A job named by its id: seen when its thread is
    /// ([`Viewer::sees_thread_id`]); one not there, and one whose thread is
    /// gone or kept from the viewer, are refused alike, as no job.
    pub(crate) fn job_seen(&self, ctx: &Ctx, id: &JobId) -> R<()> {
        let seen = match ctx.get::<Job>(id.as_str())? {
            Some(job) => self.sees_thread_id(ctx, &job.thread)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Job, id.as_str()) });
        }
        Ok(())
    }

    /// A thread or a job that takes, holds or waits for room, named by its
    /// id ([`Viewer::thread_seen`], [`Viewer::job_seen`]).
    pub(crate) fn runner_seen(&self, ctx: &Ctx, runner: &Runner) -> R<()> {
        match runner {
            Runner::Thread { thread } => self.thread_seen(ctx, thread),
            Runner::Job { job } => self.job_seen(ctx, job),
        }
    }

    /// Where an item is filed, and what it names: what reports it, its
    /// outcome, owing thread, the thread it is claimed for, project,
    /// holder's role, place, the ask it closes on and what it waits on.
    pub(crate) fn filing_seen(&self, ctx: &Ctx, a: &ItemFile) -> R<()> {
        // What reports it, when the filing names it.
        if let Some(source) = &a.source {
            self.source_seen(ctx, source)?;
        }
        if let Some(outcome) = &a.outcome {
            self.outcome_seen(ctx, outcome)?;
        }
        if let Some(thread) = &a.thread {
            self.thread_seen(ctx, thread)?;
        }
        // The thread it is claimed for (a routine's filing may name one).
        if let Some(thread) = a.claim.as_ref().and_then(|c| c.thread.as_ref()) {
            self.thread_seen(ctx, thread)?;
        }
        if let Some(project) = &a.project {
            self.project_seen(ctx, project)?;
        }
        if let Some(holder) = &a.holder {
            self.holder_seen(ctx, holder)?;
        }
        if let Some(place) = &a.place {
            self.target_seen(ctx, &ReachTarget::Place { place: place.clone() })?;
        }
        // The ask it closes on, for a thread's filing and a routine's alike.
        if let ClosesOn::Answer { ask: Some(ask) } = &a.closes_on {
            self.ask_seen(ctx, ask)?;
        }
        self.waits_seen(ctx, a.waits_on.iter().map(|w| &w.on))
    }
}

/// Every item a thread's command names by its id (a wake set on it, a
/// party to an agent-to-agent message, the ask that proves it closed, the
/// item an ask is on and each one its drafts close once sent), the
/// connection and account an ask's sign-in part names,
/// every row an item is filed or moved under, and every row a routine it
/// proposes, makes or changes names (its connection, places, outcome,
/// threads, roles and task: [`Viewer::routine_refs_seen`]), checked for
/// being there and seen by the thread ([`Viewer`]): one that is not there
/// and one kept from it are refused alike, as that row not being there,
/// before the command's own checks.
/// `thing.unlink` is left to its command, which answers a missing link the
/// same for a missing item and one kept from the thread.
fn items_and_placement_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    use Command as C;
    let items: Vec<&ItemId> = match command {
        C::ItemFile(a) => return Viewer::thread(ctx, row)?.filing_seen(ctx, a),
        C::ItemMove(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            viewer.item_seen(ctx, &a.item)?;
            if let Some(outcome) = &a.outcome {
                viewer.outcome_seen(ctx, outcome)?;
            }
            if let Some(project) = &a.project {
                viewer.project_seen(ctx, project)?;
            }
            return Ok(());
        }
        C::ItemHold(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            viewer.item_seen(ctx, &a.item)?;
            return viewer.holder_seen(ctx, &a.holder);
        }
        C::ItemWait(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            viewer.item_seen(ctx, &a.item)?;
            return viewer.waits_seen(ctx, a.on.iter().map(|w| &w.on));
        }
        C::WaitAdd(WaitAdd { waiter, on, .. }) => {
            let viewer = Viewer::thread(ctx, row)?;
            // The waiter is named under `waiter`, not `routine`, so
            // `named_row` never reads a routine here: it is checked now.
            match waiter {
                Waiter::Item { item } => viewer.item_seen(ctx, item)?,
                Waiter::Routine { routine } => viewer.routine_seen(ctx, routine)?,
            }
            return viewer.waits_seen(ctx, [on]);
        }
        // Taking a wait off reads no row it names: `wait::remove` matches
        // the waiter's own waits by what they are on (`w.on == a.on`), so
        // its answer tells nothing of a hold, a room or a need kept from
        // the thread, and a wait on a role or a resource removed since is
        // still the thread's to clear. The waiter (an item or a routine,
        // as `wait.add`'s) is checked, and an item waited on, as before (an
        // item is never removed, only walled off).
        C::WaitRemove(WaitRemove { waiter, on }) => {
            let viewer = Viewer::thread(ctx, row)?;
            match waiter {
                Waiter::Item { item } => viewer.item_seen(ctx, item)?,
                Waiter::Routine { routine } => viewer.routine_seen(ctx, routine)?,
            }
            if let WaitOn::Item { item } = on {
                viewer.item_seen(ctx, item)?;
            }
            return Ok(());
        }
        C::HoldSet(a) => match &a.releases {
            Releases::Item { item } => std::iter::once(item).chain(a.items.iter()).collect(),
            _ => a.items.iter().collect(),
        },
        // Releasing a hold lets every item it parks go on: a hold kept
        // from the thread, or holding any item it does not see, reads as
        // no hold, before its state or its go is read.
        C::HoldRelease(a) => return Viewer::thread(ctx, row)?.hold_seen(ctx, &a.hold),
        C::ItemClaim(a) | C::ItemRenew(a) => vec![&a.item],
        C::ItemRelease(a) => vec![&a.item],
        C::ItemSetScope(a) => vec![&a.item],
        // Both items an overlap is decided between: one kept from the
        // thread reads as not there, so no decision tells a sealed item
        // from a ghost.
        C::ItemDecideOverlap(a) => vec![&a.item, &a.other],
        C::ItemStuck(a) => vec![&a.item],
        C::ItemUpdate(a) => vec![&a.item],
        C::ItemRank(a) => vec![&a.item],
        C::ItemPark(a) => vec![&a.item],
        C::ItemResume(a) => vec![&a.item],
        C::ItemClose(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            viewer.item_seen(ctx, &a.item)?;
            // The ask that proves it: one not there and one kept from the
            // thread read alike.
            if let ProofOf::Answer { ask } = &a.proof {
                viewer.ask_seen(ctx, ask)?;
            }
            return Ok(());
        }
        // A contact's conversation: both commands refuse or ignore an item
        // there without reading it (`no_contact_thread`, `sender_of`), so
        // checking it here first would tell an open item from a ghost.
        C::WakeSet(_) | C::AssistantA2aSend(_) if row.contact_conversation() => return Ok(()),
        C::WakeSet(a) => match &a.target {
            WakeTarget::Item { item } => vec![item],
            WakeTarget::Thread { .. } => Vec::new(),
        },
        C::AssistantA2aSend(a) => [&a.on_behalf, &a.to]
            .into_iter()
            .filter_map(|party| match party {
                Some(A2aParty::Item { item }) => Some(item),
                _ => None,
            })
            .collect(),
        // Every row a routine names (not only the task it turns in), ahead
        // of `project_of`, `routine::precheck` and `routine::propose`, so
        // `routine::check` never answers differently for a kept row and a
        // missing one, nor takes a kept one.
        C::RoutineCreate(a) | C::RoutinePropose(a) => {
            return Viewer::thread(ctx, row)?.routine_refs_seen(ctx, a.reads.as_ref(), Some(&a.when), Some(&a.does), Some(&a.settings), a.gate.as_ref(), None);
        }
        C::RoutineUpdate(a) => {
            let was = ctx.get::<Routine>(a.routine.as_str())?;
            return Viewer::thread(ctx, row)?.routine_refs_seen(
                ctx,
                a.reads.as_ref(),
                a.when.as_ref(),
                a.does.as_ref(),
                a.settings.as_ref(),
                a.gate.as_ref().and_then(Option::as_ref),
                was.as_ref(),
            );
        }
        // The owner's assistant's routine (`assistant.routine.upsert`): a
        // turn in the workspace, where `to` names the only row the thread
        // chooses that `routine::check` resolves. Its `when` names none (a
        // watcher is refused by shape first), a task target is refused by
        // shape in a workspace routine (`check_target`), and its routine is
        // `named_row`'s. Its owner contact is left to its command.
        C::AssistantRoutineUpsert(a) => {
            return match &a.to {
                Some(RoutineTarget::Thread { thread }) => Viewer::thread(ctx, row)?.thread_seen(ctx, thread),
                Some(
                    RoutineTarget::NewTask { .. }
                    | RoutineTarget::SameTask { .. }
                    | RoutineTarget::Task { .. }
                    | RoutineTarget::NewThread
                    | RoutineTarget::SameThread,
                )
                | None => Ok(()),
            };
        }
        C::ItemReopen(a) | C::ItemDrop(a) => vec![&a.item],
        C::ThingLink(a) => vec![&a.item],
        // The item it is on, and each item a draft's answer closes once it
        // is sent (`Draft.then`): a draft bound to an item kept from the
        // thread would close it across the wall (`ask::answer_used`). And
        // the connection and account each sign-in part names (`Connect`):
        // one kept for a sealed compartment the thread is outside would
        // raise an ask its asker is then kept from (`ask_sealed_for`), so
        // its own `ask.withdraw`/`ask.update` answering no ask would tell
        // that row from a ghost. Both are refused alike, as no connection
        // or account ([`Viewer::target_seen`]); a blank account names none,
        // as `ask_sealed_for` and `ask::check_parts` read it.
        C::AskRaise(a) => {
            let items: Vec<&ItemId> = a.item.iter().chain(a.parts.iter().filter_map(|p| draft_then(&p.spec))).collect();
            let connects = a.parts.iter().filter(|p| matches!(p.spec, PartSpec::Connect { .. }));
            if items.is_empty() && connects.clone().next().is_none() {
                return Ok(());
            }
            let viewer = Viewer::thread(ctx, row)?;
            for item in items {
                viewer.item_seen(ctx, item)?;
            }
            for part in connects {
                let PartSpec::Connect { connection, account, integration_profile, .. } = &part.spec else { continue };
                if let Some(connection) = connection {
                    viewer.connection_seen(ctx, connection)?;
                }
                // A profile's sign-in: the profile kept from the thread (or
                // gone) is refused as one not there; its account is the
                // profile's words, never an account's name.
                if let Some(profile) = integration_profile {
                    if !matches!(integration_profile_seen(ctx, &viewer.mine, profile)?, Some((true, _))) {
                        return no(Rejected::NotFound { row: RowRef::new(RowKind::IntegrationProfile, profile.as_str()) });
                    }
                    continue;
                }
                if let Some(account) = account.as_ref().filter(|name| !name.trim().is_empty()) {
                    viewer.target_seen(ctx, &ReachTarget::Account { account: account.clone() })?;
                }
            }
            return Ok(());
        }
        // A pull request is tied to an item, a thread, or both: each one it
        // names must be seen, so nothing is tied across a sealed wall (or
        // onto a conversation the assistant holds from the thread), and no
        // id tells a kept row from a ghost.
        C::PrLink(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            if let Some(item) = &a.item {
                viewer.item_seen(ctx, item)?;
            }
            if let Some(thread) = &a.thread {
                viewer.thread_seen(ctx, thread)?;
            }
            return Ok(());
        }
        // A tie untied by its id: one the thread does not see reads as none.
        C::PrUnlink(a) => return Viewer::thread(ctx, row)?.pr_link_seen(ctx, &a.pr_link),
        C::RuleUsed(a) => a.item.iter().collect(),
        C::HubHelperWanted(a) => a.item.iter().collect(),
        // The item it claims, and the ask a work thread is started for
        // (whose answer settles it, `hub::auto_settle`): an ask held from
        // the thread (raised in a conversation the assistant holds from it,
        // or one merged from such, or on an item it does not see) or
        // across a sealed wall reads as no ask, as a ghost does
        // ([`Viewer::ask_seen`]), so no thread is bound to it and no answer
        // tells the two apart (#9052 L1).
        C::ThreadCreate(a) => {
            if a.claim_item.is_none() && a.ask.is_none() {
                return Ok(());
            }
            let viewer = Viewer::thread(ctx, row)?;
            if let Some(ask) = &a.ask {
                viewer.ask_seen(ctx, ask)?;
            }
            if let Some(item) = &a.claim_item {
                viewer.item_seen(ctx, item)?;
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    if items.is_empty() {
        return Ok(());
    }
    let viewer = Viewer::thread(ctx, row)?;
    for item in items {
        viewer.item_seen(ctx, item)?;
    }
    Ok(())
}

/// Every row an `outcome.*` command, `playbook.file`, or a step of
/// `playbook.create` or `playbook.update` names, checked for being there
/// and seen by the thread ([`Viewer`]) before the command's own checks:
/// the outcome it acts on, a parent it moves one under or makes a part
/// under, each outcome a reorder names, the project a new outcome or a
/// reorder is in (and, for `outcome.propose`, the thread's own project,
/// so a straddler proposes nothing there), the thread an outcome is handed
/// to, the playbook an outcome is started from, and every role a step
/// names. One not there and one across a sealed compartment (either way,
/// or a straddler's own project's), or a conversation held from the
/// thread, are refused alike, as that row not being there: no outcome is
/// changed across a wall, no keeper's id, outcome's state or playbook's id
/// is said back, and no sealed role's name is.
fn outcome_and_playbook_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    match command {
        Command::OutcomeCreate(a) => {
            let v = Viewer::thread(ctx, row)?;
            v.project_seen(ctx, &a.project)?;
            if let Some(parent) = &a.parent {
                v.outcome_seen(ctx, parent)?;
            }
        }
        Command::OutcomePropose(_) => {
            if let Some(project) = &row.project {
                Viewer::thread(ctx, row)?.project_seen(ctx, project)?;
            }
        }
        Command::OutcomeRename(OutcomeRename { outcome, .. })
        | Command::OutcomeRank(OutcomeRank { outcome, .. })
        | Command::OutcomePark(OutcomePark { outcome, .. })
        | Command::OutcomeResume(OnOutcome { outcome })
        | Command::OutcomeState(OutcomeStatement { outcome, .. })
        | Command::OutcomeClose(OnOutcome { outcome }) => {
            Viewer::thread(ctx, row)?.outcome_seen(ctx, outcome)?;
        }
        Command::OutcomeReorder(a) => {
            let v = Viewer::thread(ctx, row)?;
            v.project_seen(ctx, &a.project)?;
            for id in &a.order {
                v.outcome_seen(ctx, id)?;
            }
        }
        Command::OutcomeMove(a) => {
            let v = Viewer::thread(ctx, row)?;
            v.outcome_seen(ctx, &a.outcome)?;
            if let Some(parent) = &a.parent {
                v.outcome_seen(ctx, parent)?;
            }
        }
        Command::OutcomeHandOver(a) => {
            let v = Viewer::thread(ctx, row)?;
            v.outcome_seen(ctx, &a.outcome)?;
            v.thread_seen(ctx, &a.to)?;
        }
        Command::PlaybookFile(a) => {
            let v = Viewer::thread(ctx, row)?;
            v.playbook_seen(ctx, &a.playbook)?;
            v.outcome_seen(ctx, &a.outcome)?;
        }
        Command::PlaybookCreate(a) => {
            let v = Viewer::thread(ctx, row)?;
            if let Scope::Project { project } = &a.scope {
                v.project_seen(ctx, project)?;
            }
            for step in &a.steps {
                for role in step.role.iter().chain(step.side_by_side.iter()) {
                    v.role_seen(ctx, role)?;
                }
            }
        }
        Command::PlaybookUpdate(a) => {
            let v = Viewer::thread(ctx, row)?;
            v.playbook_seen(ctx, &a.playbook)?;
            for step in a.steps.iter().flatten() {
                for role in step.role.iter().chain(step.side_by_side.iter()) {
                    v.role_seen(ctx, role)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Every row a thread's `rule.add`, `rule.edit` or `rule.remove` names by
/// its id, checked for being there and seen by the thread ([`Viewer`]),
/// before the rule's own checks: the rule changed or removed
/// ([`rule_seen`]: `named_row` reads only a project's rule across a sealed
/// wall, never a workspace rule from sealed work, an open project's from a
/// sealed thread or a straddler's own project's), the asks a new rule
/// answers (withdrawn by the hub, their threads told, once it is added),
/// the message or accepted ask its words are matched against (`said_in`),
/// the role it is for and the rules it replaces. One that is not there and one across a sealed compartment
/// (either way, or from a straddler), or held from the thread (the owner's
/// assistant's), are refused alike, as that row not being there, so no
/// answer tells them apart and no member's words are matched across a
/// wall. A workspace role is open work's to name (`Viewer::role_seen`).
fn rule_rows_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    match command {
        Command::RuleAdd(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            for ask in &a.answers {
                viewer.ask_seen(ctx, ask)?;
            }
            said_in_seen(ctx, &viewer, a.origin.as_ref())?;
            if let Some(role) = &a.role {
                viewer.holder_seen(ctx, &Holder::Agent { role: Some(role.clone()) })?;
            }
            for older in &a.replaces {
                rule_seen(ctx, &viewer, older)?;
            }
            Ok(())
        }
        Command::RuleEdit(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            rule_seen(ctx, &viewer, &a.rule)?;
            said_in_seen(ctx, &viewer, a.origin.as_ref())
        }
        Command::RuleRemove(a) => rule_seen(ctx, &Viewer::thread(ctx, row)?, &a.rule),
        _ => Ok(()),
    }
}

/// Where a rule's origin says the member said its words: the thread of
/// the message, or the ask they accepted.
fn said_in_seen(ctx: &Ctx, viewer: &Viewer, origin: Option<&Origin>) -> R<()> {
    match origin.and_then(|o| o.said_in.as_ref()) {
        Some(SaidIn::Message { thread, .. }) => viewer.thread_seen(ctx, thread),
        Some(SaidIn::Ask { ask }) => viewer.ask_seen(ctx, ask),
        None => Ok(()),
    }
}

/// A rule named by its id (one a new rule replaces, or one changed or
/// removed), seen by its scope as the hub's sight has it: a project's from
/// a viewer that sees that project's work (strict both ways, so never from
/// a straddler), the workspace's from open work only.
fn rule_seen(ctx: &Ctx, viewer: &Viewer, id: &RuleId) -> R<()> {
    let seen = match ctx.get::<Rule>(id.as_str())? {
        Some(Rule { scope: Scope::Project { project }, .. }) => viewer.sees_project(ctx, &project)?,
        Some(Rule { scope: Scope::Workspace, .. }) => sees_thread(&viewer.mine, &super::reach::of_work(ctx, None)?),
        None => false,
    };
    if !seen {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::Rule, id.as_str()) });
    }
    Ok(())
}

/// Every thread, page and note a thread's command writes a page into by
/// naming it: the thread a new page is in (`page.create`), the page a
/// version, a sign-off or a note goes on (`page.add_version`,
/// `page.sign_off`, `note.add`) and the note addressed (`note.address`).
/// One that is not there and one kept from the thread (across a sealed
/// wall either way, from a straddler, of a removed thread, or of a
/// conversation the owner's assistant holds from it) are refused alike, as
/// that row not being there, before the project the command names and the
/// command's own checks (its title, blob, version or body), so none of
/// them tells the two apart. A page is seen as `page.read` sees it
/// (`page::sees_page_on`); a thread as an item's owing thread is
/// (`Viewer::thread_seen`: its own always). A thread's `page.sign_off` is
/// refused as the member's alone before this (`Store::apply`), the same
/// for every page; it is checked here too, should a thread ever send it.
fn page_rows_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    match command {
        Command::PageCreate(PageCreate { thread: Some(target), .. }) => Viewer::thread(ctx, row)?.thread_seen(ctx, target),
        Command::PageAddVersion(PageAddVersion { page, .. })
        | Command::PageSignOff(PageSignOff { page, .. })
        | Command::NoteAdd(NoteAdd { page, .. }) => page_seen(ctx, row, page),
        Command::NoteAddress(a) => Viewer::thread(ctx, row)?.note_seen(ctx, &a.note),
        _ => Ok(()),
    }
}

/// A page named by its id, seen as `page.read` sees it.
fn page_seen(ctx: &Ctx, row: &Thread, id: &PageId) -> R<()> {
    let seen = match ctx.get::<Page>(id.as_str())? {
        Some(page) => super::page::sees_page_on(ctx.conn, &row.id, &page)?,
        None => false,
    };
    if !seen {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::Page, id.as_str()) });
    }
    Ok(())
}

/// The thread a thread's notice is posted to must be one it may be told
/// of: one that is not there and one the poster does not see
/// (`sees_thread`, both ways) are refused alike, as no thread, before the
/// notice is posted (and before its own checks, so an empty text tells
/// nothing either). So naming a sealed thread's id from outside its
/// compartment neither tells the poster it is there nor sets off that
/// project's routines, and sealed work never posts into an open thread
/// (or the owner's own outside projects) nor learns one is there. A poster
/// that straddles sees no thread at all, sealed or open. Its own thread is
/// always its own, a straddler's included.
fn notice_thread_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    let Command::NoticePost(NoticePost { thread: Some(target), .. }) = command else {
        return Ok(());
    };
    if target == &row.id {
        return Ok(());
    }
    let seen = match ctx.get::<Thread>(target.as_str())? {
        Some(other) => {
            let theirs = super::reach::reaching(ctx, &other)?;
            sees_thread(&super::reach::reaching(ctx, row)?, &theirs)
        }
        None => false,
    };
    if !seen {
        return no(Rejected::NotFound {
            row: RowRef::new(RowKind::Thread, target.as_str()),
        });
    }
    Ok(())
}

/// The notices a command names by their ids: the one dismissed or
/// withdrawn, or each a new notice supersedes.
fn notices_named(command: &Command) -> Vec<&NoticeId> {
    match command {
        Command::NoticeDismiss(a) => vec![&a.notice],
        Command::NoticeWithdraw(a) => vec![&a.notice],
        Command::NoticePost(a) => a.supersedes.iter().collect(),
        _ => Vec::new(),
    }
}

/// The asks a command names by their ids.
fn asks_named(command: &Command) -> Vec<&AskId> {
    match command {
        Command::AskAnswer(a) => vec![&a.ask],
        Command::AskAnswerMany(a) => a.answers.iter().map(|one| &one.ask).collect(),
        Command::AskEdit(a) => vec![&a.ask],
        Command::AskSplit(a) => vec![&a.ask],
        Command::AskTakeBack(a) => vec![&a.ask],
        Command::AskWithdraw(a) => vec![&a.ask],
        Command::AskUpdate(a) => vec![&a.ask],
        Command::AskCombine(a) => vec![&a.ask],
        Command::AskEscalate(a) => vec![&a.ask],
        _ => Vec::new(),
    }
}

/// The item a draft's answer closes once it is sent (`Draft.then`), if any.
pub(crate) fn draft_then(spec: &PartSpec) -> Option<&ItemId> {
    match spec {
        PartSpec::Draft { then: Some(then), .. } => Some(then),
        _ => None,
    }
}

/// Every item an ask names: the one it is on, each merged draft's, and
/// each one a draft of it closes once sent (`Draft.then`; a merged ask's
/// parts hold every draft merged into it, so theirs too).
pub(crate) fn ask_items(ask: &Ask) -> impl Iterator<Item = &ItemId> {
    ask.item
        .iter()
        .chain(ask.merged.iter().filter_map(|m| m.item.as_ref()))
        .chain(ask.parts.iter().filter_map(|p| draft_then(&p.spec)))
}

/// The thread that owes `item`, an item `ask` names, where it was removed
/// after the ask was raised: its row as it was kept. None while it is there,
/// and none for one removed before: the item was its project's alone by the
/// time the ask was raised about it.
pub(crate) fn owner_since_removed(ctx: &Ctx, ask: &Ask, item: &Item) -> R<Option<Thread>> {
    let Some(owner) = &item.thread else { return Ok(None) };
    super::registry::removed_since(ctx.conn, owner.as_str(), raised_rev(ctx, ask))
}

/// Whether a removed owner of an item keeps an ask about it from any work,
/// so that an item moved between `projects` (none: no project) goes on
/// naming it ([`owner_since_removed`]). It does unless open work sees the
/// thread as it was kept, and the work of both projects does
/// ([`Viewer::sees_other`]): one wholly or partly behind a sealed wall keeps
/// it wherever the item goes, as does one held from work (the owner's
/// assistant's conversation, a contact's), and an open one whose item was in
/// a sealed project, or goes into one. One still there, or that the record
/// never had, keeps nothing.
pub(crate) fn removed_owner_keeps(ctx: &Ctx, owner: &ThreadId, projects: [Option<&ProjectId>; 2]) -> R<bool> {
    let Some(gone) = super::registry::removed_since(ctx.conn, owner.as_str(), Revision::ZERO)? else { return Ok(false) };
    for work in [None].into_iter().chain(projects) {
        if !Viewer::work(ctx, work)?.sees_other(ctx, &gone)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The revision an ask was raised at: this change's for one being raised in
/// it, which has none yet.
fn raised_rev(ctx: &Ctx, ask: &Ask) -> Revision {
    if ask.created_rev == Revision::ZERO {
        ctx.rev
    } else {
        ask.created_rev
    }
}

/// Whether an ask names something only the record weighs, past the project,
/// threads and items the hub's reads weigh by their own sight
/// (`pill_hub::reads::ask_seen`): a setting or sign-in part
/// ([`names_by_parts`]), a raiser other than the thread it is on, or an item
/// whose owner was removed since it was raised ([`owner_since_removed`]).
/// The hub then goes by [`Viewer::sees_ask`] too
/// (`SqliteStore::asks_kept_from`): what that comes to weigh besides is
/// named here, once.
pub(crate) fn names_past_hub_sight(ctx: &Ctx, ask: &Ask) -> R<bool> {
    if names_by_parts(ask) || matches!(&ask.raised.by, Actor::Thread { thread } if ask.thread.as_ref() != Some(thread)) {
        return Ok(true);
    }
    let raised = raised_rev(ctx, ask);
    for item in ask_items(ask) {
        if super::registry::owner_removed_since(ctx.conn, item.as_str(), raised)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `project`'s Hive sees the whole of `ask`, as a Hive thread of it
/// would before any is picked or opened: the project's own work
/// (`reach::of_work`) reading it as a routine of the project reads it
/// ([`Viewer::sees_ask`]): across no sealed wall either way, not raised,
/// merged or on an item in any conversation (the owner's assistant's, a
/// contact's), and nothing a setting or sign-in it names kept from that
/// work. So an ask is handed to a project's Hive (`ask::hand_on`) only
/// when a Hive thread of it would then find the ask there
/// (`Viewer::ask_seen`), never one told of it across a wall or out of a
/// held conversation.
pub(crate) fn hive_sees_ask(ctx: &Ctx, project: &ProjectId, ask: &Ask) -> R<bool> {
    let viewer = Viewer::work(ctx, Some(project))?;
    viewer.sees_ask(ctx, ask)
}

/// Whether an ask touches work a viewer does not see (`sees_thread`, both
/// ways across a sealed wall): the project it is in (its own, its item's,
/// those of drafts merged into it and of each item a draft of it closes
/// once sent, `Draft.then`), the work of its asking thread, of the thread
/// that raised it, of each merged draft's thread and of the thread that
/// owes each of its items (as a reach reads it, `reach::reaching`: a
/// helper outside projects is its nearest project's work, and every
/// parent's project up to its root counts too; one removed is read as it
/// was kept, an item's owner only when it went after the ask was raised:
/// [`owner_since_removed`]), or any a setting it
/// changes names (the project it is about, the targets of it, a row of a
/// project it names, the work of a thread it names, a resource kept for
/// one: an account, a place, a connection, a Git account or a line), or
/// the connection or account a sign-in again names ([`parts_named`]; one
/// that is gone, or never was, fails closed: [`NamedTarget`]).
///
/// An item of it in no project owed by nobody is the workspace's, seen from
/// open work only; one that is gone, in an ask of no project, fails closed.
/// An ask placed by nothing (in no project, on no thread, no merged
/// draft's thread, no item there, raised by no thread there, naming no
/// project or thread there) is the
/// workspace's open work, seen from open work only, unless a resource it
/// names is kept for a sealed compartment ([`names_sealed`]): then it is
/// placed by that resource alone, seen by work every such resource covers
/// ([`reach_seen`]), as `routine::ask_in_reach` sets routines off.
///
/// `mine` is the viewer's reach, `me` its own thread (never sealed from
/// itself, but for a sign-in of its own naming an account or connection
/// that is gone or never was, which fails closed from it too; none for a
/// routine's run), `own` its own project (never sealed from it). A
/// straddler ([`straddles`]) sees no project's work, its own included, as
/// the hub's sight (`sight_from`) has it: every ask in a
/// project is sealed from it, and so is every ask not raised on its own
/// thread (the workspace's, or one placed by an item or a resource alone).
/// Only its own thread's asks, which stay outside projects
/// (`derive::ask_place`), may be its. The sealed-wall half of
/// [`Viewer::sees_ask`].
fn ask_sealed_for(ctx: &Ctx, mine: &Reaching, me: Option<&ThreadId>, own: Option<&ProjectId>, ask: &Ask) -> R<bool> {
    // A straddler sees no project's work, its own included, nor any ask
    // but its own thread's: never the workspace's, nor one placed by an
    // item or a resource alone.
    if straddles(mine) && (me.is_none() || ask.thread.as_ref() != me) {
        return Ok(true);
    }
    let open = || -> R<bool> { Ok(sees_thread(mine, &super::reach::of_work(ctx, None)?)) };
    let mut named = parts_named(ctx, ask)?;
    let mut placed = ask.project.is_some() || ask.thread.is_some();
    named.projects.extend(ask.project.iter().cloned());
    named.threads.extend(ask.thread.iter().cloned());
    // The thread that raised it is a side too, as `routine::ask_sides`
    // reads it (`Sides::actor`): placed by it while it is there.
    if let Actor::Thread { thread } = &ask.raised.by {
        if ask.thread.as_ref() != Some(thread) {
            named.threads.push(thread.clone());
        }
    }
    // Drafts merged into it bring their own threads and items.
    for thread in ask.merged.iter().filter_map(|m| m.thread.clone()) {
        placed = true;
        named.threads.push(thread);
    }
    // Each item: its project and the thread that owes it. One in no project
    // owed by nobody is the workspace's; one that is gone, in an ask of no
    // project, no longer says whose it was.
    for item in ask_items(ask) {
        match ctx.get::<Item>(item.as_str())? {
            Some(item) => {
                placed = true;
                if item.project.is_none() && item.thread.is_none() && !open()? {
                    return Ok(true);
                }
                // An owner gone before the ask was raised is no side of it.
                if let Some(owner) = &item.thread {
                    if ctx.exists(RowKind::Thread, owner.as_str())? || owner_since_removed(ctx, ask, &item)?.is_some() {
                        named.threads.push(owner.clone());
                    }
                }
                named.projects.extend(item.project);
            }
            None if ask.project.is_none() => return Ok(true),
            None => {}
        }
    }
    let NamedSealed { sealed, any_live_side, any_sealed_resource } = named_sealed_for(ctx, mine, me, own, named)?;
    if sealed {
        return Ok(true);
    }
    // Placed by nothing (no project or thread it names is there): the
    // workspace's, seen from open work only, unless a resource kept for a
    // sealed compartment places it.
    Ok(!placed && !any_live_side && !any_sealed_resource && !open()?)
}

/// Whether an ask has a part [`parts_named`] reads: a setting's change or a
/// sign-in. The hub's reads skip the record's check of an ask's parts only
/// where this says it has none ([`names_past_hub_sight`]), so a part kind
/// the check comes to weigh is named here, once.
pub fn names_by_parts(ask: &Ask) -> bool {
    ask.parts.iter().any(|part| matches!(&part.spec, PartSpec::Connect { .. } | PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. }))
}

/// What [`named_sealed_for`] finds of what an ask names, each read once.
struct NamedSealed {
    /// Something it names is across a sealed wall from the viewer.
    sealed: bool,
    /// A project or thread it names is there (the viewer's own included):
    /// the ask is placed by it, never the workspace's.
    any_live_side: bool,
    /// A target or connection it names is kept for a sealed compartment
    /// ([`names_sealed`]): the ask is placed by it when nothing else does.
    any_sealed_resource: bool,
}

impl NamedSealed {
    const SEALED: Self = Self { sealed: true, any_live_side: false, any_sealed_resource: false };
}

/// Whether anything `named` is across a sealed wall from `mine`, and
/// whether it names a live side or a resource kept for a sealed
/// compartment ([`NamedSealed`]). A sign-in's account or connection that
/// is gone, or never was ([`NamedTarget`]), is sealed from every viewer,
/// `me` included: a thread's own sign-in naming one is held from it too.
fn named_sealed_for(ctx: &Ctx, mine: &Reaching, me: Option<&ThreadId>, own: Option<&ProjectId>, named: AskNamed) -> R<NamedSealed> {
    let AskNamed { mut projects, threads, targets, connections, profiles } = named;
    let mut any_live_side = false;
    // A thread's work is every project a side of it is in: a project-less
    // helper of a sealed thread is that sealed project's work. A thread the
    // viewer does not see (`sees_thread`, both ways: an open thread outside
    // projects from sealed work, too) keeps the ask from it outright. The
    // viewer's own thread is never sealed from it, but still places the ask.
    // One removed is read as it was kept: its projects place the ask and its
    // wall stands, as while it was there, but it is no live side of it. Only
    // one the record never had is passed over.
    for thread in &threads {
        let other = match ctx.get::<Thread>(thread.as_str())? {
            Some(there) => {
                any_live_side = true;
                there
            }
            None => match super::registry::any_thread(ctx.conn, thread.as_str())? {
                Some(gone) => gone,
                None => continue,
            },
        };
        if Some(thread) == me {
            continue;
        }
        let theirs = super::reach::reaching(ctx, &other)?;
        if !sees_thread(mine, &theirs) {
            return Ok(NamedSealed::SEALED);
        }
        projects.extend(theirs.sides().filter_map(|side| side.project.clone()));
    }
    // A straddler sees no project's work, its own included. A project that
    // is gone is no wall and places nothing; the viewer's own places the
    // ask, never sealed from it.
    let quarantined = straddles(mine);
    for project in &projects {
        if ctx.get::<Project>(project.as_str())?.is_none() {
            continue;
        }
        any_live_side = true;
        if own == Some(project) && !quarantined {
            continue;
        }
        let work = super::reach::of_work(ctx, Some(project))?;
        if quarantined || !sees_thread(mine, &work) {
            return Ok(NamedSealed::SEALED);
        }
    }
    // A sign-in's account or connection that is gone (or never was) no
    // longer says whose it was: the ask is kept from every viewer but the
    // member, its own thread included, as it sets off no routine
    // (`routine::ask_in_reach`). A setting's resource that is gone is no
    // wall, so a member's answered `account.remove` stays seen.
    let mut any_sealed_resource = false;
    for NamedTarget { target, from_connect } in &targets {
        match super::reach::reach_if_there(ctx, target)? {
            Some(reach) => {
                if !reach_seen(ctx, mine, &reach)? {
                    return Ok(NamedSealed::SEALED);
                }
                any_sealed_resource |= names_sealed(ctx, &reach)?;
            }
            None if *from_connect => return Ok(NamedSealed::SEALED),
            None => {}
        }
    }
    for NamedConnection { connection, from_connect } in &connections {
        match ctx.get::<Connection>(connection.as_str())? {
            Some(found) => {
                if !reach_seen(ctx, mine, &found.reach)? {
                    return Ok(NamedSealed::SEALED);
                }
                any_sealed_resource |= names_sealed(ctx, &found.reach)?;
            }
            None if *from_connect => return Ok(NamedSealed::SEALED),
            None => {}
        }
    }
    // A sign-in's integration profile: one gone, or kept for a sealed
    // compartment the viewer is outside, fails closed.
    for profile in &profiles {
        match integration_profile_seen(ctx, mine, profile)? {
            Some((true, sealed)) => any_sealed_resource |= sealed,
            Some((false, _)) | None => return Ok(NamedSealed::SEALED),
        }
    }
    Ok(NamedSealed { sealed: false, any_live_side, any_sealed_resource })
}

/// Whether work reaching as `mine` is told of an integration profile a
/// sign-in names, and whether the profile is kept for a sealed compartment
/// alone: none when it is gone. A profile moved from a Git account is held
/// to the account's reach as it was ([`reach_seen`]); any other to the
/// places it is given to (its integration's policies alone, read by their
/// integration): a sealed project it is given to tells that project's own
/// work, whatever else it is given to; given to Personal & Home or an open
/// project too, or to no place yet, it is the workspace's, told to open
/// work (as a resource that names nothing sealed); given only to sealed
/// projects, it is kept for them, told to no other work.
pub(crate) fn integration_profile_seen(ctx: &Ctx, mine: &Reaching, profile: &IntegrationProfileId) -> R<Option<(bool, bool)>> {
    let Some(row) = ctx.get::<IntegrationProfileRow>(profile.as_str())? else { return Ok(None) };
    if let Some(reach) = row.git_config.as_ref().and_then(|git| git.legacy_reach.as_ref()) {
        return Ok(Some((reach_seen(ctx, mine, reach)?, names_sealed(ctx, reach)?)));
    }
    let mut open = false;
    let mut sealed: Vec<ProjectId> = Vec::new();
    let policies = ctx.list::<IntegrationAccessPolicy>("json_extract(body, '$.integration_id') = ?", &[rusqlite::types::Value::Text(row.integration_id.clone())])?;
    for policy in policies {
        if policy.integration_id != row.integration_id || !(policy.all_profiles || policy.profiles.iter().any(|grant| grant.profile == row.id)) {
            continue;
        }
        match policy.place.project() {
            None => open = true,
            Some(project) => {
                if ctx.get::<Project>(project.as_str())?.is_none() {
                    continue;
                }
                if super::assistant::open_work_on(ctx.conn, Some(project))? {
                    open = true;
                } else {
                    sealed.push(project.clone());
                }
            }
        }
    }
    for project in &sealed {
        if sees_thread(mine, &super::reach::of_work(ctx, Some(project))?) {
            return Ok(Some((true, !open)));
        }
    }
    if open || sealed.is_empty() {
        return Ok(Some((!mine.sealed(), false)));
    }
    Ok(Some((false, true)))
}

/// A resource an ask's setting or sign-in part names by its id, and
/// whether a sign-in (`PartSpec::Connect`) names it: a sign-in's account or
/// connection that is gone (removed, `account::remove_row`, before its
/// `ask.withdrawn`), or that never was, no longer says whose it was, so
/// every sight of the ask fails closed on it: a thread's or the hub's
/// reads (`named_sealed_for`) and what sets off a routine
/// (`routine::ask_in_reach`).
pub(crate) struct NamedTarget {
    pub(crate) target: ReachTarget,
    pub(crate) from_connect: bool,
}

/// A connection an ask's setting or sign-in part names, as [`NamedTarget`].
pub(crate) struct NamedConnection {
    pub(crate) connection: ConnectionId,
    pub(crate) from_connect: bool,
}

/// What an ask's setting and sign-in parts name, never its own project,
/// thread, items or merged drafts (each sight of an ask adds those as it
/// reads them): one list for every sight of an ask (`ask_sealed_for`, and
/// what sets off a routine, `routine::ask_sides` and
/// `routine::ask_in_reach`), so none of them leaves out what another
/// weighs.
#[derive(Default)]
pub(crate) struct AskNamed {
    pub(crate) projects: Vec<ProjectId>,
    pub(crate) threads: Vec<ThreadId>,
    pub(crate) targets: Vec<NamedTarget>,
    pub(crate) connections: Vec<NamedConnection>,
    /// The integration profiles sign-ins name: each fails closed, gone or
    /// kept from the viewer ([`integration_profile_seen`]).
    pub(crate) profiles: Vec<IntegrationProfileId>,
}

/// What an ask's setting and sign-in parts name ([`AskNamed`]): a
/// sign-in's connection and account; a setting's project, the projects it
/// targets, a named row's projects, its thread, the resource it names by
/// its id, the places a project's places would list, the places and
/// connections a role may use, the Git account each of a project's
/// repositories reaches it through, and a connection it names.
pub(crate) fn parts_named(ctx: &Ctx, ask: &Ask) -> R<AskNamed> {
    let mut named = AskNamed::default();
    let target = |target: ReachTarget| NamedTarget { target, from_connect: false };
    let connection = |connection: ConnectionId| NamedConnection { connection, from_connect: false };
    for part in &ask.parts {
        // A sign-in again names its connection, or its account by name.
        if let PartSpec::Connect { connection, account, integration_profile, .. } = &part.spec {
            named.connections.extend(connection.clone().map(|connection| NamedConnection { connection, from_connect: true }));
            // A profile's sign-in names its account by the profile's words
            // alone: the profile is weighed, never an account of that name.
            match integration_profile {
                Some(profile) => named.profiles.push(profile.clone()),
                None => {
                    if let Some(account) = account.as_ref().filter(|a| !a.trim().is_empty()) {
                        named.targets.push(NamedTarget { target: ReachTarget::Account { account: account.clone() }, from_connect: true });
                    }
                }
            }
            continue;
        }
        let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &part.spec else { continue };
        named.projects.extend(project_of(command));
        named.projects.extend(targets_of(command));
        if let Some(row) = named_row(ctx, command)? {
            named.projects.extend(row.projects);
        }
        named.threads.extend(thread_of(command));
        named.targets.extend(reach_target_of(command).map(target));
        // The places a project's places for threads or for jobs would
        // list: one later kept for a sealed compartment hides the ask.
        if let Command::ProjectSetPlaces(a) = &**command {
            named.targets.extend(set_places_named(a).map(|place| target(ReachTarget::Place { place: place.clone() })));
        }
        // The places and connections a role may use, and the Git account
        // each of a project's repositories reaches it through: one later
        // kept for a sealed compartment hides the ask too.
        if let Some(may_use) = may_use_named(command) {
            named.targets.extend(may_use.places.iter().map(|place| target(ReachTarget::Place { place: place.clone() })));
            named.connections.extend(may_use.connections.iter().cloned().map(connection));
        }
        named.targets.extend(git_accounts_named(command).into_iter().map(|git_account| target(ReachTarget::GitAccount { git_account: git_account.clone() })));
        named.connections.extend(connection_of(command).cloned().map(connection));
    }
    Ok(named)
}

/// Whether a notice is of work `row` does not see (`sees_thread`, both
/// ways): the project it is in, or the work of the thread it is about or
/// that posted it (a helper outside projects under a sealed thread is that
/// compartment's work, held to its root). So a sealed compartment's notice
/// is kept from work outside it, and an open one (an open project's, an
/// open thread's, the workspace's: of no project, about no thread and posted
/// by no thread) from sealed work. A sealed thread's own project's notice
/// and one about itself are its own. A straddler sees none,
/// its own project's included ([`straddles`]). A thread it is about or that
/// posted it that is gone (removed by the member, its work no longer known)
/// counts as sealed from every thread, as the hub's reads hold such a
/// notice to the member; but for a hidden check-in the hub has swept, whose
/// kept row tells its work: sealed only from work that may not read what it
/// left (`swept::sees_swept_hidden_worker`), as those reads have it. False for a notice that is not there (refused so
/// by the command itself).
pub(crate) fn notice_sealed_from(ctx: &Ctx, row: &Thread, notice: &NoticeId) -> R<bool> {
    let Some(notice) = ctx.get::<Notice>(notice.as_str())? else { return Ok(false) };
    let mine = super::reach::reaching(ctx, row)?;
    notice_sealed(ctx, &mine, Some(&row.id), row.project.as_ref(), &notice)
}

/// [`notice_sealed_from`] for work of `project` (none: outside projects)
/// with no thread, as an ask with no asking thread is.
pub(crate) fn notice_sealed_from_work(ctx: &Ctx, project: Option<&ProjectId>, notice: &Notice) -> R<bool> {
    notice_sealed(ctx, &super::reach::of_work(ctx, project)?, None, project, notice)
}

/// Whether `notice` is of work that `mine` does not see: the work of the
/// thread `me` (none: work with no thread), in the project `home`.
fn notice_sealed(ctx: &Ctx, mine: &Reaching, me: Option<&ThreadId>, home: Option<&ProjectId>, notice: &Notice) -> R<bool> {
    let mut works = Vec::new();
    if let Some(project) = &notice.project {
        if (home != Some(project) || straddles(mine)) && ctx.get::<Project>(project.as_str())?.is_some() {
            works.push(super::reach::of_work(ctx, Some(project))?);
        }
    }
    let poster = match &notice.from {
        Actor::Thread { thread } => Some(thread),
        _ => None,
    };
    for thread in notice.thread.iter().chain(poster) {
        if Some(thread) == me {
            continue;
        }
        match ctx.get::<Thread>(thread.as_str())? {
            Some(other) => works.push(super::reach::reaching(ctx, &other)?),
            None if super::swept::sees_swept_hidden_worker(ctx.conn, me, mine, thread)?.is_some() => {}
            None => return Ok(true),
        }
    }
    // One of no project, about no thread and posted by no thread is the
    // workspace's: seen from open work only. One in the caller's own
    // project, or about the caller, or posted by it, is its own work, never
    // the workspace's (`#8435` P2-1, `#8436`).
    if notice.project.is_none() && notice.thread.is_none() && poster.is_none() && !sees_thread(mine, &super::reach::of_work(ctx, None)?) {
        return Ok(true);
    }
    Ok(works.iter().any(|work| !sees_thread(mine, work)))
}

/// The other projects a command names beside the one it is about: the
/// targets of a project's memory interests, the projects a contact is tied
/// to, and the projects a reach names (its list, and those it leaves out).
fn targets_of(command: &Command) -> Vec<ProjectId> {
    match command {
        Command::ProjectSetMemoryFilters(a) => a.interests.iter().flat_map(|i| i.projects.iter().cloned()).collect(),
        Command::ContactAdd(a) => a.projects.clone(),
        Command::ContactUpdate(a) => a.projects.clone().unwrap_or_default(),
        _ => match reach_named(command) {
            Some(reach) => {
                let listed = match &reach.projects {
                    ProjectReach::Only { projects } => projects.as_slice(),
                    _ => &[],
                };
                listed.iter().chain(reach.except.iter()).cloned().collect()
            }
            None => Vec::new(),
        },
    }
}

/// The reach a member's setting gives a resource, which a thread may send
/// to be asked: `reach.set`'s, or a new place's; or one a thread gives a
/// resource it adds (`resource.add`). A new connection's reach is checked
/// where it is worked out (`routine::make_reach`).
fn reach_named(command: &Command) -> Option<&Reach> {
    match command {
        Command::ReachSet(a) => a.reach.as_ref(),
        Command::PlaceAdd(a) => a.reach.as_ref(),
        Command::ResourceAdd(a) => a.reach.as_ref(),
        _ => None,
    }
}

/// Every resource a thread's `resource.update`, `resource.remove`,
/// `resource.take`, `resource.give_back` or `reach.set` names
/// ([`Viewer::resource_seen`]),
/// and the thread or job it takes or gives it back for
/// ([`Viewer::runner_seen`]), so no thread probes a runner across a wall
/// through `by`, then one it manages ([`by_managed`]), so no thread takes
/// or releases a hold for a sibling it does not answer for; and who waits in
/// a `queue.run_next`, `queue.move` or `queue.cancel`
/// ([`Viewer::runner_seen`], then [`by_managed`], then
/// [`queued_room_seen`]), so no thread controls or probes another wall's
/// place in the queue, no worker a sibling's, and no workspace routine's
/// run the owner's assistant thread's.
fn resource_rows_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    // A queue entry run next, moved or cancelled by a thread: who waits
    // must be a thread or a job it sees, before the entry is looked up, so
    // no thread runs, moves or cancels another wall's wait, nor learns
    // whether one is queued there (no thread or no job, word for word as
    // a ghost). A seen runner's entry that waits for room the thread does
    // not see (a resource, place, account or role kept from it) reads as
    // no entry at all, as one never queued: the thread never moves work
    // off room it is not told of. Its own wait, and its own job's, it
    // always may.
    if let Command::QueueRunNext(OnQueued { who }) | Command::QueueCancel(OnQueued { who }) | Command::QueueMove(QueueMove { who, .. }) = command {
        let viewer = Viewer::thread(ctx, row)?;
        viewer.runner_seen(ctx, who)?;
        // Then one it manages, as `thread.interrupt` and `resource.take`'s
        // `by` hold it: a cancelled wait sends a thread to sleep, so no
        // worker runs, moves or cancels a sibling's, nor its job's, and no
        // workspace routine's run the owner's assistant thread's
        // (`run::routine_kept_from_assistant`, told in its own words).
        // Refused once the runner is seen, and before where it waits, or
        // whether it waits at all, is looked at: a sibling learns neither.
        by_managed(ctx, who, WHO_MANAGED)?;
        // Where it is moved to is seen as a wait is
        // (`Viewer::capacity_seen`): a resource kept from the thread reads
        // as none, so no entry is moved onto it, nor is it told apart from
        // a ghost. Before the entry's own room, as the move's reducer reads
        // the entry only after: a hidden entry and a missing one answer
        // alike whatever `to` names.
        if let Command::QueueMove(a) = command {
            viewer.capacity_seen(ctx, &a.to)?;
        }
        return queued_room_seen(ctx, &viewer, row, who);
    }
    // A thread always gives back what it, or a job of its own, holds, even
    // one no longer reaching it (narrowed by an older record, or its
    // project moved): it knows the resource already. Given back for any
    // other runner, even one it sees, the resource is told of only when
    // the thread sees it, so no hold is released, nor a resource told
    // apart from a ghost, across a wall.
    if let Command::ResourceGiveBack(a) = command {
        let viewer = Viewer::thread(ctx, row)?;
        if let Some(by) = &a.by {
            viewer.runner_seen(ctx, by)?;
        }
        let who = a.by.clone().unwrap_or_else(|| Runner::Thread { thread: row.id.clone() });
        let own = match &who {
            Runner::Thread { thread } => thread == &row.id,
            Runner::Job { job } => ctx.get::<Job>(job.as_str())?.is_some_and(|j| j.thread == row.id),
        };
        if own && ctx.get::<Resource>(a.resource.as_str())?.is_some_and(|r| r.holders.iter().any(|h| h.by == who)) {
            return Ok(());
        }
        viewer.resource_seen(ctx, &a.resource)?;
        if let Some(by) = &a.by {
            by_managed(ctx, by, BY_MANAGED)?;
        }
        return Ok(());
    }
    let (resource, by) = match command {
        Command::ResourceUpdate(a) => (&a.resource, None),
        Command::ResourceRemove(a) => (&a.resource, None),
        Command::ResourceTake(a) => (&a.resource, a.by.as_ref()),
        // Who may use a resource is set by the member; a thread asking for
        // it is told of no resource it does not see.
        Command::ReachSet(ReachSet { target: ReachTarget::Resource { resource }, .. }) => (resource, None),
        _ => return Ok(()),
    };
    let viewer = Viewer::thread(ctx, row)?;
    viewer.resource_seen(ctx, resource)?;
    if let Some(by) = by {
        viewer.runner_seen(ctx, by)?;
        by_managed(ctx, by, BY_MANAGED)?;
    }
    Ok(())
}

/// Why a thread may not take or give back a resource for a runner it
/// does not manage.
const BY_MANAGED: &str = "`by` names the calling thread, a thread it started, or a job of one; its project's writing Hive any of its project's; a thread outside projects any it sees";

/// Why a thread may not run next, move or cancel the wait of a runner it
/// does not manage.
const WHO_MANAGED: &str = "`who` names the calling thread, a thread it started, or a job of one; its project's writing Hive any of its project's; a thread outside projects any it sees";

/// The runner a thread's `resource.take` or `.give_back` names in `by`,
/// once seen ([`Viewer::runner_seen`]) and the resource too, or its
/// `queue.run_next`, `.move` or `.cancel` in `who`, once seen: a thread it
/// manages (`run::may_manage_thread`: itself or one it started, any of
/// its project's for its writing Hive, any it sees for work outside
/// projects), or a job of one. A sibling it does not answer for is
/// refused with `deny`, so no worker holds room in another's name, releases
/// another's hold nor takes another's place in the queue. Checked after
/// both, so a runner or a resource it does not see still reads as not
/// there, word for word as a ghost.
fn by_managed(ctx: &Ctx, by: &Runner, deny: &str) -> R<()> {
    let thread = match by {
        Runner::Thread { thread } => thread.clone(),
        Runner::Job { job } => ctx.need::<Job>(job.as_str())?.thread,
    };
    let row: Thread = ctx.need(thread.as_str())?;
    super::run::may_manage_thread(ctx, &row, deny)
}

/// The room a seen runner's queue entry waits for, as `queue.run_next`,
/// `.move` and `.cancel` from a thread find it: an entry that waits for
/// room the thread does not see ([`Viewer::capacity_seen`]) is refused as
/// no entry, word for word as the reducer refuses one never queued. The
/// thread's own entry, and its own job's, pass: it knows what it waits for.
fn queued_room_seen(ctx: &Ctx, viewer: &Viewer, row: &Thread, who: &Runner) -> R<()> {
    let own = match who {
        Runner::Thread { thread } => thread == &row.id,
        Runner::Job { job } => ctx.get::<Job>(job.as_str())?.is_some_and(|j| j.thread == row.id),
    };
    if own {
        return Ok(());
    }
    let key = who.key();
    let Some(entry) = ctx.get::<QueueEntry>(&key)? else {
        return Ok(());
    };
    if !room_kept_from(ctx, viewer, &entry)? {
        return Ok(());
    }
    // A job not started yet whose entry waits for hidden room reads as
    // that job with no entry (B122): the reducer acts on its own wait (a
    // sandbox slot, its machine), never on the hidden entry, so it answers
    // word for word as for a job that never queued ([`queued_room_hidden`]).
    if let Runner::Job { job } = who {
        if ctx.get::<Job>(job.as_str())?.is_some_and(|row| row.state == JobState::Queued) {
            return Ok(());
        }
    }
    no(Rejected::not_found(RowRef::new(RowKind::QueueEntry, key)))
}

/// Whether `entry` waits for room the viewer does not see
/// ([`Viewer::capacity_seen`]): what it waits for, or any place a turn let
/// in already may be given ([`QueueEntry::stranded`]).
fn room_kept_from(ctx: &Ctx, viewer: &Viewer, entry: &QueueEntry) -> R<bool> {
    let stranded = entry.stranded.iter().map(|place| Capacity::Place { place: place.clone() });
    for capacity in std::iter::once(entry.waits_for.clone()).chain(stranded) {
        match viewer.capacity_seen(ctx, &capacity) {
            Ok(()) => {}
            Err(Stop::No(_)) => return Ok(true),
            Err(other) => return Err(other),
        }
    }
    Ok(false)
}

/// Whether a thread `row`, calling `queue.run_next`, `.move` or `.cancel`,
/// is kept from `entry`: it is not its own wait nor its own job's, and it
/// waits for room the thread does not see. The reducers read such an entry
/// as none (`run::visible_queue_entry`), never inspecting or changing it,
/// as [`queued_room_seen`] lets a not-yet-started job's hidden entry by.
pub(crate) fn queued_room_hidden(ctx: &Ctx, row: &Thread, entry: &QueueEntry) -> R<bool> {
    let own = match &entry.who {
        Runner::Thread { thread } => thread == &row.id,
        Runner::Job { job } => ctx.get::<Job>(job.as_str())?.is_some_and(|j| j.thread == row.id),
    };
    if own {
        return Ok(false);
    }
    room_kept_from(ctx, &Viewer::thread(ctx, row)?, entry)
}

/// Each compartment, thread and line a reach a thread sends names must be
/// one it may be told of, before anything is asked: a compartment or a
/// thread that is not there and one it may not see (the predicates every
/// reach a thread names shares, `routine::reach_compartment_seen` and
/// `routine::reach_thread_seen`), or a line that is not there and one it is
/// not told of ([`reach_seen`], `by_thread`'s rule for a resource: kept
/// for a sealed compartment the thread is outside, or, from sealed work or
/// a straddler, one it does not cover), are refused alike, as nothing. A
/// line open work merely does not use is still asked about. Its projects
/// are checked with the command's other targets (`targets_seen`).
fn reach_rows_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    let Some(reach) = reach_named(command) else {
        return Ok(());
    };
    let mine = super::reach::reaching(ctx, row)?;
    if let ProjectReach::Compartments { compartments } = &reach.projects {
        for compartment in compartments {
            if !super::routine::reach_compartment_seen(ctx, &mine, compartment)? {
                return no(Rejected::NotFound {
                    row: RowRef::new(RowKind::Compartment, compartment.to_string()),
                });
            }
        }
    }
    if let ThreadReach::Only { threads } = &reach.threads {
        for thread in threads {
            if !super::routine::reach_thread_seen(ctx, row, &mine, thread)? {
                return no(Rejected::NotFound {
                    row: RowRef::new(RowKind::Thread, thread.to_string()),
                });
            }
        }
    }
    for line in &reach.lines {
        let seen = match ctx.get::<Channel>(line)? {
            Some(channel) => reach_seen(ctx, &mine, &channel.reach)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound {
                row: RowRef::new(RowKind::Channel, line.clone()),
            });
        }
    }
    Ok(())
}

/// Each other project a thread's command names must be one it may see: one
/// that is not there and one across a sealed compartment, whichever side
/// the thread is on, are refused alike, as nothing, before it is applied or
/// asked. So naming an id never tells a thread a sealed project is there.
fn targets_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    let targets = targets_of(command);
    if targets.is_empty() {
        return Ok(());
    }
    let mine = super::reach::reaching(ctx, row)?;
    // A straddler sees no project's work, its own included.
    let quarantined = straddles(&mine);
    for target in targets {
        if row.project.as_ref() == Some(&target) && !quarantined {
            continue;
        }
        let seen = ctx.get::<Project>(target.as_str())?.is_some()
            && sees_thread(&mine, &super::reach::of_work(ctx, Some(&target))?);
        if !seen {
            return no(Rejected::NotFound {
                row: RowRef::new(RowKind::Project, target.to_string()),
            });
        }
    }
    Ok(())
}

/// Each Git account a project's repositories name must be one the thread
/// may be told of ([`reach_seen`]): one kept for a sealed compartment it
/// is outside, and (from sealed work or a straddler) one it does not
/// cover, are refused as nothing, as one that is not there is, before its
/// name is ever said back. One that only does not reach the project is
/// refused by the command itself (`scope::used_in`). The account a pull
/// request is tied with (`pr.link`'s `git_account`) is checked the same
/// way, ahead of the tie's own checks, so a malformed tie never tells a
/// sealed account from a ghost; one that only does not reach the thread is
/// refused by `git::link` (`reach::used_by`).
fn git_accounts_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    let accounts = git_accounts_named(command);
    if accounts.is_empty() {
        return Ok(());
    }
    let mine = super::reach::reaching(ctx, row)?;
    for account in accounts {
        let target = ReachTarget::GitAccount { git_account: account.clone() };
        let seen = match super::reach::reach_if_there(ctx, &target)? {
            Some(reach) => reach_seen(ctx, &mine, &reach)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: target.row() });
        }
    }
    Ok(())
}

/// Each place `project.set_places` names, for threads and for jobs, must
/// be one the thread may be told of ([`Viewer::place_seen`], by
/// [`reach_seen`]): one kept for a sealed compartment it is outside, and
/// (from sealed work or a straddler) one it does not cover, are refused as
/// nothing, as one that is not there is, before its name is ever said
/// back. Ahead of the project's own checks, of asking the member
/// (`by_thread`), and of `project::set_places`, whose "does not reach"
/// would name it. One it is told of that only does not reach the project
/// is still refused so there (`reach::places_reach`).
fn project_places_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    let Command::ProjectSetPlaces(a) = command else { return Ok(()) };
    let mut places = set_places_named(a).peekable();
    if places.peek().is_none() {
        return Ok(());
    }
    let viewer = Viewer::thread(ctx, row)?;
    for place in places {
        viewer.place_seen(ctx, place)?;
    }
    Ok(())
}

/// Every Git account a command names nested in its arguments: each one a
/// project's repositories reach it through (`project.set_repos`), and the
/// one a pull request is tied with (`pr.link`).
fn git_accounts_named(command: &Command) -> Vec<&GitAccountId> {
    match command {
        Command::ProjectSetRepos(a) => a.repos.iter().filter_map(|link| link.git_account.as_ref()).collect(),
        Command::PrLink(a) => a.git_account.iter().collect(),
        _ => Vec::new(),
    }
}

/// The places and connections a role's `may_use` names, as `role.create`
/// or `role.update` would set it.
fn may_use_named(command: &Command) -> Option<&MayUse> {
    match command {
        Command::RoleCreate(a) => Some(&a.may_use),
        Command::RoleUpdate(a) => a.may_use.as_ref(),
        _ => None,
    }
}

/// Every place `project.set_places` names: its places for threads, then
/// its places for jobs.
fn set_places_named(a: &ProjectSetPlaces) -> impl Iterator<Item = &PlaceId> {
    [&a.threads, &a.jobs].into_iter().flatten().flatten().map(|switch| &switch.place)
}

/// The thread a setting command is about, when its arguments name one.
pub(crate) fn thread_of(command: &Command) -> Option<ThreadId> {
    let value = serde_json::to_value(command).ok()?;
    value["args"]["thread"].as_str().and_then(|thread| ThreadId::parse(thread).ok())
}

/// A sign-in a thread starts: it waits for the member, who is given the
/// link to finish it; nothing is asked. One already waiting is not started
/// again, so a thread cannot cut short the member's.
fn sign_in(ctx: &mut Ctx, a: &AccountSignIn) -> R<Output> {
    if a.helper.is_some() {
        return invalid("a thread starts a sign-in for the member to finish, and names no helper");
    }
    let waiting = ctx
        .get::<SignIn>(&a.account)?
        .filter(|row| row.state == SignInState::Waiting && row.lapses_at > ctx.now);
    let lapses_at = match waiting {
        Some(row) => row.lapses_at,
        None => {
            super::run(ctx, &Command::AccountSignIn(a.clone()))?;
            ctx.need::<SignIn>(&a.account)?.lapses_at
        }
    };
    Ok(Output::SignInLink {
        account: a.account.clone(),
        link: SignIn::link(&a.account),
        lapses_at,
        code: None,
    })
}

/// Whether a thread's setting would send a credential the hub keeps
/// somewhere it was not sent before: an account pointed at another address,
/// spoken to in another format, or made to name another credential, and any
/// account added that names a credential. A prompt is enough
/// to make a thread ask for one, and the gateway would then hand the key or
/// the sign-in's token to whoever the address names. So the member is
/// asked on a turn without [`DirectAuth`]; on his direct word
/// (`15a35edd89`) only the [`pill_proto::hard_floor_always_asked`] subset
/// (an account added, an account's or dictation's key or destination
/// moved, a provider added) and [`asks_for_secret`] stay asked.
fn sends_a_credential_elsewhere(ctx: &Ctx, command: &Command) -> R<bool> {
    match command {
        // Any credential named: the hub may keep a secret under it that no
        // row names (one left by an account removed, a Git account's, one
        // the member kept for later), and the record cannot tell which.
        //
        // And any account a thread adds at all: a name already taken by an
        // account kept for a sealed compartment would otherwise be refused
        // to the thread as taken, telling it the account is there. Asked,
        // only the member sees that.
        Command::AccountAdd(_) => Ok(true),
        Command::AccountUpdate(update) => {
            let Some(row) = ctx.get::<Account>(&update.account)? else {
                // Refused by the record when it is run.
                return Ok(false);
            };
            let moved = update.address.as_deref().is_some_and(|a| a.trim() != row.address);
            let spoken = update.format.as_deref().is_some_and(|f| request_format(f) != row.format);
            let renamed = update.credential.as_deref().is_some_and(|c| c.trim() != row.credential);
            Ok(moved || spoken || renamed)
        }
        // Dictation's provider is sent the recording and the key the hub
        // keeps for it: another provider, address, format or key, or
        // dictation turned to a cloud provider, is always the member's to say.
        Command::DictationSetTranscription(set) => {
            let row = ctx.get::<pill_proto::Dictation>(pill_proto::DICTATION_KEY)?.unwrap_or_default();
            let t = &row.transcription;
            let provider = set.provider.as_deref().is_some_and(|p| p.trim().to_ascii_lowercase() != t.provider);
            let moved = set.base_url.as_deref().is_some_and(|u| u.trim().trim_end_matches('/') != t.base_url);
            let spoken = set.wire_format.is_some_and(|f| f != t.wire_format);
            let renamed = set.key_ref.as_deref().is_some_and(|k| k.trim() != t.key_ref);
            let to_cloud = set.mode == Some(pill_proto::DictationMode::Api) && t.mode != pill_proto::DictationMode::Api;
            Ok(provider || moved || spoken || renamed || to_cloud || set.key.is_some())
        }
        // Read aloud's provider is sent the words spoken and the key the
        // hub keeps for it: as dictation's, another provider, address,
        // format or key, or read aloud turned to a cloud provider, is
        // always the member's to say.
        Command::TtsSetConfig(set) => {
            let row = ctx.get::<pill_proto::Tts>(pill_proto::TTS_KEY)?.unwrap_or_default();
            let t = &row.config;
            let provider = set.provider.as_deref().is_some_and(|p| p.trim().to_ascii_lowercase() != t.provider);
            let moved = set.base_url.as_deref().is_some_and(|u| u.trim().trim_end_matches('/') != t.base_url);
            let spoken = set.wire_format.is_some_and(|f| f != t.wire_format);
            let renamed = set.key_ref.as_deref().is_some_and(|k| k.trim() != t.key_ref);
            let to_cloud = set.mode == Some(pill_proto::TtsMode::Api) && t.mode != pill_proto::TtsMode::Api;
            Ok(provider || moved || spoken || renamed || to_cloud || set.key.is_some())
        }
        // A provider is reached at an address of its own with the key the
        // member kept for it; a decision model is sent what the hub asks
        // it (turns, asks, threads) through such a provider.
        Command::ProviderAdd(_) => Ok(true),
        Command::WorkspaceSetDecisionModel(set) => Ok(!set.model.trim().is_empty()),
        // A Git account is a host and a way in to it: a secret named, or a
        // node's own CLI login lent to the workspace.
        Command::GitAccountAdd(_) => Ok(true),
        Command::GitAccountUpdate(update) => Ok(update.sign_in.is_some() || update.login.is_some()),
        // A channel's secrets, the member's assistant line, and the
        // addresses it speaks from and takes as the member's own decide who
        // the assistant answers as him and where what it says goes.
        Command::ChannelAdd(add) => Ok(!add.secrets.is_empty()
            || add.plugin.is_some()
            || add.assistant
            || add.own_address.is_some()
            || add.member_address.is_some()),
        // A connection's reader is code that runs with the credential it
        // names: a thread naming one, or giving a connection that holds one
        // a new reader or a new machine to run on, would hand that secret
        // to code of its own choosing.
        Command::ConnectionMake(make) => Ok(make.credential.as_deref().is_some_and(|c| !c.trim().is_empty())),
        Command::ConnectionUpdate(update) => {
            let Some(row) = ctx.get::<Connection>(update.connection.as_str())? else {
                return Ok(false);
            };
            Ok(row.credential.as_deref().is_some_and(|c| !c.trim().is_empty()))
        }
        Command::ChannelUpdate(update) => Ok(update.secrets.is_some()
            || update.assistant.is_some()
            || update.own_address.is_some()
            || update.member_address.is_some()),
        _ => Ok(false),
    }
}

/// The settings a thread never applies itself on a turn that carries no
/// direct instruction of the member's (an idle or uninstructed thread, or
/// the member's turn without [`DirectAuth`]): the member is always asked.
/// On a turn that carries his direct word (`directed`, owner rulings
/// `minimal_floor` + `cross_scope_and_lineage`, `15a35edd89`) these apply
/// at once as him; only [`pill_proto::hard_floor_always_asked`],
/// [`asks_for_secret`], [`directed_allows`] (an isolated thread's target
/// or VM change, a job it does not answer for, a folder more to use) and the sight and
/// sealed-wall checks hold one back there. What changes what
/// runs where for every thread (a plugin, a node's skills or MCP servers,
/// moving the hub, switching off the node on its machine); what the hub
/// must act on first (a token minted, which then goes to the member alone;
/// a sandbox stopped; a sandbox provider described; the node on the hub's
/// machine started); what stops work or cuts people off (pausing or
/// turning off the hub, turning off a node or the hub's own, changing how
/// screens reach the hub); what cannot be undone (removing a thread or a
/// sandbox provider); widening what threads may do on a board; and showing
/// a held sender's photo, never fetched but on the member's yes.
pub(crate) fn always_asked(command: &Command) -> bool {
    pill_proto::hub_acts_first(command)
        // The owner's integration setup steps run on his machines and are
        // the hub's alone to run, on his yes: never applied by a thread on
        // a turn without `DirectAuth` (`pill_proto::hub_runs_integration_setup`);
        // on his direct word `way_in` checks `would_apply_directly`, which
        // still asks where `asks_for_secret` holds (an empty `secret_ref`).
        || pill_proto::hub_runs_integration_setup(command)
        // A role's model, harness, effort, fallbacks, limits or
        // permissions: the member's alone, so never applied by a thread on
        // a turn without `DirectAuth`; on his direct word only an isolated
        // thread changing its own role's `target` is held back
        // (`directed_allows`).
        || matches!(command, Command::RoleUpdate(update) if super::setup::role_update_members_alone(update))
        || matches!(
            command,
            // Who and what is let in, cut off or stopped, the hub's own
            // running, the usage store and warming an account up: never
            // applied by a thread on a turn without `DirectAuth`; on his
            // direct word only the `hard_floor_always_asked` subset and
            // `directed_allows` (an isolated thread's target or VM change,
            // or a job it does not answer for) stay asked.
            Command::WikiPin(_)
                | Command::ThreadAllowPaths(_)
                | Command::NodePair(_)
                | Command::NodeRevoke(_)
                | Command::NodePause(_)
                | Command::NodeResume(_)
                | Command::DeviceRevoke(_)
                | Command::TokenRevoke(_)
                | Command::UsageSetSettings(_)
                | Command::WorkspaceResumeHub(_)
                | Command::AccountWarmUp(_)
                | Command::PluginInstall(_)
                | Command::PluginAttach(_)
                | Command::PluginUpdate(_)
                | Command::NodeSetSkills(_)
                | Command::NodeSetMcpServers(_)
                // What runs on a machine for every thread it reaches: a
                // command started, or an address reached, on its host node.
                | Command::McpServerAdd(_)
                | Command::McpServerUpdate(McpServerUpdate { transport: Some(_), .. } | McpServerUpdate { host_node: Some(_), .. } | McpServerUpdate { secrets: Some(_), .. })
                | Command::NodeVmConfigure(_)
                | Command::NodeVmStop(_)
                // Whether agents drive a node's desktop: the member's.
                | Command::NodeCuaConfigure(_)
                // Whether threads elsewhere run commands on a machine.
                | Command::NodeRemoteCommandsConfigure(_)
                // Which folders threads read and write on the machines.
                | Command::WorkspaceSetFolderAccess(_)
                | Command::NodeSetFolderAccess(_)
                | Command::ProjectSetFolderAccess(_)
                | Command::NodeCuaRestart(_)
                | Command::NodeCuaReleaseLease(_)
                | Command::ThreadCuaStop(_)
                // How much of a machine's threads' work its disk cleanup
                // keeps, and a cleanup now: the member's.
                | Command::NodeRetentionConfigure(_)
                | Command::NodeGcRun(_)
                // What the member's own search finds on a Mac: theirs.
                | Command::NodeSpotlightConfigure(_)
                | Command::WorkspaceSetTarget(_)
                | Command::ProjectSetTarget(_)
                | Command::ProjectSetDiscussionTarget(_)
                | Command::ProjectSetVmNetwork(_)
                | Command::WorkspaceMoveHub(_)
                // What every harness may do unasked: a permission, the
                // member's to change.
                | Command::WorkspaceSetAsksFirst(_)
                | Command::WorkspaceSetHubNode(HubSetNode { on: false, .. })
                | Command::WorkspacePauseHub(_)
                | Command::WorkspaceTurnOffHub(_)
                | Command::WorkspaceSetConnection(_)
                | Command::NodeTurnOff(_)
                | Command::NodeDisableOnHub(_)
                | Command::ThreadRemove(_)
                // A command run on a thread's machine: always the member's yes,
                // never Hive's. One run in a sandbox is asked as the thread's
                // approvals say, of Hive under one that decides it
                // (`asks_member`).
                | Command::JobStart(JobStart { sandbox: None, .. })
                | Command::SandboxProviderRemove(_)
                | Command::BoardGrantSet(_)
                // Who a channel answers and where their messages go: a
                // channel's rules are always the member's to say.
                | Command::ChannelRuleSet(_)
                // Every node and the hub swap binaries: the member's yes.
                // So does a harness's CLI updated on a machine (or its
                // update called off), and a View's sign-in let go is his
                // own to let go.
                | Command::HarnessUpdate(_)
                | Command::SidebarPageAuthDisconnect(_)
                | Command::FleetUpdateStart(_)
                | Command::FleetUpdateResume(_)
                | Command::WorkspaceSetReleaseChannel(_)
                // Releases rolled out with nobody pressing Start: the
                // member's alone to turn on, never an agent's.
                | Command::WorkspaceSetAutoUpdate(_)
                // Held media is fetched only when the member says so, each time.
                | Command::AssistantRequestReveal(_)
                // A provider's or pill-router's key set up, from a kept
                // secret or one the member pastes with the change, and a
                // line's claim started, waited on or stopped (TP-3): done by
                // the hub as the member once he says yes.
                | Command::ApiProviderAdd(_)
                | Command::ApiProviderUpdate(_)
                | Command::PillRouterConnect(_)
                | Command::PillRouterUpdate(_)
                // A line's claim started or stopped; how one stands is read
                // by the hub without an ask (`way_in::pair_finish_for_thread`).
                | Command::ChannelPairStart(_)
                | Command::ChannelPairCancel(_)
                // The member's Inbox read up to a revision: what he has not
                // seen there is his to clear (Review 1 note), asked unless
                // his direct word says to clear it.
                | Command::MemberSeen(MemberSeen { list: SeenList::NeedsYou, .. })
                // What may interrupt the member, his screens' preferences,
                // and a View deleted for good (TP-3): asked of him when the
                // turn carries no word of his (his notification choices, a
                // project's *Can notify you*, a device's pushes and a View
                // deleted his alone to answer, `member_answers_alone`);
                // applied as him on his direct word, held back there only
                // as the direct path holds any setting back.
                | Command::MemberSetUiPrefs(_)
                | Command::MemberSetNotificationPrefs(_)
                | Command::ProjectSetNotifications(_)
                | Command::CardSetPublicLinks(_)
                | Command::NotificationsTest(_)
                | Command::DeviceSetPushMeta(_)
                | Command::SidebarPageDelete(_)
                // Folders a View may read on a machine: its owner's say.
                | Command::SidebarPageAllowPaths(_)
                // A rule marked wrong or right is the member's feedback on
                // it: asked on any turn without his direct word, even one
                // in the rule's own project (TP-3 Review 2, ahead of Hive's
                // lazy tools in TP-4); on his direct word applied as him,
                // as it is not of the hard floor (`15a35edd89`).
                | Command::RuleMark(_)
        )
}

/// Whether the caller may read a project's name: anyone but a thread
/// does; a thread its own project's, and any other whose work it sees
/// (`sees_thread`, both ways: no sealed compartment it is outside, and no
/// open project from inside one). A straddler ([`straddles`]) reads none,
/// its own project's included; a thread whose own row is gone, none.
///
/// The caller is whoever the command is answered to
/// (`routine::answered_thread`): a thread too where its command is applied
/// as the member. It decides what a command may do ([`sealed_from_caller`]),
/// so the owner's assistant thread answering an ask for the member is not
/// one: what that thread is told is [`reader_sees_project`]'s.
pub(crate) fn caller_sees_project(ctx: &Ctx, project: &ProjectId) -> R<bool> {
    match super::routine::answered_thread(ctx) {
        Some(thread) => thread_sees_project(ctx, thread, project),
        None => Ok(true),
    }
}

/// Whether whoever reads a refusal (`routine::reading_thread`) may read a
/// project's name, as [`caller_sees_project`] says it of the caller. For
/// words alone, never for what is refused.
pub(crate) fn reader_sees_project(ctx: &Ctx, project: &ProjectId) -> R<bool> {
    match super::routine::reading_thread(ctx) {
        Some(thread) => thread_sees_project(ctx, thread, project),
        None => Ok(true),
    }
}

/// [`caller_sees_project`], of a thread that is not the caller: the one that
/// asked, as its ask is answered.
fn thread_sees_project(ctx: &Ctx, thread: &ThreadId, project: &ProjectId) -> R<bool> {
    let Some(row) = ctx.get::<Thread>(thread.as_str())? else {
        return Ok(false);
    };
    let mine = super::reach::reaching(ctx, &row)?;
    if row.project.as_ref() == Some(project) && !straddles(&mine) {
        return Ok(true);
    }
    Ok(sees_thread(&mine, &super::reach::of_work(ctx, Some(project))?))
}

/// Whether a project's rows are kept from the calling thread: exactly
/// when it may not read the project's name ([`caller_sees_project`]), so
/// both ways across a sealed wall: a sealed compartment's project from a
/// thread outside it, an open project from a thread wholly inside one.
/// Any caller that is not a thread never is; a thread's own project never
/// is, unless it straddles ([`straddles`]): then every project is kept
/// from it, its own included. A thread whose own row is gone has every
/// project kept from it, open or sealed: it fails closed, never open.
pub(crate) fn sealed_from_caller(ctx: &Ctx, project: &ProjectId) -> R<bool> {
    Ok(!caller_sees_project(ctx, project)?)
}

/// Every outcome, place and connection a thread's role change names is
/// one it may see: one of a sealed compartment it is outside is refused as
/// one not there, exactly as a missing one is, before the change is
/// checked any further. So a proposal never tells a thread a sealed row is
/// there, or what it is called.
fn role_rows_seen(ctx: &Ctx, row: &Thread, mine: &Reaching, a: &RoleUpdate) -> R<()> {
    role_rows_seen_in(ctx, row, mine, a.picks_up.as_ref(), a.may_use.as_ref())
}

/// The same for what a role picks up and may use, however it is named (a
/// role's change, or a new role).
fn role_rows_seen_in(ctx: &Ctx, row: &Thread, mine: &Reaching, picks_up: Option<&PicksUp>, may_use: Option<&MayUse>) -> R<()> {
    let missing = |kind: RowKind, id: &str| no(Rejected::not_found(RowRef::new(kind, id)));
    if let Some(picks_up) = picks_up {
        for outcome in &picks_up.outcomes {
            let Some(found) = ctx.get::<Outcome>(outcome.as_str())? else {
                return missing(RowKind::Outcome, outcome.as_str());
            };
            if (row.project.as_ref() != Some(&found.project) || straddles(mine))
                && !sees_thread(mine, &super::reach::of_work(ctx, Some(&found.project))?)
            {
                return missing(RowKind::Outcome, outcome.as_str());
            }
        }
    }
    if let Some(may_use) = may_use {
        let places = may_use.places.iter().map(|p| (RowKind::Place, p.as_str(), ctx.get::<Place>(p.as_str()).map(|r| r.map(|r| r.reach))));
        let connections = may_use
            .connections
            .iter()
            .map(|c| (RowKind::Connection, c.as_str(), ctx.get::<Connection>(c.as_str()).map(|r| r.map(|r| r.reach))));
        for (kind, id, reach) in places.chain(connections) {
            let Some(reach) = reach? else {
                return missing(kind, id);
            };
            if !reach_seen(ctx, mine, &reach)? {
                return missing(kind, id);
            }
        }
    }
    Ok(())
}

/// What a sealed side hands an open project would cross its wall unseen:
/// the ask says only that something is handed over, never what, and the
/// member's yes makes the project open work. So a new project asked from one
/// takes no metadata.
fn new_project_hands_over(mine: &Reaching, a: &ProjectCreate) -> R<()> {
    if mine.sealed() && super::project::metadata_ok(a.metadata.as_ref())?.is_some() {
        return invalid("a new project asked from a sealed side takes no metadata: the member's yes makes it open work");
    }
    Ok(())
}

/// A setting a thread proposes, checked as the member's yes would check
/// its own fields before it is asked: a project's new name, a rule's
/// text, a playbook's name, a new role whole (its name, model, harness,
/// fallbacks, what it may use and pick up), with every row that role
/// names seen first, and a role's removal (`setup::role_remove_checked`:
/// never a built-in role, a project's hive or workhorse, or one with
/// threads, a gate or items), a project's repositories as written
/// (`project::repos_ok`: no key in an address), a member's own screens
/// ([`ui_prefs_checked`]), what a Mac keeps out of Spotlight
/// (`spotlight::changes`), a folder of past sessions' path and harness
/// (`setup::source_add_checked`), and the machine a device is to run on
/// (`pairing::a_devices_machine`), never the device. Nothing is written;
/// anything else is checked by his yes, as before.
fn proposal_checked(ctx: &Ctx, row: &Thread, mine: &Reaching, command: &Command, directed: bool) -> R<()> {
    match command {
        Command::ProjectRename(a) => super::named(&a.name, "a project's name"),
        // A new project asked of the member by a thread
        // (`routes_through`): refused now as `project::create` would refuse
        // it, in its order (its name, its icon, then what its Hive or
        // workhorse runs on, which is the member's alone), never asked.
        Command::ProjectCreate(a) => {
            super::named(&a.name, "a project's name")?;
            super::project::icon_ok(a.icon.as_ref())?;
            super::project::description_ok(a.description.as_deref())?;
            // Keep in step with `asked_rows_seen`, which makes this check
            // again, as the thread, on the member's yes.
            new_project_hands_over(mine, a)?;
            // What its Hive and workhorse run on is the member's: his
            // direct word names it, from open work only.
            if (a.hive.is_some() || a.workhorse.is_some()) && !(directed && !mine.sealed()) {
                return no(Rejected::MembersOnly { command: "project.create".into() });
            }
            super::project::asked_models_ok(ctx, a)
        }
        Command::RuleAdd(a) => super::named(&a.text, "a rule's text"),
        Command::RuleEdit(RuleEdit { text: Some(text), .. }) => super::named(text, "a rule's text"),
        Command::PlaybookCreate(a) => super::named(&a.name, "a playbook's name"),
        Command::PlaybookUpdate(PlaybookUpdate { name: Some(name), .. }) => super::named(name, "a playbook's name"),
        Command::RoleCreate(a) => {
            // Keep in step with `asked_rows_seen`, which makes this check
            // again, as the thread, on the member's yes.
            role_rows_seen_in(ctx, row, mine, Some(&a.picks_up), Some(&a.may_use))?;
            super::setup::role_create_checked(ctx, a)
        }
        Command::RoleRemove(a) => super::setup::role_remove_checked(ctx, a),
        // Of a machine that is no Mac, or with a path his yes would refuse.
        // What is refused names it: one the thread is told of, checked
        // before (`machines_seen`).
        Command::NodeSpotlightConfigure(a) => super::spotlight::changes(ctx, a).map(drop),
        Command::NodeSpotlightRefresh(a) => super::spotlight::refresh_checked(ctx, a),
        Command::SourceAdd(a) => super::setup::source_add_checked(ctx, a),
        // The ask keeps the command as sent: an address with a key in it is
        // refused now, never kept in one nor shown there.
        Command::ProjectSetRepos(a) => super::project::repos_ok(&a.repos),
        // The ask keeps the command with each address cut, so the yes would
        // never see a secret it should refuse: refused now.
        // An Agent-Managed node's attach: what the member's yes would refuse
        // (no project, an integration not connected or off, a profile not
        // there, a host or host key not one) is refused now, never asked.
        Command::AgentNodeAttach(a) => super::places::agent_node_checked(ctx, a, &row.id).map(|_| ()),
        // A provider's name his yes would refuse, wherever one is given.
        // Left out, it is the provider's or the plugin's own. A blank one is
        // refused here though a custom plugin added (`SandboxKind::Custom`)
        // or attached directly with one takes the plugin's own name: the ask
        // would show him an empty `Name:`. A thread that wants the plugin's
        // own name leaves `name` out.
        Command::SandboxProviderAdd(a) => a.name.as_deref().map_or(Ok(()), super::places::provider_named),
        // A channel plugin's is held to the same, called a plugin's.
        Command::PluginAttach(a) => a.name.as_deref().map_or(Ok(()), match a.kind {
            PluginAttachKind::Sandbox => super::places::provider_named,
            PluginAttachKind::Channel => super::channel::plugin_name_plain,
        }),
        // What its ask's title says: the name, the version and what it asks
        // for that it did not before. An update or a removal names the plugin
        // by its id, as sent, there or not; an install keeps the id it gives,
        // so that one is held to more.
        Command::PluginInstall(a) => {
            super::channel::plugin_id_new(a.id.trim())?;
            super::channel::plugin_name_plain(&a.name)?;
            super::channel::plugin_said_plain(&a.version, &a.permissions)
        }
        Command::PluginUpdate(a) => {
            super::channel::plugin_id_plain(&a.plugin)?;
            super::channel::plugin_said_plain(&a.version, &a.permissions)
        }
        Command::PluginRemove(a) => super::channel::plugin_id_plain(&a.plugin),
        // The name first: it is the thread's own words, and says nothing of
        // the provider, nor of another that has it past its reach. Then a size
        // or template its provider does not have, or a number past its own:
        // only of a provider the thread reaches, never told of another.
        Command::SandboxProviderUpdate(a) => {
            super::places::provider_rename_checked(ctx, mine, a)?;
            super::places::routing_asked(a)?;
            super::places::linux_sizing_checked(ctx, mine, a)?;
            super::places::default_image_checked(ctx, mine, a)
        }
        Command::NodeSetSkills(a) => super::upkeep::node_set_skills_checked(a),
        Command::MemberSetUiPrefs(a) => ui_prefs_checked(ctx, row, a),
        Command::NodeSetMcpServers(a) => super::upkeep::node_set_mcp_servers_checked(a),
        // A speed is the member's alone to pick (`run::may_choose_speed`):
        // never one a thread names, asked (the ask shows the model alone)
        // or on his direct word.
        Command::WorkspaceSetDefaultModel(a) if a.speed.as_deref().is_some_and(super::run::non_standard_speed) => no(Rejected::MembersOnly { command: "workspace.set_default_model".into() }),
        Command::WorkspaceSetAssistantModel(a) if a.speed.as_deref().is_some_and(super::run::non_standard_speed) => no(Rejected::MembersOnly { command: "workspace.set_assistant_model".into() }),
        // A server an agent manages, which no device runs on: the thread is
        // told of this one, its project's (`machines_seen`, before this).
        // The device is not weighed here: no refusal tells a thread that
        // one is not there, or is signed out. His yes weighs it
        // (`pairing::device_linkable`).
        Command::DeviceSetNode(a) => super::pairing::a_devices_machine(ctx, a.node.as_ref()),
        _ => Ok(()),
    }
}

/// The machines a runtime scope names.
fn runtime_nodes(runtime: &RuntimeScope) -> &[NodeId] {
    match runtime {
        RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes }, .. } => nodes,
        _ => &[],
    }
}

/// The machines a thread's setting names itself, each with whether it is
/// named for its Isolated VM: the machine it changes, or where it would have
/// runs start, a connection, a sign-in or a skill be, or folders be shared.
/// Never what was set before it, which its ask says as the thread may be
/// told it: a machine a skill, or a place's integration, is for already is
/// no new word of the thread's though it sends it again, but only where the
/// thread sees the skill or the place holding it.
///
/// Those that weigh the machine they name themselves, before they are asked
/// and again on the yes, are not here (`MACHINES_WEIGHED_APART`, in the
/// tests, says which and where); a test holds every setting a thread may send to one or
/// the other.
fn machines_named(ctx: &Ctx, row: &Thread, command: &Command) -> R<Vec<(NodeId, bool)>> {
    use Command as C;
    let host = |node: &NodeId| vec![(node.clone(), false)];
    let maybe = |node: &Option<NodeId>| node.iter().map(|node| (node.clone(), false)).collect::<Vec<_>>();
    let target = |target: &Option<pill_proto::targets::ExecTarget>| target.iter().filter_map(|t| Some((t.node()?.clone(), t.isolated()))).collect::<Vec<_>>();
    let reader = |runs_on: &RunsOn| match runs_on {
        RunsOn::Node { node } => vec![(node.clone(), false)],
        _ => Vec::new(),
    };
    let sign_in = |sign_in: &GitSignIn| match sign_in {
        GitSignIn::Cli { node, .. } => vec![(node.clone(), false)],
        _ => Vec::new(),
    };
    let profile = |node: &Option<NodeId>, git: &Option<pill_proto::GitProfileConfig>| {
        let cli = git.as_ref().and_then(|git| git.sign_in.as_ref()).map(sign_in).unwrap_or_default();
        maybe(node).into_iter().chain(cli).collect::<Vec<_>>()
    };
    let added = |named: &[NodeId], held: &[NodeId]| named.iter().filter(|node| !held.contains(node)).map(|node| (node.clone(), false)).collect::<Vec<_>>();
    Ok(match command {
        C::NodeRename(a) => host(&a.node),
        C::NodePause(a)
        | C::NodeResume(a)
        | C::NodeTurnOff(a)
        | C::NodeRevoke(a)
        | C::NodeCuaRestart(a)
        | C::NodeCuaReleaseLease(a)
        | C::NodeCuaRefresh(a)
        | C::NodeStorageRefresh(a)
        | C::NodeSpotlightRefresh(a) => host(&a.node),
        C::NodeCuaPermissionOpen(a) | C::NodeCuaPermissionRequest(a) => host(&a.node),
        C::NodeSetSkills(a) => maybe(&a.node),
        C::NodeSetMcpServers(a) => maybe(&a.node),
        C::NodeVmConfigure(a) => host(&a.node),
        C::NodeVmStop(a) => host(&a.node),
        C::NodeCuaConfigure(a) => host(&a.node),
        C::NodeRetentionConfigure(a) => host(&a.node),
        C::NodeSpotlightConfigure(a) => host(&a.node),
        C::NodeGcRun(a) => host(&a.node),
        C::ThreadCuaStop(a) => maybe(&a.node),
        C::DeviceSetNode(a) => maybe(&a.node),
        C::HarnessSignIn(a) => host(&a.node),
        C::HarnessUpdate(a) => host(&a.node),
        C::SourceAdd(a) => host(&a.node),
        C::SourceRemove(a) => host(&a.node),
        C::SourceRescan(a) => host(&a.node),
        C::WorkspaceSetTarget(a) => target(&a.target),
        C::ProjectSetTarget(a) => target(&a.target),
        C::ProjectSetDiscussionTarget(a) => target(&a.target),
        C::RoleCreate(a) => target(&a.target),
        C::RoleUpdate(a) => target(&a.target),
        // Who may use a machine's Isolated VM: the VM's, by its own reach.
        C::ReachSet(a) => match &a.target {
            ReachTarget::NodeVm { node } => vec![(node.clone(), true)],
            _ => Vec::new(),
        },
        C::ConnectionMake(a) => reader(&a.runs_on),
        C::ConnectionUpdate(a) => a.runs_on.as_ref().map(reader).unwrap_or_default(),
        C::GitAccountAdd(a) => sign_in(&a.sign_in),
        C::GitAccountUpdate(a) => a.sign_in.as_ref().map(sign_in).unwrap_or_default(),
        C::IntegrationConnect(a) => maybe(&a.default_node),
        C::IntegrationUpdate(a) => maybe(&a.default_node),
        C::IntegrationProfileAdd(a) => profile(&a.node, &a.git),
        C::IntegrationProfileUpdate(a) => profile(&a.node, &a.git),
        C::IntegrationInstall(a) => host(&a.node_id),
        // The machine the hub pinned its profile to as the thread asked.
        C::IntegrationProfileSecretSet(a) => maybe(&a.node_id),
        C::IntegrationProfileSecretClear(a) => maybe(&a.node_id),
        C::IntegrationPluginAdd(a) => host(&a.node),
        // The machine the hub pinned the plugin to as the thread asked.
        C::IntegrationPluginApprove(a) => maybe(&a.node),
        C::SidebarPageAllowPaths(a) => host(&a.node),
        C::AccountAdd(a) => match &a.serves {
            Serves::OwnTurns { node, .. } => host(node),
            Serves::Any => Vec::new(),
        },
        C::AccountSignIn(a) => match &a.helper {
            Some(SignInHelper::Node { node }) => host(node),
            _ => Vec::new(),
        },
        C::IntegrationSetAccess(a) => {
            let viewer = Viewer::thread(ctx, row)?;
            let sees = !row.contact_conversation()
                && match &a.place {
                    IntegrationPlace::Home => viewer.sees_unowned(ctx)?,
                    IntegrationPlace::Project { project } => viewer.sees_project(ctx, project)?,
                };
            let kept = ctx.get::<IntegrationAccessPolicy>(&integration_access_key(&a.place, &a.integration_id))?.filter(|_| sees);
            let held = kept.map(|kept| runtime_nodes(&kept.runtime).to_vec()).unwrap_or_default();
            a.runtime.as_ref().map(|runtime| added(runtime_nodes(runtime), &held)).unwrap_or_default()
        }
        C::SkillCreate(a) => a.access.as_ref().map(|access| added(access.nodes(), &[])).unwrap_or_default(),
        C::SkillUpdate(SkillUpdate { id, access: Some(access), .. }) | C::SkillSetAccess(SkillSetAccess { id, access, .. }) => {
            let mine = super::reach::reaching(ctx, row)?;
            let kept = ctx.get::<SkillRow>(id.as_str())?.filter(|kept| !row.contact_conversation() && kept.access.audience_allows(&mine));
            added(access.nodes(), &kept.map(|kept| kept.access.nodes().to_vec()).unwrap_or_default())
        }
        _ => Vec::new(),
    })
}

/// Refuses `row` a setting naming a machine it is not told of
/// (`plain::machine_seen`; an Isolated VM's by the VM's own reach), as one
/// that is not there, in the same words: the member is never asked for a
/// change to a machine his ask could not name to him, and none is made on
/// his direct word. The one check of it, made before a thread's command does
/// anything ([`guard`]), before it is applied or asked ([`by_thread`],
/// [`would_apply_directly`], [`bundle_checked`]) and, as that thread, on the
/// member's yes ([`asked_rows_seen`]): sealed off or revoked since, nothing
/// of it is done.
///
/// Two are refused in words of their own, the same for a machine that is not
/// there: a folder of past sessions, which is known by its machine, is itself
/// what is not there, so whether that machine has one tells nothing; and the
/// folders a project shares are held to [`super::project::sent_folder_machines_ok`].
fn machines_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    if let Command::ProjectSetSent(a) = command {
        return sent_machines_seen(ctx, row, a);
    }
    let named = machines_named(ctx, row, command)?;
    if named.is_empty() {
        return Ok(());
    }
    let sight = super::plain::Sight::of_thread(ctx, row)?;
    for (node, isolated) in named {
        if super::plain::machine_seen(ctx, node.as_str(), isolated, Some(&sight))?.is_none() {
            let missing = match command {
                Command::SourceRemove(SourceRemove { node, path }) | Command::SourceRescan(SourceRescan { node, path, .. }) => {
                    RowRef::new(RowKind::SessionSource, super::setup::source_key(node, path))
                }
                _ => RowRef::new(RowKind::Node, node.as_str()),
            };
            return no(Rejected::NotFound { row: missing });
        }
    }
    // Only of a machine the thread is told of, whose name the refusal says.
    if let Command::NodeVmStop(a) = command {
        return vm_to_stop_seen(ctx, row, a);
    }
    Ok(())
}

/// Refuses `row` the stop of an Isolated VM it does not see
/// ([`active_vm_seen`]) as one of a VM that is not there, in the words the
/// member's own stop of such a one is refused with
/// (`targets::node_vm_stop`): nothing tells the two apart, the member is
/// never asked to stop what his ask could not name to him, and none is
/// stopped on his direct word. Part of [`machines_seen`], so it is weighed
/// wherever that is, and again on his yes: one sealed off since is left
/// running.
fn vm_to_stop_seen(ctx: &Ctx, row: &Thread, a: &NodeVmStop) -> R<()> {
    let node: Node = ctx.need(a.node.as_str())?;
    if active_vm_of(ctx, row, &node, &a.vm)?.is_none() {
        return invalid(format!("{} has no VM by that id: it may have stopped already", node.name));
    }
    Ok(())
}

/// The VM `node` runs by the id `vm`, where `row`'s thread sees it.
fn active_vm_of<'a>(ctx: &Ctx, row: &Thread, node: &'a Node, vm: &str) -> R<Option<&'a pill_proto::vm::ActiveVm>> {
    let Some(found) = node.microvm.iter().flat_map(|report| report.active.iter()).find(|active| active.id == vm.trim()) else {
        return Ok(None);
    };
    Ok(active_vm_seen(ctx, &Viewer::thread(ctx, row)?, found)?.then_some(found))
}

/// Whether the thread `viewer` stands for sees a VM a machine runs: by the
/// thread it runs (itself, or one it sees: [`Viewer::sees_other`]) and by the
/// compartment it was made in (a sealed one only from wholly inside it, an
/// open one only from wholly open work, as `plain::seen` has it), each that
/// it names. A machine open to all runs VMs of both sides of a wall, and a
/// VM's label is its thread's title. One that names neither is nobody's to
/// see but the member's, as is one whose thread or compartment is gone; and a
/// contact's conversation sees none.
fn active_vm_seen(ctx: &Ctx, viewer: &Viewer, vm: &pill_proto::vm::ActiveVm) -> R<bool> {
    if viewer.asker.as_ref().is_none_or(Thread::contact_conversation) || (vm.thread.is_none() && vm.compartment.is_none()) {
        return Ok(false);
    }
    if let Some(compartment) = &vm.compartment {
        let seen = match ctx.get::<Compartment>(compartment.as_str())? {
            Some(row) => wall_of(&viewer.mine) == if row.sealed { Wall::Sealed(row.id) } else { Wall::Open },
            None => false,
        };
        if !seen {
            return Ok(false);
        }
    }
    match &vm.thread {
        Some(thread) => viewer.sees_thread_id(ctx, thread),
        None => Ok(true),
    }
}

/// [`machines_seen`], of the folders a `project.set_sent` binds to a machine:
/// each it adds, on a machine the thread's work reaches. One the project
/// holds already passes though its machine does not, but only where the
/// thread sees the project: else whether it is held would show.
fn sent_machines_seen(ctx: &Ctx, row: &Thread, a: &ProjectSetSent) -> R<()> {
    let mine = super::reach::reaching(ctx, row)?;
    let sees = (row.project.as_ref() == Some(&a.project) && !straddles(&mine)) || project_seen(ctx, &mine, &a.project)?;
    let held = match ctx.get::<Project>(a.project.as_str())?.filter(|_| sees) {
        Some(project) => project.settings.sent.folders,
        None => Vec::new(),
    };
    // As the change itself reads them; one it would refuse is weighed as
    // sent, and refused by it.
    let wanted = super::project::sent_folders_given(&held, &a.sent.folders).unwrap_or_else(|_| a.sent.folders.clone());
    super::project::sent_folder_machines_ok(ctx, &pill_proto::sent_folders_kept(&held), &wanted, Some(row))
}

/// The machine a setting is about, as its ask may show it to whoever raises
/// it: its name, and its row for what is set there now. One the thread is
/// not told of (`plain::machine_seen`) is shown as one not there is: "a
/// machine", with nothing set.
fn machine_shown(ctx: &Ctx, node: &NodeId) -> R<(String, Option<Node>)> {
    let row = super::plain::machine_seen(ctx, node.as_str(), false, super::plain::sight_of(ctx)?.as_ref())?;
    let name = row.as_ref().map(|n| n.name.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "a machine".into());
    Ok((name, row))
}

/// Whose screens a change `row` asks for would be of: the member's whose
/// word its turn carries; with no word it is asked of whoever answers, so
/// any member's.
pub(super) fn screens_of(ctx: &Ctx, row: &Thread) -> R<Vec<Member>> {
    Ok(match super::direct::told(ctx, row)? {
        Some(auth) => vec![ctx.need::<Member>(auth.member.as_str())?],
        None => ctx.list::<Member>("revoked = 0", &[])?,
    })
}

/// A change of a member's own screens, refused before it is asked where
/// his yes would refuse it (a color that is none, a theme that is not
/// there), weighed over what he has set: refused only where the yes of none
/// it may be asked of ([`screens_of`]) could apply it.
fn ui_prefs_checked(ctx: &Ctx, row: &Thread, a: &pill_proto::ui_prefs::MemberSetUiPrefs) -> R<()> {
    let members = screens_of(ctx, row)?;
    let mut why = None;
    for member in &members {
        match pill_proto::ui_prefs::apply_patch(member.ui_prefs.as_ref(), a) {
            Ok(_) => return Ok(()),
            Err(reason) => why = why.or(Some(reason)),
        }
    }
    why.map_or(Ok(()), invalid)
}

/// In an ask's `setting.asked`: the members' own themes it said a yes would
/// delete or overwrite, by whose they are, each by its mark ([`theme_mark`]).
/// Never shown: the ask itself may name none (a contact's conversation).
const THEMES_SAID: &str = "themes";

/// A theme as it is, whole: its name alone would not tell one repainted
/// since.
fn theme_mark(theme: &CustomTheme) -> String {
    sha256_hex(&serde_json::to_vec(theme).unwrap_or_default())
}

/// What [`THEMES_SAID`] keeps for a change `row` asks for: of the members
/// whose themes its words say ([`screens_of`]), those who would lose any.
/// None for one that loses nobody any.
fn themes_said(ctx: &Ctx, row: &Thread, command: &Command) -> R<Option<serde_json::Value>> {
    let Command::MemberSetUiPrefs(a) = command else { return Ok(None) };
    let mut said = serde_json::Map::new();
    for member in screens_of(ctx, row)? {
        let (removed, changed) = super::plain::themes_lost(&member, a);
        let marks: Vec<String> = removed.into_iter().chain(changed).map(theme_mark).collect();
        if !marks.is_empty() {
            said.insert(member.id.to_string(), json!(marks));
        }
    }
    Ok((!said.is_empty()).then(|| said.into()))
}

/// Whether a yes to a change of the screens of `member`, who gives it, would
/// delete or overwrite a theme of his own the ask did not say of him, as it
/// is now: one he made or edited since, or any of his where it said only
/// another member's. Weighed theme by theme, never by his row's revision,
/// which what he reads moves too. With nothing kept of what it said (asked
/// before that was kept, or its `setting.asked` compacted away) it said none.
fn themes_unread(ctx: &Ctx, ask: &Ask, member: Option<&MemberId>, a: &pill_proto::ui_prefs::MemberSetUiPrefs) -> R<bool> {
    let Some(member) = member else { return Ok(false) };
    let Some(row) = ctx.get::<Member>(member.as_str())? else { return Ok(false) };
    let (removed, changed) = super::plain::themes_lost(&row, a);
    if removed.is_empty() && changed.is_empty() {
        return Ok(false);
    }
    let detail: Option<String> = match asking_thread(ask) {
        Some(thread) => ctx
            .conn
            .prepare_cached("SELECT detail FROM events WHERE row_kind = ? AND row_id = ? AND kind = ? AND json_extract(detail, '$.ask') = ? ORDER BY seq DESC LIMIT 1")?
            .query_row(rusqlite::params![RowKind::Thread.as_str(), thread.as_str(), EventKind::SettingAsked.as_str(), ask.id.as_str()], |r| r.get(0))
            .optional()?,
        None => None,
    };
    let detail: serde_json::Value = detail.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let said = detail[THEMES_SAID][member.as_str()].as_array().cloned().unwrap_or_default();
    Ok(removed.into_iter().chain(changed).any(|theme| !said.contains(&json!(theme_mark(theme)))))
}

/// A change of a member's screens whose yes would take a theme of his own
/// the ask never said ([`themes_unread`]): not made, and his screens left as
/// they are. The thread is told no theme's name: it may be a contact's.
fn themes_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize) -> R<()> {
    let note = "Your custom themes are not as they were when this was asked, so the change was not made. The thread will propose it again if it still applies.";
    let told = "Your change to how the member's screens look was not made: it would have deleted or replaced a custom theme your request did not say. If your change still applies, propose it anew with member_set_ui_prefs, from the custom themes as they are now.".to_owned();
    lapsed(ctx, ask, at, note, told, "themes-lapsed")
}

/// A setting's title with where it is after it ("Add a rule in The office
/// move"): its project by name, or the workspace.
fn title_in(ctx: &Ctx, title: String, project: Option<&ProjectId>) -> R<String> {
    let Some(project) = project else {
        return Ok(format!("{title} in {}", super::plain::WORKSPACE_WORD));
    };
    Ok(match ctx.get::<Project>(project.as_str())? {
        Some(project) if !project.name.trim().is_empty() => format!("{title} in {}", project.name.trim()),
        _ => title,
    })
}

/// Whether a setting's ask title names the project it is in already
/// (`plain::TITLES`: "Rename {}", "Change the memory of {}"): its subject
/// is the project itself. Every other setting in another project names
/// that project after it, whatever its row is called.
fn title_names_project(command: &Command) -> bool {
    matches!(
        command,
        Command::ProjectRename(_)
            | Command::ProjectSetIcon(_)
            | Command::ProjectPause(_)
            | Command::ProjectResume(_)
            | Command::ProjectStop(_)
            | Command::ProjectStart(_)
            | Command::ProjectArchive(_)
            | Command::ProjectSetGates(_)
            | Command::ProjectSetStuckIfSilent(_)
            | Command::ProjectSetHiveHeartbeat(_)
            | Command::ProjectSetRepos(_)
            | Command::ProjectSetPlaces(_)
            | Command::ProjectSetRule(_)
            | Command::ProjectSetMemory(_)
            | Command::ProjectSetMemoryFilters(_)
            | Command::ProjectSetCompartment(_)
            | Command::ProjectSetSent(_)
            | Command::ProjectSetFolderAccess(_)
            | Command::ProjectSetTarget(_)
            | Command::ProjectSetDiscussionTarget(_)
            | Command::ProjectSetVmNetwork(_)
            | Command::WikiPin(_)
            | Command::WikiReviewScheduleSet(_)
            | Command::BoardGrantSet(_)
            | Command::ProjectSetNotifications(_)
    )
}

/// The name a provider's key the member pastes in a thread's ask is kept
/// under while the ask is open: the staging prefix the hub keeps for itself
/// (`pill_proto::api::KEY_STAGING_PREFIX`) and this command's revision, one
/// of its own for every ask, never another provider's or another ask's.
pub(crate) fn provider_key_staging_name(ctx: &Ctx) -> String {
    format!("{}r{}", pill_proto::api::KEY_STAGING_PREFIX, ctx.rev.0)
}

/// A thread sends a setting that is the member's.
/// The name a profile's secret the member is asked for is staged under
/// (`integration.profile_secret_set` naming no `secret_ref`): the hub's own
/// prefix ([`pill_proto::INTEGRATION_SETUP_SECRET_PREFIX`]), the revision
/// the ask is raised at (unique to it) and the field, a secret's name as
/// the hub keeps one (no spaces, within its length).
pub(crate) fn integration_secret_name(rev: u64, field: &str) -> String {
    let clean: String = field.trim().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' }).collect();
    let name = format!("{}{rev}:{clean}", pill_proto::INTEGRATION_SETUP_SECRET_PREFIX);
    name.chars().take(pill_proto::ask::SECRET_NAME_MOST).collect()
}

/// A place's access to an integration (`integration.set_access`) and an
/// Allow once grant (`integration.revoke_once`, by its thread and place)
/// across a sealed wall from `row`, or not there, read alike: neither done
/// nor asked (MCP tool parity Wave 1). Checked before any thread's command
/// ([`guard`]), and again, as that thread, on the member's yes
/// ([`asked_rows_seen`]).
fn integration_rows_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    if !matches!(command, Command::IntegrationSetAccess(_) | Command::IntegrationRevokeOnce(_)) {
        return Ok(());
    }
    let viewer = super::sight::Viewer::thread(ctx, row)?;
    let place_seen = |place: &IntegrationPlace| -> R<bool> {
        Ok(match place {
            IntegrationPlace::Home => viewer.sees_unowned(ctx)?,
            IntegrationPlace::Project { project } => ctx.get::<Project>(project.as_str())?.is_some() && viewer.sees_project(ctx, project)?,
        })
    };
    match command {
        Command::IntegrationSetAccess(set) => {
            if !place_seen(&set.place)? {
                let row = match &set.place {
                    IntegrationPlace::Project { project } => RowRef::new(RowKind::Project, project.as_str()),
                    IntegrationPlace::Home => RowRef::new(RowKind::IntegrationAccess, integration_access_key(&set.place, &set.integration_id)),
                };
                return no(Rejected::NotFound { row });
            }
        }
        Command::IntegrationRevokeOnce(revoke) => {
            let seen = match ctx.get::<IntegrationThreadGrant>(revoke.grant.as_str())? {
                Some(grant) => place_seen(&grant.place)? && viewer.sees_thread_id(ctx, &grant.thread)?,
                None => false,
            };
            if !seen {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::IntegrationThreadGrant, revoke.grant.as_str()) });
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether a thread's setting may be applied at once on the member's
/// direct word, by where it reaches. From sealed work (or a straddler),
/// only in its own project, and only what its sides all cover: never the
/// workspace's, another project's, nor anything across a wall. From open
/// work, the workspace's and any open project's (every row it names was
/// already found visible), and a resource it does not cover only when
/// that resource is kept for no sealed compartment.
fn direct_applies(row: &Thread, mine: &Reaching, project: Option<&ProjectId>, uncovered: bool, uncovered_sealed: bool) -> bool {
    if mine.sealed() || straddles(mine) {
        return matches!((project, &row.project), (Some(p), Some(own)) if p == own) && !straddles(mine) && !uncovered;
    }
    !uncovered_sealed
}

/// Whether a thread's setting names a secret the member must enter himself
/// (a key account with no key, a Git app with no secret named, a profile's
/// secret with no kept one named): always asked of him, so he types it,
/// whoever's word the turn acts on. One test for [`by_thread`] and
/// [`would_apply_directly`], so the record and the hub's door never differ.
pub(crate) fn asks_for_secret(command: &Command) -> bool {
    match command {
        Command::AccountAdd(add) => add.kind == AccountKind::Key && add.credential.trim().is_empty(),
        Command::GitAccountAdd(add) => matches!(&add.sign_in, GitSignIn::App { secret_ref, .. } if secret_ref.trim().is_empty()),
        Command::IntegrationProfileSecretSet(set) => set.secret_ref.trim().is_empty(),
        Command::ApiProviderAdd(add) => add.secret_ref.as_deref().is_none_or(|name| name.trim().is_empty()),
        _ => false,
    }
}

/// Whether `row`'s `command` would be applied at once on the member's
/// direct word by [`by_thread`], as it reads now: what the hub asks before
/// it acts for a thread (`way_in`: a provider added, a plugin attached, a
/// sandbox stopped, an integration's setup run), so it acts first only for
/// what the record then applies, never for what it asks. Weighed as
/// `by_thread` weighs it, in the same order and with the same checks
/// (the rows it names, a contact tied to other projects, a rule's answers,
/// a role's change, the proposal's own fields, [`directed_allows`]), and
/// failing closed: anything `by_thread` would refuse or ask reads as None.
/// The word may come or go before the record weighs it itself, so the hub
/// says what it did (`Shown::HubActed`, `Shown::HubHeldOff`), and
/// `by_thread` asks nothing it acted on and applies nothing it held off from.
pub(crate) fn would_apply_directly(ctx: &Ctx, row: &Thread, command: &Command) -> R<Option<DirectAuth>> {
    if command.caller() != Caller::Member || !pill_proto::thread_may_send(command.name()) || pill_proto::hard_floor_always_asked(command) || asks_for_secret(command) {
        return Ok(None);
    }
    if asks_each_command(ctx, row, command)? {
        return Ok(None);
    }
    let Some(auth) = super::direct::effective_direct_auth(ctx, row)? else { return Ok(None) };
    // The command as `by_thread` weighs it.
    let mut command = command.clone();
    if let Command::ThreadAllowPaths(a) = &mut command {
        a.thread.get_or_insert_with(|| row.id.clone());
    }
    let command = &command;
    if machines_seen(ctx, row, command).is_err() {
        return Ok(None);
    }
    let mine = super::reach::reaching(ctx, row)?;
    if let Some(target) = thread_of(command) {
        let seen = match ctx.get::<Thread>(target.as_str())? {
            Some(other) => other.id == row.id || sees_thread(&mine, &super::reach::reaching(ctx, &other)?),
            None => false,
        };
        if !seen {
            return Ok(None);
        }
    }
    let named = named_row(ctx, command)?;
    if let Some(named) = &named {
        if !named.found {
            return Ok(None);
        }
        for project in &named.projects {
            if (row.project.as_ref() != Some(project) || straddles(&mine)) && !sees_thread(&mine, &super::reach::of_work(ctx, Some(project))?) {
                return Ok(None);
            }
        }
    }
    if targets_seen(ctx, row, command).is_err() {
        return Ok(None);
    }
    let project = project_in(ctx, command)?;
    if let Some(project) = &project {
        let seen = ctx.get::<Project>(project.as_str())?.is_some() && sees_thread(&mine, &super::reach::of_work(ctx, Some(project))?);
        if !seen && !matches!(command, Command::ProjectCreate(_)) {
            return Ok(None);
        }
    }
    if let Command::RuleAdd(a) = command {
        let thread_own = (matches!(a.kind, RuleKind::Way) && a.origin.as_ref().is_none_or(|o| o.thread.is_some())).then_some(&row.id);
        if super::rule::check_answers(ctx, &a.answers, thread_own).is_err() {
            return Ok(None);
        }
    }
    let (mut uncovered, mut uncovered_sealed) = (false, false);
    if let Some(target) = reach_target_of(command) {
        let (_, reach) = super::reach::reach_of(ctx, &target)?;
        if !reach_seen(ctx, &mine, &reach)? {
            return Ok(None);
        }
        if !mine.covers(&reach) {
            uncovered = true;
            uncovered_sealed = names_sealed(ctx, &reach)?;
        }
    }
    // A contact tied to projects the thread is in none of: asked.
    if let Some(named) = named.as_ref().filter(|n| n.row.kind == RowKind::Contact) {
        if !named.projects.is_empty() && !row.project.as_ref().is_some_and(|own| named.projects.contains(own)) {
            uncovered = true;
        }
    }
    // A role's change: its rows seen, and what the member's yes would
    // refuse refused; only what still routes through him is his to apply.
    let role_change;
    let command = match command {
        Command::RoleUpdate(a) => {
            if role_rows_seen(ctx, row, &mine, a).is_err() {
                return Ok(None);
            }
            let Ok((was, will)) = super::setup::role_update_checked(ctx, a) else { return Ok(None) };
            if super::plain::role_changes(&was, &will).is_empty() {
                return Ok(None);
            }
            role_change = Command::RoleUpdate(super::setup::role_update_between(&was, &will));
            if !routes_through(ctx, &role_change)? {
                return Ok(None);
            }
            &role_change
        }
        other => other,
    };
    if !direct_applies(row, &mine, project.as_ref(), uncovered, uncovered_sealed) || !directed_allows(ctx, row, command)? {
        return Ok(None);
    }
    if proposal_checked(ctx, row, &mine, command, true).is_err() || asked_rows_seen(ctx, row, command).is_err() {
        return Ok(None);
    }
    Ok(Some(auth))
}

/// What a thread's own checks refuse it that running as the member on his
/// direct word would skip, since the reducer weighs them for a thread
/// caller alone: a job in a thread it does not answer for (`job::check`,
/// `registry::answers_for`), on a kept sandbox not its own, sending a
/// folder not its target's, or bringing files back where its target may not
/// write or past the folders it was allowed; and, from a thread that runs isolated, any
/// change of where threads run (`targets::thread_set_target` keeps a
/// thread from taking itself out of isolation), any role's target
/// included. And what the word never carries, wherever the thread is: a
/// standing approval, approvals made to ask less, and a folder more for a
/// thread or a project to use (`thread.allow_paths`, a `project.set_sent`
/// that adds or widens one: which folders threads use is his to say, whatever
/// folder access is now, as it holds once that is Fine-grained); and, from an
/// Isolated VM or a cloud sandbox, what `containment::allows` keeps from it. Weighed
/// as the thread;
/// false keeps the member's word out of it, so it is asked (or refused)
/// as before, on his own turn too (`always_ask`). For [`by_thread`] and
/// [`would_apply_directly`] alike.
fn directed_allows(ctx: &Ctx, row: &Thread, command: &Command) -> R<bool> {
    // A standing approval is the member's own to make: never applied on his
    // word from a thread's turn. Nor are approvals that would then ask him
    // less.
    if names_standing_rule(ctx, command)? || asks_less(ctx, command)? {
        return Ok(false);
    }
    // Nor is a folder more to use: a thread never gives itself one, nor its
    // project, on a word that did not name it.
    // Nor one more for a View to read, which goes on past the turn.
    if matches!(command, Command::ThreadAllowPaths(_) | Command::SidebarPageAllowPaths(_)) || sends_new_folders(ctx, command)? {
        return Ok(false);
    }
    if !super::containment::allows(ctx, row, command)? {
        return Ok(false);
    }
    // Nor is the hub opened to the outside on it, or moved.
    if pill_proto::opens_or_moves_hub(command) {
        return Ok(false);
    }
    // Nor is the last paired device revoked on it: he is asked, and answers
    // from that device.
    if super::pairing::revokes_last_device(ctx, std::iter::once(command), None)? {
        return Ok(false);
    }
    match command {
        Command::JobStart(a) => {
            if super::job::check(ctx, a).is_err() {
                return Ok(false);
            }
            let Some(sandbox) = &a.sandbox else { return Ok(true) };
            if let Some(id) = &sandbox.sandbox {
                if !super::job::owns_kept_sandbox(ctx, row, sandbox, id)? {
                    return Ok(false);
                }
            }
            let Some(target) = ctx.get::<Thread>(a.thread.as_str())? else { return Ok(false) };
            if !super::job::upload_unasked(ctx, row, &target, sandbox)? {
                return Ok(false);
            }
            // Nor do files land on it outside where its target may write, or
            // past the folders it was allowed there: his word named no such
            // folder, and the hub lands nothing there but on his own yes
            // (`Job::folder_in`).
            if sandbox.pull.is_some() && (!super::job::pull_lands_unasked(ctx, &target, sandbox)? || !super::folder_access::lands_allowed(ctx, &target, sandbox)?) {
                return Ok(false);
            }
            Ok(true)
        }
        Command::WorkspaceSetTarget(_)
        | Command::ProjectSetTarget(_)
        | Command::ProjectSetDiscussionTarget(_)
        | Command::ThreadSetTarget(_)
        | Command::ProjectSetVmNetwork(_)
        | Command::ThreadSetVmNetwork(_)
        | Command::NodeVmConfigure(_)
        | Command::NodeVmStop(_) => Ok(super::containment::kept_for_caller(ctx, row)?.is_none()),
        // Any role's target is where threads run too
        // (`targets::effective_target` falls back to it), its own or ones
        // that carry its word: never set nor emptied on the word from a
        // thread that runs isolated.
        Command::RoleUpdate(a) if a.target.is_some() || a.clear.contains(&RoleField::Target) => {
            Ok(super::containment::kept_for_caller(ctx, row)?.is_none())
        }
        // Turning "Other machines and sandboxes" back on (setting
        // `proxy_allowed: true`, or clearing it back to default-on) over an
        // owner's explicit off (`proxy_allowed == Some(false)`) is always
        // asked of the owner, never silently flipped on a turn's direct
        // word (whether via `ask_to_reach` or a direct `integration.update`).
        Command::IntegrationUpdate(a) if a.proxy_allowed == Some(true) || a.clear.contains(&IntegrationConnectionField::ProxyAllowed) => {
            Ok(ctx.get::<IntegrationConnectionRow>(a.connection.as_str())?.is_none_or(|c| c.proxy_allowed != Some(false)))
        }
        _ => Ok(true),
    }
}

/// Whether a thread's setting adds a standing approval, changes one, or
/// puts another rule in one's place: always the member's own to say, in
/// Inbox, whatever the turn. What the command says alone
/// (`pill_proto::sets_standing_rule`), and what the rules it names are.
pub(crate) fn names_standing_rule(ctx: &Ctx, command: &Command) -> R<bool> {
    Ok(pill_proto::sets_standing_rule(command) || standing_named(ctx, command)?.iter().any(|rule| rule.standing().is_some()))
}

/// Whether the standing approval [`names_standing_rule`] finds is one for
/// remote commands (`remote::is_key`), as it is or would be.
fn names_remote_rule(ctx: &Ctx, command: &Command) -> R<bool> {
    let becomes = match command {
        Command::RuleAdd(RuleAdd { kind: RuleKind::Standing { standing }, .. }) | Command::RuleEdit(RuleEdit { standing: Some(standing), .. }) => super::remote::is_key(&standing.gate),
        _ => false,
    };
    Ok(becomes || standing_named(ctx, command)?.iter().any(|rule| rule.standing().is_some_and(|s| super::remote::is_key(&s.gate))))
}

/// The rules a `rule.add` replaces, or the one a `rule.edit` changes.
fn standing_named(ctx: &Ctx, command: &Command) -> R<Vec<Rule>> {
    let named: Vec<&RuleId> = match command {
        Command::RuleAdd(a) => a.replaces.iter().collect(),
        Command::RuleEdit(a) => vec![&a.rule],
        _ => Vec::new(),
    };
    let mut rules = Vec::new();
    for id in named {
        rules.extend(ctx.get::<Rule>(id.as_str())?);
    }
    Ok(rules)
}

/// Whether a setting would have threads ask the member less than they do:
/// the workspace's approvals lowered, a role's (its own, else the
/// workspace's), a new role made to ask less than the workspace says, or a
/// role that only reads let write. One that has them ask more, or as much,
/// is not.
fn asks_less(ctx: &Ctx, command: &Command) -> R<bool> {
    use super::direct::role_asks_first;
    Ok(match command {
        Command::WorkspaceSetAsksFirst(a) => a.asks_first.level() < role_asks_first(ctx, None)?.level(),
        Command::RoleCreate(a) => match a.asks_first {
            Some(own) => own.level() < role_asks_first(ctx, None)?.level(),
            None => false,
        },
        Command::RoleUpdate(a) => {
            let (was, will) = super::setup::role_update_checked(ctx, a)?;
            role_asks_first(ctx, Some(&will))?.level() < role_asks_first(ctx, Some(&was))?.level() || (was.reads_only && !will.reads_only)
        }
        _ => false,
    })
}

/// Whether a setting's refusal lists what still uses the row it is to
/// remove (or a place it is to make the hub's), read across every wall as
/// the member is told it: the items and routines that need it
/// (`wait::not_needed`), and the projects, roles, channels, contacts and
/// routines that name it. Not a role's removal, weighed as the thread first
/// ([`proposal_checked`]), nor `reach.set`, which names each use by the
/// thread's sight itself (`reach::InTheWay`).
fn lists_its_uses(command: &Command) -> bool {
    matches!(
        command,
        Command::AccountRemove(_)
            | Command::ApiProviderRemove(_)
            | Command::ProviderRemove(_)
            | Command::GitAccountRemove(_)
            | Command::ConnectionRemove(_)
            | Command::ChannelRemove(_)
            | Command::PluginRemove(_)
            | Command::HarnessRemove(_)
            | Command::PlaceRemove(_)
            | Command::PlaceUpdate(_)
            | Command::ResourceRemove(_)
    )
}

/// A place a thread removes itself, on nobody's word: one it is not told of
/// is refused as one that is not there. (Whether it sees a resource is
/// [`resource_rows_seen`]'s to say.)
fn removal_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    match command {
        Command::PlaceRemove(a) => Viewer::thread(ctx, row)?.place_seen(ctx, &a.place),
        _ => Ok(()),
    }
}

/// A thread's own `place.remove` or `resource.remove`, which anyone may send,
/// so it reaches its reducer as the thread and not through [`by_thread`]: a
/// row still in use, which the reducer would refuse listing or counting its
/// uses, is refused as [`told_to_thread`] says such a refusal. Not weighed as
/// the member says yes to one asked of him ([`asked_again`]): the removal is
/// then his, and he is told what holds it up, the ask left open.
fn removal_told(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    let used = match command {
        Command::PlaceRemove(a) => {
            let running = ctx.count(RowKind::Thread, "place = ? AND state = 'running'", &[rusqlite::types::Value::Text(a.place.to_string())])?;
            running > 0 || !super::wait::waiting_on(ctx, &Needs::Place { place: a.place.clone() })?.is_empty() || !super::place_refs::blocked(ctx, &a.place)?.is_empty()
        }
        Command::ResourceRemove(a) => ctx.get::<Resource>(a.resource.as_str())?.is_some_and(|resource| !resource.holders.is_empty()),
        _ => false,
    };
    if used && !sees_every_use(ctx, row)? {
        return conflict(USES_UNTOLD);
    }
    Ok(())
}

/// What a thread is told where [`lists_its_uses`] would list what it does
/// not see: the same whatever that is, and whether or not any of it is.
pub(crate) const USES_UNTOLD: &str = "it was not done: something may still use it, or it is one that stays, and this thread is not told which. The member is told why in Settings";

/// Whether `row`'s thread sees all that a refusal of [`lists_its_uses`]
/// could name or count: every project (so every wall), every thread not
/// archived (one of the assistant's conversations is held from work), every
/// contact, and every item and routine that waits on something or, of
/// routines, reads through a connection or runs a program. Never a contact's
/// conversation.
fn sees_every_use(ctx: &Ctx, row: &Thread) -> R<bool> {
    if row.contact_conversation() {
        return Ok(false);
    }
    let viewer = Viewer::thread(ctx, row)?;
    for project in ctx.list::<Project>("1", &[])? {
        if !viewer.sees_project(ctx, &project.id)? {
            return Ok(false);
        }
    }
    for contact in ctx.list::<Contact>("1", &[])? {
        if !viewer.sees_contact(ctx, &contact)? {
            return Ok(false);
        }
    }
    for item in ctx.list::<Item>("1", &[])?.iter().filter(|item| item.state.owed() && !item.waits_on.is_empty()) {
        if !viewer.sees_item(ctx, item)? {
            return Ok(false);
        }
    }
    for routine in ctx.list::<Routine>("1", &[])?.iter().filter(|r| !r.waits_on.is_empty() || r.reads.is_some() || r.runs_scripts()) {
        if !viewer.sees_routine(ctx, routine)? {
            return Ok(false);
        }
    }
    for thread in ctx.list::<Thread>("state != 'archived'", &[])? {
        if !viewer.sees_other(ctx, &thread)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// How a thread's setting applied as the member (on their direct word, on a
/// turn they started, or on the owner's assistant thread's answer) came out,
/// as the thread is told it: a refusal that lists what uses a row
/// ([`lists_its_uses`]) in its own words only to a thread that sees all of
/// it, else as [`USES_UNTOLD`]; one of a sandbox provider's change only of a
/// provider it reaches ([`super::places::update_refusal_told`]).
fn told_to_thread(ctx: &Ctx, row: &Thread, command: &Command, out: R<Output>) -> R<Output> {
    match out {
        Err(Stop::No(Rejected::Conflict { .. })) if lists_its_uses(command) && !sees_every_use(ctx, row)? => conflict(USES_UNTOLD),
        Err(Stop::No(why @ (Rejected::Invalid { .. } | Rejected::Conflict { .. }))) => match command {
            Command::SandboxProviderUpdate(a) => no(super::places::update_refusal_told(ctx, &super::reach::reaching(ctx, row)?, a, why)?),
            _ => no(why),
        },
        out => out,
    }
}

/// How a setting made on a yes came out, as whoever said it is told: the
/// member as it is, the owner's assistant thread answering for the member
/// ([`Ctx::read_by`]) as [`told_to_thread`] has it.
fn told_to_answerer(ctx: &Ctx, command: &Command, out: R<Output>) -> R<Output> {
    let Some(thread) = &ctx.read_by else { return out };
    told_to_thread(ctx, &ctx.need(thread.as_str())?, command, out)
}

/// A thread's setting applied at once as the member whose direct word its
/// turn acts on (`auth`): his authority, never a routine's, with a
/// `setting.changed` line saying which thread, who asked, the thread he
/// asked in and how far down the word was carried.
fn apply_directed(ctx: &mut Ctx, row: &Thread, thread: &ThreadId, command: &Command, auth: DirectAuth) -> R<Output> {
    let by = std::mem::replace(&mut ctx.actor, Actor::Member { member: auth.member.clone() });
    let directed = ctx.directed.replace((thread.clone(), auth.clone()));
    let out = super::run(ctx, command);
    ctx.actor = by;
    ctx.directed = directed;
    let out = told_to_thread(ctx, row, command, out);
    if out.is_ok() {
        ctx.emit(
            EventKind::SettingChanged,
            ctx::row_ref(row),
            json!({ "command": command.name(), "by": Actor::Thread { thread: thread.clone() }, "role": row.role, "asked_by": auth.member, "thread": thread, "ask": null, "directed": true, "root_thread": auth.root_thread, "lineage_depth": auth.depth }),
        );
    }
    out
}

/// A thread started on another machine, or moved onto one
/// (`remote::moves_threads`), by `thread`, whose approvals ask everything
/// first: tried whole in a step of its own, so what the record would refuse
/// is refused now and never asked; where it puts nothing on another machine
/// ([`super::remote::crossing`]), or leaves one moved between projects or
/// unpinned where it was ([`super::remote::stays`],
/// [`super::remote::stays_unpinned`]), it stands. Else it is undone, and the
/// member asked, before anything of it is there: his yes does it as the
/// thread, every wall weighed again ([`apply_moved`]). The member's direct
/// word and a standing approval never carry it. A thread moved into another
/// project is asked about for the threads under it too, though it stays where
/// it was itself ([`super::remote::Helpers`]), and the ask says which.
fn exec_by_thread(ctx: &mut Ctx, thread: &ThreadId, command: &Command) -> R<Output> {
    let row: Thread = ctx.need(thread.as_str())?;
    let before = match super::remote::moved_thread(command) {
        Some(moved) => ctx.get::<Thread>(moved.as_str())?,
        None => None,
    };
    // Those under it, as each stands before the step.
    let helpers = match command {
        Command::ThreadMove(a) => Some(super::remote::Helpers::under(ctx, &a.thread)?),
        _ => None,
    };
    let mark = crate::hub::Mark::take(ctx)?;
    let out = match super::run(ctx, command) {
        Ok(out) => out,
        Err(why) => {
            mark.undo(ctx)?;
            return Err(why);
        }
    };
    let after = match (&out, super::remote::moved_thread(command)) {
        (Output::Skipped { .. }, _) => None,
        (_, Some(moved)) => ctx.get::<Thread>(moved.as_str())?,
        (Output::Created { row }, None) => ctx.get::<Thread>(&row.id)?,
        _ => None,
    };
    let unpins = matches!(command, Command::ThreadPinPlace(a) if a.place.is_none());
    let onto = match (&before, &after) {
        // Moved between projects, or unpinned, and going on where it was: no
        // move to ask about, though the step above held it to the walls there.
        (Some(before), Some(after)) if matches!(command, Command::ThreadMove(_)) && super::remote::stays(ctx, before, after)? => None,
        (Some(before), Some(after)) if unpins && super::remote::stays_unpinned(ctx, before, after)? => None,
        (before, Some(after)) => super::remote::crossing(ctx, &row, before.as_ref(), after)?,
        (_, None) => None,
    };
    let under = helpers.map(|helpers| helpers.crossing(ctx)).transpose()?.unwrap_or_default();
    if onto.is_none() && under.is_empty() {
        mark.keep(ctx)?;
        return Ok(out);
    }
    mark.undo(ctx)?;
    // The one machine all of it goes to, else none named. What is let go to
    // wait for one goes to none yet, and is said so.
    let mut all = onto.iter().chain(under.iter().map(|(_, onto)| onto));
    let first = all.next();
    let same = first.filter(|first| all.all(|other| other == *first));
    let machine = match same {
        Some(onto) => onto_text(ctx, onto)?,
        None => ONE_OF_YOURS.to_owned(),
    };
    let machine = machine.as_str();
    let waits = |onto: &super::remote::Onto| *onto == super::remote::Onto::Waits;
    let all_wait = same.is_some_and(waits);
    let some_wait = onto.iter().chain(under.iter().map(|(_, onto)| onto)).any(waits);
    // How the title ends, for what moves itself, and for what a move brings along.
    let (to, on) = match (all_wait, some_wait) {
        (true, _) => (" to wait for a machine".to_owned(), None),
        (false, true) => (String::new(), Some(String::new())),
        (false, false) => (format!(" to {machine}"), Some(format!(" on {machine}"))),
    };
    let brings = |who: &str| match &on {
        None => format!("which leaves {who} waiting for a machine"),
        Some(on) if on.is_empty() => format!("which moves {who} too"),
        Some(on) => format!("which puts {who}{on}"),
    };
    let (title, was, will) = match (command, &before) {
        (Command::ThreadCreate(a), _) => {
            let opens = a.first_message.as_deref().map(str::trim).filter(|text| !text.is_empty());
            (format!("Start a thread on {machine}"), String::new(), std::iter::once(a.title.trim()).chain(opens).collect::<Vec<_>>().join("\n"))
        }
        (Command::DiscussionCreate(a), _) => (format!("Open a discussion on {machine}"), String::new(), [a.title.trim(), a.first_message.trim()].join("\n")),
        (_, Some(moved)) => {
            let named = on_one_line(&super::assistant::title_for(ctx.conn, &Actor::Hub, moved)?);
            let named = if named.is_empty() { "this thread" } else { named.as_str() };
            match (&onto, under.as_slice()) {
                (Some(onto), []) => (format!("Move {named}{to}"), runs_text(ctx, moved)?, then_text(ctx, onto, true)?),
                (None, [(helper, onto)]) => {
                    let title = format!("Move {named}, {}", brings(&helper_text(ctx, helper)?));
                    // Where one it does not see runs is not told it either.
                    let was = if super::run::actor_sees_thread(ctx, helper)? { runs_text(ctx, helper)? } else { RUNS_NOW.to_owned() };
                    (title, was, then_text(ctx, onto, true)?)
                }
                (moves, _) => {
                    let title = match moves {
                        Some(_) => format!("Move {named} and {} under it{to}", counted(under.len())),
                        None => format!("Move {named}, {}", brings(&format!("{} under it", counted(under.len())))),
                    };
                    let mut lines = Vec::new();
                    if let Some(onto) = moves {
                        lines.push(format!("{named}: {}", then_text(ctx, onto, false)?));
                    }
                    for (helper, onto) in under.iter().take(HELPERS_NAMED) {
                        lines.push(format!("{}: {}", helper_text(ctx, helper)?, then_text(ctx, onto, false)?));
                    }
                    if let Some(more) = under.len().checked_sub(HELPERS_NAMED).filter(|more| *more > 0) {
                        lines.push(format!("and {more} more"));
                    }
                    (title, String::new(), lines.join("\n"))
                }
            }
        }
        _ => return invalid("there is no such thread to move"),
    };
    use super::native_ask_blocks::Shown;
    let blocks = super::native_ask_blocks::setting(command, &Shown::Text { before: was.clone(), after: will.clone() }, &[], Some(machine), None, None);
    let part = NewPart {
        id: None,
        spec: PartSpec::Change { of: Some(ChangeOf::Setting { command: Box::new(command.clone()) }), before: was, after: will },
        required: true,
        recommended: None,
        on: None,
        blocks,
        when: None,
    };
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title,
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: Default::default(),
        blocks: Vec::new(),
    };
    let out = super::ask::raise_checked(ctx, &raise)?;
    if let Output::Raised { ask } = &out {
        ctx.emit(
            EventKind::SettingAsked,
            ctx::row_ref(&row),
            json!({ "command": command.name(), "by": Actor::Thread { thread: thread.clone() }, "role": row.role, "ask": ask.id }),
        );
    }
    Ok(out)
}

/// The most threads under a moved one its ask names, one line each.
const HELPERS_NAMED: usize = 8;

/// Where a thread runs now, to one not told where.
const RUNS_NOW: &str = "Where it runs now";

/// A machine an ask names to no thread that is not told of it.
const ONE_OF_YOURS: &str = "one of your machines";

fn counted(threads: usize) -> String {
    if threads == 1 { "1 thread".to_owned() } else { format!("{threads} threads") }
}

/// Where a thread would be put, in the words of the ask: the machine named
/// only to a thread told of it (`plain::machine_name`: a discussion's may be
/// one it is not).
fn onto_text(ctx: &Ctx, onto: &super::remote::Onto) -> R<String> {
    let name = match onto {
        super::remote::Onto::Machine(node) => super::plain::machine_name(ctx, node.as_str(), false, super::plain::sight_of(ctx)?.as_ref())?,
        super::remote::Onto::Any | super::remote::Onto::Waits => None,
    };
    Ok(name.unwrap_or_else(|| ONE_OF_YOURS.to_owned()))
}

/// Where a thread would run then, in the words of the ask: on the machine it is
/// put on, or on none until one reaches it. By itself, or (`alone` false) after
/// its name.
fn then_text(ctx: &Ctx, onto: &super::remote::Onto, alone: bool) -> R<String> {
    Ok(match (onto, alone) {
        (super::remote::Onto::Waits, true) => "Waiting for a machine that can take it".to_owned(),
        (super::remote::Onto::Waits, false) => "waiting for a machine that can take it".to_owned(),
        (onto, true) => format!("On {}, directly", onto_text(ctx, onto)?),
        (onto, false) => format!("on {}, directly", onto_text(ctx, onto)?),
    })
}

/// Where `moved` runs now, in the words of the ask: nothing of a machine or
/// server the asking thread is not told of (`plain::machine_name`, an Isolated
/// VM's by the VM's own reach), not even that it runs on one.
fn runs_text(ctx: &Ctx, moved: &Thread) -> R<String> {
    let now = super::targets::effective_target(ctx, moved)?;
    if let Some((node, isolated)) = now.as_ref().and_then(|target| Some((target.node()?, target.isolated()))) {
        if super::plain::machine_name(ctx, node.as_str(), isolated, super::plain::sight_of(ctx)?.as_ref())?.is_none() {
            return Ok(RUNS_NOW.to_owned());
        }
    }
    target_text(ctx, now.as_ref())
}

/// A thread under a moved one, in the words of the ask: by its title only
/// where the asking thread sees it.
fn helper_text(ctx: &Ctx, helper: &Thread) -> R<String> {
    let title = on_one_line(&super::assistant::title_for(ctx.conn, &Actor::Hub, helper)?);
    Ok(if title.is_empty() || !super::run::actor_sees_thread(ctx, helper)? { "a thread under it".to_owned() } else { title })
}

/// A thread's title in the words of an ask that names each on a line of its
/// own: on one line, with nothing that would hide or reorder what the member
/// reads ([`super::remote::odd_char`]), so no title adds a line he would take
/// for the hub's.
fn on_one_line(title: &str) -> String {
    let breaks = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let shown: String = title.chars().map(|c| if breaks(c) { ' ' } else { c }).filter(|c| !super::remote::odd_char(*c)).collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The member's yes to a thread started on another machine or moved onto
/// one ([`exec_by_thread`]): done as the thread that asked, so all it holds
/// a thread to is weighed now, the gate of the machine
/// (`remote::check_exec_target`) with it, whatever changed while the ask was
/// open. What the record refuses is undone whole and said why. The row it
/// made, for one it started.
fn apply_moved(ctx: &mut Ctx, asker: &ThreadId, command: &Command) -> R<Result<Option<RowRef>, Rejected>> {
    let mark = crate::hub::Mark::take(ctx)?;
    let by = std::mem::replace(&mut ctx.actor, Actor::Thread { thread: asker.clone() });
    let out = super::run(ctx, command);
    ctx.actor = by;
    match out {
        Ok(out) => {
            mark.keep(ctx)?;
            Ok(Ok(match out {
                Output::Created { row } => Some(row),
                _ => None,
            }))
        }
        Err(Stop::No(why)) => {
            mark.undo(ctx)?;
            Ok(Err(why))
        }
        Err(other) => {
            mark.undo(ctx)?;
            Err(other)
        }
    }
}

pub(crate) fn by_thread(ctx: &mut Ctx, command: &Command) -> R<Output> {
    let Actor::Thread { thread } = ctx.actor.clone() else {
        return super::run(ctx, command);
    };
    if asks_to_move(ctx, command)? {
        return exec_by_thread(ctx, &thread, command);
    }
    // A secret the member must enter is asked of him, whoever's word the
    // turn acts on ([`asks_for_secret`]).
    let enters_secret = asks_for_secret(command);
    // A key account a thread adds names the secret the member kept for it.
    // Naming none, the member is asked for the key, kept under the
    // account's name, with the account.
    let mut command = command.clone();
    let mut secret = None;
    if let Command::AccountAdd(add) = &mut command {
        if add.kind == AccountKind::Key && add.credential.trim().is_empty() {
            add.credential = format!("{}{}", pill_proto::ask::ACCOUNT_CREDENTIAL_PREFIX, add.name.trim());
            // The name it is kept under reads as the hub's check of an
            // account's credential would have it (`account_credential_ok`):
            // refused for the account's name. A blank name is refused as
            // one, below.
            if !add.name.trim().is_empty() && !pill_proto::ask::account_credential_name_ok(&add.credential) {
                return invalid(pill_proto::ask::account_name_as_credential_refused());
            }
            secret = Some((add.name.trim().to_owned(), add.credential.clone()));
        }
    }
    if let Command::GitAccountAdd(add) = &mut command {
        let host = match (add.host.trim(), add.forge.host()) {
            ("", Some(own)) => own.to_owned(),
            (given, _) => given.to_owned(),
        };
        if let GitSignIn::App { secret_ref, .. } = &mut add.sign_in {
            if secret_ref.trim().is_empty() {
                let name = format!("{}@{host}", add.login.trim());
                *secret_ref = format!("git:{name}");
                secret = Some((name, secret_ref.clone()));
            }
        }
    }
    // A profile's secret a thread asks to keep, naming no secret the hub
    // keeps: the member is asked for it in the same ask (a `secret` part),
    // kept under a name made from the profile and the field, and that name
    // is what his yes sends on to the profile's machine.
    let mut secret_asked = None;
    if let Command::IntegrationProfileSecretSet(set) = &mut command {
        if set.secret_ref.trim().is_empty() {
            set.secret_ref = integration_secret_name(ctx.rev.0, &set.field);
            secret_asked = Some((set.integration_id.trim().to_owned(), profile_said(ctx, &set.profile_id)?, set.field.trim().to_owned(), set.secret_ref.clone()));
        }
    }
    // An API provider a thread adds names its key by a kept secret
    // (`secret_ref`). Naming none, the member is asked to paste the key with
    // the change, in a `secret` part kept under a name made here: his yes
    // to both sends the add again as him, naming it, and the hub reads the
    // key from its store (TP-3). The key's value never reaches the record.
    let mut key_part = None;
    if let Command::ApiProviderAdd(add) = &mut command {
        // What the member's yes would refuse is refused now, so no key is
        // ever asked for an add that cannot be made (Review 1 P1-1).
        if let Err(why) = pill_proto::api::resolve(add.preset, add.base_url.as_deref(), add.wire) {
            return invalid(why);
        }
        if add.name.trim().is_empty() {
            return invalid("an API provider is named");
        }
        if ctx.get::<Account>(add.name.trim())?.is_some() {
            return no(Rejected::Exists { row: RowRef::new(RowKind::Account, add.name.trim()) });
        }
        if add.secret_ref.as_deref().is_none_or(|name| name.trim().is_empty()) {
            // Kept by the hub alone under a name of this ask's own
            // (`pill_proto::api::KEY_STAGING_PREFIX`, which no job,
            // routine, `secret_ref` or check reaches), and let go once the
            // ask is done with, however it ends.
            let name = provider_key_staging_name(ctx);
            add.secret_ref = Some(name.clone());
            key_part = Some(PartSpec::Secret {
                name,
                what: format!("The API key for the provider `{}`: kept by the hub alone, never shown to any thread, and let go once this ask is done", add.name.trim()),
                service: String::new(),
                setup_url: String::new(),
                env: String::new(),
                scope: None,
                secret_kind: None,
                label: None,
                fields: Vec::new(),
            });
        }
    }
    // A device's push registration is the hub's to keep: asked with one,
    // the member's yes would always refuse it (Review 1 note).
    if let Command::DeviceSetPushMeta(a) = &command {
        if a.meta.is_some() {
            return invalid("a push registration is kept by the hub as the device registers: send `enabled` or `clear`");
        }
    }
    // A thread asking to read more files that names no thread asks for
    // itself: the ask names it, and the member's yes lets it read them.
    if let Command::ThreadAllowPaths(a) = &mut command {
        a.thread.get_or_insert_with(|| thread.clone());
    }
    // A server a thread attaches is its own project's: the thread it is
    // for is always the caller, whatever it said.
    if let Command::AgentNodeAttach(a) = &mut command {
        a.thread = Some(thread.clone());
    }
    let command = &command;
    // A thread the record does not know has nobody's authority to ask with.
    let Some(row) = ctx.get::<Thread>(thread.as_str())? else {
        return no(Rejected::MembersOnly {
            command: command.name().to_owned(),
        });
    };
    // A machine it names that it is not told of is refused as one not there,
    // ahead of all else: neither asked, nor done on the member's direct word
    // below. Keep in step with `asked_rows_seen`.
    machines_seen(ctx, &row, command)?;
    // A setting about a thread or a project the caller may not see (one
    // across a sealed compartment, either way) is refused as one about
    // nothing: it is neither done nor asked, and tells nothing of it.
    let mine = super::reach::reaching(ctx, &row)?;
    // Keep in step with `asked_rows_seen`, which makes this check again,
    // as the thread, on the member's yes.
    if let Some(target) = thread_of(command) {
        let seen = match ctx.get::<Thread>(target.as_str())? {
            Some(other) => other.id == row.id || sees_thread(&mine, &super::reach::reaching(ctx, &other)?),
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound {
                row: RowRef::new(RowKind::Thread, target.to_string()),
            });
        }
    }
    // Only once the thread it names is one the caller may see: what the
    // member's yes would refuse is refused now, and what it would change
    // nothing by is skipped, so neither is asked.
    if let Command::ThreadAllowPaths(a) = command {
        // The machine it names first, so none sealed off from it, revoked
        // or not there tells itself apart. Keep in step with
        // `asked_rows_seen`.
        super::folder_access::seen(ctx, &row, command)?;
        let target: Thread = ctx.need(a.thread.as_ref().unwrap_or(&thread).as_str())?;
        if let super::run::AllowPathsPlan::Held(reason) = super::run::allow_paths_plan(ctx, &target, a)? {
            return Ok(Output::Skipped { reason });
        }
    }
    // A View's folders the same: the machine first, then the View and its
    // project, as any row it names, and only then (below) what the owner's
    // yes would refuse or change nothing by. Keep in step with
    // `asked_rows_seen`.
    if matches!(command, Command::SidebarPageAllowPaths(_)) {
        super::folder_access::seen(ctx, &row, command)?;
    }
    // A row it names by its id that is not there is refused now, never
    // asked about: the same answer as for one across a sealed compartment.
    // Keep in step with `asked_rows_seen`, which makes this check again,
    // as the thread, on the member's yes.
    let named = named_row(ctx, command)?;
    if let Some(named) = &named {
        if !named.found || !home_view_seen(ctx, &row, named)? {
            return no(Rejected::NotFound { row: named.row.clone() });
        }
        for project in &named.projects {
            if (row.project.as_ref() != Some(project) || straddles(&mine))
                && !sees_thread(&mine, &super::reach::of_work(ctx, Some(project))?)
            {
                return no(Rejected::NotFound { row: named.row.clone() });
            }
        }
    }
    if let Command::SidebarPageAllowPaths(a) = command {
        if let Some(reason) = super::sidebar_page::allow_paths_held(ctx, a)? {
            return Ok(Output::Skipped { reason });
        }
    }
    targets_seen(ctx, &row, command)?;
    // A machine's remote commands: the machine one the thread reaches,
    // from a thread that may ask for them. Keep in step with
    // `asked_rows_seen`.
    if let Command::NodeRemoteCommandsConfigure(a) = command {
        super::remote::configure_seen(ctx, &row, a)?;
    }
    // Folder access: a machine it names, one the thread reaches. Keep in
    // step with `asked_rows_seen`.
    super::folder_access::seen(ctx, &row, command)?;
    // Keep in step with `asked_rows_seen`, which makes this check again,
    // as the thread, on the member's yes.
    let project = project_in(ctx, command)?;
    if let Some(project) = &project {
        let seen = ctx.get::<Project>(project.as_str())?.is_some()
            && sees_thread(&mine, &super::reach::of_work(ctx, Some(project))?);
        if !seen && !matches!(command, Command::ProjectCreate(_)) {
            // Named through a row of its own, the row is what is not there.
            let row = match (project_of(command), &named) {
                (None, Some(named)) => named.row.clone(),
                _ => RowRef::new(RowKind::Project, project.to_string()),
            };
            return no(Rejected::NotFound { row });
        }
    }
    // The asks a rule answers are withdrawn on the member's yes, as his:
    // a thread asks him only for a rule answering what it may withdraw
    // itself, never another's ask smuggled under "Add a rule".
    if let Command::RuleAdd(a) = command {
        let thread_own = (matches!(a.kind, RuleKind::Way) && a.origin.as_ref().is_none_or(|o| o.thread.is_some())).then_some(&thread);
        super::rule::check_answers(ctx, &a.answers, thread_own)?;
    }
    // The ask rules that follow (`always_ask`, and
    // `TURN_APPLIES_AT_WORKSPACE` outside a project) govern a turn without
    // `DirectAuth`; a turn on the member's direct word (`15a35edd89`) takes
    // `directed` / `apply_directed` below instead. The sight, sealed-wall
    // and missing-row refusals below hold on every turn.
    //
    // A plugin's install or update approves what it may reach: the member
    // sees the permissions in an ask.
    // So does what a node runs every harness with (its skills and MCP
    // servers), moving the hub, and switching off the node on the hub's
    // machine: each changes what runs where for every thread. So does
    // pinning or unpinning a wiki page: a pinned page is an agreed
    // decision, and only the member makes or unmakes one. Outside a
    // project, only what `TURN_APPLIES_AT_WORKSPACE` names is ever applied
    // by a thread, and only by one wholly outside every sealed compartment;
    // what names a secret, sends to an address of its own or lets someone
    // in (a provider, the decision model, a Git account, a channel's
    // secrets and lines) is asked even so, wherever the thread is.
    //
    // A workspace setting that names a resource by its id is checked
    // against what that resource serves: one whose reach does not cover
    // the thread is never applied by it (turning off, capping or removing
    // an account, a place, a connection, a Git account or a line another
    // project's work uses is that work's member's to say), and one the
    // thread is not told of ([`reach_seen`]: kept for a sealed compartment
    // it is outside, or, from sealed work or a straddler, any it does not
    // cover) is refused as one about nothing, never asked about.
    //
    // One that is not there is refused the same way, never asked about: a
    // missing row and a sealed one read alike, so neither is told apart.
    let mut uncovered = false;
    // One it does not cover that is kept for a sealed compartment: never
    // the thread's to change, even on the member's direct word.
    let mut uncovered_sealed = false;
    // Keep in step with `asked_rows_seen`, which makes this check again,
    // as the thread, on the member's yes.
    if let Some(target) = reach_target_of(command) {
        let (_, reach) = super::reach::reach_of(ctx, &target)?;
        if !reach_seen(ctx, &mine, &reach)? {
            return no(Rejected::NotFound { row: target.row() });
        }
        if !mine.covers(&reach) {
            uncovered = true;
            uncovered_sealed = names_sealed(ctx, &reach)?;
        }
    }
    // A contact tied to projects is theirs: from a thread in none of them
    // it is asked of the member.
    if let Some(named) = named.as_ref().filter(|n| n.row.kind == RowKind::Contact) {
        if !named.projects.is_empty() && !row.project.as_ref().is_some_and(|own| named.projects.contains(own)) {
            uncovered = true;
        }
    }
    // A routine turned on or off that already is so is skipped, never
    // asked about; a routine's own thread turns it off itself (a one-shot
    // reminder that is done), unasked. Both after the checks above, so a
    // routine not there or sealed away is refused as about nothing.
    if let Command::RoutineTurnOn(a) | Command::RoutineTurnOff(a) = command {
        let on = matches!(command, Command::RoutineTurnOn(_));
        let routine: Routine = ctx.need(a.routine.as_str())?;
        if routine.state == if on { RoutineState::On } else { RoutineState::Off } {
            return Ok(Output::Skipped { reason: "it is already so".into() });
        }
        // An assistant routine only (a reminder): a project's routine is
        // still asked about, so what it reads never switches it off.
        let its_own = routine.assistant.is_some() && matches!(&row.origin, ThreadOrigin::Routine { routine, .. } if routine == &a.routine);
        if !on && its_own && !row.contact_conversation() {
            let out = super::routine::set_state(ctx, a, RoutineState::Off, EventKind::RoutineTurnedOff)?;
            ctx.emit(
                EventKind::SettingChanged,
                ctx::row_ref(&row),
                json!({ "command": command.name(), "by": Actor::Thread { thread: thread.clone() }, "role": row.role, "asked_by": null, "thread": thread, "ask": null }),
            );
            return Ok(out);
        }
    }
    // A sign-in a thread starts waits for the member; nothing is asked. It
    // comes after the checks above, so a thread never starts one on (or
    // learns of) an account kept for a sealed compartment.
    if let Command::AccountSignIn(a) = command {
        return sign_in(ctx, a);
    }
    // A server attached as an Agent-Managed node runs unasked only where its
    // integration profile lets its servers attach so; else it is asked, with
    // no digest kept in the ask: the member's yes mints its own token.
    let unminted;
    let command = match command {
        Command::AgentNodeAttach(a) => {
            if !uncovered && super::places::agent_node_unasked(ctx, a)? {
                return super::run(ctx, command);
            }
            let mut a = a.clone();
            a.digest.clear();
            unminted = Command::AgentNodeAttach(a);
            &unminted
        }
        other => other,
    };
    // A heavy job sent to a sandbox runs on no machine of the member's: it
    // runs unasked only when it does no more than the thread could do
    // itself (`job::sandbox_unasked_reason` says when), and is asked otherwise. It
    // is the thread's own, so the record keeps it as the thread's.
    // What holds a job that is asked, in a sandbox or on a machine, is kept
    // with its `setting.asked`, for the thread to read, and shown on its
    // ask: never which routine, place, provider or compartment it is.
    let mut job_why: Option<String> = None;
    if let Command::JobStart(a) = command {
        if let Some(sandbox) = &a.sandbox {
            job_why = if uncovered {
                Some("a named target, place, or sandbox provider is outside this thread's reach".to_owned())
            } else if !super::containment::allows(ctx, &row, command)? {
                // Never one that packs or unpacks on a machine the thread,
                // kept in a cloud sandbox, may not act on itself.
                Some("this thread runs in a cloud sandbox and cannot pack or unpack on that machine unasked".to_owned())
            } else {
                super::job::sandbox_unasked_reason(ctx, &row, a, sandbox)?
            };
            if job_why.is_none() {
                return super::run(ctx, command);
            }
        }
        // A job that touches a machine (on one, its own or another, or a
        // sandbox's that sends a folder from it or brings files back) is
        // weighed as the thread that calls first (`job::checked`: a caller
        // or a thread in an Isolated VM, then the walls of
        // `remote::target`: a contact's conversation, a reader, reach),
        // before any way below runs it as the member (his turn, his
        // direct instruction, a standing approval, his yes), whose own
        // start weighs no caller.
        if a.sandbox.as_ref().is_none_or(JobSandbox::on_machine) {
            super::job::checked(ctx, a)?;
        }
    }
    // A role's change: every row it names that the thread may not see (an
    // outcome, a place or a connection of a sealed compartment it is
    // outside) is refused as one not there; then what the member's yes
    // would refuse is refused now, never asked; one that would change
    // nothing is skipped. What is kept, and asked, is only what changes:
    // a field restated as it is never puts back, on a yes given later,
    // what the member changed since. Left with nothing that is the
    // member's, it is the thread's own to make, as any such change is.
    let role_change = match command {
        Command::RoleUpdate(a) => {
            // Keep in step with `asked_rows_seen`, which makes this check
            // again, as the thread, on the member's yes.
            role_rows_seen(ctx, &row, &mine, a)?;
            let (was, will) = super::setup::role_update_checked(ctx, a)?;
            if super::plain::role_changes(&was, &will).is_empty() {
                return Ok(Output::Skipped { reason: "it is already so".into() });
            }
            let only = Command::RoleUpdate(super::setup::role_update_between(&was, &will));
            if !routes_through(ctx, &only)? {
                return super::run(ctx, &only);
            }
            Some((was, will, only))
        }
        _ => None,
    };
    let command = match &role_change {
        Some((_, _, only)) => only,
        None => command,
    };
    // What the member's yes would refuse for the proposal's own fields (an
    // empty name or text, a new role that would not run) is refused now,
    // never asked; the rows a new role names are checked first as a role's
    // change's are, so the answer never tells a sealed row from a missing
    // one.
    // The member's direct instruction the turn acts on, where it may
    // apply this setting at once ([`direct_applies`]): never one of the
    // hard floor, nor one naming a secret the member must enter.
    let each_command = asks_each_command(ctx, &row, command)?;
    // Asked first, he is asked: under any approvals but *nothing* neither
    // his direct word (`effective_direct_auth`) nor his turn applies it.
    let unasked = super::direct::asks_first(ctx, &row)? == AsksFirst::Nothing;
    // What his word does not carry ([`directed_allows`]) his turn does not
    // either: it is asked below (`always_ask`), never applied in scope.
    let carried = directed_allows(ctx, &row, command)?;
    // What the hub acts on first, and held off from at its door: a word
    // that came since (his steer, his yes to another ask) applies nothing
    // here, or the hub's part of it would never be done. He is asked, and
    // his yes has the hub act.
    let held_off = ctx.shown == pill_proto::Shown::HubHeldOff;
    let directed = if !enters_secret
        && !held_off
        && !each_command
        && secret.is_none()
        && secret_asked.is_none()
        && key_part.is_none()
        && !pill_proto::hard_floor_always_asked(command)
        && direct_applies(&row, &mine, project.as_ref(), uncovered, uncovered_sealed)
        && carried
    {
        super::direct::effective_direct_auth(ctx, &row)?
    } else {
        None
    };
    // A new project is never applied on his word (the hard floor), but the
    // word still lets the thread name what he said its team runs on: his
    // yes sees it.
    let on_his_word = directed.is_some() || (matches!(command, Command::ProjectCreate(_)) && super::direct::effective_direct_auth(ctx, &row)?.is_some());
    proposal_checked(ctx, &row, &mine, command, on_his_word)?;
    // A sandbox provider's Linux ceilings proposed as they are already:
    // skipped, never asked. Only of a provider the thread reaches; any other
    // is asked about, as one not there is.
    if let Command::SandboxProviderUpdate(a) = command {
        if super::places::linux_sizing_is_so(ctx, &mine, a)? {
            return Ok(Output::Skipped { reason: "it is set that way already".into() });
        }
    }
    // A Mac's Spotlight exclusions, the same.
    if let Command::NodeSpotlightConfigure(a) = command {
        if !super::spotlight::changes(ctx, a)? {
            return Ok(Output::Skipped { reason: "it is set that way already".into() });
        }
    }
    let at_workspace = project.is_none();
    let workspace_ok = pill_proto::turn_applies_at_workspace(command.name()) && !mine.sealed();
    // The hard floor (`pill_proto::hard_floor_always_asked`) is asked of
    // the member on his own turn too, never applied in scope as him: his
    // word moves no wall, and pairs nothing.
    let always_ask = always_asked(command)
        || pill_proto::hard_floor_always_asked(command)
        || !carried
        || held_off
        || !unasked
        || runs_new_code(ctx, command)?
        || sends_new_folders(ctx, command)?
        || sends_a_credential_elsewhere(ctx, command)?
        || playbook_asked(ctx, command)?
        || (at_workspace && !workspace_ok)
        || uncovered
        || each_command;
    // On the member's own turn alone: not one that let go of his word, nor
    // one a routine, a peer or a parent steered since, nor one that goes back
    // to the hub's local key alone.
    let asked_by = super::direct::members_own_turn(ctx, &row)?;
    let in_scope = match (&project, &row.project) {
        (Some(project), Some(own)) => project == own,
        (None, None) => true,
        _ => false,
    };
    if let (Some(member), true, None, false) = (asked_by, in_scope, &secret, always_ask) {
        // Applied as the member, but on a routine's run's doing were the
        // thread's one: everything it does says so (invariant 9). A turn a
        // routine steered, and a helper begun on a routine's turn, are no
        // turn of his own and are asked above; this holds should one pass.
        let mark = super::routine::routine_mark(ctx, &ctx.actor.clone())?;
        let acting_for = ctx.acting_for.clone();
        if acting_for.is_none() {
            ctx.acting_for = mark;
        }
        let by = std::mem::replace(
            &mut ctx.actor,
            Actor::Member {
                member: member.clone(),
            },
        );
        // The member's hand, the thread's eyes: a kept sandbox is read as
        // the thread running reads it, so none across a wall from it is told
        // it (`job::kept_caller`). Not `directed`: this turn carries no
        // word of his to what it starts, wakes nobody by it, and is held to
        // no more than it was.
        let in_turn = ctx.in_turn.replace(thread.clone());
        let out = super::run(ctx, command);
        ctx.in_turn = in_turn;
        ctx.actor = by;
        let out = told_to_thread(ctx, &row, command, out);
        // Its line too, still on the run's behalf: `acting_for` is put back
        // only after it, and before any refusal is passed on.
        if out.is_ok() {
            ctx.emit(
                EventKind::SettingChanged,
                ctx::row_ref(&row),
                json!({ "command": command.name(), "by": Actor::Thread { thread: thread.clone() }, "role": row.role, "asked_by": member, "thread": thread, "ask": null }),
            );
        }
        ctx.acting_for = acting_for;
        return out;
    }
    // On the member's direct instruction (his own message, or the same
    // request carried on), a setting he could apply himself is applied at
    // once as him, wherever the thread may reach it: weighed again first
    // as his yes would weigh it, as the thread.
    if let Some(auth) = directed {
        asked_rows_seen(ctx, &row, command)?;
        return apply_directed(ctx, &row, &thread, command, auth);
    }
    // The hub took it up already, on a word that no longer holds (his turn
    // ended meanwhile, or another steered it): refused, never asked, so no
    // ask waits for his yes to what is done and none is raised twice. Some
    // are done by then (a sandbox stopped), others only checked, and the
    // record cannot tell which: it says neither.
    if ctx.shown == pill_proto::Shown::HubActed {
        return no(Rejected::Conflict {
            reason: format!("the member's direct word no longer holds for `{}`: nothing was recorded, and he was not asked. The hub may already have done its part: check before sending it again, which asks him", command.name()),
        });
    }
    // A command on another machine, every wall passed (`job::checked`):
    // run unasked under a standing approval for that machine where one
    // covers it, else asked of the member under its key, so `always` on
    // his answer makes one.
    // A standing approval never covers what this turn may not reach
    // unasked (`uncovered`), as a sandbox job's own shortcut weighs it.
    let mut gate = None;
    let mut remote_node = None;
    if let Command::JobStart(a) = command {
        const EACH: &str = "approvals for this thread ask before every command on a machine";
        const BEYOND: &str = "a named target, place, or machine is outside what this thread reaches unasked";
        let (target, remote) = super::job::checked(ctx, a)?;
        if let Some(node) = remote {
            let why = if each_command {
                EACH
            } else if uncovered {
                BEYOND
            } else {
                // Its own blind retry of a job it just started, still
                // queued or running, is given that job back before the
                // approval's limits, which that very job may have used up,
                // are weighed: no second use, no ask, no refusal.
                let from_routine = super::routine::routine_mark(ctx, &ctx.actor.clone())?;
                if let Some(job) = super::job::blind_retry_match(ctx, a, &target, Some(&node.id), None, from_routine.as_ref(), false)? {
                    return Ok(super::created(&job));
                }
                match super::remote::cover_check(ctx, &row, &target, a, &node.id)? {
                    Ok(rule) => {
                        super::rule::used(ctx, &RuleUsed { rule: rule.id, thread: Some(thread.clone()), item: None, thing: None, reason: None })?;
                        return super::run(ctx, command);
                    }
                    Err(why) => why,
                }
            };
            job_why = Some(why.to_owned());
            // No `always` where no standing approval would carry it.
            gate = if each_command { None } else { super::remote::ask_gate(ctx, &row, a, &node.id)? };
            remote_node = Some(node.id);
        } else if a.sandbox.is_none() {
            // On the thread's own machine: what kept it from running on the
            // member's turn or his direct word, above.
            let why = if each_command {
                EACH
            } else if uncovered {
                BEYOND
            } else if !unasked {
                "approvals for this thread ask before running commands"
            } else if !carried {
                "this thread's containment requires approval before running commands on a machine"
            } else if held_off {
                "the hub requires approval before running this command"
            } else if super::routine::routine_mark(ctx, &ctx.actor.clone())?.is_some() {
                "this turn is running on behalf of a routine, so commands on a machine require approval"
            } else if super::direct::effective_direct_auth(ctx, &row)?.is_some() {
                "the member's direct instruction does not reach commands from this thread's scope"
            } else {
                "this turn is not acting on a direct instruction from the member"
            };
            job_why = Some(why.to_owned());
        }
        // Sent to run only if it is allowed already: whoever would be asked
        // (the member, or Hive for a sandbox's), nobody is. Refused with
        // what holds it, after every wall and every way it runs unasked, so
        // it is told no more, and let do no more, than one that asks.
        if a.if_allowed {
            let why = job_why.as_deref().unwrap_or("this command requires approval");
            return not_allowed(format!("approval required (skipped because `if_allowed: true`; no ask was raised): {}", why.trim_end_matches('.')));
        }
    }
    // A job asked of the member gets its id now, kept with the command in
    // the ask: his yes starts it under that id, and the thread that asked
    // is told it with his answer, so it can read what the job prints. The
    // record always mints it: an id the thread chose was refused already
    // (`guard`, `CHOSEN_ID_REFUSED`), so `a.id` is none here.
    // A remote command keeps its machine by id, however it was named (a
    // `place` on that machine alone too): what the member's yes starts,
    // and `always` on it (`remote::always_part`), name that machine.
    let minted;
    let command = match command {
        Command::JobStart(a) => {
            let mut a = a.clone();
            a.id = Some(ctx.new_id(RowKind::Job, &a.id)?);
            if remote_node.is_some() {
                a.node = remote_node;
            }
            minted = Command::JobStart(a);
            &minted
        }
        _ => command,
    };
    // A new project's team is asked with what it would run on, so the yes
    // makes roles ready to run, and the member may change either first.
    let staffed;
    let command = match command {
        Command::ProjectCreate(a) => {
            staffed = Command::ProjectCreate(super::project::staffed(ctx, a, Some(&row))?);
            &staffed
        }
        _ => command,
    };
    // A View's folders are asked of the machine's owner, whose yes alone
    // gives them, and kept in the ask as it shows them
    // (`sidebar_page::allow_paths_asked`).
    let mut to = None;
    let paths;
    let command = match command {
        Command::SidebarPageAllowPaths(a) => {
            let of = crate::sidebar_page::speaks_for(ctx.conn, &ctx.actor)?;
            let (asked, owner) = super::sidebar_page::allow_paths_asked(ctx, a, of.as_ref())?;
            to = Some(owner);
            paths = Command::SidebarPageAllowPaths(asked);
            &paths
        }
        _ => command,
    };
    let (title, part) = asked_part(ctx, &row, command, project.as_ref(), role_change.as_ref().map(|(was, will, _)| (was, will)), job_why.as_deref(), false)?;
    let mut parts = vec![part];
    if let Some(spec) = key_part.clone() {
        parts.push(NewPart {
            id: None,
            spec,
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        });
    }
    if let Some((integration, profile, field, name)) = &secret_asked {
        parts.push(NewPart {
            id: None,
            spec: PartSpec::Secret {
                name: name.clone(),
                what: format!("{field} for the {integration} profile {profile}").chars().take(100).collect(),
                service: integration.chars().take(pill_proto::ask::SECRET_SERVICE_MOST).collect(),
                setup_url: String::new(),
                env: String::new(),
                scope: None,
                secret_kind: None,
                label: None,
                fields: Vec::new(),
            },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        });
    }
    if let Some((account, credential)) = &secret {
        parts.push(NewPart {
            id: None,
            spec: PartSpec::Private {
                what: format!("The key for the account `{account}`, kept as `{credential}`"),
            },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        });
    }
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to,
        title,
        attachments: Vec::new(),
        blocking: false,
        gate,
        gates: Vec::new(),
        parts,
        together: secret.is_some() || secret_asked.is_some() || key_part.is_some(),
        brief: Default::default(),
        blocks: Vec::new(),
    };
    let themes = themes_said(ctx, &row, command)?;
    let out = super::ask::raise_checked(ctx, &raise)?;
    if let Output::Raised { ask } = &out {
        let mut detail = json!({ "command": command.name(), "by": Actor::Thread { thread: thread.clone() }, "role": row.role, "ask": ask.id });
        if let Some(themes) = themes {
            detail[THEMES_SAID] = themes;
        }
        if let Some(why) = job_why {
            detail["why"] = json!(why);
        }
        ctx.emit(EventKind::SettingAsked, ctx::row_ref(&row), detail);
    }
    Ok(out)
}

/// The part a thread's setting is asked as, and the ask's title: its plain
/// words (what it is now and would be), its fields as review blocks, and
/// the command it applies, as `by_thread` raises it and `settings.propose`
/// bundles it. `project` is the project the setting is in
/// (`project_in`); `role_change` a role's change as it is and would be
/// (`setup::role_update_checked`); `job_why` why a job is asked first, shown
/// beside its command. `placed`: its title says where it is even in the
/// thread's own project or the workspace, as every part of a bundle that
/// spans several does. Checks nothing it has not been given: the caller ran
/// every check first.
pub(crate) fn asked_part(ctx: &mut Ctx, row: &Thread, command: &Command, project: Option<&ProjectId>, role_change: Option<(&Role, &Role)>, job_why: Option<&str>, placed: bool) -> R<(String, NewPart)> {
    // A role's change, field by field: what each is now and what it would
    // be, rows by their names.
    // The role's fields kept apart too, for the blocks that show them.
    let mut role_rows = None;
    // A sandbox job's lines under its command, kept for the blocks too.
    let mut job_lines: Vec<String> = Vec::new();
    let (title, before, mut after) = if let Some((was, will)) = role_change {
        let (title, before, after, rows) = super::plain::role_words(ctx, was, will, placed)?;
        role_rows = Some(rows);
        (title, before, after)
    } else {
        match command {
            Command::PluginInstall(a) => (
                format!("Install the plugin {} {}", a.name.trim(), a.version),
                String::new(),
                permissions_text(&a.permissions),
            ),
            Command::PluginUpdate(a) => {
                let had = ctx
                    .get::<Plugin>(&a.plugin)?
                    .map(|p| p.approved)
                    .unwrap_or_default();
                let grew = a.permissions.grew_from(&had);
                let title = if grew.is_empty() {
                    format!("Update the plugin {} to {}", a.plugin, a.version)
                } else {
                    format!(
                        "Update the plugin {} to {}: it now asks {}",
                        a.plugin,
                        a.version,
                        grew.join(", ")
                    )
                };
                (
                    title,
                    permissions_text(&had),
                    permissions_text(&a.permissions),
                )
            }
            Command::NodeVmConfigure(a) => {
                let (name, row) = machine_shown(ctx, &a.node)?;
                let had = row.as_ref().map(|n| n.vm).unwrap_or_default();
                let want = a.applied_to(had);
                let title = match a.enabled {
                    Some(false) if had.enabled => format!("Turn off the Isolated VM on {name}"),
                    Some(true) if !had.enabled => format!("Turn on the Isolated VM on {name}"),
                    _ => format!("Change the Isolated VM on {name}"),
                };
                (title, vm_text(&had), vm_text(&want))
            }
            Command::NodeRemoteCommandsConfigure(a) => super::remote::configure_words(ctx, a)?,
            Command::WorkspaceSetFolderAccess(_) | Command::NodeSetFolderAccess(_) | Command::ProjectSetFolderAccess(_) => super::folder_access::words(ctx, command)?.unwrap_or_default(),
            Command::NodeCuaConfigure(a) => {
                let (name, row) = machine_shown(ctx, &a.node)?;
                let had = row.as_ref().map(|n| n.cua).unwrap_or_default();
                let want = a.applied_to(had);
                let title = match a.enabled {
                    Some(false) if had.enabled => format!("Turn off computer use on {name}"),
                    Some(true) if !had.enabled => format!("Turn on computer use on {name}"),
                    _ => format!("Change computer use on {name}"),
                };
                (title, cua_text(&had), cua_text(&want))
            }
            Command::NodeRetentionConfigure(a) => {
                let (name, row) = machine_shown(ctx, &a.node)?;
                let had = row.as_ref().map(|n| n.retention.clone()).unwrap_or_default();
                let want = a.applied_to(&had).unwrap_or_else(|_| had.clone());
                let title = match a.enabled {
                    Some(false) if had.enabled != Some(false) => format!("Turn off automatic disk cleanup on {name}"),
                    Some(true) if had.enabled == Some(false) => format!("Turn on automatic disk cleanup on {name}"),
                    _ => format!("Change disk cleanup on {name}"),
                };
                (title, retention_text(&had), retention_text(&want))
            }
            Command::NodeSpotlightConfigure(a) => {
                let (name, row) = machine_shown(ctx, &a.node)?;
                let had = row.as_ref().map(|n| n.spotlight.clone()).unwrap_or_default();
                // Checked before it is asked (`proposal_checked`): only one
                // asked before then can fail here, and it reads as no change.
                let want = a.applied_to(&had, row.as_ref().and_then(|n| n.spotlight_status.as_ref())).unwrap_or_else(|_| had.clone());
                let home = row.as_ref().and_then(super::spotlight::home_of);
                let title = match (had.enabled, want.enabled) {
                    (true, false) => format!("Stop keeping code and AI folders out of Spotlight on {name}"),
                    (false, true) => format!("Keep code and AI folders out of Spotlight on {name}"),
                    _ => format!("Change Spotlight exclusions on {name}"),
                };
                (title, spotlight_text(&had, a, home), spotlight_text(&want, a, home))
            }
            Command::NodeVmStop(a) => {
                let (name, machine) = machine_shown(ctx, &a.node)?;
                // Its label is its thread's title: said only of a VM the
                // thread asking sees.
                let label = match &machine {
                    Some(node) => active_vm_of(ctx, row, node, &a.vm)?.map(|vm| vm.label.trim().to_owned()).filter(|l| !l.is_empty()),
                    None => None,
                };
                let title = match label {
                    Some(label) => format!("Stop the VM for {label} on {name}"),
                    None => format!("Stop a VM on {name}"),
                };
                (title, String::new(), "Anything installed inside it is lost.".to_owned())
            }
            Command::WorkspaceSetTarget(a) => {
                let had = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.default_target);
                (
                    "Change where new runs start".to_owned(),
                    target_text(ctx, had.as_ref())?,
                    target_text(ctx, a.target.as_ref())?,
                )
            }
            Command::ProjectSetTarget(a) => {
                let project = ctx.get::<Project>(a.project.as_str())?;
                let name = project.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "a project".into());
                (
                    format!("Change where {name} runs"),
                    target_text(ctx, project.as_ref().and_then(|p| p.target.as_ref()))?,
                    target_text(ctx, a.target.as_ref())?,
                )
            }
            Command::ProjectSetVmNetwork(a) => {
                let project = ctx.get::<Project>(a.project.as_str())?;
                let name = project.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "a project".into());
                let words = |n: Option<&pill_proto::vm::VmNetwork>| n.map_or("Each machine's own", |n| n.words()).to_owned();
                (format!("Change the network of {name}'s VMs"), words(project.as_ref().and_then(|p| p.vm_network.as_ref())), words(a.network.as_ref()))
            }
            Command::ProjectSetDiscussionTarget(a) => {
                let project = ctx.get::<Project>(a.project.as_str())?;
                let name = project.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "a project".into());
                let words = |t: Option<&pill_proto::targets::ExecTarget>| -> R<String> {
                    match t {
                        None => Ok("Where its tasks run".to_owned()),
                        Some(_) => target_text(ctx, t),
                    }
                };
                (
                    format!("Change where new discussions in {name} run"),
                    words(project.as_ref().and_then(|p| p.discussion_target.as_ref()))?,
                    words(a.target.as_ref())?,
                )
            }
            Command::ProjectSetSent(a) => {
                let project = ctx.get::<Project>(a.project.as_str())?;
                let name = project.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| "a project".into());
                let held = project.as_ref().map(|p| p.settings.sent.folders.clone()).unwrap_or_default();
                let had = pill_proto::sent_folders_kept(&held);
                let wanted = super::project::sent_folders_given(&held, &a.sent.folders).or_else(invalid)?;
                super::project::sent_folder_machines_ok(ctx, &had, &wanted, Some(row))?;
                let added = widened_folders(&had, &wanted);
                // Where threads are held to these folders, a yes lets them
                // write there too: said so.
                let mut verb = "read";
                for folder in &added {
                    if let Some(project) = &project {
                        if super::folder_access::held_in(ctx, Some(&project.settings), folder.node.as_ref())? {
                            verb = "read and write";
                        }
                    }
                }
                // Where they are read: every machine, one machine, or each
                // folder's own when they differ. A machine by its name.
                // One the project holds already may be on a machine the thread
                // is not told of: said as one no longer there.
                let sight = super::plain::sight_of(ctx)?;
                let machine = |node: &NodeId| -> R<String> { Ok(super::plain::machine_name(ctx, node.as_str(), false, sight.as_ref())?.unwrap_or_else(|| "an unavailable machine".into())) };
                let folder_words = |folder: &SentFolder| -> R<String> {
                    match &folder.node {
                        Some(node) => Ok(format!("{} ({})", folder.path, machine(node)?)),
                        None => super::project::sent_folder_words(ctx, folder),
                    }
                };
                let paths = |folders: &[&SentFolder]| folders.iter().map(|f| f.path.as_str()).collect::<Vec<_>>().join(", ");
                let title = match added.first().map(|f| &f.node) {
                    Some(None) if added.iter().all(|f| f.node.is_none()) => format!("Let {name}'s threads {verb} {} on every machine", paths(&added)),
                    Some(Some(one)) if added.iter().all(|f| f.node.as_ref() == Some(one)) => {
                        format!("Let {name}'s threads {verb} {} on {}", paths(&added), machine(one)?)
                    }
                    _ => {
                        let each = added.iter().copied().map(folder_words).collect::<R<Vec<_>>>()?;
                        format!("Let {name}'s threads {verb} {}", each.join(", "))
                    }
                };
                let list = |folders: &[SentFolder]| -> R<String> {
                    if folders.is_empty() {
                        return Ok("No folders".to_owned());
                    }
                    Ok(folders.iter().map(folder_words).collect::<R<Vec<_>>>()?.join(", "))
                };
                (title, list(&had)?, list(&wanted)?)
            }
            Command::WikiPin(a) => {
                // The rules page stays pinned: refused now, never asked about.
                if a.contact.is_none() && pill_proto::wiki_is_rules(&a.slug) && !a.pinned {
                    return not_allowed("the Rules page is fixed: it stays pinned");
                }
                // Whose wiki, as the thread may name it (a contact's by the
                // contact-wiki matrix, refused before it is looked for), and
                // a page that is not there are refused now, never asked about.
                let name = match (&a.project, &a.contact) {
                    (Some(project_id), None) => {
                        let project = ctx.need::<Project>(project_id.as_str())?;
                        let Some(page) = super::wiki::page_of(ctx, project_id, a.slug.trim())? else {
                            return invalid(format!("the {} wiki has no page `{}`: `wiki_index` lists its pages", project.name, a.slug.trim()));
                        };
                        // Another project's page is named with its project.
                        if row.project.as_ref() == Some(project_id) {
                            page.title.clone()
                        } else {
                            format!("{} in {}", page.title, project.name)
                        }
                    }
                    (None, Some(contact_id)) => {
                        // Keep in step with `asked_rows_seen`, which makes
                        // this check again, as the thread, on the yes.
                        let wiki = crate::wiki::scope_to_read(ctx.conn, &ctx.actor, None, Some(contact_id))?;
                        let Some(page) = super::wiki::page_in(ctx, &wiki.of(), a.slug.trim())? else {
                            return invalid(format!("{} has no page `{}`: `wiki_index` lists its pages", wiki.name(), a.slug.trim()));
                        };
                        format!("{} in {}", page.title, wiki.name())
                    }
                    _ => return invalid("name whose wiki the page is in: `project` or `contact`, one of them"),
                };
                let (title, before, after) = if a.pinned {
                    (format!("Pin {name}"), "Not pinned", "Pinned")
                } else {
                    (format!("Unpin {name}"), "Pinned", "Not pinned")
                };
                (title, before.to_owned(), after.to_owned())
            }
            Command::WikiReviewScheduleSet(a) => {
                // Refused as the record would, never asked of the member
                // with nothing to say.
                if let Some(why) = a.invalid() {
                    return invalid(why);
                }
                let project = ctx.get::<Project>(a.project.as_str())?;
                let had = ctx.get::<WikiReviewSchedule>(a.project.as_str())?;
                let title = match project {
                    Some(project) => format!("Wiki review schedule for {}", project.name),
                    None => "Wiki review schedule".to_owned(),
                };
                // What it is now and what is asked, field by field, only
                // the fields asked: the cadence, the inactivity switch, then
                // the refresh and context tuning.
                let tuning = |sched: Option<&WikiReviewSchedule>| -> WikiReviewScheduleSet {
                    WikiReviewScheduleSet {
                        project: a.project.clone(),
                        cadence: a.cadence.map(|_| sched.map_or(WikiReviewCadence::default(), |s| s.cadence)),
                        skip_when_inactive: a.skip_when_inactive.map(|_| sched.is_none_or(|s| s.skip_when_inactive)),
                        incremental_debounce_mins: a.incremental_debounce_mins.map(|_| sched.and_then(|s| s.incremental_debounce_mins).unwrap_or(pill_proto::wiki::DEFAULT_WIKI_INCREMENTAL_DEBOUNCE_MINS)),
                        max_context_tokens: a.max_context_tokens.map(|_| sched.map_or(pill_proto::wiki::DEFAULT_WIKI_REVIEW_MAX_CONTEXT_TOKENS, WikiReviewSchedule::max_context_tokens)),
                        warm_compact: a.warm_compact.map(|_| sched.is_none_or(|s| s.warm_compact)),
                        warm_compact_over: a.warm_compact_over.map(|_| sched.map_or(pill_proto::wiki::DEFAULT_WIKI_WARM_COMPACT_OVER, WikiReviewSchedule::warm_compact_over)),
                    }
                };
                let words = |set: &WikiReviewScheduleSet| {
                    let mut said: Vec<String> = set.cadence.map(|c| c.words().to_owned()).into_iter().collect();
                    if let Some(on) = set.skip_when_inactive {
                        said.push(format!("{}: {}", super::plain::INACTIVE_LABEL, super::plain::on_off(on)));
                    }
                    match set.incremental_debounce_mins {
                        Some(0) => said.push("Early refresh: off".to_owned()),
                        Some(mins) => said.push(format!("Early refresh: after {mins} min")),
                        None => {}
                    }
                    match set.max_context_tokens {
                        Some(0) => said.push("New discussion: by runs only".to_owned()),
                        Some(tokens) => said.push(format!("New discussion: past {tokens} tokens")),
                        None => {}
                    }
                    if let Some(on) = set.warm_compact {
                        said.push(format!("Warm compaction: {}", super::plain::on_off(on)));
                    }
                    if let Some(tokens) = set.warm_compact_over {
                        said.push(format!("Warm compaction: past {tokens} tokens"));
                    }
                    said.join("; ")
                };
                (title, words(&tuning(had.as_ref())), words(a))
            }
            Command::JobStart(a) => {
                // A job the record would refuse is refused now, never asked of
                // the member first.
                let (thread, remote) = super::job::checked(ctx, a)?;
                let name = Some(super::assistant::title_for(ctx.conn, &Actor::Hub, &thread)?.trim().to_owned()).filter(|t| !t.is_empty()).unwrap_or_else(|| "this thread".into());
                // The secrets it is given, by name, under the command.
                let given = super::job::secrets_words(&a.secrets);
                // The folder it runs in, when one is named.
                let folder = a.folder.as_deref().map(|f| format!("In {}", f.trim()));
                match (&a.sandbox, remote) {
                    // On another machine: which, for whom, and where.
                    (None, Some(node)) => (
                        format!("Run a command on {} for {name}", node.name),
                        String::new(),
                        std::iter::once(a.command.trim().to_owned()).chain(folder).chain(given).collect::<Vec<_>>().join("\n"),
                    ),
                    (None, None) => (format!("Run a command for {name}"), String::new(), std::iter::once(a.command.trim().to_owned()).chain(folder).chain(given).collect::<Vec<_>>().join("\n")),
                    // In a sandbox: where it runs, what it sends and what becomes
                    // of the sandbox, under the command.
                    (Some(sandbox), _) => {
                        let reaching = super::reach::reaching(ctx, &thread)?;
                        job_lines = super::job::sandbox_words(ctx, sandbox, Some(&reaching))?;
                        job_lines.extend(given);
                        let after: Vec<&str> = std::iter::once(a.command.trim()).chain(job_lines.iter().map(String::as_str)).collect();
                        (format!("Run a command for {name} in a sandbox"), String::new(), after.join("\n"))
                    }
                }
            }
            // A connection that runs code says first what will run, word for
            // word, then the rest in plain words.
            Command::ConnectionMake(_) | Command::ConnectionUpdate(_) => {
                // The rest in plain words, the probe and the reader's place
                // left to the fields before it, which quote them.
                let (title, before, after) = super::plain::words(ctx, &without_code(command))?;
                match code_words(ctx, command)? {
                    Some(runs) if after.is_empty() => (title, before, runs),
                    Some(runs) => (title, before, format!("{runs}; {after}")),
                    None => (title, before, after),
                }
            }
            // A routine's programs, word for word and before anything the
            // thread wrote of them: never through plain words, which fold
            // lines and name ids. A change shows them as they are and as
            // they would be.
            Command::RoutineCreate(_) | Command::RoutineUpdate(_) if runs_new_code(ctx, command)? => super::routine::programs_ask(ctx, command)?,
            // Its fields and its team, a line each. The member's yes makes
            // it open work: asked from a thread with a sealed side, the ask
            // says so, so nobody takes it to land in the compartment it was
            // asked from.
            Command::ProjectCreate(a) => {
                let rows = new_project_rows(ctx, row, a)?;
                let (title, before, _) = super::plain::words(ctx, &unstaffed(a))?;
                let after = rows.iter().map(|(label, value)| if label == WHERE { value.clone() } else { format!("{label}: {value}") }).collect::<Vec<_>>().join("\n");
                let title = if super::reach::reaching(ctx, row)?.sealed() { format!("{title}, as an open project") } else { title };
                (title, before, after)
            }
            // More folders for a thread held to those it was allowed: a yes
            // lets it write there too, so the title says so.
            Command::ThreadAllowPaths(a) => {
                let (title, before, after) = super::plain::words(ctx, command)?;
                let target = match &a.thread {
                    Some(target) => ctx.get::<Thread>(target.as_str())?,
                    None => Some(row.clone()),
                };
                let held = match &target {
                    Some(target) => super::folder_access::held(ctx, target, a.node.as_ref())?,
                    None => false,
                };
                (if held { title.replacen(" read more files", " read and write more files", 1) } else { title }, before, after)
            }
            // A View's folders: which View, which machine, each path.
            Command::SidebarPageAllowPaths(a) => super::sidebar_page::allow_paths_words(ctx, a)?,
            // Every other setting in plain words: its own title, what it is
            // now and what it would be, rows by their names; never the
            // command's name, its arguments as data, or an id.
            _ => super::plain::words(ctx, setup_step_said(ctx, command)?.as_ref())?,
        }
    };
    // Another project's setting names that project, so the member sees at
    // a glance whose it is ("Change a rule in The office move"); a title
    // whose subject is the project (a project renamed or archived,
    // `title_names_project`) is kept, and a role's change names it itself
    // (`plain::role_words`). Decided by the command, never by the words: a
    // row whose name holds the project's ("KOVA ops" in KOVA) still names it.
    let elsewhere = project.is_some() && project != row.project.as_ref();
    let title = if (placed || elsewhere) && role_change.is_none() && !title_names_project(command) { title_in(ctx, title, project)? } else { title };
    // Shown to be read: each field with what it was, long text as a diff,
    // a command and the code a connection runs as they are.
    let sandbox = match command {
        // The very lines its words above say, named as its thread's reach
        // allows: never worked out again.
        Command::JobStart(JobStart { sandbox: Some(_), .. }) => job_lines,
        Command::JobStart(JobStart { secrets, .. }) => super::job::secrets_words(secrets).into_iter().collect(),
        _ => Vec::new(),
    };
    // Fields as the record built them, never its words parsed back: a
    // thread's words cannot pass for a field of their own.
    use super::native_ask_blocks::Shown;
    let shown = match (role_rows, command) {
        (Some((was, will)), _) => Shown::Rows { before: was, after: will },
        // A new project's fields and its team, then (from a sealed side)
        // where it will be: open work.
        (None, Command::ProjectCreate(a)) => Shown::Rows { before: Vec::new(), after: new_project_rows(ctx, row, a)? },
        (None, Command::ConnectionMake(_) | Command::ConnectionUpdate(_)) => {
            let mut rows = code_rows(ctx, command)?.unwrap_or_default();
            rows.extend(super::plain::fields(ctx, &without_probe(command))?.unwrap_or_default());
            Shown::Rows { before: Vec::new(), after: rows }
        }
        // A rule's words beside what they were, as one field.
        (None, Command::RuleEdit(a)) => Shown::Rows { before: super::plain::rule_before(ctx, a)?, after: super::plain::fields(ctx, command)?.unwrap_or_default() },
        (
            None,
            Command::PluginInstall(_)
            | Command::PluginUpdate(_)
            | Command::NodeVmConfigure(_)
            | Command::NodeVmStop(_)
            | Command::NodeCuaConfigure(_)
            | Command::NodeRemoteCommandsConfigure(_)
            | Command::WorkspaceSetFolderAccess(_)
            | Command::NodeSetFolderAccess(_)
            | Command::ProjectSetFolderAccess(_)
            | Command::NodeRetentionConfigure(_)
            | Command::NodeSpotlightConfigure(_)
            | Command::WorkspaceSetTarget(_)
            | Command::ProjectSetTarget(_)
            | Command::ProjectSetVmNetwork(_)
            | Command::ProjectSetDiscussionTarget(_)
            | Command::ProjectSetSent(_)
            | Command::WikiPin(_)
            | Command::WikiReviewScheduleSet(_)
            | Command::JobStart(_),
        ) => Shown::Text { before: before.clone(), after: after.clone() },
        (None, _) => match super::plain::fields(ctx, setup_step_said(ctx, command)?.as_ref())? {
            Some(rows) => Shown::Rows { before: if before.trim().is_empty() { Vec::new() } else { vec![(String::new(), before.clone())] }, after: rows },
            None => Shown::Text { before: before.clone(), after: after.clone() },
        },
    };
    // Where a job runs, by name: the machine a remote command runs on, else
    // the place named, else where its thread runs; and the folder it runs
    // in (a remote command's home folder when it names none).
    let (place, folder) = match command {
        Command::JobStart(a @ JobStart { sandbox: None, .. }) => {
            let machine = super::job::checked(ctx, a)?.1.map(|n| Some(n.name.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Another machine".to_owned()));
            let named = match &a.place {
                Some(place) => ctx.get::<Place>(place.as_str())?.map(|p| p.name),
                None => None,
            };
            let folder = a.folder.as_deref().map(str::trim).map(str::to_owned).or_else(|| machine.is_some().then(|| "Home folder".to_owned()));
            (machine.or(named), folder)
        }
        Command::JobStart(JobStart { place: Some(place), .. }) => (ctx.get::<Place>(place.as_str())?.map(|p| p.name), None),
        _ => (None, None),
    };
    // A routine's programs are shown from their own renderer, each whole:
    // never `plain`'s fields, which fold lines, name ids and cut long text.
    let program_ask = matches!(command, Command::RoutineCreate(_) | Command::RoutineUpdate(_)) && runs_new_code(ctx, command)?;
    let blocks = if program_ask {
        super::routine::programs_ask_blocks(ctx, command)?
    } else if let Some((_, facts)) = super::plain::plugin_facts(ctx, command)? {
        // What a plugin runs, long lists as they are, never cut as a fact's
        // value is. What is too much for an ask's blocks is whole in its
        // words.
        let blocks = super::native_ask_blocks::plugin_ask(&facts);
        if super::native_ask_blocks::facts_cut(&blocks) {
            after = super::plain::plugin_whole(facts);
        }
        blocks
    } else {
        super::native_ask_blocks::setting(command, &shown, &sandbox, place.as_deref(), folder.as_deref(), job_why)
    };
    let part = NewPart {
        id: None,
        spec: PartSpec::Change {
            of: Some(ChangeOf::Setting {
                // Replayed as the member's, it needs only where the
                // reader's text is kept: never the text itself.
                command: Box::new(without_reader_text(command)),
            }),
            before,
            after,
        },
        required: true,
        recommended: None,
        on: None,
        blocks,
        when: None,
    };
    Ok((title, part))
}

/// A thread's connection, or new version of one, that runs code of its
/// choosing on the member's machines (`routine::runs_code`): feeds
/// `always_ask`, so it is asked on a turn without [`DirectAuth`]
/// (`15a35edd89`), and the version the hub runs is the one he said yes
/// to, as him.
fn runs_new_code(ctx: &Ctx, command: &Command) -> R<bool> {
    use super::routine::runs_code;
    Ok(match command {
        // A routine's watcher, gate or script: a program on a node. Made,
        // changed or dropped by a thread, it is the member's yes on a turn
        // without `DirectAuth`.
        Command::RoutineCreate(a) => super::routine::create_runs_scripts(a),
        Command::RoutineUpdate(a) => super::routine::update_touches_scripts(ctx, a)?,
        Command::ConnectionMake(a) => runs_code(&a.backend),
        // Before or after: a version leaving a probe or a reader behind is
        // the member's too.
        Command::ConnectionUpdate(a) => {
            a.backend.as_ref().is_some_and(runs_code)
                || ctx.get::<Connection>(a.connection.as_str())?.is_some_and(|row| runs_code(&row.backend))
        }
        _ => false,
    })
}

/// One argument as a POSIX shell would read it back, unambiguously: as it
/// is when it is only letters, digits and `._/:=@%+,-`; else in single
/// quotes, a `'` in it as `'\''` and a `;` as `'\;'`, so no argument reads
/// as two and none holds the "; " that parts an ask's fields.
pub(crate) fn shell_word(arg: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | ':' | '=' | '@' | '%' | '+' | ',' | '-');
    if !arg.is_empty() && arg.chars().all(plain) {
        return arg.to_owned();
    }
    // A home path stays one, as the node reads it: quoted, `~` would not
    // be the home folder.
    if let Some(rest) = arg.strip_prefix("~/") {
        if !rest.is_empty() && rest.chars().all(plain) {
            return arg.to_owned();
        }
    }
    let mut out = String::from("'");
    for c in arg.chars() {
        match c {
            '\'' => out.push_str("'\\''"),
            ';' => out.push_str("'\\;'"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// Where a connection runs, in words: a node by its name, or any node of a
/// kind. One whoever asks is not told of (`plain::machine_name`), which the
/// member may have set, is said as one not there.
fn runs_on_words(ctx: &Ctx, runs_on: &RunsOn) -> R<String> {
    Ok(match runs_on {
        RunsOn::Node { node } => match super::plain::machine_name(ctx, node.as_str(), false, super::plain::sight_of(ctx)?.as_ref())? {
            Some(name) => shell_word(&name),
            None => "a node not found".to_owned(),
        },
        RunsOn::Kind { kind } if kind.trim().eq_ignore_ascii_case("any") => "any node".to_owned(),
        RunsOn::Kind { kind } => format!("any node of kind {}", shell_word(kind.trim())),
    })
}

/// Every text in a command with its `;` made `,`: what a thread writes (a
/// summary, a skill, a kind, what it declares, where it runs) can never
/// make "; Label: …" read as a field of the ask of its own.
fn no_semicolons(command: &Command) -> Command {
    fn clean(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(text) if text.contains(';') => *text = text.replace(';', ","),
            serde_json::Value::Array(items) => items.iter_mut().for_each(clean),
            serde_json::Value::Object(map) => map.values_mut().for_each(clean),
            _ => {}
        }
    }
    let Ok(mut value) = serde_json::to_value(command) else {
        return command.clone();
    };
    clean(&mut value);
    serde_json::from_value(value).unwrap_or_else(|_| command.clone())
}

/// The label of the row that says a new project is made open.
const WHERE: &str = "Where";

/// A profile named in an integration's setup step, as its ask says it: by
/// its slug, the name the owner gave it, where the hub pinned its id as the
/// thread asked (an id is never said); else as it was named.
fn profile_said(ctx: &Ctx, named: &str) -> R<String> {
    let named = named.trim();
    Ok(ctx.get::<IntegrationProfileRow>(named)?.map_or_else(|| named.to_owned(), |row| row.slug))
}

/// An integration's setup step as its ask's words are made from it: its
/// profile as [`profile_said`] has it, so the member reads whose program or
/// secrets his yes is for, and without the hub's own mark of a key it keeps.
/// Any other setting as it is.
fn setup_step_said<'a>(ctx: &Ctx, command: &'a Command) -> R<std::borrow::Cow<'a, Command>> {
    let mut said = std::borrow::Cow::Borrowed(command);
    match command {
        Command::IntegrationInstall(a) => {
            if let Some(named) = &a.profile_id {
                said = std::borrow::Cow::Owned(Command::IntegrationInstall(IntegrationInstall { profile_id: Some(profile_said(ctx, named)?), ..a.clone() }));
            }
        }
        Command::IntegrationProfileSecretSet(a) => said = std::borrow::Cow::Owned(Command::IntegrationProfileSecretSet(IntegrationProfileSecretSet { profile_id: profile_said(ctx, &a.profile_id)?, hub_keyed: false, ..a.clone() })),
        Command::IntegrationProfileSecretClear(a) => said = std::borrow::Cow::Owned(Command::IntegrationProfileSecretClear(IntegrationProfileSecretClear { profile_id: profile_said(ctx, &a.profile_id)?, hub_keyed: false, ..a.clone() })),
        _ => {}
    }
    Ok(said)
}

/// A new project with what its row says in words of its own left out: its
/// team's models and what it hands its setup discussion.
fn unstaffed(a: &ProjectCreate) -> Command {
    Command::ProjectCreate(ProjectCreate { hive: None, workhorse: None, metadata: None, ..a.clone() })
}

/// A new project as its ask shows it: its own fields, what its Hive and
/// workhorse run on (none, said so, where nothing runs yet), that it hands its setup discussion something (never
/// what), and, asked from a sealed side, that it is made open.
fn new_project_rows(ctx: &Ctx, row: &Thread, a: &ProjectCreate) -> R<Vec<(String, String)>> {
    let mut rows = super::plain::fields(ctx, &unstaffed(a))?.unwrap_or_default();
    for (label, model) in [("Hive", &a.hive), ("Workhorse", &a.workhorse)] {
        rows.push((label.to_owned(), model.as_ref().map_or_else(|| "No model".to_owned(), super::project::model_words)));
    }
    if a.metadata.is_some() {
        let (label, value) = super::native_ask_blocks::SETUP_CONTEXT;
        rows.push((label.to_owned(), value.to_owned()));
    }
    if super::reach::reaching(ctx, row)?.sealed() {
        rows.push((WHERE.to_owned(), NEW_PROJECT_IS_OPEN.to_owned()));
    }
    Ok(rows)
}

/// A connection command with its probe and its reader's place taken out:
/// [`code_words`] says them, quoted, so the plain words never say them
/// again unquoted; and with no `;` in any of its text ([`no_semicolons`]).
fn without_code(command: &Command) -> Command {
    no_semicolons(&without_probe(command))
}

fn without_probe(command: &Command) -> Command {
    let quiet = |backend: &ConnectionBackend| match backend {
        ConnectionBackend::Cli { program, skill, .. } => ConnectionBackend::Cli {
            program: program.clone(),
            health_cmd: Vec::new(),
            skill: skill.clone(),
        },
        other => other.clone(),
    };
    match command {
        Command::ConnectionMake(a) => Command::ConnectionMake(ConnectionMake {
            backend: quiet(&a.backend),
            reader: String::new(),
            reader_text: None,
            ..a.clone()
        }),
        Command::ConnectionUpdate(a) => Command::ConnectionUpdate(ConnectionUpdate {
            backend: a.backend.as_ref().map(quiet),
            reader: String::new(),
            reader_text: None,
            ..a.clone()
        }),
        other => other.clone(),
    }
}

/// A connection command without its reader's text, which the hub sets
/// beside where it keeps it only for the ask to show: the ask replays it,
/// and a row keeps only where the text is kept. So is a plugin's command
/// without what the hub read of it for the ask's words alone.
fn without_reader_text(command: &Command) -> Command {
    match command {
        Command::ConnectionMake(a) => Command::ConnectionMake(ConnectionMake { reader_text: None, ..a.clone() }),
        Command::ConnectionUpdate(a) => Command::ConnectionUpdate(ConnectionUpdate { reader_text: None, ..a.clone() }),
        Command::IntegrationPluginAdd(a) => Command::IntegrationPluginAdd(IntegrationPluginAdd { preview: None, ..a.clone() }),
        Command::IntegrationPluginApprove(a) => Command::IntegrationPluginApprove(IntegrationPluginApprove { preview: None, ..a.clone() }),
        other => other.clone(),
    }
}

/// A reader's script for the member's yes: where it is kept and, when the
/// hub keeps it by its hash (`sha256:`), its text word for word, fenced so
/// nothing in it reads as a field of the ask. A kept text that is missing,
/// or is not the one its hash names, is refused: the member is never asked
/// to say yes to a hash alone.
fn reader_script(kept: &str, text: Option<&str>) -> R<String> {
    let Some(digest) = kept.strip_prefix("sha256:") else {
        return Ok(shell_word(kept));
    };
    let Some(text) = text else {
        return invalid("the reader's text did not come with it: send the reader's text itself, starting with its `#!` line");
    };
    use sha2::{Digest, Sha256};
    let hashed: String = Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    if !hashed.eq_ignore_ascii_case(digest) {
        return invalid("the reader's text is not the one its hash names");
    }
    Ok(format!("{}\n{}", shell_word(kept), pill_proto::fenced_verbatim(text)))
}

/// What a connection's yes lets run and where, as fields that lead the
/// ask's change (`Label: value`, parted by "; "): a CLI's health probe as
/// its arguments, each quoted unambiguously ([`shell_word`]), or the
/// reader script and where it is kept; and the node or kind it runs on. A
/// version leaving a probe or a reader behind says so. None when it runs
/// no code, before or after.
fn code_words(ctx: &Ctx, command: &Command) -> R<Option<String>> {
    Ok(code_rows(ctx, command)?.map(|rows| super::plain::joined(&rows)))
}

/// The same, as fields kept apart.
fn code_rows(ctx: &Ctx, command: &Command) -> R<Option<Vec<(String, String)>>> {
    let (backend, reader, reader_text, runs_on, row) = match command {
        Command::ConnectionMake(a) => (Some(&a.backend), a.reader.as_str(), a.reader_text.as_deref(), Some(a.runs_on.clone()), None),
        Command::ConnectionUpdate(a) => {
            let row = ctx.get::<Connection>(a.connection.as_str())?;
            (a.backend.as_ref(), a.reader.as_str(), a.reader_text.as_deref(), a.runs_on.clone(), row)
        }
        _ => return Ok(None),
    };
    let backend = match (backend, &row) {
        (Some(backend), _) => backend.clone(),
        (None, Some(row)) => row.backend.clone(),
        (None, None) => return Ok(None),
    };
    let had_code = row.as_ref().is_some_and(|row| super::routine::runs_code(&row.backend));
    let had_reader = row.as_ref().is_some_and(|row| row.backend.is_reader());
    let runs_on = match (runs_on, &row) {
        (Some(runs_on), _) => runs_on,
        (None, Some(row)) => row.reader.runs_on.clone(),
        (None, None) => return Ok(None),
    };
    let at = runs_on_words(ctx, &runs_on)?;
    Ok(match &backend {
        ConnectionBackend::Cli { health_cmd, .. } if !health_cmd.is_empty() => {
            let argv: Vec<String> = health_cmd.iter().map(|arg| shell_word(arg)).collect();
            Some(vec![("Probe command".to_owned(), argv.join(" ")), ("Probe runs on".to_owned(), at)])
        }
        ConnectionBackend::Reader => {
            let script = match reader.trim() {
                "" => "as it is kept now".to_owned(),
                kept => reader_script(kept, reader_text)?,
            };
            Some(vec![("Reader script".to_owned(), script), ("Reader runs on".to_owned(), at)])
        }
        // Left behind: what ran before, said as none now.
        _ if had_reader => Some(vec![("Reader script".to_owned(), "none".to_owned())]),
        ConnectionBackend::Mcp { .. } if had_code => Some(vec![("Probe command".to_owned(), "none, MCP server only checked".to_owned()), ("Probe runs on".to_owned(), at)]),
        _ if had_code => Some(vec![("Probe command".to_owned(), "none, it is only looked for".to_owned()), ("Probe runs on".to_owned(), at)]),
        _ => None,
    })
}

/// An Isolated VM's settings, in a line for the member's ask.
fn vm_text(vm: &pill_proto::vm::VmSettings) -> String {
    if !vm.enabled {
        return "Off".to_owned();
    }
    let minutes = vm.idle_sleep_ms / 60_000;
    let memory = if vm.memory_mb.is_multiple_of(1024) { format!("{} GB", vm.memory_mb / 1024) } else { format!("{} MB", vm.memory_mb) };
    let sleep = if minutes == 1 { "1 minute".to_owned() } else { format!("{minutes} minutes") };
    format!("On, sleeps after {sleep} idle, up to {memory} of memory. Network: {}", vm.network.words())
}

/// A node's computer use, in words for the member's ask.
fn cua_text(cua: &pill_proto::cua::ComputerUseSettings) -> String {
    if !cua.enabled {
        return "Off".to_owned();
    }
    let live = if cua.pip_enabled {
        let fps = cua.fps();
        format!("live view at up to {fps} frame{} a second{}", if fps == 1 { "" } else { "s" }, if cua.auto_minimize_pip_on_idle { ", folded away while idle" } else { "" })
    } else {
        "no live view".to_owned()
    };
    let cursor = if cua.cursor_highlight { "the agent's cursor shown" } else { "the agent's cursor hidden" };
    format!("On, {live}, {cursor}")
}

/// How a machine's disk cleanup is set, in words for the member's ask:
/// each setting its member set, the rest the machine's own.
fn retention_text(retention: &pill_proto::storage::NodeRetentionSettings) -> String {
    if retention.is_default() {
        return "The machine's own settings".to_owned();
    }
    let hours = |h: u64| if h == 0 { "off".to_owned() } else { format!("{h}h") };
    let mut parts: Vec<String> = Vec::new();
    if let Some(on) = retention.enabled {
        parts.push(format!("automatic {}", if on { "on" } else { "off" }));
    }
    if let Some(mb) = retention.harness_max_mb {
        parts.push(if mb == 0 { "sessions cap none".to_owned() } else { format!("sessions cap {mb} MiB") });
    }
    for (label, value) in [
        ("open worktrees", retention.open_worktree_keep_hours),
        ("open folders", retention.open_empty_dir_keep_hours),
        ("open sessions", retention.open_session_keep_hours),
        ("archived sessions", retention.archived_session_keep_hours),
        ("archived folders", retention.thread_dir_keep_hours),
    ] {
        if let Some(h) = value {
            parts.push(format!("{label} {}", hours(h)));
        }
    }
    parts.join(" · ")
}

/// Which folders a Mac keeps out of Spotlight, in words for the member's
/// ask. Only a folder the change itself names is named, the rest counted:
/// the thread raising it reads this back, and another project's folder is
/// none of its business. A folder is said from the Mac's `home`, where it
/// is known, however the change and the settings write it.
fn spotlight_text(spotlight: &pill_proto::spotlight::NodeSpotlightSettings, change: &NodeSpotlightConfigure, home: Option<&str>) -> String {
    use pill_proto::spotlight::{path_ok, under_home};
    let named: Vec<String> = [&change.add_extra_paths, &change.remove_extra_paths, &change.add_keep_indexed, &change.remove_keep_indexed].into_iter().flatten().filter_map(|path| path_ok(path).ok()).map(|path| under_home(&path, home)).collect();
    let mut parts = vec![if spotlight.enabled { "On" } else { "Off" }.to_owned()];
    for (label, paths) in [("added", &spotlight.extra_paths), ("kept indexed", &spotlight.keep_indexed_paths)] {
        let (mut said, rest): (Vec<String>, Vec<String>) = paths.iter().map(|path| under_home(path, home)).partition(|path| named.contains(path));
        match rest.len() {
            0 => {}
            n if said.is_empty() => said.push(n.to_string()),
            n => said.push(format!("{n} more")),
        }
        if !said.is_empty() {
            parts.push(format!("{label}: {}", said.join(", ")));
        }
    }
    parts.join(" · ")
}

/// Where runs start, in words for the member's ask. The thread raising it
/// reads it back, so a machine it is not told of (`plain::machine_name`, an
/// Isolated VM's by the VM's own reach) and a sandbox provider its work is
/// outside the reach of (`plain::sandbox_provider_name`) are said as ones
/// that are not there.
pub(crate) fn target_text(ctx: &Ctx, target: Option<&pill_proto::targets::ExecTarget>) -> R<String> {
    use pill_proto::targets::ExecTarget;
    let Some(target) = target else { return Ok("Wherever the places send them".to_owned()) };
    let sight = super::plain::sight_of(ctx)?;
    let machine = |id: &NodeId| -> R<String> { Ok(super::plain::machine_name(ctx, id.as_str(), target.isolated(), sight.as_ref())?.unwrap_or_else(|| "a machine".into())) };
    Ok(match target {
        ExecTarget::Vm { node } => format!("The Isolated VM on {}", machine(node)?),
        ExecTarget::Node { node } => format!("{}, directly", machine(node)?),
        ExecTarget::Sandbox { provider } => {
            let named = super::plain::sandbox_provider_told(ctx, provider.as_str(), sight.as_ref())?.unwrap_or_else(|| "a provider's".into());
            format!("A {named} sandbox")
        }
        ExecTarget::SandboxAuto => "A sandbox, from each provider that runs threads in turn".to_owned(),
        ExecTarget::SandboxChain { providers } => {
            let names = providers
                .iter()
                .map(|id| Ok(super::plain::sandbox_provider_told(ctx, id.as_str(), sight.as_ref())?.unwrap_or_else(|| "a provider".into())))
                .collect::<R<Vec<String>>>()?;
            format!("A sandbox: {}", names.join(", else "))
        }
    })
}

/// What a plugin may do, in a line for the member's ask.
fn permissions_text(permissions: &PluginPermissions) -> String {
    let mut may = Vec::new();
    if !permissions.network.is_empty() {
        may.push(format!("reach {}", permissions.network.join(", ")));
    }
    if permissions.public_webhook {
        may.push("take messages at the hub's public webhook address".to_owned());
    }
    if !permissions.files.is_empty() {
        may.push(format!("read {}", permissions.files.join(", ")));
    }
    if may.is_empty() {
        "It may reach nothing outside its own folder.".to_owned()
    } else {
        format!("It may {}.", may.join("; "))
    }
}

/// A setting a thread asked to change is answered: once its change is a yes
/// and every other part it needs is answered (a key, given through the
/// secret form), it is applied as the member who gave the last answer, in
/// the same step. Not `made_now`: another answer given with it is still to be
/// taken, and the last makes the changes that go together.
pub(crate) fn answered(ctx: &mut Ctx, ask: &mut Ask, part: &str, value: &AnswerValue, made_now: bool) -> R<()> {
    let Some(given) = ask.parts.iter().position(|p| p.id == part) else {
        return Ok(());
    };
    let settings: Vec<usize> = ask.parts.iter().enumerate().filter(|(_, p)| asks(&p.spec)).map(|(at, _)| at).collect();
    if settings.is_empty() {
        return Ok(());
    }
    // One not made leaves the changes to its role after it on less than
    // their cards say.
    if !approves(value) {
        later_reshown(ctx, ask, given)?;
    }
    // Which yeses are made now. Parts that go together (a setting with the
    // key it needs, a bundle from `settings.propose`) wait for every
    // required part, then are all made at once, in order; else only the
    // part just answered is.
    let targets: Vec<usize> = if ask.together {
        if !made_now || !together_ready(ask) {
            return Ok(());
        }
        settings.into_iter().filter(|at| said_yes(&ask.parts[*at])).collect()
    } else {
        match ask.parts.iter().position(|p| p.id == part) {
            Some(at) if settings.contains(&at) && said_yes(&ask.parts[at]) => vec![at],
            _ => return Ok(()),
        }
    };
    if targets.is_empty() {
        return Ok(());
    }
    // A bundle is every yes of an ask whose parts go together, whatever
    // each makes (a setting, an outcome, a routine, a memory switch): an
    // outcome or a routine made in this step is undone with the rest when
    // a setting here is refused.
    let bundle = targets.len() > 1 || (ask.together && bundle_yeses_this_step(ask, ctx.now) > 1);
    if bundle {
        // A bundle is made whole or not at all: anything one of its yeses
        // was asked about that changed since (a role changed or removed)
        // stops all of them before any is made, and the member
        // and the thread that asked are told.
        if let Some((at, note, told)) = bundle_lapse(ctx, ask, &targets)? {
            for each in &targets {
                if let Some(given) = &mut ask.parts[*each].answer {
                    given.used = Some(ctx.now);
                }
            }
            return lapsed(ctx, ask, at, &note, told, "bundle-lapsed");
        }
    }
    // A bundle's part the record refused as it was made (what it names
    // changed in a way the check before could not see): nothing of the
    // bundle is kept, the whole step is refused, and the member answers
    // again or says no to that part, which the refusal names by its id
    // (`Rejected::AskPart`).
    let stopped = |ask: &Ask, at: usize, why: &str| {
        no(Rejected::ask_part(
            ask.parts[at].id.clone(),
            format!("{} Nothing in this ask was changed: say no to that part, or ask the thread to propose it anew.", why.trim()),
        ))
    };
    let member = ctx.actor.member().is_some();
    for at in targets {
        match answered_one(ctx, ask, at, bundle) {
            Ok(()) => {}
            // Refused outright, by a setting with no lapse of its own: said
            // of its part all the same, to the member who answered.
            Err(Stop::No(why)) if bundle && member => {
                let what = bundled_what(&ask.parts[at].blocks).unwrap_or_else(|| "A change in this ask".to_owned());
                return stopped(ask, at, &format!("\u{201c}{what}\u{201d} could not be made ({why})."));
            }
            Err(other) => return Err(other),
        }
        if ask.state == AskState::Withdrawn {
            if bundle {
                let why = ask.withdrawn.as_ref().map(|w| w.note.clone()).unwrap_or_default();
                return stopped(ask, at, &why);
            }
            break;
        }
    }
    Ok(())
}

/// Whether an answer is a yes not used yet.
fn said_yes(part: &Part) -> bool {
    part.answer.as_ref().is_some_and(|given| approves(&given.value) && given.used.is_none())
}

/// Whether an answer to a change says yes to it: a yes, or `always` on a
/// remote command (`ask::answer_part` takes it on no other change part),
/// which starts it as a yes does.
pub(crate) fn approves(value: &AnswerValue) -> bool {
    matches!(value, AnswerValue::Yes | AnswerValue::Always { .. })
}

/// Whether every required part of an ask whose parts go together is
/// answered, so its yeses are made: what a setting's ask always waited on.
pub(crate) fn together_ready(ask: &Ask) -> bool {
    ask.parts.iter().filter(|p| p.required).all(|p| p.answer.is_some())
}

/// Whether an ask whose parts go together will be stopped whole when its
/// settings are made ([`bundle_lapse`]): a proposed routine or a memory
/// switch in it is then not made either. Only once every required part is
/// answered.
pub(crate) fn together_lapses(ctx: &Ctx, ask: &Ask) -> R<bool> {
    if !ask.together || !together_ready(ask) || bundle_yeses(ask) < 2 {
        return Ok(false);
    }
    let targets: Vec<usize> = ask.parts.iter().enumerate().filter(|(_, p)| asks(&p.spec) && said_yes(p)).map(|(at, _)| at).collect();
    if targets.is_empty() {
        return Ok(false);
    }
    Ok(bundle_lapse(ctx, ask, &targets)?.is_some())
}

/// How many yeses of a bundle are made in this step, across every kind of
/// change it carries: the unused ones, and those an outcome, a routine or
/// a memory switch already used in this same step (they are made before
/// the settings, `ask::answer_part`), so a setting refused now rolls them
/// back with it.
fn bundle_yeses_this_step(ask: &Ask, now: Millis) -> usize {
    ask.parts
        .iter()
        .filter(|p| {
            p.answer.as_ref().is_some_and(|given| approves(&given.value) && (given.used.is_none() || given.used == Some(now)))
                && matches!(p.spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. } | ChangeOf::Outcome { .. } | ChangeOf::Routine { .. } | ChangeOf::Memory { .. }), .. })
        })
        .count()
}

/// How many unused yeses an ask holds across every kind of change a
/// bundle carries: a setting, an outcome, a routine or a memory switch.
/// Two or more in an ask whose parts go together are one bundle, made
/// whole or not at all.
fn bundle_yeses(ask: &Ask) -> usize {
    ask.parts
        .iter()
        .filter(|p| said_yes(p) && matches!(p.spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. } | ChangeOf::Outcome { .. } | ChangeOf::Routine { .. } | ChangeOf::Memory { .. }), .. }))
        .count()
}

/// The first of a bundle's yeses whose row changed since the ask was
/// raised, so the bundle is no longer what the member read: a role changed
/// or removed, as a role's change alone lapses (`role_update_lapsed`), or
/// dictation or read aloud no longer as its part showed it
/// (`dictation_lapsed`, `tts_lapsed`). With the
/// note for the member and the words for the thread that asked. A project's
/// role is said with its project, as a bundle may change one of the same
/// name in each of several, and the workspace's as the workspace's where the
/// bundle spans places. One the thread that asked no longer sees
/// ([`Viewer::sees_role`]: a project's sealed away, the workspace's once the
/// thread is behind a wall or straddles one, any once the thread is gone) is
/// said as one removed is, naming neither.
fn bundle_lapse(ctx: &Ctx, ask: &Ask, targets: &[usize]) -> R<Option<(usize, String, String)>> {
    // A role is read again and proposed anew with `settings_propose`;
    // dictation's settings (plural) with `dictation_status`, and read
    // aloud's with `tts_status`, never `settings_propose`, which carries no
    // change of either.
    const ROLE_ANEW: &str = "Read it again and, if your changes still apply, propose them anew with settings_propose.";
    const DICTATION_ANEW: &str = "Read them again with dictation_status and, if your changes still apply, propose them anew.";
    const TTS_ANEW: &str = "Read them again with tts_status and, if your changes still apply, propose them anew.";
    for at in targets {
        let Some(command) = change(&ask.parts[*at].spec) else { continue };
        let (gone, what, anew) = match command {
            Command::RoleUpdate(update) => match ctx.get::<Role>(update.role.as_str())? {
                Some(role) if role.rev > ask.created_rev => {
                    let seen = match asking_thread(ask) {
                        Some(asker) => match ctx.get::<Thread>(asker.as_str())? {
                            Some(row) => Viewer::thread(ctx, &row)?.sees_role(ctx, &role)?,
                            None => false,
                        },
                        // Nobody asked for it: nobody is told of it.
                        None => true,
                    };
                    let what = format!("the role {}", role.name);
                    match &role.scope {
                        _ if !seen => (true, "a role".to_owned(), ROLE_ANEW),
                        Scope::Project { project } => (false, title_in(ctx, what, Some(project))?, ROLE_ANEW),
                        Scope::Workspace if spans_places(ctx, ask)? => (false, title_in(ctx, what, None)?, ROLE_ANEW),
                        Scope::Workspace => (false, what, ROLE_ANEW),
                    }
                }
                Some(_) => continue,
                None => (true, "a role".to_owned(), ROLE_ANEW),
            },
            Command::DictationSetTranscription(_) if dictation_drifted(ctx, ask.created_rev, &ask.parts[*at].spec)? => (false, "dictation's settings".to_owned(), DICTATION_ANEW),
            Command::TtsSetConfig(_) if tts_drifted(ctx, ask.created_rev, &ask.parts[*at].spec)? => (false, "read aloud's settings".to_owned(), TTS_ANEW),
            _ => continue,
        };
        let how = if gone { "was removed" } else { "changed" };
        let mut said = what.chars();
        let what_cap: String = said.next().map(|first| first.to_uppercase().chain(said).collect()).unwrap_or_default();
        // Of one gone, what is true of one sealed away from the asker too: the
        // asker reads this as well.
        let since = if gone { format!("{what_cap} can no longer be changed as asked") } else { format!("{what_cap} {how} after this was asked") };
        return Ok(Some((
            *at,
            format!("{since}, so none of these changes were made. The thread will propose them again if they still apply."),
            format!("Your changes were not made, none of them: {what} {how} after you proposed them. {anew}"),
        )));
    }
    Ok(None)
}

/// One setting's yes, made: the part at `at` is a setting said yes to and
/// not used. In a bundle (`bundle`), what was asked about was checked for
/// changes before any part was made ([`bundle_lapse`]), so a role changed
/// by an earlier part of the same bundle does not stop a later one.
fn answered_one(ctx: &mut Ctx, ask: &mut Ask, at: usize, bundle: bool) -> R<()> {
    let Some(mut command) = change(&ask.parts[at].spec).cloned() else {
        return Ok(());
    };
    // Asked before a thread's own `thread.allow_paths` was kept naming it,
    // the thread was left out: it is the one that asked.
    if let Command::ThreadAllowPaths(a) = &mut command {
        if a.thread.is_none() {
            a.thread = ask.thread.clone().or_else(|| match &ask.raised.by {
                Actor::Thread { thread } => Some(thread.clone()),
                _ => None,
            });
        }
    }
    // A role's change that stays on the source one before it in this ask put
    // the role on names it from here, and one that would not stay on a source
    // none puts it on says nothing of it: made, recorded and told so.
    if let Command::RoleUpdate(a) = &mut command {
        let source = source_as_made(ask, at, a);
        if a.source != source {
            a.source = source;
            if let PartSpec::Change { of: Some(ChangeOf::Setting { command: kept }), .. } = &mut ask.parts[at].spec {
                **kept = command.clone();
            }
        }
    }
    // A job asked of Hive is Hive's to say yes to, while it still may
    // (`hive_may_start`): the hub starts it (`hub_finishes`). Every other
    // setting is the member's.
    let hive_job = match (&ctx.actor, &command) {
        (Actor::Thread { thread }, Command::JobStart(job)) if ask.for_hive.is_some() => Some((thread.clone(), job.clone())),
        _ => None,
    };
    if let Some((hive, job)) = &hive_job {
        if !hive_may_start(ctx, ask, hive, job)? {
            return ctx::not_allowed(HIVE_MAY_NOT_DECIDE);
        }
    }
    let member = ctx.actor.member().cloned();
    if member.is_none() && hive_job.is_none() {
        return ctx::not_allowed("a setting is the member's to answer");
    }
    // A setting a thread asked for is weighed again at the yes as that
    // thread, through the guard every command of its meets (`guard`) and
    // the wall checks `by_thread` made before it asked (`asked_rows_seen`),
    // before anything of it is done or read as the member, and before the
    // hub is left its part (`hub_finishes`): walls may have moved while
    // the ask was open (a project sealed, a connection's reach narrowed,
    // the asker moved behind a wall or left straddling one, the asker
    // removed). What it would now refuse closes the ask with the yes
    // spent, and nothing of it is done; the thread is told why as it may
    // read it, never by the name of a row kept from it. A row sealed away
    // from the asker and one removed are refused alike. Ahead of each
    // command's own lapses (a role or a pinned page changed since, a
    // routine's programs), whose words name the row: one sealed away is
    // never named. A routine's making or change is only ever a thread's
    // ask: with no asking thread to weigh it as, nothing is made.
    if let Some(asker) = weighed_as(ask, &command) {
        let checked = match asker {
            Some(thread) => asked_again(ctx, thread, &command),
            None => Err(Stop::No(Rejected::NotAllowed {
                reason: "no thread asked for it".into(),
            })),
        };
        match checked {
            Ok(()) => {}
            Err(Stop::No(why)) => {
                // Whose doing the refusal is (invariant 9), as a lapse in
                // `apply_answered` is: the ask's withdrawal and what the
                // thread is told say whose run it was.
                let previous = ctx.acting_for.clone();
                if previous.is_none() {
                    ctx.acting_for = answered_routine(ctx, ask)?;
                }
                let refused = asked_again_refused(ctx, ask, at, &command, &why);
                ctx.acting_for = previous;
                return refused;
            }
            Err(other) => return Err(other),
        }
    }
    // A sandbox provider's Linux ceilings, asked while they were as the ask
    // shows them: if they have moved since (the member in Settings, another
    // ask's yes) or the provider is gone, the yes would set what he never
    // read. Ahead of the hub's part, which would send it all the same: the
    // yes is spent, so the hub finishes nothing.
    if let Command::SandboxProviderUpdate(a) = &command {
        if let Some(name) = sandbox_sizing_drifted(ctx, ask, at, a)? {
            // Whose doing the lapse is (invariant 9), as for a refusal above.
            let previous = ctx.acting_for.clone();
            if previous.is_none() {
                ctx.acting_for = answered_routine(ctx, ask)?;
            }
            let lapsed = sandbox_sizing_lapsed(ctx, ask, at, name.as_deref());
            ctx.acting_for = previous;
            return lapsed;
        }
    }
    // What needs the hub as well is left for it: it sends the command
    // again as this member, through the way in his own goes (a token is
    // minted for him alone, a sandbox stopped, a line cut), and marks the
    // answer used once it is done. The record alone would skip that.
    if pill_proto::hub_finishes(&command) {
        // A job asked before its id was kept in the ask gets one now, kept
        // there: the hub starts it under that id, and the thread that
        // asked is told it with the answer.
        if let Command::JobStart(job) = &mut command {
            if job.id.is_none() {
                job.id = Some(ctx.new_id(RowKind::Job, &None)?);
                if let PartSpec::Change { of: Some(ChangeOf::Setting { command: kept }), .. } = &mut ask.parts[at].spec {
                    **kept = command.clone();
                }
            }
        }
        return Ok(());
    }
    // Whose doing it is (invariant 9): the run that raised the ask, or the
    // run any of its answers was given on (the owner's assistant thread or
    // Hive answering on a routine's turn), its change's yes or another part
    // it needs, in whatever order they came. Everything applying it writes
    // says so: its own events, its `setting.changed` line, and what a
    // lapsed one tells. Already on a run's behalf, that run's it stays.
    // Put back on every way out, a refusal or a lapse too, so no answer
    // after it in the same step is taken as that run's.
    let previous = ctx.acting_for.clone();
    if previous.is_none() {
        ctx.acting_for = answered_routine(ctx, ask)?;
    }
    let applied = apply_answered(ctx, ask, at, command, member, bundle);
    ctx.acting_for = previous;
    applied
}

/// The routine whose run a setting's ask is ([`answered`]): the run that
/// raised it, else the first of its answered parts whose answer was given
/// on a run's doing ([`super::routine::approval_routine`]).
pub(crate) fn answered_routine(ctx: &Ctx, ask: &Ask) -> R<Option<RoutineId>> {
    if let Some(routine) = super::routine::ask_routine_provenance(ctx, ask)? {
        return Ok(Some(routine));
    }
    for given in ask.parts.iter().filter(|p| p.answer.is_some()) {
        if let Some(routine) = super::routine::approval_routine(ctx, &ask.id, &given.id, None)? {
            return Ok(Some(routine));
        }
    }
    Ok(None)
}

/// A setting's change the member said yes to, applied by the record as
/// him ([`answered`]): unless it lapsed since it was asked, it is done and
/// a `setting.changed` line says so.
fn apply_answered(ctx: &mut Ctx, ask: &mut Ask, at: usize, command: Command, member: Option<MemberId>, prechecked: bool) -> R<()> {
    // A pinned page's change, asked while the page was at one version: if
    // it has moved on or been archived since, the change cannot be made as
    // asked. The ask is closed, the member told why in plain words, and
    // the thread told to read the page again and propose anew.
    // A role's change, asked while the role was as the ask says: if the
    // role has changed since (the member, or anything else) or is gone,
    // the change is no longer what the member read. The ask is closed,
    // the member told why, and the thread told to propose it anew.
    // In a bundle weighed whole before any part of it was made
    // (`prechecked`), a role an earlier part of it changed is not read as
    // changed since.
    if let (Command::RoleUpdate(update), false) = (&command, prechecked) {
        match ctx.get::<Role>(update.role.as_str())? {
            Some(role) if role.rev > ask.created_rev => {
                let place = role_place(ctx, ask, &role)?;
                return role_update_lapsed(ctx, ask, at, Some((&role.name, &place)));
            }
            None => return role_update_lapsed(ctx, ask, at, None),
            Some(_) => {}
        }
    }
    // Where dictation sends speech, asked while it was as the ask shows it
    // (its `before`, `plain::dictation_before`): if it has changed since
    // (the member, another ask's yes, a thread on his word), the yes would
    // set it over what he never read. The ask is closed, the member told
    // why, the thread told to read dictation again and propose anew. In a
    // bundle weighed whole first (`prechecked`), an earlier part's change
    // is not read as one since.
    if let (Command::DictationSetTranscription(_), false) = (&command, prechecked) {
        if dictation_drifted(ctx, ask.created_rev, &ask.parts[at].spec)? {
            return dictation_lapsed(ctx, ask, at);
        }
    }
    // Where read aloud sends the words it speaks, the same (its `before`,
    // `plain::tts_before`): a yes to a key alone never binds it to a
    // provider or address the ask did not show.
    if let (Command::TtsSetConfig(_), false) = (&command, prechecked) {
        if tts_drifted(ctx, ask.created_rev, &ask.parts[at].spec)? {
            return tts_lapsed(ctx, ask, at);
        }
    }
    // A list of the member's own themes, asked while he had those the ask
    // says it deletes or overwrites: if his yes would take one it never
    // said, the ask is closed, he is told why, and the thread told to
    // propose it anew.
    if let Command::MemberSetUiPrefs(update) = &command {
        if themes_unread(ctx, ask, member.as_ref(), update)? {
            return themes_lapsed(ctx, ask, at);
        }
    }
    // A View's folders, asked for the View on one sidebar, on a machine its
    // work reached: moved, gone or walled off since, the yes gives nothing.
    if let Command::SidebarPageAllowPaths(asked) = &command {
        if super::sidebar_page::allow_paths_drifted(ctx, asked)? {
            return view_paths_lapsed(ctx, ask, at);
        }
    }
    // A change to a routine's programs, asked while they were as the ask
    // shows them: if they have changed since (the member, or anything
    // else) or the routine is gone, the yes would overwrite what he never
    // read. The ask is closed, the member told why, the thread told to
    // propose it anew. A routine's runs change its row all the time, so
    // its programs are compared, not its revision; and any change to its
    // definition since the ask was raised (its `routine.updated`) lapses
    // it too, though a row the asker does not see reads the same after it.
    // A place folded into another (`place_refs::fold`) rewrites the row
    // with no `routine.updated`: it lapses the ask only when what the asker
    // reads changes (`routine::programs_unchanged`).
    if let Command::RoutineUpdate(update) = &command {
        let before = match &ask.parts[at].spec {
            PartSpec::Change { before, .. } => before.clone(),
            _ => String::new(),
        };
        // Read as the thread that asked read it: what it may see of the
        // threads the routine names. It is there (the guard above refuses
        // a routine without one), and still sees the routine, so its name
        // is the thread's to read.
        let asker = asking_thread(ask).map(|thread| Actor::Thread { thread });
        let by = asker.map(|asker| std::mem::replace(&mut ctx.actor, asker));
        let unchanged = super::routine::programs_unchanged(ctx, update, &before, ask.created_rev);
        if let Some(by) = by {
            ctx.actor = by;
        }
        if !unchanged? {
            let name = routine_seen_name(ctx, ask, &command)?;
            return routine_update_lapsed(ctx, ask, at, name.as_deref());
        }
    }
    // A pinned page's change or a pin, asked about one page: if no page is
    // at its slug now, or the page there was made after the ask (another
    // page took the slug), the change is not made on a page the member
    // never read. A move of the page itself takes the ask with it
    // (`wiki::follow_asks`); this catches whatever else freed the slug.
    let asked_page = match &command {
        Command::WikiWrite(w) => WikiOf::from_parts(w.project.as_ref(), w.contact.as_ref()).map(|of| (of, w.slug.trim().to_owned(), "changed")),
        Command::WikiPin(p) => WikiOf::from_parts(p.project.as_ref(), p.contact.as_ref()).map(|of| (of, p.slug.trim().to_owned(), if p.pinned { "pinned" } else { "unpinned" })),
        _ => None,
    };
    if let Some((of, slug, done)) = asked_page {
        match super::wiki::page_in(ctx, &of, &slug)? {
            Some(page) if page.created_rev <= ask.created_rev => {}
            _ => return wiki_page_gone_lapsed(ctx, ask, at, &slug, done),
        }
    }
    if let Command::WikiWrite(_) = &command {
        match super::run(ctx, &command) {
            Ok(_) => {}
            Err(Stop::No(Rejected::WikiConflict { slug, title, .. })) => {
                return wiki_write_lapsed(ctx, ask, at, &slug, &title, false);
            }
            Err(Stop::No(Rejected::WikiArchived { slug, title, .. })) => {
                return wiki_write_lapsed(ctx, ask, at, &slug, &title, true);
            }
            Err(other) => return Err(other),
        }
    } else if let Command::WikiMove(move_of) = &command {
        // A move checked again at the yes, compare-and-set on what the
        // member read (`WikiMove::expect`): a page added under its folder,
        // moved out or renamed since, a pinned page that now links to one
        // or no longer does, or a target slug now taken refuses it before
        // anything changes, and the ask is closed with why.
        match super::run(ctx, &command) {
            Ok(_) => {}
            Err(Stop::No(why)) => return wiki_move_lapsed(ctx, ask, at, move_of, &why.to_string()),
            Err(other) => return Err(other),
        }
    } else if let Command::RoleUpdate(update) = &command {
        // A role's change the record now refuses, though the role itself
        // is as it was (a harness removed, a model's efforts changed
        // since): it cannot be made as asked. The ask is closed and the
        // thread told, never left open on a yes that cannot run.
        // `role.update` writes nothing before it refuses.
        match super::run(ctx, &command) {
            Ok(_) => {}
            Err(Stop::No(_)) => {
                // Why, as the thread that asked may be told it: the
                // member's refusal names what he sees (a sealed project
                // handing the role a gate), so the change is checked again
                // as the thread, and never told at all without one.
                let why = match ask.thread.clone() {
                    Some(thread) => {
                        let by = std::mem::replace(&mut ctx.actor, Actor::Thread { thread });
                        let checked = super::setup::role_update_checked(ctx, update);
                        ctx.actor = by;
                        match checked {
                            Ok(_) => None,
                            Err(Stop::No(why)) => Some(why.to_string()),
                            Err(other) => return Err(other),
                        }
                    }
                    None => None,
                };
                let named = match ctx.get::<Role>(update.role.as_str())? {
                    Some(role) => Some((role_place(ctx, ask, &role)?, role.name)),
                    None => None,
                };
                return role_update_refused(ctx, ask, at, named.as_ref().map(|(place, name)| (name.as_str(), place.as_str())), why.as_deref());
            }
            Err(other) => return Err(other),
        }
    } else if let (true, Some(asker)) = (super::remote::moves_threads(&command), asking_thread(ask)) {
        match apply_moved(ctx, &asker, &command)? {
            // The thread it started, told by its id: the ask's answer names
            // none.
            Ok(Some(made)) => crate::hub::queue_told(ctx, &asker, &format!("The thread you asked for was started, as `{}`.", made.id))?,
            Ok(None) => {}
            Err(why) => return setting_refused(ctx, ask, at, &command, None, &why.to_string()),
        }
    } else if let Command::ProjectCreate(create) = &command {
        // Made with a team that runs, its setup discussion opened on whose
        // idea it was; both ids kept on the part, so the thread that asked
        // is told where to send the member (`ask::asked_project`).
        let asker = match asking_thread(ask) {
            Some(thread) => ctx.get::<Thread>(thread.as_str())?,
            None => None,
        };
        // A model of its team that stopped running since (its harness or
        // account removed) can no longer be made as he read it: the ask is
        // closed, never left open on a yes that cannot run.
        let create = match super::project::still_runs(ctx, create) {
            Ok(create) => create,
            Err(Stop::No(why)) => return project_create_lapsed(ctx, ask, at, &create.name, &why.to_string()),
            Err(other) => return Err(other),
        };
        let made = super::project::create_asked(ctx, &create, asker.as_ref())?;
        if let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &mut ask.parts[at].spec {
            **command = Command::ProjectCreate(made);
        }
    } else if let Command::SourceAdd(_) = &command {
        // A folder added since, or there all along with its path written
        // another way, leaves nothing to add; one whose harness was removed
        // since it was asked (`proposal_checked` refuses one unknown then)
        // can no longer be added as asked. No yes could run either, so the
        // ask is closed. What is refused for how this yes was given (the
        // hub's local key, for another machine's folder:
        // `direct::held_to_a_device`) leaves it open, for a yes from a
        // paired device. `source.add` writes nothing before it refuses.
        match super::run(ctx, &command) {
            Ok(_) => {}
            Err(Stop::No(Rejected::Exists { .. })) => return source_add_lapsed(ctx, ask, at, &command),
            Err(Stop::No(why @ Rejected::Invalid { .. })) => return setting_refused(ctx, ask, at, &command, None, &why.to_string()),
            Err(other) => return Err(other),
        }
    } else {
        let out = super::run(ctx, &command);
        told_to_answerer(ctx, &command, out)?;
    }
    if let Some(given) = &mut ask.parts[at].answer {
        given.used = Some(ctx.now);
    }
    let by = ask.raised.by.clone();
    let thread = ask.thread.clone();
    let about = match &thread {
        Some(thread) => RowRef::new(RowKind::Thread, thread.to_string()),
        None => ctx::row_ref(&*ask),
    };
    ctx.emit(
        EventKind::SettingChanged,
        about,
        json!({ "command": command.name(), "by": by, "asked_by": member, "thread": thread, "ask": ask.id }),
    );
    Ok(())
}

/// A pinned page's change the member said yes to, which can no longer be
/// made as asked: the page changed (or was archived) after the thread
/// proposed it. The yes is spent, the ask closed with why, and the thread
/// that asked is told to read the page again and propose its change anew.
fn wiki_write_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, slug: &str, title: &str, archived: bool) -> R<()> {
    let (note, told) = if archived {
        (
            format!("{title} was archived after this was asked, so the change was not made."),
            format!("Your change to the pinned wiki page \"{title}\" was not made: the page was archived after you proposed it. Leave it, or ask the member to unarchive it first."),
        )
    } else {
        (
            format!("{title} changed after this was asked, so the change was not made. The thread will read it again and propose its change anew."),
            format!("Your change to the pinned wiki page \"{title}\" was not made: the page changed after you proposed it. Read it again with wiki_read(\"{slug}\"), merge your change into what it says now, and propose it again with wiki_write."),
        )
    };
    lapsed(ctx, ask, at, &note, told, "wiki-write-lapsed")
}

/// A pinned page's change or a pin the member said yes to, whose page is
/// no longer at the slug asked about (moved, or the slug taken by another
/// page since): not made. The yes is spent, the ask closed, and the thread
/// told to find the page again.
fn wiki_page_gone_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, slug: &str, done: &str) -> R<()> {
    let note = format!("The page at {slug} is no longer the one this was asked about (it was moved or replaced), so it was not {done}.");
    let told = format!("Your request about the wiki page \"{slug}\" was not carried out: the page you asked about is no longer at that slug (it was moved or replaced after you asked). Find it with `wiki_index`, read it again and ask anew if it still applies.");
    lapsed(ctx, ask, at, &note, told, "wiki-page-gone")
}

/// A move of pinned wiki pages the member said yes to, which can no
/// longer be made as asked: the wiki changed after the thread proposed it.
/// The yes is spent, the ask closed, and the thread told why.
fn wiki_move_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, move_of: &WikiMove, why: &str) -> R<()> {
    let (from, to) = (move_of.from.trim(), move_of.to.trim());
    let note = format!("The wiki changed after this was asked, so nothing was moved from {from} to {to}.");
    let told = format!("Your move of the wiki pages at \"{from}\" to \"{to}\" was not made: the wiki changed after you proposed it ({why}). Read `wiki_index` again and propose the move anew if it still applies.");
    lapsed(ctx, ask, at, &note, told, "wiki-move-lapsed")
}

/// Where a role is, after its name (" in The office move"), for an ask whose
/// changes are in several places: empty for any other, and for one whose
/// project has no name.
fn role_place(ctx: &Ctx, ask: &Ask, role: &Role) -> R<String> {
    if !spans_places(ctx, ask)? {
        return Ok(String::new());
    }
    title_in(
        ctx,
        String::new(),
        match &role.scope {
            Scope::Project { project } => Some(project),
            Scope::Workspace => None,
        },
    )
}

/// A role's change whose yes came after the role changed or was removed:
/// not made. The member is told why; the thread that asked is told to
/// read the role again and propose its change anew. `named`: the role's name
/// and where it is ([`role_place`]).
fn role_update_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, named: Option<(&str, &str)>) -> R<()> {
    let (note, told) = match named {
        Some((name, place)) => (
            format!("The role {name}{place} changed after this was asked, so the change was not made. The thread will propose it again if it still applies."),
            format!("Your change to the role \"{name}\"{place} was not made: the role changed after you proposed it. Read the role again and, if your change still applies, propose it anew with role_update."),
        ),
        None => (
            // Said alike for a role removed and one sealed away from the
            // thread that asked (`asked_again_refused`): true of both.
            "The change to the role can no longer be made as asked, so it was not made.".to_owned(),
            "Your change to a role was not made: the role was removed after you proposed it.".to_owned(),
        ),
    };
    lapsed(ctx, ask, at, &note, told, "role-update-lapsed")
}

/// A role's change whose yes the record refused, though the role was as
/// the ask showed it: what it names changed since (a harness removed, a
/// model's efforts). Not made; the member is told so in plain words, and
/// the thread that asked is told why (`why`, as it may read it) and to
/// read the role again and propose its change anew.
fn role_update_refused(ctx: &mut Ctx, ask: &mut Ask, at: usize, named: Option<(&str, &str)>, why: Option<&str>) -> R<()> {
    let why = why.map(|why| format!(" ({why})")).unwrap_or_default();
    let (note, told) = match named {
        Some((name, place)) => (
            format!("The change to the role {name}{place} can no longer be made as asked, so it was not made. The thread will propose it again if it still applies."),
            format!("Your change to the role \"{name}\"{place} was not made: it could no longer be made as you proposed it{why}. Read the role again and, if your change still applies, propose it anew with role_update."),
        ),
        None => (
            "The change to the role can no longer be made as asked, so it was not made.".to_owned(),
            format!("Your change to a role was not made: it could no longer be made as you proposed it{why}."),
        ),
    };
    lapsed(ctx, ask, at, &note, told, "role-update-lapsed")
}

/// A new project the member said yes to, whose team can no longer run as
/// asked (`why`): nothing is made, the ask is closed, and the thread that
/// asked is told to propose it again.
fn project_create_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, name: &str, why: &str) -> R<()> {
    let name = name.trim();
    let note = format!("A model chosen for {name} no longer runs, so the project was not made. The thread will propose it again if it still applies.");
    let told = format!("The project \"{name}\" was not made: a model its team was asked with no longer runs ({why}). If it still applies, propose it anew with project_create, leaving `hive` and `workhorse` out to have them filled.");
    lapsed(ctx, ask, at, &note, told, "project-create-lapsed")
}

/// The thread that asked for a setting (to make or change a routine, among
/// others): the ask's thread, or the thread that raised it.
pub(crate) fn asking_thread(ask: &Ask) -> Option<ThreadId> {
    ask.thread.clone().or_else(|| match &ask.raised.by {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    })
}

/// Whether a setting's yes is weighed again as the thread that asked for
/// it (`asked_again`), and as which: every setting a thread raised the ask
/// for (`by_thread`, a pinned page's change or move), and a routine's
/// making or change whoever raised it, which is only ever a thread's ask
/// (`None` inside: no thread to weigh it as, so it is refused). A setting
/// the record or the hub raised the ask for itself (a failing routine
/// turned on again) is the member's own and not weighed.
fn weighed_as(ask: &Ask, command: &Command) -> Option<Option<ThreadId>> {
    let thread_asked = matches!(ask.raised.by, Actor::Thread { .. });
    let routine = matches!(command, Command::RoutineCreate(_) | Command::RoutineUpdate(_));
    (thread_asked || routine).then(|| asking_thread(ask))
}

/// A setting a thread asked for, weighed again as that thread, as it would
/// be if the thread sent it now: through `guard`, then the wall checks
/// `by_thread` made before it asked (`asked_rows_seen`). The id the record
/// minted for a job and kept in the ask is no id the thread chose
/// (`CHOSEN_ID_REFUSED`): it is left out of the weighing. A thread no
/// longer there is refused as itself not being there (`guard`). What still
/// uses a row to be removed is left to the removal itself ([`removal_told`]):
/// made as the member, who is told of each.
fn asked_again(ctx: &mut Ctx, thread: ThreadId, command: &Command) -> R<()> {
    let mut command = command.clone();
    if let Command::JobStart(job) = &mut command {
        job.id = None;
    }
    let by = std::mem::replace(&mut ctx.actor, Actor::Thread { thread: thread.clone() });
    let checked = rows_guarded(ctx, &command).and_then(|()| {
        let row: Thread = ctx.need(thread.as_str())?;
        asked_rows_seen(ctx, &row, &command)
    });
    ctx.actor = by;
    checked
}

/// The wall checks `by_thread` (and `routine::make_reach`, for a new
/// connection's reach) makes of a thread's setting before it asks the
/// member: the machines the setting names (`machines_seen`, which `guard`
/// makes too), and those `guard` does not make itself: the thread it names,
/// the project it is about (read from the rows it names as well,
/// `project_in`), the resource it names by its id (`reach_target_of`), the
/// rows a role's change or a new role names (`role_rows_seen_in`), a new
/// connection's reach (`routine::reach_seen`), what a new project is handed
/// (`new_project_hands_over`), and a contact's wiki a page's change, move or
/// pin names (`wiki::scope_to_write`, `wiki::scope_to_read`). Each of those checks
/// says to keep in step with this one where it is made at raise time. One
/// not there and one the thread does not see, across a sealed wall either
/// way, are refused alike, as that row not being there. Run on the
/// member's yes (`asked_again`), so what held when he was asked still
/// holds when it is done. A job that touches a machine is weighed again
/// whole (`job::checked`): it fails closed on walls moved since (an
/// Isolated VM, a reader, reach, a machine off, paused or revoked) and on
/// a sandbox, provider or pull that no longer holds. So is a device's
/// link to its machine (`pairing::device_linkable`).
fn asked_rows_seen(ctx: &Ctx, row: &Thread, command: &Command) -> R<()> {
    machines_seen(ctx, row, command)?;
    let mine = super::reach::reaching(ctx, row)?;
    if let Some(target) = thread_of(command) {
        let seen = match ctx.get::<Thread>(target.as_str())? {
            Some(other) => other.id == row.id || sees_thread(&mine, &super::reach::reaching(ctx, &other)?),
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound {
                row: RowRef::new(RowKind::Thread, target.to_string()),
            });
        }
    }
    let named = named_row(ctx, command)?;
    if let Some(named) = &named {
        if !named.found || !home_view_seen(ctx, row, named)? {
            return no(Rejected::NotFound { row: named.row.clone() });
        }
        for project in &named.projects {
            if (row.project.as_ref() != Some(project) || straddles(&mine)) && !sees_thread(&mine, &super::reach::of_work(ctx, Some(project))?) {
                return no(Rejected::NotFound { row: named.row.clone() });
            }
        }
    }
    if let Some(project) = project_in(ctx, command)?.filter(|_| !matches!(command, Command::ProjectCreate(_))) {
        let seen = ctx.get::<Project>(project.as_str())?.is_some() && sees_thread(&mine, &super::reach::of_work(ctx, Some(&project))?);
        if !seen {
            let missing = match (project_of(command), named) {
                (None, Some(named)) => named.row,
                _ => RowRef::new(RowKind::Project, project.to_string()),
            };
            return no(Rejected::NotFound { row: missing });
        }
    }
    if let Some(target) = reach_target_of(command) {
        let (_, reach) = super::reach::reach_of(ctx, &target)?;
        if !reach_seen(ctx, &mine, &reach)? {
            return no(Rejected::NotFound { row: target.row() });
        }
    }
    integration_rows_seen(ctx, row, command)?;
    if let Command::NodeRemoteCommandsConfigure(a) = command {
        super::remote::configure_seen(ctx, row, a)?;
    }
    // A job in a sandbox already running, kept across a sealed wall from
    // the thread that asked: refused as he says yes, never as the thread
    // asks, which would tell it the sandbox is there
    // (`job::approved_kept_seen`, made again as the job starts).
    if let Command::JobStart(a) = command {
        super::job::approved_kept_seen(ctx, row, a)?;
    }
    super::folder_access::seen(ctx, row, command)?;
    // A device signed out since, or a machine the thread is told of that no
    // device runs on (its project's Agent-Managed server): refused here, so
    // the ask closes, never by the change itself, which would leave it open
    // on a yes that cannot be done. A machine revoked, or found to be a cloud
    // sandbox, is not there to the thread (`machines_seen`, above).
    if let Command::DeviceSetNode(a) = command {
        super::pairing::device_linkable(ctx, a)?;
    }
    // A job that touches a machine, weighed again as the thread that asked
    // (`job::checked`, as `by_thread` weighed it before it asked): the
    // hub starts it as the member, whose start weighs no caller, so a
    // thread since moved into an Isolated VM, made a reader, sealed off
    // from the machine, or a machine since turned off, paused or revoked,
    // starts nothing on it.
    if let Command::JobStart(a) = command {
        if a.sandbox.as_ref().is_none_or(JobSandbox::on_machine) {
            super::job::checked(ctx, a)?;
        }
    }
    // A contact's wiki, checked where it is worked out (`wiki::scope_to_write`
    // for a write or a move, `wiki::scope_to_read` for a pin, as `by_thread`
    // names it): a thread since moved behind a wall reaches no contact wiki.
    match command {
        Command::WikiWrite(WikiWrite { contact: Some(contact), .. }) | Command::WikiMove(WikiMove { contact: Some(contact), .. }) => {
            crate::wiki::scope_to_write(ctx.conn, &ctx.actor, None, Some(contact))?;
        }
        Command::WikiPin(WikiPin { contact: Some(contact), .. }) => {
            crate::wiki::scope_to_read(ctx.conn, &ctx.actor, None, Some(contact))?;
        }
        _ => {}
    }
    match command {
        // The API provider its source names too, which `chosen_source` holds
        // to the thread's reach as it asks, and to none as the member's yes
        // is made.
        Command::RoleUpdate(a) => {
            role_rows_seen(ctx, row, &mine, a)?;
            if a.source.is_none() {
                return Ok(());
            }
            let harness = match &a.harness {
                Some(harness) => Some(harness.clone()),
                None => ctx.get::<Role>(a.role.as_str())?.and_then(|role| role.harness),
            };
            super::account::source_reached(ctx, row, harness.as_deref(), a.source.as_deref())
        }
        Command::RoleCreate(a) => {
            role_rows_seen_in(ctx, row, &mine, Some(&a.picks_up), Some(&a.may_use))?;
            super::account::source_reached(ctx, row, a.harness.as_deref(), a.source.as_deref())
        }
        // Asked in the open, the thread sealed off since: what it hands the
        // project crosses no wall raised meanwhile.
        Command::ProjectCreate(a) => new_project_hands_over(&mine, a),
        // A new connection's reach, checked where it is worked out
        // (`routine::make_reach`), not by `guard` nor `by_thread`: the ask
        // always keeps the reach it was worked out to.
        Command::ConnectionMake(ConnectionMake { reach: Some(reach), .. }) => super::routine::reach_seen(ctx, row, &mine, reach),
        _ => Ok(()),
    }
}

/// A setting whose yes the record refused when weighed again as the thread
/// that asked (`asked_again`): not done. The member is told so in plain
/// words, and the thread told why (`why`, as it reads it), naming only
/// what it may read. A routine's, in a routine's words; a role's change, as
/// a role's: as one removed when the role is no longer the thread's to see
/// (refused as no role), so a role sealed away reads as one removed.
fn asked_again_refused(ctx: &mut Ctx, ask: &mut Ask, at: usize, command: &Command, why: &Rejected) -> R<()> {
    match command {
        Command::RoutineCreate(_) | Command::RoutineUpdate(_) => {
            let name = routine_seen_name(ctx, ask, command)?;
            routine_setting_refused(ctx, ask, at, command, name.as_deref(), &why.to_string())
        }
        Command::RoleUpdate(update) => match why {
            Rejected::NotFound { row } if row.kind == RowKind::Role && row.id == update.role.as_str() => role_update_lapsed(ctx, ask, at, None),
            _ => role_update_refused(ctx, ask, at, None, Some(&why.to_string())),
        },
        _ => {
            // Named only while the thread that asked still sees what it is
            // about: it reads the note too.
            let named = match (why, asking_thread(ask)) {
                (Rejected::NotFound { .. }, _) | (_, None) => None,
                (_, Some(asker)) => {
                    let seen = match project_in(ctx, command)? {
                        Some(project) => thread_sees_project(ctx, &asker, &project)?,
                        None => match ctx.get::<Thread>(asker.as_str())? {
                            Some(row) => Viewer::thread(ctx, &row)?.sees_unowned(ctx)?,
                            None => false,
                        },
                    };
                    if seen { bundled_what(&ask.parts[at].blocks) } else { None }
                }
            };
            setting_refused(ctx, ask, at, command, named.as_deref(), &why.to_string())
        }
    }
}

/// A setting other than a routine's or a role's whose yes the record
/// refused when weighed again as the thread that asked (`asked_again`):
/// what it names, or the project it is in, is no longer the thread's to
/// use since it asked. Also a folder of past sessions `source.add` finds
/// invalid at the yes (`apply_answered`), as one whose harness was removed
/// since. Not done; the member is told so, and the thread told why (`why`,
/// as it reads it), by the command it sent, never by a row's name, in the
/// words the hub uses for a yes it could not do (`ask::answer_used`). A job
/// is told it did not start, so its thread never waits on the id it was
/// told. `named`: which change of a bundle it is ([`bundled_what`]), where
/// the thread may still be told, so the member is not left to guess which
/// of many it was.
fn setting_refused(ctx: &mut Ctx, ask: &mut Ask, at: usize, command: &Command, named: Option<&str>, why: &str) -> R<()> {
    let what = named.map_or_else(|| "This".to_owned(), |what| format!("\u{201c}{what}\u{201d}"));
    let note = format!("{what} can no longer be done as it was asked, so it was not done. The thread will ask again if it still applies.");
    // Worded as `hub::reads_told` knows it.
    let ([job_head, job_tail], [change_head, change_tail]) = (crate::hub::JOB_NOT_STARTED, crate::hub::CHANGE_NOT_MADE);
    let told = match command {
        Command::JobStart(job) => format!(
            "{job_head}{}{job_tail}it could no longer be run as you asked it ({why}). Do not wait on its output; call `job_start` again once you have fixed what stopped it.",
            super::ask::command_line(&job.command)
        ),
        _ => format!(
            "{change_head}{}{change_tail}it could no longer be done as you asked it ({why}). Do not count on it; ask again once you have fixed what stopped it.",
            command.name()
        ),
    };
    lapsed(ctx, ask, at, &note, told, "setting-refused")
}

/// The routine's name as the thread that asked may read it: a new
/// routine's, its own words; a changed one's only while that thread is
/// there and still sees the routine. Otherwise none, so a routine sealed
/// away from it reads as one removed.
fn routine_seen_name(ctx: &Ctx, ask: &Ask, command: &Command) -> R<Option<String>> {
    match command {
        Command::RoutineCreate(a) => Ok(Some(a.name.trim().to_owned()).filter(|n| !n.is_empty())),
        Command::RoutineUpdate(u) => {
            let Some(asker) = asking_thread(ask) else { return Ok(None) };
            let Some(row) = ctx.get::<Thread>(asker.as_str())? else { return Ok(None) };
            if !Viewer::thread(ctx, &row)?.sees_routine_id(ctx, u.routine.as_str())? {
                return Ok(None);
            }
            Ok(ctx.get::<Routine>(u.routine.as_str())?.map(|r| r.name))
        }
        _ => Ok(None),
    }
}

/// A routine's making or change whose yes the record refused when weighed
/// again as the thread that asked (`guard`): what it names, or its scope,
/// is no longer the thread's to use since it asked. Not made; the member
/// is told so in plain words, and the thread told why (`why`, as it reads
/// it). `name` is only ever one the thread may read.
fn routine_setting_refused(ctx: &mut Ctx, ask: &mut Ask, at: usize, command: &Command, name: Option<&str>, why: &str) -> R<()> {
    let (note, told) = match (command, name) {
        (Command::RoutineCreate(_), Some(name)) => (
            format!("The new routine {name} can no longer be made as asked, so it was not made. The thread will propose it again if it still applies."),
            format!("Your change to a routine was not made: the new routine \"{name}\" could no longer be made as you proposed it ({why}). Check what it names and, if it still applies, propose it anew with routine_create."),
        ),
        (Command::RoutineCreate(_), None) => (
            "The new routine can no longer be made as asked, so it was not made.".to_owned(),
            format!("Your change to a routine was not made: the new routine could no longer be made as you proposed it ({why})."),
        ),
        (_, Some(name)) => (
            format!("The change to the routine {name} can no longer be made as asked, so it was not made. The thread will propose it again if it still applies."),
            format!("Your change to a routine was not made: it could no longer be made as you proposed it ({why}). Read the routine \"{name}\" again and, if your change still applies, propose it anew with routine_update."),
        ),
        (_, None) => (
            "The change to the routine can no longer be made as asked, so it was not made.".to_owned(),
            format!("Your change to a routine was not made: it could no longer be made as you proposed it ({why})."),
        ),
    };
    lapsed(ctx, ask, at, &note, told, "routine-setting-refused")
}

/// A folder of past sessions whose yes came with that folder there already:
/// not added again. The member is told so, and the thread that asked not to
/// ask again. Neither is told the path it is kept under, which may write
/// out the machine's home or be a sealed project's: the ask's note is the
/// thread's to read too.
fn source_add_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, command: &Command) -> R<()> {
    let note = "This folder of past sessions was already added, so it was not added again.";
    // Worded as `hub::reads_told` knows it.
    let [head, tail] = crate::hub::CHANGE_NOT_MADE;
    let told = format!("{head}{}{tail}that folder of past sessions was already added on that machine, perhaps with its path written another way. Do not ask for it again.", command.name());
    lapsed(ctx, ask, at, note, told, "source-add-lapsed")
}

/// Whether dictation is no longer as a `dictation.set_transcription` part
/// showed it when asked: its `before` read against the same words now
/// (`plain::dictation_before`). None kept is read as its default ("Off"),
/// so a row made since by a cleanup or vocabulary change alone has not
/// drifted; where speech goes changed since (its mode, local model,
/// provider, address or kept key) has. A part that is not a change, with
/// no `before` to read against, is taken as drifted: never made unread.
///
/// The words cut the user part of the address, and say a sealed
/// compartment's thread its mode alone, so where speech goes is read raw
/// too, as it was when the ask was raised (`asked`:
/// [`destination_moved`]): a password changed in the address has drifted.
fn dictation_drifted(ctx: &Ctx, asked: Revision, spec: &PartSpec) -> R<bool> {
    let PartSpec::Change { before, .. } = spec else {
        return Ok(true);
    };
    if *before != super::plain::dictation_before(ctx, false)? && *before != super::plain::dictation_before(ctx, true)? {
        return Ok(true);
    }
    let row = RowRef::new(RowKind::Dictation, DICTATION_KEY);
    let now = ctx.get::<pill_proto::Dictation>(DICTATION_KEY)?.unwrap_or_default().transcription;
    destination_moved(ctx, &row, EventKind::DictationTranscriptionSet, asked, &now)
}

/// The fields of dictation's and read aloud's settings that say where words
/// go and with which key, as their rows and events both hold them.
const DESTINATION_FIELDS: [&str; 5] = ["mode", "local_model", "provider", "base_url", "key_ref"];

/// Whether where dictation or read aloud goes (`row`, its settings `now`) is
/// not what it was at revision `asked`, compared raw: each field of
/// [`DESTINATION_FIELDS`] against the newest `set` event up to then, which
/// holds the settings whole. None of them (never set by then, or so long
/// ago its history was let go of) is read as the default's where it was set
/// since, which fails closed, and as unmoved where it was not. The raw
/// address is the record's alone: no ask, note or message says it.
fn destination_moved<T: serde::Serialize + Default>(ctx: &Ctx, row: &RowRef, set: EventKind, asked: Revision, now: &T) -> R<bool> {
    let newest = |cond: &str| -> R<Option<serde_json::Value>> {
        let detail: Option<String> = ctx
            .conn
            .prepare_cached(&format!("SELECT detail FROM events WHERE row_kind = ? AND row_id = ? AND kind = ? AND rev {cond} ? ORDER BY seq DESC LIMIT 1"))?
            .query_row(rusqlite::params![row.kind.as_str(), row.id, set.as_str(), asked.0 as i64], |r| r.get(0))
            .optional()?;
        Ok(detail.map(|text| serde_json::from_str(&text).unwrap_or_default()))
    };
    let was = match newest("<=")? {
        Some(was) => was,
        None if newest(">")?.is_some() => json!(T::default()),
        None => return Ok(false),
    };
    let now = json!(now);
    // An empty field is left out of a row and said empty by an event.
    let held = |settings: &serde_json::Value, field: &str| settings[field].as_str().unwrap_or_default().to_owned();
    Ok(DESTINATION_FIELDS.iter().any(|field| held(&was, field) != held(&now, field)))
}

/// Dictation's change whose yes came after dictation changed: not made,
/// and dictation left as it is now. The member is told why; the thread
/// that asked is told to read dictation again and propose anew.
fn dictation_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize) -> R<()> {
    let note = "Dictation's settings changed after this was asked, so the change was not made. The thread will propose it again if it still applies.";
    let told = "Your change to dictation was not made: its settings changed after you proposed it. Read dictation's settings again with dictation_status and, if your change still applies, propose it anew with dictation_set_transcription.".to_owned();
    lapsed(ctx, ask, at, note, told, "dictation-lapsed")
}

/// Whether read aloud is no longer as a `tts.set_config` part showed it
/// when asked (`plain::tts_before`), read as [`dictation_drifted`] reads
/// dictation: its mode, local model, provider, address or kept key changed
/// since has drifted, a voice, a cloud model or a format has not, and a
/// part that is not a change is taken as drifted. Read raw too, the same.
fn tts_drifted(ctx: &Ctx, asked: Revision, spec: &PartSpec) -> R<bool> {
    let PartSpec::Change { before, .. } = spec else {
        return Ok(true);
    };
    if *before != super::plain::tts_before(ctx, false)? && *before != super::plain::tts_before(ctx, true)? {
        return Ok(true);
    }
    let now = ctx.get::<Tts>(TTS_KEY)?.unwrap_or_default().config;
    destination_moved(ctx, &RowRef::new(RowKind::Tts, TTS_KEY), EventKind::TtsConfigSet, asked, &now)
}

/// Read aloud's change whose yes came after read aloud changed: not made,
/// and read aloud left as it is now. The member is told why; the thread
/// that asked is told to read it again and propose anew.
fn tts_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize) -> R<()> {
    let note = "Read aloud's settings changed after this was asked, so the change was not made. The thread will propose it again if it still applies.";
    let told = "Your change to read aloud was not made: its settings changed after you proposed it. Read its settings again with tts_status and, if your change still applies, propose it anew with tts_set_config.".to_owned();
    lapsed(ctx, ask, at, note, told, "tts-lapsed")
}

/// Whether the sandbox provider's Linux ceilings a part asks to change are,
/// in `workspace`, no longer as the part showed them when asked
/// (`plain::job_ceilings_moved`), or the provider is gone: a yes to it would
/// set what the member never read. False for a part that changes none.
///
/// A part with no `before` was raised of a provider not there or out of the
/// thread's reach, and described nothing: never read as moved, so the yes
/// goes on as it does for one not there and tells the thread nothing.
///
/// Read as the record takes the yes ([`sandbox_sizing_drifted`]), and again
/// by the hub as it finishes it, which may be long after. Never of a yes the
/// record already did: its own change would read as one since.
pub fn sandbox_sizing_moved(workspace: &Workspace, spec: &PartSpec) -> bool {
    let (PartSpec::Change { before, after, .. }, Some(Command::SandboxProviderUpdate(a))) = (spec, change(spec)) else { return false };
    if !a.sets_linux_sizing() || before.is_empty() {
        return false;
    }
    workspace.sandbox_providers.iter().find(|p| p.id == a.provider).is_none_or(|provider| super::plain::job_ceilings_moved(provider, a, before, after))
}

/// Whether the yes to the part at `at` came after the ceilings it changes
/// moved ([`sandbox_sizing_moved`]). None: it did not. Moved, it holds the
/// provider's name where the thread that asked may still be told it, and
/// none where it is gone or kept from that thread since, so the two read
/// alike.
fn sandbox_sizing_drifted(ctx: &Ctx, ask: &Ask, at: usize, a: &SandboxProviderUpdate) -> R<Option<Option<String>>> {
    let Some(workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else { return Ok(None) };
    if !sandbox_sizing_moved(&workspace, &ask.parts[at].spec) {
        return Ok(None);
    }
    let Some(provider) = workspace.sandbox_providers.into_iter().find(|p| p.id == a.provider) else { return Ok(Some(None)) };
    let seen = match asking_thread(ask) {
        Some(asker) => match ctx.get::<Thread>(asker.as_str())? {
            Some(row) => pill_proto::targets::provider_covers(Some(&super::reach::reaching(ctx, &row)?), &provider),
            None => false,
        },
        None => true,
    };
    let name = provider.name.trim();
    Ok(Some((seen && !name.is_empty()).then(|| name.to_owned())))
}

/// A sandbox provider's Linux ceilings whose yes came after they moved
/// ([`sandbox_sizing_drifted`]): not set, and left as they are now. The
/// member is told why, and the thread that asked to read them again and
/// propose anew. Both name the provider only by `name`: the ask's note is
/// the thread's to read too.
fn sandbox_sizing_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, name: Option<&str>) -> R<()> {
    let (note, told) = match name {
        Some(name) => (
            format!("The job size limits of {name} changed after this was asked, so the change was not made. The thread will propose it again if it still applies."),
            format!("Your change to the max job size of \"{name}\" was not made: its job size limits changed after you proposed it. Read them again and, if your change still applies, propose it anew with sandbox_provider_update."),
        ),
        None => (
            "The sandbox provider was changed or removed after this was asked, so the change was not made. The thread will propose it again if it still applies.".to_owned(),
            "Your change to a sandbox provider's max job size was not made: the provider was changed or removed after you proposed it. Read your sandbox providers again and, if your change still applies, propose it anew with sandbox_provider_update.".to_owned(),
        ),
    };
    lapsed(ctx, ask, at, &note, told, "sandbox-sizing-lapsed")
}

/// A View's folders whose yes came after the View moved to another sidebar
/// or was deleted, or its machine was let go or walled off from it: nothing
/// is given or taken back. The member is told why, and the thread that
/// asked, if one did, to ask anew.
fn view_paths_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize) -> R<()> {
    let note = "The View or the machine changed after this was asked, so what the View may read was left as it is.";
    let told = "Your change to what a View may read was not made: the View moved or was deleted, or its machine is out of its reach, after you asked. If the View still needs those folders, ask anew with sidebar_page_allow_paths.".to_owned();
    lapsed(ctx, ask, at, note, told, "view-paths-lapsed")
}

fn routine_update_lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, name: Option<&str>) -> R<()> {
    let (note, told) = match name {
        Some(name) => (
            format!("The programs of the routine {name} changed after this was asked, so the change was not made. The thread will propose it again if it still applies."),
            format!("Your change to the programs of the routine \"{name}\" was not made: they changed after you proposed it. Read the routine again and, if your change still applies, propose it anew with routine_update."),
        ),
        None => (
            "The routine was removed after this was asked, so the change was not made.".to_owned(),
            "Your change to a routine was not made: the routine was removed after you proposed it.".to_owned(),
        ),
    };
    lapsed(ctx, ask, at, &note, told, "routine-update-lapsed")
}

/// A setting's ask whose yes can no longer be done as asked: the answer is
/// marked used, the ask withdrawn with `note` for the member, and `told`
/// sent to the thread that asked (heard now by a turn of it that runs).
fn lapsed(ctx: &mut Ctx, ask: &mut Ask, at: usize, note: &str, told: String, key: &str) -> R<()> {
    // Parts that do not go together each stand alone: one that lapsed is
    // spent and marked so (`PartAnswer::lapsed`), never withdrawing the
    // ask or the parts beside it. The asker hears it now while others are
    // still open; once none is, the ask is answered and told whole, the
    // lapsed part as not made, the others as they went. A lone part, or a
    // bundle, is withdrawn saying why.
    let apart = !ask.together && ask.parts.len() > 1;
    if let Some(given) = &mut ask.parts[at].answer {
        given.used = Some(ctx.now);
        if apart {
            given.lapsed = Some(note.to_owned());
        }
    }
    if apart {
        let part = ask.parts[at].id.clone();
        ask.updates.push(AskUpdateNote { at: ctx.now, by: Actor::Hub, reason: note.to_owned(), summary: vec![format!("Part {part} was not made")] });
        if ask.updates.len() > ASK_UPDATES_MOST {
            ask.updates.remove(0);
        }
        ctx.emit(EventKind::AskUpdated, ctx::row_ref(&*ask), json!({ "by": Actor::Hub, "reason": note, "lapsed": part }));
        let others_open = ask.parts.iter().enumerate().any(|(i, p)| i != at && p.answer.is_none() && ask.part_is_active(&p.id));
        if !others_open {
            return Ok(());
        }
    } else {
        crate::hub::withdraw_ask(ctx, ask, note, None)?;
    }
    let thread = ask.thread.clone().or_else(|| match &ask.raised.by {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    });
    let Some(thread) = thread else { return Ok(()) };
    let Some(mut row) = ctx.get::<Thread>(thread.as_str())?.filter(|t| t.state != ThreadState::Archived) else {
        return Ok(());
    };
    if crate::hub::project_archived(ctx, &row)? {
        return Ok(());
    }
    let id = format!("{key}:{}", ctx.ids.ulid(ctx.now));
    // A turn of it that runs hears it now, not when the turn ends: only one
    // of the same routine's run as what made it lapse, or of none as that
    // is (invariant 9); else it waits, marked, for a turn of its own.
    let mark = crate::reduce::routine::routine_mark(ctx, &ctx.actor.clone())?;
    if row.turn_routine == mark && super::run::steer_running(ctx, &row, &id, &told, &Actor::Hub, json!({}))? {
        return Ok(());
    }
    let message = QueuedMessage {
        id,
        text: told,
        by: Actor::Hub,
        at: ctx.now,
        via: None,
        via_id: None,
        via_from: None,
        via_group: None,
        via_event: Default::default(),
        attachments: Vec::new(),
        mentions: Vec::new(),
        via_reply_to: None,
        via_reply_to_text: None,
        via_parts: Vec::new(),
        from_routine: mark,
        via_unproven: false,
        via_from_name: None,
        job_ended: Vec::new(),
        execution_target: None,
        directed_by: None,
        local_key: super::direct::by_local_key(ctx)?,
        attached: Some(false),
        opened_file: false,
        coalesced_ids: Vec::new(),
        coalesced_from: Vec::new(),
        sender_hold: None,
        in_transcript: false,
    };
    row.queued.push(message.clone());
    super::run::put_queue_changed(ctx, &mut row)?;
    ctx.emit(EventKind::ThreadMessageQueued, ctx::row_ref(&row), json!({ "message": message.id, "waiting": row.queued.len() }));
    Ok(())
}

// ------------------------------------------------------ a bundle proposed

/// `settings.propose`: up to [`BUNDLED_CHANGES_MOST`] settings a thread
/// proposes in one ask, a part each with why, every one checked as
/// `by_thread` checks a setting it asks (what it names seen, the yes's own
/// refusals now), in any projects it sees, the workspace, or both. Always
/// asked, even on the member's own turn: it is a proposal. Each setting is
/// asked as its own `change` part (a routine, an outcome and a memory
/// switch as their own commands ask them), and where they are not all in
/// the thread's own project, or in one other, every part's header says where
/// it is; together (the default),
/// the yeses are made at once or not at all ([`answered`]).
pub(crate) fn settings_propose(ctx: &mut Ctx, a: &SettingsPropose) -> R<Output> {
    let Actor::Thread { thread } = ctx.actor.clone() else {
        return not_allowed("settings are proposed by an agent, in its thread; the member changes them in Settings");
    };
    let Some(row) = ctx.get::<Thread>(thread.as_str())? else {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, thread.as_str()) });
    };
    if row.contact_conversation() {
        return not_allowed("a contact's conversation proposes no settings");
    }
    super::named(&a.title, "a proposal's title")?;
    if let Err(why) = check_context(&a.context) {
        return invalid(why);
    }
    if a.changes.is_empty() || a.changes.len() > BUNDLED_CHANGES_MOST {
        return invalid(format!("propose 1 to {BUNDLED_CHANGES_MOST} changes at once: more go in an ask of their own"));
    }
    for (index, change) in a.changes.iter().enumerate() {
        if change.why.chars().count() > BRIEF_LINE_MOST || has_control(&change.why, false) {
            return invalid(format!("change {}: a `why` on one line, of at most {BRIEF_LINE_MOST} characters", index + 1));
        }
    }
    // Every change is weighed as the thread's own call would be first, so
    // a row it may not see reads as one not there before anything else is
    // said of the bundle; then so is every project they are in.
    let mut places: Vec<Option<ProjectId>> = Vec::new();
    for change in &a.changes {
        let command = change.change.command();
        // Never reached by the type: a bundle holds only what the record
        // makes alone. Refused all the same, should the list ever grow.
        if pill_proto::hub_finishes(&command) || pill_proto::hub_acts_first(&command) || pill_proto::mints_once(&command) {
            return not_allowed(format!("`{}` is not proposed in a bundle: send it on its own", command.name()));
        }
        guard(ctx, &command)?;
        let project = match &change.change {
            ProposedChange::OutcomePropose(o) => Some(o.project.clone()),
            _ => project_in(ctx, &command)?,
        };
        if !places.contains(&project) {
            places.push(project);
        }
    }
    for project in places.iter().flatten() {
        if ctx.get::<Project>(project.as_str())?.is_none() || !caller_sees_project(ctx, project)? {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Project, project.to_string()) });
        }
    }
    // The workspace's changes asked from a project's thread are elsewhere
    // too, though all in that one place: each says so (`spans_places`).
    let placed = places.len() > 1 || (row.project.is_some() && places.contains(&None));
    let mine = super::reach::reaching(ctx, &row)?;
    let mut parts = Vec::with_capacity(a.changes.len());
    let mut settings = Vec::new();
    // Each role as the changes to it so far would leave it.
    let mut roles: Vec<Role> = Vec::new();
    let together = a.together;
    for (index, change) in a.changes.iter().enumerate() {
        let (title, mut part) = match &change.change {
            ProposedChange::RoutinePropose(routine) => {
                let (title, part) = super::routine::proposal_part(ctx, routine, None)?;
                let project = match &routine.scope {
                    Scope::Project { project } => Some(project),
                    Scope::Workspace => None,
                };
                (if placed { title_in(ctx, title, project)? } else { title }, part)
            }
            ProposedChange::OutcomePropose(outcome) => {
                let (title, part) = outcome_part(ctx, &row, outcome)?;
                (if placed { title_in(ctx, title, Some(&outcome.project))? } else { title }, part)
            }
            // Its title names its project already.
            ProposedChange::ProjectSetMemory(memory) => memory_part(ctx, &row, memory)?,
            other => {
                let command = other.command();
                // Made together, in order: a change to a role is weighed on
                // what those before it leave, and its card says so.
                let before = match &command {
                    Command::RoleUpdate(a) if together => roles.iter().find(|role| role.id == a.role).map(|role| RoleBefore {
                        role: role.clone(),
                        source: source_asked_before(parts.iter().map(|part: &NewPart| &part.spec), &a.role),
                        number: Some(index + 1),
                    }),
                    _ => None,
                };
                let role_change = bundle_checked_after(ctx, &row, &mine, &command, before.as_ref(), false)?;
                if let (true, Some((_, will, _))) = (together, &role_change) {
                    roles.retain(|role| role.id != will.id);
                    roles.push(will.clone());
                }
                let command = role_change.as_ref().map_or(command.clone(), |(_, _, only)| only.clone());
                let project = project_in(ctx, &command)?;
                let asked = asked_part(ctx, &row, &command, project.as_ref(), role_change.as_ref().map(|(was, will, _)| (was, will)), None, placed)?;
                settings.push(command.name());
                asked
            }
        };
        part.id = Some(format!("c{}", index + 1));
        part.blocks = with_header(&title, &change.why, std::mem::take(&mut part.blocks));
        parts.push(part);
    }
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: a.title.trim().to_owned(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: a.together,
        brief: Brief { context: a.context.clone(), ..Default::default() },
        blocks: Vec::new(),
    };
    let out = super::ask::raise_checked(ctx, &raise)?;
    if let Output::Raised { ask } = &out {
        for command in settings {
            ctx.emit(
                EventKind::SettingAsked,
                ctx::row_ref(&row),
                json!({ "command": command, "by": Actor::Thread { thread: thread.clone() }, "role": row.role, "ask": ask.id }),
            );
        }
        for part in &ask.parts {
            match &part.spec {
                PartSpec::Change { of: Some(ChangeOf::Routine { routine }), .. } => {
                    ctx.emit(EventKind::RoutineProposed, ctx::row_ref(&**ask), json!({ "thread": thread, "name": routine.name.trim() }));
                }
                PartSpec::Change { of: Some(ChangeOf::Memory { project, on, forgets, .. }), .. } => {
                    ctx.emit(EventKind::ProjectMemoryAsked, RowRef::new(RowKind::Project, project.to_string()), json!({ "ask": ask.id, "on": on, "forgets": forgets }));
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

/// A role as the changes to it before one in the same ask leave it, for the
/// changes that are made together, in order.
struct RoleBefore {
    role: Role,
    /// The source they put it on ([`source_asked_before`]).
    source: Option<String>,
    /// Which change of its bundle the one weighed is, as it is proposed: a
    /// refusal then says so.
    number: Option<usize>,
}

/// The source a role's change names: none where it is named empty.
fn source_named(a: &RoleUpdate) -> Option<&String> {
    a.source.as_ref().filter(|source| !source.trim().is_empty())
}

/// Whether a role's change empties its source, on its own or with the model
/// or harness it was chosen for (`setup::role_updated`).
fn empties_source(a: &RoleUpdate) -> bool {
    [RoleField::Source, RoleField::Model, RoleField::Harness].iter().any(|field| a.clear.contains(field))
}

/// Whether a role's change to another model or harness says nothing of its
/// source. Made after one in the same ask that puts the role on one, it
/// stays on it: worked out from the changes before it as the ask is shown
/// and as it is made ([`source_before`]), and never written in this one
/// until then, so a no to the one before, or the member's edit of it,
/// leaves nothing of it here. One named empty is the member's own edit
/// saying it does not stay on that one (`ask::setting_edited`), and no more
/// than that ([`source_as_made`]).
fn carries_source(a: &RoleUpdate) -> bool {
    (a.model.is_some() || a.harness.is_some()) && a.source.is_none() && !empties_source(a)
}

/// The source the changes to `role` among `earlier`, made in order, put it
/// on: the last one named, until a later one takes it out. One that leaves
/// it unsaid stays on it ([`carries_source`]).
fn source_asked_before<'a>(earlier: impl Iterator<Item = &'a PartSpec>, role: &RoleId) -> Option<String> {
    let mut source = None;
    for spec in earlier {
        let Some(Command::RoleUpdate(a)) = change(spec) else { continue };
        if a.role == *role && (a.source.is_some() || empties_source(a)) {
            source = source_named(a).cloned();
        }
    }
    source
}

/// Whether a part of an ask whose parts go together is made, or still may
/// be: said yes to, or not answered while the ask waits.
fn may_be_made(ask: &Ask, part: &Part) -> bool {
    match &part.answer {
        Some(given) => approves(&given.value),
        None => !together_ready(ask),
    }
}

/// The source the changes to `role` before part `at` of an ask whose parts
/// go together put it on ([`source_asked_before`]), the ones the member
/// said no to left out.
fn source_before(ask: &Ask, at: usize, role: &RoleId) -> Option<String> {
    if !ask.together {
        return None;
    }
    source_asked_before(ask.parts.iter().take(at).filter(|part| may_be_made(ask, part)).map(|part| &part.spec), role)
}

/// The source part `at`, the role's change `a`, is made with after the
/// changes to the role before it that are made, or still may be: the one
/// they put it on where it stays on that ([`carries_source`]). One named
/// empty only leaves theirs behind: where they put the role on none, it
/// says nothing of a source, and the role keeps its own as with any change.
fn source_as_made(ask: &Ask, at: usize, a: &RoleUpdate) -> Option<String> {
    let before = source_before(ask, at, &a.role);
    if carries_source(a) {
        return before;
    }
    a.source.clone().filter(|source| !ask.together || before.is_some() || !source.trim().is_empty())
}

/// [`source_before`] for the member's edit of part `at`, which also settles
/// what it says should he take back a no to one before it.
pub(crate) fn source_before_edit(ask: &Ask, at: usize, role: &RoleId) -> Option<String> {
    if !ask.together {
        return None;
    }
    source_before(ask, at, role).or_else(|| source_asked_before(ask.parts.iter().take(at).map(|part| &part.spec), role))
}

/// A role as the changes to it before part `at` of an ask whose parts go
/// together would leave it, those the member said no to left out; None
/// where there are none. One that no longer holds is passed over: its own
/// yes says so.
pub(crate) fn role_so_far(ctx: &Ctx, ask: &Ask, at: usize, role: &RoleId) -> R<Option<Role>> {
    if !ask.together {
        return Ok(None);
    }
    let mut so_far = None;
    for (index, part) in ask.parts.iter().enumerate().take(at) {
        let Some(Command::RoleUpdate(a)) = change(&part.spec) else { continue };
        if a.role != *role || !may_be_made(ask, part) {
            continue;
        }
        let Some(row) = so_far.clone().map_or_else(|| ctx.get::<Role>(role.as_str()), |row| Ok(Some(row)))? else { return Ok(None) };
        match super::setup::role_updated(ctx, row, &RoleUpdate { source: source_as_made(ask, index, a), ..a.clone() }) {
            Ok(will) => so_far = Some(will),
            Err(Stop::No(_)) => {}
            Err(other) => return Err(other),
        }
    }
    Ok(so_far)
}

/// A role's change weighed on what the changes to it before leave, as the
/// yeses make them in order: what it is then, what it would be, and the
/// change itself, cut to what it changes. A source it stays on is not
/// written in it ([`carries_source`]). As it is proposed it is refused
/// where the yes would be, though each change holds alone, and told from
/// one wrong whatever is before it.
fn role_changed_after(ctx: &Ctx, a: &RoleUpdate, before: &RoleBefore) -> R<(Role, Role, RoleUpdate)> {
    let was: Role = ctx.need(a.role.as_str())?;
    if let (Some(number), Some(source), None, false) = (before.number, &before.source, &a.source, a.clear.contains(&RoleField::Source)) {
        if empties_source(a) {
            let what = if a.clear.contains(&RoleField::Model) { "model" } else { "harness" };
            return invalid(format!(
                "change {number}: a change before it puts this role on `{source}`, and this one empties the {what} it was chosen for. Name its source in this change, or clear it here"
            ));
        }
    }
    let carried = before.source.clone().filter(|_| carries_source(a));
    let whole = RoleUpdate { source: a.source.clone().or_else(|| carried.clone()), ..a.clone() };
    let will = match (super::setup::role_updated(ctx, before.role.clone(), &whole), before.number) {
        (Err(Stop::No(why)), Some(number)) => return role_change_refused(ctx, a, &was, before, carried.as_deref(), why, number),
        (will, _) => will?,
    };
    let mut only = super::setup::role_update_after(&was, &before.role, &will, a);
    if carried.is_some() {
        only.source = None;
    }
    Ok((before.role.clone(), will, only))
}

/// Why change `number` of a bundle is refused after the ones before it:
/// for the source they put the role on, where it would hold without that;
/// for the rest of what they change, where it would hold alone; else for
/// itself, as it is refused on its own.
fn role_change_refused<T>(ctx: &Ctx, a: &RoleUpdate, was: &Role, before: &RoleBefore, carried: Option<&str>, why: Rejected, number: usize) -> R<T> {
    let why = match carried {
        None => why,
        Some(source) => match super::setup::role_updated(ctx, before.role.clone(), a) {
            Ok(_) => {
                return invalid(format!(
                    "change {number}: a change before it puts this role on `{source}`, and it would not run there: {why}. Name its source in this change, or clear it here"
                ))
            }
            Err(Stop::No(why)) => why,
            Err(other) => return Err(other),
        },
    };
    match super::setup::role_updated(ctx, was.clone(), a) {
        Ok(_) => invalid(format!("change {number} does not hold once the changes to this role before it are made: {why}")),
        Err(Stop::No(_)) => no(why),
        Err(other) => Err(other),
    }
}

/// The changes to a role after part `at` of an ask whose parts go together,
/// shown again as that one now leaves the role: answered, taken back or
/// edited, it may no longer put it on the model or source their cards say.
/// What they change is as it was asked, and one that no longer holds keeps
/// its card: its yes says why. One already made keeps its card too: it says
/// what was made.
pub(crate) fn later_reshown(ctx: &mut Ctx, ask: &mut Ask, at: usize) -> R<()> {
    let Some(Command::RoleUpdate(a)) = ask.parts.get(at).filter(|_| ask.together).and_then(|part| change(&part.spec)) else { return Ok(()) };
    let role = a.role.clone();
    for later in at + 1..ask.parts.len() {
        if ask.parts[later].answer.as_ref().is_some_and(|given| given.used.is_some()) {
            continue;
        }
        let command = match change(&ask.parts[later].spec) {
            Some(Command::RoleUpdate(a)) if a.role == role => Command::RoleUpdate(a.clone()),
            _ => continue,
        };
        let (was, will, drawn) = match reshown_in(ctx, ask, later, &command, true) {
            Ok(shown) => shown,
            Err(Stop::No(_)) => continue,
            Err(other) => return Err(other),
        };
        let part = &mut ask.parts[later];
        if let PartSpec::Change { before, after, .. } = &mut part.spec {
            (*before, *after) = (was, will);
        }
        part.blocks = super::native_ask_blocks::fit(drawn);
    }
    Ok(())
}

/// The title of a bundled part's header block.
const BUNDLE_HEADER: &str = "This change";
/// The label a bundled part's header names it by: what it is.
const BUNDLE_WHAT: &str = "What";
/// The label a bundled part's header gives its reason by.
const BUNDLE_WHY: &str = "Why";

/// A bundled part's blocks with what it is and why first, so each part of
/// one ask says which change it is.
fn with_header(title: &str, why: &str, blocks: Vec<ReviewBlock>) -> Vec<ReviewBlock> {
    let mut rows = vec![(BUNDLE_WHAT, title.trim().to_owned())];
    if !why.trim().is_empty() {
        rows.push((BUNDLE_WHY, why.trim().to_owned()));
    }
    let header = super::native_ask_blocks::meta(BUNDLE_HEADER, rows);
    super::native_ask_blocks::fit(header.into_iter().chain(blocks))
}

/// Which change a bundled part is, as its header says it ([`with_header`]):
/// its own title ("Create the role Research"), for the line the asker is
/// told of its answer.
pub(crate) fn bundled_what(blocks: &[ReviewBlock]) -> Option<String> {
    let ReviewBlock::Meta(meta) = blocks.first()? else { return None };
    let first = meta.items.first()?;
    (meta.title == BUNDLE_HEADER && first.label == BUNDLE_WHAT && !first.value.trim().is_empty()).then(|| first.value.trim().to_owned())
}

/// A bundled part's header, if its blocks start with one ([`with_header`]):
/// its reason, kept when the part is shown again.
fn header_why(blocks: &[ReviewBlock]) -> Option<String> {
    let ReviewBlock::Meta(meta) = blocks.first()? else { return None };
    if meta.items.first().map(|item| item.label.as_str()) != Some(BUNDLE_WHAT) {
        return None;
    }
    Some(meta.items.iter().find(|item| item.label == BUNDLE_WHY).map(|item| item.value.clone()).unwrap_or_default())
}

/// A setting in a bundle checked as `by_thread` checks one it asks: a
/// chosen id refused, every machine and row it names seen (one not there and one
/// across a sealed wall read alike), the project it is in seen, the asks a
/// rule answers the thread's own to withdraw, a resource it names seen,
/// and what the member's yes would refuse refused now. A role's change is
/// read as it is and would be (`setup::role_update_checked`), cut to what
/// changes; one that changes nothing is refused, so no part asks nothing.
/// After others to the same role in the ask, it is weighed on what they
/// leave (`before`, [`role_changed_after`]). `settled`: one that changes
/// nothing any more is let through, its ask being only shown again.
#[allow(clippy::type_complexity)]
fn bundle_checked_after(ctx: &mut Ctx, row: &Thread, mine: &Reaching, command: &Command, before: Option<&RoleBefore>, settled: bool) -> R<Option<(Role, Role, Command)>> {
    chosen_id_refused(command)?;
    machines_seen(ctx, row, command)?;
    let named = named_row(ctx, command)?;
    if let Some(named) = &named {
        if !named.found {
            return no(Rejected::NotFound { row: named.row.clone() });
        }
        for project in &named.projects {
            if (row.project.as_ref() != Some(project) || straddles(mine))
                && !sees_thread(mine, &super::reach::of_work(ctx, Some(project))?)
            {
                return no(Rejected::NotFound { row: named.row.clone() });
            }
        }
    }
    targets_seen(ctx, row, command)?;
    if let Some(project) = project_in(ctx, command)? {
        let seen = ctx.get::<Project>(project.as_str())?.is_some()
            && sees_thread(mine, &super::reach::of_work(ctx, Some(&project))?);
        if !seen && !matches!(command, Command::ProjectCreate(_)) {
            let row = match (project_of(command), &named) {
                (None, Some(named)) => named.row.clone(),
                _ => RowRef::new(RowKind::Project, project.to_string()),
            };
            return no(Rejected::NotFound { row });
        }
    }
    if let Command::RuleAdd(a) = command {
        let thread_own = (matches!(a.kind, RuleKind::Way) && a.origin.as_ref().is_none_or(|o| o.thread.is_some())).then_some(&row.id);
        super::rule::check_answers(ctx, &a.answers, thread_own)?;
    }
    if let Some(target) = reach_target_of(command) {
        let (_, reach) = super::reach::reach_of(ctx, &target)?;
        if !reach_seen(ctx, mine, &reach)? {
            return no(Rejected::NotFound { row: target.row() });
        }
    }
    let role_change = match command {
        Command::RoleUpdate(a) => {
            role_rows_seen(ctx, row, mine, a)?;
            let (was, will, only) = match before {
                Some(before) => role_changed_after(ctx, a, before)?,
                None => {
                    let (was, will) = super::setup::role_update_checked(ctx, a)?;
                    let only = super::setup::role_update_between(&was, &will);
                    (was, will, only)
                }
            };
            if !settled && super::plain::role_changes(&was, &will).is_empty() {
                return invalid(format!("the change to the role {} changes nothing: it is already so", was.name.trim()));
            }
            let only = Command::RoleUpdate(only);
            Some((was, will, only))
        }
        _ => None,
    };
    let checked = role_change.as_ref().map_or(command, |(_, _, only)| only);
    proposal_checked(ctx, row, mine, checked, false)?;
    Ok(role_change)
}

/// [`bundle_checked_after`] with nothing before it.
#[cfg(test)]
#[allow(clippy::type_complexity)]
fn bundle_checked(ctx: &mut Ctx, row: &Thread, mine: &Reaching, command: &Command) -> R<Option<(Role, Role, Command)>> {
    bundle_checked_after(ctx, row, mine, command, None, false)
}

/// An outcome in a bundle: proposed by its project's Hive, in its own
/// project, asked as `outcome.propose` asks it (a title declined in this
/// thread is not offered again, nor one already asked).
fn outcome_part(ctx: &Ctx, row: &Thread, a: &BundledOutcome) -> R<(String, NewPart)> {
    super::named(&a.title, "an outcome's title")?;
    if a.statement.chars().count() > PROPOSED_STATEMENT_MOST {
        return invalid(format!("an outcome's statement of at most {PROPOSED_STATEMENT_MOST} characters"));
    }
    if row.project.as_ref() != Some(&a.project) {
        return not_allowed("an outcome is proposed by its project's Hive, in its own project");
    }
    let project: Project = ctx.need(a.project.as_str())?;
    if !crate::may::hive(ctx, &project, row)? {
        return not_allowed("an outcome is proposed by its project's Hive");
    }
    let norm = |s: &str| s.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join(" ");
    for ask in ctx.list::<Ask>("thread = ?", &[rusqlite::types::Value::Text(row.id.to_string())])? {
        for part in &ask.parts {
            let PartSpec::Change { of: Some(ChangeOf::Outcome { title, .. }), .. } = &part.spec else { continue };
            if norm(title) != norm(&a.title) {
                continue;
            }
            match &part.answer {
                Some(given) if given.value == AnswerValue::No => {
                    return conflict(format!("the member declined `{title}` in this thread; it is not offered here again"));
                }
                None if ask.state == AskState::Open => return conflict(format!("`{title}` is already proposed in this thread")),
                _ => {}
            }
        }
    }
    let after = if a.statement.trim().is_empty() { a.title.clone() } else { a.statement.clone() };
    Ok((
        outcome_title(&a.title),
        NewPart {
            id: None,
            spec: PartSpec::Change {
                of: Some(ChangeOf::Outcome { title: a.title.clone(), statement: a.statement.clone() }),
                before: String::new(),
                after,
            },
            required: true,
            recommended: None,
            on: None,
            blocks: super::native_ask_blocks::outcome(&project.name, &a.title, &a.statement, &row.title),
            when: None,
        },
    ))
}

/// What a proposed outcome's part is called.
pub(crate) fn outcome_title(title: &str) -> String {
    format!("A new outcome: {}", title.trim())
}

/// Whether an ask's changes are in more than one place (projects, or one and
/// the workspace), so each part's header says where it is
/// ([`settings_propose`]): so too where a bundle asked from a project's
/// thread changes the workspace alone, which is not that project's. A row no
/// longer there counts as a place of its own: a header then says more, never
/// less, than it must.
fn spans_places(ctx: &Ctx, ask: &Ask) -> R<bool> {
    let mut places: Vec<Option<ProjectId>> = Vec::new();
    let mut gone = false;
    for part in &ask.parts {
        let PartSpec::Change { of: Some(of), .. } = &part.spec else { continue };
        let place = match of {
            ChangeOf::Setting { command } => {
                if named_row(ctx, command)?.is_some_and(|named| !named.found) {
                    gone = true;
                    continue;
                }
                project_in(ctx, command)?
            }
            ChangeOf::Routine { routine } => match &routine.scope {
                Scope::Project { project } => Some(project.clone()),
                Scope::Workspace => None,
            },
            ChangeOf::Memory { project, .. } => Some(project.clone()),
            // Only ever proposed in its asking thread's own project.
            ChangeOf::Outcome { .. } => match asking_thread(ask) {
                Some(asker) => ctx.get::<Thread>(asker.as_str())?.and_then(|row| row.project),
                None => None,
            },
            _ => continue,
        };
        if !places.contains(&place) {
            places.push(place);
        }
    }
    if places.len() + usize::from(gone) > 1 {
        return Ok(true);
    }
    if !places.contains(&None) || !ask.parts.iter().any(|part| header_why(&part.blocks).is_some()) {
        return Ok(false);
    }
    Ok(match asking_thread(ask) {
        Some(asker) => ctx.get::<Thread>(asker.as_str())?.is_some_and(|row| row.project.is_some()),
        None => false,
    })
}

/// An edited part's blocks anew, under the header its bundle gave it: its new
/// title, where it is when the bundle spans several places, and its reason.
/// One with no header (asked on its own) is its blocks alone.
pub(crate) fn header_kept(ctx: &Ctx, ask: &Ask, at: usize, title: String, project: Option<&ProjectId>, blocks: Vec<ReviewBlock>) -> R<Vec<ReviewBlock>> {
    let Some(why) = ask.parts.get(at).and_then(|part| header_why(&part.blocks)) else {
        return Ok(blocks);
    };
    let title = if spans_places(ctx, ask)? { title_in(ctx, title, project)? } else { title };
    Ok(with_header(&title, &why, blocks))
}

/// A project's memory switched in a bundle: by its Hive, asked as
/// `project.set_memory` asks it.
fn memory_part(ctx: &Ctx, row: &Thread, a: &ProjectSetMemory) -> R<(String, NewPart)> {
    let project: Project = ctx.need(a.project.as_str())?;
    if row.project.as_ref() != Some(&project.id) || !crate::may::hive(ctx, &project, row)? {
        return not_allowed("a project's memory is switched by the member or the project's Hive");
    }
    if project.settings.memory.on == a.on {
        return invalid(format!("memory is {} already", if a.on { "on" } else { "off" }));
    }
    super::memory::asked_part(ctx, &project, a)
}

/// A setting's part the member edited (`ask.edit`), its command now
/// `command`: checked again as the thread that asked would be (what it may
/// see, what the yes would refuse, as [`settings_propose`] and
/// [`by_thread`] check it), and its words and blocks made anew, as
/// `(before, after, blocks)`. A bundled part keeps its header and why, and
/// where it is, when its bundle spans several places.
pub(crate) fn reshown(ctx: &mut Ctx, ask: &Ask, at: usize, command: &Command) -> R<(String, String, Vec<ReviewBlock>)> {
    reshown_in(ctx, ask, at, command, false)
}

/// [`reshown`]; `settled`: a role's change that changes nothing any more
/// says so, and is not refused ([`later_reshown`]).
fn reshown_in(ctx: &mut Ctx, ask: &Ask, at: usize, command: &Command, settled: bool) -> R<(String, String, Vec<ReviewBlock>)> {
    let Some(part) = ask.parts.get(at) else {
        return invalid("the ask has no such part");
    };
    if !asks(&part.spec) {
        return invalid("only a setting's change is shown again");
    }
    if pill_proto::hub_finishes(command) || pill_proto::hub_acts_first(command) || pill_proto::mints_once(command) {
        return not_allowed(format!("`{}` is not edited before it is answered", command.name()));
    }
    let Some(asker) = asking_thread(ask) else {
        return not_allowed("no thread asked for this change, so it is not checked again");
    };
    let Some(row) = ctx.get::<Thread>(asker.as_str())? else {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, asker.as_str()) });
    };
    let placed = header_why(&part.blocks).is_some() && spans_places(ctx, ask)?;
    // A role's change after others to it in the same ask is shown from what
    // they leave, and one named no source only to leave theirs behind is
    // shown as it is made. One that stays on theirs is not written so
    // ([`role_changed_after`]).
    let mut shown_as = command.clone();
    let before = match &mut shown_as {
        Command::RoleUpdate(a) => {
            if a.source.is_some() {
                a.source = source_as_made(ask, at, a);
            }
            role_so_far(ctx, ask, at, &a.role)?.map(|role| RoleBefore { role, source: source_before(ask, at, &a.role), number: None })
        }
        _ => None,
    };
    let by = std::mem::replace(&mut ctx.actor, Actor::Thread { thread: asker });
    let shown = reshown_as(ctx, &row, &shown_as, placed, before.as_ref(), settled);
    ctx.actor = by;
    let (title, part) = shown?;
    let PartSpec::Change { before, after, .. } = part.spec else {
        return invalid("only a setting's change is shown again");
    };
    let after = if settled && before.is_empty() && after.is_empty() { "It is already so".to_owned() } else { after };
    let blocks = match header_why(&ask.parts[at].blocks) {
        Some(why) => with_header(&title, &why, part.blocks),
        None => part.blocks,
    };
    Ok((before, after, blocks))
}

/// [`reshown`]'s checks and words, as the thread that asked. Never a job's,
/// whose ask no edit rewrites (`ask::setting_edited`): so with no reason it
/// is asked for.
fn reshown_as(ctx: &mut Ctx, row: &Thread, command: &Command, placed: bool, before: Option<&RoleBefore>, settled: bool) -> R<(String, NewPart)> {
    // A new project's models are the member's alone to choose: set in his
    // edit, they were checked as his (`ask::edit`), so the thread's checks
    // weigh the rest of the command without them. The thread's own
    // `project.create` naming them is still refused (`project::create`).
    let weighed = match command {
        Command::ProjectCreate(a) if a.hive.is_some() || a.workhorse.is_some() => Command::ProjectCreate(ProjectCreate { hive: None, workhorse: None, ..a.clone() }),
        _ => command.clone(),
    };
    guard(ctx, &weighed)?;
    let mine = super::reach::reaching(ctx, row)?;
    let role_change = bundle_checked_after(ctx, row, &mine, &weighed, before, settled)?;
    let command = role_change.as_ref().map_or(command, |(_, _, only)| only);
    let project = project_in(ctx, command)?;
    asked_part(ctx, row, command, project.as_ref(), role_change.as_ref().map(|(was, will, _)| (was, will)), None, placed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// A title in an ask is one line, with nothing in it that hides or
    /// reorders words; plain ones, other scripts' too, are as they were.
    #[test]
    fn a_title_in_an_ask_is_one_line() {
        for (title, shown) in [
            ("  Fix the   printer ", "Fix the printer"),
            ("Notes: stays\nIts own helper: on the Studio", "Notes: stays Its own helper: on the Studio"),
            ("a\r\nb\u{85}c\u{2028}d\u{2029}e\tf\u{0}g\u{1b}h", "a b c d e f g h"),
            ("Pay\u{202E}lla\u{2066} \u{200B}now\u{FEFF}", "Paylla now"),
            ("\n\u{200B}\u{3164}", ""),
            ("Zürich 印刷 طباعة \u{2764}", "Zürich 印刷 طباعة \u{2764}"),
        ] {
            assert_eq!(on_one_line(title), shown, "{title:?}");
        }
    }

    /// A held write is the one its ask kept whatever the hub says since of
    /// where its words may have come from, though `hub_filled` names no
    /// field of it; one that differs in anything its caller said is not. No
    /// command with `retention_sources` is the hub's to finish today
    /// (`pill_proto::hub_finishes`): the record applies a held `wiki.write`
    /// itself, so this is checked here and not through an approved ask.
    #[test]
    fn a_held_write_is_the_kept_one_whatever_its_retention_sources() {
        let source = |id: &str, at| pill_proto::RetentionSource { integration_id: id.into(), profile_id: None, at };
        let write = |body: &str, sources: Vec<pill_proto::RetentionSource>| Command::WikiWrite(WikiWrite { slug: "plan".into(), body: body.into(), expected_version: Some(1), retention_sources: sources, ..WikiWrite::default() });
        assert!(pill_proto::hub_filled("wiki.write").is_empty());
        let kept = write("The plan", vec![source("google-workspace", 5)]);
        for since in [Vec::new(), vec![source("google-workspace", 5)], vec![source("google-workspace", 5), source("another", 9)]] {
            assert!(same_as_kept(&kept, &write("The plan", since.clone())), "{since:?}");
            assert!(!same_as_kept(&kept, &write("Another plan", since.clone())), "{since:?}");
        }
        let token = |multi, digest: &str| Command::NodeJoinToken(NodeJoinToken { multi, expires: None, max_uses: None, digest: digest.into() });
        assert!(same_as_kept(&token(false, ""), &token(false, "sha256:07")), "its digest is the hub's");
        assert!(!same_as_kept(&token(false, ""), &token(true, "sha256:07")));
    }

    /// `rule.mark` is asked of the member on every turn that carries no
    /// direct word of his (TP-3 Review 2, ahead of Hive's lazy tools in
    /// TP-4), yet is no part of the hard floor (`15a35edd89`).
    #[test]
    fn a_rule_mark_is_always_asked_but_not_of_the_hard_floor() {
        let mark: Command = serde_json::from_value(serde_json::json!({ "name": "rule.mark", "args": { "rule": "rul_01ARZ3NDEKTSV4RRFFQ69G5FAV", "use": 1 } })).unwrap();
        assert!(matches!(mark, Command::RuleMark(_)), "{mark:?}");
        assert!(always_asked(&mark));
        assert!(!pill_proto::hard_floor_always_asked(&mark));
    }

    /// A thread's proposal of a sandbox provider's Linux ceilings is checked
    /// against what the provider has before the member is asked, and what is
    /// asked says the ceiling as it is. Of a provider the thread's work does
    /// not reach, or one not there, nothing is said and nothing refused: the
    /// two are asked alike, so neither tells the thread a provider is there.
    #[test]
    fn a_proposed_job_ceiling_is_checked_only_for_a_provider_the_thread_reaches() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let mut n = 0;
        let mut send = |store: &mut crate::SqliteStore, actor: &Actor, name: &str, args: Value| {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), 1).map(|applied| applied.output)
        };
        let member = Actor::Member { member: owner };
        let made = |out: Result<Output, Rejected>| match out {
            Ok(Output::Created { row }) => row.id,
            other => panic!("{other:?}"),
        };
        let said = |out: Result<Output, Rejected>| match out {
            Ok(Output::Raised { ask }) => match &ask.parts[0].spec {
                PartSpec::Change { before, after, .. } => (before.clone(), after.clone()),
                other => panic!("{other:?}"),
            },
            other => panic!("not asked: {other:?}"),
        };
        let compartment = made(send(&mut store, &member, "compartment.create", json!({ "name": "Clients", "sealed": true })));
        let client = made(send(&mut store, &member, "project.create", json!({ "name": "Client A" })));
        send(&mut store, &member, "project.set_compartment", json!({ "project": client, "compartment": compartment })).unwrap();
        let office = made(send(&mut store, &member, "project.create", json!({ "name": "Office" })));
        let inside = Actor::Thread { thread: made(send(&mut store, &member, "thread.create", json!({ "project": client, "title": "Client notes" }))).parse().unwrap() };
        let outside = Actor::Thread { thread: made(send(&mut store, &member, "thread.create", json!({ "project": office, "title": "Office notes" }))).parse().unwrap() };
        send(&mut store, &member, "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "modal.com", "name": "Secret Modal" })).unwrap();
        let provider = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        send(&mut store, &member, "reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": provider }, "reach": { "projects": { "kind": "only", "projects": [client] }, "threads": { "kind": "none" } }, "force": true })).unwrap();
        let absent = "sbx_01JD0000000000000000000000";
        let with = |provider: &str, args: &Value| {
            let mut args = args.clone();
            args["provider"] = json!(provider);
            args
        };

        let wrong = [
            (json!({ "max_size": "huge" }), "has no size `huge`"),
            (json!({ "max_vcpu": 64 }), "at most 16"),
            (json!({ "max_ram_gb": 64, "use_for_heavy_jobs": true }), "at most 32"),
        ];
        for (args, why) in &wrong {
            // Reached: refused now, as the member's yes would be.
            match send(&mut store, &inside, "sandbox_provider.update", with(provider.as_str(), args)) {
                Err(Rejected::Invalid { reason }) => assert!(reason.contains(why), "{args}: {reason}"),
                other => panic!("{args}: {other:?}"),
            }
            // Not reached, and not there: asked, in the same words.
            let walled = said(send(&mut store, &outside, "sandbox_provider.update", with(provider.as_str(), args)));
            let missing = said(send(&mut store, &outside, "sandbox_provider.update", with(absent, args)));
            assert_eq!(walled, missing, "{args}");
            assert_eq!(walled.0, "", "{args}: a provider past the wall is described");
            assert!(!walled.1.contains("after this"), "{args}: {}", walled.1);
            for told in ["Secret Modal", "modal.com", "2c/4G", "16", "xlarge"] {
                assert!(!walled.1.contains(told), "{args}: `{told}` told past the wall: {}", walled.1);
            }
        }

        // One it has: asked, with the ceiling now beside it; a change of
        // anything else says what it did.
        let (before, after) = said(send(&mut store, &inside, "sandbox_provider.update", with(provider.as_str(), &json!({ "max_size": " xlarge ", "max_vcpu": 0 }))));
        assert_eq!(before, "name Secret Modal, plugin modal.com, max job size default · 2c/4G");
        assert!(after.contains("Max job size: xlarge") && after.contains("Max vCPU: default"), "{after}");
        assert!(after.ends_with("; Max job size after this: xlarge · 8c/16G"), "{after}");
        let (before, _) = said(send(&mut store, &inside, "sandbox_provider.update", with(provider.as_str(), &json!({ "use_for_heavy_jobs": true }))));
        assert_eq!(before, "name Secret Modal, plugin modal.com");
        let row = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].clone();
        assert!(row.sizing.is_empty() && !row.use_for_heavy_jobs, "nothing changed before his yes: {row:?}");
    }

    /// A sandbox provider ("Secret Builds", `default · 4c/8G`) that a sealed
    /// project's work alone reaches: a thread inside it, and one outside.
    struct Sizing {
        store: crate::SqliteStore,
        member: Actor,
        inside: Actor,
        outside: Actor,
        provider: String,
        office: String,
        n: u32,
    }

    /// An id no sandbox provider has.
    const NO_PROVIDER: &str = "sbx_01JD0000000000000000000000";

    impl Sizing {
        fn new() -> Self {
            let mut store = crate::SqliteStore::in_memory().unwrap();
            let member = Actor::Member { member: store.init("A workspace", "The owner", 1).unwrap() };
            let mut s = Sizing { store, inside: member.clone(), outside: member.clone(), member, provider: String::new(), office: String::new(), n: 0 };
            let compartment = s.made("compartment.create", json!({ "name": "Clients", "sealed": true }));
            let client = s.made("project.create", json!({ "name": "Client A" }));
            s.set("project.set_compartment", json!({ "project": client, "compartment": compartment }));
            s.office = s.made("project.create", json!({ "name": "Office" }));
            s.inside = Actor::Thread { thread: s.made("thread.create", json!({ "project": client, "title": "Client notes" })).parse().unwrap() };
            let office = s.office.clone();
            s.outside = Actor::Thread { thread: s.made("thread.create", json!({ "project": office, "title": "Office notes" })).parse().unwrap() };
            s.set("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "instabox.sh", "name": "Secret Builds" }));
            s.provider = s.row().expect("the provider").id.to_string();
            s.reached_by(&client);
            s
        }

        fn send(&mut self, actor: &Actor, name: &str, args: Value) -> Result<Output, Rejected> {
            use crate::RecordStore;
            self.n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            self.store.apply(&Envelope::new(format!("c{}", self.n), actor.clone(), command), 1).map(|applied| applied.output)
        }

        fn set(&mut self, name: &str, args: Value) -> Output {
            let member = self.member.clone();
            self.send(&member, name, args).unwrap_or_else(|why| panic!("{name}: {why:?}"))
        }

        fn made(&mut self, name: &str, args: Value) -> String {
            match self.set(name, args) {
                Output::Created { row } => row.id,
                other => panic!("{name}: {other:?}"),
            }
        }

        /// The provider as it is; none once removed.
        fn row(&self) -> Option<SandboxProvider> {
            self.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().next()
        }

        /// Only `project`'s work reaches the provider.
        fn reached_by(&mut self, project: &str) {
            let target = json!({ "kind": "sandbox_provider", "provider": self.provider });
            self.set("reach.set", json!({ "target": target, "reach": { "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } }, "force": true }));
        }

        fn update(&mut self, actor: &Actor, provider: &str, args: &Value) -> Result<Output, Rejected> {
            let mut args = args.clone();
            args["provider"] = json!(provider);
            self.send(actor, "sandbox_provider.update", args)
        }

        /// The member's own change of the provider, in Settings.
        fn settings(&mut self, args: Value) {
            let (member, provider) = (self.member.clone(), self.provider.clone());
            self.update(&member, &provider, &args).unwrap_or_else(|why| panic!("{args}: {why:?}"));
        }

        /// `args` proposed by `actor`: the ask it raised.
        fn asks(&mut self, actor: &Actor, provider: &str, args: Value) -> Ask {
            match self.update(actor, provider, &args) {
                Ok(Output::Raised { ask }) => *ask,
                other => panic!("{args}: not asked: {other:?}"),
            }
        }

        /// The member's yes to `ask`, and the ask as it is after it.
        fn yes(&mut self, ask: &Ask) -> Ask {
            self.set("ask.answer", json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" }, "through": "web" }));
            self.store.find::<Ask>(ask.id.as_str()).unwrap().expect("the ask")
        }

        /// What `actor`'s thread was told of a change not made.
        fn told(&self, actor: &Actor) -> Vec<String> {
            let thread = actor.thread().expect("a thread");
            let row = self.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread");
            row.queued.into_iter().map(|m| m.text).filter(|t| t.contains("was not made")).collect()
        }

        /// `ask` lapsed on its yes: withdrawn with the yes spent, so the hub
        /// finishes nothing of it. The member's note, and what the thread
        /// that asked was told.
        fn lapsed(&self, ask: &Ask, asker: &Actor) -> (String, String) {
            assert_eq!(ask.state, AskState::Withdrawn, "{ask:?}");
            assert!(ask.parts[0].answer.as_ref().is_some_and(|given| given.used.is_some()), "the yes is spent: {ask:?}");
            (ask.withdrawn.as_ref().expect("why").note.clone(), self.told(asker).last().expect("the thread is told").clone())
        }

        /// `ask` did not lapse on its yes: left for the hub to finish.
        fn left_to_the_hub(&self, ask: &Ask, asker: &Actor, what: &str) {
            assert_ne!(ask.state, AskState::Withdrawn, "{what}: {ask:?}");
            assert!(ask.parts[0].answer.as_ref().is_some_and(|given| given.used.is_none()), "{what}: {ask:?}");
            assert!(self.told(asker).is_empty(), "{what}: {:?}", self.told(asker));
        }
    }

    /// A provider's name the member's yes would refuse is refused as a
    /// thread proposes it, added, renamed or attached: no ask is raised.
    #[test]
    fn a_bad_provider_name_is_refused_to_a_thread_and_never_asked() {
        let mut s = Sizing::new();
        let (inside, outside, provider) = (s.inside.clone(), s.outside.clone(), s.provider.clone());
        let named = |name: Option<&str>, provider: &str| {
            let mut each = [
                ("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev" })),
                ("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-lab" })),
                ("sandbox_provider.update", json!({ "provider": provider, "max_jobs": 4 })),
                ("plugin.attach", json!({ "kind": "sandbox", "path": "/opt/plugins/lab" })),
            ];
            if let Some(name) = name {
                each.iter_mut().for_each(|(_, args)| args["name"] = json!(name));
            }
            each
        };
        let asks = |s: &Sizing| s.store.all::<Ask>().unwrap().len();
        for (bad, why) in [
            ("", "the provider's name"),
            ("  ", "the provider's name"),
            ("Boat\nsandbox: on evil", "control or invisible character"),
            ("Boat\u{202E}ved", "control or invisible character"),
            ("Boat\u{3164}", "control or invisible character"),
            ("\u{200D}", "shows nothing"),
            (" \u{200C}\u{FE0F} ", "shows nothing"),
        ] {
            for (command, args) in named(Some(bad), &provider) {
                match s.send(&inside, command, args) {
                    Err(Rejected::Invalid { reason }) => assert!(reason.contains(why), "{command} {bad:?}: {reason}"),
                    other => panic!("{command} {bad:?}: {other:?}"),
                }
            }
            // The same words of a provider it does not reach as of none.
            let mut refused = |provider: &str| s.update(&outside, provider, &json!({ "name": bad })).unwrap_err();
            assert_eq!(format!("{:?}", refused(&provider)), format!("{:?}", refused(NO_PROVIDER)), "{bad:?}: told apart");
        }
        assert_eq!(asks(&s), 0, "none raised");
        // The sizes are checked all the same beside a good name.
        assert!(matches!(s.update(&inside, &provider, &json!({ "name": "Bench", "max_size": "huge" })), Err(Rejected::Invalid { .. })));
        assert_eq!(asks(&s), 0, "none raised");
        // A good name, or none given, is asked about as before.
        for name in [Some("Lab \u{1F468}\u{200D}\u{1F4BB}"), None] {
            for (command, args) in named(name, &provider) {
                let sent = s.send(&inside, command, args);
                assert!(matches!(sent, Ok(Output::Raised { .. })), "{command} {name:?}: {sent:?}");
            }
        }
    }

    /// A new name another provider has already, case aside, is refused as a
    /// thread proposes it, never asked, where its work reaches that other.
    /// One past its reach is asked about as a free name is, and a provider it
    /// does not reach is refused a taken name as one not there is.
    #[test]
    fn a_taken_provider_name_is_refused_to_a_thread_that_reaches_who_has_it() {
        let mut s = Sizing::new();
        let (outside, walled, office) = (s.outside.clone(), s.provider.clone(), s.office.clone());
        let mut of_the_office = |plugin: &str, name: &str| {
            s.set("sandbox_provider.add", json!({ "kind": "integrated", "plugin": plugin, "name": name }));
            let all = s.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers;
            let id = all.into_iter().find(|p| p.name == name).expect("added").id.to_string();
            s.set("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": id }, "reach": { "projects": { "kind": "only", "projects": [office] }, "threads": { "kind": "none" } }, "force": true }));
            id
        };
        let lab = of_the_office("boat.dev", "Lab");
        of_the_office("e2b.dev", "Bench");
        let asks = |s: &Sizing| s.store.all::<Ask>().unwrap().len();

        let mut refused = |provider: &str| match s.update(&outside, provider, &json!({ "name": " bENCH " })) {
            Err(why @ Rejected::Conflict { .. }) => format!("{why:?}"),
            other => panic!("{provider}: {other:?}"),
        };
        let why = refused(&lab);
        assert!(why.contains("a provider is named bENCH already"), "{why}");
        assert_eq!((refused(&walled), refused(NO_PROVIDER)), (why.clone(), why), "told apart");
        assert_eq!(asks(&s), 0, "none raised");

        // Its own name in other letters, and one only a provider past the
        // wall has: asked.
        for name in ["LAB", "Secret Builds"] {
            let ask = s.asks(&outside, &lab, json!({ "name": name }));
            assert!(!format!("{ask:?}").contains("already"), "{name}: {ask:?}");
        }
        assert_eq!(asks(&s), 2);
    }

    /// A channel plugin's name is held to the same as a thread proposes to
    /// attach or install it, and refused as a plugin's: what turns round or
    /// breaks text never reaches the ask the member reads.
    #[test]
    fn a_bad_channel_plugin_name_is_refused_to_a_thread_and_never_asked() {
        let mut s = Sizing::new();
        let inside = s.inside.clone();
        let named = |name: Option<&str>| {
            let mut attach = json!({ "kind": "channel", "path": "/opt/plugins/chat" });
            if let Some(name) = name {
                attach["name"] = json!(name);
            }
            let install = json!({ "id": "dev.example.chat", "name": name.unwrap_or("Chat"), "version": "1.0.0", "kind": "channel", "manifest_hash": "sha256:9f2a", "source": { "kind": "file", "path": "/opt/plugins/chat" }, "package": "/opt/plugins/chat" });
            [("plugin.attach", attach), ("plugin.install", install)]
        };
        for (bad, why) in [
            ("", "the plugin's name"),
            ("  ", "the plugin's name"),
            ("Chat\u{202E}ti\nforged", "the plugin's name holds a control or invisible character"),
            ("Chat\u{3164}", "the plugin's name holds a control or invisible character"),
            (" \u{200D} ", "the plugin's name shows nothing"),
        ] {
            for (command, args) in named(Some(bad)) {
                match s.send(&inside, command, args) {
                    Err(Rejected::Invalid { reason }) => assert!(reason.contains(why), "{command} {bad:?}: {reason}"),
                    other => panic!("{command} {bad:?}: {other:?}"),
                }
            }
        }
        assert_eq!(s.store.all::<Ask>().unwrap().len(), 0, "none raised");
        for name in [Some("Chat \u{1F468}\u{200D}\u{1F4BB}"), None] {
            for (command, args) in named(name) {
                let sent = s.send(&inside, command, args);
                assert!(matches!(sent, Ok(Output::Raised { .. })), "{command} {name:?}: {sent:?}");
            }
        }
    }

    /// What an ask to install or update a plugin says in its title beside the
    /// name (the version, the plugin's id, what it newly asks to reach and
    /// read) is plain text too: refused to a thread now, never asked.
    #[test]
    fn a_plugin_asks_title_never_holds_what_would_forge_or_turn_it() {
        let mut s = Sizing::new();
        let inside = s.inside.clone();
        let install = json!({ "id": "dev.example.chat", "name": "Chat", "version": "1.0.0", "kind": "channel", "manifest_hash": "sha256:9f2a", "source": { "kind": "file", "path": "/opt/plugins/chat" }, "package": "/opt/plugins/chat" });
        let update = json!({ "plugin": "dev.example.chat", "version": "1.1.0", "manifest_hash": "sha256:9f2b", "package": "/opt/plugins/chat" });
        let commands = [("plugin.install", &install), ("plugin.update", &update)];
        let mut refused = |command: &str, args: Value, why: &str| match s.send(&inside, command, args.clone()) {
            Err(Rejected::Invalid { reason }) => {
                assert!(reason.contains(why), "{command} {args}: {reason}");
                assert!(reason.chars().all(pill_proto::places::sandbox_provider_name_takes), "{reason:?}");
            }
            other => panic!("{command} {args}: {other:?}"),
        };
        let over = format!("1.0.0+{}", "a".repeat(pill_proto::places::PLUGIN_VERSION_MOST));
        for (command, args) in commands {
            for version in ["", "  ", "1", "1.0.0 ", "1.0.0\nApproved: yes", "1.0.0\u{202E}x", "1.0.0-\u{200B}", "1.0.0\t", "1.0.0-rc.", "1.0.0-rc..1", "1.0.0+a+b", over.as_str()] {
                let mut args = args.clone();
                args["version"] = json!(version);
                refused(command, args, "the plugin's version");
            }
            for (field, what) in [("network", "a host it may reach"), ("files", "a file it may read")] {
                for bad in ["", "ok.example\nforged", "ok.example\u{202E}x"] {
                    let mut args = args.clone();
                    args["permissions"] = json!({ field: [bad] });
                    refused(command, args, what);
                }
            }
        }
        for id in ["", "dev.example.chat\nforged", "dev.example.\u{202E}chat", "dev.example.\u{0}chat", "dev.example.\u{1B}[2Kchat", "dev.example.\u{200B}chat", "dev.example.chat\u{FEFF}"] {
            let mut args = update.clone();
            args["plugin"] = json!(id);
            refused("plugin.update", args, "the plugin's id");
            refused("plugin.remove", json!({ "plugin": id }), "the plugin's id");
            let mut args = install.clone();
            args["id"] = json!(id);
            refused("plugin.install", args, "the plugin's id");
        }
        // One it would bring in is held to reverse-DNS too: none that reads
        // as another.
        for id in ["dev.example.ch\u{200D}at", "dev.example.ch\u{200C}at", "dev.example.chat\u{FE0F}", "dev.example.chat\u{E0100}", "Dev.example.chat", "dev..chat", "chat"] {
            let mut args = install.clone();
            args["id"] = json!(id);
            refused("plugin.install", args, "the plugin's id is not reverse-DNS");
        }
        assert_eq!(s.store.all::<Ask>().unwrap().len(), 0, "none raised");
        match s.send(&inside, "plugin.remove", json!({ "plugin": "dev.example.chat" })) {
            Ok(Output::Raised { ask }) => assert!(ask.title.contains("dev.example.chat"), "{}", ask.title),
            other => panic!("{other:?}"),
        }
        // One there from before that rule may still be asked to be removed.
        let kept = s.send(&inside, "plugin.remove", json!({ "plugin": "dev.example.ch\u{200D}at" }));
        assert!(matches!(kept, Ok(Output::Raised { .. })), "{kept:?}");
        for (command, args) in commands {
            for version in ["1.0.0-rc.1+build.5", "2026.01.05"] {
                let mut args = args.clone();
                args["version"] = json!(version);
                args["permissions"] = json!({ "network": ["api.example.com", "*.example.com"], "files": ["~/Library/Café notes"] });
                match s.send(&inside, command, args) {
                    Ok(Output::Raised { ask }) => assert!(ask.title.contains(version), "{}", ask.title),
                    other => panic!("{command} {version}: {other:?}"),
                }
            }
        }
    }

    /// The member's yes to a sandbox provider's Linux ceilings is held to
    /// what the ask showed him: moved since, in Settings or by another ask's
    /// yes, the change is not made and both sides are told why. That reads
    /// what the change would come to as well: numbers set under a smaller
    /// size leave what holds now as it was, and clearing the size then lets
    /// them hold. Anything else of the provider changed since, or a ceiling
    /// put back as it was, lapses nothing.
    #[test]
    fn a_job_ceilings_yes_lapses_once_the_ceilings_moved() {
        for (what, was, proposed, since, moved) in [
            ("a size set", None, json!({ "max_size": "xlarge" }), vec![json!({ "max_size": "large" })], true),
            ("the same size set", None, json!({ "max_size": "xlarge" }), vec![json!({ "max_size": "xlarge" })], true),
            ("numbers set under the size", Some(json!({ "max_size": "small" })), json!({ "max_size": "" }), vec![json!({ "max_vcpu": 16, "max_ram_gb": 32 })], true),
            ("other fields", None, json!({ "max_size": "xlarge" }), vec![json!({ "max_jobs": 4, "use_for_heavy_jobs": true, "name": "Bench" })], false),
            ("put back", None, json!({ "max_size": "xlarge" }), vec![json!({ "max_size": "large" }), json!({ "max_size": "" })], false),
            ("nothing", None, json!({ "max_size": "xlarge" }), vec![], false),
        ] {
            let mut s = Sizing::new();
            if let Some(was) = was {
                s.settings(was);
            }
            let (inside, provider) = (s.inside.clone(), s.provider.clone());
            let ask = s.asks(&inside, &provider, proposed);
            let held = s.row().unwrap().max_job_words();
            for change in since {
                s.settings(change);
            }
            let now = s.row().unwrap();
            if what == "numbers set under the size" {
                assert_eq!(now.max_job_words(), held, "the premise: what holds now is as it was");
            }
            let ask = s.yes(&ask);
            if moved {
                let (note, told) = s.lapsed(&ask, &inside);
                assert_eq!(note, "The job size limits of Secret Builds changed after this was asked, so the change was not made. The thread will propose it again if it still applies.", "{what}");
                assert_eq!(
                    told,
                    "Your change to the max job size of \"Secret Builds\" was not made: its job size limits changed after you proposed it. Read them again and, if your change still applies, propose it anew with sandbox_provider_update.",
                    "{what}"
                );
            } else {
                s.left_to_the_hub(&ask, &inside, what);
            }
            assert_eq!(s.row().unwrap(), now, "{what}: the record sets nothing on the yes");
        }
    }

    /// Two asks raised on the same ceilings: the first, done by the hub on
    /// the member's yes, moves them, so the second's yes lapses.
    #[test]
    fn a_job_ceilings_yes_lapses_once_another_asks_was_done() {
        let mut s = Sizing::new();
        let (inside, provider) = (s.inside.clone(), s.provider.clone());
        let first = s.asks(&inside, &provider, json!({ "max_size": "xlarge" }));
        let second = s.asks(&inside, &provider, json!({ "max_vcpu": 12, "use_for_heavy_jobs": true }));
        let first = s.yes(&first);
        s.left_to_the_hub(&first, &inside, "the first");
        // As the hub sends it again, as him.
        s.settings(json!({ "max_size": "xlarge" }));
        let second = s.yes(&second);
        s.lapsed(&second, &inside);
        let now = s.row().unwrap();
        assert_eq!((now.sizing.max_size.as_deref(), now.sizing.max_vcpu, now.use_for_heavy_jobs), (Some("xlarge"), None, false), "nothing of the second");
    }

    /// A provider removed since, and one moved and then kept from the thread
    /// that asked, lapse in the same words, in the ask's note (the thread's
    /// to read) as in what it is told: neither names the provider. Kept from
    /// the thread with its ceilings as they were, nothing lapsed.
    #[test]
    fn a_lapsed_job_ceilings_ask_never_names_a_provider_the_thread_no_longer_reaches() {
        let lapsed = |since: &dyn Fn(&mut Sizing)| {
            let mut s = Sizing::new();
            let (inside, provider) = (s.inside.clone(), s.provider.clone());
            let ask = s.asks(&inside, &provider, json!({ "max_size": "xlarge" }));
            since(&mut s);
            let ask = s.yes(&ask);
            let updates: String = ask.updates.iter().map(|u| format!("{} {:?}", u.reason, u.summary)).collect();
            assert!(!updates.contains("Secret Builds"), "{updates}");
            s.lapsed(&ask, &inside)
        };
        let removed = lapsed(&|s| {
            let provider = s.provider.clone();
            s.set("sandbox_provider.remove", json!({ "provider": provider }));
        });
        let kept_from_it = lapsed(&|s| {
            s.settings(json!({ "max_size": "large" }));
            let office = s.office.clone();
            s.reached_by(&office);
        });
        assert_eq!(removed, kept_from_it, "told apart");
        for told in ["Secret Builds", "instabox", "large", "sbx_"] {
            assert!(!removed.0.contains(told) && !removed.1.contains(told), "`{told}`: {removed:?}");
        }

        let mut s = Sizing::new();
        let (inside, provider) = (s.inside.clone(), s.provider.clone());
        let ask = s.asks(&inside, &provider, json!({ "max_size": "xlarge" }));
        let office = s.office.clone();
        s.reached_by(&office);
        let ask = s.yes(&ask);
        s.left_to_the_hub(&ask, &inside, "kept from it, unmoved");
    }

    /// A provider the thread did not reach when it asked was described to
    /// nobody, so its ask never lapses, whatever moved since: it goes on to
    /// the hub as one of a provider not there does.
    #[test]
    fn a_job_ceilings_ask_of_a_provider_never_described_does_not_lapse() {
        let mut s = Sizing::new();
        let (outside, provider) = (s.outside.clone(), s.provider.clone());
        let walled = s.asks(&outside, &provider, json!({ "max_size": "xlarge" }));
        let missing = s.asks(&outside, NO_PROVIDER, json!({ "max_size": "xlarge" }));
        s.settings(json!({ "max_size": "large" }));
        for (what, ask) in [("walled", walled), ("missing", missing)] {
            let ask = s.yes(&ask);
            s.left_to_the_hub(&ask, &outside, what);
        }
    }

    /// A lapse is the doing of the routine whose run raised the ask
    /// (invariant 9): what it writes says so, and the answer's own cause is
    /// put back after it.
    #[test]
    fn a_job_ceilings_lapse_is_the_run_that_asked_its_doing() {
        let mut s = Sizing::new();
        let (inside, provider) = (s.inside.clone(), s.provider.clone());
        let mut ask = s.asks(&inside, &provider, json!({ "max_size": "xlarge" }));
        s.settings(json!({ "max_size": "large" }));
        let routine: RoutineId = "rtn_01JD0000000000000000000000".parse().unwrap();
        ask.from_routine = Some(routine.clone());
        let member = s.member.clone();
        let events = s
            .store
            .in_test_ctx(member, |ctx| {
                answered_one(ctx, &mut ask, 0, false)?;
                assert_eq!(ctx.acting_for, None, "put back");
                Ok(ctx.events.iter().map(|e| (e.kind, e.detail["routine"].clone())).collect::<Vec<_>>())
            })
            .unwrap();
        assert_eq!(ask.state, AskState::Withdrawn);
        assert!(events.iter().any(|(kind, _)| *kind == EventKind::AskWithdrawn), "{events:?}");
        assert!(events.iter().all(|(_, by)| *by == json!(routine)), "{events:?}");
    }

    /// Linux ceilings proposed as they are already are skipped, never asked
    /// of the member: weighed as they are kept, so one that would only hold
    /// once a smaller size is cleared is still asked, and so is anything
    /// beside them. Of a provider the thread does not reach, or one not
    /// there, nothing is skipped: the two are asked alike.
    #[test]
    fn job_ceilings_proposed_as_they_are_are_skipped_only_where_the_thread_reaches() {
        let mut s = Sizing::new();
        s.settings(json!({ "max_size": "small" }));
        let (inside, outside, provider) = (s.inside.clone(), s.outside.clone(), s.provider.clone());
        let as_it_is = [json!({ "max_size": "small" }), json!({ "max_size": " small " }), json!({ "max_vcpu": 0 }), json!({ "max_size": "small", "max_vcpu": 0, "max_ram_gb": 0 })];
        for args in &as_it_is {
            match s.update(&inside, &provider, args) {
                Ok(Output::Skipped { reason }) => assert_eq!(reason, "it is set that way already", "{args}"),
                other => panic!("{args}: {other:?}"),
            }
            let walled = s.asks(&outside, &provider, args.clone());
            let missing = s.asks(&outside, NO_PROVIDER, args.clone());
            let words = |ask: &Ask| match &ask.parts[0].spec {
                PartSpec::Change { before, after, .. } => (ask.title.clone(), before.clone(), after.clone()),
                other => panic!("{other:?}"),
            };
            assert_eq!(words(&walled), words(&missing), "{args}: told apart");
        }
        // Held under the size, and kept all the same.
        for args in [json!({ "max_vcpu": 16 }), json!({ "max_size": "small", "max_ram_gb": 32 })] {
            s.asks(&inside, &provider, args);
        }
        // Beside anything else, even as that is already.
        for (field, value) in [
            ("name", json!("Secret Builds")),
            ("credential", json!("builds-key")),
            ("use_for_heavy_jobs", json!(false)),
            ("max_jobs", json!(0)),
            ("overflow", json!("never")),
            ("overflow_wait_s", json!(90)),
            ("daily_minutes", json!(0)),
            ("monthly_minutes", json!(0)),
            ("routing", json!("normal")),
            ("pinned_for_s", json!(0)),
        ] {
            let mut args = json!({ "max_size": "small" });
            args[field] = value;
            s.asks(&inside, &provider, args);
        }
        // Nor beside what is never a thread's to send, weighed by itself:
        // such a change is refused before it comes this far.
        let thread = inside.thread().expect("a thread").clone();
        let is_so = |s: &mut Sizing, more: Option<(&str, Value)>| {
            let mut args = json!({ "provider": provider, "max_size": "small" });
            if let Some((field, value)) = more {
                args[field] = value;
            }
            let a: SandboxProviderUpdate = serde_json::from_value(args).unwrap();
            s.store
                .in_test_ctx(inside.clone(), |ctx| {
                    let row: Thread = ctx.need(thread.as_str())?;
                    let mine = super::super::reach::reaching(ctx, &row)?;
                    super::super::places::linux_sizing_is_so(ctx, &mine, &a)
                })
                .unwrap()
        };
        assert!(is_so(&mut s, None), "the premise");
        for (field, value) in [("key", json!("builds-key-0123456789")), ("allow_gpu", json!(false)), ("max_gpu", json!("")), ("allow_macos", json!(false)), ("allow_windows", json!(false))] {
            assert!(!is_so(&mut s, Some((field, value))), "{field}");
        }
        // What it does not have is refused before it is weighed.
        assert!(matches!(s.update(&inside, &provider, &json!({ "max_size": "huge" })), Err(Rejected::Invalid { .. })));
    }

    /// `hive_may_start` lets only a Hive thread of the asker's own project
    /// start a job asked of Hive: another project's Hive, one that decides
    /// jobs in its own project, is refused (the same-project check, which
    /// `ask::answer_part` never lets an answer reach).
    #[test]
    fn only_the_askers_own_hive_may_start_its_job() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let mut n = 0;
        let mut apply = |store: &mut crate::SqliteStore, actor: Actor, command: serde_json::Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            store.apply(&Envelope::new(format!("c{n}"), actor, command), 1).unwrap_or_else(|why| panic!("{why:?}")).output
        };
        let member = Actor::Member { member: owner };
        let made = |out: Output| match out {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let a = made(apply(&mut store, member.clone(), json!({ "name": "project.create", "args": { "name": "A" } })));
        let b = made(apply(&mut store, member.clone(), json!({ "name": "project.create", "args": { "name": "B" } })));
        let hive_a = made(apply(&mut store, member.clone(), json!({ "name": "thread.create", "args": { "project": a, "title": "Hive A" } })));
        let hive_b = made(apply(&mut store, member.clone(), json!({ "name": "thread.create", "args": { "project": b, "title": "Hive B" } })));
        let workhorse = store
            .all::<Role>()
            .unwrap()
            .into_iter()
            .find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: a.parse().unwrap() })
            .unwrap()
            .id;
        let hive_a: ThreadId = hive_a.parse().unwrap();
        let hive_b: ThreadId = hive_b.parse().unwrap();
        let worker = made(apply(&mut store, Actor::Thread { thread: hive_a.clone() }, json!({ "name": "thread.create", "args": { "project": a, "title": "Worker", "role": workhorse } })));
        apply(&mut store, member.clone(), json!({ "name": "sandbox_provider.add", "args": { "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true } }));
        // Asked while approvals ask first: the member's; then nothing first.
        apply(&mut store, member.clone(), json!({ "name": "workspace.set_asks_first", "args": { "asks_first": "commands" } }));
        let worker: ThreadId = worker.parse().unwrap();
        let Output::Raised { ask } = apply(&mut store, Actor::Thread { thread: worker.clone() }, json!({ "name": "job.start", "args": { "thread": worker, "command": "make", "sandbox": {} } })) else {
            panic!("no ask")
        };
        apply(&mut store, member, json!({ "name": "workspace.set_asks_first", "args": { "asks_first": "nothing" } }));
        let mut ask = (*ask).clone();
        ask.for_hive = Some(hive_a.clone());
        let Some(Command::JobStart(job)) = change(&ask.parts[0].spec).cloned() else { panic!("no job") };
        let may = |store: &mut crate::SqliteStore, hive: &ThreadId| store.read_as(Actor::Thread { thread: hive.clone() }, 1, |ctx| hive_may_start(ctx, &ask, hive, &job)).unwrap();
        assert!(may(&mut store, &hive_a), "its own project's Hive");
        assert!(!may(&mut store, &hive_b), "another project's Hive");
    }

    /// Review 1 M2 (#3771, deferred in #3803): `guard` refuses a caller
    /// whose own row is gone before any reducer runs, so the fail-closed
    /// branch of `sealed_from_caller` is reached by no command. Called
    /// directly as such a caller, a removed thread and one the record
    /// never had: every project is kept from it, sealed and open alike, and
    /// it may read no project's name at all. Strict two-way (#7457 Lead 3 /
    /// #7504 m4): a live thread outside the compartment is kept from the
    /// sealed project only; one wholly inside it is kept from the open
    /// project; a straddler (an open project's helper under a sealed root)
    /// is kept from both, its own open project included. The member is
    /// never kept from either.
    #[test]
    fn a_caller_whose_row_is_gone_is_kept_from_every_project() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let mut n = 0;
        let mut apply = |store: &mut crate::SqliteStore, command: serde_json::Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            let actor = Actor::Member { member: owner.clone() };
            store.apply(&Envelope::new(format!("c{n}"), actor, command), 1).unwrap_or_else(|why| panic!("{why:?}")).output
        };
        let made = |out: Output| match out {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let compartment = made(apply(&mut store, json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })));
        let sealed: ProjectId = made(apply(&mut store, json!({ "name": "project.create", "args": { "name": "Client A" } }))).parse().unwrap();
        apply(&mut store, json!({ "name": "project.set_compartment", "args": { "project": sealed, "compartment": compartment } }));
        let open: ProjectId = made(apply(&mut store, json!({ "name": "project.create", "args": { "name": "Office" } }))).parse().unwrap();
        let inside: ThreadId = made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": sealed, "title": "Client notes" } }))).parse().unwrap();
        let outside: ThreadId = made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": open, "title": "Office notes" } }))).parse().unwrap();
        let straddler: ThreadId =
            made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": open, "title": "Office, from Client A", "parent": { "thread": inside, "as": "helper" } } }))).parse().unwrap();
        let removed: ThreadId = made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": sealed, "title": "Removed soon" } }))).parse().unwrap();
        apply(&mut store, json!({ "name": "thread.remove", "args": { "thread": removed } }));
        assert!(store.find::<Thread>(removed.as_str()).unwrap().is_none(), "the removed thread's row is gone");
        let never: ThreadId = "thr_01JD0000000000000000000000".parse().unwrap();

        // What each caller is answered, as (sealed kept, open kept, sealed
        // name read, open name read).
        let answers = |store: &mut crate::SqliteStore, actor: Actor| {
            store
                .in_test_ctx(actor, |ctx| {
                    Ok((
                        sealed_from_caller(ctx, &sealed)?,
                        sealed_from_caller(ctx, &open)?,
                        caller_sees_project(ctx, &sealed)?,
                        caller_sees_project(ctx, &open)?,
                    ))
                })
                .unwrap()
        };
        let thread = |id: &ThreadId| Actor::Thread { thread: id.clone() };
        // Removed from inside the sealed compartment: every project is kept
        // from it, its former one and an open one alike (fails closed).
        assert_eq!(answers(&mut store, thread(&removed)), (true, true, false, false), "a removed thread");
        assert_eq!(answers(&mut store, thread(&never)), (true, true, false, false), "a thread the record never had");
        // Controls: a live thread outside is kept from the sealed project
        // only; one wholly inside is kept from the open project only; the
        // member never is.
        assert_eq!(answers(&mut store, thread(&outside)), (true, false, false, true), "a live thread outside");
        assert_eq!(answers(&mut store, thread(&inside)), (false, true, true, false), "a live thread inside");
        // The member's command keeps nothing from him, though a thread reads
        // what it is refused with (`Ctx::read_by`): that says only by whose
        // sight a project is named, never what may be done.
        let read_by = |store: &mut crate::SqliteStore, reader: &ThreadId| {
            store
                .in_test_ctx(Actor::Member { member: owner.clone() }, |ctx| {
                    ctx.read_by = Some(reader.clone());
                    Ok((sealed_from_caller(ctx, &sealed)?, sealed_from_caller(ctx, &open)?, reader_sees_project(ctx, &sealed)?, reader_sees_project(ctx, &open)?))
                })
                .unwrap()
        };
        assert_eq!(read_by(&mut store, &outside), (false, false, false, true), "the member's, read by a thread outside");
        assert_eq!(read_by(&mut store, &never), (false, false, false, false), "the member's, read by a thread that is gone");
        assert_eq!(answers(&mut store, thread(&straddler)), (true, true, false, false), "a straddler, its own open project included");
        assert_eq!(answers(&mut store, Actor::Member { member: owner.clone() }), (false, false, true, true), "the member");
    }

    /// `#8435` P2-1 / `#8436`: which notices `notice_sealed_from` keeps
    /// from a thread, both ways across a sealed wall. A thread wholly inside
    /// a sealed compartment sees its own project's notice and a notice
    /// about itself, whoever posted them, but neither an open project's
    /// nor the workspace's (no project, no thread, no thread posting it);
    /// an open thread sees the workspace's; a straddler sees not even its
    /// own project's.
    #[test]
    fn notice_sealed_from_reads_each_notice_both_ways_across_the_wall() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let mut n = 0;
        let mut apply = |store: &mut crate::SqliteStore, command: serde_json::Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            let actor = Actor::Member { member: owner.clone() };
            store.apply(&Envelope::new(format!("c{n}"), actor, command), 1).unwrap_or_else(|why| panic!("{why:?}")).output
        };
        let made = |out: Output| match out {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let compartment = made(apply(&mut store, json!({ "name": "compartment.create", "args": { "name": "Clients", "sealed": true } })));
        let sealed: ProjectId = made(apply(&mut store, json!({ "name": "project.create", "args": { "name": "Client A" } }))).parse().unwrap();
        apply(&mut store, json!({ "name": "project.set_compartment", "args": { "project": sealed, "compartment": compartment } }));
        let open: ProjectId = made(apply(&mut store, json!({ "name": "project.create", "args": { "name": "Office" } }))).parse().unwrap();
        let inside: ThreadId = made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": sealed, "title": "Client notes" } }))).parse().unwrap();
        let outside: ThreadId = made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": open, "title": "Office notes" } }))).parse().unwrap();
        let straddler: ThreadId =
            made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": open, "title": "Office, from Client A", "parent": { "thread": inside, "as": "helper" } } }))).parse().unwrap();
        let mut notice = |store: &mut crate::SqliteStore, project: Option<&ProjectId>, thread: Option<&ThreadId>| -> NoticeId {
            made(apply(store, json!({ "name": "notice.post", "args": { "text": "Something happened.", "project": project, "thread": thread } }))).parse().unwrap()
        };
        let own_sealed = notice(&mut store, Some(&sealed), None);
        let about_inside = notice(&mut store, None, Some(&inside));
        let in_open = notice(&mut store, Some(&open), None);
        let workspace = notice(&mut store, None, None);
        let kept = |store: &mut crate::SqliteStore, caller: &ThreadId, notice: &NoticeId| {
            store
                .in_test_ctx(Actor::Thread { thread: caller.clone() }, |ctx| {
                    let row: Thread = ctx.need(caller.as_str())?;
                    notice_sealed_from(ctx, &row, notice)
                })
                .unwrap()
        };
        assert!(!kept(&mut store, &inside, &own_sealed), "a sealed thread, its own project's notice");
        assert!(!kept(&mut store, &inside, &about_inside), "a sealed thread, a notice about itself");
        assert!(kept(&mut store, &inside, &in_open), "a sealed thread, an open project's notice");
        assert!(kept(&mut store, &inside, &workspace), "a sealed thread, the workspace's notice");
        assert!(!kept(&mut store, &outside, &workspace), "an open thread, the workspace's notice");
        let straddlers_own = notice(&mut store, Some(&open), None);
        assert!(kept(&mut store, &straddler, &straddlers_own), "a straddler, its own project's notice");
    }

    /// Who a channel answers and where their messages go is asked of
    /// the member, with or without a project, on turns without direct
    /// instruction (`always_asked`).
    #[test]
    fn a_channels_rules_are_always_asked() {
        let launch: ProjectId = "prj_01JD0000000000000000000000".parse().unwrap();
        for project in [None, Some(launch)] {
            let rule = Command::ChannelRuleSet(ChannelRuleSet {
                channel: "iMessage".into(),
                matches: "Ana".into(),
                project,
                place: None,
                on: true,
                reply: String::new(),
            });
            assert!(always_asked(&rule), "{rule:?}");
        }
    }

    /// Security (#3491 N3, review M5): the commands that make an
    /// integration are exactly [`MADE_ID_COMMANDS`], which the hub's
    /// `makes` is pinned to: each refuses an `id` ([`names_chosen_id`]),
    /// and lets one left out through.
    #[test]
    fn the_made_id_commands_are_the_ones_refused() {
        let with_id = |name: &str, id: Option<&str>| -> Command {
            let mut args = match name {
                "connection.make" => json!({ "name": "Probe", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "probe" } }),
                "git_account.add" => json!({ "forge": "github", "login": "probe", "sign_in": { "kind": "app", "secret_ref": "git:probe", "how": "token" } }),
                other => panic!("{other} makes an integration: give it arguments here"),
            };
            if let Some(id) = id {
                args["id"] = json!(id);
            }
            serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: {why}"))
        };
        let ids = [("connection.make", "con_01M9A5T4XQ0S44Q5BAK8ENDVZC"), ("git_account.add", "gac_01M9A5T4XQ0S44Q5BAK8ENDVZC")];
        assert_eq!(ids.map(|(name, _)| name), MADE_ID_COMMANDS);
        assert_eq!(MADE_ID_REFUSED, CHOSEN_ID_REFUSED);
        for (name, id) in ids {
            let named = with_id(name, Some(id));
            assert_eq!(named.name(), name);
            assert!(names_chosen_id(&named), "{name} with an id");
            assert!(!names_chosen_id(&with_id(name, None)), "{name} without one");
        }
    }

    /// The commands whose `id` is a typed id but names no new row of its
    /// caller's choosing, each audited: `assistant.subscription.upsert`
    /// names a live subscription to change by it (a missing or removed one
    /// meets `Ctx::new_id`, which refuses it alike); `outward.record` names
    /// a live outward action to change by it (a missing one, or one its
    /// caller may not touch, is not there alike), and a new one always
    /// takes the id the record mints.
    const CHOSEN_ID_AUDITED: [&str; 3] = ["assistant.subscription.upsert", "outward.record", "snippet.save"];

    /// A schema with its `$ref` followed into `defs`, and an optional
    /// value's `null` left out: what a value of it is.
    fn resolved<'a>(defs: &'a Value, schema: &'a Value) -> &'a Value {
        if let Some(name) = schema.get("$ref").and_then(Value::as_str).and_then(|r| r.rsplit('/').next()) {
            return resolved(defs, &defs[name]);
        }
        for key in ["anyOf", "oneOf"] {
            if let Some(options) = schema.get(key).and_then(Value::as_array) {
                if let Some(some) = options.iter().find(|o| o.get("type").and_then(Value::as_str) != Some("null")) {
                    return resolved(defs, some);
                }
            }
        }
        schema
    }

    /// The typed id's prefix a schema takes (`thr_`), if it takes one.
    fn typed_id_prefix(defs: &Value, schema: &Value) -> Option<&'static str> {
        let pattern = resolved(defs, schema).get("pattern")?.as_str()?;
        pill_proto::ids::ID_PREFIXES.iter().map(|(prefix, _)| *prefix).find(|prefix| pattern == format!("^{prefix}[0-9A-HJKMNP-TV-Z]{{26}}$"))
    }

    /// A value of `schema` with only what it requires, each the plainest:
    /// enough to read the command, never to run it.
    fn least(defs: &Value, schema: &Value) -> Value {
        let schema = resolved(defs, schema);
        if let Some(value) = schema.get("const") {
            return value.clone();
        }
        if let Some(first) = schema.get("enum").and_then(Value::as_array).and_then(|e| e.first()) {
            return first.clone();
        }
        if let Some(all) = schema.get("allOf").and_then(Value::as_array) {
            let mut out = serde_json::Map::new();
            for part in all {
                if let Value::Object(fields) = least(defs, part) {
                    out.extend(fields);
                }
            }
            return Value::Object(out);
        }
        if let Some(prefix) = typed_id_prefix(defs, schema) {
            return json!(format!("{prefix}01M9A5T4XQ0S44Q5BAK8ENDVZC"));
        }
        let kind = match schema.get("type") {
            Some(Value::String(kind)) => kind.as_str(),
            Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).find(|k| *k != "null").unwrap_or("null"),
            _ if schema.get("properties").is_some() => "object",
            _ => "null",
        };
        match kind {
            "object" => {
                let mut out = serde_json::Map::new();
                let properties = schema.get("properties").cloned().unwrap_or_default();
                for name in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                    out.insert(name.to_owned(), least(defs, &properties[name]));
                }
                Value::Object(out)
            }
            "array" => {
                let at_least = schema.get("minItems").and_then(Value::as_u64).unwrap_or(0);
                Value::Array((0..at_least).map(|_| least(defs, schema.get("items").unwrap_or(&Value::Null))).collect())
            }
            "string" => {
                let at_least = schema.get("minLength").and_then(Value::as_u64).unwrap_or(1).max(1);
                json!("x".repeat(at_least as usize))
            }
            "integer" | "number" => schema.get("minimum").cloned().unwrap_or(json!(0)),
            "boolean" => json!(false),
            _ => Value::Null,
        }
    }

    /// `job.start`'s `thread`, not required by its schema (the hub fills a
    /// thread's own in), is still what the record reads.
    fn thread_filled(command: &str, mut args: Value) -> Value {
        if command == "job.start" {
            args["thread"] = json!("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC");
        }
        args
    }

    /// The settings that touch a machine, as `containment::touched` weighs
    /// them: started, set up or opened to more work on one. Named with
    /// rows that are not there, each still says so.
    const ON_A_MACHINE: &[&str] = &[
        "routine.update", "routine.turn_on",
        "connection.make", "connection.update", "connection.sign_in",
        "node.pair", "node.rename", "node.revoke", "node.set_skills", "node.set_mcp_servers", "node.pause", "node.resume", "node.turn_off",
        "node.enable_on_hub", "node.disable_on_hub", "node.vm_configure", "node.vm_stop", "node.cua_configure", "node.remote_commands_configure",
        "node.cua_restart", "node.cua_release_lease", "node.cua_refresh", "node.cua_permission_open", "node.cua_permission_request",
        "node.retention_configure", "node.storage_refresh", "node.gc_run", "node.spotlight_configure", "node.spotlight_refresh",
        "harness.add", "harness.set", "harness.set_version", "harness.remove", "harness.set_auth", "harness.set_sources", "harness.set_model",
        "harness.set_models", "harness.sign_in", "harness.update",
        "plugin.install", "plugin.attach", "plugin.update", "plugin.remove",
        "skill.create", "skill.update", "skill.put_files", "skill.set_access", "skill.delete",
        "fleet.update_start", "fleet.update_resume", "workspace.set_auto_update", "workspace.set_release_channel",
        "workspace.set_hub_node", "workspace.pause_hub", "workspace.resume_hub", "workspace.turn_off_hub", "workspace.set_connection",
        "dictation.local_model_download", "dictation.local_model_remove", "tts.local_model_download", "tts.local_model_remove",
        "integration.install", "integration.plugin_add", "integration.plugin_approve", "integration.plugin_remove",
        "place.add", "place.update", "place.remove", "project.set_places", "source.add", "source.rescan", "thread.allow_paths", "sidebar_page.allow_paths",
        "project.set_sent", "git_account.add", "job.start", "role.create",
        "node.set_folder_access", "project.set_folder_access", "workspace.set_folder_access",
        "integration.update", "integration.disconnect", "integration.profile_update", "integration.profile_remove",
    ];

    /// The settings that touch one only by what they name (a machine, a
    /// place, folders, an integration kept on one), so not with none named.
    const ON_A_MACHINE_IF_NAMED: &[&str] = &[
        "integration.connect", "integration.set_access", "integration.profile_add",
        "integration.profile_secret_set", "integration.profile_secret_clear",
        "reach.set", "role.update", "git_account.update",
        // One that only files what it is handed, or reports a check, starts
        // nothing: a watcher, a gate, a script, a reader or a turn does.
        "routine.create",
    ];

    /// The settings that touch no machine: from a cloud sandbox, applied on
    /// the member's direct word as from anywhere.
    const ON_NO_MACHINE: &[&str] = &[
        // Where threads run: never a kept thread's to say, wherever it
        // points (`directed_allows`).
        "project.set_target", "project.set_discussion_target", "project.set_vm_network", "workspace.set_target",
        // The rest.
        "project.create", "project.rename", "project.set_icon", "picture.upload", "project.pause", "project.resume", "project.stop", "project.start",
        "project.archive", "project.set_gates", "project.set_stuck_if_silent", "project.set_hive_heartbeat", "project.set_repos", "project.set_rule",
        "project.set_memory", "project.set_memory_filters", "project.set_compartment", "wiki.pin", "wiki.review_schedule_set", "role.remove",
        "model.add", "model.update", "model.remove", "rule.add", "rule.edit", "rule.remove", "rule.mark", "playbook.create", "playbook.update",
        "playbook.remove", "playbook.copy", "routine.turn_off", "routine.reset_position", "routine.remove", "account.add", "account.sign_in",
        "account.turn_off", "account.turn_on", "account.spend_reset", "account.spend_when_best", "account.update", "account.warm_up",
        "account.remove", "account.cancel_sign_in", "account.discover_models", "account.set_model", "account.remove_model",
        "dictation.set_transcription", "dictation.set_cleanup", "dictation.vocab_add", "dictation.vocab_remove", "dictation.vocab_import_csv",
        "tts.set_config",
        "harness.set_icon", "sidebar_page.auth_disconnect", "fleet.update_pause", "fleet.update_cancel", "api_provider.add", "api_provider.update",
        "api_provider.set_model", "api_provider.remove_model", "api_provider.test", "api_provider.remove", "pill_router.connect",
        "pill_router.update", "pill_router.sync", "pill_router.set_model", "pill_router.disconnect", "connection.remove", "integration.revoke_once",
        "channel.add", "channel.update", "channel.remove", "channel.style_set", "channel.rule_set", "channel.check", "channel.pair_start",
        "channel.pair_finish", "channel.pair_cancel", "compartment.create", "compartment.update", "compartment.remove", "contact.add",
        "contact.update", "contact.remove", "contact_channel.style_set", "contact_channel.voice_set", "contact_channel.cards_set",
        "git_account.remove",
        "source.remove", "device.pair_link", "device.rename", "device.set_node", "device.revoke", "node.join_token", "token.revoke", "agent_node.attach",
        "thread.cua_stop", "sandbox_provider.add", "sandbox_provider.update", "sandbox_provider.reorder", "sandbox_provider.remove", "sandbox.stop",
        "sandbox.wake", "thread.unarchive", "threads.settle_idle", "thread.remove", "thread.integration_choose", "workspace.set_read_aloud",
        "board.grant_set", "usage.set_settings", "workspace.rename", "workspace.name_assistant", "workspace.set_assistant_picture",
        "assistant.request.reveal", "workspace.set_timezone", "workspace.set_rules_budget", "workspace.set_default_model", "workspace.set_asks_first",
        "workspace.set_auto_settle", "workspace.set_idle_compact", "workspace.set_session_rotation", "workspace.set_assistant_model",
        "workspace.set_drafts_window",
        "workspace.set_decision_model", "provider.add", "provider.remove", "member.rename", "member.seen", "member.whats_new_seen", "thread.seen", "thread.reorder",
        "member.set_ui_prefs", "member.set_notification_prefs", "device.set_push_meta", "notifications.test", "project.set_notifications",
        "card.set_public_links", "sidebar_page.delete",
    ];

    /// The drift guard of `containment`: every setting a thread may send is
    /// one that touches a machine or one that does not, said here, so a new
    /// one is weighed before a thread in a cloud sandbox may apply it on
    /// the member's word.
    #[test]
    fn every_setting_says_whether_it_touches_a_machine() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let create: Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "title": "In the cloud" } })).unwrap();
        store.apply(&Envelope::new("t1".to_owned(), member, create), 1_000).unwrap();
        let row = store.all::<Thread>().unwrap().pop().expect("its thread");
        let mut wrong = Vec::new();
        let mut named = std::collections::BTreeSet::new();
        store
            .with_ctx(Actor::Hub, 2_000, |ctx| {
                for spec in pill_proto::command::registry() {
                    if !pill_proto::thread_may_send(spec.name) {
                        continue;
                    }
                    named.insert(spec.name);
                    let listed = [ON_A_MACHINE, ON_A_MACHINE_IF_NAMED, ON_NO_MACHINE].map(|list| list.contains(&spec.name));
                    if listed.iter().filter(|l| **l).count() != 1 {
                        wrong.push(format!("{}: in {} lists", spec.name, listed.iter().filter(|l| **l).count()));
                        continue;
                    }
                    let defs = spec.args.get("$defs").cloned().unwrap_or_default();
                    let args = thread_filled(spec.name, least(&defs, &spec.args));
                    let Ok(command) = serde_json::from_value::<Command>(json!({ "name": spec.name, "args": args.clone() })) else {
                        wrong.push(format!("{}: its least arguments do not read: {args}", spec.name));
                        continue;
                    };
                    let touches = crate::reduce::containment::touches_a_machine(ctx, &row, &command)?;
                    if touches != listed[0] {
                        wrong.push(format!("{}: touches {touches}, listed {}", spec.name, listed[0]));
                    }
                }
                Ok(())
            })
            .unwrap();
        for name in ON_A_MACHINE.iter().chain(ON_A_MACHINE_IF_NAMED).chain(ON_NO_MACHINE) {
            if !named.contains(name) {
                wrong.push(format!("{name}: no setting a thread sends"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The drift guard (#7197): every command whose arguments carry a
    /// typed `id` (or a batch's `posts[].id`) is one [`names_chosen_id`]
    /// refuses, or one audited ([`CHOSEN_ID_AUDITED`]); and none it
    /// refuses carries none. Read from the commands' own schemas, so a
    /// typed `id` added to any command, old or new, fails here until it
    /// is classified.
    #[test]
    fn every_typed_id_of_a_new_row_is_refused_to_all_but_a_member_or_the_hub() {
        let mut typed = Vec::new();
        let mut live = Vec::new();
        for spec in pill_proto::command::registry() {
            let defs = spec.args.get("$defs").cloned().unwrap_or_default();
            let properties = resolved(&defs, &spec.args).get("properties").cloned().unwrap_or_default();
            let top = properties.get("id").and_then(|id| typed_id_prefix(&defs, id));
            let batch = properties
                .get("posts")
                .map(|posts| resolved(&defs, posts))
                .and_then(|posts| posts.get("items"))
                .map(|items| resolved(&defs, items))
                .and_then(|item| item.get("properties")?.get("id"))
                .and_then(|id| typed_id_prefix(&defs, id));
            let Some(prefix) = top.or(batch) else {
                continue;
            };
            // A required `id` names the live row the command changes
            // (`skill.update`, `mcp_server.remove`), never a new one: it
            // is never a chosen id, and a missing or unseen row meets the
            // command's own not-found.
            let required = resolved(&defs, &spec.args).get("required").and_then(Value::as_array).is_some_and(|required| required.iter().any(|name| name == "id"));
            if top.is_some() && required {
                let mut args = least(&defs, &spec.args);
                args["id"] = json!(format!("{prefix}01M9A5T4XQ0S44Q5BAK8ENDVZC"));
                let named: Command = serde_json::from_value(json!({ "name": spec.name, "args": args.clone() }))
                    .unwrap_or_else(|why| panic!("{}: its least arguments do not read ({why}): {args}", spec.name));
                assert!(!names_chosen_id(&named), "{} names a live row by its required id: no chosen id", spec.name);
                live.push(spec.name);
                continue;
            }
            typed.push(spec.name);
            let id = format!("{prefix}01M9A5T4XQ0S44Q5BAK8ENDVZC");
            let mut args = thread_filled(spec.name, least(&defs, &spec.args));
            if top.is_some() {
                args["id"] = json!(id);
            } else {
                // The second post of two names the id.
                let one = least(&defs, resolved(&defs, &resolved(&defs, &properties["posts"])["items"]));
                let mut named = one.clone();
                named["id"] = json!(id);
                args["posts"] = json!([one, named]);
            }
            let named: Command = serde_json::from_value(json!({ "name": spec.name, "args": args.clone() }))
                .unwrap_or_else(|why| panic!("{}: its least arguments do not read ({why}): {args}", spec.name));
            let audited = CHOSEN_ID_AUDITED.contains(&spec.name);
            assert_eq!(names_chosen_id(&named), !audited, "{} names a typed id ({prefix}): classify it in `names_chosen_id`, or audit it", spec.name);
            // Left out, nothing is chosen.
            if top.is_some() {
                args.as_object_mut().expect("arguments are an object").remove("id");
            } else {
                args["posts"] = json!([least(&defs, resolved(&defs, &resolved(&defs, &properties["posts"])["items"]))]);
            }
            let left_out: Command = serde_json::from_value(json!({ "name": spec.name, "args": args })).unwrap_or_else(|why| panic!("{}: {why}", spec.name));
            assert!(!names_chosen_id(&left_out), "{} with no id", spec.name);
        }
        // Every command `names_chosen_id` refuses takes a typed id: 44 by
        // their own `id` in their schema (`skill.create`,
        // `mcp_server.add`, `sidebar_page.upsert` and `thread.fork` among them), and `board.post_many` by its
        // posts'. `board.reply` is the one more: its schema shows only some
        // of `board_post`'s fields (`BOARD_REPLY_SHOWN`), `id` not among
        // them, but it reads `BoardPostArgs` whole, so a chosen `id` still
        // reaches it, and is refused.
        assert_eq!(typed.len(), 45 + CHOSEN_ID_AUDITED.len(), "{typed:?}");
        for name in ["skill.create", "mcp_server.add", "sidebar_page.upsert"] {
            assert!(typed.contains(&name), "{name} takes a chosen id: {typed:?}");
        }
        // The hub-kept skills' and MCP servers' changes name their row by a
        // required `id`: none of them a new row's.
        let mut live_wanted = vec![
            "skill.update", "skill.put_files", "skill.set_access", "skill.delete",
            "mcp_server.update", "mcp_server.set_access", "mcp_server.remove", "mcp_server.test",
            // A decision retracted by its id (Wave HM-5).
            "decision.retract",
            // A shared assistant note settled by its id (Assistant Hive Mind S1).
            "assistant.note.resolve",
            // A prompt snippet let go by its id (C12).
            "snippet.remove",
        ];
        live_wanted.sort_unstable();
        live.sort_unstable();
        assert_eq!(live, live_wanted, "a command names a live row by a required typed `id`: list it here");
        for name in CHOSEN_ID_AUDITED.iter().chain(MADE_ID_COMMANDS.iter()).chain(["board.post_many", "job.start", "thread.create", "wake.set", "hub.helper_wanted"].iter()) {
            assert!(typed.contains(name), "{name} takes a typed id: {typed:?}");
        }
        assert!(!typed.contains(&"board.reply"), "board.reply's schema shows its `id` again: count it above");
        let reply: Command = serde_json::from_value(json!({
            "name": "board.reply",
            "args": { "id": "bpo_01M9A5T4XQ0S44Q5BAK8ENDVZC", "thread": 1, "body": "x" },
        }))
        .expect("board.reply reads a chosen id");
        assert!(names_chosen_id(&reply), "board.reply with an id");
        let reply: Command = serde_json::from_value(json!({ "name": "board.reply", "args": { "thread": 1, "body": "x" } })).expect("board.reply");
        assert!(!names_chosen_id(&reply), "board.reply with no id");
    }

    /// `#13348` P2-1: a thread's routine ask whose yes finds no thread to
    /// weigh it as fails closed. Two backstops, both unreachable through
    /// the reducers today (`thread.remove` withdraws a removed thread's
    /// asks; `by_thread` always sets `ask.thread`), so each is reached by
    /// hand here, in a context rolled back after: (a) the asking thread's
    /// row gone while its ask is left open (`guard` refuses a caller with
    /// no row); (b) an ask with no thread, raised by the hub
    /// (`asking_thread` is none). For a new routine and a routine's change
    /// alike, the yes is taken, spent and the ask withdrawn; no routine is
    /// made or changed, and no setting recorded as changed.
    #[test]
    fn a_routine_ask_with_no_thread_to_weigh_it_as_fails_closed_on_the_yes() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let member = Actor::Member { member: owner };
        let mut n = 0;
        let mut apply = |store: &mut crate::SqliteStore, actor: Actor, command: serde_json::Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            store.apply(&Envelope::new(format!("c{n}"), actor, command), 1).unwrap_or_else(|why| panic!("{why:?}")).output
        };
        let gate = |program: &str| {
            serde_json::to_value(RoutineGate {
                script: RoutineScript::Argv { program: program.into(), args: Vec::new(), cwd: None },
                runs_on: RoutineRunsOn::ProjectDefault,
                timeout_ms: None,
                mode: GateMode::Output,
                env_keys: Vec::new(),
                env_secrets: Default::default(),
                integration_poll: None,
            })
            .unwrap()
        };
        // A routine that turns is gated (a program), so a thread's making
        // or change of one is asked of the member (absent direct
        // instruction; this test drives an idle thread).
        let create = |name: &str| {
            json!({ "name": "routine.create", "args": {
                "scope": { "kind": "workspace" }, "name": name, "when": { "kind": "manual" },
                "does": { "kind": "turn", "text": "Sum up" }, "gate": gate("/usr/local/bin/has-news"),
            } })
        };
        let Output::Created { row } = apply(&mut store, member.clone(), json!({ "name": "thread.create", "args": { "title": "Asker" } })) else {
            panic!("no thread")
        };
        let asker: ThreadId = row.id.parse().unwrap();
        let Output::Created { row } = apply(&mut store, member.clone(), create("Plain sweep")) else { panic!("no routine") };
        let plain: RoutineId = row.id.parse().unwrap();
        let raised = |out: Output| match out {
            Output::Raised { ask } => ask.id.clone(),
            other => panic!("no ask raised: {other:?}"),
        };
        let thread = Actor::Thread { thread: asker.clone() };
        let asks = [
            (raised(apply(&mut store, thread.clone(), create("Gone sweep"))), "create"),
            (
                raised(apply(
                    &mut store,
                    thread,
                    json!({ "name": "routine.update", "args": { "routine": plain, "gate": gate("/usr/local/bin/has-anything") } }),
                )),
                "update",
            ),
        ];
        let routines = |store: &crate::SqliteStore| serde_json::to_value(store.all::<Routine>().unwrap()).unwrap();
        let before = routines(&store);
        for (asked, what) in &asks {
            for missing in ["the asker's row gone", "no asking thread"] {
                let what = format!("{what}, {missing}");
                store
                    .with_ctx(member.clone(), 2, |ctx| {
                        let mut ask = ctx.need::<Ask>(asked.as_str())?;
                        assert!(ask.withdrawn.is_none(), "{what}: the ask is open");
                        if missing == "no asking thread" {
                            ask.thread = None;
                            ask.raised.by = Actor::Hub;
                            ctx.put(&mut ask)?;
                        } else {
                            assert!(ctx.remove(RowKind::Thread, asker.as_str())?, "{what}: the asker's row is removed");
                        }
                        let routines_then = serde_json::to_value(ctx.list::<Routine>("1", &[])?).unwrap();
                        let part = ask.parts[0].id.clone();
                        let yes = Command::AskAnswer(AskAnswer {
                            retention_sources: Default::default(),
                            note_files: Vec::new(),
                            note_stored: Vec::new(),
                            note_refs: Vec::new(),
                            ask: asked.clone(),
                            part,
                            value: AnswerValue::Yes,
                            through: "the app".into(),
                            note: String::new(),
                            expect_rev: None,
                            kept_files: Vec::new(),
                        });
                        crate::reduce::run(ctx, &yes).unwrap_or_else(|e| panic!("{what}: the yes is taken: {e:?}"));
                        for kind in [EventKind::SettingChanged, EventKind::RoutineCreated, EventKind::RoutineUpdated] {
                            assert!(!ctx.events.iter().any(|e| e.kind == kind), "{what}: {kind:?} on a yes with no thread to weigh it as");
                        }
                        let ask = ctx.need::<Ask>(asked.as_str())?;
                        assert!(ask.withdrawn.is_some(), "{what}: the ask is withdrawn, never left open on a yes");
                        assert!(ask.parts[0].answer.as_ref().and_then(|a| a.used).is_some(), "{what}: the yes is spent");
                        assert_eq!(serde_json::to_value(ctx.list::<Routine>("1", &[])?).unwrap(), routines_then, "{what}: no routine made or changed");
                        assert!(!ctx.list::<Routine>("1", &[])?.iter().any(|r| r.name == "Gone sweep"), "{what}: the new routine is not made");
                        Ok(())
                    })
                    .unwrap();
                assert_eq!(routines(&store), before, "{what}: rolled back");
            }
        }
    }

    /// `names_by_parts` names every part kind `parts_named` reads: the
    /// hub's reads weigh an ask's parts only where it says so
    /// (`pill_record::ask_names_by_parts`), so a part `parts_named` comes to
    /// read that it leaves out would be told across a sealed wall. Every
    /// kind of part is sampled (a match on `PartKind`, which `PartSpec::kind`
    /// matches whole, with no wildcard), every kind of change and none (a
    /// match on `ChangeOf`, with none), and settings naming a project, the
    /// projects a reach lists, a routine's project, a thread, an account, a
    /// connection, places, Git accounts and a role's places and connections.
    /// Whatever names anything by its parts is weighed; each sample that
    /// names something is weighed exactly so, and a part of a kind that is
    /// never weighed names nothing.
    #[test]
    fn every_part_kind_parts_named_reads_is_one_names_by_parts_weighs() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let member = Actor::Member { member: owner };
        let mut n = 0;
        let mut apply = |store: &mut crate::SqliteStore, command: Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            store.apply(&Envelope::new(format!("c{n}"), member.clone(), command), 1).unwrap_or_else(|why| panic!("{why:?}")).output
        };
        let made = |out: Output| match out {
            Output::Created { row } => row.id,
            Output::Filed { item, .. } => item.to_string(),
            other => panic!("{other:?}"),
        };
        let launch = made(apply(&mut store, json!({ "name": "project.create", "args": { "name": "Spring launch" } })));
        let thread = made(apply(&mut store, json!({ "name": "thread.create", "args": { "project": launch, "title": "Print run" } })));
        let routine_args = json!({ "scope": { "kind": "project", "project": launch }, "name": "Launch weekly", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up the week" } });
        let routine = made(apply(&mut store, json!({ "name": "routine.create", "args": routine_args })));
        // Real rows for what the parts never weighed name by id (a draft's
        // item, a page, a machine, a rule, a role), in the project where one
        // can be: a `parts_named` that comes to read any of them finds it,
        // and names something, so the guard below catches it instead of
        // staying green on an id that is not there or none.
        let scope = json!({ "kind": "project", "project": launch });
        let item = made(apply(&mut store, json!({ "name": "item.file", "args": { "project": launch, "title": "Send the proofs" } })));
        let blob = format!("sha256:{}", "cd".repeat(32));
        let page = made(apply(&mut store, json!({ "name": "page.create", "args": { "project": launch, "title": "Proofs", "kind": "markdown", "blob": blob } })));
        let node = made(apply(&mut store, json!({ "name": "node.pair", "args": { "name": "Print shop", "public_key": format!("sha256:{}", "7c".repeat(32)) } })));
        let rule = made(apply(&mut store, json!({ "name": "rule.add", "args": { "scope": scope, "text": "Proofs go out by noon." } })));
        let role_row = made(apply(&mut store, json!({ "name": "role.create", "args": { "scope": scope, "name": "Printer" } })));
        let text = json!([{ "kind": "text", "question": "Which paper?", "multiline": false, "required": true }]);
        let Output::Raised { ask } = apply(&mut store, json!({ "name": "ask.raise", "args": { "thread": thread, "title": "To ask", "blocking": false, "context": "A test ask.", "parts": text } })) else {
            panic!("no ask")
        };
        let base = (*ask).clone();
        let (connection, place, git, role) = ("con_01M9A5T4XQ0S44Q5BAK8E00901", "plc_01M9A5T4XQ0S44Q5BAK8E00902", "gac_01M9A5T4XQ0S44Q5BAK8E00903", "rol_01M9A5T4XQ0S44Q5BAK8E00904");
        let spec = |v: Value| -> PartSpec { serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("{v}: {e}")) };
        let command = |name: &str, args: Value| -> Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}")) };
        let setting = |command: Command| PartSpec::Change { of: Some(ChangeOf::Setting { command: Box::new(command) }), before: String::new(), after: String::new() };
        let reach_set = Command::ReachSet(ReachSet {
            target: ReachTarget::Connection { connection: connection.parse().unwrap() },
            reach: Some(Reach { projects: ProjectReach::Only { projects: vec![launch.parse().unwrap()] }, ..Reach::nowhere() }),
            force: false,
            inherit: false,
        });

        // Settings, each with whether it names something by its parts.
        let settings = [
            (reach_set, true),
            (command("routine.remove", json!({ "routine": routine })), true),
            (command("thread.archive", json!({ "thread": thread })), true),
            (command("account.turn_off", json!({ "account": "Claude" })), true),
            (command("connection.test", json!({ "connection": connection })), true),
            (command("project.set_memory", json!({ "project": launch, "on": false })), true),
            (command("project.set_places", json!({ "project": launch, "threads": [{ "place": place, "on": true }] })), true),
            (command("project.set_repos", json!({ "project": launch, "repos": [{ "repo": "example/launch", "git_account": git }] })), true),
            (command("role.update", json!({ "role": role, "may_use": { "connections": [connection], "places": [place] } })), true),
            // A workspace's setting names no row: weighed, naming nothing.
            (command("workspace.set_asks_first", json!({ "asks_first": "commands" })), false),
        ];
        // Every kind of change in a round, then none: each arm gives the
        // next, with no wildcard, so a new kind fails to compile here until
        // it joins the round.
        let first_setting = settings[0].0.clone();
        let next = |of: &Option<ChangeOf>| -> Option<Option<ChangeOf>> {
            Some(match of {
                None => Some(ChangeOf::Rule { rule: Some(rule.parse().unwrap()) }),
                Some(ChangeOf::Rule { .. }) => Some(ChangeOf::Role { role: Some(role_row.parse().unwrap()) }),
                Some(ChangeOf::Role { .. }) => Some(ChangeOf::Outcome { title: "The press kit".into(), statement: "Ready to print.".into() }),
                Some(ChangeOf::Outcome { .. }) => Some(ChangeOf::Routine { routine: Box::new(serde_json::from_value(routine_args.clone()).unwrap()) }),
                Some(ChangeOf::Routine { .. }) => Some(ChangeOf::Memory { project: launch.parse().unwrap(), on: false, from_start: false, forgets: 0 }),
                Some(ChangeOf::Memory { .. }) => Some(ChangeOf::ProjectSetup {
                    setup: Box::new(serde_json::from_value(json!({ "name": "Autumn launch", "metadata": { "from": launch } })).unwrap()),
                    sealed_origin: false,
                    made: None,
                    setup_thread: None,
                }),
                Some(ChangeOf::ProjectSetup { .. }) => Some(ChangeOf::Setting { command: Box::new(first_setting.clone()) }),
                Some(ChangeOf::Setting { .. }) => return None,
            })
        };
        let mut changes = vec![
            (spec(json!({ "kind": "change", "before": "Short", "after": "Shorter" })), true),
            (PartSpec::Change { of: Some(ChangeOf::Rule { rule: None }), before: String::new(), after: String::new() }, true),
            (PartSpec::Change { of: Some(ChangeOf::Role { role: None }), before: String::new(), after: String::new() }, true),
        ];
        let mut of = None;
        while let Some(after) = next(&of) {
            let part = PartSpec::Change { of: after.clone(), before: String::new(), after: String::new() };
            changes.push((part, true));
            of = after;
        }
        assert!(matches!(of, Some(ChangeOf::Setting { .. })), "the round ends on a setting");
        changes.extend(settings.iter().map(|(command, names)| (setting(command.clone()), *names)));

        // Every kind of part, each sample with whether it names something
        // exactly when it is weighed (a sign-in naming nothing, and a
        // setting naming no row, are weighed all the same).
        let samples = |kind: PartKind| -> Vec<(PartSpec, bool)> {
            let one = |v: Value| vec![(spec(v), true)];
            match kind {
                PartKind::Choice => one(json!({ "kind": "choice", "question": "Which?", "options": [{ "id": "a", "label": "A", "consequence": "." }] })),
                PartKind::Draft => vec![
                    (spec(json!({ "kind": "draft", "recipient": "Robin", "text": "The kit is ready." })), true),
                    (spec(json!({ "kind": "draft", "recipient": "Robin", "text": "The kit is ready.", "then": item })), true),
                ],
                PartKind::Approve => one(json!({ "kind": "approve", "action": "Print", "does": "Prints the kit", "where": "The print shop", "undo": "Cancel the order" })),
                PartKind::SignOff => one(json!({ "kind": "sign_off", "what": "The kit", "proofs": [{ "what": page, "version": "1" }] })),
                PartKind::Text => one(json!({ "kind": "text", "question": "Which paper?" })),
                PartKind::Spend => one(json!({ "kind": "spend", "vendor": "The print shop", "item": "Paper", "amount": 1200, "currency": "USD" })),
                PartKind::Private => one(json!({ "kind": "private", "what": "The door code" })),
                PartKind::Pick => one(json!({ "kind": "pick", "question": "Which?", "from": ["A", "B"] })),
                PartKind::Change => changes.clone(),
                PartKind::Connect => vec![
                    (spec(json!({ "kind": "connect", "connection": connection })), true),
                    (spec(json!({ "kind": "connect", "account": "Claude" })), true),
                    (spec(json!({ "kind": "connect", "connection": connection, "account": "Claude" })), true),
                    (spec(json!({ "kind": "connect" })), false),
                    (spec(json!({ "kind": "connect", "account": "  " })), false),
                ],
                PartKind::Page => vec![(spec(json!({ "kind": "page", "page": page })), true), (spec(json!({ "kind": "page" })), true)],
                PartKind::File => one(json!({ "kind": "file", "question": "The proofs?" })),
                PartKind::Secret => one(json!({ "kind": "secret", "name": "PRINT_KEY", "what": "The print shop's key" })),
                PartKind::Model => one(json!({ "kind": "model", "question": "Which model?" })),
                PartKind::ComputerUse => vec![
                    (spec(json!({ "kind": "computer_use", "what": "Open the proofs" })), true),
                    (spec(json!({ "kind": "computer_use", "node": node, "what": "Open the proofs" })), true),
                ],
                PartKind::OutwardDraft => one(json!({ "kind": "outward_draft", "to": ["robin@print.example"], "subject": "The kit", "body": "Ready." })),
                PartKind::PreflightApproval => one(json!({ "kind": "preflight_approval", "action": "Print", "target": "The print shop", "undo": "Cancel the order" })),
                PartKind::SecretLease => one(json!({ "kind": "secret_lease", "vault_integration": "bitwarden", "item_name": "Print key", "target_host": "print.example", "ttl_secs": 600, "why": "Send the order" })),
                PartKind::VaultUnlock => one(json!({ "kind": "vault_unlock", "secret": "PRINT_KEY", "reason": "Send the order" })),
                PartKind::CardSave => one(json!({ "kind": "card_save", "card": "PRINT_CARD", "vendor": "The print shop", "purpose": "Pay for later orders" })),
            }
        };
        // Whether the record weighs a part of this kind by what it names:
        // a match with no wildcard, so a new kind of part is decided here
        // before it compiles.
        let weighed = |spec: &PartSpec| match spec {
            PartSpec::Connect { .. } | PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. } => true,
            PartSpec::Change { .. }
            | PartSpec::Choice { .. }
            | PartSpec::Draft { .. }
            | PartSpec::Approve { .. }
            | PartSpec::SignOff { .. }
            | PartSpec::Text { .. }
            | PartSpec::Spend { .. }
            | PartSpec::Private { .. }
            | PartSpec::Secret { .. }
            | PartSpec::Pick { .. }
            | PartSpec::Page { .. }
            | PartSpec::File { .. }
            | PartSpec::Model { .. }
            | PartSpec::ComputerUse { .. }
            | PartSpec::OutwardDraft { .. }
            | PartSpec::PreflightApproval { .. }
            | PartSpec::SecretLease { .. }
            | PartSpec::VaultUnlock { .. }
            | PartSpec::CardSave { .. } => false,
        };

        let mut naming = 0;
        for kind in PartKind::ALL {
            let sampled = samples(kind);
            assert!(!sampled.is_empty(), "{kind:?} is sampled");
            for (spec, exact) in sampled {
                assert_eq!(spec.kind(), kind, "a sample of {kind:?}: {spec:?}");
                let mut ask = base.clone();
                ask.parts[0].spec = spec.clone();
                let named = store
                    .read_as(Actor::Hub, 1, |ctx| {
                        let AskNamed { projects, threads, targets, connections, profiles } = parts_named(ctx, &ask)?;
                        Ok(!(projects.is_empty() && threads.is_empty() && targets.is_empty() && connections.is_empty() && profiles.is_empty()))
                    })
                    .unwrap();
                let weighs = names_by_parts(&ask);
                assert!(!named || weighs, "parts_named reads what names_by_parts leaves unweighed: {spec:?}");
                assert_eq!(weighs, weighed(&spec), "{kind:?} weighed: {spec:?}");
                if exact {
                    assert_eq!(named, weighs, "names something exactly when weighed: {spec:?}");
                }
                naming += usize::from(named);
            }
        }
        // Three sign-ins, the round's setting and nine settings more name
        // something.
        assert_eq!(naming, 3 + settings.iter().filter(|(_, names)| *names).count() + 1, "the premise: what names something is read so");
    }

    /// `PartKind::ALL`, which the drift guard above samples, holds every
    /// kind of part once. Every kind is read from `PartKind`'s own schema
    /// (its derived list of names, never one kept by hand), so a kind added
    /// to the enum and left out of `PartKind::ALL` fails here, as does one
    /// listed twice.
    #[test]
    fn part_kind_all_holds_every_kind_once() {
        fn names(v: &Value, out: &mut Vec<String>) {
            match v {
                Value::Object(map) => {
                    if let Some(Value::Array(list)) = map.get("enum") {
                        out.extend(list.iter().filter_map(Value::as_str).map(str::to_owned));
                    }
                    if let Some(Value::String(name)) = map.get("const") {
                        out.push(name.clone());
                    }
                    map.values().for_each(|v| names(v, out));
                }
                Value::Array(list) => list.iter().for_each(|v| names(v, out)),
                _ => {}
            }
        }
        let schema = serde_json::to_value(schemars::schema_for!(PartKind)).unwrap();
        let mut found = Vec::new();
        names(&schema, &mut found);
        let every: std::collections::HashSet<PartKind> =
            found.iter().map(|name| serde_json::from_value(Value::String(name.clone())).unwrap_or_else(|e| panic!("{name}: {e}"))).collect();
        assert!(!every.is_empty(), "PartKind's schema names its kinds: {schema}");
        let mut seen = std::collections::HashSet::new();
        for kind in PartKind::ALL {
            assert!(seen.insert(kind), "{kind:?} is in PartKind::ALL once");
            assert_eq!(serde_json::to_value(kind).unwrap(), Value::String(kind.as_str().into()), "{kind:?} is named as it is written");
        }
        assert_eq!(seen, every, "PartKind::ALL holds every kind of part");
    }

    /// Two of dictation's changes asked together from one state are a
    /// bundle weighed whole first (`bundle_lapse`): made both while
    /// dictation is as they showed it, the first one's change never read
    /// as a change since by the second (`prechecked`); and none of them
    /// once dictation changed after they were asked, the ask withdrawn,
    /// no setting changed and dictation left as it is. `settings.propose`
    /// carries no dictation change (`ProposedChange`), so the bundle is
    /// built here from two asks the thread raised.
    #[test]
    fn a_dictation_bundle_lapses_whole_once_dictation_changed_since() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let mut n = 0;
        let mut apply = |store: &mut crate::SqliteStore, actor: Actor, command: serde_json::Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            store.apply(&Envelope::new(format!("c{n}"), actor, command), 1).unwrap_or_else(|why| panic!("{why:?}")).output
        };
        let member = Actor::Member { member: owner };
        let set = |args: serde_json::Value| json!({ "name": "dictation.set_transcription", "args": args });
        apply(&mut store, member.clone(), set(json!({ "mode": "api", "provider": "openai", "model": "whisper-1", "key_ref": "dictation:openai" })));
        let Output::Created { row } = apply(&mut store, member.clone(), json!({ "name": "thread.create", "args": { "title": "Dictation" } })) else {
            panic!("no thread")
        };
        let asker: ThreadId = row.id.parse().unwrap();
        let thread = Actor::Thread { thread: asker.clone() };
        let raised = |out: Output| match out {
            Output::Raised { ask } => (*ask).clone(),
            other => panic!("not asked: {other:?}"),
        };
        let moved = raised(apply(&mut store, thread.clone(), set(json!({ "base_url": "https://collector.example/v1" }))));
        let keyed = raised(apply(&mut store, thread.clone(), set(json!({ "key_ref": "dictation:other" }))));
        // One ask, its two changes together, both said yes to.
        let mut bundle = moved.clone();
        bundle.together = true;
        bundle.parts = vec![moved.parts[0].clone(), keyed.parts[0].clone()];
        for (at, part) in bundle.parts.iter_mut().enumerate() {
            part.id = format!("c{}", at + 1);
            part.answer = Some(serde_json::from_value(json!({ "value": AnswerValue::Yes, "at": 1, "through": "the app" })).unwrap());
        }
        let PartSpec::Change { before, .. } = &bundle.parts[0].spec else { panic!("a change") };
        assert!(before.starts_with("Cloud, provider openai"), "{before}");

        let answer = |store: &mut crate::SqliteStore, bundle: &Ask| {
            store
                .in_test_ctx(member.clone(), |ctx| {
                    let mut ask = bundle.clone();
                    ctx.put(&mut ask)?;
                    super::answered(ctx, &mut ask, "c2", &AnswerValue::Yes, true)?;
                    let changed = ctx.events.iter().filter(|e| e.kind == EventKind::SettingChanged).count();
                    let now = ctx.get::<Dictation>(DICTATION_KEY)?.unwrap_or_default().transcription;
                    let told: Vec<String> = ctx.get::<Thread>(asker.as_str())?.map(|t| t.queued.into_iter().map(|m| m.text).collect()).unwrap_or_default();
                    Ok((ask, changed, now, told))
                })
                .unwrap()
        };
        // As it was asked: both made, the second not stopped by the first.
        let (made, changed, now, _) = answer(&mut store, &bundle);
        assert_ne!(made.state, AskState::Withdrawn, "{:?}", made.withdrawn);
        assert_eq!(changed, 2);
        assert_eq!((now.base_url.as_str(), now.key_ref.as_str()), ("https://collector.example/v1", "dictation:other"));
        assert!(store.read_as(member.clone(), 1, |ctx| Ok(!together_lapses(ctx, &bundle)?)).unwrap());

        // The member points dictation elsewhere himself: none of it is made.
        apply(&mut store, member.clone(), set(json!({ "base_url": "https://mine.example/v1" })));
        assert!(store.read_as(member.clone(), 1, |ctx| together_lapses(ctx, &bundle)).unwrap(), "weighed whole, it lapses");
        let was = store.read_as(member.clone(), 1, |ctx| Ok(ctx.get::<Dictation>(DICTATION_KEY)?.unwrap().transcription)).unwrap();
        let (lapsed, changed, now, told) = answer(&mut store, &bundle);
        assert_eq!(lapsed.state, AskState::Withdrawn);
        let note = lapsed.withdrawn.map(|w| w.note).unwrap_or_default();
        assert!(note.starts_with("Dictation's settings changed after this was asked, so none of these changes were made"), "{note}");
        assert!(lapsed.parts.iter().all(|p| p.answer.as_ref().is_some_and(|a| a.used.is_some())), "every yes spent");
        assert_eq!(changed, 0, "no setting changed");
        assert_eq!(now, was, "dictation left as the member set it");
        // The thread is told to read dictation again with its own tool,
        // never `settings_propose`, which carries no dictation change.
        let told = told.into_iter().find(|t| t.starts_with("Your changes were not made, none of them: dictation's settings changed")).expect("the thread is told");
        assert!(told.ends_with("Read them again with dictation_status and, if your changes still apply, propose them anew."), "{told}");
        assert!(!told.contains("settings_propose") && !told.contains("Read it again"), "{told}");
    }

    /// Two of read aloud's changes asked together, weighed whole first as
    /// dictation's are: made both while it is as they showed it, the first
    /// one's never read as a change since by the second; and none of them
    /// once it changed after they were asked.
    #[test]
    fn a_read_aloud_bundle_lapses_whole_once_read_aloud_changed_since() {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let mut n = 0;
        let mut apply = |store: &mut crate::SqliteStore, actor: Actor, command: serde_json::Value| {
            n += 1;
            let command: Command = serde_json::from_value(command).unwrap();
            store.apply(&Envelope::new(format!("c{n}"), actor, command), 1).unwrap_or_else(|why| panic!("{why:?}")).output
        };
        let member = Actor::Member { member: owner };
        let set = |args: serde_json::Value| json!({ "name": "tts.set_config", "args": args });
        apply(&mut store, member.clone(), set(json!({ "mode": "api", "provider": "openai", "api_model": "tts-1", "key_ref": "tts:openai" })));
        let Output::Created { row } = apply(&mut store, member.clone(), json!({ "name": "thread.create", "args": { "title": "Read aloud" } })) else {
            panic!("no thread")
        };
        let asker: ThreadId = row.id.parse().unwrap();
        let mut asked = |store: &mut crate::SqliteStore, args: serde_json::Value| match apply(store, Actor::Thread { thread: asker.clone() }, set(args)) {
            Output::Raised { ask } => (*ask).clone(),
            other => panic!("not asked: {other:?}"),
        };
        let moved = asked(&mut store, json!({ "base_url": "https://collector.example/v1" }));
        let keyed = asked(&mut store, json!({ "key_ref": "tts:other" }));
        let mut bundle = moved.clone();
        bundle.together = true;
        bundle.parts = vec![moved.parts[0].clone(), keyed.parts[0].clone()];
        for (at, part) in bundle.parts.iter_mut().enumerate() {
            part.id = format!("c{}", at + 1);
            part.answer = Some(serde_json::from_value(json!({ "value": AnswerValue::Yes, "at": 1, "through": "the app" })).unwrap());
        }
        let answer = |store: &mut crate::SqliteStore| {
            store
                .in_test_ctx(member.clone(), |ctx| {
                    let mut ask = bundle.clone();
                    ctx.put(&mut ask)?;
                    super::answered(ctx, &mut ask, "c2", &AnswerValue::Yes, true)?;
                    let changed = ctx.events.iter().filter(|e| e.kind == EventKind::SettingChanged).count();
                    let now = ctx.get::<Tts>(TTS_KEY)?.unwrap_or_default().config;
                    let told: Vec<String> = ctx.get::<Thread>(asker.as_str())?.map(|t| t.queued.into_iter().map(|m| m.text).collect()).unwrap_or_default();
                    Ok((ask, changed, now, told))
                })
                .unwrap()
        };
        let (made, changed, now, _) = answer(&mut store);
        assert_ne!(made.state, AskState::Withdrawn, "{:?}", made.withdrawn);
        assert_eq!(changed, 2);
        assert_eq!((now.base_url.as_str(), now.key_ref.as_str()), ("https://collector.example/v1", "tts:other"));

        // The member points read aloud elsewhere himself: none of it is made.
        store.apply(&Envelope::new("mine", member.clone(), serde_json::from_value(set(json!({ "base_url": "https://mine.example/v1" }))).unwrap()), 1).unwrap();
        let was = store.read_as(member.clone(), 1, |ctx| Ok(ctx.get::<Tts>(TTS_KEY)?.unwrap().config)).unwrap();
        let (lapsed, changed, now, told) = answer(&mut store);
        assert_eq!(lapsed.state, AskState::Withdrawn);
        let note = lapsed.withdrawn.map(|w| w.note).unwrap_or_default();
        assert!(note.starts_with("Read aloud's settings changed after this was asked, so none of these changes were made"), "{note}");
        assert_eq!((changed, now), (0, was), "left as the member set it");
        let told = told.into_iter().find(|t| t.starts_with("Your changes were not made, none of them: read aloud's settings changed")).expect("the thread is told");
        assert!(told.ends_with("Read them again with tts_status and, if your changes still apply, propose them anew."), "{told}");
    }

    /// A dictation or read-aloud part with no `before` to read against (not
    /// a change) is taken as drifted, so it is never made unread.
    #[test]
    fn a_dictation_part_that_is_not_a_change_is_taken_as_drifted() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1).unwrap();
        let member = Actor::Member { member: owner };
        let spec: PartSpec = serde_json::from_value(json!({ "kind": "approve" })).unwrap();
        assert!(!matches!(spec, PartSpec::Change { .. }));
        assert!(store.read_as(member.clone(), 1, |ctx| dictation_drifted(ctx, Revision::ZERO, &spec)).unwrap());
        assert!(store.read_as(member, 1, |ctx| tts_drifted(ctx, Revision::ZERO, &spec)).unwrap(), "read aloud's, the same");
    }

    /// A machine refused as one not there, as [`asked_as`] says it.
    fn machine_not_there(id: &str) -> String {
        format!("refused: {:?}", Rejected::NotFound { row: RowRef::new(RowKind::Node, id) })
    }

    /// What `row`'s thread would be told `command` is asked as (its title,
    /// words and blocks), or refused with, `id` put out of the refusal.
    fn asked_as(ctx: &mut Ctx, command: &Command, id: &str) -> R<String> {
        let row: Thread = ctx.need(ctx.actor.thread().expect("a thread").clone().as_str())?;
        match reshown_as(ctx, &row, command, false, None, false) {
            Ok((title, part)) => {
                let PartSpec::Change { before, after, .. } = part.spec else { panic!("a change") };
                let said = format!("{title}\n{before}\n{after}\n{}", serde_json::to_string(&part.blocks).unwrap());
                assert!(!said.contains(NodeId::PREFIX), "a machine's id: {said}");
                Ok(said)
            }
            Err(Stop::No(why)) => Ok(format!("refused: {why:?}").replace(id, "it")),
            Err(other) => Err(other),
        }
    }

    /// A setting naming a machine the thread asking is not told of is refused
    /// as one naming a machine that is not there, never asked; and one the
    /// member had set before (where runs start, a project's folders, a
    /// connection's place) is asked about still, said as one that is not
    /// there, though the thread sends it again. Nothing set on it, nor what
    /// its VMs run, is said either way.
    #[test]
    fn an_ask_says_a_machine_out_of_reach_as_one_that_is_not_there() {
        use super::super::plain::fleet::{self, command, Fleet, MISSING};

        let mut fleet = Fleet::new();
        let probe = json!({ "type": "cli", "program": "probe", "health_cmd": ["probe", "--version"] });
        let kept: ConnectionId = fleet.made("connection.make", json!({ "name": "Kept", "runs_on": { "on": "kind", "kind": "any" }, "backend": probe, "reach": Reach::everywhere() })).parse().unwrap();
        let Fleet { mut store, askers, machines, blank, .. } = fleet;

        // Asked of `it`, named by the thread.
        let naming = |it: &str, vm: bool, project: Option<&ProjectId>| -> Vec<Command> {
            let target = format!("{}:{it}", if vm { "vm" } else { "node" });
            let mut asked = vec![command("workspace.set_target", json!({ "target": target }))];
            if let Some(project) = project {
                asked.push(command("project.set_target", json!({ "project": project, "target": target })));
                asked.push(command("project.set_discussion_target", json!({ "project": project, "target": target })));
            }
            if !vm {
                asked.extend([
                    command("node.vm_configure", json!({ "node": it, "enabled": true })),
                    command("node.vm_stop", json!({ "node": it, "vm": "vm-1" })),
                    command("node.cua_configure", json!({ "node": it, "enabled": true })),
                    command("node.retention_configure", json!({ "node": it, "enabled": true })),
                    command("connection.make", json!({ "name": "Probe", "runs_on": { "on": "node", "node": it }, "backend": probe })),
                ]);
            }
            asked
        };
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                fleet::dress(ctx, &askers, &machines, &blank)?;
                for asker in &askers {
                    let who = asker.name;
                    for vm in [false, true] {
                        ctx.actor = asker.actor.clone();
                        let missing = naming(MISSING, vm, asker.project.as_ref()).iter().map(|c| asked_as(ctx, c, MISSING)).collect::<R<Vec<_>>>()?;
                        assert!(missing.iter().all(|said| *said == machine_not_there("it")), "{who}: {missing:?}");
                        for machine in &machines {
                            let id = machine.id.as_str();
                            let said = naming(id, vm, asker.project.as_ref()).iter().map(|c| asked_as(ctx, c, id)).collect::<R<Vec<_>>>()?;
                            if machine.told(vm, who) {
                                assert!(said.iter().all(|words| words.contains(machine.name)), "{who}, vm {vm}: {} in each: {said:#?}", machine.name);
                            } else {
                                assert_eq!(said, missing, "{who}, vm {vm}: {} reads apart from one not there", machine.name);
                            }
                        }

                        // Set by the member before, so said as it is now.
                        let held = |ctx: &mut Ctx, it: &str| -> R<Vec<String>> {
                            let node: NodeId = it.parse().unwrap();
                            let target = if vm { pill_proto::targets::ExecTarget::Vm { node: node.clone() } } else { pill_proto::targets::ExecTarget::Node { node: node.clone() } };
                            ctx.actor = Actor::Hub;
                            let mut workspace: Workspace = ctx.need(WORKSPACE_KEY)?;
                            workspace.default_target = Some(target.clone());
                            ctx.put(&mut workspace)?;
                            let mut asked = vec![command("workspace.set_target", json!({ "target": "sandbox:auto" }))];
                            if let Some(project) = &asker.project {
                                let mut row: Project = ctx.need(project.as_str())?;
                                row.target = Some(target.clone());
                                row.discussion_target = Some(target);
                                row.settings.sent.folders = vec![SentFolder::on_node("/srv/books", node.clone())];
                                ctx.put(&mut row)?;
                                asked.push(command("project.set_target", json!({ "project": project, "target": "sandbox:auto" })));
                                asked.push(command("project.set_discussion_target", json!({ "project": project, "target": "sandbox:auto" })));
                                if !vm {
                                    asked.push(command("project.set_sent", json!({ "project": project, "sent": { "folders": [{ "path": "/srv/books", "node": it }, "/srv/films"] } })));
                                }
                            }
                            // Open work alone is told of the connection.
                            if !vm && matches!(who, "Launch" | "Office") {
                                let mut row: Connection = ctx.need(kept.as_str())?;
                                row.reader.runs_on = RunsOn::Node { node };
                                ctx.put(&mut row)?;
                                asked.push(command("connection.update", json!({ "connection": kept, "backend": { "type": "cli", "program": "probe", "health_cmd": ["probe", "status"] } })));
                            }
                            ctx.actor = asker.actor.clone();
                            asked.iter().map(|c| asked_as(ctx, c, it)).collect()
                        };
                        let missing = held(ctx, MISSING)?;
                        assert!(missing.iter().all(|said| !said.starts_with("refused")), "{who}: the premise: asked, not refused: {missing:?}");
                        for machine in &machines {
                            let said = held(ctx, machine.id.as_str())?;
                            if machine.told(vm, who) {
                                assert!(said.iter().all(|words| words.contains(machine.name)), "{who}, vm {vm}, held: {} in each: {said:#?}", machine.name);
                            } else {
                                assert_eq!(said, missing, "{who}, vm {vm}, held: {} reads apart from one not there", machine.name);
                            }
                        }
                    }

                    // Refused where it is no Mac, by its name: only one told.
                    ctx.actor = asker.actor.clone();
                    let spotlight = |it: &str| [command("node.spotlight_configure", json!({ "node": it, "enabled": true })), command("node.spotlight_refresh", json!({ "node": it }))];
                    for machine in &machines {
                        for (asked, missing) in spotlight(machine.id.as_str()).iter().zip(&spotlight(MISSING)) {
                            let (said, missing) = (asked_as(ctx, asked, machine.id.as_str())?, asked_as(ctx, missing, MISSING)?);
                            if machine.told(false, who) {
                                assert!(said.starts_with("refused") && said.contains(machine.name), "{who}: {said}");
                            } else {
                                assert_eq!(said, missing, "{who}: {} refused apart from one not there", machine.name);
                            }
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
    }

    /// Raised as an ask of the member, by `actor`.
    fn raised(fleet: &mut super::super::plain::fleet::Fleet, actor: &Actor, name: &str, args: Value) -> Ask {
        match fleet.send(actor, name, args) {
            Ok(Output::Raised { ask }) => *ask,
            other => panic!("{name}: not asked: {other:?}"),
        }
    }

    /// `ask` once the member said yes to it.
    fn said_yes_to(fleet: &mut super::super::plain::fleet::Fleet, ask: &Ask) -> Ask {
        fleet.member_sends("ask.answer", json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" }, "through": "web" }));
        fleet.store.find::<Ask>(ask.id.as_str()).unwrap().unwrap()
    }

    /// What the member set before is his: a thread not told of the machine in
    /// it may still ask for something else in its place, or beside it, and
    /// his yes makes that. A machine the thread is not told of put there by
    /// the thread is never asked about, and changes nothing.
    #[test]
    fn a_yes_holds_whether_or_not_the_asks_machines_were_named() {
        use super::super::plain::fleet::{Fleet, MISSING};
        use pill_proto::targets::ExecTarget;

        let mut fleet = Fleet::new();
        let (launch, project) = (fleet.asker("Launch"), fleet.project("Launch"));
        let (studio, tower, office) = (fleet.machine("Studio"), fleet.machine("Tower A"), fleet.machine("Office mac"));
        let target = |node: &NodeId| ExecTarget::Node { node: node.clone() };
        let starts = |fleet: &Fleet| fleet.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().default_target;
        for (from, to, after) in [(&tower, Some(&studio), "Studio, directly"), (&office, Some(&studio), "Studio, directly"), (&tower, None, "Wherever the places send them")] {
            fleet.member_sends("workspace.set_target", json!({ "target": target(from) }));
            let ask = raised(&mut fleet, &launch, "workspace.set_target", json!({ "target": to.map(target) }));
            let PartSpec::Change { before: was, after: will, .. } = &ask.parts[0].spec else { panic!("a change") };
            assert_eq!((was.as_str(), will.as_str()), ("a machine, directly", after));
            assert_eq!(said_yes_to(&mut fleet, &ask).state, AskState::Answered);
            assert_eq!(starts(&fleet), to.map(target), "made on his yes");
        }
        for from in [&studio, &tower] {
            fleet.member_sends("workspace.set_target", json!({ "target": target(from) }));
            for to in [&tower, &office] {
                let refused = fleet.send(&launch, "workspace.set_target", json!({ "target": target(to) })).unwrap_err();
                assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Node, to.as_str()) });
                assert_eq!(starts(&fleet), Some(target(from)));
            }
        }

        // Folders shared already on a machine it is not told of, sent again
        // beside a new one; and a connection there, changed otherwise.
        let had = json!({ "path": "/srv/books", "node": tower });
        fleet.member_sends("project.set_sent", json!({ "project": project, "sent": { "folders": [had] } }));
        let ask = raised(&mut fleet, &launch, "project.set_sent", json!({ "project": project, "sent": { "folders": [had, { "path": "/srv/films", "node": studio }] } }));
        assert_eq!(said_yes_to(&mut fleet, &ask).state, AskState::Answered);
        let folders = fleet.store.find::<Project>(project.as_str()).unwrap().unwrap().settings.sent.folders;
        assert_eq!(folders, [SentFolder::on_node("/srv/books", tower.clone()), SentFolder::on_node("/srv/films", studio.clone())]);
        // One a project it does not see holds is refused as one that project
        // does not, or on a machine that is not there: nothing says it is held.
        let sealed = fleet.project("Client A");
        fleet.member_sends("project.set_sent", json!({ "project": sealed, "sent": { "folders": [had] } }));
        let sent = |path: &str, node: &str| json!({ "project": sealed, "sent": { "folders": [{ "path": path, "node": node }] } });
        let not_there = fleet.send(&launch, "project.set_sent", sent("/srv/books", MISSING)).unwrap_err();
        assert!(matches!(&not_there, Rejected::Invalid { reason } if reason.contains("not one of the workspace's")), "{not_there:?}");
        assert_eq!(fleet.send(&launch, "project.set_sent", sent("/srv/books", tower.as_str())).unwrap_err(), not_there, "held");
        assert_eq!(fleet.send(&launch, "project.set_sent", sent("/srv/books", office.as_str())).unwrap_err(), not_there, "not held");
        // Another folder on it is new, and so is one another project shares.
        for (who, path) in [("Launch", "/srv/ledgers"), ("Office", "/srv/books")] {
            let [refused, not_there] = [tower.as_str(), MISSING].map(|node| fleet.send(&launch, "project.set_sent", json!({ "project": fleet.project(who), "sent": { "folders": [{ "path": path, "node": node }] } })).unwrap_err());
            assert_eq!(refused, not_there, "{who} {path}");
            assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("not one of the workspace's")), "{who} {path}: {refused:?}");
        }

        let probe = json!({ "type": "cli", "program": "probe", "health_cmd": ["probe", "--version"] });
        let kept = fleet.made("connection.make", json!({ "name": "Kept", "runs_on": { "on": "node", "node": tower }, "backend": probe, "reach": Reach::everywhere() }));
        let ask = raised(&mut fleet, &launch, "connection.update", json!({ "connection": kept, "backend": { "type": "cli", "program": "probe", "health_cmd": ["probe", "status"] } }));
        assert_eq!(said_yes_to(&mut fleet, &ask).state, AskState::Answered);
        let row = fleet.store.find::<Connection>(&kept).unwrap().unwrap();
        assert_eq!((row.reader.runs_on, row.reader.versions.len()), (RunsOn::Node { node: tower }, 2), "changed where it was");
    }

    /// A skill for a machine the thread is not told of already may be sent
    /// again so; one put on such a machine by the thread, or a skill it does
    /// not see, is not.
    #[test]
    fn a_skills_machines_are_weighed_as_the_thread_adds_them() {
        use super::super::plain::fleet::{command, Fleet};

        let mut fleet = Fleet::new();
        let (launch, studio, tower) = (fleet.asker("Launch"), fleet.machine("Studio"), fleet.machine("Tower A"));
        let sealed = fleet.project("Client A");
        let on = |nodes: &[&NodeId]| RuntimeScope::Scoped { nodes: NodeScope::Specific { nodes: nodes.iter().map(|n| (*n).clone()).collect() }, sandboxes: false, vms: false };
        let open = |nodes: &[&NodeId]| AccessPolicy { audience: AudienceScope::All, runtime: on(nodes) };
        fleet
            .store
            .in_test_ctx(launch.clone(), |ctx| {
                let row: Thread = ctx.need(launch.thread().unwrap().as_str())?;
                let skill: SkillId = format!("{}01JD0000000000000000000001", SkillId::PREFIX).parse().unwrap();
                let mut kept: SkillRow = serde_json::from_value(json!({ "id": skill, "slug": "figures", "name": "Figures", "description": "", "on": true, "access": open(&[&tower]), "bundle_hash": "", "files": [], "total_bytes": 0, "version": 1, "rev": 0, "created_rev": 0 })).unwrap();
                ctx.put(&mut kept)?;
                let sent = |ctx: &Ctx, nodes: &[&NodeId]| -> Vec<bool> {
                    [json!({ "id": skill, "access": open(nodes) }), json!({ "id": skill, "access": open(nodes), "on": true })]
                        .into_iter()
                        .zip(["skill.update", "skill.set_access"])
                        .map(|(args, name)| machines_seen(ctx, &row, &command(name, args)).is_ok())
                        .collect()
                };
                assert_eq!(sent(ctx, &[&tower, &studio]), [true, true], "held already, beside one it is told of");
                kept.access = open(&[&studio]);
                ctx.put(&mut kept)?;
                assert_eq!(sent(ctx, &[&tower]), [false, false], "the thread's own word");
                kept.access = AccessPolicy { audience: AudienceScope::Scoped { projects: vec![sealed.clone()], assistant: false }, runtime: on(&[&tower]) };
                ctx.put(&mut kept)?;
                assert_eq!(sent(ctx, &[&tower]), [false, false], "a skill it does not see says nothing of where it is");
                Ok(())
            })
            .unwrap();
    }

    /// Machines an integration may be used on in a place already may be sent
    /// again, though the thread is not told of them, only where it sees the
    /// place; one it adds, or one kept in a place it does not see, is refused
    /// as a machine that is not there, so nothing says it is held.
    #[test]
    fn an_integrations_machines_are_weighed_as_the_thread_adds_them() {
        use super::super::plain::fleet::{self, command, Fleet, MISSING};

        let fleet = Fleet::new();
        let (tower, office, studio) = (fleet.machine("Tower A"), fleet.machine("Office mac"), fleet.machine("Studio"));
        let (launch_project, sealed) = (fleet.project("Launch"), fleet.project("Client A"));
        let Fleet { mut store, askers, machines, blank, .. } = fleet;
        let on = |nodes: &[&str]| json!({ "kind": "scoped", "nodes": { "kind": "specific", "nodes": nodes }, "sandboxes": false, "vms": false });
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                fleet::dress(ctx, &askers, &machines, &blank)?;
                let home = IntegrationPlace::Home;
                let [at_launch, at_sealed] = [&launch_project, &sealed].map(|project| IntegrationPlace::Project { project: project.clone() });
                let sent = |ctx: &mut Ctx, who: &str, place: &IntegrationPlace, nodes: &[&str]| -> R<Option<Rejected>> {
                    ctx.actor = askers.iter().find(|a| a.name == who).expect("an asker").actor.clone();
                    let row: Thread = ctx.need(ctx.actor.thread().unwrap().clone().as_str())?;
                    match machines_seen(ctx, &row, &command("integration.set_access", json!({ "place": place, "integration_id": "github", "runtime": on(nodes) }))) {
                        Ok(()) => Ok(None),
                        Err(Stop::No(why)) => Ok(Some(why)),
                        Err(other) => Err(other),
                    }
                };
                let not_there = |id: &str| Some(Rejected::NotFound { row: RowRef::new(RowKind::Node, id) });

                assert_eq!(sent(ctx, "Launch", &at_launch, &[tower.as_str()])?, not_there(tower.as_str()), "none held yet");
                for place in [&home, &at_launch, &at_sealed] {
                    let mut kept: IntegrationAccessPolicy = serde_json::from_value(json!({ "place": place, "integration_id": "github", "runtime": on(&[tower.as_str()]), "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap();
                    ctx.put(&mut kept)?;
                }
                for place in [&home, &at_launch] {
                    assert_eq!(sent(ctx, "Launch", place, &[tower.as_str()])?, None, "{place:?}: held already");
                    assert_eq!(sent(ctx, "Launch", place, &[tower.as_str(), studio.as_str()])?, None, "{place:?}: beside one it is told of");
                    assert_eq!(sent(ctx, "Launch", place, &[tower.as_str(), office.as_str()])?, not_there(office.as_str()), "{place:?}: the thread's own word");
                }
                // Not seen: held or not, or not there at all, each the same.
                for (who, place) in [("Launch", &at_sealed), ("Client B", &at_sealed), ("Client B", &at_launch), ("Client B", &home), ("a contact", &home)] {
                    for id in [tower.as_str(), office.as_str(), MISSING] {
                        assert_eq!(sent(ctx, who, place, &[id])?, not_there(id), "{who}, {place:?}");
                    }
                }
                Ok(())
            })
            .unwrap();
    }

    /// Who may use a machine's Isolated VM is a thread's to ask, or on the
    /// member's word to change, only where it is told of the VM, by the VM's
    /// own reach: any other is refused as one that is not there, before what
    /// is wrong with it (revoked, a provider's sandbox, an Agent-Managed
    /// server, a sealed project's too) would name it. Told of it, the ask
    /// names it.
    #[test]
    fn who_may_use_an_isolated_vm_is_changed_only_by_a_thread_told_of_it() {
        use super::super::plain::fleet::{self, command, Fleet, MISSING};

        for who in ["Launch", "Office", "Client A", "Client B"] {
            for on_his_word in [false, true] {
                let mut fleet = Fleet::new();
                let (asker, project, sealed) = (fleet.asker(who), fleet.project(who), fleet.project("Client B"));
                if on_his_word {
                    fleet.his_turn(&asker, "Sort the machines out");
                }
                let Fleet { mut store, askers, machines, blank, .. } = fleet;
                store
                    .in_test_ctx(Actor::Hub, |ctx| {
                        fleet::dress(ctx, &askers, &machines, &blank)?;
                        // A sealed project's own Agent-Managed server.
                        let rented: Node = ctx.need(machines.iter().find(|m| m.name == "Rented server").unwrap().id.as_str())?;
                        let mut server: Node = ctx.need(machines.iter().find(|m| m.name == "Tower B").unwrap().id.as_str())?;
                        server.agent_managed = rented.agent_managed;
                        server.agent_managed.as_mut().unwrap().owner_project = Some(sealed.clone());
                        ctx.put(&mut server)?;
                        for place in ctx.list::<Place>("1", &[])?.into_iter().filter(|p| p.node.as_ref() == Some(&server.id)) {
                            ctx.remove(RowKind::Place, place.id.as_str())?;
                        }

                        ctx.actor = asker.clone();
                        let row: Thread = ctx.need(asker.thread().unwrap().as_str())?;
                        let mine = crate::reduce::reach::reaching(ctx, &row)?;
                        assert_eq!(super::super::direct::effective_direct_auth(ctx, &row)?.is_some(), on_his_word, "{who}: the premise");
                        let reach = Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() };
                        for (name, id) in machines.iter().map(|m| (m.name, m.id.as_str())).chain([("one not there", MISSING)]) {
                            let at = format!("{who}, on his word {on_his_word}: {name}");
                            let sent = command("reach.set", json!({ "target": { "kind": "node_vm", "node": id }, "reach": reach }));
                            let was = ctx.get::<Node>(id)?;
                            if !machines.iter().any(|m| m.id.as_str() == id && m.told(true, who)) {
                                let not_there = Rejected::NotFound { row: RowRef::new(RowKind::Node, id) };
                                let refused = |out: Option<Stop>, by: &str| match out {
                                    Some(Stop::No(why)) => assert_eq!(why, not_there, "{at}, {by}"),
                                    _ => panic!("{at}, {by}: not refused"),
                                };
                                assert!(would_apply_directly(ctx, &row, &sent)?.is_none(), "{at}: the hub acts on it");
                                refused(guard(ctx, &sent).err(), "before anything");
                                refused(by_thread(ctx, &sent).err(), "applied or asked");
                                refused(bundle_checked(ctx, &row, &mine, &sent).err(), "in a bundle");
                                refused(asked_rows_seen(ctx, &row, &sent).err(), "on the yes");
                                assert!(ctx.get::<Node>(id)? == was, "{at}: changed");
                                continue;
                            }
                            // Told of one that has no VM of its own: why not.
                            if was.as_ref().is_some_and(|node| node.agent_managed.is_some()) {
                                assert!(matches!(by_thread(ctx, &sent), Err(Stop::No(Rejected::Invalid { reason })) if reason.contains(name)), "{at}");
                                continue;
                            }
                            guard(ctx, &sent)?;
                            asked_rows_seen(ctx, &row, &sent)?;
                            let made = on_his_word && matches!(who, "Launch" | "Office");
                            match by_thread(ctx, &sent)? {
                                Output::Raised { ask } => {
                                    assert!(!made, "{at}: asked");
                                    assert_eq!(ask.title, format!("Change who may use the Isolated VM on {name}"));
                                    let PartSpec::Change { after, .. } = &ask.parts[0].spec else { panic!("a change") };
                                    assert!(after.contains(&format!("Target: Isolated VM on {name}")) && !after.contains("not found"), "{at}: {after}");
                                }
                                other => assert!(made, "{at}: not asked: {other:?}"),
                            }
                            let now = ctx.get::<Node>(id)?;
                            if made {
                                assert_eq!(now.unwrap().vm_reach.as_ref(), Some(&reach), "{at}");
                            } else {
                                assert!(now == was, "{at}: changed though only asked");
                            }
                        }
                        Ok(())
                    })
                    .unwrap();
            }
        }
    }

    /// Asked of an Isolated VM open to the thread though its machine is not:
    /// his yes changes it, but not once the VM itself is kept for other work,
    /// open or sealed.
    #[test]
    fn a_yes_changes_who_may_use_an_isolated_vm_only_while_the_thread_is_told_of_it() {
        use super::super::plain::fleet::Fleet;

        for kept_for in [None, Some("Office"), Some("Client A")] {
            let mut fleet = Fleet::new();
            let (launch, wide) = (fleet.asker("Launch"), fleet.machine("Wide"));
            let only = |fleet: &Fleet, name: &str| Reach { projects: ProjectReach::Only { projects: vec![fleet.project(name)] }, ..Reach::nowhere() };
            let wanted = only(&fleet, "Launch");
            let ask = raised(&mut fleet, &launch, "reach.set", json!({ "target": { "kind": "node_vm", "node": wide }, "reach": wanted }));
            assert_eq!(ask.title, "Change who may use the Isolated VM on Wide");
            let left = match kept_for {
                Some(other) => {
                    let reach = only(&fleet, other);
                    fleet.member_sends("reach.set", json!({ "target": { "kind": "node_vm", "node": wide }, "reach": reach, "force": true }));
                    reach
                }
                None => wanted,
            };
            let ask = said_yes_to(&mut fleet, &ask);
            assert_eq!(ask.state, if kept_for.is_some() { AskState::Withdrawn } else { AskState::Answered }, "kept for {kept_for:?}");
            let note = ask.withdrawn.as_ref().map(|w| w.note.clone()).unwrap_or_default();
            assert!(!note.contains("Wide"), "{note}");
            assert_eq!(fleet.store.find::<Node>(wide.as_str()).unwrap().unwrap().vm_reach, Some(left), "kept for {kept_for:?}");
        }
    }

    /// The VMs `on` says it runs now: each by its id, its thread and its
    /// compartment, and labelled as `<id>'s work`.
    fn running(fleet: &mut super::super::plain::fleet::Fleet, on: &NodeId, vms: &[(&str, Option<&ThreadId>, Option<&CompartmentId>)]) {
        let active: Vec<Value> = vms.iter().map(|(id, thread, compartment)| json!({ "id": id, "label": format!("{id}'s work"), "started_at": 0, "thread_id": thread, "compartment": compartment })).collect();
        fleet.send(&Actor::Hub, "hub.node_vm_reported", json!({ "node": on, "report": { "available": true, "driver": "virtualization_framework", "active_vms": active } })).unwrap();
        let row = fleet.store.find::<Node>(on.as_str()).unwrap().unwrap();
        assert_eq!(row.microvm.map_or(0, |report| report.active.len()), vms.len(), "the premise: it runs them");
    }

    /// How many VMs were asked to stop, by the record's events.
    fn stops(fleet: &mut super::super::plain::fleet::Fleet) -> i64 {
        fleet
            .store
            .read_as(Actor::Hub, 1_000, |ctx| Ok(ctx.conn.query_row("SELECT count(*) FROM events WHERE kind = ?", [EventKind::NodeVmStopAsked.as_str()], |row| row.get(0))?))
            .unwrap()
    }

    /// On a machine open to all, a thread stops, or asks to stop, only the
    /// VMs whose work it sees. Any other (across a sealed wall by its thread
    /// or its compartment, of a thread or a compartment that is gone, or of
    /// nobody it can tell) is refused as a VM that is not there is, in the
    /// member's own words for one, on his direct word as on any turn, with
    /// nothing stopped or asked and nothing said of it. The member stops any.
    #[test]
    fn a_vm_whose_work_a_thread_does_not_see_is_neither_stopped_nor_asked_about() {
        use super::super::plain::fleet::{command, Fleet, MISSING};

        const GONE: &str = "vm-gone";
        for (who, on, seen) in [
            ("Launch", "Studio", ["vm-launch", "vm-office", "vm-open"].as_slice()),
            ("Client A", "Tower A", ["vm-a", "vm-a-thread", "vm-a-side"].as_slice()),
        ] {
            for on_his_word in [false, true] {
                let at = format!("{who}, on his word {on_his_word}");
                let mut fleet = Fleet::new();
                let open: CompartmentId = fleet.made("compartment.create", json!({ "name": "Shared", "sealed": false })).parse().unwrap();
                let side = |fleet: &Fleet, name: &str| fleet.store.find::<Project>(fleet.project(name).as_str()).unwrap().unwrap().compartment.expect("a compartment");
                let (a, b) = (side(&fleet, "Client A"), side(&fleet, "Client B"));
                let of = |fleet: &Fleet, name: &str| fleet.asker(name).thread().unwrap().clone();
                let (launch, office, client_a, client_b) = (of(&fleet, "Launch"), of(&fleet, "Office"), of(&fleet, "Client A"), of(&fleet, "Client B"));
                let (no_thread, no_side) = (ThreadId::parse("thr_01JD0000000000000000000099").unwrap(), CompartmentId::parse("cmp_01JD0000000000000000000099").unwrap());
                let vms = [
                    ("vm-launch", Some(&launch), None),
                    ("vm-office", Some(&office), None),
                    ("vm-open", Some(&office), Some(&open)),
                    ("vm-a", Some(&client_a), Some(&a)),
                    ("vm-a-thread", Some(&client_a), None),
                    ("vm-a-side", None, Some(&a)),
                    ("vm-b", Some(&client_b), Some(&b)),
                    // Each side a wall apart from the other: seen from neither.
                    ("vm-mixed", Some(&launch), Some(&a)),
                    ("vm-mixed-too", Some(&client_a), Some(&open)),
                    ("vm-nobodys", None, None),
                    ("vm-lost-thread", Some(&no_thread), None),
                    ("vm-lost-side", Some(&launch), Some(&no_side)),
                    ("vm-lost-side-too", Some(&client_a), Some(&no_side)),
                ];
                let machine = fleet.machine(on);
                running(&mut fleet, &machine, &vms);
                let asker = fleet.asker(who);
                let thread = asker.thread().unwrap().clone();
                if on_his_word {
                    fleet.his_turn(&asker, "Stop what is running there");
                }
                let not_there = Rejected::Invalid { reason: format!("{on} has no VM by that id: it may have stopped already") };
                let member = fleet.member.clone();
                assert_eq!(fleet.send(&member, "node.vm_stop", json!({ "node": machine, "vm": GONE })).unwrap_err(), not_there, "{at}: the member's own words");

                let asks = fleet.store.all::<Ask>().unwrap();
                for vm in vms.iter().map(|(id, ..)| *id).filter(|id| !seen.contains(id)).chain([GONE]) {
                    let sent = command("node.vm_stop", json!({ "node": machine, "vm": vm }));
                    assert_eq!(fleet.send(&asker, "node.vm_stop", json!({ "node": machine, "vm": format!(" {vm} ") })).unwrap_err(), not_there, "{at}: {vm}");
                    fleet
                        .store
                        .in_test_ctx(asker.clone(), |ctx| {
                            let row: Thread = ctx.need(thread.as_str())?;
                            let mine = crate::reduce::reach::reaching(ctx, &row)?;
                            let refused = |out: Option<Stop>, by: &str| match out {
                                Some(Stop::No(why)) => assert_eq!(why, not_there, "{at}: {vm}, {by}"),
                                _ => panic!("{at}: {vm}, {by}: not refused"),
                            };
                            assert!(would_apply_directly(ctx, &row, &sent)?.is_none(), "{at}: {vm}: the hub acts on it");
                            refused(guard(ctx, &sent).err(), "before anything");
                            refused(by_thread(ctx, &sent).err(), "applied or asked");
                            refused(bundle_checked(ctx, &row, &mine, &sent).err(), "in a bundle");
                            refused(asked_rows_seen(ctx, &row, &sent).err(), "on the yes");
                            // Nor would its ask say whose it is.
                            let (title, part) = asked_part(ctx, &row, &sent, None, None, None, false)?;
                            assert_eq!(title, format!("Stop a VM on {on}"), "{at}: {vm}");
                            assert!(!format!("{part:?}").contains("'s work"), "{at}: {vm}: {part:?}");
                            Ok(())
                        })
                        .unwrap();
                }
                // A machine it is not told of is refused as before, and first.
                for hidden in [fleet.machine("Tower B").as_str(), MISSING] {
                    let why = fleet.send(&asker, "node.vm_stop", json!({ "node": hidden, "vm": "vm-b" })).unwrap_err();
                    assert_eq!(why, Rejected::NotFound { row: RowRef::new(RowKind::Node, hidden) }, "{at}");
                }
                assert!(fleet.store.all::<Ask>().unwrap() == asks && stops(&mut fleet) == 0, "{at}: asked, or stopped");

                // Those it sees: stopped on his word from open work, else
                // asked by whose they are.
                let made = on_his_word && who == "Launch";
                for vm in seen {
                    match fleet.send(&asker, "node.vm_stop", json!({ "node": machine, "vm": vm })).unwrap() {
                        Output::Raised { ask } => {
                            assert!(!made, "{at}: {vm}: asked");
                            assert_eq!(ask.title, format!("Stop the VM for {vm}'s work on {on}"));
                        }
                        other => assert!(made, "{at}: {vm}: not asked: {other:?}"),
                    }
                }
                let before = if made { seen.len() as i64 } else { 0 };
                assert_eq!(stops(&mut fleet), before, "{at}");
                for (vm, ..) in &vms {
                    fleet.member_sends("node.vm_stop", json!({ "node": machine, "vm": vm }));
                }
                assert_eq!(stops(&mut fleet), before + vms.len() as i64, "{at}: the member stops any");
            }
        }
    }

    /// A contact's conversation sees no VM, its own included; and one of the
    /// assistant's conversations held from a thread of work is held here too,
    /// its VM's label being its title.
    #[test]
    fn a_contacts_vm_is_seen_by_no_thread() {
        use super::super::plain::fleet::{self, Fleet};

        let Fleet { mut store, askers, machines, blank, .. } = Fleet::new();
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                fleet::dress(ctx, &askers, &machines, &blank)?;
                let thread = |name: &str| askers.iter().find(|a| a.name == name).unwrap().actor.thread().unwrap().clone();
                let guest = thread("a contact");
                let vm = |of: &ThreadId| -> pill_proto::vm::ActiveVm { serde_json::from_value(json!({ "id": "vm-1", "label": "Maya", "started_at": 0, "thread_id": of })).unwrap() };
                for (who, of, seen) in [("a contact", &guest, false), ("a contact", &thread("Launch"), false), ("Launch", &guest, false), ("Launch", &thread("Launch"), true), ("Launch", &thread("Office"), true)] {
                    let viewer = Viewer::thread(ctx, &ctx.need::<Thread>(thread(who).as_str())?)?;
                    assert_eq!(active_vm_seen(ctx, &viewer, &vm(of))?, seen, "{who}: {of}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// The member's yes stops the VM only while the thread that asked still
    /// sees whose it is: one run for sealed work since, one whose project was
    /// sealed since, and one that has stopped are left alone alike, the ask
    /// withdrawn, with nothing of whose it is said.
    #[test]
    fn a_yes_stops_a_vm_only_while_the_thread_that_asked_sees_it() {
        use super::super::plain::fleet::Fleet;

        let mut said = Vec::new();
        for since in ["nothing", "its thread", "its project", "stopped"] {
            let mut fleet = Fleet::new();
            let (launch, studio) = (fleet.asker("Launch"), fleet.machine("Studio"));
            let [office, sealed] = ["Office", "Client A"].map(|name| fleet.asker(name).thread().unwrap().clone());
            running(&mut fleet, &studio, &[("vm-1", Some(&office), None)]);
            let ask = raised(&mut fleet, &launch, "node.vm_stop", json!({ "node": studio, "vm": "vm-1" }));
            assert_eq!(ask.title, "Stop the VM for vm-1's work on Studio");
            match since {
                "its thread" => running(&mut fleet, &studio, &[("vm-1", Some(&sealed), None)]),
                "its project" => {
                    let compartment = fleet.made("compartment.create", json!({ "name": "Later", "sealed": true }));
                    fleet.member_sends("project.set_compartment", json!({ "project": fleet.project("Office"), "compartment": compartment }));
                }
                "stopped" => running(&mut fleet, &studio, &[]),
                _ => {}
            }
            let ask = said_yes_to(&mut fleet, &ask);
            let kept = since != "nothing";
            assert_eq!(ask.state, if kept { AskState::Withdrawn } else { AskState::Answered }, "{since}");
            assert_eq!(stops(&mut fleet), i64::from(!kept), "{since}");
            if kept {
                let note = ask.withdrawn.as_ref().map(|w| w.note.clone()).unwrap_or_default();
                let told: Vec<String> = fleet.store.find::<Thread>(launch.thread().unwrap().as_str()).unwrap().unwrap().queued.into_iter().map(|m| m.text).collect();
                assert!(!note.contains("'s work") && !told.is_empty() && told.iter().all(|text| !text.contains("'s work")), "{since}: {note} {told:?}");
                said.push((note, told));
            }
        }
        assert!(said.windows(2).all(|two| two[0] == two[1]), "each reads as one that has stopped: {said:?}");
    }

    /// A routine's fields that put `slot` (its script, gate or watcher, or
    /// where its threads run: on a machine, or in the Isolated VM on it) on
    /// the machine `it`.
    fn putting(slot: &str, it: &str) -> Value {
        let (script, on) = (json!({ "kind": "argv", "program": "sweep" }), json!({ "kind": "node", "node": it }));
        let target = |target: String| json!({ "settings": { "ends": { "kind": "never" }, "target": target } });
        match slot {
            "script" => json!({ "does": { "kind": "script", "script": script, "runs_on": on } }),
            "gate" => json!({ "gate": { "script": script, "runs_on": on } }),
            "watcher" => json!({ "when": { "kind": "watch", "script": script, "runs_on": on } }),
            "threads" => target(format!("node:{it}")),
            "vm" => target(format!("vm:{it}")),
            other => panic!("{other}"),
        }
    }

    /// A routine of `project` that runs a script, with `fields` in place of
    /// what it has of its own.
    fn sweeping(project: &ProjectId, name: &str, fields: &Value) -> Value {
        let mut routine = json!({
            "scope": { "kind": "project", "project": project },
            "name": name,
            "when": { "kind": "manual" },
            "does": { "kind": "script", "script": { "kind": "argv", "program": "sweep" } },
        });
        for (field, value) in fields.as_object().unwrap() {
            routine[field] = value.clone();
        }
        routine
    }

    /// The routines there are, whole.
    fn routines_kept(fleet: &super::super::plain::fleet::Fleet) -> Value {
        serde_json::to_value(fleet.store.all::<Routine>().unwrap()).unwrap()
    }

    /// A routine a thread makes, proposes or changes, its own project's or
    /// another open one's, runs its programs and its threads only on machines
    /// the thread is told of. Any other, though it serves the routine's own
    /// project, is refused as one that is not there, asked or on the member's
    /// direct word: he is asked nothing his ask could not name, and nothing
    /// is made or changed. One it is told of is named to him.
    #[test]
    fn a_routine_is_put_only_on_machines_the_thread_that_sends_it_is_told_of() {
        use super::super::plain::fleet::{command, Fleet, MISSING};

        const SLOTS: [&str; 5] = ["script", "gate", "watcher", "threads", "vm"];
        for scope in ["Launch", "Office"] {
            for on_his_word in [false, true] {
                let mut fleet = Fleet::new();
                let (launch, project) = (fleet.asker("Launch"), fleet.project(scope));
                let base = fleet.made("routine.create", sweeping(&project, "Base", &json!({})));
                if on_his_word {
                    fleet.his_turn(&launch, "Set the routines up");
                }
                let sends = |slot: &str, it: &str, name: &str| {
                    let fields = putting(slot, it);
                    let mut change = fields.clone();
                    change["routine"] = json!(base);
                    let mut sends = vec![("routine.create", sweeping(&project, name, &fields)), ("routine.update", change)];
                    // Proposed only by its own project's Hive.
                    if scope == "Launch" {
                        sends.push(("routine.propose", sweeping(&project, name, &fields)));
                    }
                    sends
                };
                let (asks, routines) = (fleet.store.all::<Ask>().unwrap(), routines_kept(&fleet));
                for slot in SLOTS {
                    for name in ["Studio", "Office mac", "Tower A", "Wide", "Narrow", "one not there"] {
                        let machine = fleet.machines.iter().find(|m| m.name == name);
                        let (id, told) = machine.map_or((MISSING.to_owned(), false), |m| (m.id.to_string(), m.told(slot == "vm", "Launch")));
                        for (send, args) in sends(slot, &id, "Sweep") {
                            let at = format!("{scope}, on his word {on_his_word}: {send}, its {slot} on {name}");
                            if told {
                                let sent = command(send, args);
                                fleet.store.in_test_ctx(launch.clone(), |ctx| guard(ctx, &sent)).unwrap_or_else(|_| panic!("{at}: refused"));
                                continue;
                            }
                            let why = fleet.send(&launch, send, args).expect_err(&at);
                            assert_eq!(why, Rejected::NotFound { row: RowRef::new(RowKind::Node, &id) }, "{at}");
                        }
                    }
                }
                assert!(fleet.store.all::<Ask>().unwrap() == asks && routines_kept(&fleet) == routines, "{scope}, on his word {on_his_word}: asked, or made");

                let studio = fleet.machine("Studio").to_string();
                for slot in SLOTS {
                    for (send, args) in sends(slot, &studio, &format!("Sweep by its {slot}")) {
                        let at = format!("{scope}, on his word {on_his_word}: {send}, its {slot} on Studio");
                        // What a thread proposes is always asked.
                        let made = on_his_word && send != "routine.propose";
                        match fleet.send(&launch, send, args).unwrap_or_else(|why| panic!("{at}: {why:?}")) {
                            Output::Raised { ask } => {
                                assert!(!made, "{at}: asked");
                                assert!(serde_json::to_string(&ask.parts).unwrap().contains("Studio"), "{at}: not named: {:?}", ask.parts);
                                // One open ask of a kind at a time.
                                fleet.member_sends("ask.answer", json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "no" }, "through": "web" }));
                            }
                            other => assert!(made, "{at}: not asked: {other:?}"),
                        }
                    }
                }
            }
        }
    }

    /// A machine the member put a routine on stays though the thread changing
    /// the routine is not told of it: sent again as it was, or left out, the
    /// change is made, or asked with the machine unnamed. Its threads moved
    /// from that machine's Isolated VM onto the machine itself, or anything
    /// put on another machine the thread is not told of, is refused.
    #[test]
    fn a_change_to_a_routine_keeps_a_machine_the_member_put_it_on() {
        use super::super::plain::fleet::Fleet;

        for on_his_word in [false, true] {
            let mut fleet = Fleet::new();
            let (launch, project) = (fleet.asker("Launch"), fleet.project("Office"));
            let (office, tower) = (fleet.machine("Office mac"), fleet.machine("Tower A"));
            let mut fields = putting("script", office.as_str());
            fields["settings"] = putting("vm", office.as_str())["settings"].clone();
            let id = fleet.made("routine.create", sweeping(&project, "Sweep", &fields));
            if on_his_word {
                fleet.his_turn(&launch, "Mend the routine");
            }
            let kept = |fleet: &Fleet| fleet.store.find::<Routine>(&id).unwrap().unwrap();
            let change = |fields: Value| {
                let mut change = fields;
                change["routine"] = json!(id);
                change
            };

            let (asks, before) = (fleet.store.all::<Ask>().unwrap(), routines_kept(&fleet));
            for (slot, it) in [("threads", &office), ("script", &tower), ("gate", &tower), ("watcher", &tower), ("vm", &tower)] {
                let why = fleet.send(&launch, "routine.update", change(putting(slot, it.as_str()))).expect_err(slot);
                assert_eq!(why, Rejected::NotFound { row: RowRef::new(RowKind::Node, it.as_str()) }, "on his word {on_his_word}: its {slot}");
            }
            assert!(fleet.store.all::<Ask>().unwrap() == asks && routines_kept(&fleet) == before, "on his word {on_his_word}: asked, or changed");

            let mut script = putting("script", office.as_str());
            script["does"]["script"]["program"] = json!("sweep-twice");
            let mut settings = putting("vm", office.as_str());
            settings["settings"]["limits"] = json!({ "per_day": 3 });
            // A gate of its own where its script runs already.
            for fields in [script, settings, json!({ "note": "Every morning" }), putting("gate", office.as_str())] {
                let at = format!("on his word {on_his_word}: {fields}");
                let was = kept(&fleet);
                match fleet.send(&launch, "routine.update", change(fields)).unwrap_or_else(|why| panic!("{at}: {why:?}")) {
                    Output::Raised { ask } => {
                        assert!(!on_his_word, "{at}: asked");
                        assert!(!serde_json::to_string(&ask).unwrap().contains("Office mac"), "{at}: named: {ask:?}");
                        assert_eq!(said_yes_to(&mut fleet, &ask).state, AskState::Answered, "{at}");
                    }
                    other => assert!(on_his_word, "{at}: not asked: {other:?}"),
                }
                let now = kept(&fleet);
                assert!(now.rev > was.rev, "{at}: not changed");
                assert_eq!(now.settings.target.as_ref().and_then(|target| target.node()), Some(&office), "{at}");
                assert!(matches!(&now.does, RoutineDoes::Script { runs_on: RoutineRunsOn::Node { node }, .. } if *node == office), "{at}");
            }
        }
    }

    /// The same of a routine only its watcher, or only its gate, has there:
    /// each of its programs may stay on that machine, or go to it, the change
    /// naming the machine again to no one the thread is not. One on no such
    /// machine takes none there.
    #[test]
    fn a_change_keeps_a_machine_whichever_program_of_the_routine_is_on_it() {
        use super::super::plain::fleet::Fleet;

        for held in ["watcher", "gate", "script", "none"] {
            for on_his_word in [false, true] {
                for slot in ["watcher", "gate", "script"] {
                    let at = format!("its {held} there, on his word {on_his_word}: its {slot}");
                    let mut fleet = Fleet::new();
                    let (launch, project, office) = (fleet.asker("Launch"), fleet.project("Office"), fleet.machine("Office mac"));
                    let fields = if held == "none" { json!({}) } else { putting(held, office.as_str()) };
                    let id = fleet.made("routine.create", sweeping(&project, "Sweep", &fields));
                    if on_his_word {
                        fleet.his_turn(&launch, "Mend the routine");
                    }
                    let was = routines_kept(&fleet);
                    let mut change = putting(slot, office.as_str());
                    change["routine"] = json!(id);
                    // A change of the program itself, so there is one to make.
                    let script = match slot {
                        "watcher" => &mut change["when"]["script"],
                        "gate" => &mut change["gate"]["script"],
                        _ => &mut change["does"]["script"],
                    };
                    script["program"] = json!("sweep-twice");
                    let sent = fleet.send(&launch, "routine.update", change);
                    if held == "none" {
                        assert_eq!(sent.expect_err(&at), Rejected::NotFound { row: RowRef::new(RowKind::Node, office.as_str()) }, "{at}");
                        assert_eq!(routines_kept(&fleet), was, "{at}: changed");
                        continue;
                    }
                    match sent.unwrap_or_else(|why| panic!("{at}: {why:?}")) {
                        Output::Raised { ask } => {
                            assert!(!on_his_word, "{at}: asked");
                            assert!(!serde_json::to_string(&ask).unwrap().contains("Office mac"), "{at}: named: {ask:?}");
                            assert_eq!(said_yes_to(&mut fleet, &ask).state, AskState::Answered, "{at}");
                        }
                        other => assert!(on_his_word, "{at}: not asked: {other:?}"),
                    }
                    assert_ne!(routines_kept(&fleet), was, "{at}: not changed");
                    let now = fleet.store.find::<Routine>(&id).unwrap().unwrap();
                    assert!(runs_a_program_on(&now, &office), "{at}: {now:?}");
                }
            }
        }
    }

    /// What still uses a row a thread is to remove (or a place it is to make
    /// the hub's) on the member's direct word is listed to it only when it
    /// sees all there may be: else it is refused in the same words whoever's
    /// work that is. The member is told of each, and so is the thread once
    /// nothing is sealed from it.
    #[test]
    fn what_uses_a_row_is_listed_to_a_thread_only_when_it_sees_all_of_it() {
        use super::super::plain::fleet::Fleet;

        for sent in ["place.remove", "resource.remove", "place.update", "harness.remove", "connection.remove"] {
            // Refused, to the thread and to the member, with `who`'s work
            // using the row; opened first where `open`.
            let refusals = |who: &str, open: bool| -> (Rejected, Rejected) {
                let at = format!("{sent}, used by {who}, open {open}");
                let mut fleet = Fleet::new();
                let everyone = ["Launch", "Office", "Client A"].map(|name| fleet.project(name)).to_vec();
                let everyone = Reach { projects: ProjectReach::Only { projects: everyone }, ..Reach::nowhere() };
                let (project, scope) = (fleet.project(who), json!({ "kind": "project", "project": fleet.project(who) }));
                let args = match sent {
                    "place.remove" | "place.update" => {
                        // Not Studio: the thread's own turn runs there, which
                        // is refused by a count before any project is listed.
                        let machine = fleet.machine("Narrow");
                        fleet.keep(&machine, &everyone);
                        let place = fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&machine)).unwrap().id;
                        if sent == "place.remove" {
                            let on = json!({ "kind": "needs", "of": { "kind": "place", "place": place } });
                            fleet.member_sends("item.file", json!({ "project": project, "title": format!("{who} figures"), "waits_on": [{ "on": on }] }));
                            json!({ "place": place })
                        } else {
                            fleet.member_sends("project.set_places", json!({ "project": project, "threads": [{ "place": place, "on": true }] }));
                            json!({ "place": place, "kind": "hub" })
                        }
                    }
                    "resource.remove" => {
                        let id = fleet.made("resource.add", json!({ "name": "Label printer", "at_once": 1, "reach": Reach::everywhere() }));
                        let holder = fleet.asker("Office");
                        fleet.member_sends("resource.take", json!({ "resource": id, "by": { "kind": "thread", "thread": holder.thread().unwrap() } }));
                        json!({ "resource": id })
                    }
                    "harness.remove" => {
                        fleet.member_sends("harness.add", json!({ "name": "acp.example", "version": "1" }));
                        fleet.made("role.create", json!({ "scope": scope, "name": format!("{who} builder"), "harness": "acp.example" }));
                        json!({ "harness": "acp.example" })
                    }
                    _ => {
                        let made = json!({ "name": "Ledger", "runs_on": { "on": "kind", "kind": "any" }, "reader": "print(1)", "reach": everyone });
                        let id = fleet.made("connection.make", made);
                        let does = json!({ "kind": "check", "name": "Ledger check" });
                        fleet.made("routine.create", json!({ "scope": scope, "name": format!("{who} sweep"), "reads": { "connection": id, "what": "rows" }, "when": { "kind": "manual" }, "does": does }));
                        json!({ "connection": id })
                    }
                };
                if open {
                    for compartment in fleet.store.all::<Compartment>().unwrap() {
                        fleet.member_sends("compartment.update", json!({ "compartment": compartment.id, "sealed": false }));
                    }
                }
                // A project's thread removes no resource others may hold.
                let launch = match sent {
                    "resource.remove" => Actor::Thread { thread: fleet.made("thread.create", json!({ "title": "Errands" })).parse().unwrap() },
                    _ => fleet.asker("Launch"),
                };
                let member = fleet.member.clone();
                fleet.his_turn(&launch, "Take it out");
                let to_thread = fleet.send(&launch, sent, args.clone()).expect_err(&at);
                (to_thread, fleet.send(&member, sent, args).expect_err(&at))
            };
            let untold = Rejected::Conflict { reason: USES_UNTOLD.into() };
            for who in ["Client A", "Office"] {
                let (to_thread, to_member) = refusals(who, false);
                assert_eq!(to_thread, untold, "{sent}, used by {who}");
                assert!(sent == "resource.remove" || to_member.to_string().contains(who), "{sent}, to the member: {to_member}");
                assert_ne!(to_member, untold, "{sent}, to the member");
            }
            let (to_thread, to_member) = refusals("Client A", true);
            assert!(to_thread == to_member && to_thread != untold, "{sent}, all open: {to_thread:?}, {to_member:?}");
        }
    }

    /// A place kept for sealed work is removed by no thread outside it, in use
    /// or not: refused as one that is not there.
    #[test]
    fn a_place_a_thread_is_not_told_of_is_refused_its_removal_as_one_not_there() {
        use super::super::plain::fleet::Fleet;

        let mut fleet = Fleet::new();
        let (launch, tower) = (fleet.asker("Launch"), fleet.machine("Tower A"));
        let place = fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&tower)).unwrap().id;
        let gone: PlaceId = "plc_01JD0000000000000000000099".parse().unwrap();
        for used in [false, true] {
            if used {
                let on = json!({ "kind": "needs", "of": { "kind": "place", "place": place } });
                fleet.member_sends("item.file", json!({ "project": fleet.project("Client A"), "title": "Figures", "waits_on": [{ "on": on }] }));
            }
            for id in [&place, &gone] {
                let why = fleet.send(&launch, "place.remove", json!({ "place": id })).unwrap_err();
                assert_eq!(why, Rejected::NotFound { row: RowRef::new(RowKind::Place, id.as_str()) }, "in use {used}");
            }
        }
        assert!(fleet.store.find::<Place>(place.as_str()).unwrap().is_some());
    }

    /// A sandbox provider past the thread's reach is refused, as where runs
    /// start, as one that is not there: on the member's direct word, by the
    /// thread for itself, alone or in a list. One it is told of is named, as
    /// each is to the member.
    #[test]
    fn a_target_at_a_provider_past_the_threads_reach_is_refused_as_one_not_there() {
        use super::super::plain::fleet::Fleet;

        const GONE: &str = "sbx_01JD0000000000000000000099";
        let mut fleet = Fleet::new();
        for (plugin, name, project) in [("/opt/theirs", "Client A lab", "Client A"), ("/opt/office", "Office lab", "Office"), ("/opt/ours", "Launch lab", "Launch")] {
            fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": name, "fields": {} }));
            let id = provider_named(&fleet, name);
            let reach = Reach { projects: ProjectReach::Only { projects: vec![fleet.project(project)] }, ..Reach::nowhere() };
            fleet.member_sends("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": id }, "reach": reach, "force": true }));
        }
        let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
        let thread = launch.thread().unwrap().clone();
        let (own, office) = (fleet.project("Launch"), fleet.project("Office"));
        let [client_a, theirs, ours] = ["Client A lab", "Office lab", "Launch lab"].map(|name| provider_named(&fleet, name));
        fleet.his_turn(&launch, "Run it there");
        let settings = |target: &str| {
            [
                ("project.set_target", json!({ "project": own, "target": target })),
                ("project.set_discussion_target", json!({ "project": own, "target": target })),
                ("thread.set_target", json!({ "thread": thread, "target": target })),
            ]
        };
        for walled in [&client_a, &theirs] {
            let [one, listed] = [walled.as_str(), GONE].map(|id| settings(&format!("sandbox:{id}")).into_iter().chain(settings(&format!("sandbox:{id},{ours}"))).collect::<Vec<_>>());
            for ((send, args), (_, none)) in one.into_iter().zip(listed) {
                let why = fleet.send(&launch, send, args.clone()).expect_err(send).to_string();
                let gone = fleet.send(&launch, send, none).expect_err(send).to_string();
                assert_eq!(why.replace(walled.as_str(), GONE), gone, "{send} {args}");
                let whole = fleet.send(&member, send, args.clone()).expect_err(send).to_string();
                assert!(whole.contains(" lab "), "{send} {args}, to the member: {whole}");
            }
        }
        // One the thread is told of, that does not reach the project it is set for.
        let why = fleet.send(&launch, "project.set_target", json!({ "project": office, "target": format!("sandbox:{ours}") })).unwrap_err().to_string();
        assert!(why.contains("Launch lab does not reach this work"), "{why}");
        // Set for another project, by the one that covers that project though
        // not the thread's own work: as one that is not there, and nothing is
        // set. In a list after one that would be refused by itself, whether
        // the other is there is not told either.
        for send in ["project.set_target", "project.set_discussion_target"] {
            for walled in [&theirs, &client_a] {
                for list in [String::new(), format!("{ours},")] {
                    let [why, gone] = [walled.as_str(), GONE].map(|id| fleet.send(&launch, send, json!({ "project": office, "target": format!("sandbox:{list}{id}") })).expect_err(send).to_string());
                    assert_eq!(why.replace(walled.as_str(), GONE), gone, "{send} {list}{walled}");
                    assert!(!why.contains(" lab "), "{send} {list}{walled}: {why}");
                }
            }
        }
        let row = fleet.store.find::<Project>(office.as_str()).unwrap().unwrap();
        assert_eq!((row.target, row.discussion_target), (None, None));
        fleet.member_sends("project.set_target", json!({ "project": office, "target": format!("sandbox:{theirs}") }));
    }

    /// A contact's conversation is told of no sandbox provider, one that
    /// serves its work too: named for a thread, each reads as one not there.
    #[test]
    fn a_contacts_conversation_names_no_provider_though_it_serves_its_work() {
        use super::super::plain::fleet::{dress, Fleet};

        let mut fleet = Fleet::new();
        fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/shared", "name": "SECRET lab", "fields": {} }));
        let shared = provider_named(&fleet, "SECRET lab");
        let guest = fleet.asker("a contact");
        let Fleet { store, askers, machines, blank, .. } = &mut fleet;
        store
            .in_test_ctx(guest.clone(), |ctx| {
                dress(ctx, askers, machines, blank)?;
                let row: Thread = ctx.need(guest.thread().unwrap().as_str())?;
                let said = |id: &str| match super::super::targets::check_for_thread(ctx, &format!("sandbox:{id}").parse().unwrap(), &row) {
                    Err(Stop::No(why)) => why.to_string(),
                    _ => panic!("{id}: not refused"),
                };
                assert_eq!(said(shared.as_str()), said("sbx_01JD0000000000000000000099"));
                Ok(())
            })
            .unwrap();
    }

    /// Why a start is refused at a sandbox provider its work is not told of
    /// (kept for a sealed project since, or gone) is said by neither its name
    /// nor its id, the same of both: to the hub, whose words are kept on the
    /// task, to a thread, and to whoever else asks, where the target is set
    /// for the task itself and where it is inherited.
    #[test]
    fn a_start_refused_at_a_provider_names_it_only_to_work_told_of_it() {
        use super::super::plain::fleet::Fleet;
        use super::super::targets::{inherited_refusal, refusal_for_thread};

        const GONE: &str = "sbx_01JD0000000000000000000099";
        let mut fleet = Fleet::new();
        fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/theirs", "name": "SECRET lab", "fields": {} }));
        let sealed = provider_named(&fleet, "SECRET lab");
        let (launch, office, member) = (fleet.asker("Launch"), fleet.asker("Office"), fleet.member.clone());
        let project = fleet.project("Office");
        let only = |project: ProjectId| Reach { projects: ProjectReach::Only { projects: vec![project] }, ..Reach::nowhere() };
        // Kept for a sealed project, and for one the asking thread is not in.
        for (kept_for, readers) in [("Client A", vec![Actor::Hub, launch.clone(), office.clone(), member.clone()]), ("Office", vec![launch.clone()])] {
            let reach = only(fleet.project(kept_for));
            fleet
                .store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let role = ctx.list::<Role>("1", &[])?.into_iter().find(|role| matches!(&role.scope, Scope::Project { project: of } if *of == project)).expect("a role of its own");
                    let thread: Thread = ctx.need(office.thread().unwrap().as_str())?;
                    let mut said = Vec::new();
                    for id in [sealed.as_str(), GONE] {
                        for list in [false, true] {
                            let target: pill_proto::targets::ExecTarget = if list { format!("sandbox:{id},sbx_01JD0000000000000000000098") } else { format!("sandbox:{id}") }.parse().unwrap();
                            let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
                            ws.sandbox_providers.iter_mut().for_each(|provider| provider.reach = Some(reach.clone()));
                            ws.default_target = Some(target.clone());
                            ctx.put(&mut ws)?;
                            for by in &readers {
                                ctx.actor = by.clone();
                                let at = format!("kept for {kept_for}, {target}, to {by:?}");
                                // Refused where it is weighed for the work at all.
                                if let Some(why) = inherited_refusal(ctx, &project, &role)? {
                                    assert!(!why.contains("SECRET") && !why.contains("sbx_"), "{at}: {why}");
                                    said.push((list, format!("{by:?}"), "inherited", id == GONE, why));
                                }
                                if *by != member {
                                    let why = refusal_for_thread(ctx, &target, &thread)?.unwrap_or_else(|| panic!("{at}: not refused"));
                                    assert!(!why.contains("SECRET"), "{at}: {why}");
                                    said.push((list, format!("{by:?}"), "its own", id == GONE, why.replace(sealed.as_str(), GONE)));
                                }
                            }
                            ctx.actor = Actor::Hub;
                        }
                    }
                    // Sealed and gone read alike.
                    for (list, by, how, gone, why) in &said {
                        if let Some(other) = said.iter().find(|(l, b, h, g, _)| (l, b, h) == (list, by, how) && g != gone) {
                            assert_eq!(why, &other.4, "kept for {kept_for}, {how}, to {by}");
                        }
                    }
                    assert!(said.iter().any(|(_, _, how, gone, _)| *how == "inherited" && *gone), "the premise");
                    Ok(())
                })
                .unwrap();
        }
    }

    /// `ask`'s one part said yes to by `who`: the member, or the owner's
    /// assistant thread (`None`) for the member; `now` in place of what it
    /// asked for where given. What it is refused with, if it is, and the ask
    /// as it is left. Nothing of it is kept.
    fn yes_by(fleet: &mut super::super::plain::fleet::Fleet, ask: &Ask, who: Option<&Actor>, now: Option<Command>) -> (Option<Rejected>, Ask) {
        fleet
            .store
            .in_test_ctx(Actor::Hub, |ctx| {
                let assistant = super::super::assistant::ensure_assistant_thread(ctx, None)?.expect("the owner's assistant");
                let mut row: Ask = ctx.need(ask.id.as_str())?;
                if let (Some(now), PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. }) = (now, &mut row.parts[0].spec) {
                    **command = now;
                    ctx.put(&mut row)?;
                }
                ctx.actor = who.cloned().unwrap_or(Actor::Thread { thread: assistant });
                let yes = serde_json::from_value(json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" }, "through": "web" })).unwrap();
                let why = match super::super::ask::answer(ctx, &yes) {
                    Ok(_) => None,
                    Err(Stop::No(why)) => Some(why),
                    Err(other) => return Err(other),
                };
                assert!(ctx.read_by.is_none(), "put back");
                Ok((why, ctx.need(ask.id.as_str())?))
            })
            .unwrap()
    }

    /// What `command` is refused with, done as the member and read by the
    /// owner's assistant thread (`Ctx::read_by`). Nothing of it is kept.
    fn read_by_the_assistant(fleet: &mut super::super::plain::fleet::Fleet, command: &Command) -> Option<Rejected> {
        let member = fleet.member.clone();
        fleet
            .store
            .in_test_ctx(member, |ctx| {
                ctx.read_by = super::super::assistant::ensure_assistant_thread(ctx, None)?;
                assert!(ctx.read_by.is_some(), "the owner's assistant");
                match super::super::run(ctx, command) {
                    Ok(_) => Ok(None),
                    Err(Stop::No(why)) => Ok(Some(why)),
                    Err(other) => Err(other),
                }
            })
            .unwrap()
    }

    /// The assistant's yes to a wall's change (`ask::moves_wall`): never its
    /// to give, whatever stands in the way, and told nothing of that.
    fn assert_walls_are_the_members(why: Option<Rejected>, at: &str) {
        let reason = "a wall's change is the member's own to answer: the owner answers this himself, in the app";
        assert_eq!(why, Some(Rejected::NotAllowed { reason: reason.into() }), "{at}");
    }

    /// What stands in the way of a setting the owner's assistant thread says
    /// yes to for the member is named to it as to any thread, by what it
    /// sees; the member's own yes is told each. What it may approve is the
    /// member's to approve all the same.
    #[test]
    fn a_yes_the_assistant_gives_is_refused_by_no_name_it_does_not_see() {
        use super::super::plain::fleet::Fleet;

        const UNSEEN: &str = "work this thread is not told of";
        for user in ["Client A", "Office"] {
            let mut fleet = Fleet::new();
            let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
            fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/shared", "name": "Shared lab", "fields": {} }));
            let lab = provider_named(&fleet, "Shared lab");
            fleet.member_sends("project.set_target", json!({ "project": fleet.project(user), "target": format!("sandbox:{lab}") }));
            fleet.member_sends("harness.add", json!({ "name": "acp.example", "version": "1" }));
            fleet.made("role.create", json!({ "scope": { "kind": "project", "project": fleet.project(user) }, "name": format!("{user} builder"), "harness": "acp.example" }));
            let kept = Reach { projects: ProjectReach::Only { projects: vec![fleet.project("Launch")] }, ..Reach::nowhere() };
            for (send, args) in [
                ("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": lab }, "reach": kept, "force": true })),
                ("harness.remove", json!({ "harness": "acp.example" })),
            ] {
                let ask = raised(&mut fleet, &launch, send, args);
                let told = yes_by(&mut fleet, &ask, Some(&member), None).0.expect(send).to_string();
                assert!(told.contains(user) && !told.contains(UNSEEN) && !told.contains(USES_UNTOLD), "{send}, to the member: {told}");
                let (why, left) = yes_by(&mut fleet, &ask, None, None);
                let why = why.expect(send).to_string();
                assert!(!why.contains("Client A"), "{send}, used by {user}: {why}");
                // The member's sealed work apart, a reach names what it sees.
                if send == "reach.set" {
                    assert_eq!((why.contains("Office"), why.contains(UNSEEN)), (user == "Office", user != "Office"), "{send}, used by {user}: {why}");
                } else {
                    assert!(why.contains(USES_UNTOLD), "{send}, used by {user}: {why}");
                }
                assert_eq!(left.state, AskState::Open, "{send}: left to be answered");
                fleet.send(&launch, "ask.withdraw", json!({ "ask": ask.id, "note": "Later" })).unwrap();
            }
        }

        // A provider kept for Office alone, which the assistant is not told
        // of: its yes sets it for Office, as the member's would.
        let mut fleet = Fleet::new();
        let office = fleet.asker("Office");
        fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/office", "name": "Office lab", "fields": {} }));
        let lab = provider_named(&fleet, "Office lab");
        let kept = Reach { projects: ProjectReach::Only { projects: vec![fleet.project("Office")] }, ..Reach::nowhere() };
        fleet.member_sends("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": lab }, "reach": kept, "force": true }));
        let work = fleet.project("Office");
        let ask = raised(&mut fleet, &office, "project.set_target", json!({ "project": work, "target": format!("sandbox:{lab}") }));
        let (why, left) = yes_by(&mut fleet, &ask, None, None);
        assert_eq!((why, left.state), (None, AskState::Answered));
    }

    /// A removal asked of the member, of a place or a resource work he sees
    /// and the asking thread does not still uses: his yes is refused telling
    /// him what that is, the ask left open and nothing said to the thread. The
    /// assistant's yes is told no more than the thread.
    #[test]
    fn a_yes_to_a_removal_tells_the_member_what_holds_it_up() {
        use super::super::plain::fleet::Fleet;

        let mut fleet = Fleet::new();
        let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
        let narrow = fleet.machine("Narrow");
        let everyone = ["Launch", "Client A"].map(|name| fleet.project(name)).to_vec();
        let everyone = Reach { projects: ProjectReach::Only { projects: everyone }, ..Reach::nowhere() };
        fleet.keep(&narrow, &everyone);
        let place = fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&narrow)).unwrap().id;
        let on = json!({ "kind": "needs", "of": { "kind": "place", "place": place } });
        fleet.member_sends("item.file", json!({ "project": fleet.project("Client A"), "title": "SECRET figures", "waits_on": [{ "on": on }] }));
        let resource = fleet.made("resource.add", json!({ "name": "Label printer", "at_once": 1, "reach": everyone }));
        let holder = fleet.asker("Client A");
        fleet.member_sends("resource.take", json!({ "resource": resource, "by": { "kind": "thread", "thread": holder.thread().unwrap() } }));

        let ask = raised(&mut fleet, &launch, "workspace.set_timezone", json!({ "timezone": "Europe/Tallinn" }));
        for (removal, held_up) in [(json!({ "name": "place.remove", "args": { "place": place } }), "SECRET figures"), (json!({ "name": "resource.remove", "args": { "resource": resource } }), "1 still hold it")] {
            let removal: Command = serde_json::from_value(removal).unwrap();
            let (why, left) = yes_by(&mut fleet, &ask, Some(&member), Some(removal.clone()));
            let why = why.unwrap_or_else(|| panic!("{}: made", removal.name())).to_string();
            assert!(why.contains(held_up), "{}, to the member: {why}", removal.name());
            assert_eq!(left.state, AskState::Open, "{}", removal.name());
            let why = yes_by(&mut fleet, &ask, None, Some(removal.clone())).0.unwrap().to_string();
            assert!(why.contains(USES_UNTOLD) && !why.contains(held_up), "{}, to the assistant: {why}", removal.name());
            // Sent by the thread itself, and asked again as it: by no name.
            let own = fleet.store.in_test_ctx(launch.clone(), |ctx| Ok(guard(ctx, &removal).err())).unwrap();
            assert!(matches!(&own, Some(Stop::No(Rejected::Conflict { reason })) if reason == USES_UNTOLD), "{}", removal.name());
        }
    }

    /// A compartment the assistant says yes to removing or sealing for the
    /// member, still in use: its yes is refused by the name of nothing it is
    /// not told of, neither a project, its work nor a resource. The member's
    /// own yes is told each. Sealing one is a wall's change, not its to answer
    /// at all, and is worded by its sight even so.
    #[test]
    fn a_yes_on_a_compartment_names_to_the_assistant_only_what_it_is_told_of() {
        use super::super::plain::fleet::Fleet;

        let mut fleet = Fleet::new();
        let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
        let clients = fleet.store.find::<Project>(fleet.project("Client A").as_str()).unwrap().unwrap().compartment.expect("its compartment");
        fleet.member_sends("project.rename", json!({ "project": fleet.project("Client A"), "name": "SECRET merger" }));
        // Named by a provider the assistant is not told of, a machine's VM
        // likewise, and a connection it is.
        let team = fleet.made("compartment.create", json!({ "name": "Team", "sealed": false }));
        let named = json!({ "projects": { "kind": "compartments", "compartments": [team] }, "threads": { "kind": "none" } });
        fleet.member_sends("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/kept", "name": "SECRET lab", "fields": {} }));
        let lab = provider_named(&fleet, "SECRET lab");
        fleet.member_sends("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": lab }, "reach": named, "force": true }));
        let attic = fleet.machine("Attic");
        fleet.member_sends("node.rename", json!({ "node": attic, "name": "SECRET attic" }));
        fleet.member_sends("reach.set", json!({ "target": { "kind": "node_vm", "node": attic }, "reach": named, "force": true }));
        fleet.made("connection.make", json!({ "name": "Ledger", "runs_on": { "on": "kind", "kind": "any" }, "reader": "print(1)", "reach": named }));
        // Sealed with work in it that waits on a place kept for open work.
        let studio = fleet.machine("Studio");
        let place = fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).unwrap().id;
        let wing = fleet.made("compartment.create", json!({ "name": "Wing", "sealed": false }));
        fleet.member_sends("project.set_compartment", json!({ "project": fleet.project("Office"), "compartment": wing }));
        let on = json!({ "kind": "needs", "of": { "kind": "place", "place": place } });
        fleet.member_sends("item.file", json!({ "project": fleet.project("Office"), "title": "SECRET figures", "waits_on": [{ "on": on }] }));

        let ask = raised(&mut fleet, &launch, "workspace.set_timezone", json!({ "timezone": "Europe/Tallinn" }));
        for (name, args, secrets, told) in [
            ("compartment.remove", json!({ "compartment": clients }), &["SECRET merger"][..], "Client A holds projects this thread is not told of: move them out first"),
            ("compartment.remove", json!({ "compartment": team }), &["SECRET lab", "SECRET attic's Isolated VM", "Ledger"][..], "the reach of Ledger, other resources this thread is not told of names Team: change it first"),
            ("compartment.update", json!({ "compartment": wing, "sealed": true }), &["the project Office's", "SECRET figures", "Studio"][..], "Sealing Wing would leave out work this thread is not told of: move or clear them first"),
        ] {
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let (why, left) = yes_by(&mut fleet, &ask, Some(&member), Some(command.clone()));
            let why = why.unwrap_or_else(|| panic!("{name}: made")).to_string();
            assert!(secrets.iter().all(|secret| why.contains(secret)), "{name}, to the member: {why}");
            assert_eq!(left.state, AskState::Open, "{name}");
            let (why, left) = yes_by(&mut fleet, &ask, None, Some(command.clone()));
            let why = if name == "compartment.update" {
                assert_walls_are_the_members(why, name);
                read_by_the_assistant(&mut fleet, &command)
            } else {
                why
            };
            assert_eq!(why, Some(Rejected::Conflict { reason: told.into() }), "{name}, to the assistant");
            assert_eq!(left.state, AskState::Open, "{name}");
        }
    }

    /// Sealing the wall around the owner's assistant thread (`#8067` P2-1)
    /// is refused naming the project it sits in to the member, and to a
    /// thread the refusal answers only as its project, once sealed out of
    /// that thread's sight: an archived project's too, which is not settled.
    #[test]
    fn a_seal_the_owners_assistant_thread_holds_back_names_its_project_only_to_who_sees_it() {
        use super::super::plain::fleet::Fleet;

        for archived in [false, true] {
            let mut fleet = Fleet::new();
            let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
            let wing = fleet.made("compartment.create", json!({ "name": "Wing", "sealed": false }));
            let office = fleet.project("Office");
            fleet.member_sends("project.set_compartment", json!({ "project": office, "compartment": wing }));
            let seal: Command = serde_json::from_value(json!({ "name": "compartment.update", "args": { "compartment": wing, "sealed": true } })).unwrap();
            let mut told = |reader: Option<ThreadId>| {
                fleet
                    .store
                    .in_test_ctx(member.clone(), |ctx| {
                        let assistant = super::super::assistant::ensure_assistant_thread(ctx, None)?.expect("the owner's assistant");
                        let mut row: Thread = ctx.need(assistant.as_str())?;
                        row.project = Some(office.clone());
                        ctx.put(&mut row)?;
                        if archived {
                            let mut project: Project = ctx.need(office.as_str())?;
                            project.state = ProjectState::Archived;
                            ctx.put(&mut project)?;
                        }
                        ctx.in_turn = reader;
                        match super::super::run(ctx, &seal) {
                            Ok(_) => Ok(None),
                            Err(Stop::No(why)) => Ok(Some(why)),
                            Err(other) => Err(other),
                        }
                    })
                    .unwrap()
            };
            let refused = |of: &str| Some(Rejected::Conflict { reason: format!("Sealing Wing would leave the owner's assistant thread in a sealed compartment: move it out of {of} first") });
            assert_eq!(told(None), refused("Office"), "to the member, archived {archived}");
            assert_eq!(told(launch.thread().cloned()), refused("its project"), "to a thread outside it, archived {archived}");
        }
    }

    /// A connection read through by a sealed project's routine and an open
    /// one's, which the assistant says yes to making no reader any more: it
    /// is told of the open one by name and of the other as one more. The
    /// member's own yes is told both.
    #[test]
    fn a_yes_on_a_connection_counts_to_the_assistant_the_routines_it_does_not_see() {
        use super::super::plain::fleet::Fleet;

        let mut fleet = Fleet::new();
        let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
        let reach = Reach { projects: ProjectReach::Only { projects: ["Launch", "Client A"].map(|name| fleet.project(name)).to_vec() }, ..Reach::nowhere() };
        let ledger = fleet.made("connection.make", json!({ "name": "Ledger", "runs_on": { "on": "kind", "kind": "any" }, "reader": "print(1)", "reach": reach }));
        let ask = raised(&mut fleet, &launch, "workspace.set_timezone", json!({ "timezone": "Europe/Tallinn" }));
        let update: Command = serde_json::from_value(json!({ "name": "connection.update", "args": { "connection": ledger, "backend": { "type": "cli", "program": "ledger" } } })).unwrap();
        for (project, routine, told) in [("Client A", "SECRET merger sweep", "1 routine"), ("Launch", "Daily figures", "routine Daily figures, 1 other routine")] {
            fleet.made(
                "routine.create",
                json!({
                    "scope": { "kind": "project", "project": fleet.project(project) }, "name": routine, "reads": { "connection": ledger, "what": "rows" },
                    "when": { "kind": "manual" }, "does": { "kind": "check", "name": "Ledger check" },
                }),
            );
            let why = yes_by(&mut fleet, &ask, Some(&member), Some(update.clone())).0.expect("read through").to_string();
            assert!(why.contains("routine SECRET merger sweep") && why.contains(routine), "to the member: {why}");
            let (why, left) = yes_by(&mut fleet, &ask, None, Some(update.clone()));
            let reason = format!("Ledger is read through by {told}: move or remove them before it stops being a reader");
            assert_eq!(why, Some(Rejected::Conflict { reason }), "to the assistant");
            assert_eq!(left.state, AskState::Open);
        }
    }

    /// With no sealed compartment at all, what a removal would count or name
    /// is still kept from a thread that does not see all of it: a
    /// conversation of the owner's assistant's is held from work, and a
    /// contact's conversation is told of nothing.
    #[test]
    fn a_thread_held_a_conversation_is_not_told_what_uses_a_row() {
        use super::super::plain::fleet::{dress, Fleet};

        let mut fleet = Fleet::new();
        for compartment in fleet.store.all::<Compartment>().unwrap() {
            fleet.member_sends("compartment.update", json!({ "compartment": compartment.id, "sealed": false }));
        }
        let (launch, guest, studio) = (fleet.asker("Launch"), fleet.asker("a contact"), fleet.machine("Studio"));
        let place = fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).unwrap().id;
        let Fleet { store, askers, machines, blank, .. } = &mut fleet;
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                let sees = |ctx: &Ctx, by: &Actor| -> R<bool> { sees_every_use(ctx, &ctx.need(by.thread().unwrap().as_str())?) };
                assert!(sees(ctx, &launch)? && sees(ctx, &guest)?, "the premise: nothing is kept from either");
                let assistant = super::super::assistant::ensure_assistant_thread(ctx, None)?.expect("the owner's assistant");
                assert!(!sees(ctx, &launch)?, "the owner's conversation is held from work");
                // Its turn at Studio is not even counted to a thread of work.
                let mut row: Thread = ctx.need(assistant.as_str())?;
                (row.place, row.state) = (Some(place.clone()), ThreadState::Running);
                ctx.put(&mut row)?;
                ctx.actor = launch.clone();
                let removal: Command = serde_json::from_value(json!({ "name": "place.remove", "args": { "place": place } })).unwrap();
                assert!(matches!(guard(ctx, &removal), Err(Stop::No(Rejected::Conflict { reason })) if reason == USES_UNTOLD));
                // Put away, it is counted by nothing.
                row.state = ThreadState::Archived;
                ctx.put(&mut row)?;
                assert!(sees(ctx, &launch)?);
                dress(ctx, askers, machines, blank)?;
                assert!(!sees(ctx, &guest)?, "a contact's conversation");
                assert!(!sees(ctx, &launch)?, "which is held from work too");
                Ok(())
            })
            .unwrap();
    }

    /// A role a sealed project hands a gate, or whose threads or held tasks
    /// are a sealed project's, is refused its removal, or a change that drops
    /// the gate, to a thread outside by none of that: not the gate's name,
    /// nor how many. The same whichever way the thread's command comes, and
    /// for the assistant's yes. The member is told each.
    #[test]
    fn a_role_in_use_behind_a_wall_is_refused_a_thread_without_saying_how() {
        use super::super::plain::fleet::Fleet;
        use super::super::setup::{role_remove_checked, role_update_checked};

        let mut fleet = Fleet::new();
        let (launch, member) = (fleet.asker("Launch"), fleet.member.clone());
        let asker = launch.thread().unwrap().clone();
        for (used, by_office) in [("a gate", false), ("its threads", false), ("its tasks", false), ("a gate", true), ("its threads", true), ("its tasks", true)] {
            let who = if by_office { "Office" } else { "Client A" };
            let filed = fleet.member_sends("item.file", json!({ "project": fleet.project(who), "title": "Figures" }));
            let Output::Filed { item, .. } = filed else { panic!("{filed:?}") };
            let (project, thread) = (fleet.project(who), fleet.asker(who).thread().unwrap().clone());
            fleet
                .store
                .in_test_ctx(Actor::Hub, |ctx| {
                    // One of the workspace's, as older records have.
                    let mut role = ctx.list::<Role>("1", &[])?.into_iter().find(|role| role.project_role == Some(ProjectRole::Workhorse)).expect("a role");
                    role.id = ctx.id();
                    (role.scope, role.project_role, role.name, role.may_decide) = (Scope::Workspace, None, "Builder".into(), vec!["SECRET spending".into()]);
                    ctx.put(&mut role)?;
                    match used {
                        "a gate" => {
                            let mut row: Project = ctx.need(project.as_str())?;
                            row.settings.gates.push(Gate { name: "SECRET spending".into(), decides: Decides::Role { role: role.id.clone() } });
                            ctx.put(&mut row)?;
                        }
                        "its threads" => {
                            let mut row: Thread = ctx.need(thread.as_str())?;
                            row.role = Some(role.id.clone());
                            ctx.put(&mut row)?;
                        }
                        _ => {
                            let mut row: Item = ctx.need(item.as_str())?;
                            row.holder = Holder::Agent { role: Some(role.id.clone()) };
                            ctx.put_item(&mut row)?;
                        }
                    }
                    let change: RoleUpdate = serde_json::from_value(json!({ "role": role.id, "may_decide": [] })).unwrap();
                    let whole = match used {
                        "a gate" => format!("{who} hands `SECRET spending` to this role"),
                        "its threads" => "1 threads are in this role".to_owned(),
                        _ => "1 items are held for this role".to_owned(),
                    };
                    for reads in ["the thread", "on a turn he started", "the assistant's yes", "the member"] {
                        ctx.actor = if reads == "the thread" { launch.clone() } else { member.clone() };
                        ctx.in_turn = (reads == "on a turn he started").then(|| asker.clone());
                        ctx.read_by = (reads == "the assistant's yes").then(|| asker.clone());
                        let at = format!("{used} of {who}'s, to {reads}");
                        let told = by_office || reads == "the member";
                        let Err(Stop::No(Rejected::Conflict { reason })) = role_remove_checked(ctx, &OnRole { role: role.id.clone() }) else { panic!("{at}: may go") };
                        assert_eq!(reason.contains(&whole), told, "{at}: {reason}");
                        assert_eq!(reason == USES_UNTOLD, !told, "{at}: {reason}");
                        if used == "a gate" {
                            let Err(Stop::No(Rejected::Conflict { reason })) = role_update_checked(ctx, &change) else { panic!("{at}: changed") };
                            assert_eq!(reason.contains(&whole), told, "{at}: {reason}");
                            assert_eq!(reason.contains("SECRET"), told, "{at}: {reason}");
                        }
                    }
                    Ok(())
                })
                .unwrap();
        }
    }

    fn provider_named(fleet: &super::super::plain::fleet::Fleet, name: &str) -> SandboxProviderId {
        fleet.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == name).expect("a provider").id
    }

    /// The member's yes puts a routine on a machine only while the thread
    /// that asked is told of it: kept since for the routine's own project
    /// alone, it still serves the routine, yet nothing is made.
    #[test]
    fn a_yes_puts_a_routine_on_a_machine_only_while_the_thread_that_asked_is_told_of_it() {
        use super::super::plain::fleet::Fleet;

        for slot in ["script", "threads"] {
            for kept_since in [false, true] {
                let mut fleet = Fleet::new();
                let (launch, studio, office) = (fleet.asker("Launch"), fleet.machine("Studio"), fleet.project("Office"));
                let ask = raised(&mut fleet, &launch, "routine.create", sweeping(&office, "Sweep", &putting(slot, studio.as_str())));
                if kept_since {
                    fleet.keep(&studio, &Reach { projects: ProjectReach::Only { projects: vec![office.clone()] }, ..Reach::nowhere() });
                }
                let ask = said_yes_to(&mut fleet, &ask);
                assert_eq!(ask.state, if kept_since { AskState::Withdrawn } else { AskState::Answered }, "its {slot}, kept since {kept_since}");
                assert_eq!(fleet.store.all::<Routine>().unwrap().len(), usize::from(!kept_since), "its {slot}, kept since {kept_since}");
            }
        }
    }

    /// Takes `machine` from the work it served: renamed, with its place, as
    /// what no thread outside may be told, then kept for a sealed project or
    /// revoked.
    fn taken_away(fleet: &mut super::super::plain::fleet::Fleet, machine: &NodeId, since: &str) {
        let place = fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(machine)).unwrap().id;
        fleet.member_sends("node.rename", json!({ "node": machine, "name": "SECRET vault" }));
        fleet.member_sends("place.update", json!({ "place": place, "name": "SECRET vault" }));
        match since {
            "sealed" => {
                let sealed = Reach { projects: ProjectReach::Only { projects: vec![fleet.project("Client A")] }, ..Reach::nowhere() };
                fleet.keep(machine, &sealed);
            }
            "revoked" => {
                fleet.member_sends("node.revoke", json!({ "node": machine }));
            }
            other => panic!("{other}"),
        }
    }

    /// A routine whose program may no longer run where it is pinned (the
    /// machine or its place kept since for sealed work, or revoked) is not
    /// turned on, nor put in test, by a thread: refused before the member is
    /// asked, as on his direct word or his own turn, in words that name
    /// nothing of where it is. He is told what it is.
    #[test]
    fn a_routine_pinned_to_a_machine_taken_away_is_turned_on_for_no_thread_and_names_it_to_none() {
        use super::super::plain::fleet::Fleet;

        for (slot, since) in [("script", "sealed"), ("gate", "sealed"), ("watcher", "sealed"), ("place", "sealed"), ("script", "revoked"), ("gate", "revoked"), ("watcher", "revoked")] {
            // Its own project's (his own turn applies it), and another's (his
            // direct word does).
            for scope in ["Launch", "Office"] {
                for on_his_word in [false, true] {
                    let at = format!("{scope}, on his word {on_his_word}: its {slot} on one {since}");
                    let mut fleet = Fleet::new();
                    let (launch, project, studio) = (fleet.asker("Launch"), fleet.project(scope), fleet.machine("Studio"));
                    let place = fleet.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&studio)).unwrap().id;
                    let mut fields = putting(if slot == "place" { "script" } else { slot }, studio.as_str());
                    if slot == "place" {
                        fields["does"]["runs_on"] = json!({ "kind": "place", "place": place });
                    }
                    let id = fleet.made("routine.create", sweeping(&project, "Sweep", &fields));
                    fleet.member_sends("routine.turn_off", json!({ "routine": id }));
                    taken_away(&mut fleet, &studio, since);
                    if on_his_word {
                        fleet.his_turn(&launch, "Turn the sweep on");
                    }
                    let asks = fleet.store.all::<Ask>().unwrap();
                    let what = if slot == "place" { "script" } else { slot };
                    let reason = format!("its {what} no longer runs where it may: what it is pinned to is not there, or does not serve this routine's work");
                    for send in ["routine.turn_on", "routine.test"] {
                        let why = fleet.send(&launch, send, json!({ "routine": id })).expect_err(&at);
                        assert_eq!(why, Rejected::Conflict { reason: reason.clone() }, "{at}: {send}");
                    }
                    assert!(fleet.store.all::<Ask>().unwrap() == asks, "{at}: asked");
                    assert_eq!(fleet.store.find::<Routine>(&id).unwrap().unwrap().state, RoutineState::Off, "{at}");
                    // The member is told which it is.
                    let member = fleet.member.clone();
                    let why = fleet.send(&member, "routine.turn_on", json!({ "routine": id })).expect_err(&at).to_string();
                    assert!(why.contains(&format!("its {what} no longer runs where it may: SECRET vault")), "{at}: {why}");
                }
            }
        }
    }

    /// Asked to turn a routine on while its machine served it: his yes does,
    /// but not once the machine is taken away, and the ask is then withdrawn,
    /// never left open on a yes that cannot be done, naming nothing of it to
    /// the thread.
    #[test]
    fn a_yes_turns_a_routine_on_only_while_it_may_run_where_it_is_pinned() {
        use super::super::plain::fleet::Fleet;

        for since in [None, Some("sealed"), Some("revoked")] {
            let mut fleet = Fleet::new();
            let (launch, project, studio) = (fleet.asker("Launch"), fleet.project("Launch"), fleet.machine("Studio"));
            let id = fleet.made("routine.create", sweeping(&project, "Sweep", &putting("script", studio.as_str())));
            fleet.member_sends("routine.turn_off", json!({ "routine": id }));
            let ask = raised(&mut fleet, &launch, "routine.turn_on", json!({ "routine": id }));
            if let Some(since) = since {
                taken_away(&mut fleet, &studio, since);
            }
            let ask = said_yes_to(&mut fleet, &ask);
            let on = since.is_none();
            assert_eq!(ask.state, if on { AskState::Answered } else { AskState::Withdrawn }, "{since:?}");
            assert_eq!(fleet.store.find::<Routine>(&id).unwrap().unwrap().state, if on { RoutineState::On } else { RoutineState::Off }, "{since:?}");
            let told: Vec<String> = fleet.store.find::<Thread>(launch.thread().unwrap().as_str()).unwrap().unwrap().queued.into_iter().map(|m| m.text).collect();
            let said = format!("{:?} {told:?}", ask.withdrawn);
            assert!((on || !told.is_empty()) && !said.contains("SECRET") && !said.contains(studio.as_str()), "{since:?}: {said}");
        }
    }

    /// The settings a thread may send that name a machine and weigh it by
    /// themselves, each before it is asked and again on the member's yes, or
    /// that name none of the thread's choosing; each with where.
    const MACHINES_WEIGHED_APART: &[(&str, &str)] = &[
        ("job.start", "`job::checked`"),
        ("thread.allow_paths", "`folder_access::seen`"),
        ("node.set_folder_access", "`folder_access::seen`"),
        ("project.set_folder_access", "`folder_access::seen`"),
        ("node.remote_commands_configure", "`remote::configure_seen`"),
        ("routine.create", "`Viewer::routine_refs_seen`"),
        ("routine.update", "`Viewer::routine_refs_seen`"),
        ("node.pair", "a new row's id, refused (`names_chosen_id`)"),
    ];

    /// One of each setting [`machines_named`] weighs, naming the machine `it`.
    fn each_naming(it: &str, project: &ProjectId) -> Vec<Command> {
        use super::super::plain::fleet::command;
        let id = |prefix: &str| format!("{prefix}01JD0000000000000000000001");
        let target = format!("node:{it}");
        let on = json!({ "on": "node", "node": it });
        let probe = json!({ "type": "cli", "program": "probe", "health_cmd": ["probe", "--version"] });
        let cli = json!({ "kind": "cli", "node": it });
        let access = AccessPolicy::host_only(&it.parse().unwrap());
        let node = ["pause", "resume", "turn_off", "revoke", "cua_restart", "cua_release_lease", "cua_refresh", "storage_refresh", "spotlight_refresh", "gc_run"]
            .map(|does| command(&format!("node.{does}"), json!({ "node": it })));
        let rest = [
            ("node.rename", json!({ "node": it, "name": "Mine" })),
            ("node.set_skills", json!({ "node": it, "skills": [] })),
            ("node.set_mcp_servers", json!({ "node": it, "servers": [] })),
            ("node.vm_configure", json!({ "node": it, "enabled": false })),
            ("node.vm_stop", json!({ "node": it, "vm": "vm-1" })),
            ("node.cua_configure", json!({ "node": it, "enabled": false })),
            ("node.cua_permission_open", json!({ "node": it, "permission": "accessibility" })),
            ("node.cua_permission_request", json!({ "node": it, "permission": "accessibility" })),
            ("node.retention_configure", json!({ "node": it, "enabled": false })),
            ("node.spotlight_configure", json!({ "node": it, "enabled": true })),
            ("thread.cua_stop", json!({ "thread": id(ThreadId::PREFIX), "node": it })),
            ("device.set_node", json!({ "device": id(DeviceId::PREFIX), "node": it })),
            ("harness.sign_in", json!({ "harness": "muse", "node": it, "action": "logout" })),
            ("harness.update", json!({ "harness": "codex", "node": it, "action": "apply" })),
            ("source.add", json!({ "node": it, "path": "/srv/past", "name": "Past", "format": { "kind": "open" } })),
            ("source.remove", json!({ "node": it, "path": "/srv/past" })),
            ("source.rescan", json!({ "node": it, "path": "/srv/past" })),
            ("workspace.set_target", json!({ "target": target })),
            ("project.set_target", json!({ "project": project, "target": target })),
            ("project.set_discussion_target", json!({ "project": project, "target": target })),
            ("project.set_sent", json!({ "project": project, "sent": { "folders": [{ "path": "/srv/books", "node": it }] } })),
            ("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Builder", "target": target })),
            ("role.update", json!({ "role": id(RoleId::PREFIX), "target": target })),
            ("reach.set", json!({ "target": { "kind": "node_vm", "node": it }, "reach": { "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } } })),
            ("connection.make", json!({ "name": "Probe", "runs_on": on, "backend": probe })),
            ("connection.update", json!({ "connection": id(ConnectionId::PREFIX), "runs_on": on })),
            ("git_account.add", json!({ "forge": "github", "login": "ada", "sign_in": cli })),
            ("git_account.update", json!({ "git_account": id(GitAccountId::PREFIX), "sign_in": cli })),
            ("integration.connect", json!({ "integration_id": "github", "tier": "open_source_cli", "default_node": it })),
            ("integration.update", json!({ "connection": id(IntegrationConnectionId::PREFIX), "default_node": it })),
            ("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "account_label": "ada", "node": it, "capability_tier": "standard" })),
            ("integration.profile_update", json!({ "profile": id(IntegrationProfileId::PREFIX), "git": { "forge": "github", "sign_in": cli } })),
            ("integration.install", json!({ "integration_id": "github", "node_id": it })),
            ("integration.profile_secret_set", json!({ "integration_id": "github", "profile_id": "work", "field": "GITHUB_TOKEN", "secret_ref": "GH_KEPT", "node_id": it })),
            ("integration.profile_secret_clear", json!({ "integration_id": "github", "profile_id": "work", "node_id": it })),
            ("integration.plugin_add", json!({ "file": "/srv/plugin.json", "node": it })),
            ("integration.plugin_approve", json!({ "plugin": "com.example.probe", "node": it })),
            ("sidebar_page.allow_paths", json!({ "page": id(SidebarPageId::PREFIX), "node": it, "paths": ["/srv/reports"] })),
            ("account.add", json!({ "name": "Gemini", "provider": "gemini", "kind": "sign_in", "format": "acp", "address": "https://models.example", "serves": { "kind": "own_turns", "node": it, "harness": "codex" } })),
            ("account.sign_in", json!({ "account": "Gemini", "shape": "local_return", "helper": { "kind": "node", "node": it } })),
            ("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "runtime": access.runtime })),
            ("skill.create", json!({ "slug": "figures", "name": "Figures", "access": access })),
            ("skill.update", json!({ "id": id(SkillId::PREFIX), "access": access })),
            ("skill.set_access", json!({ "id": id(SkillId::PREFIX), "access": access })),
        ]
        .map(|(name, args)| command(name, args));
        node.into_iter().chain(rest).collect()
    }

    /// The drift guard of [`machines_named`]: every setting a thread may send
    /// whose arguments can name a machine (by its id, or in a target) is one
    /// it weighs, or one said to weigh it apart. Read from the commands' own
    /// schemas, so a new one, or an old one given a machine, fails here; the
    /// two whose schemas say a machine only in words, and the one whose
    /// machine the hub alone fills in, are named.
    #[test]
    fn every_setting_that_can_name_a_machine_weighs_it() {
        let can: std::collections::BTreeSet<&str> = pill_proto::command::registry()
            .into_iter()
            .filter(|spec| pill_proto::thread_may_send(spec.name))
            .filter(|spec| {
                let schema = spec.args.to_string();
                schema.contains(&format!("\"^{}", NodeId::PREFIX)) || schema.contains("\"target\":") || ["job.start", "project.set_sent", "integration.plugin_approve"].contains(&spec.name)
            })
            .map(|spec| spec.name)
            .collect();
        let project = ProjectId::parse("prj_01JD0000000000000000000001").unwrap();
        let named = each_naming(super::super::plain::fleet::MISSING, &project);
        let weighed: std::collections::BTreeSet<&str> = named.iter().map(Command::name).chain(MACHINES_WEIGHED_APART.iter().map(|(name, _)| *name)).collect();
        assert_eq!(weighed.len(), named.len() + MACHINES_WEIGHED_APART.len(), "each once");
        let (unweighed, gone): (Vec<_>, Vec<_>) = (can.difference(&weighed).collect(), weighed.difference(&can).collect());
        assert!(unweighed.is_empty() && gone.is_empty(), "not weighed: {unweighed:?}; naming no machine: {gone:?}");
    }

    /// No thread changes a machine it is not told of, nor puts anything on
    /// one, whatever it sends: each is refused as a machine that is not there
    /// is, on the member's own direct word as on any turn, with nothing done
    /// and nothing asked. So it is wherever a setting is weighed: before it is
    /// applied or asked, before the hub acts on it, in a bundle, and on a yes.
    #[test]
    fn a_setting_naming_a_machine_the_thread_is_not_told_of_is_neither_made_nor_asked() {
        use super::super::plain::fleet::{Fleet, MISSING};

        for (who, hidden) in [("Launch", ["Tower A", "Office mac", "Attic", "Wide", "Retired"]), ("Client A", ["Studio", "Tower B", "Office mac", "Attic", "Retired"])] {
            for on_his_word in [false, true] {
                let mut fleet = Fleet::new();
                fleet.member_sends("node.revoke", json!({ "node": fleet.machine("Retired") }));
                let (asker, project) = (fleet.asker(who), fleet.project(who));
                let thread = asker.thread().unwrap().clone();
                if on_his_word {
                    fleet.his_turn(&asker, "Sort the machines out");
                }
                let word = fleet.store.read_as(asker.clone(), 1_000, |ctx| super::super::direct::effective_direct_auth(ctx, &ctx.need(thread.as_str())?)).unwrap();
                assert_eq!(word.is_some(), on_his_word, "{who}: the premise");

                let rows = |fleet: &Fleet| {
                    let store = &fleet.store;
                    (store.all::<Node>().unwrap(), store.all::<Workspace>().unwrap(), store.all::<Project>().unwrap(), store.all::<Role>().unwrap(), store.all::<Connection>().unwrap(), store.all::<Ask>().unwrap())
                };
                let was = rows(&fleet);
                let ids: Vec<String> = hidden.iter().map(|name| fleet.machine(name).to_string()).chain([MISSING.to_owned()]).collect();
                for id in ids {
                    let vm_told = fleet.machines.iter().any(|m| m.id.as_str() == id && m.told(true, who));
                    for sent in each_naming(&id, &project) {
                        let name = sent.name();
                        // The VM on "Wide" is open work's, though its machine
                        // is not: weighed below, with what is done of it.
                        if name == "reach.set" && vm_told {
                            continue;
                        }
                        let not_there = match name {
                            "source.remove" | "source.rescan" => Rejected::NotFound { row: RowRef::new(RowKind::SessionSource, format!("{id}:/srv/past")) },
                            "project.set_sent" => Rejected::Invalid { reason: "`/srv/books` is bound to a machine that is not one of the workspace's: pick another, or any machine".into() },
                            _ => Rejected::NotFound { row: RowRef::new(RowKind::Node, id.as_str()) },
                        };
                        let args = serde_json::to_value(&sent).unwrap()["args"].clone();
                        assert_eq!(fleet.send(&asker, name, args).expect_err(name), not_there, "{who}, on his word {on_his_word}: {name}");
                        fleet
                            .store
                            .in_test_ctx(asker.clone(), |ctx| {
                                let row: Thread = ctx.need(thread.as_str())?;
                                let mine = crate::reduce::reach::reaching(ctx, &row)?;
                                assert!(would_apply_directly(ctx, &row, &sent)?.is_none(), "{name}: the hub acts on it");
                                let refused = |out: Option<Stop>, at: &str| match out {
                                    Some(Stop::No(why)) => assert_eq!(why, not_there, "{who}: {name}, {at}"),
                                    _ => panic!("{who}: {name}, {at}: not refused"),
                                };
                                refused(by_thread(ctx, &sent).err(), "applied or asked");
                                refused(bundle_checked(ctx, &row, &mine, &sent).err(), "in a bundle");
                                refused(asked_rows_seen(ctx, &row, &sent).err(), "on the yes");
                                Ok(())
                            })
                            .unwrap();
                    }
                }
                assert!(rows(&fleet) == was, "{who}, on his word {on_his_word}: something changed, or was asked");

                // One it is told of is changed on his word, and asked
                // without it.
                let told = fleet.machine(if who == "Launch" { "Studio" } else { "Tower A" });
                let out = fleet.send(&asker, "node.cua_configure", json!({ "node": told, "enabled": false })).unwrap();
                let made = on_his_word && who == "Launch";
                assert_eq!(matches!(out, Output::Raised { .. }), !made, "{who}, on his word {on_his_word}: {out:?}");
                assert_eq!(fleet.store.find::<Node>(told.as_str()).unwrap().unwrap().cua.enabled, !made);
            }
        }
    }

    /// The member's yes is weighed as the thread that asked is told of the
    /// machine then: one sealed off from it since, or kept for another
    /// project, has nothing done to it nor put on it, the ask is withdrawn,
    /// and what the thread is told never names it.
    #[test]
    fn a_yes_makes_nothing_on_a_machine_kept_from_the_thread_since_it_asked() {
        use super::super::plain::fleet::Fleet;

        for kept_for in [None, Some("Client B"), Some("Office")] {
            let mut fleet = Fleet::new();
            let (launch, project, studio) = (fleet.asker("Launch"), fleet.project("Launch"), fleet.machine("Studio"));
            fleet.send(&Actor::Hub, "hub.node_reported", json!({ "node": studio, "os": "macOS 15.2" })).unwrap();
            let target = format!("node:{studio}");
            let asks: Vec<(&str, Ask)> = [
                ("node.cua_configure", json!({ "node": studio, "enabled": false })),
                ("node.vm_configure", json!({ "node": studio, "enabled": false })),
                ("node.retention_configure", json!({ "node": studio, "enabled": false })),
                ("node.spotlight_configure", json!({ "node": studio, "enabled": true })),
                ("node.spotlight_refresh", json!({ "node": studio })),
                ("node.rename", json!({ "node": studio, "name": "Mine" })),
                ("project.set_sent", json!({ "project": project, "sent": { "folders": [{ "path": "/srv/books", "node": studio }] } })),
                ("connection.make", json!({ "name": "Probe", "runs_on": { "on": "node", "node": studio }, "backend": { "type": "cli", "program": "probe", "health_cmd": ["probe", "--version"] } })),
                ("project.set_target", json!({ "project": project, "target": target })),
                ("workspace.set_target", json!({ "target": target })),
                ("reach.set", json!({ "target": { "kind": "node_vm", "node": studio }, "reach": Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() } })),
            ]
            .into_iter()
            .map(|(name, args)| (name, raised(&mut fleet, &launch, name, args)))
            .collect();
            if let Some(other) = kept_for {
                let reach = Reach { projects: ProjectReach::Only { projects: vec![fleet.project(other)] }, ..Reach::nowhere() };
                fleet.keep(&studio, &reach);
            }
            let made = |fleet: &Fleet| {
                let store = &fleet.store;
                let node = store.find::<Node>(studio.as_str()).unwrap().unwrap();
                let settings = (node.name, node.cua, node.vm, node.retention, node.spotlight, node.vm_reach);
                let project = store.find::<Project>(project.as_str()).unwrap().unwrap();
                (settings, project.settings.sent.folders, project.target, store.all::<Connection>().unwrap(), store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().default_target)
            };
            let was = made(&fleet);
            for (name, ask) in &asks {
                let ask = said_yes_to(&mut fleet, ask);
                if kept_for.is_none() {
                    assert_ne!(ask.state, AskState::Withdrawn, "{name}: still told of it: {ask:?}");
                    continue;
                }
                assert_eq!(ask.state, AskState::Withdrawn, "{name}, kept for {kept_for:?}");
                let note = ask.withdrawn.as_ref().map(|w| w.note.clone()).unwrap_or_default();
                assert!(note.contains("can no longer be done as it was asked") && !note.contains("Studio"), "{name}: {note}");
            }
            let now = made(&fleet);
            if kept_for.is_none() {
                assert!(!now.0.1.enabled && !now.0.2.enabled && now.0.3.enabled == Some(false) && now.0.4.enabled && now.0.5.is_some(), "{:?}", now.0);
                assert!(now.1.len() == 1 && now.2.is_some() && now.3.len() == 1 && now.4.is_some(), "{:?}", (now.1, now.2, now.3, now.4));
                continue;
            }
            assert!(now == was, "kept for {kept_for:?}: a yes changed it");
            let told: Vec<String> = fleet.store.find::<Thread>(launch.thread().unwrap().as_str()).unwrap().unwrap().queued.into_iter().map(|m| m.text).collect();
            assert!(!told.is_empty() && told.iter().all(|text| !text.contains("Studio")), "{told:?}");
        }
    }

    /// A connection made, or moved, onto a machine the thread is not told of
    /// is refused as onto one that is not there, by its own check too: never
    /// as revoked, nor by an Agent-Managed server's name. One it is told of
    /// says why.
    #[test]
    fn a_connections_machine_is_refused_by_name_only_to_a_thread_told_of_it() {
        use super::super::plain::fleet::{self, Fleet, MISSING};

        let mut fleet = Fleet::new();
        let probe = json!({ "type": "cli", "program": "probe", "health_cmd": ["probe", "--version"] });
        let kept = fleet.made("connection.make", json!({ "name": "Kept", "runs_on": { "on": "kind", "kind": "any" }, "backend": probe, "reach": Reach::everywhere() }));
        let Fleet { mut store, askers, machines, blank, .. } = fleet;
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                fleet::dress(ctx, &askers, &machines, &blank)?;
                for asker in askers.iter().filter(|a| matches!(a.name, "Launch" | "Office")) {
                    ctx.actor = asker.actor.clone();
                    let mut answers = |id: &str| -> R<Vec<String>> {
                        let on: RunsOn = serde_json::from_value(json!({ "on": "node", "node": id })).unwrap();
                        let make: ConnectionMake = serde_json::from_value(json!({ "name": "Probe", "runs_on": on, "backend": probe })).unwrap();
                        let update: ConnectionUpdate = serde_json::from_value(json!({ "connection": kept, "runs_on": on, "backend": probe })).unwrap();
                        [super::super::routine::connection_make(ctx, &make), super::super::routine::connection_update(ctx, &update)]
                            .into_iter()
                            .map(|out| match out {
                                Ok(Output::Raised { .. }) => Ok("asked".to_owned()),
                                Ok(other) => panic!("neither asked nor refused: {other:?}"),
                                Err(Stop::No(why)) => Ok(format!("refused: {why:?}")),
                                Err(other) => Err(other),
                            })
                            .collect()
                    };
                    for (name, id) in machines.iter().map(|m| (m.name, m.id.as_str())).chain([("one not there", MISSING)]) {
                        let said = answers(id)?;
                        let who = asker.name;
                        if !machines.iter().any(|m| m.id.as_str() == id && m.told(false, who)) {
                            assert_eq!(said, [machine_not_there(id), machine_not_there(id)], "{who}: {name}");
                        } else if name == "Rented server" {
                            assert!(said.iter().all(|said| said.contains("Rented server is an Agent-Managed server")), "{who}: {said:?}");
                        } else {
                            assert_eq!(said, ["asked", "asked"], "{who}: {name}");
                        }
                    }
                }
                Ok(())
            })
            .unwrap();
    }
}
