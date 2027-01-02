//! Jobs: a command run for a thread on its machine, in its folder (a Play
//! on a command block, or the terminal), or with `sandbox` in a sandbox
//! provider's sandbox. The record keeps how each stands; the hub sends it
//! to the thread's node, or runs it in the sandbox, and keeps what it
//! printed.
//!
//! `job.start` is the member's: a thread's is asked of him with the
//! command, and runs on his yes. A thread's own job in a new sandbox, that
//! sends a folder it may send (any a task may name but a whole volume or a
//! folder of logins, for a thread of the owner's; its own, for anyone),
//! runs unasked when the thread may do as much itself (its approvals ask
//! nothing first: [`sandbox_unasked_reason`]); one that only reads runs so
//! only a throwaway job of its own, in a new sandbox destroyed once it ends,
//! that pulls nothing back and is given no secret. A project's Hive that
//! reads and writes runs such a job so too for a thread under it that does
//! not only read. A thread under a Hive that may asks Hive instead of the
//! member for such a job (`setting::asks_member`).
//! `job.stop` is the member's, the thread's it runs for, or a thread's over
//! that one that sees it (across no sealed wall). `hub.job_state` is the
//! hub's word of what the node or the sandbox did.

use pill_proto::command::{JobObserved, JobStart, JobStateSet, OnJob, SandboxDestroying};
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use super::created;
use crate::ctx::{self, conflict, invalid, not_allowed, Ctx, R};

/// How many jobs of each thread the feed sends: its newest.
pub const JOBS_HELD: i64 = 20;

/// How many of each thread's newest jobs the record keeps: well past what
/// the feed sends ([`JOBS_HELD`]), so a job a device holds, or the one a
/// new job pushes out, is always kept. An older job that has ended is let
/// go of ([`retire`]); one still queued or running never is. A job let go
/// of is a removal marker: read by its id (`job_output`, `job_stop`), it
/// is not there (`None`).
pub const JOBS_RETAINED: i64 = 100;
const _: () = assert!(JOBS_RETAINED > JOBS_HELD);

/// The jobs the record lets go of, at most `?2`, oldest first: those that
/// have ended past each thread's newest `?1` ([`JOBS_RETAINED`]), counted
/// newest first as the feed counts them (`feed::condition`). Letting go of
/// rows past the newest only, it never moves a job the feed holds out of
/// what it holds. Never one that still keeps the sandbox it made at `?3`,
/// as [`Job::keeps_sandbox_at`] says it in the record's terms (it made and
/// kept one, not run in another's; not destroyed; its time to live, from
/// when it started else was asked, not run out, or none set): who owns
/// that sandbox, and which provider it is on, is read from that job alone
/// ([`kept_sandbox_jobs`], [`resolve_kept_provider`]), so it goes once its
/// time to live ran out or the sandbox is destroyed, however many newer
/// jobs its thread ran.
pub(crate) const RETIRED: &str = "SELECT id FROM (SELECT id, body, json_extract(body, '$.state') AS state, \
     ROW_NUMBER() OVER (PARTITION BY json_extract(body, '$.thread') \
     ORDER BY json_extract(body, '$.at') DESC, id DESC) AS rn FROM r_job WHERE gone = 0) \
     WHERE rn > ?1 AND state IN ('done', 'failed', 'stopped') AND NOT (\
     json_extract(body, '$.sandbox_id') IS NOT NULL \
     AND json_extract(body, '$.sandbox.keep') = 1 \
     AND json_extract(body, '$.sandbox.sandbox') IS NULL \
     AND COALESCE(json_extract(body, '$.sandbox_destroyed'), 0) = 0 \
     AND (json_extract(body, '$.sandbox.ttl_s') IS NULL \
          OR COALESCE(json_extract(body, '$.started'), json_extract(body, '$.at')) + json_extract(body, '$.sandbox.ttl_s') * 1000 > ?3)) \
     ORDER BY rn DESC, id LIMIT ?2";

/// Lets go of the jobs [`RETIRED`] names, at most `at_most`: each is
/// marked removed at the revision it already has, its body cut to what
/// names it (its thread, time and state), so it no longer takes the room
/// of what it printed and asked. The change feed says of it exactly what
/// it said before (it left the feed when a newer job pushed it out, at
/// that revision), so a device catching up from any revision is told the
/// same, and the record's revision does not move. Its `thread` and `state`
/// columns stay as they are: what is left of its body says the same.
/// Returns how many.
pub(crate) fn retire(conn: &rusqlite::Connection, now: Millis, at_most: usize) -> rusqlite::Result<u64> {
    let retired = conn.prepare_cached(&retire_sql())?.execute(rusqlite::params![JOBS_RETAINED, at_most as i64, now])?;
    Ok(retired as u64)
}

/// [`retire`]'s write, its parameters [`RETIRED`]'s.
pub(crate) fn retire_sql() -> String {
    format!(
        "UPDATE r_job SET gone = 1, body = json_object('id', id, 'thread', json_extract(body, '$.thread'), \
         'at', json_extract(body, '$.at'), 'state', json_extract(body, '$.state')) \
         WHERE gone = 0 AND id IN ({RETIRED})"
    )
}

/// The most characters of a job's command: `job_start`'s schema says the
/// same (`maxLength`).
pub const COMMAND_MOST: usize = pill_proto::command::JOB_COMMAND_MOST;

/// Why a command over [`COMMAND_MOST`] characters is refused, in the words
/// of `job_start`'s schema and with its remedy, for a harness that drops a
/// field's description: "A command is at most 8,000 characters; put a
/// longer script in a file the command runs".
pub(crate) fn too_long() -> String {
    let digits = COMMAND_MOST.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("A command is at most {grouped} characters; put a longer script in a file the command runs")
}

/// Why a job for a thread that runs in an Isolated VM is refused: its
/// commands run only in its VM, never on the machine.
pub const ISOLATED: &str = "Commands for this thread run only in its Isolated VM";

/// [`ISOLATED`], for an idle thread set to run elsewhere since: only the
/// background work its last turn left in the VM holds it there
/// ([`only_works_in_vm`]). Its next turn, started outside the VM, lets go of
/// it; the work's end alone does not ([`LEFT_IN_VM`]).
pub const STILL_WORKS_IN_VM: &str = "Background work this thread started is still running in its Isolated VM: until it finishes, or is stopped, and the thread's next turn starts outside that VM, commands for the thread run on no machine outside it";

/// [`ISOLATED`], for a thread whose last turn ran in its Isolated VM and that
/// is set to run elsewhere since, with nothing said to be at work there
/// (`containment::left_in_vm`): what may be left of that turn still calls the
/// hub as it. Told to that thread, or to the member of one it is for; to
/// another thread, of the one it is for, [`ITS_THREAD_LEFT_IN_VM`].
pub const LEFT_IN_VM: &str = "This thread's last turn ran in its Isolated VM: until its next turn starts outside that VM, commands for it, or that it starts, run on no machine outside it";

/// [`LEFT_IN_VM`], for a thread asking for another's command (its worker's).
pub const ITS_THREAD_LEFT_IN_VM: &str = "The last turn of the thread this command is for ran in its Isolated VM: until that thread's next turn starts outside that VM, commands for it run on no machine outside it";

/// [`ISOLATED`], for a helper its own row says is on a machine, or a thread
/// asking that is one: the thread it helps is in an Isolated VM, and its
/// harness runs it there (`containment::helps_in_vm`).
pub const HELPS_IN_VM: &str = "A helper runs where the thread it helps does, and that one is in an Isolated VM: commands for the helper, or that it starts, run on no machine outside that VM";

/// Whether the thread asking, if one is, is in an Isolated VM now
/// (`targets::in_isolated_vm`): one only left in one is told so instead.
fn asker_in_vm(ctx: &Ctx) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(false) };
    super::targets::in_isolated_vm(ctx, &ctx.need::<Thread>(thread.as_str())?)
}

/// Whether the thread asking, if one is, is a helper in the Isolated VM of a
/// thread it helps (`targets::helps_in_vm`).
fn asker_helps_in_vm(ctx: &Ctx) -> R<bool> {
    let Actor::Thread { thread } = &ctx.actor else { return Ok(false) };
    super::targets::helps_in_vm(ctx, &ctx.need::<Thread>(thread.as_str())?)
}

/// Whether `thread` is idle, set to run in no Isolated VM any more, and held
/// in one by the background work of its last turn alone
/// (`Thread::holds_work`), with nobody else in a VM asking.
fn only_works_in_vm(ctx: &Ctx, thread: &Thread) -> R<bool> {
    if !thread.turn_in_vm || !thread.holds_work || thread.state == ThreadState::Running || super::targets::placed_in_vm(ctx, thread)? {
        return Ok(false);
    }
    let its_own = matches!(&ctx.actor, Actor::Thread { thread: by } if by == &thread.id);
    Ok(its_own || !asker_in_vm(ctx)?)
}

/// What a job must be, checked before the member is asked of one and again
/// when it is taken: a command of some words, not too long, with no NUL;
/// for a thread there, not archived, that runs on its machine; and for a
/// thread asking, one it answers for (any other is not there at all).
pub(crate) fn check(ctx: &Ctx, a: &JobStart) -> R<Thread> {
    Ok(checked(ctx, a)?.0)
}

/// [`check`], with the machine a remote command runs on
/// ([`super::remote::target`]): none for a job in a sandbox or on its
/// thread's own machine.
pub(crate) fn checked(ctx: &Ctx, a: &JobStart) -> R<(Thread, Option<Node>)> {
    check_as(ctx, a, None)
}

/// [`checked`], for a job started on the yes to `approved` when it is: a
/// sandbox a job kept, named with no provider, is looked up as the thread
/// that asked ([`kept_provider_as`]).
fn check_as(ctx: &Ctx, a: &JobStart, approved: Option<&AskId>) -> R<(Thread, Option<Node>)> {
    let command = a.command.trim();
    if command.is_empty() {
        return invalid("A command can't be empty");
    }
    if command.chars().count() > COMMAND_MOST {
        return invalid(too_long());
    }
    if command.contains('\0') {
        return invalid("A command can't hold a NUL character");
    }
    // The secrets it is given, by their names alone: each variable's name
    // as a routine's are checked, each secret's as a kept one's is, never
    // one the hub keeps for itself. Whether the job's work reaches each,
    // and its value, are the hub's to check when it runs.
    if let Err(why) = pill_proto::validate_job_secrets(&a.secrets) {
        return invalid(format!("`secrets`: {why}"));
    }
    // A machine and a folder are for a command on a machine, never one in
    // a sandbox (which names its own folder to send).
    if let Some(why) = beside_sandbox(a) {
        return invalid(why);
    }
    if let Some(folder) = &a.folder {
        if let Err(why) = super::remote::folder_ok(folder) {
            return invalid(why);
        }
    }
    let Some(thread) = ctx.get::<Thread>(a.thread.as_str())? else {
        return ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, a.thread.as_str()) });
    };
    if let Actor::Thread { .. } = &ctx.actor {
        if !super::registry::answers_for(ctx, &thread)? {
            return ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, a.thread.as_str()) });
        }
    }
    if thread.state == ThreadState::Archived {
        return conflict("The thread is archived");
    }
    if crate::hub::project_archived(ctx, &thread)? {
        return conflict("its project is archived");
    }
    // A sandbox job that sends no folder and brings nothing back touches no
    // machine of the member's; one that does reads or writes the thread's
    // folder on its machine, which a thread in an Isolated VM never has
    // done there, nor one whose running turn is in one, whatever it is set
    // to since. The wall is the caller's as much as the thread's: a
    // caller in an Isolated VM starts nothing on a machine, not even for a
    // thread outside it that it answers for (its Hive's worker, a helper
    // it started before it was moved in), on the thread's own machine or
    // another's alike. And either's last turn left in a VM holds it as
    // strictly until its next is placed outside, whatever it is set to since:
    // the node refuses a job on that VM's own host alone. So does a VM either
    // is in only by the thread it helps. An Agent-Managed server is none: a
    // thread there runs its commands on it.
    let on_machine = a.sandbox.as_ref().is_none_or(JobSandbox::on_machine);
    let target = super::targets::effective_target(ctx, &thread)?;
    if on_machine && (super::targets::in_isolated_vm(ctx, &thread)? || asker_in_vm(ctx)?) {
        return not_allowed(if only_works_in_vm(ctx, &thread)? { STILL_WORKS_IN_VM } else { ISOLATED });
    }
    // A helper marked as left there by its parent's task is told of the parent
    // while that one is in the VM.
    if on_machine && super::containment::actor_left_in_vm(ctx)? {
        return not_allowed(if asker_helps_in_vm(ctx)? { HELPS_IN_VM } else { LEFT_IN_VM });
    }
    if on_machine && super::containment::left_in_vm(&thread) {
        return not_allowed(match &ctx.actor {
            _ if super::targets::helps_in_vm(ctx, &thread)? => HELPS_IN_VM,
            Actor::Thread { .. } => ITS_THREAD_LEFT_IN_VM,
            _ => LEFT_IN_VM,
        });
    }
    if on_machine && (super::targets::helps_in_vm(ctx, &thread)? || asker_helps_in_vm(ctx)?) {
        return not_allowed(HELPS_IN_VM);
    }
    if let Some(place) = &a.place {
        check_place(ctx, a, &thread, target.as_ref(), place)?;
    }
    // A command on another machine: its walls, each failing closed.
    let remote = super::remote::target(ctx, a, &thread)?;
    if let Some(sandbox) = &a.sandbox {
        // The folder it sends may be inside the thread's own folder in
        // Pill's state (`~/.pill/node/threads/<thread>`), as the pack on its
        // machine lets it (`sandbox_jobs::pack_line`); never another's.
        if let Err(why) = sandbox.check_for(Some(thread.id.as_str())) {
            return invalid(why);
        }
        // Files brought back with no folder named land in the folder the
        // thread works in: held to the same never-written rules.
        // A thread at no folder in a cloud sandbox of its own works in that
        // sandbox's workspace ([`turn_workspace`]): held there the same.
        let given = thread.folder.clone().filter(|f| !f.trim().is_empty());
        let works_in = match given {
            Some(folder) => Some(folder),
            None => turn_workspace(ctx, &thread)?,
        };
        // Whether it works in the folder it was given itself, as the two
        // looks below at a job that names none take it: one that only reads
        // does, and so does one started to edit that folder itself
        // (`Thread::shares_folder`), which has no worktree.
        let in_given = thread.shares_folder || super::ask::reads_only(ctx, &thread.id)?;
        // A folder a cloud sandbox loses as it sleeps would be gone by the
        // time its pack is read (its thread may sleep while the job waits
        // its turn to upload): refused now, never after that wait. With none
        // named, the sandbox's workspace is packed, never the folder the
        // thread was given (`hub::runner`'s `made_in`): that is a machine's.
        if sandbox.upload && thread_in_cloud_sandbox(ctx, &thread)? {
            let workspace = turn_workspace(ctx, &thread)?;
            if let Some(folder) = sandbox.folder.as_deref().or(workspace.as_deref()).filter(|f| pill_proto::cloud_sandbox_ephemeral_path(f)) {
                return invalid(ephemeral_upload(folder, workspace.as_deref()));
            }
        }
        // Nor is a folder it names ever sent where that is another thread's
        // own in Pill's state: its machine packs none of its state but the
        // thread's own, so it is refused now, never asked nor failed there.
        // Before the pull, which lands in the folder sent where it names
        // none. With none named, its machine packs the folder it runs the
        // thread in, which only it knows: a thread that edits, given its
        // starter's Git tree, runs in a worktree of its own
        // (`<its folder>/tree`), and one moved there in a folder of its own,
        // while the row keeps the folder given. So of a thread that edits the
        // row's says nothing of what is sent, and the machine refuses it,
        // before the job's command runs, where the thread does run in
        // another's. One that only reads is held to the row's, as its pull is
        // below: its job would run, or be asked of the member, for a pack
        // its machine would then refuse.
        if sandbox.upload {
            match (sandbox.folder.as_deref(), works_in.as_deref()) {
                (Some(folder), _) if lands_in_anothers(ctx, &thread, folder)? => return invalid(SENT_FROM_ANOTHERS),
                (None, Some(given)) if in_given && lands_in_anothers(ctx, &thread, given)? => return invalid(GIVEN_IS_ANOTHERS),
                _ => {}
            }
        }
        // One named, or the folder sent, was held to them above
        // (`check_for`), which does not know where the thread's machine
        // keeps its threads' folders: it never lands in another's.
        let named = sandbox.pull_to();
        if let (Some(pull), Some(folder)) = (&sandbox.pull, named.or(works_in.as_deref())) {
            if let Some(why) = pill_proto::sandbox_jobs::pull_dest_refused(folder, &pull.paths) {
                return invalid(why);
            }
            // With none named it lands where its machine runs the thread. One
            // made to only read shares the folder it was given, and its
            // machine would refuse the files only once the job had run:
            // refused now. So is one that only reads and yet runs in a folder
            // of its own, while the row keeps the folder given: switched to
            // read-only once made, it keeps its worktree, and moved to a
            // machine without that folder, it is given one there. The row
            // does not tell these apart, so they are refused too, and name
            // their own folder in `sandbox.pull.to`, as does one started to
            // edit the folder it was given itself. Any other that edits may run
            // in a worktree of its own (as above), so that is left to its
            // machine.
            if (named.is_some() || in_given) && lands_in_anothers(ctx, &thread, folder)? {
                return invalid(LANDS_IN_ANOTHERS);
            }
        }
        let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
        // A sandbox a job kept, named as the warm base to boot: refused,
        // naming the field it goes in, where the caller may see it
        // ([`kept_provider_as`]) on the provider named, else on any. One it
        // may not see is never said to be there: its job goes on as with any
        // base of no such name.
        if let (None, Some(from)) = (&sandbox.sandbox, sandbox.from.as_deref().map(str::trim)) {
            let on: Vec<SandboxProvider> = providers.iter().filter(|p| sandbox.provider.as_ref().is_none_or(|named| *named == p.id)).cloned().collect();
            if !matches!(kept_provider_as(ctx, &on, from, approved)?, KeptProvider::None) {
                return invalid(format!("`{from}` is a kept sandbox, not a warm base: use `sandbox.sandbox` (and leave out `from`, `keep`, and `ttl_s`) to run in it"));
            }
        }
        // A sandbox a job kept, named with no provider, runs on the one it
        // was kept on, as the caller may see it ([`kept_provider_as`]); a
        // provider named always wins.
        let kept = match (&sandbox.sandbox, &sandbox.provider) {
            (Some(id), None) => kept_provider_as(ctx, &providers, id, approved)?,
            _ => KeptProvider::None,
        };
        // The provider it runs on: the one named, else the one its kept
        // sandbox resolved to; none when it resolved to none.
        let on: Option<SandboxProviderId> = match &kept {
            KeptProvider::Found(provider) => Some(provider.id.clone()),
            _ => sandbox.provider.clone(),
        };
        // A sandbox its caller's own job kept and Pill saw destroyed (and
        // no job the caller may see keeps it live there): refused, saying
        // so, never asked of the member for a sandbox that is gone. Only
        // keepers the caller may see count ([`kept_destroyed`]): another
        // project's thread, or a contact's conversation, is told nothing of
        // it and is asked as before. A job on the member's yes (`approved`)
        // runs as that yes said.
        if let (Some(id), None) = (&sandbox.sandbox, approved) {
            let destroyed = match kept_caller(ctx, None)? {
                KeptCaller::Any => kept_destroyed(ctx, &providers, None, on.as_ref(), id)?,
                KeptCaller::Thread(me) => kept_destroyed(ctx, &providers, Some(me.as_ref()), on.as_ref(), id)?,
                KeptCaller::Nobody => false,
            };
            if destroyed {
                return conflict(destroyed_refusal(id));
            }
        }
        // The job's thread, as a provider's reach weighs it (as the hub
        // weighs it again when it runs it, `sandbox_jobs::job_providers_for`):
        // a provider whose reach leaves its work out is refused now, never
        // asked of the member first nor failed later at the hub.
        let reaching = super::reach::reaching(ctx, &thread)?;
        // Where a job on the member's yes would run in a sandbox already
        // running: what that yes is weighed on, below.
        let yes_runs_on = match approved {
            Some(_) => kept_runs_on(&providers, sandbox, &kept, &reaching),
            None => Vec::new(),
        };
        match kept {
            KeptProvider::Found(provider) => {
                if !pill_proto::targets::provider_covers(Some(&reaching), &provider) {
                    let id = sandbox.sandbox.as_deref().unwrap_or_default();
                    return conflict(pill_proto::sandbox_jobs::kept_unreached(id));
                }
                if let Err(why) = provider.check_job_request(sandbox) {
                    return conflict(why);
                }
            }
            KeptProvider::Ambiguous(n) => {
                let id = sandbox.sandbox.as_deref().unwrap_or_default();
                return conflict(format!("`{id}` is kept on {n} providers: name its `provider`"));
            }
            KeptProvider::None => {
                if let Err(why) = pill_proto::sandbox_jobs::job_providers_for(&providers, sandbox, Some(&reaching)) {
                    // Told to name the provider of a sandbox that is gone,
                    // its owner would ask the member for a dead one: what
                    // the caller may know of it is said instead.
                    if let Some(gone) = kept_gone(ctx, &providers, sandbox, approved)? {
                        return conflict(gone);
                    }
                    // The member's own start is told what no provider of
                    // the workspace's would take, whatever its reach (how to
                    // turn it on): never a thread, nor one his command is
                    // read by, nor a job run on a yes, whose refusal a
                    // thread may read.
                    let own = matches!(ctx.actor, Actor::Member { .. }) && super::routine::reading_thread(ctx).is_none() && approved.is_none();
                    let whole = if own { pill_proto::sandbox_jobs::job_providers_for(&providers, sandbox, None).err() } else { None };
                    return conflict(whole.unwrap_or(why));
                }
            }
        }
        // The member's yes never puts a job in a sandbox kept across a
        // sealed wall from the thread that asked, or from the one it runs
        // for: his ask could not say so (its words go back to the asker),
        // so the yes is refused, before anything else of that sandbox is
        // read ([`kept_across`]). With no asker to weigh it as, in no kept
        // sandbox at all (fail closed).
        if let (Some(id), Some(_)) = (&sandbox.sandbox, approved) {
            let asker = match kept_caller(ctx, approved)? {
                KeptCaller::Thread(me) => Some(me),
                KeptCaller::Any | KeptCaller::Nobody => None,
            };
            if kept_across(ctx, asker.as_deref(), &thread, &yes_runs_on, id)? {
                return conflict(kept_across_refusal(id));
            }
        }
        // A job in a sandbox a job kept for a bounded time never outlives
        // it: the provider ends the sandbox at its time to live, whatever
        // runs in it, so a job it would cut short is refused, never run to
        // lose its work ([`kept_time_left`], [`JobSandbox::reuse_needs_s`]).
        // Only keepers the caller may see count: one that may not (another
        // project's thread) is told nothing of the sandbox, and its job is
        // asked as before. A job on the member's yes weighs only those on
        // the provider it runs on, as below: never one on another, whose
        // time ran out there.
        if let Some(id) = &sandbox.sandbox {
            let refusal = match (kept_caller(ctx, approved)?, approved) {
                (KeptCaller::Any, _) => outlives_kept(ctx, &providers, None, on.as_ref(), sandbox, id)?,
                (KeptCaller::Thread(me), Some(_)) => {
                    let mut refusal = None;
                    for on in &yes_runs_on {
                        if refusal.is_none() {
                            refusal = outlives_kept(ctx, &providers, Some(me.as_ref()), Some(on), sandbox, id)?;
                        }
                    }
                    refusal
                }
                (KeptCaller::Thread(me), None) => outlives_kept(ctx, &providers, Some(me.as_ref()), on.as_ref(), sandbox, id)?,
                (KeptCaller::Nobody, _) => None,
            };
            if let Some(why) = refusal {
                return conflict(why);
            }
            // A sandbox the hub is destroying now (`sandbox_destroy`, its
            // provider asked or about to be): never started in, so no job's
            // command is cut off by a destroy already under way
            // ([`kept_destroying`]). A job on the member's yes weighs every
            // keeper on the provider it runs on (the member saw what it runs
            // in, and none there is across a wall from who asked, above),
            // never one on another provider, which the job never touches and
            // the asker may not see. A thread's own word weighs only the
            // keepers it may see, so another project's thread is told
            // nothing of the sandbox and is asked as before. With no caller
            // to weigh it as, every keeper counts (fail closed).
            let destroying = match approved {
                Some(_) => {
                    let mut destroying = false;
                    for on in &yes_runs_on {
                        destroying |= kept_destroying(ctx, &providers, None, Some(on), id)?;
                    }
                    destroying
                }
                None => match kept_caller(ctx, None)? {
                    KeptCaller::Thread(me) => kept_destroying(ctx, &providers, Some(me.as_ref()), on.as_ref(), id)?,
                    KeptCaller::Any | KeptCaller::Nobody => kept_destroying(ctx, &providers, None, on.as_ref(), id)?,
                },
            };
            if destroying {
                return conflict(format!("the sandbox `{id}` is being destroyed (`sandbox_destroy`): run the job in a new sandbox"));
            }
        }
    }
    Ok((thread, remote))
}

/// Why a pull is refused where it [`lands_in_anothers`]. Names no path: a
/// Hive starting it for its worker is not told the one that works in.
const LANDS_IN_ANOTHERS: &str = "the folder a pull lands in (`sandbox.pull.to`, else the folder sent, else the one this thread works in) is where threads' own folders are kept in Pill's state, and is not this thread's own by its plain name: nothing is brought back there; name in `sandbox.pull.to` this thread's own folder or another it may write";

/// Why a job is refused where the folder it names to send
/// [`lands_in_anothers`]. Names no path, as [`LANDS_IN_ANOTHERS`] names none.
const SENT_FROM_ANOTHERS: &str = "the folder named to send to a sandbox (`sandbox.folder`) is where threads' own folders are kept in Pill's state, and is not this thread's own by its plain name: nothing is sent from there; name this thread's own folder or another it may send, leave `sandbox.folder` out to send the one this thread works in where that is not another's, or send none with `upload: false`";

/// Why a job that names no folder to send is refused a thread that only
/// reads, or edits the folder it was given itself, where the one it was given [`lands_in_anothers`]. Names no path, as
/// [`LANDS_IN_ANOTHERS`] names none.
const GIVEN_IS_ANOTHERS: &str = "the folder this thread was given, which a thread that only reads sends where `sandbox.folder` names none, as does one that works in that folder itself, is where threads' own folders are kept in Pill's state, and is not this thread's own by its plain name: nothing is sent from there; name in `sandbox.folder` this thread's own folder or another it may send, or send none with `upload: false`";

/// Whether `folder`, which a pull of `thread`'s lands in or a job of its
/// names to send, lies where a machine keeps its threads' own folders and is
/// not `thread`'s: its starter's, say. Its machine neither packs that folder
/// nor unpacks a pull there, whoever named it (`sandbox_jobs`'
/// `folder_guard`: of its state, the thread's own alone), so none is asked of
/// the member first. Of the folder on the thread's row it says only whose
/// that is, not whether the thread runs there: one made to only read does, as
/// does one started to edit it itself;
/// one that edits gets a worktree of its own where the folder is in a Git
/// repository with a commit, kept if it is later switched to read-only, and
/// shares any other; and one moved to a machine without the folder gets one
/// of its own there. By any name the folder goes
/// ([`pill_proto::thread_workspace_named`],
/// [`pill_proto::anothers_thread_folder`]). Never for a thread whose folders
/// are a cloud sandbox's ([`thread_in_cloud_sandbox`]): it works in the
/// sandbox's workspace, not in the folder it was given.
fn lands_in_anothers(ctx: &Ctx, thread: &Thread, folder: &str) -> R<bool> {
    let threads_dir = super::item::threads_dir_of(ctx, thread)?;
    let anothers = !pill_proto::own_thread_workspace_path_under(folder, thread.id.as_str(), threads_dir.as_deref())
        && (pill_proto::thread_workspace_named(folder).is_some() || pill_proto::anothers_thread_folder(folder, thread.id.as_str(), threads_dir.as_deref(), &[]));
    Ok(anothers && !thread_in_cloud_sandbox(ctx, thread)?)
}

/// Why a job naming `sandbox` is refused for a `node` or a top-level
/// `folder` beside it, saying what to do with each: a folder to send goes
/// inside `sandbox`, or is dropped when one is named there already. Never
/// moved there for the caller. `None` when neither is there, or no
/// `sandbox` is.
fn beside_sandbox(a: &JobStart) -> Option<String> {
    let sandbox = a.sandbox.as_ref()?;
    let folder = a.folder.as_ref().map(|_| match &sandbox.folder {
        None => "with `sandbox`, `folder` goes inside it: `sandbox: {folder: \"...\"}`",
        Some(_) => "`sandbox` already names its own `folder`: drop the top-level `folder`",
    });
    let node = a.node.as_ref().map(|_| "`node` is for a command on a machine: leave it out with `sandbox`");
    match (folder, node) {
        (None, None) => None,
        (Some(why), None) | (None, Some(why)) => Some(why.to_owned()),
        (Some(folder), Some(node)) => Some(format!("{folder}; {node}")),
    }
}

/// Why a job that uploads `folder` from a cloud sandbox is refused, naming
/// where to put it instead: its sandbox's `workspace` ([`turn_workspace`]),
/// when that is known and not lost as the sandbox sleeps too. Never the
/// folder the thread was given, which may be a machine's.
fn ephemeral_upload(folder: &str, workspace: Option<&str>) -> String {
    let folder = pill_proto::normal_path(folder).unwrap_or_else(|| folder.to_owned());
    let under = match workspace.filter(|w| !pill_proto::cloud_sandbox_ephemeral_path(w)) {
        Some(workspace) => format!("`{workspace}`"),
        None => "the sandbox's persistent workspace (for example `/workspace` or `~/workspace`)".to_owned(),
    };
    format!("the folder sent to a sandbox (`{folder}`) is in temporary storage that is cleared if this thread's cloud sandbox sleeps while waiting for an upload slot: move it under {under} and retry")
}

/// Whether the folders `thread` names are a cloud sandbox's: it lives in
/// one, its turn runs in one, or, on no machine yet, it runs in one next
/// ([`super::targets::placed_target`]). One on a machine whose target was
/// moved to a sandbox is on that machine until a turn runs in the sandbox:
/// its folders are packed there. Or the hub said the turn at work runs on no
/// machine ([`super::containment::runs_off_machines`]): what says it of a
/// helper its parent's harness runs there, whoever waits on it by name.
/// Before the hub has said, it is a helper its harness started
/// (`ParentAs::Helper`, `helper_of_turn`) in a turn of such a thread that
/// still runs, on no machine of its own, looked up at most
/// [`HELPER_WALK_LIMIT`] parents ([`turn_sandbox`] walks the same chain, for
/// what may be written). Only by that very turn: one that names none may be
/// on a machine, and its folders leave none unasked
/// (`folder_access::leaves_unasked`). For the same reason a node its row
/// names is taken as its own, though the hub placed it on none
/// (`Thread::turn_node`): its harness may have begun it there.
pub(crate) fn thread_in_cloud_sandbox(ctx: &Ctx, thread: &Thread) -> R<bool> {
    let in_one = |row: &Thread| -> R<bool> {
        Ok(said_in_cloud_sandbox(row)
            || (row.node.is_none() && row.place.is_none() && super::targets::placed_target(ctx, row)?.is_some_and(|t| t.kind() == TargetKind::Sandbox)))
    };
    if super::containment::runs_off_machines(thread) || in_one(thread)? {
        return Ok(true);
    }
    let mut at = thread.clone();
    for _ in 0..HELPER_WALK_LIMIT {
        // One on a machine of its own has its folders there, whoever it helps.
        if at.node.is_some() || at.place.is_some() {
            return Ok(false);
        }
        let (Some(of_turn), Some(parent)) = (&at.helper_of_turn, at.parent.as_ref().filter(|p| p.parent_as == ParentAs::Helper)) else {
            return Ok(false);
        };
        let Some(up) = ctx.get::<Thread>(parent.thread.as_str())? else {
            return Ok(false);
        };
        if up.state != ThreadState::Running || up.turn.as_ref() != Some(of_turn) {
            return Ok(false);
        }
        if in_one(&up)? {
            return Ok(true);
        }
        at = up;
    }
    Ok(false)
}

/// Whether the hub said `row` runs in a cloud sandbox: it lives in one, or
/// its turn runs in one. Never by its target, nor by whom it helps.
pub(crate) fn said_in_cloud_sandbox(row: &Thread) -> bool {
    row.sandbox_provider.is_some() || row.turn_in_sandbox
}

/// The milliseconds left, now, of the sandbox `id` jobs kept for a bounded
/// time, counting only the keepers `caller` may see ([`keeper_reached`]:
/// none for a contact's conversation; with no caller, the member's or the
/// hub's, any) and only on the provider `on` the job runs on (any, when it
/// resolved to none), not destroyed: the most any of them has left (0 once
/// every one ran out). None when no such job keeps it, or one keeps it with
/// no time to live (it runs until destroyed).
pub(crate) fn kept_time_left(ctx: &Ctx, providers: &[SandboxProvider], caller: Option<&Thread>, on: Option<&SandboxProviderId>, id: &str) -> R<Option<Millis>> {
    if caller.is_some_and(Thread::contact_conversation) {
        return Ok(None);
    }
    let sight = KeeperSight::of(ctx, caller)?;
    let left = most_left(ctx, providers, on, id, |job| Ok(sight.sees(ctx, job)?.then_some(true)))?;
    Ok(left.map(|kept| kept.left))
}

/// What is left of a kept sandbox's time to live as a job taken already is
/// held to it ([`taken_time_left`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeptTimeLeft {
    /// The milliseconds left: 0 or less once it ran out.
    pub left: Millis,
    /// Whether everyone who reads what the job prints sees who kept it, so
    /// may be told how long is left.
    pub told: bool,
}

impl KeptTimeLeft {
    /// Why the job `asked`, in the sandbox `id`, would outlive it, if it
    /// would ([`JobSandbox::kept_reuse_refusal`]): saying what is left where
    /// that may be told, else only that it is not enough.
    pub fn refusal(&self, asked: &JobSandbox, id: &str) -> Option<String> {
        let why = asked.kept_reuse_refusal(id, self.left)?;
        Some(if self.told { why } else { format!("the sandbox `{id}` does not have enough time left for this job: run the job in a new sandbox") })
    }
}

/// The most time any keeper of the sandbox `id` on `on` (any provider of
/// the workspace's, when none) has left, of those not destroyed that
/// `weigh` counts: None leaves one out, else whether its time may be told.
/// None when it counts none, or one with no time to live.
fn most_left(ctx: &Ctx, providers: &[SandboxProvider], on: Option<&SandboxProviderId>, id: &str, weigh: impl Fn(&Job) -> R<Option<bool>>) -> R<Option<KeptTimeLeft>> {
    let mut most: Option<KeptTimeLeft> = None;
    for job in ctx.list::<Job>(KEPT_SANDBOX, &[Sql::Text(id.to_owned())])? {
        let Some(at) = job.placement.as_ref().map(|p| p.provider.clone()) else { continue };
        if on.is_some_and(|named| *named != at) || !providers.iter().any(|p| p.id == at) || !job.keeps_sandbox(&at, id) {
            continue;
        }
        let Some(told) = weigh(&job)? else { continue };
        match job.sandbox_remaining_ms(ctx.now) {
            None => return Ok(None),
            Some(left) => most = most.max(Some(KeptTimeLeft { left, told })),
        }
    }
    Ok(most)
}

/// Whether the sandbox `id` is known destroyed to `caller`: of the jobs
/// that kept it on `on` (any provider of the workspace's, when none) that
/// `caller` may see ([`keeper_reached`]; none for a contact's
/// conversation), none keeps it live now ([`Job::keeps_sandbox_at`]) and
/// one was told it was destroyed. Keepers it may not see change nothing,
/// either way: nothing of another's sandbox is ever told by a refusal.
fn kept_destroyed(ctx: &Ctx, providers: &[SandboxProvider], caller: Option<&Thread>, on: Option<&SandboxProviderId>, id: &str) -> R<bool> {
    if caller.is_some_and(Thread::contact_conversation) {
        return Ok(false);
    }
    let sight = KeeperSight::of(ctx, caller)?;
    let mut destroyed = false;
    for job in ctx.list::<Job>(KEPT_SANDBOX, &[Sql::Text(id.to_owned())])? {
        let Some(at) = job.placement.as_ref().map(|p| p.provider.clone()) else { continue };
        if on.is_some_and(|named| *named != at) || !providers.iter().any(|p| p.id == at) || !job.kept_sandbox(&at, id) {
            continue;
        }
        if !sight.sees(ctx, &job)? {
            continue;
        }
        if job.keeps_sandbox_at(&at, id, ctx.now) {
            return Ok(false);
        }
        destroyed |= job.sandbox_destroyed;
    }
    Ok(destroyed)
}

/// Why a job in the kept sandbox `id` would outlive it, if it would: the
/// sandbox's time to live ran out, or what is left of it (as `caller` sees
/// it, on `on`: [`kept_time_left`]) is less than the job needs
/// ([`JobSandbox::kept_reuse_refusal`]).
fn outlives_kept(ctx: &Ctx, providers: &[SandboxProvider], caller: Option<&Thread>, on: Option<&SandboxProviderId>, sandbox: &JobSandbox, id: &str) -> R<Option<String>> {
    Ok(kept_time_left(ctx, providers, caller, on, id)?.and_then(|left| sandbox.kept_reuse_refusal(id, left)))
}

/// Why a job in the sandbox it names is refused once that one is destroyed.
fn destroyed_refusal(id: &str) -> String {
    format!("the sandbox `{id}` was already destroyed: run the job in a new sandbox")
}

/// Why the sandbox a job names with no provider is there no more, as whoever
/// it is weighed as knows it ([`kept_caller`]: who asked, on the member's
/// yes): destroyed ([`kept_destroyed`]), or its time to live ran out
/// ([`outlives_kept`]). None where the job names a provider, or no keeper
/// that caller may see says so: nothing of another's sandbox is told.
fn kept_gone(ctx: &Ctx, providers: &[SandboxProvider], sandbox: &JobSandbox, approved: Option<&AskId>) -> R<Option<String>> {
    let (Some(id), None) = (&sandbox.sandbox, &sandbox.provider) else {
        return Ok(None);
    };
    let caller = match kept_caller(ctx, approved)? {
        KeptCaller::Any => None,
        KeptCaller::Thread(me) => Some(me),
        KeptCaller::Nobody => return Ok(None),
    };
    if kept_destroyed(ctx, providers, caller.as_deref(), None, id)? {
        return Ok(Some(destroyed_refusal(id)));
    }
    outlives_kept(ctx, providers, caller.as_deref(), None, sandbox, id)
}

/// Whether the hub is destroying the sandbox `id` on `on` (any provider of
/// the workspace's, when none) now, as `caller` sees it: a job that kept it
/// there, one `caller` may see ([`keeper_reached`]; with no caller, the
/// member's or the hub's, any; none for a contact's conversation), is
/// marked so ([`Job::sandbox_destroying_at`]). Keepers it may not see
/// change nothing: nothing of another's sandbox is ever told by a refusal.
fn kept_destroying(ctx: &Ctx, providers: &[SandboxProvider], caller: Option<&Thread>, on: Option<&SandboxProviderId>, id: &str) -> R<bool> {
    if caller.is_some_and(Thread::contact_conversation) {
        return Ok(false);
    }
    let sight = KeeperSight::of(ctx, caller)?;
    for job in ctx.list::<Job>(KEPT_SANDBOX, &[Sql::Text(id.to_owned())])? {
        let Some(at) = job.placement.as_ref().map(|p| p.provider.clone()) else { continue };
        if on.is_some_and(|named| *named != at) || !providers.iter().any(|p| p.id == at) || !job.kept_sandbox(&at, id) {
            continue;
        }
        if !sight.sees(ctx, &job)? {
            continue;
        }
        if job.sandbox_destroying_at(ctx.now) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The providers a job in the sandbox `sandbox.sandbox` names could run it
/// on: the one it names; else the one that sandbox resolved to as its caller
/// sees it (`kept`); else those it goes to by itself
/// (`sandbox_jobs::job_providers_for`, `reaching` its thread's work). None
/// where no provider takes it: it is refused for that.
fn kept_runs_on(providers: &[SandboxProvider], sandbox: &JobSandbox, kept: &KeptProvider, reaching: &Reaching) -> Vec<SandboxProviderId> {
    match (&sandbox.provider, kept) {
        (Some(named), _) => vec![named.clone()],
        (None, KeptProvider::Found(provider)) => vec![provider.id.clone()],
        (None, _) => pill_proto::sandbox_jobs::job_providers_for(providers, sandbox, Some(reaching))
            .map(|found| found.into_iter().map(|p| p.id.clone()).collect())
            .unwrap_or_default(),
    }
}

/// Whether a job kept the sandbox `id` on one of `on`, not destroyed, for a
/// thread that `asker` or `target` (the thread the job runs for) may not
/// share it with ([`keeper_shared_with`]). With no asker, any such job does
/// (fail closed).
fn kept_across(ctx: &Ctx, asker: Option<&Thread>, target: &Thread, on: &[SandboxProviderId], id: &str) -> R<bool> {
    for job in ctx.list::<Job>(KEPT_SANDBOX, &[Sql::Text(id.to_owned())])? {
        if !on.iter().any(|at| job.keeps_sandbox(at, id)) {
            continue;
        }
        let Some(asker) = asker else {
            return Ok(true);
        };
        if !keeper_shared_with(ctx, asker, &job)? || (target.id != asker.id && !keeper_shared_with(ctx, target, &job)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the member's yes may put `viewer`'s job in the sandbox `job`
/// kept: its own, or one of a thread it sees ([`Viewer::sees_other`]), its
/// project's or another's. Wider than [`keeper_reached`], which is what a
/// thread may do or be told with no yes. Never one a contact's conversation
/// kept, nor another thread's for a contact's conversation, nor one whose
/// thread is gone.
///
/// [`Viewer::sees_other`]: super::sight::Viewer::sees_other
fn keeper_shared_with(ctx: &Ctx, viewer: &Thread, job: &Job) -> R<bool> {
    shared_with(ctx, viewer, &job.thread)
}

/// [`keeper_shared_with`], of a sandbox of the thread `owner`'s, however it
/// is its: a job of it kept it, runs in it, or it is its own cloud sandbox.
fn shared_with(ctx: &Ctx, viewer: &Thread, owner: &ThreadId) -> R<bool> {
    if *owner == viewer.id {
        return Ok(true);
    }
    if viewer.contact_conversation() {
        return Ok(false);
    }
    match ctx.get::<Thread>(owner.as_str())? {
        Some(owner) if !owner.contact_conversation() => super::sight::Viewer::thread(ctx, viewer)?.sees_other(ctx, &owner),
        _ => Ok(false),
    }
}

/// Whom a job the record took already is weighed as, once its turn to run
/// in a sandbox already running comes ([`taken_for`]).
enum TakenFor {
    /// The member's own job, started by his own hand: held by no wall.
    Member,
    /// Each of these threads, all of them.
    Threads {
        all: Vec<ThreadId>,
        /// Of them, who it was started by or asked for by, its caller: with
        /// none said, the one its end wakes, else the one it runs for.
        callers: Vec<ThreadId>,
    },
    /// Whoever asked for it cannot be told (fail closed).
    Unknown,
}

/// Whom `job` is weighed as: the thread it runs for, which reads what it
/// prints; the one that started it; the one its end wakes; and, for one
/// started as the member, the one that asked for it or whose turn it was
/// started on, as its `job.asked` (`asked`) says. The row alone does not
/// say those of a job whose end wakes nobody (`notify_on_end: false`),
/// which reads as the member's own: it is his only where its `job.asked`
/// is there and names nobody else.
fn taken_for(ctx: &Ctx, job: &Job, asked: Option<&Event>) -> R<TakenFor> {
    let by_member = matches!(job.by, Some(Actor::Member { .. }));
    let mut callers = Vec::new();
    if let Some(Actor::Thread { thread }) = &job.by {
        callers.push(thread.clone());
    }
    let mut asked_for = false;
    if let Some(ask) = asked.and_then(|event| event.detail.get("ask")) {
        let asker = match ask.as_str().and_then(|id| id.parse::<AskId>().ok()) {
            Some(ask) => asker_of(ctx, &ask)?,
            None => None,
        };
        let Some(asker) = asker else {
            return Ok(TakenFor::Unknown);
        };
        callers.push(asker);
        asked_for = true;
    }
    if let Some(turn_of) = asked.and_then(|event| event.detail.get(TURN_OF)) {
        let Some(thread) = turn_of.as_str().and_then(|id| id.parse::<ThreadId>().ok()) else {
            return Ok(TakenFor::Unknown);
        };
        callers.push(thread);
        asked_for = true;
    }
    if callers.is_empty() {
        callers.push(job.notify_thread.as_ref().unwrap_or(&job.thread).clone());
    }
    let mut all = vec![job.thread.clone()];
    for thread in job.notify_thread.iter().chain(&callers) {
        if !all.contains(thread) {
            all.push(thread.clone());
        }
    }
    Ok(match asked {
        _ if !by_member || job.notify_thread.is_some() || asked_for => TakenFor::Threads { all, callers },
        Some(_) => TakenFor::Member,
        None => TakenFor::Unknown,
    })
}

/// Why `job`, taken already and naming the sandbox `id`, may not run in it
/// on `on` now that its turn came, if it may not: weighed again here, as a
/// wall may have gone up while it waited, and for the sandboxes [`check_as`]
/// cannot tell are anyone's. Whose the sandbox is: every thread whose job
/// kept it, not destroyed ([`Job::keeps_sandbox`]); the one whose own cloud
/// sandbox it is (`bound`); and that of every other job the hub notes there
/// (`noted`, by id). Each thread the job is weighed as ([`taken_for`]) must
/// be one its owner may share it with ([`shared_with`]); an owner or a
/// thread that is gone, or an asker that cannot be told, refuses it. Never
/// for the member's own job. The words are one and the same for all of
/// them ([`kept_across_refusal`]).
pub(crate) fn taken_sandbox_refusal(ctx: &Ctx, job: &Job, asked: Option<&Event>, on: &SandboxProviderId, id: &str, bound: Option<&ThreadId>, noted: &[String]) -> R<Option<String>> {
    let threads = match taken_for(ctx, job, asked)? {
        TakenFor::Member => return Ok(None),
        TakenFor::Threads { all, .. } => all,
        TakenFor::Unknown => Vec::new(),
    };
    let refused = || Ok(Some(kept_across_refusal(id)));
    let mut owners: Vec<ThreadId> = bound.cloned().into_iter().collect();
    for keeper in ctx.list::<Job>(KEPT_SANDBOX, &[Sql::Text(id.to_owned())])? {
        if keeper.keeps_sandbox(on, id) {
            owners.push(keeper.thread);
        }
    }
    for other in noted.iter().filter(|other| other.as_str() != job.id.as_str()) {
        match ctx.get::<Job>(other)? {
            Some(other) => owners.push(other.thread),
            None => return refused(),
        }
    }
    if owners.is_empty() {
        return Ok(None);
    }
    if threads.is_empty() {
        return refused();
    }
    for thread in &threads {
        let Some(viewer) = ctx.get::<Thread>(thread.as_str())? else {
            return refused();
        };
        for owner in &owners {
            if !shared_with(ctx, &viewer, owner)? {
                return refused();
            }
        }
    }
    Ok(None)
}

/// What is left of the sandbox `id` jobs kept on `on`, as `job`, taken
/// already, is held to it: by the keepers its callers see
/// ([`keeper_reached`]), as they were weighed when it started, that every
/// thread it is weighed as ([`taken_for`]) may share the sandbox with
/// ([`keeper_shared_with`]); each keeper weighed for all of them at once,
/// so one across a wall from any counts for nothing. Told only where each
/// of them sees that keeper too: a Hive's sandbox bounds the job it starts
/// there for its worker, which is never told how long is left. The member's
/// own job is weighed as its thread alone, which reads what it prints. None
/// where one of them is gone, is a contact's conversation, or cannot be
/// told.
pub(crate) fn taken_time_left(ctx: &Ctx, job: &Job, asked: Option<&Event>, on: &SandboxProviderId, id: &str) -> R<Option<KeptTimeLeft>> {
    let (all, callers) = match taken_for(ctx, job, asked)? {
        TakenFor::Member => (vec![job.thread.clone()], vec![job.thread.clone()]),
        TakenFor::Threads { all, callers } => (all, callers),
        TakenFor::Unknown => return Ok(None),
    };
    // Each, and whether it is a caller.
    let mut rows = Vec::with_capacity(all.len());
    for thread in &all {
        match ctx.get::<Thread>(thread.as_str())? {
            Some(row) if !row.contact_conversation() => rows.push((row, callers.contains(thread))),
            _ => return Ok(None),
        }
    }
    let threads = rows.iter().map(|(row, caller)| Ok((row, KeeperSight::of(ctx, Some(row))?, *caller))).collect::<R<Vec<_>>>()?;
    let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
    most_left(ctx, &providers, Some(on), id, |keeper| {
        let mut told = true;
        for (thread, sight, caller) in &threads {
            if !keeper_shared_with(ctx, thread, keeper)? {
                return Ok(None);
            }
            if !sight.sees(ctx, keeper)? {
                if *caller {
                    return Ok(None);
                }
                told = false;
            }
        }
        Ok(Some(told))
    })
}

/// Why a yes to a job in the sandbox `id` is refused ([`kept_across`]), or
/// a job taken already once its turn came ([`taken_sandbox_refusal`]): the
/// thread that asked reads it, so it names nothing but the id it gave, and
/// says nothing of whose the sandbox is, or where.
pub fn kept_across_refusal(id: &str) -> String {
    format!("the sandbox `{id}` cannot be used by this thread")
}

/// The member's yes to `asker`'s job, weighed as he says it
/// (`setting::asked_rows_seen`): refused in a sandbox kept across a sealed
/// wall, as [`check_as`] refuses it again when the job starts, so the ask
/// closes with nothing started. Never weighed as the thread asks: a refusal
/// then would tell it the sandbox is there ([`sandbox_words`] says nothing
/// of it either).
pub(crate) fn approved_kept_seen(ctx: &Ctx, asker: &Thread, a: &JobStart) -> R<()> {
    let Some((sandbox, id)) = a.sandbox.as_ref().and_then(|s| s.sandbox.as_ref().map(|id| (s, id))) else {
        return Ok(());
    };
    let Some(target) = ctx.get::<Thread>(a.thread.as_str())? else {
        return ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, a.thread.as_str()) });
    };
    let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
    let kept = match &sandbox.provider {
        Some(_) => KeptProvider::None,
        None => resolve_kept_provider(ctx, Some(asker), &providers, id)?,
    };
    let on = kept_runs_on(&providers, sandbox, &kept, &super::reach::reaching(ctx, &target)?);
    if kept_across(ctx, Some(asker), &target, &on, id)? {
        return conflict(kept_across_refusal(id));
    }
    Ok(())
}

/// Why a job naming a place no machine of its thread's holds is refused:
/// a job without `sandbox` runs on its thread's own machine alone (the hub
/// sends it to the node or sandbox link that holds the thread), so a place
/// never moves it elsewhere. Said before anyone is asked, so an approval
/// never names a place the job would not run at.
pub const PLACE_IN_SANDBOX: &str = "A non-sandbox job runs only on its thread's own machine; this thread runs in a cloud sandbox, not at that place. Start a thread at that place (`thread_create` with `place`/`target`), leave out `place` (it runs in this sandbox), or run with `sandbox: {}` and no `place`.";
pub const PLACE_ELSEWHERE: &str = "A non-sandbox job runs only on its thread's own machine; this thread is at another place. Start a thread at that place (`thread_create` with `place`/`target`) instead.";
pub const PLACE_OTHER_MACHINE: &str = "A non-sandbox job runs only on its thread's own machine; this thread is on another machine than that place. Start a thread at that place (`thread_create` with `place`/`target`) instead.";
pub const PLACE_WITH_SANDBOX: &str = "`place` can't be set on a sandbox job: a sandbox job runs on a sandbox provider, not at a place";

/// A job's `place`, checked for [`check_as`]: never with `sandbox`; a place
/// there is (one walled off from a thread is not there for it, as
/// `setting` refuses it first); and, for a thread that runs somewhere, the
/// place it runs at: never one in a cloud sandbox, at another place, or on
/// another machine than the place's. A thread that has run nowhere yet is
/// taken, and the hub checks again where it runs when it sends the job
/// (`hub::jobs`). The place's name is never said.
fn check_place(ctx: &Ctx, a: &JobStart, thread: &Thread, target: Option<&ExecTarget>, place_id: &PlaceId) -> R<()> {
    if a.sandbox.is_some() {
        return invalid(PLACE_WITH_SANDBOX);
    }
    let Some(place) = ctx.get::<Place>(place_id.as_str())? else {
        return ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::Place, place_id.as_str()) });
    };
    if thread.sandbox_provider.is_some() || target.is_some_and(|t| t.kind() == TargetKind::Sandbox) {
        return conflict(PLACE_IN_SANDBOX);
    }
    if thread.place.as_ref().is_some_and(|p| p != place_id) || thread.pinned_place.as_ref().is_some_and(|p| p != place_id) {
        return conflict(PLACE_ELSEWHERE);
    }
    if let Some(place_node) = &place.node {
        let targeted_elsewhere = matches!(target, Some(ExecTarget::Node { node }) if node != place_node);
        if thread.node.as_ref().is_some_and(|n| n != place_node) || targeted_elsewhere {
            return conflict(PLACE_OTHER_MACHINE);
        }
    }
    Ok(())
}

/// Whether `caller`'s job in a sandbox runs without asking the member. It
/// runs on no machine of his, but it runs commands and sends a folder over
/// the network with the provider's key, so it runs unasked only when it
/// does no more than the caller could do itself: neither the caller nor the
/// thread it runs for is a contact's conversation; a Hive's job for another
/// thread is for one that does not only read; a caller that only reads runs
/// only its own job, in a new sandbox destroyed once it ends, that pulls
/// nothing back and is given no secret (a leased one is among `secrets`
/// too); the job makes a sandbox of its own and lets it be destroyed once
/// it ends, or keeps it bounded (`ttl_s` of eight hours at most, on
/// providers each known to end it then, or made by the hub for a screen it
/// goes with, [`kept_unbounded`]: one kept with none runs on, and bills,
/// until someone destroys it); or it runs in a sandbox a job kept that the
/// caller owns ([`owns_kept_sandbox`]), never one of another thread's or
/// project's; the folder it sends, and the one it brings files back to, are
/// ones it may send ([`folder_sent_for_target`]); and the caller's
/// approvals (its role's, else System > Approvals) ask nothing first
/// ([`asks_nothing_first`]). The job is the caller's own, or, for a
/// project's Hive, which decides such jobs for the threads under it, one of
/// a thread under it (one it answers for, `check`). Anything else is asked,
/// naming what the job would do.
///
/// None where it runs unasked, else the first thing that holds it, for the
/// thread that asks to read: one check for both, so what is said is what
/// held it. It names nothing but the caller's own: never whose a sandbox is
/// or where, another thread's folders, a provider or a compartment.
pub(crate) fn sandbox_unasked_reason(ctx: &Ctx, caller: &Thread, a: &JobStart, sandbox: &JobSandbox) -> R<Option<String>> {
    const CONTACTS: &str = "contact conversations require approval for sandbox jobs";
    const KEPT: &str = "reusing this kept sandbox requires approval (it must be owned by this thread and timeout_s must fit within its remaining lifetime)";
    let asked = |why: &str| Ok(Some(why.to_owned()));
    if caller.contact_conversation() {
        return asked(CONTACTS);
    }
    let Some(target) = ctx.get::<Thread>(a.thread.as_str())? else {
        return asked("target thread was not found");
    };
    if sandbox.keep {
        if let Some(why) = kept_unbounded(ctx, sandbox, &super::reach::reaching(ctx, &target)?)? {
            return asked(why);
        }
    }
    if let Some(id) = &sandbox.sandbox {
        if !owns_kept_sandbox(ctx, caller, sandbox, id)? {
            return asked(KEPT);
        }
        // Never unasked in a kept sandbox it would outlive (`check` refuses
        // it outright), on the provider it runs on.
        let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
        let on = match &sandbox.provider {
            Some(named) => Some(named.clone()),
            None => match resolve_kept_provider(ctx, Some(caller), &providers, id)? {
                KeptProvider::Found(provider) => Some(provider.id),
                _ => None,
            },
        };
        if outlives_kept(ctx, &providers, Some(caller), on.as_ref(), sandbox, id)?.is_some() {
            return asked(KEPT);
        }
    }
    if target.contact_conversation() {
        return asked(CONTACTS);
    }
    let own = a.thread == caller.id;
    if !own && !is_hive(ctx, caller)? {
        return asked("starting a sandbox job for another thread requires approval");
    }
    // A caller that only reads runs unasked no more than a throwaway of
    // its own: its own job, in a new sandbox destroyed once it ends, that
    // brings nothing back and is given no secret. A sandbox it keeps or
    // reuses, files it pulls, or a secret it is given, are asked; so is a
    // job it would run for another thread, even as a Hive.
    if super::ask::reads_only(ctx, &caller.id)? {
        if !own || !sandbox.destroys() || sandbox.pull.is_some() || !a.secrets.is_empty() {
            return asked("a read-only thread runs unasked only its own sandbox job, in a new sandbox it does not keep, with no pull and no secrets");
        }
    } else if !own && super::ask::reads_only(ctx, &target.id)? {
        return asked("read-only threads require approval for sandbox jobs");
    }
    if !upload_unasked(ctx, caller, &target, sandbox)? {
        return asked("uploading the requested folder is outside the folders this thread may send unasked");
    }
    // Files brought back are written on the thread's machine: unasked only
    // where the thread may write ([`pull_lands_unasked`]).
    if sandbox.pull.is_some() && !pull_lands_unasked(ctx, &target, sandbox)? {
        if !own {
            return asked("pull destination is outside the target thread's unasked write roots");
        }
        return Ok(Some(pull_asked_reason(ctx, &target, sandbox)?));
    }
    // And only where folder access lets it, as the hub weighs it again once
    // they land: a thread moved to a sandbox is no longer given the folder
    // it worked in on its machine.
    if !super::folder_access::lands_allowed(ctx, &target, sandbox)? {
        return asked(if own { "pull destination is outside the folders this thread is allowed on its machine" } else { "pull destination is outside the folders the target thread is allowed on its machine" });
    }
    if !asks_nothing_first(ctx, caller)? {
        return asked("this thread's approval policy requires asking before running sandbox jobs");
    }
    Ok(None)
}

/// Whether [`sandbox_unasked_reason`] finds nothing to ask for.
#[cfg(test)]
fn sandbox_unasked(ctx: &Ctx, caller: &Thread, a: &JobStart, sandbox: &JobSandbox) -> R<bool> {
    Ok(sandbox_unasked_reason(ctx, caller, a, sandbox)?.is_none())
}

/// Why `row`'s own job is asked for where its `pull` lands
/// ([`pull_lands_unasked`]): where that is, and the folders it could land in
/// unasked, each as the record names it (so `~/x` is seen beside a
/// `/Users/...` that is not taken for it). Said to `row` alone, of its own
/// folders.
fn pull_asked_reason(ctx: &Ctx, row: &Thread, sandbox: &JobSandbox) -> R<String> {
    let own = format!("~/.pill/node/threads/{}", row.id);
    let threads_dir = super::item::threads_dir_of(ctx, row)?;
    // Where its machine keeps it, when a pull there does land unasked.
    let own = match &threads_dir {
        Some(dir) => Some(format!("{}/{}", dir.trim_end_matches('/'), row.id)).filter(|there| pill_proto::own_thread_workspace_path_under(there, row.id.as_str(), Some(dir))).unwrap_or(own),
        None => own,
    };
    let own = said_path(&own);
    let to = said_path(sandbox.pull_to().unwrap_or("the thread's folder"));
    let works_in = row.folder.as_deref().map(said_path).filter(|folder| !folder.is_empty());
    let workspace = turn_workspace(ctx, row)?.map(|workspace| format!(", sandbox workspace `{}`", said_path(&workspace))).unwrap_or_default();
    let outside = format!("pull destination `{to}` is outside this thread's unasked write roots");
    if let Some(trusted) = super::folder_access::trusted_folder(ctx, row)? {
        return Ok(format!("{outside} (`{own}`, working folder `{}`{workspace})", said_path(&trusted)));
    }
    let works_in = match works_in {
        Some(works_in) => format!("working folder `{works_in}` is not a trusted write root"),
        None => "this thread has no registered working folder".to_owned(),
    };
    // Told where to land it instead only where that is asked nothing more.
    let instead = if asks_nothing_first(ctx, row)? { format!(" \u{2014} pass `pull.to: \"{own}\"` to land in this thread's own folder unasked") } else { String::new() };
    Ok(format!("{outside} (`{own}`{workspace}; {works_in}{instead})"))
}

/// A path as a reason says it, in backticks: on one line, with nothing that
/// would hide or reorder it ([`super::remote::odd_char`]) or end the
/// backticks early.
fn said_path(path: &str) -> String {
    path.trim().chars().filter(|c| !super::remote::odd_char(*c)).map(|c| if c == '`' { '\'' } else { c }).collect()
}

/// Whether the files a job of `target`'s brings back land, unasked, where
/// `target` may write, as a save of a file is held (`hub::file_write`):
/// its own folder in Pill's state, or the folder it works in when that is
/// one it was given ([`super::folder_access::trusted_folder`]); a folder inside either. Never
/// one it names itself or may only read (its task's paths, its items',
/// its project's shared folders): those are asked. A thread given no folder
/// that runs its turn in a cloud sandbox of its own may write the workspace
/// the hub recorded for that sandbox too ([`turn_workspace`]); a folder it
/// was given is never widened by it. The folder is `pull.to`, else the
/// folder sent, else the one it works in.
pub(crate) fn pull_lands_unasked(ctx: &Ctx, target: &Thread, sandbox: &JobSandbox) -> R<bool> {
    let workspace = turn_workspace(ctx, target)?;
    pull_lands_unasked_in(ctx, target, sandbox, workspace)
}

/// [`pull_lands_unasked`], with the sandbox workspace `target` may write
/// given: the one its turn runs in now, or one an ask to Hive kept from
/// such a turn ([`Ask::for_hive_sandbox`], `setting::hive_may_start`).
pub(crate) fn pull_lands_unasked_in(ctx: &Ctx, target: &Thread, sandbox: &JobSandbox, workspace: Option<String>) -> R<bool> {
    let trusted = super::folder_access::trusted_folder(ctx, target)?;
    Ok(match sandbox.pull_to() {
        Some(to) => {
            pill_proto::own_thread_workspace_path_under(to, target.id.as_str(), super::item::threads_dir_of(ctx, target)?.as_deref())
                || trusted.is_some_and(|folder| pill_proto::path_within(to, &[folder]))
                || workspace.is_some_and(|w| pill_proto::path_within(to, &[w]))
        }
        // The folder it works in: its own in Pill's state where it names
        // none, else one it was given.
        None => target.folder.as_deref().is_none_or(|f| f.trim().is_empty()) || trusted.is_some(),
    })
}

/// The workspace of the cloud sandbox `row`'s turn runs in now, when the
/// thread may write it as its own folder ([`turn_sandbox`]).
pub(crate) fn turn_workspace(ctx: &Ctx, row: &Thread) -> R<Option<String>> {
    Ok(turn_sandbox(ctx, row)?.map(|s| s.workspace))
}

/// Whether `row` may take a cloud sandbox's workspace as its own folder at
/// all: given no folder (one it was given is never widened), at no node or
/// place, and not a contact's conversation.
fn takes_sandbox_workspace(row: &Thread) -> bool {
    row.folder.as_deref().is_none_or(|f| f.trim().is_empty()) && row.node.is_none() && row.place.is_none() && !row.contact_conversation()
}

/// The cloud sandbox `row`'s turn runs in now, and its workspace, when the
/// thread may write that workspace as its own folder
/// ([`takes_sandbox_workspace`]), walked up its helper chain at most
/// [`HELPER_WALK_LIMIT`] deep (past that, none):
///
/// - a thread whose turn runs in a sandbox of a provider it may run in has
///   the workspace the hub recorded for that turn
///   (`Thread::turn_sandbox_workspace`, gone when the turn ends, unless its
///   harness still works there in the background, `Thread::holds_work`:
///   then once that work ends, or the thread sleeps or is archived); a turn
///   recorded with none, or with one that is not a folder a task may name,
///   has none, and a parent's never stands in for it;
/// - a helper its harness started in its parent's turn (`ParentAs::Helper`,
///   `helper_of_turn`) has a workspace only while that very turn of its
///   parent still runs, whether the hub recorded one for the helper's own
///   turn or not: trust ends when the parent's turn ends. Its parent is then
///   held to the same rules, and every recorded workspace on the way must
///   be the same sandbox's;
/// - a thread that helps no running turn (a root thread, or one started to
///   help with `thread_create`, `helper_of_turn` unset) has its own turn's,
///   whether its parent still runs or not.
///
/// Held again to a folder a task may name that is never a home, system
/// folder, volume, folder of secrets or one nothing is written to
/// ([`pill_proto::sandbox_workspace_ok`]).
pub(crate) fn turn_sandbox(ctx: &Ctx, row: &Thread) -> R<Option<HiveSandbox>> {
    let mut at = row.clone();
    let mut expected: Option<HiveSandbox> = None;
    for _ in 0..HELPER_WALK_LIMIT {
        if !takes_sandbox_workspace(&at) {
            return Ok(None);
        }
        if at.turn_in_sandbox {
            let found = match (&at.turn_sandbox_provider, at.turn_sandbox_workspace.as_deref()) {
                (Some(provider), Some(workspace)) => pill_proto::sandbox_workspace_ok(workspace).map(|workspace| HiveSandbox { provider: provider.clone(), workspace }),
                _ => None,
            };
            // Fail closed: a turn the hub recorded with no workspace, or a
            // bad one, is never given its parent's instead.
            let Some(found) = found else {
                return Ok(None);
            };
            if expected.as_ref().is_some_and(|exp| *exp != found) {
                return Ok(None);
            }
            expected = Some(found);
        }
        // A helper its harness started in its parent's turn has a workspace
        // only while that very turn runs.
        let Some(of_turn) = &at.helper_of_turn else {
            return Ok(if at.turn_in_sandbox { expected } else { None });
        };
        let Some(parent) = at.parent.as_ref().filter(|p| p.parent_as == ParentAs::Helper) else {
            return Ok(None);
        };
        let Some(up) = ctx.get::<Thread>(parent.thread.as_str())? else {
            return Ok(None);
        };
        if up.state != ThreadState::Running || up.turn.as_ref() != Some(of_turn) {
            return Ok(None);
        }
        at = up;
    }
    Ok(None)
}

/// Whether `row` may still run in a sandbox of `provider`: it may itself
/// ([`crate::hub::cloud_sandbox_providers`]), or, for a helper its harness
/// started, a parent it helps may, looked up at most [`HELPER_WALK_LIMIT`]
/// deep.
pub(crate) fn may_run_in(ctx: &Ctx, row: &Thread, provider: &SandboxProviderId) -> R<bool> {
    let mut at = row.clone();
    for _ in 0..HELPER_WALK_LIMIT {
        if crate::hub::cloud_sandbox_providers(ctx, &at)?.contains(provider) {
            return Ok(true);
        }
        let Some(parent) = at.parent.as_ref().filter(|p| p.parent_as == ParentAs::Helper) else {
            return Ok(false);
        };
        let Some(up) = ctx.get::<Thread>(parent.thread.as_str())? else {
            return Ok(false);
        };
        at = up;
    }
    Ok(false)
}

/// Why a sandbox a job keeps is not bounded, or none where it is: it is set
/// a time to live (`ttl_s`, eight hours at most, [`JobSandbox::check`]) and
/// every provider the job may run on is known to end its sandboxes when it
/// runs out ([`SandboxProvider::sets_ttl`]), so a failover never keeps one
/// unbounded. `reaching`: its thread's work, so a provider whose reach
/// leaves it out, which the job never runs on, never makes it asked. No
/// provider is named, and one out of reach reads as one that is not there.
///
/// One the hub makes for a screen and destroys with it
/// ([`pill_proto::Shown::ForScreen`]) needs its time to live alone, on a
/// built-in provider whose sandboxes have screens: that provider's stopping
/// it then, its files kept, is only for a hub that was not there to destroy
/// it. A custom plugin's is asked all the same.
fn kept_unbounded(ctx: &Ctx, sandbox: &JobSandbox, reaching: &Reaching) -> R<Option<&'static str>> {
    if !sandbox.ttl_s.is_some_and(|ttl| (1..=pill_proto::sandbox_jobs::SANDBOX_TTL_MOST_S).contains(&ttl)) {
        return Ok(Some("keeping a sandbox without a bounded ttl_s requires approval"));
    }
    let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
    let for_screen = ctx.shown == pill_proto::Shown::ForScreen;
    let ends = |p: &SandboxProvider| p.sets_ttl() || (for_screen && p.kind == pill_proto::SandboxKind::Integrated && p.effective_capabilities().screen);
    Ok(match pill_proto::sandbox_jobs::job_providers_for(&providers, sandbox, Some(reaching)) {
        Ok(found) if !found.is_empty() && found.iter().all(|p| ends(p)) => None,
        Ok(_) => Some("keeping a sandbox requires approval because an eligible sandbox provider does not enforce automatic ttl_s expiry"),
        Err(_) => Some("keeping a sandbox requires approval"),
    })
}

/// The jobs that made and kept the sandbox `id`, not destroyed and not past
/// the time to live they kept it for ([`Job::keeps_sandbox_at`]), on the
/// provider a job naming it runs on (`sandbox_jobs::job_provider`).
fn kept_sandbox_jobs(ctx: &Ctx, sandbox: &JobSandbox, id: &str) -> R<Vec<Job>> {
    let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
    let Ok(provider) = pill_proto::sandbox_jobs::job_provider(&providers, sandbox) else {
        return Ok(Vec::new());
    };
    let jobs = ctx.list::<Job>(KEPT_SANDBOX, &[Sql::Text(id.to_owned())])?;
    Ok(jobs.into_iter().filter(|job| job.keeps_sandbox_at(&provider.id, id, ctx.now)).collect())
}

/// The jobs whose kept sandbox is `?`, as a condition `ctx::list` reads.
pub(crate) const KEPT_SANDBOX: &str = "json_extract(body, '$.sandbox_id') = ?";

/// The jobs that made a screen's sandbox for the hub ([`Job::for_screen`]),
/// not said destroyed: read through the index on the sandboxes kept, never
/// every job.
pub(crate) const KEPT_FOR_SCREENS: &str = "json_extract(body, '$.sandbox_id') > '' AND json_extract(body, '$.for_screen') = 1 AND json_extract(body, '$.sandbox_destroyed') IS NOT 1";

/// Whether `caller` owns the sandbox `id` a job kept, to run in it again
/// unasked: a job of its own made and kept it, or a job of a thread in its
/// project that it sees did, as its project's Hive or as the thread that
/// took over the work that job was for ([`keeper_reached`]); it is not
/// destroyed, and on the provider the job names, else the one provider it
/// resolves to among those the caller owns it on
/// ([`resolve_kept_provider`]). Never another project's, nor one across a
/// sealed wall, nor one a job did not make (a thread's own cloud sandbox,
/// or any other the provider holds).
pub(crate) fn owns_kept_sandbox(ctx: &Ctx, caller: &Thread, sandbox: &JobSandbox, id: &str) -> R<bool> {
    // Named with no provider: owned only where it resolves to one alone
    // among those the caller owns; none, or several, is asked.
    if sandbox.provider.is_none() {
        let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
        return Ok(matches!(resolve_kept_provider(ctx, Some(caller), &providers, id)?, KeptProvider::Found(_)));
    }
    let sight = KeeperSight::of(ctx, Some(caller))?;
    for job in kept_sandbox_jobs(ctx, sandbox, id)? {
        if sight.sees(ctx, &job)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Which provider the sandbox `id` a job kept is on, for a job that names
/// it with no provider (`sandbox: <id>`, `provider` left out).
#[derive(Debug, Clone)]
pub(crate) enum KeptProvider {
    /// Kept, not destroyed, on this provider alone among those the caller
    /// owns it on.
    Found(Box<SandboxProvider>),
    /// Kept on this many providers the caller owns it on: it must name one.
    Ambiguous(usize),
    /// Kept on none the caller owns (or none at all).
    None,
}

/// The provider the sandbox `id` a job kept is on, among the workspace's
/// providers (any of them, heavy jobs or not), as `caller` may see it
/// ([`keeper_reached`]): a job of its own kept it, or a job of a thread in
/// its project that it sees (never a contact's conversation, never one
/// across a sealed wall) did, as its project's Hive or as the thread that
/// took over that job's work; a contact's conversation owns none. With no
/// caller (the member, or the hub), any
/// job's in the workspace. Not destroyed, whether the job that kept it
/// ended done or failed. Providers are counted once each.
pub(crate) fn resolve_kept_provider(ctx: &Ctx, caller: Option<&Thread>, providers: &[SandboxProvider], id: &str) -> R<KeptProvider> {
    if caller.is_some_and(Thread::contact_conversation) {
        return Ok(KeptProvider::None);
    }
    let sight = KeeperSight::of(ctx, caller)?;
    let mut found: Vec<&SandboxProvider> = Vec::new();
    for job in ctx.list::<Job>(KEPT_SANDBOX, &[Sql::Text(id.to_owned())])? {
        let Some(provider) = job.placement.as_ref().and_then(|on| providers.iter().find(|p| p.id == on.provider)) else {
            continue;
        };
        if !job.keeps_sandbox_at(&provider.id, id, ctx.now) || found.iter().any(|p| p.id == provider.id) {
            continue;
        }
        if sight.sees(ctx, &job)? {
            found.push(provider);
        }
    }
    Ok(match found.as_slice() {
        [] => KeptProvider::None,
        [one] => KeptProvider::Found(Box::new((*one).clone())),
        many => KeptProvider::Ambiguous(many.len()),
    })
}

/// What a thread took over from the threads before it: the past claims
/// on the items it holds now, live (its lease not run out at `now`; an
/// open item, or one put off until later, of its own project), so a
/// sandbox a job of one of them kept while it held such an item is the
/// thread's own too ([`keeper_reached`]). None for a thread outside
/// projects or a contact's conversation. Read once per weighing, from the
/// items it claims (`claim_thread`): the record's and the hub's
/// (`sandbox_destroy`, `sandbox_preview`) one rule.
#[derive(Clone, Debug, Default)]
pub struct Succession {
    taken: Vec<PastClaim>,
}

impl Succession {
    /// From `claimed`, the items `caller` claims (others are passed over).
    pub fn of(caller: &Thread, claimed: impl IntoIterator<Item = Item>, now: Millis) -> Succession {
        if caller.project.is_none() || caller.contact_conversation() {
            return Succession::default();
        }
        let taken = claimed
            .into_iter()
            .filter(|item| item.state.owed() && item.project == caller.project && item.claim.as_ref().is_some_and(|claim| claim.thread == caller.id && claim.lease_until >= now))
            .flat_map(|item| item.past_claims)
            .collect();
        Succession { taken }
    }

    /// Whether a job of `keeper`'s started at `kept_at` was for work taken
    /// over: `keeper` held one of these items then, its claim begun no
    /// later and ended no earlier. A claim that never said when it began
    /// (one from before that was kept) takes over nothing: asked.
    pub fn takes_over(&self, keeper: &ThreadId, kept_at: Millis) -> bool {
        self.taken.iter().any(|past| past.thread == *keeper && past.claimed_at.is_some_and(|began| began <= kept_at) && kept_at <= past.ended_at)
    }
}

/// Whether the thread `caller` owns the sandbox `job` kept, to run in it
/// again unasked, find its provider, be told its time left or that it was
/// destroyed, preview it or destroy it: its own job's; or a job of
/// `owner`'s (the job's thread, None when it is gone) in its own project,
/// neither a contact's conversation, as that project's Hive (`hive`) or as
/// the thread that took over the work the job was for (`succession`,
/// [`Succession::takes_over`]), and only where `caller` sees `owner`
/// (`sees`, asked last: across no sealed wall either way, and not one the
/// assistant holds from it). A thread of its project under a sealed parent
/// is across the wall, whoever's work it did; so is every other thread for
/// one that straddles a wall. The record's ([`owns_kept_sandbox`],
/// [`resolve_kept_provider`], [`kept_time_left`], `kept_destroyed`,
/// `kept_destroying`) and the hub's (`board::kept_sandbox_for`) one rule.
pub fn keeper_reached<E>(caller: &Thread, hive: bool, owner: Option<&Thread>, job: &Job, succession: &Succession, sees: impl FnOnce(&Thread) -> Result<bool, E>) -> Result<bool, E> {
    if job.thread == caller.id {
        return Ok(true);
    }
    let Some(owner) = owner else { return Ok(false) };
    if caller.contact_conversation() || owner.contact_conversation() || owner.project.is_none() || owner.project != caller.project {
        return Ok(false);
    }
    if !hive && !succession.takes_over(&owner.id, job.at) {
        return Ok(false);
    }
    sees(owner)
}

/// Whom a caller sees as the keepers of kept sandboxes, for one weighing:
/// with no caller (the member, or the hub), any job's; else
/// [`keeper_reached`], whether it is its project's Hive read once, and what
/// it took over ([`Succession`]) read only once a job neither its own nor
/// seen as Hive needs it. The one rule every read of a kept sandbox goes
/// by: whose it is ([`owns_kept_sandbox`]), where it is
/// ([`resolve_kept_provider`]), how long it has left ([`kept_time_left`],
/// [`taken_time_left`]), and whether it is gone ([`kept_destroyed`]) or
/// going ([`kept_destroying`]).
struct KeeperSight<'a> {
    me: Option<&'a Thread>,
    hive: bool,
    succession: std::cell::OnceCell<Succession>,
}

impl<'a> KeeperSight<'a> {
    fn of(ctx: &Ctx, caller: Option<&'a Thread>) -> R<KeeperSight<'a>> {
        let hive = match caller {
            Some(me) => is_hive(ctx, me)?,
            None => false,
        };
        Ok(KeeperSight { me: caller, hive, succession: std::cell::OnceCell::new() })
    }

    fn sees(&self, ctx: &Ctx, job: &Job) -> R<bool> {
        let Some(me) = self.me else { return Ok(true) };
        if job.thread == me.id {
            return Ok(true);
        }
        if !self.hive && self.succession.get().is_none() {
            let claimed = ctx.list::<Item>(crate::store::OWED_ITEMS_CLAIMED_BY, &[Sql::Text(me.id.to_string())])?;
            let _ = self.succession.set(Succession::of(me, claimed, ctx.now));
        }
        let none = Succession::default();
        let owner = ctx.get::<Thread>(job.thread.as_str())?;
        keeper_reached(me, self.hive, owner.as_ref(), job, self.succession.get().unwrap_or(&none), |owner| super::sight::Viewer::thread(ctx, me)?.sees_other(ctx, owner))
    }
}

/// The thread a command is weighed as: the thread sending it, or the one
/// it is applied as the member for ([`applied_for`]). None for the
/// member's own word, the hub's, or anyone else's.
pub(crate) fn acting_thread(ctx: &Ctx) -> R<Option<Thread>> {
    let id = match &ctx.actor {
        Actor::Thread { thread } => Some(thread),
        _ => applied_for(ctx),
    };
    match id {
        Some(id) => ctx.get::<Thread>(id.as_str()),
        None => Ok(None),
    }
}

/// The thread whose setting is applied now as the member: on his direct
/// word (`Ctx::directed`), or on the turn he started (`Ctx::in_turn`).
fn applied_for<'a>(ctx: &'a Ctx) -> Option<&'a ThreadId> {
    match &ctx.actor {
        Actor::Member { .. } => ctx.directed.as_ref().map(|(thread, _)| thread).or(ctx.in_turn.as_ref()),
        _ => None,
    }
}

/// [`resolve_kept_provider`] as the caller of the command being weighed:
///
/// - a job started on the member's yes to `approved`: the thread that
///   asked (the ask's thread, else the thread that raised it, as
///   `setting::hive_may_start` reads it), so it runs where its ask said;
///   one not there, an ask that names no thread, or one no longer there
///   resolves none;
/// - a thread's word, or one applied as the member for it, on his direct
///   word (`Ctx::directed`) or on the turn he started (`Ctx::in_turn`):
///   that thread ([`acting_thread`]);
/// - the member's own word (`Actor::Member`, for no thread): any job's in
///   the workspace;
/// - anyone else, the hub included, or a thread not there: none (fail
///   closed).
fn kept_provider_as(ctx: &Ctx, providers: &[SandboxProvider], id: &str, approved: Option<&AskId>) -> R<KeptProvider> {
    match kept_caller(ctx, approved)? {
        KeptCaller::Any => resolve_kept_provider(ctx, None, providers, id),
        KeptCaller::Thread(me) => resolve_kept_provider(ctx, Some(me.as_ref()), providers, id),
        KeptCaller::Nobody => Ok(KeptProvider::None),
    }
}

/// Whose view of the sandboxes jobs kept a command is weighed in
/// ([`kept_provider_as`]'s rules): any job's, one thread's, or none.
enum KeptCaller {
    /// The member's own word: any job's in the workspace.
    Any,
    /// A thread's: its own jobs', and those of the threads in its project
    /// it sees as their project's Hive or as the thread that took over
    /// their work ([`keeper_reached`]).
    Thread(Box<Thread>),
    /// Anyone else, the hub included, or a thread not there: none (fail
    /// closed).
    Nobody,
}

/// The caller a command is weighed as, for a sandbox a job kept, as
/// [`kept_provider_as`] says.
fn kept_caller(ctx: &Ctx, approved: Option<&AskId>) -> R<KeptCaller> {
    // Started on a yes: it runs where its ask said, and nowhere else. An
    // ask that names no thread asking (nor is there any more) never falls
    // through to whoever's word started it (Hive's, on the member's yes).
    if let Some(ask) = approved {
        let Some(asker) = asker_of(ctx, ask)? else {
            return Ok(KeptCaller::Nobody);
        };
        return Ok(match ctx.get::<Thread>(asker.as_str())? {
            Some(row) => KeptCaller::Thread(Box::new(row)),
            None => KeptCaller::Nobody,
        });
    }
    Ok(match &ctx.actor {
        Actor::Member { .. } if applied_for(ctx).is_none() => KeptCaller::Any,
        Actor::Thread { .. } | Actor::Member { .. } => match acting_thread(ctx)? {
            Some(me) => KeptCaller::Thread(Box::new(me)),
            None => KeptCaller::Nobody,
        },
        _ => KeptCaller::Nobody,
    })
}

/// The thread that asked `ask`: the ask's, else the thread that raised it.
/// None for an ask that names none, or one no longer there.
fn asker_of(ctx: &Ctx, ask: &AskId) -> R<Option<ThreadId>> {
    Ok(ctx.get::<Ask>(ask.as_str())?.and_then(|ask| {
        ask.thread.or(match ask.raised.by {
            Actor::Thread { thread } => Some(thread),
            _ => None,
        })
    }))
}

/// Whether `thread` is its project's Hive.
pub(crate) fn is_hive(ctx: &Ctx, thread: &Thread) -> R<bool> {
    let Some(project) = &thread.project else {
        return Ok(false);
    };
    match ctx.get::<Project>(project.as_str())? {
        Some(project) => crate::may::hive(ctx, &project, thread),
        None => Ok(false),
    }
}

/// Whether `thread`'s approvals (its role's, else System > Approvals) ask
/// nothing first.
pub(crate) fn asks_nothing_first(ctx: &Ctx, thread: &Thread) -> R<bool> {
    let role = crate::may::role_of(ctx, thread)?;
    let workspace = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.asks_first).unwrap_or_default();
    Ok(role.and_then(|r| r.asks_first).unwrap_or(workspace) == AsksFirst::Nothing)
}

/// Whether `caller` sends `folder` to a sandbox without asking. Its own
/// folder in Pill's state it always does. A thread of the owner's sends
/// any folder a task may name, as it reads any file on any node
/// (`files.read_from_node`, unrestricted); [`check`] refuses the rest (a
/// whole machine, home or system folder, a folder of keys or logins,
/// another thread's folder in Pill's state). A whole volume, or a folder
/// that holds a login named in several parts (`~/.codex`, `~/.config`),
/// is still asked ([`pill_proto::folder_sent_only_when_asked`]). That, and
/// anything a contact's conversation sends, goes unasked only when it is
/// one of its own folders ([`own_paths`]). Nor does anything unasked in the
/// folder its machine keeps its threads' folders in
/// ([`super::item::threads_dir_of`]) but its own and what its line gave it
/// there: another thread's is never its to send.
pub(crate) fn folder_sent_unasked(ctx: &Ctx, caller: &Thread, folder: &str) -> R<bool> {
    let threads_dir = super::item::threads_dir_of(ctx, caller)?;
    if pill_proto::own_thread_workspace_path_under(folder, caller.id.as_str(), threads_dir.as_deref()) {
        return Ok(true);
    }
    let own = own_paths(ctx, caller)?;
    if pill_proto::anothers_thread_folder(folder, caller.id.as_str(), threads_dir.as_deref(), &own) {
        return Ok(false);
    }
    let any_task_names = pill_proto::thread_workspace_named(folder).is_none() && pill_proto::task_paths_ok_for(&[folder.to_owned()], Some(caller.id.as_str())).is_ok();
    if !caller.contact_conversation() && any_task_names && !pill_proto::folder_sent_only_when_asked(folder) {
        return Ok(true);
    }
    Ok(pill_proto::path_within(folder, &own))
}

/// Whether `caller` sends `folder` to a sandbox without asking for a job of
/// `target`: one `caller` sends unasked ([`folder_sent_unasked`]), or, for
/// a job of another thread, one inside that thread's own folder in Pill's
/// state or its own paths ([`own_paths`]), as `check` lets it; never
/// another's. The folder is read on the target's machine, so where that one
/// keeps its threads' folders counts, wherever the caller runs.
///
/// On a machine where either is held to the folders it was allowed
/// (`FolderAccessMode::FineGrained`), only one of those, or either's own
/// folder in Pill's state ([`super::folder_access::leaves_unasked`]).
pub(crate) fn folder_sent_for_target(ctx: &Ctx, caller: &Thread, target: &Thread, folder: &str) -> R<bool> {
    if !super::folder_access::leaves_unasked(ctx, caller, target, folder)? {
        return Ok(false);
    }
    if target.id == caller.id {
        return folder_sent_unasked(ctx, caller, folder);
    }
    let there = super::item::threads_dir_of(ctx, target)?;
    let theirs = own_paths(ctx, target)?;
    if pill_proto::anothers_thread_folder(folder, target.id.as_str(), there.as_deref(), &theirs) && pill_proto::anothers_thread_folder(folder, caller.id.as_str(), there.as_deref(), &own_paths(ctx, caller)?) {
        return Ok(false);
    }
    Ok(folder_sent_unasked(ctx, caller, folder)? || pill_proto::own_thread_workspace_path_under(folder, target.id.as_str(), there.as_deref()) || pill_proto::path_within(folder, &theirs))
}

/// Whether what a sandbox job of `target`'s sends goes unasked: the folder
/// it names ([`folder_sent_for_target`]), else the one `target` works in,
/// which leaves a machine with folder access Fine-grained only as any other
/// does ([`super::folder_access::leaves_unasked`]).
pub(crate) fn upload_unasked(ctx: &Ctx, caller: &Thread, target: &Thread, sandbox: &JobSandbox) -> R<bool> {
    match folder_sent(target, sandbox) {
        Some(folder) if sandbox.folder.is_some() => folder_sent_for_target(ctx, caller, target, folder),
        Some(works_in) => super::folder_access::leaves_unasked(ctx, caller, target, works_in),
        None => Ok(true),
    }
}

/// The folder a sandbox job of `target`'s sends: the one it names, else the
/// one `target` works in. None: it sends none, or `target`'s own in Pill's
/// state, whose path the machine alone knows.
pub(crate) fn folder_sent<'a>(target: &'a Thread, sandbox: &'a JobSandbox) -> Option<&'a str> {
    if !sandbox.upload {
        return None;
    }
    sandbox.folder.as_deref().or_else(|| target.folder.as_deref().filter(|folder| !folder.trim().is_empty()))
}

/// The folder a sandbox job of `target`'s brings files back to: the one it
/// names ([`JobSandbox::pull_to`]), else the one `target` works in. None: it
/// brings nothing back, or to `target`'s own in Pill's state, whose path the
/// machine alone knows.
pub(crate) fn folder_landed_in<'a>(target: &'a Thread, sandbox: &'a JobSandbox) -> Option<&'a str> {
    sandbox.pull.as_ref()?;
    sandbox.pull_to().or(target.folder.as_deref()).filter(|folder| !folder.trim().is_empty())
}

/// Whose word starts a job of `target`'s: none where it is the member's own,
/// as he started it or said its yes himself, else the thread that asked for
/// it (`caller`: the one whose call it is, applied on his direct word or
/// not). The Hive's yes, or the owner's assistant's for him, is never his.
fn started_on_word_of(ctx: &Ctx, a: &JobStart, target: &Thread, caller: Option<&ThreadId>, approved: Option<&AskId>) -> R<Option<ThreadId>> {
    let asker = match approved.map(|ask| ctx.get::<Ask>(ask.as_str())).transpose()?.flatten() {
        Some(ask) if super::direct::said_himself(&ask, a).is_some() => None,
        Some(ask) => Some(ask.asked_by().cloned()),
        None if caller.is_none() && matches!(ctx.actor, Actor::Member { .. }) && ctx.acting_for.is_none() => None,
        None => Some(caller.cloned()),
    };
    Ok(asker.map(|asker| asker.unwrap_or_else(|| target.id.clone())))
}

/// A thread's own folders, which it sends without asking whatever they
/// are (a whole volume or a folder of logins the member gave it), and the
/// only ones a contact's conversation sends unasked: the one it works in, its
/// task's paths (which hold every item's it has claimed: a claim gives the
/// thread the item's paths to keep, `item::task_reaches`, so they outlive
/// the item), those of the open items it holds a claim on, and what its
/// project sends with its work. Any a task may not name is left out.
fn own_paths(ctx: &Ctx, thread: &Thread) -> R<Vec<String>> {
    // The folder it works in may be its own in Pill's state
    // (`~/.pill/node/threads/<thread>`); its task's paths may hold a folder
    // there its line gave it, never another's (`item::held_paths`).
    let mut paths: Vec<String> = pill_proto::task_paths_kept_for(thread.folder.as_slice(), Some(thread.id.as_str()));
    paths.extend(super::item::held_paths(ctx, thread)?);
    // Only the items it claims, by the index on their holder.
    for item in ctx.list::<Item>("claim_thread = ?", &[Sql::Text(thread.id.to_string())])? {
        if item.state.owed() && item.claim.as_ref().is_some_and(|claim| claim.thread == thread.id) {
            paths.extend(pill_proto::task_paths_kept(&item.paths));
        }
    }
    if let Some(project) = &thread.project {
        if let Some(project) = ctx.get::<Project>(project.as_str())? {
            // A folder bound to another machine is not one of its own where
            // it runs; a thread on no machine (a cloud sandbox) keeps each.
            paths.extend(pill_proto::sent_folder_paths_on_node(&project.settings.sent.folders, thread.node.as_ref()));
        }
    }
    Ok(paths)
}

/// What the member is told of the secrets a job is given, if any: each
/// variable with the kept secret it is set from, by name alone.
pub(crate) fn secrets_words(secrets: &std::collections::BTreeMap<String, String>) -> Option<String> {
    if secrets.is_empty() {
        return None;
    }
    let each: Vec<String> = secrets.iter().map(|(env, name)| if env == name { format!("`{env}`") } else { format!("`{env}` from `{name}`") }).collect();
    Some(format!("Given kept secrets as {}", each.join(", ")))
}

/// What the member is asked of a sandbox job, line by line: where it runs
/// (each provider it may fail over to, in order), what it sends, what
/// becomes of the sandbox, and how long it may run. One it keeps says which
/// of those providers are not known to destroy it when its time to live
/// runs out (why a bounded one is asked, [`kept_unbounded`]), and which give
/// no address to preview it at. `reaching`: its thread's work, so only a
/// provider whose reach covers it is named (as the hub runs it,
/// `sandbox_jobs::job_providers_for`); none names any.
pub(crate) fn sandbox_words(ctx: &Ctx, sandbox: &JobSandbox, reaching: Option<&Reaching>) -> R<Vec<String>> {
    let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
    // A sandbox a job kept, named with no provider: the one it was kept on,
    // as the caller may see it alone (its own, or its project's for its
    // Hive; anyone's for the member), never another's provider named to it.
    // The hub's word names none: as asked, as before ([`kept_provider_as`]).
    let kept = match (&sandbox.sandbox, &sandbox.provider) {
        (Some(id), None) => kept_provider_as(ctx, &providers, id, None)?,
        _ => KeptProvider::None,
    };
    // Empty where none may be named: one out of reach, or none it runs on.
    let on: Vec<&SandboxProvider> = match &kept {
        KeptProvider::Found(provider) if pill_proto::targets::provider_covers(reaching, provider) => vec![provider.as_ref()],
        KeptProvider::Found(_) => Vec::new(),
        _ => pill_proto::sandbox_jobs::job_providers_for(&providers, sandbox, reaching).unwrap_or_default(),
    };
    let names_of = |which: fn(&SandboxProvider) -> bool| on.iter().filter(|p| which(p)).map(|p| p.name.as_str()).collect::<Vec<_>>();
    let mut lines = vec![match (&sandbox.sandbox, names_of(|_| true).as_slice()) {
        (Some(id), []) => format!("Runs in the sandbox {id}, already running"),
        (Some(id), [on, ..]) => format!("Runs in the {on} sandbox {id}, already running"),
        (None, []) => "Runs in a new sandbox".into(),
        (None, [on]) => format!("Runs in a new {on} sandbox"),
        (None, [on, rest @ ..]) => format!("Runs in a new {on} sandbox (or {} if unavailable)", rest.join(", ")),
    }];
    if let Some(from) = &sandbox.from {
        lines.push(format!("Starts from the warm base {from}"));
    }
    lines.push(match (sandbox.upload, sandbox.folder.as_deref()) {
        (false, _) => "Sends no folder".into(),
        (true, Some(folder)) => format!("Sends {folder}"),
        (true, None) => "Sends the thread's folder".into(),
    });
    if let Some(pull) = &sandbox.pull {
        let to = sandbox.pull_to().unwrap_or("the thread's folder");
        lines.push(format!("Brings back to {to}: {}", pulled_words(&pull.paths)));
    }
    if sandbox.sandbox.is_none() {
        let mut after = match (sandbox.keep, sandbox.ttl_s) {
            (true, Some(ttl)) => format!("Keeps the sandbox afterwards, for up to {} from when it is made", spoken_ttl(ttl)),
            (true, None) => "Keeps the sandbox afterwards: it runs until it is destroyed, unless its provider ends it".into(),
            (false, _) => "Destroys the sandbox afterwards".to_owned(),
        };
        // On the one line: an ask shows it whole, as what becomes of it.
        if sandbox.keep {
            let unending = if sandbox.ttl_s.is_some() { names_of(|p| !p.sets_ttl()) } else { Vec::new() };
            for (what, names) in [("Not known to destroy it then", unending), ("No previews on", names_of(|p| !p.supports_threads()))] {
                if !names.is_empty() {
                    after.push_str(&format!(". {what}: {}", names.join(", ")));
                }
            }
        }
        lines.push(after);
        if sandbox.keep && sandbox.snapshots == Some(false) {
            lines.push("Background snapshots off (stopping erases the sandbox)".into());
        }
    }
    let minutes = sandbox.timeout().div_ceil(60);
    lines.push(format!("Stops after {minutes} minute{}", if minutes == 1 { "" } else { "s" }));
    Ok(lines)
}

/// The paths a pull names, as the member reads them: each quoted, on one
/// line, and no more than [`PULLED_WORDS_MOST`] characters of them, with
/// how many more there are.
fn pulled_words(paths: &[String]) -> String {
    let mut said = String::new();
    let mut shown = 0;
    for path in paths {
        let quoted = format!("\"{}\"", path.chars().filter(|c| !c.is_control()).take(PULLED_WORDS_MOST).collect::<String>().replace('\\', "\\\\").replace('"', "\\\""));
        if shown > 0 && said.chars().count() + quoted.chars().count() + 2 > PULLED_WORDS_MOST {
            break;
        }
        if shown > 0 {
            said.push_str(", ");
        }
        said.push_str(&quoted);
        shown += 1;
    }
    match paths.len() - shown {
        0 => said,
        more => format!("{said} and {more} more"),
    }
}

/// The most characters of pulled paths the member is shown.
const PULLED_WORDS_MOST: usize = 200;

/// A time to live as the member reads it: whole hours, else minutes.
fn spoken_ttl(seconds: u32) -> String {
    let plural = |n: u32, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    if seconds.is_multiple_of(3_600) { plural(seconds / 3_600, "hour") } else { plural(seconds.div_ceil(60), "minute") }
}

/// A job started as the caller: a routine's run's when the caller's doing
/// is (`routine::routine_mark`), or, sent again as the member on his yes
/// (`setting-approved:<ask>:<part>`), when the ask it answers was raised
/// on such a run's doing (`setting::member_approved_job_routine`).
pub(crate) fn start(ctx: &mut Ctx, a: &JobStart) -> R<Output> {
    let approved = match (&ctx.actor, &ctx.acting_for, &ctx.cause) {
        (Actor::Member { .. }, None, Cause::Command { id }) => {
            let id = id.clone();
            super::setting::member_approved_job_routine(ctx, &id, a)?
        }
        _ => None,
    };
    // Sent by the member himself, that is: a job a thread asked for and he said
    // yes to, or one a thread starts on his word, is the thread's own, held to
    // its walls (`remote::exec_walls`).
    if approved.is_none() && ctx.directed.is_none() && ctx.in_turn.is_none() {
        owners_machine(ctx, a)?;
    }
    let from_routine = super::routine::routine_mark(ctx, &ctx.actor.clone())?.or(approved.as_ref().and_then(|(_, routine)| routine.clone()));
    start_with(ctx, a, None, approved.map(|(ask, _)| ask), from_routine)
}

/// Refuses a job a member who is no owner starts himself, where it runs on a
/// machine, or sends a folder from one or brings files back to one: a shell
/// there is the owner's alone, as a terminal and the machine's files are.
/// Weighed by what the job asks for, never by where its thread is now: it may
/// wait for its turn while the thread moves.
fn owners_machine(ctx: &Ctx, a: &JobStart) -> R<()> {
    if matches!(ctx.actor, Actor::Member { .. }) && a.sandbox.as_ref().is_none_or(JobSandbox::on_machine) {
        ctx.owner("job.start", "runs a command on a machine, sends its files to a cloud sandbox or brings files back to it")?;
    }
    Ok(())
}

/// [`start`], under `minted` when the record minted the job's id and
/// checked it free already: a job Hive said yes to, started as that Hive
/// thread (`setting::hive_approved_job`), whose own `Ctx::new_id` would
/// refuse an id it names. Else under the caller's id or a fresh one.
/// `approved` is the ask whose yes starts it, and `from_routine` the
/// routine whose run it is (invariant 9), settled by the caller: kept on
/// the job and said on its `job.asked`, never read again from the turn the
/// thread it is started as is on now.
pub(crate) fn start_with(ctx: &mut Ctx, a: &JobStart, minted: Option<JobId>, approved: Option<AskId>, from_routine: Option<RoutineId>) -> R<Output> {
    // Weighed first: the walls below would tell the hub's local key to turn a
    // machine's remote commands on, which is a paired device's to do too.
    if let Some(thread) = ctx.get::<Thread>(a.thread.as_str())? {
        super::direct::job_held(ctx, a, &thread)?;
    }
    let (thread, remote) = check_as(ctx, a, approved.as_ref())?;
    let command = a.command.trim();
    // A sandbox a job kept, named with no provider, is pinned to the one it
    // resolves to, as [`check_as`] weighed it (its reach covering the
    // thread's work), so the hub runs it there, weighing that reach again
    // (`sandbox_jobs::job_providers_for`), and its `job.asked` says so.
    let mut sandbox = a.sandbox.clone();
    if let Some(sbx) = sandbox.as_mut().filter(|s| s.provider.is_none()) {
        if let Some(id) = sbx.sandbox.clone() {
            let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
            if let KeptProvider::Found(provider) = kept_provider_as(ctx, &providers, &id, approved.as_ref())? {
                sbx.provider = Some(provider.id);
            }
        }
    }
    // Who its end wakes, once: by default a thread's own job (its caller)
    // and one started on a yes (the thread that asked), never a member's
    // Play or terminal; `notify_on_end` says otherwise either way.
    let asker = match &approved {
        Some(ask) => ctx.get::<Ask>(ask.as_str())?.and_then(|ask| ask.thread),
        None => None,
    };
    // A thread's setting applied as the member on his direct word
    // (`setting::by_thread`): the thread is its caller, as its own job's.
    let directing = match &ctx.actor {
        Actor::Member { .. } => ctx.directed.clone(),
        _ => None,
    };
    let caller = match &ctx.actor {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => directing.as_ref().map(|(thread, _)| thread.clone()),
    };
    // Whose word lets its folder off a machine, and the folder its files
    // come back to where that word is the member's own: never for what is
    // applied as him on a thread's turn.
    let asked_by = started_on_word_of(ctx, a, &thread, caller.as_ref().or(ctx.in_turn.as_ref()), approved.as_ref())?;
    let folder_in = a.sandbox.as_ref().filter(|_| asked_by.is_none()).and_then(|sandbox| folder_landed_in(&thread, sandbox)).map(str::to_owned);
    let folder_out = a.sandbox.as_ref().and_then(|sandbox| folder_sent(&thread, sandbox)).map(|folder| FolderOut { folder: folder.to_owned(), asker: asked_by });
    let notify_on_end = a.notify_on_end.unwrap_or(caller.is_some() || approved.is_some());
    // Who would be told of it: whoever started it or asked for it.
    let starter = asker.or(caller).unwrap_or_else(|| thread.id.clone());
    let notify_thread = notify_on_end.then(|| starter.clone());
    let place = kept_place(a, &thread);
    // The machine it runs on when that is not the thread's own.
    let node = remote.as_ref().map(|n| n.id.clone());
    let folder = kept_folder(a);
    // The hub's own word as it starts one, never read from what was sent; one
    // a yes starts later was asked for, and is the member's to have kept.
    let for_screen = ctx.shown == pill_proto::Shown::ForScreen && approved.is_none() && sandbox.as_ref().is_some_and(|s| s.keep);
    // A thread's blind retry of the job it just started: that job comes
    // back, and nothing is written or told again.
    if minted.is_none() && approved.is_none() {
        if let Some(job) = blind_retry_match(ctx, a, &thread, node.as_ref(), sandbox.as_ref(), from_routine.as_ref(), for_screen)? {
            return Ok(created(&job));
        }
    }
    let id: JobId = match minted {
        Some(id) => id,
        None => ctx.new_id(RowKind::Job, &a.id)?,
    };
    // The member's word the starting turn acts on, told back with the
    // job's end to the thread its end wakes alone (`notify_thread`: the
    // thread that started it, or asked for it), never one only watching
    // it; never a routine's run's. A thread's job whose end wakes nobody
    // keeps it too, told to none: it is what its high priority goes by
    // (`hub::jobs`), whoever is woken. One that asks him first, or only
    // reads, has none to keep ([`super::direct::effective_direct_auth`]).
    // A job a yes started carries what that yes said alone
    // ([`super::direct::of_approved_job`]): the member's word only when he
    // said it himself, never the word of the turn starting it (the Hive's,
    // on his message, or his assistant's yes finished as him).
    let directed_by = match (&from_routine, &approved, &ctx.actor) {
        (Some(_), _, _) => None,
        (None, Some(ask), _) => super::direct::of_approved_job(ctx, ask, a, &starter)?,
        (None, None, Actor::Thread { thread: by }) => match ctx.get::<Thread>(by.as_str())? {
            Some(row) => super::direct::effective_direct_auth(ctx, &row)?,
            None => None,
        },
        (None, None, Actor::Member { member }) => match directing {
            Some((_, auth)) => Some(auth),
            // His own (`by` says so), waking nobody: no word to tell back.
            None if notify_thread.is_none() => None,
            None => super::direct::of_message(&thread, &Actor::Member { member: member.clone() }, ctx.local_key),
        },
        _ => None,
    };
    let mut job = Job {
        id: id.clone(),
        thread: thread.id.clone(),
        command: command.to_owned(),
        place,
        sandbox,
        node,
        folder,
        run_next: None,
        folder_out,
        folder_in,
        placement: None,
        secrets: a.secrets.clone(),
        secret_ask: a.secret_ask.clone(),
        state: JobState::Queued,
        exit_code: None,
        log: None,
        produced: Vec::new(),
        by: Some(ctx.actor.clone()),
        local_key: super::direct::by_local_key(ctx)?,
        at: ctx.now,
        started: None,
        ended: None,
        from_routine: from_routine.clone(),
        notify_on_end,
        notify_thread,
        output_bytes: 0,
        output_tail: None,
        notified_threads: Vec::new(),
        self_stopped: false,
        stopped_by: None,
        stopped_by_routine: None,
        sandbox_id: None,
        sandbox_destroyed: false,
        sandbox_destroying: None,
        for_screen,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        directed_by,
    };
    ctx.put(&mut job)?;
    // What it runs, as a thread reading the job is told it (the hub's
    // `scrub_job`): the command with the user part of every address and
    // every link's key in it cut, and never the secrets it is given, not
    // even by name. The
    // event's detail reaches the routines it sets off (`on: job.asked`),
    // whose turns are told it word for word.
    let mut detail = json!({ "thread": thread.id, "command": pill_proto::link_tokens::redact(&job.command), "sandbox": job.sandbox });
    // Who asked for it, only where the job's own thread sees them: the
    // event's detail reaches the routines it sets off (`on: job.asked`),
    // which may stand behind a wall from the asker (a Home thread over a
    // sealed project's worker, which the start's own sight check refuses
    // today: this holds should another way in ever let one through). The
    // row (`by`, scrubbed as it is read) and the event's actor keep it.
    if actor_visible_to_job(ctx, &job, &ctx.actor)? {
        detail["by"] = json!(ctx.actor);
    }
    if let Some(node) = &job.node {
        detail["node"] = json!(node);
    }
    if let Some(folder) = &job.folder {
        detail["folder"] = json!(folder);
    }
    // Whose doing it is, settled as it starts: a routine's run's says so,
    // so it never sets a routine off whoever started it (invariant 9); one
    // started on a yes names the ask.
    if let Some(routine) = &from_routine {
        detail["routine"] = json!(routine);
    }
    if let Some(ask) = &approved {
        detail["ask"] = json!(ask);
    }
    // Started as the member on a thread's turn, and its end does not wake
    // that thread: the row reads as the member's own, so this says whose
    // turn it was, for the walls held to again when it runs ([`taken_for`]).
    // The thread named only where the job's own sees it, as `by` is; else
    // null, which is still not the member's own.
    if let Some(thread) = applied_for(ctx).filter(|thread| job.notify_thread.as_ref() != Some(*thread)).cloned() {
        let named = actor_visible_to_job(ctx, &job, &Actor::Thread { thread: thread.clone() })?;
        detail[TURN_OF] = if named { json!(thread) } else { serde_json::Value::Null };
    }
    ctx.emit(EventKind::JobAsked, ctx::row_ref(&job), detail);
    // The job this pushes out of the thread's newest the devices hold is
    // written again, so a device catching up is told it is gone.
    for mut older in ctx.list::<Job>(&pushed_out(), &[Sql::Text(thread.id.to_string())])? {
        ctx.put(&mut older)?;
    }
    Ok(created(&job))
}

/// The field of a `job.asked` naming the thread on whose turn a job was
/// started as the member ([`taken_for`]).
const TURN_OF: &str = "turn_of";

/// The place a job of `thread`'s is kept with: the one it names, else the
/// one its thread is pinned to, else at.
fn kept_place(a: &JobStart, thread: &Thread) -> Option<PlaceId> {
    a.place.clone().or_else(|| thread.pinned_place.clone()).or_else(|| thread.place.clone())
}

/// The folder a job is kept with, when it names one.
fn kept_folder(a: &JobStart) -> Option<String> {
    a.folder.as_deref().map(str::trim).map(str::to_owned)
}

/// The job a thread's `job_start` is a blind retry of (its call timed out
/// while the record kept the job): the very same one the calling thread
/// itself started within `THREAD_RETRY_DEDUP_WINDOW_MS`, still queued or
/// running. It only reads: it starts, asks and allows nothing, so whoever
/// calls it has weighed every wall first ([`check_as`]). None for anyone
/// but a thread, and for a job given an id. `node`, `sandbox`,
/// `from_routine` and `for_screen` are what the job would be kept with: the
/// machine a remote command runs on, a kept sandbox pinned to its provider,
/// the routine whose run starts it, and whether the hub makes it for a
/// screen.
pub(super) fn blind_retry_match(ctx: &Ctx, a: &JobStart, thread: &Thread, node: Option<&NodeId>, sandbox: Option<&JobSandbox>, from_routine: Option<&RoutineId>, for_screen: bool) -> R<Option<Job>> {
    let Actor::Thread { thread: caller } = &ctx.actor else { return Ok(None) };
    if a.id.is_some() {
        return Ok(None);
    }
    let command = a.command.trim();
    let (place, folder) = (kept_place(a, thread), kept_folder(a));
    // A thread's own job wakes its caller, unless it says not to.
    let notify_on_end = a.notify_on_end.unwrap_or(true);
    let notify_thread = notify_on_end.then_some(caller);
    let same = |job: &Job| {
        matches!(job.state, JobState::Queued | JobState::Running)
            // One its own thread stopped is ending: started again, it is a
            // new run, never the dying one (its stop wakes nobody).
            && !job.self_stopped
            && job.by.as_ref() == Some(&ctx.actor)
            && job.thread == thread.id
            && job.command == command
            && job.place == place
            && job.sandbox.as_ref() == sandbox
            && job.node.as_ref() == node
            && job.folder == folder
            && job.secrets == a.secrets
            && job.secret_ask == a.secret_ask
            && job.notify_on_end == notify_on_end
            && job.notify_thread.as_ref() == notify_thread
            && job.from_routine.as_ref() == from_routine
            && job.for_screen == for_screen
    };
    Ok(recent_jobs(ctx, &thread.id)?.into_iter().find(same))
}

/// How long after a thread starts a job the very same job started again
/// by it is taken for a retry of the first: twice the 30 s a call waits
/// before it times out, and short, so a run started again on purpose
/// after a quick fix is not taken for one.
const THREAD_RETRY_DEDUP_WINDOW_MS: Millis = 60_000;

/// A thread's jobs started within `THREAD_RETRY_DEDUP_WINDOW_MS`, newest
/// first, read through `schema::JOB_THREAD_AT`'s index.
fn recent_jobs(ctx: &Ctx, thread: &ThreadId) -> R<Vec<Job>> {
    let mut jobs = ctx.list::<Job>(
        "json_extract(body, '$.thread') = ? AND json_extract(body, '$.at') >= ? AND json_extract(body, '$.at') <= ?",
        &[Sql::Text(thread.as_str().to_owned()), Sql::Integer(ctx.now - THREAD_RETRY_DEDUP_WINDOW_MS), Sql::Integer(ctx.now)],
    )?;
    jobs.sort_by(|x, y| (y.at, y.id.as_str()).cmp(&(x.at, x.id.as_str())));
    Ok(jobs)
}

/// The job a thread's new one pushes out of the newest the devices hold,
/// as a condition `ctx::list` reads: through `schema::JOB_THREAD_AT`'s
/// index, written exactly as it is, read in its order from the newest.
pub(crate) fn pushed_out() -> String {
    format!(
        "id = (SELECT id FROM r_job WHERE gone = 0 AND json_extract(body, '$.thread') = ? \
         ORDER BY json_extract(body, '$.at') DESC, id DESC LIMIT 1 OFFSET {JOBS_HELD})"
    )
}

/// Why a routine, a View or an outside caller may not stop a job.
const STOP_REFUSED: &str = "only the member, the hub, the job's thread, or a thread over it may stop a job";

pub(crate) fn stop(ctx: &mut Ctx, a: &OnJob) -> R<Output> {
    // Only the member, the hub or a thread stops a job: a routine (its run
    // may not, `routine::may_act`), a View or an outside caller never,
    // refused before the job is read, so the answer is the same whether
    // it is there or not.
    if matches!(&ctx.actor, Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. }) {
        return not_allowed(STOP_REFUSED);
    }
    let mut job: Job = ctx.need(a.job.as_str())?;
    // A thread stops its own jobs, those of a thread under it, or as its
    // project's Hive its project's; another's only where it sees that
    // thread (across no sealed wall either way, nor one the assistant holds
    // from it), which answering for it does not say. Any other, there or
    // not, ended or not, is no job at all: the answer says nothing of it.
    match &ctx.actor {
        Actor::Member { .. } | Actor::Hub => {}
        Actor::Thread { thread: caller } => {
            let (me, target) = (ctx.get::<Thread>(caller.as_str())?, ctx.get::<Thread>(job.thread.as_str())?);
            let stops = match (&me, &target) {
                (Some(me), Some(target)) => super::sight::Viewer::thread(ctx, me)?.sees_other(ctx, target)? && super::registry::answers_for(ctx, target)?,
                _ => false,
            };
            if !stops {
                return ctx::no(Rejected::NotFound { row: RowRef::new(RowKind::Job, a.job.as_str()) });
            }
        }
        Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => {
            return not_allowed(STOP_REFUSED);
        }
    }
    if job.state.ended() {
        return Ok(Output::Skipped { reason: "the job has ended".into() });
    }
    // The thread its end would wake, stopping it itself, knows its stop.
    // Not started yet, the stop is its end: it is counted told at once.
    // Running, the stop may reach its node after it ended on its own: it
    // is marked as the stopper (`self_stopped`). An end that is that stop
    // (`Stopped`) then never wakes it on its own nor counts it told, so a
    // wake it set on the job itself still tells it; an end that came first
    // is told as any end is (`job_ended_reached`). Anyone else's stop (the
    // member's, Hive's, a thread over it) still wakes it.
    let stopped_by_its_own = ctx.actor.thread().filter(|me| job.notify_thread.as_ref() == Some(*me)).cloned();
    // Not started yet: it never will. Running: the hub stops it on its
    // node, and the node's word ends it.
    if job.state == JobState::Queued {
        if let Some(me) = stopped_by_its_own {
            if !job.notified_threads.contains(&me) {
                job.notified_threads.push(me);
            }
        }
        job.state = JobState::Stopped;
        job.ended = Some(ctx.now);
        job.stopped_by = Some(ctx.actor.clone());
        job.stopped_by_routine = super::routine::routine_mark(ctx, &ctx.actor)?;
        job.log = Some(stop_reason(ctx, "stopped before it started", &job)?);
        cut_ended(&mut job);
        ctx.put(&mut job)?;
        let detail = ended_detail(ctx, &job)?;
        ctx.emit(EventKind::JobEnded, ctx::row_ref(&job), detail);
    } else {
        // Running: who asked first is who stopped it, told with its end
        // (`Stopped`); a later stop while the first is on its way leaves it.
        // Whether that stop is a routine's run's doing is settled now, as
        // the job's own `from_routine` is as it starts: its end comes later,
        // written as the hub, when the stopper may be on another turn.
        let mut changed = false;
        if job.stopped_by.is_none() {
            job.stopped_by = Some(ctx.actor.clone());
            job.stopped_by_routine = super::routine::routine_mark(ctx, &ctx.actor)?;
            changed = true;
        }
        if stopped_by_its_own.is_some() && !job.self_stopped {
            job.self_stopped = true;
            changed = true;
        }
        if changed {
            ctx.put(&mut job)?;
        }
    }
    Ok(Output::Done)
}

/// The most characters a job's `log` keeps.
const JOB_LOG_MOST: usize = 500;

/// The most characters of a stopping thread's handle a stop's reason names.
const STOPPER_HANDLE_MOST: usize = 64;

/// Why a job stopped, in words, naming who stopped it (`stopped_by`) after
/// `base`: `"Stopped by thread thr_… (hive-x1)"`, so a thread its end wakes
/// never mistakes another's stop for its sandbox or node failing. A stop
/// with no recorded caller is `base` alone. At most [`JOB_LOG_MOST`]
/// characters, as `log` keeps.
///
/// Whoever reads the job's `log` (its end's wake, `job_output`, its row)
/// is held only to seeing the job's own thread, while a thread over it may
/// stand across a sealed wall or be a conversation held from it: a thread
/// or routine is named only when the job's thread sees it, else in neutral
/// words ("a thread over it", "a routine"). A job whose thread is gone
/// names neither (it fails closed). "Its own thread" is said only when the
/// thread its end wakes is that thread too; else that thread is named.
fn stop_reason(ctx: &Ctx, base: &str, job: &Job) -> R<String> {
    let Some(by) = &job.stopped_by else {
        return Ok(base.to_owned());
    };
    let seen = actor_visible_to_job(ctx, job, by)?;
    let who = match by {
        Actor::Member { .. } => "the member".to_owned(),
        Actor::Page { .. } => "the member via a View".to_owned(),
        Actor::Thread { thread } if *thread == job.thread && job.notify_thread.as_ref().is_none_or(|n| n == thread) => "its own thread".to_owned(),
        Actor::Thread { thread } if seen => {
            let handle: String = ctx
                .get::<Thread>(thread.as_str())?
                .map(|row| row.handle.trim().chars().filter(|c| !c.is_control()).take(STOPPER_HANDLE_MOST).collect::<String>())
                .unwrap_or_default();
            let handle = handle.trim();
            if handle.is_empty() {
                format!("thread {thread}")
            } else {
                format!("thread {thread} ({handle})")
            }
        }
        Actor::Thread { .. } => "a thread over it".to_owned(),
        Actor::Routine { routine } if seen => format!("routine {routine}"),
        Actor::Routine { .. } => "a routine".to_owned(),
        Actor::Hub => "the hub".to_owned(),
        Actor::Outside { .. } => "an external caller".to_owned(),
    };
    Ok(format!("{base} by {who}").chars().take(JOB_LOG_MOST).collect())
}

/// Whether the job's own thread sees `by` (who asked for it, who stopped
/// it), so it may be named to whatever is told of the job (its `log`, its
/// end's wake, its `job.asked` and `job.ended` events and the routines
/// those events set off): the job's
/// thread itself; another thread or a routine only as that thread's
/// `Viewer` sees it, failing closed when the job's thread or the routine
/// is gone. The member, the hub, a View and an outside caller name no work.
fn actor_visible_to_job(ctx: &Ctx, job: &Job, by: &Actor) -> R<bool> {
    let viewer = || -> R<Option<super::sight::Viewer>> {
        match ctx.get::<Thread>(job.thread.as_str())? {
            Some(row) => Ok(Some(super::sight::Viewer::thread(ctx, &row)?)),
            None => Ok(None),
        }
    };
    match by {
        Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } | Actor::Page { .. } => Ok(true),
        Actor::Thread { thread } if *thread == job.thread => Ok(true),
        Actor::Thread { thread } => match viewer()? {
            Some(viewer) => viewer.sees_thread_id(ctx, thread),
            None => Ok(false),
        },
        Actor::Routine { routine } => match (viewer()?, ctx.get::<Routine>(routine.as_str())?) {
            (Some(viewer), Some(row)) => viewer.sees_routine(ctx, &row),
            _ => Ok(false),
        },
    }
}

/// Whether the hub's reason for a `Stopped` end says nothing more than that
/// it stopped: none, blank, or `Stopped` itself.
fn generic_stop(reason: Option<&str>) -> bool {
    reason.is_none_or(|r| r.trim().is_empty() || r.trim().eq_ignore_ascii_case("stopped"))
}

/// Cuts the user part of every address and every link's key
/// ([`pill_proto::link_tokens::redact`]) from what an ended job's row keeps.
/// Only once it has ended: what runs is the row's command, word for word, so
/// a queued or running job keeps it whole.
fn cut_ended(job: &mut Job) {
    debug_assert!(job.state.ended());
    job.command = pill_proto::link_tokens::redact(&job.command);
    for said in [&mut job.log, &mut job.output_tail].into_iter().flatten() {
        *said = pill_proto::link_tokens::redact(said);
    }
}

/// What a job's `job.ended` event says: how it ended and how much it
/// printed (`next` reads on from there), and why, whenever that is known.
fn ended_detail(ctx: &Ctx, job: &Job) -> R<serde_json::Value> {
    let mut detail = json!({
        "thread": job.thread,
        "state": job.state,
        "exit_code": job.exit_code,
        // Its end's words with no user part in an address nor a link's key,
        // as a thread reading the job is told them (`scrub_job`'s `log`).
        "reason": job.log.as_deref().map(pill_proto::link_tokens::redact),
        "output_bytes": job.output_bytes,
        "notify_on_end": job.notify_on_end,
    });
    // Who stopped it, only where the job's own thread sees them: the
    // event's detail reaches the routines it sets off (`on: job.ended`).
    if let Some(by) = &job.stopped_by {
        if actor_visible_to_job(ctx, job, by)? {
            detail["stopped_by"] = json!(by);
        }
    }
    Ok(detail)
}

pub(crate) fn state(ctx: &mut Ctx, a: &JobStateSet) -> R<Output> {
    let mut job: Job = ctx.need(a.job.as_str())?;
    if job.state.ended() {
        // Nothing of an ended job changes, whatever state the word says, but
        // for the sandbox it made and keeps. Which one, where its row names
        // none: it was stopped before the record was told (queued again by a
        // rollback of the databases, say), and nothing else would lead whoever
        // it is for back to it. Never another than the one it names.
        let named = a.sandbox_id.is_some() && job.sandbox_id.is_none() && job.sandbox.as_ref().is_some_and(|s| s.keep && s.sandbox.is_none());
        if named {
            job.sandbox_id = a.sandbox_id.clone();
            if a.placement.is_some() {
                job.placement = a.placement.clone();
            }
        }
        // And that it was destroyed, after it ended or as it did (the hub
        // having read it running).
        let destroyed = a.sandbox_destroyed && job.sandbox_id.is_some() && !job.sandbox_destroyed;
        if destroyed {
            job.sandbox_destroyed = true;
            job.sandbox_destroying = None;
        }
        if named || destroyed {
            ctx.put(&mut job)?;
            return Ok(Output::Done);
        }
        return Ok(Output::Skipped { reason: "the job has ended".into() });
    }
    // The sandbox it kept, once made; and whether it is destroyed.
    let kept = |job: &mut Job| {
        let mut changed = false;
        if a.sandbox_id.is_some() && job.sandbox_id.is_none() && job.sandbox.as_ref().is_some_and(|s| s.keep) {
            job.sandbox_id = a.sandbox_id.clone();
            changed = true;
        }
        if a.sandbox_destroyed && job.sandbox_id.is_some() && !job.sandbox_destroyed {
            job.sandbox_destroyed = true;
            job.sandbox_destroying = None;
            changed = true;
        }
        changed
    };
    match a.state {
        JobState::Queued => return invalid("a job is not put back in the queue"),
        JobState::Running => {
            if job.state == JobState::Running {
                // A sandbox job that moved to another provider says where,
                // and one that made the sandbox it keeps says which.
                let moved = a.placement.is_some() && a.placement != job.placement;
                if moved {
                    job.placement = a.placement.clone();
                }
                if kept(&mut job) || moved {
                    ctx.put(&mut job)?;
                    return Ok(Output::Done);
                }
                return Ok(Output::Skipped { reason: "it is already so".into() });
            }
            kept(&mut job);
            job.state = JobState::Running;
            job.started = Some(ctx.now);
            if a.placement.is_some() {
                job.placement = a.placement.clone();
            }
            ctx.put(&mut job)?;
            ctx.emit(EventKind::JobStarted, ctx::row_ref(&job), json!({ "thread": job.thread, "placement": job.placement }));
        }
        ended => {
            job.state = ended;
            if a.placement.is_some() {
                job.placement = a.placement.clone();
            }
            kept(&mut job);
            job.exit_code = a.exit_code;
            // Stopped, a reason that says only that is told with who
            // stopped it; any other end was not that stop (it finished
            // before the stop reached it), so no one stopped it.
            if ended == JobState::Stopped && job.stopped_by.is_some() && generic_stop(a.reason.as_deref()) {
                job.log = Some(stop_reason(ctx, "Stopped", &job)?);
            } else {
                // Cut before it is capped, so the cap never leaves part of
                // a key or a password past what the cut finds.
                job.log = a.reason.as_deref().map(|r| pill_proto::link_tokens::redact(r).chars().take(JOB_LOG_MOST).collect());
            }
            if ended != JobState::Stopped {
                job.stopped_by = None;
                job.stopped_by_routine = None;
            }
            job.started.get_or_insert(ctx.now);
            job.ended = Some(ctx.now);
            job.output_bytes = a.output_bytes;
            // Only a failure carries the last of what it printed, never
            // more than its ceiling, whatever the hub sent.
            job.output_tail = match ended {
                JobState::Failed => a
                    .output_tail
                    .as_deref()
                    .map(|tail| pill_proto::tail_on_char(&pill_proto::link_tokens::redact(tail), JOB_ENDED_TAIL_BYTES).to_owned())
                    .filter(|tail| !tail.is_empty()),
                _ => None,
            };
            cut_ended(&mut job);
            ctx.put(&mut job)?;
            let detail = ended_detail(ctx, &job)?;
            ctx.emit(EventKind::JobEnded, ctx::row_ref(&job), detail);
        }
    }
    Ok(Output::Done)
}

/// `hub.sandbox_destroying`: the hub marks the sandbox `job` kept as being
/// destroyed before it asks the provider (`destroying`), or clears that
/// mark once the provider refused and the sandbox is still there. Marking
/// is refused while a job is queued or running in that sandbox on its
/// provider ([`sandbox_jobs_active`]), or while another destroy holds it:
/// weighed in the record's one writer with every `job.start`, which is
/// refused in a sandbox marked so, no job ever starts in a sandbox between
/// its destroy's last check and the provider's destroy. A sandbox already
/// said destroyed, or past its time to live, is marked no more (destroying
/// it again is harmless).
pub(crate) fn sandbox_destroying(ctx: &mut Ctx, a: &SandboxDestroying) -> R<Output> {
    let mut job: Job = ctx.need(a.job.as_str())?;
    let (Some(sandbox), Some(provider)) = (job.sandbox_id.clone(), job.placement.as_ref().map(|p| p.provider.clone())) else {
        return invalid("the job keeps no sandbox");
    };
    if !job.kept_sandbox(&provider, &sandbox) {
        return invalid("the job keeps no sandbox");
    }
    if !a.destroying {
        if job.sandbox_destroying.is_none() {
            return Ok(Output::Skipped { reason: "it is not being destroyed".into() });
        }
        job.sandbox_destroying = None;
        ctx.put(&mut job)?;
        return Ok(Output::Done);
    }
    if job.sandbox_destroyed {
        return Ok(Output::Skipped { reason: "the sandbox was destroyed".into() });
    }
    // Past its time to live, its provider ended it: nothing runs in it to
    // hold, and nothing is started in it again (`outlives_kept`).
    if job.sandbox_lapsed(ctx.now) {
        return Ok(Output::Skipped { reason: "the sandbox reached its time to live".into() });
    }
    if job.sandbox_destroying_at(ctx.now) {
        return conflict(format!("`{sandbox}` is being destroyed already: wait for that destroy's end"));
    }
    let active = sandbox_jobs_active(ctx, &provider, &sandbox)?;
    if let Some(why) = in_use_refusal(&sandbox, &active) {
        return conflict(why);
    }
    job.sandbox_destroying = Some(ctx.now);
    ctx.put(&mut job)?;
    Ok(Output::Done)
}

/// The jobs queued or running in the sandbox `sandbox` on `provider`, oldest
/// first: placed there, or, still queued and placed nowhere, naming it on
/// that provider or on none. The job that made it, while it runs, too.
/// The one read both the record's mark and the hub's check before it make
/// (`SqliteStore::active_jobs_in_sandbox`), so they never weigh it apart.
pub(crate) fn sandbox_jobs_active(ctx: &Ctx, provider: &SandboxProviderId, sandbox: &str) -> R<Vec<Job>> {
    sandbox_jobs_active_in(ctx.conn, provider, sandbox)
}

/// [`sandbox_jobs_active`], on a connection.
pub(crate) fn sandbox_jobs_active_in(conn: &rusqlite::Connection, provider: &SandboxProviderId, sandbox: &str) -> R<Vec<Job>> {
    let cond = format!("({}) = 1 AND (json_extract(body, '$.sandbox.sandbox') = ?1 OR json_extract(body, '$.sandbox_id') = ?1)", crate::schema::JOB_ACTIVE);
    let mut active: Vec<Job> = ctx::list::<Job>(conn, &cond, &[Sql::Text(sandbox.to_owned())])?.into_iter().filter(|job| job_on_provider(job, provider)).collect();
    active.sort_by_key(|job| job.at);
    Ok(active)
}

/// Whether `job` runs on `provider`: placed there, or, still queued and
/// placed nowhere, one it may run on as asked ([`JobSandbox::allows_provider`]).
pub(crate) fn job_on_provider(job: &Job, provider: &SandboxProviderId) -> bool {
    match &job.placement {
        Some(p) => &p.provider == provider,
        None => job.sandbox.as_ref().is_none_or(|s| s.allows_provider(provider)),
    }
}

/// Why the sandbox `sandbox` is not destroyed while `active` (queued or
/// running in it, oldest first) run there, if any do: each named (three at
/// most), with its thread and whether it is queued, running, or stopping
/// (`job_stop` asked, its end not yet in). A stop's end comes in a moment
/// later: destroyed before, the job's command would be cut off with its
/// sandbox gone (`404 not_found`) rather than end as stopped.
pub fn in_use_refusal(sandbox: &str, active: &[Job]) -> Option<String> {
    if active.is_empty() {
        return None;
    }
    let stopping = |job: &Job| job.state == JobState::Running && job.stopped_by.is_some();
    let named: Vec<String> = active
        .iter()
        .take(3)
        .map(|job| {
            let state = match job.state {
                JobState::Queued => "queued",
                _ if stopping(job) => "stopping",
                _ => "running",
            };
            format!("`{}` (thread `{}`, {state})", job.id, job.thread)
        })
        .collect();
    let more = active.len().saturating_sub(named.len());
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    let then = if active.iter().all(stopping) {
        "Its stop (`job_stop`) was asked and its end is not in yet: destroy the sandbox once it has ended (its end wakes the thread that started it, or `job_output` says so)"
    } else {
        "Wait for its end, or stop it (`job_stop`) and destroy the sandbox once it has ended"
    };
    Some(format!("`{sandbox}` is in use: job {}{more} runs in it now. {then}", named.join(", ")))
}

/// `hub.job_observed`: a thread read what an ended job printed
/// (`job_output`). It counts as told of that end: it is never woken for
/// it again, a pending wake of its own on `job.ended:<job>` is let go, and
/// the job leaves any `job-ended:` message still waiting in its queue (the
/// message goes when no other job is left in it). A job not ended yet is
/// left as it is: reading it while it runs never stops its end's wake.
/// Named with the turn whose call answered it (`turn`: an `op_wait`,
/// `op_cancel` or a `job_start` that waited), it is skipped, nothing let
/// go, once that turn no longer runs: a wait its node let go never takes
/// the end from the thread. Left out (`job_output`), unchecked.
pub(crate) fn observed(ctx: &mut Ctx, a: &JobObserved) -> R<Output> {
    let Some(mut job) = ctx.get::<Job>(a.job.as_str())? else {
        return Ok(Output::Skipped { reason: "no such job".into() });
    };
    if !job.state.ended() {
        return Ok(Output::Skipped { reason: "the job has not ended".into() });
    }
    if let Some(turn) = &a.turn {
        let running = ctx.get::<Thread>(a.thread.as_str())?.is_some_and(|row| row.state == ThreadState::Running && row.turn.as_ref() == Some(turn));
        if !running {
            return Ok(Output::Skipped { reason: "calling turn is no longer running".into() });
        }
    }
    let fresh = !job.notified_threads.contains(&a.thread);
    if fresh {
        job.notified_threads.push(a.thread.clone());
        ctx.put(&mut job)?;
    }
    let let_go = crate::hub::suppress_job_ended_for_thread(ctx, &job, &a.thread)?;
    if !fresh && !let_go {
        return Ok(Output::Skipped { reason: "it was told already".into() });
    }
    Ok(Output::Done)
}

#[cfg(test)]
mod tests {
    //! B98, past the contact guard: `contact_thread_guard` refuses a
    //! contact's conversation every `item.file`, `thread.create` and
    //! `job.start` before any reducer runs, so these call the checks
    //! behind it straight, on a row tagged as a contact's.

    use pill_proto::command::ThreadCreate;
    use pill_proto::*;

    use super::{folder_sent_unasked, KeptTimeLeft};
    use crate::ctx::{Ctx, Stop};
    use crate::reduce::item::paths_the_caller_holds;
    use crate::{RecordStore, SqliteStore};

    fn tag(tier: Tier) -> AssistantSession {
        AssistantSession {
            session_context: SessionContext::MessageAssistant,
            contact_id: ContactId::parse("ctc_01JD0000000000000000000001").unwrap(),
            contact_name: "Maya".into(),
            contact_tier: tier,
            line: "imessage".into(),
            agent: false,
            stored: false,
            reads: false,
        }
    }

    /// A store with one thread the member made, working in `folder` with
    /// `paths` its task's.
    fn store_with_thread(folder: &str, paths: &[&str]) -> (SqliteStore, ThreadId) {
        let (store, thread, _) = owned_store_with_thread(folder, paths);
        (store, thread)
    }

    /// As [`store_with_thread`], with the member who owns it.
    fn owned_store_with_thread(folder: &str, paths: &[&str]) -> (SqliteStore, ThreadId, MemberId) {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1_000).unwrap();
        let create = ThreadCreate {
            target: None,
            id: None,
            project: None,
            title: "Build".into(),
            ask: None,
            role: None,
            model: None,
            harness: None,
            place: None,
            anywhere: false,
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            origin: None,
            parent: None,
            outcomes: Vec::new(),
            short_desc: None,
            focus_paths: Vec::new(),
            folder: Some(folder.into()),
            effort: None,
            claim_item: None,
            worktree: None,
            claim_lease_ms: None,
            expected_holder_role: None,
            sandbox_image: None,
            first_message: None,
            speed: None,
            source: None,
            handoff: None,
            handoff_post: None,
        };
        let applied = store.apply(&Envelope::new(String::from("c1"), Actor::Member { member: owner.clone() }, Command::ThreadCreate(create)), 1_000).unwrap();
        let Output::Created { row } = applied.output else { panic!("{:?}", applied.output) };
        (store, ThreadId::parse(&row.id).unwrap(), owner)
    }

    fn retag(ctx: &mut Ctx, thread: &ThreadId, tier: Option<Tier>) -> Thread {
        let mut row: Thread = ctx.need(thread.as_str()).unwrap();
        row.assistant = tier.map(tag);
        ctx.put(&mut row).unwrap();
        row
    }

    fn paths(given: &[&str]) -> Vec<String> {
        given.iter().map(|p| (*p).to_owned()).collect()
    }

    fn refused_with(out: Result<(), Stop>) -> String {
        match out {
            Err(Stop::No(Rejected::NotAllowed { reason })) => reason,
            other => panic!("not refused: {:?}", other.map_err(Stop::into_rejected)),
        }
    }

    #[test]
    fn an_owners_thread_names_and_sends_any_task_path_a_contacts_only_its_own() {
        let (mut store, thread) = store_with_thread("/srv/work/app", &["/srv/data"]);
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                for tier in [None, Some(Tier::Owner)] {
                    let row = retag(ctx, &thread, tier);
                    assert!(!row.contact_conversation());
                    paths_the_caller_holds(ctx, &paths(&["/mnt/archive", "/srv/data/x", "/Volumes/External/pill"])).unwrap();
                    for (folder, unasked) in [
                        ("/mnt/archive", true),
                        ("/srv/work/app", true),
                        ("/Volumes/External/pill-wt-b98", true),
                        ("/Volumes/External", false),
                        ("/System/Volumes/Data", false),
                        ("~/.codex", false),
                        ("~/.config", false),
                        ("~/.local/share", false),
                        ("~/Library/Application Support", false),
                        ("/srv/elsewhere/.config", false),
                        // Inside its own task's paths: its own, sent unasked.
                        ("/srv/data/.config", true),
                    ] {
                        assert_eq!(folder_sent_unasked(ctx, &row, folder).unwrap(), unasked, "{tier:?} {folder}");
                    }
                    // Another thread's folder in Pill's state: never passed on.
                    let why = refused_with(paths_the_caller_holds(ctx, &paths(&["~/.pill/node/threads/thr_01JD0000000000000000000002/repo"])));
                    assert!(why.contains("a folder its line gave it is passed on"), "{why}");
                }

                // Tagged as a contact's conversation: only what it holds.
                let row = retag(ctx, &thread, Some(Tier::Trusted));
                assert!(row.contact_conversation());
                paths_the_caller_holds(ctx, &paths(&["/srv/data", "/srv/data/x"])).unwrap();
                for wider in ["/mnt/archive", "/srv/work/app", "/Volumes/External/pill"] {
                    let why = refused_with(paths_the_caller_holds(ctx, &paths(&[wider])));
                    assert!(why.contains("a contact's conversation passes on only the file paths it already has"), "{wider}: {why}");
                }
                for (folder, unasked) in [("/srv/work/app", true), ("/srv/work/app/src", true), ("/srv/data/x", true), ("/mnt/archive", false), ("/Volumes/External/pill", false)] {
                    assert_eq!(folder_sent_unasked(ctx, &row, folder).unwrap(), unasked, "contact {folder}");
                }
                // Its own folder in Pill's state is; one only shaped like a
                // node's, its own id in it, is asked as any other folder.
                assert!(folder_sent_unasked(ctx, &row, &format!("~/.pill/node/threads/{thread}")).unwrap());
                for lead in ["/Users/victim/.codex", "/Users/ana/Documents", "/srv/pill-hub-data/uploads"] {
                    let folder = format!("{lead}/local-node/data/threads/{thread}");
                    assert!(!folder_sent_unasked(ctx, &row, &folder).unwrap(), "contact {folder}");
                }
                // On a machine that said where it keeps its threads'
                // folders, the one there is its own too, and that alone.
                let threads = "/srv/pill-node/data/threads";
                let own = format!("{threads}/{thread}/out");
                assert!(!folder_sent_unasked(ctx, &row, &own).unwrap(), "on no machine: {own}");
                let mut node = crate::reduce::pairing::pair_node(ctx, IdGen::new().id(1), "Studio", &format!("sha256:{}", "1a".repeat(32)), "Linux", false, None)?;
                let row = Thread { node: Some(node.id.clone()), ..row };
                ctx.put(&mut row.clone()).unwrap();
                for (said, is_own) in [(None, false), (Some("/srv"), false), (Some("/srv/elsewhere/threads"), false), (Some(threads), true)] {
                    node.threads_dir = said.map(str::to_owned);
                    ctx.put(&mut node).unwrap();
                    assert_eq!(folder_sent_unasked(ctx, &row, &own).unwrap(), is_own, "{said:?}");
                    assert_eq!(paths_the_caller_holds(ctx, std::slice::from_ref(&own)).is_ok(), is_own, "{said:?}");
                }
                for other in [threads.to_owned(), format!("{threads}/thr_01JD0000000000000000000002"), format!("{threads}/{thread}/.ssh"), format!("{threads}/{thread}/../thr_01JD0000000000000000000002")] {
                    assert!(!folder_sent_unasked(ctx, &row, &other).unwrap(), "{other}");
                    assert!(paths_the_caller_holds(ctx, std::slice::from_ref(&other)).is_err(), "{other}");
                }
                // One no longer paired says nothing.
                node.revoked = true;
                ctx.put(&mut node).unwrap();
                assert!(!folder_sent_unasked(ctx, &row, &own).unwrap());
                Ok(())
            })
            .unwrap();
    }

    /// A project's folder bound to one machine is its thread's own there:
    /// one on another machine sends or passes on a folder of logins of that
    /// path only when asked. A thread on no machine (a cloud sandbox) keeps
    /// each, as before.
    #[test]
    fn a_folder_bound_to_another_machine_is_not_a_threads_own() {
        let (mut store, thread, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let member = Actor::Member { member: owner };
        let mut apply = |id: &str, command: Command| match store.apply(&Envelope::new(id.to_owned(), member.clone(), command), 1_000).unwrap().output {
            Output::Created { row } => row.id,
            _ => String::new(),
        };
        let mut pair = |name: &str, n: &str| pill_proto::NodeId::parse(&apply(name, Command::NodePair(serde_json::from_value(serde_json::json!({ "name": name, "public_key": format!("sha256:{}", n.repeat(32)) })).unwrap()))).unwrap();
        let (studio, laptop) = (pair("Studio", "1a"), pair("Laptop", "2b"));
        let project = ProjectId::parse(&apply("p", Command::ProjectCreate(serde_json::from_value(serde_json::json!({ "name": "Film" })).unwrap()))).unwrap();
        apply("s", Command::ProjectSetSent(serde_json::from_value(serde_json::json!({ "project": project, "sent": { "folders": [{ "path": "/srv/shared/.config", "node": studio }] } })).unwrap()));
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                for (node, own) in [(Some(&studio), true), (Some(&laptop), false), (None, true)] {
                    let mut row: Thread = ctx.need(thread.as_str()).unwrap();
                    row.project = Some(project.clone());
                    row.node = node.cloned();
                    ctx.put(&mut row).unwrap();
                    assert_eq!(folder_sent_unasked(ctx, &row, "/srv/shared/.config").unwrap(), own, "{node:?}");
                    assert_eq!(paths_the_caller_holds(ctx, &paths(&["/srv/shared/.config"])).is_ok(), own, "{node:?}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// An owner's thread, on a machine that said where it keeps its threads'
    /// folders: another's there is neither sent unasked nor passed on, though
    /// a wider folder it was given holds it; one it was given there is both.
    #[test]
    fn an_owners_thread_leaves_other_threads_folders_on_its_machine_alone() {
        let threads = "/srv/pill-node/data/threads";
        let other = format!("{threads}/thr_01JD0000000000000000000002");
        let given = format!("{other}/shared");
        let (mut store, thread) = store_with_thread("/srv/pill-node", &["/srv/pill-node/data", &given]);
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let mut node = crate::reduce::pairing::pair_node(ctx, IdGen::new().id(1), "Studio", &format!("sha256:{}", "1a".repeat(32)), "Linux", false, None)?;
                node.threads_dir = Some(threads.into());
                ctx.put(&mut node).unwrap();
                let mut row: Thread = ctx.need(thread.as_str()).unwrap();
                row.node = Some(node.id.clone());
                ctx.put(&mut row).unwrap();
                assert!(!row.contact_conversation());
                for (folder, may) in [(threads.to_owned(), false), (other.clone(), false), (format!("{other}/repo"), false), (given.clone(), true), (format!("{given}/a"), true), (format!("{threads}/{thread}/out"), true), ("/srv/pill-node/data/logs".into(), true)] {
                    assert_eq!(folder_sent_unasked(ctx, &row, &folder).unwrap(), may, "{folder}");
                    assert_eq!(paths_the_caller_holds(ctx, std::slice::from_ref(&folder)).is_ok(), may, "{folder}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// A volume or a folder of logins the member gave a thread is its own,
    /// sent unasked like any of its folders.
    #[test]
    fn a_volume_the_member_gave_a_thread_is_its_own_to_send() {
        let (mut store, thread) = store_with_thread("/Volumes/External", &[]);
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let row: Thread = ctx.need(thread.as_str()).unwrap();
                assert!(folder_sent_unasked(ctx, &row, "/Volumes/External").unwrap());
                assert!(!folder_sent_unasked(ctx, &row, "/System/Volumes/Data").unwrap());
                Ok(())
            })
            .unwrap();
    }

    /// Spec 5 and the rules behind `pull_lands_unasked`, past the contact
    /// guard: a thread at no folder whose turn runs in a cloud sandbox of
    /// its own may pull into that sandbox's recorded workspace unasked; a
    /// contact's conversation never runs one unasked; the workspace is gone
    /// once the thread leaves running.
    #[test]
    fn a_sandbox_workspace_is_trusted_for_its_turn_alone_and_never_for_a_contact() {
        use super::{pull_lands_unasked, sandbox_unasked, turn_workspace};
        use pill_proto::command::JobStart;
        use pill_proto::sandbox_jobs::JobPull;

        let (mut store, thread) = store_with_thread("/srv/work/app", &[]);
        let pull_to = |to: Option<&str>| JobSandbox { pull: Some(JobPull { paths: vec!["dist".into()], to: to.map(str::to_owned) }), ..JobSandbox::default() };
        let job = |sandbox: &JobSandbox| JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: Some(sandbox.clone()), notify_on_end: None, node: None, folder: None, if_allowed: false };
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let mut row: Thread = ctx.need(thread.as_str()).unwrap();
                row.folder = None;
                row.state = ThreadState::Running;
                row.running_since = Some(1_000);
                row.turn_in_sandbox = true;
                row.turn_sandbox_provider = Some(SandboxProviderId::parse("sbx_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap());
                row.turn_sandbox_workspace = Some("/srv/custom-sbx/workspace".into());
                ctx.put(&mut row).unwrap();
                let row: Thread = ctx.need(thread.as_str()).unwrap();
                assert_eq!(turn_workspace(ctx, &row).unwrap().as_deref(), Some("/srv/custom-sbx/workspace"));
                let inside = pull_to(Some("/srv/custom-sbx/workspace/out"));
                let outside = pull_to(Some("/srv/custom-sbx/other"));
                assert!(pull_lands_unasked(ctx, &row, &inside).unwrap());
                assert!(!pull_lands_unasked(ctx, &row, &outside).unwrap());
                assert!(sandbox_unasked(ctx, &row, &job(&inside), &inside).unwrap(), "the owner's");
                assert!(!sandbox_unasked(ctx, &row, &job(&outside), &outside).unwrap());

                // A real node, or a place: never.
                let mut on_node = row.clone();
                on_node.node = Some(NodeId::parse("nod_01JD0000000000000000000001").unwrap());
                assert_eq!(turn_workspace(ctx, &on_node).unwrap(), None);

                // A contact's conversation: fail closed, inside too.
                let contact = retag(ctx, &thread, Some(Tier::Trusted));
                assert!(contact.contact_conversation());
                assert!(!sandbox_unasked(ctx, &contact, &job(&inside), &inside).unwrap());
                retag(ctx, &thread, None);

                // Out of running: the row keeps no workspace, trusted no more.
                let mut idle: Thread = ctx.need(thread.as_str()).unwrap();
                idle.state = ThreadState::Asleep;
                ctx.put(&mut idle).unwrap();
                let idle: Thread = ctx.need(thread.as_str()).unwrap();
                assert_eq!((idle.turn_in_sandbox, idle.turn_sandbox_workspace.clone()), (false, None));
                assert!(!pull_lands_unasked(ctx, &idle, &inside).unwrap());
                Ok(())
            })
            .unwrap();
    }

    /// A kept sandbox is asked for what is so of it: no bounded time to
    /// live, or a provider not known to end it then; and where no provider
    /// may take the job, one its work does not reach reads as one that is
    /// not there.
    #[test]
    fn a_kept_sandbox_is_asked_for_what_is_so_of_it() {
        use super::sandbox_unasked_reason;
        use pill_proto::command::{Command, JobStart, ReachSet};

        let (mut store, thread, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let me = Actor::Member { member: owner };
        let mut n = 0;
        let mut said = |store: &mut SqliteStore, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("kept-{n}"), me.clone(), command), 1_000).unwrap().output
        };
        let named = |value: serde_json::Value| serde_json::from_value::<Command>(value).unwrap();
        let Output::Created { row: project } = said(&mut store, named(serde_json::json!({ "name": "project.create", "args": { "name": "Ops" } }))) else { panic!("no project") };
        said(&mut store, named(serde_json::json!({ "name": "sandbox_provider.add", "args": { "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true } })));
        said(&mut store, named(serde_json::json!({ "name": "sandbox_provider.add", "args": { "kind": "custom", "plugin": "/opt/lab", "name": "Lab", "fields": {} } })));
        let providers = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers;
        let of = |name: &str| providers.iter().find(|p| p.name == name).unwrap().id.clone();
        let (boat, lab) = (of("boat.dev"), of("Lab"));
        let missing = SandboxProviderId::parse("sbx_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap();
        let why = |store: &mut SqliteStore, provider: Option<&SandboxProviderId>, ttl_s: Option<u32>| {
            let sandbox = JobSandbox { keep: true, ttl_s, provider: provider.cloned(), ..JobSandbox::default() };
            let job = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: Some(sandbox.clone()), notify_on_end: None, node: None, folder: None, if_allowed: false };
            store
                .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                    let row: Thread = ctx.need(thread.as_str())?;
                    sandbox_unasked_reason(ctx, &row, &job, &sandbox)
                })
                .unwrap()
        };
        for provider in [None, Some(&boat), Some(&lab), Some(&missing)] {
            for ttl in [None, Some(0), Some(pill_proto::sandbox_jobs::SANDBOX_TTL_MOST_S + 1)] {
                assert_eq!(why(&mut store, provider, ttl).as_deref(), Some("keeping a sandbox without a bounded ttl_s requires approval"), "{provider:?} {ttl:?}");
            }
        }
        assert_eq!(why(&mut store, None, Some(10_800)), None, "boat.dev alone may run it");
        assert_eq!(why(&mut store, Some(&lab), Some(10_800)).as_deref(), Some("keeping a sandbox requires approval because an eligible sandbox provider does not enforce automatic ttl_s expiry"));
        // One the hub makes for a screen, at a built-in provider that has
        // them, is not asked for that alone. The same words of a thread's own
        // are; so is one with no time to live, one at a custom plugin
        // whatever it says of itself, and one at a provider with no screens.
        said(&mut store, named(serde_json::json!({ "name": "sandbox_provider.add", "args": { "kind": "integrated", "plugin": "instabox.sh", "credential": "insta-api-key" } })));
        said(&mut store, named(serde_json::json!({ "name": "sandbox_provider.add", "args": { "kind": "integrated", "plugin": "morph.so", "credential": "morph-api-key" } })));
        said(&mut store, named(serde_json::json!({ "name": "sandbox_provider.add", "args": { "kind": "custom", "plugin": "/opt/screens", "name": "Screens", "fields": {}, "capabilities": { "endpoint": true, "resume": true, "screen": true } } })));
        let added = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers;
        let id_of = |name: &str| added.iter().find(|p| p.plugin == name).unwrap().id.clone();
        for (name, ttl_s, shown, asked) in [
            ("instabox.sh", Some(4_500), pill_proto::Shown::ForScreen, false),
            ("instabox.sh", Some(4_500), pill_proto::Shown::Unsaid, true),
            ("instabox.sh", None, pill_proto::Shown::ForScreen, true),
            ("morph.so", Some(4_500), pill_proto::Shown::ForScreen, true),
            ("/opt/screens", Some(4_500), pill_proto::Shown::ForScreen, true),
        ] {
            let sandbox = JobSandbox { keep: true, ttl_s, upload: false, provider: Some(id_of(name)), ..JobSandbox::default() };
            let job = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: ": make a cloud sandbox for a screen, call 1".into(), place: None, sandbox: Some(sandbox.clone()), notify_on_end: None, node: None, folder: None, if_allowed: false };
            let why = store
                .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                    ctx.shown = shown.clone();
                    let row: Thread = ctx.need(thread.as_str())?;
                    sandbox_unasked_reason(ctx, &row, &job, &sandbox)
                })
                .unwrap();
            assert_eq!(why.is_some(), asked, "{name} {ttl_s:?} {shown:?}: {why:?}");
        }
        let only = Reach { projects: ProjectReach::Only { projects: vec![project.id.parse().unwrap()] }, ..Reach::nowhere() };
        said(&mut store, Command::ReachSet(ReachSet { target: ReachTarget::SandboxProvider { provider: lab.clone() }, reach: Some(only), force: true, inherit: false }));
        for provider in [&lab, &missing] {
            assert_eq!(why(&mut store, Some(provider), Some(10_800)).as_deref(), Some("keeping a sandbox requires approval"), "out of reach reads as not there");
        }
    }

    /// Each word that a thread is in a cloud sandbox stands on its own; a
    /// machine, a VM or nothing at all is none. A sandbox it is only
    /// targeted at counts on no machine alone, and as a contact's pin has it.
    #[test]
    fn a_thread_is_in_a_cloud_sandbox_by_any_one_word_of_it() {
        use super::thread_in_cloud_sandbox;
        use pill_proto::assistant::RunsAt;
        let (mut store, thread) = store_with_thread("/srv/work/app", &[]);
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let row: Thread = ctx.need(thread.as_str()).unwrap();
                let provider = SandboxProviderId::parse("sbx_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap();
                let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
                let place = PlaceId::parse("plc_01JD0000000000000000000001").unwrap();
                let is = |row: &Thread| thread_in_cloud_sandbox(ctx, row).unwrap();
                for target in [None, Some(ExecTarget::Node { node: node.clone() }), Some(ExecTarget::Vm { node: node.clone() })] {
                    let row = Thread { target, ..row.clone() };
                    assert!(!is(&row), "{:?}", row.target);
                    assert!(is(&Thread { sandbox_provider: Some(provider.clone()), ..row.clone() }), "lives in one: {:?}", row.target);
                    assert!(is(&Thread { turn_in_sandbox: true, ..row.clone() }), "its turn runs in one: {:?}", row.target);
                }
                for target in [ExecTarget::SandboxAuto, ExecTarget::Sandbox { provider: provider.clone() }, ExecTarget::SandboxChain { providers: vec![provider.clone()] }] {
                    let row = Thread { target: Some(target), ..row.clone() };
                    assert!(is(&row), "{:?}", row.target);
                    assert!(!is(&Thread { node: Some(node.clone()), ..row.clone() }), "still on its machine: {:?}", row.target);
                    assert!(!is(&Thread { place: Some(place.clone()), ..row.clone() }), "still at its place: {:?}", row.target);
                    // A contact's conversation: where its contact is pinned.
                    let contact = Thread { assistant: Some(tag(Tier::Trusted)), ..row.clone() };
                    assert!(!is(&contact), "pinned nowhere: {:?}", row.target);
                    assert!(is(&Thread { target: None, runs_at: Some(RunsAt::Sandbox(provider.clone())), ..contact }));
                }
                Ok(())
            })
            .unwrap();
    }

    /// A helper with nothing of its own to say where it runs is where the
    /// parent whose turn it helps is: on the machine that parent is still
    /// on, though the parent's target was moved to a sandbox.
    #[test]
    fn a_helper_is_on_the_machine_its_retargeted_parent_is_still_on() {
        use super::thread_in_cloud_sandbox;
        let (mut store, parent, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let create: Command = serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": "Scout" } })).unwrap();
        let Output::Created { row } = store.apply(&Envelope::new(String::from("c2"), Actor::Member { member: owner }, create), 1_000).unwrap().output else { panic!("no thread was made") };
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                let turn = TurnId::parse("trn_01JD0000000000000000000001").unwrap();
                let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
                let place = PlaceId::parse("plc_01JD0000000000000000000001").unwrap();
                let helper = Thread { parent: Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper }), helper_of_turn: Some(turn.clone()), ..ctx.need::<Thread>(&row.id).unwrap() };
                assert_eq!((&helper.node, &helper.place, &helper.target), (&None, &None, &None), "nothing of its own says so");
                for (node, place, sandboxed) in [(None, None, true), (Some(node), None, false), (None, Some(place), false)] {
                    let mut up: Thread = ctx.need(parent.as_str()).unwrap();
                    up.state = ThreadState::Running;
                    up.turn = Some(turn.clone());
                    up.target = Some(ExecTarget::SandboxAuto);
                    up.node = node;
                    up.place = place;
                    ctx.put(&mut up).unwrap();
                    assert_eq!(thread_in_cloud_sandbox(ctx, &helper).unwrap(), sandboxed, "{:?} {:?}", up.node, up.place);
                }
                Ok(())
            })
            .unwrap();
    }

    /// Once the hub said a helper's turn runs on no machine, it is in its
    /// parent's sandbox by that word: whoever waits on it by name (which lets
    /// go of `helper_of_turn`), and past its parent's turn; no longer once
    /// that turn is over. Whom it helps alone says so of none.
    #[test]
    fn a_helper_waited_on_by_name_is_in_the_sandbox_the_hub_said() {
        use super::thread_in_cloud_sandbox;
        let (mut store, parent, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let create: Command = serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": "Scout" } })).unwrap();
        let Output::Created { row } = store.apply(&Envelope::new(String::from("c2"), Actor::Member { member: owner }, create), 1_000).unwrap().output else { panic!("no thread was made") };
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                let turn = TurnId::parse("trn_01JD0000000000000000000001").unwrap();
                let its_own = TurnId::parse("trn_01JD0000000000000000000002").unwrap();
                let helper = Thread {
                    parent: Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper }),
                    helper_of_turn: None,
                    state: ThreadState::Running,
                    turn: Some(its_own.clone()),
                    ..ctx.need::<Thread>(&row.id).unwrap()
                };
                let said = Thread { turn_off_machines: Some(its_own), ..helper.clone() };
                for running in [true, false] {
                    let mut up: Thread = ctx.need(parent.as_str()).unwrap();
                    up.state = if running { ThreadState::Running } else { ThreadState::Asleep };
                    up.turn = running.then(|| turn.clone());
                    up.target = Some(ExecTarget::SandboxAuto);
                    ctx.put(&mut up).unwrap();
                    assert!(thread_in_cloud_sandbox(ctx, &said).unwrap(), "its parent running: {running}");
                    assert!(!thread_in_cloud_sandbox(ctx, &helper).unwrap(), "nothing said of it: {running}");
                    let over = Thread { state: ThreadState::Asleep, turn: None, ..said.clone() };
                    assert!(!thread_in_cloud_sandbox(ctx, &over).unwrap(), "its turn over: {running}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// A sandbox job's ask says the time it may run as it was given
    /// (`timeout_s` inside `sandbox`), in whole minutes, and the default
    /// hour when it gives none.
    #[test]
    fn a_sandbox_jobs_ask_says_the_time_it_may_run_as_given() {
        let (mut store, thread) = store_with_thread("/srv/work/app", &[]);
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let words = |timeout_s: Option<u32>| super::sandbox_words(ctx, &JobSandbox { timeout_s, ..JobSandbox::default() }, None).unwrap();
                let given = words(Some(7_200));
                assert!(given.iter().any(|l| l == "Stops after 120 minutes"), "{given:?}");
                let default = words(None);
                assert!(default.iter().any(|l| l == "Stops after 60 minutes"), "{default:?}");
                assert!(words(Some(60)).iter().any(|l| l == "Stops after 1 minute"));
                Ok(())
            })
            .unwrap();
    }

    /// #48850 m2/m5: where no provider may be named (the one a sandbox was
    /// kept on is out of reach, or none in reach takes the job), the words
    /// name none, and read as a sentence.
    #[test]
    fn a_sandbox_jobs_words_name_no_provider_out_of_its_reach() {
        use pill_proto::command::{JobStart, JobStateSet, ReachSet, SandboxProviderAdd};
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        let (mut store, thread, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let member = Actor::Member { member: owner };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, actor: Actor, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("w{n}"), actor, command), 1_000 + n).unwrap().output
        };
        apply(&mut store, member.clone(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
        let provider = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.remove(0).id;
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test".into(), place: None, sandbox: Some(JobSandbox { keep: true, ttl_s: Some(7_200), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false };
        let Output::Created { row } = apply(&mut store, member.clone(), Command::JobStart(start)) else { panic!("no job was made") };
        let kept = JobStateSet {
            job: JobId::parse(&row.id).unwrap(),
            state: JobState::Running,
            exit_code: None,
            reason: None,
            placement: Some(JobPlacement { provider: provider.clone(), reason: PlacementReason::Primary }),
            output_bytes: 0,
            output_tail: None,
            sandbox_id: Some("sb-9".into()),
            sandbox_destroyed: false,
        };
        apply(&mut store, Actor::Hub, Command::HubJobState(kept));
        let first = |store: &mut SqliteStore, sandbox: JobSandbox| {
            store
                .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                    let row: Thread = ctx.need(thread.as_str()).unwrap();
                    let reaching = super::super::reach::reaching(ctx, &row).unwrap();
                    Ok(super::sandbox_words(ctx, &sandbox, Some(&reaching)).unwrap().remove(0))
                })
                .unwrap()
        };
        let again = || JobSandbox { sandbox: Some("sb-9".into()), ..JobSandbox::default() };
        assert_eq!(first(&mut store, again()), "Runs in the boat.dev sandbox sb-9, already running");
        assert_eq!(first(&mut store, JobSandbox::default()), "Runs in a new boat.dev sandbox");
        apply(&mut store, member, Command::ReachSet(ReachSet { target: ReachTarget::SandboxProvider { provider }, reach: Some(Reach::nowhere()), force: true, inherit: false }));
        assert_eq!(first(&mut store, again()), "Runs in the sandbox sb-9, already running");
        assert_eq!(first(&mut store, JobSandbox::default()), "Runs in a new sandbox");
    }

    /// A job held to its `providers`, placed nowhere yet, may be on any of
    /// those and no other; once placed, it is on that one alone.
    #[test]
    fn a_sandbox_job_held_to_its_providers_is_on_no_other() {
        use super::job_on_provider;
        use pill_proto::command::{JobStart, SandboxProviderAdd};
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        let (mut store, thread, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let member = Actor::Member { member: owner };
        for (n, name) in ["One", "Two", "Three"].into_iter().enumerate() {
            let add = SandboxProviderAdd { kind: SandboxKind::Custom, plugin: format!("/opt/lab-{n}"), name: Some(name.into()), credential: None, fields: Some(SandboxFields::default()), key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None };
            store.apply(&Envelope::new(format!("p{n}"), member.clone(), Command::SandboxProviderAdd(add)), 1_000).unwrap();
        }
        let [one, two, three] = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().map(|p| p.id).collect::<Vec<_>>().try_into().unwrap();
        let sandbox = JobSandbox { providers: Some(vec![three.clone(), one.clone()]), ..JobSandbox::default() };
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread, command: "cargo test".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false };
        let Output::Created { row } = store.apply(&Envelope::new(String::from("j1"), member, Command::JobStart(start)), 1_000).unwrap().output else { panic!("no job was made") };
        let mut job = store.find::<Job>(&row.id).unwrap().unwrap();
        assert!(job.placement.is_none(), "{job:?}");
        let on = |job: &Job| [&one, &two, &three].map(|id| job_on_provider(job, id));
        assert_eq!(on(&job), [true, false, true]);
        job.placement = Some(JobPlacement { provider: three.clone(), reason: PlacementReason::Primary });
        assert_eq!(on(&job), [false, false, true]);
    }

    /// `node` and a top-level `folder` beside `sandbox` are refused, each
    /// combination saying what to do with what was sent, and nothing is
    /// moved for the caller; a folder inside `sandbox`, and either of the
    /// two with no `sandbox`, are taken.
    #[test]
    fn a_job_naming_a_machines_fields_beside_its_sandbox_is_told_where_each_goes() {
        use pill_proto::command::{JobStart, NodePair, SandboxProviderAdd};
        const INSIDE: &str = "with `sandbox`, `folder` goes inside it: `sandbox: {folder: \"...\"}`";
        const DROP: &str = "`sandbox` already names its own `folder`: drop the top-level `folder`";
        const NODE: &str = "`node` is for a command on a machine: leave it out with `sandbox`";
        let (mut store, thread, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let member = Actor::Member { member: owner };
        let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None };
        store.apply(&Envelope::new(String::from("p1"), member.clone(), Command::SandboxProviderAdd(add)), 1_000).unwrap();
        let pair = NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) };
        let Output::Created { row } = store.apply(&Envelope::new(String::from("n1"), member.clone(), Command::NodePair(pair)), 1_000).unwrap().output else { panic!("no machine was paired") };
        let studio = NodeId::parse(&row.id).unwrap();
        let job = |sandbox: Option<JobSandbox>, node: bool, folder: Option<&str>| JobStart {
            secret_ask: None,
            secrets: Default::default(),
            id: None,
            thread: thread.clone(),
            command: "cargo test".into(),
            place: None,
            sandbox,
            notify_on_end: None,
            node: node.then(|| studio.clone()),
            folder: folder.map(str::to_owned),
            if_allowed: false,
        };
        let bare = || Some(JobSandbox::default());
        let sending = || Some(JobSandbox { folder: Some("/srv/work/app".into()), ..JobSandbox::default() });
        store
            .in_test_ctx(member, |ctx| {
                // The thread runs on Studio, so `node` alone is its own machine.
                let mut row: Thread = ctx.need(thread.as_str()).unwrap();
                row.node = Some(studio.clone());
                ctx.put(&mut row).unwrap();
                let top = Some("/srv/work/app");
                for (sandbox, node, folder, said) in [
                    (bare(), false, top, INSIDE.to_owned()),
                    (sending(), false, top, DROP.to_owned()),
                    (bare(), true, None, NODE.to_owned()),
                    (sending(), true, None, NODE.to_owned()),
                    (bare(), true, top, format!("{INSIDE}; {NODE}")),
                    (sending(), true, top, format!("{DROP}; {NODE}")),
                ] {
                    let asked = job(sandbox, node, folder);
                    match super::check_as(ctx, &asked, None) {
                        Err(Stop::No(Rejected::Invalid { reason })) => assert_eq!(reason, said),
                        other => panic!("{asked:?}: not refused as invalid: {:?}", other.map(|_| ()).map_err(Stop::into_rejected)),
                    }
                }
                for taken in [job(bare(), false, None), job(sending(), false, None), job(None, true, None), job(None, false, top), job(None, true, top)] {
                    if let Err(why) = super::check_as(ctx, &taken, None) {
                        panic!("{taken:?}: refused: {:?}", why.into_rejected());
                    }
                }
                Ok(())
            })
            .unwrap();
    }

    /// A sandbox its own job kept, destroyed since: known so to the thread
    /// whose job kept it, so a job naming it is refused rather than asked;
    /// a contact's conversation on that same thread is told nothing of it.
    #[test]
    fn a_destroyed_kept_sandbox_is_known_to_its_owner_and_never_to_a_contact() {
        use pill_proto::command::{JobStart, JobStateSet, SandboxProviderAdd};
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        let (mut store, thread, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let member = Actor::Member { member: owner };
        let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None };
        store.apply(&Envelope::new(String::from("p1"), member.clone(), Command::SandboxProviderAdd(add)), 1_000).unwrap();
        let provider = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.remove(0).id;
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test".into(), place: None, sandbox: Some(JobSandbox { keep: true, ttl_s: Some(7_200), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false };
        let applied = store.apply(&Envelope::new(String::from("j1"), member, Command::JobStart(start)), 1_000).unwrap();
        let Output::Created { row } = applied.output else { panic!("{:?}", applied.output) };
        let job = JobId::parse(&row.id).unwrap();
        let said = |n: u32, state: JobState, placement: bool, sandbox: Option<&str>, destroyed: bool| {
            let set = JobStateSet {
                job: job.clone(),
                state,
                exit_code: state.ended().then_some(0),
                reason: None,
                placement: placement.then(|| JobPlacement { provider: provider.clone(), reason: PlacementReason::Primary }),
                output_bytes: 0,
                output_tail: None,
                sandbox_id: sandbox.map(str::to_owned),
                sandbox_destroyed: destroyed,
            };
            Envelope::new(format!("s{n}"), Actor::Hub, Command::HubJobState(set))
        };
        store.apply(&said(1, JobState::Running, true, None, false), 1_100).unwrap();
        store.apply(&said(2, JobState::Running, false, Some("sb-gone"), false), 1_200).unwrap();
        store.apply(&said(3, JobState::Done, false, None, false), 1_300).unwrap();
        let providers = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers;
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let row: Thread = ctx.need(thread.as_str()).unwrap();
                assert!(!super::kept_destroyed(ctx, &providers, Some(&row), None, "sb-gone").unwrap(), "kept live: not destroyed");
                Ok(())
            })
            .unwrap();
        store.apply(&said(4, JobState::Done, false, None, true), 1_400).unwrap();
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let row = retag(ctx, &thread, None);
                assert!(super::kept_destroyed(ctx, &providers, Some(&row), None, "sb-gone").unwrap(), "its owner knows it is gone");
                assert!(super::kept_destroyed(ctx, &providers, Some(&row), Some(&provider), "sb-gone").unwrap());
                assert!(super::kept_destroyed(ctx, &providers, None, None, "sb-gone").unwrap(), "the member's own word sees every keeper");
                assert!(!super::kept_destroyed(ctx, &providers, Some(&row), None, "sb-never").unwrap(), "no job kept it");
                for tier in [Tier::Trusted, Tier::ReadOnly] {
                    let contact = retag(ctx, &thread, Some(tier));
                    assert!(contact.contact_conversation());
                    assert!(!super::kept_destroyed(ctx, &providers, Some(&contact), None, "sb-gone").unwrap(), "a contact is told nothing: {tier:?}");
                }
                Ok(())
            })
            .unwrap();
    }

    /// itm_01MAXRZF0G4VNK5XTCHMQ4M6E9: a job stopped before the record was
    /// told which sandbox it made and keeps is told so after, and where that
    /// is; nothing else of it changes, no other is ever named in its stead,
    /// and one that keeps none is given none.
    #[test]
    fn an_ended_job_that_names_no_sandbox_is_told_the_one_it_keeps() {
        use pill_proto::command::{JobStart, JobStateSet, OnJob, SandboxProviderAdd};
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        let (mut store, thread, owner) = owned_store_with_thread("/srv/work/app", &[]);
        let member = Actor::Member { member: owner };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, actor: Actor, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("w{n}"), actor, command), 1_000 + n).unwrap().output
        };
        apply(&mut store, member.clone(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
        let provider = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.remove(0).id;
        for keep in [true, false] {
            let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test".into(), place: None, sandbox: Some(JobSandbox { keep, ttl_s: keep.then_some(7_200), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false };
            let Output::Created { row } = apply(&mut store, member.clone(), Command::JobStart(start)) else { panic!("no job was made") };
            let job = JobId::parse(&row.id).unwrap();
            apply(&mut store, member.clone(), Command::JobStop(OnJob { job: job.clone() }));
            let find = |store: &SqliteStore| store.find::<Job>(job.as_str()).unwrap().unwrap();
            let stopped = find(&store);
            assert_eq!((stopped.state, &stopped.sandbox_id, &stopped.placement), (JobState::Stopped, &None, &None), "the premise");
            let said = |sandbox: Option<&str>, destroyed: bool| {
                Command::HubJobState(JobStateSet {
                    job: job.clone(),
                    state: JobState::Running,
                    exit_code: Some(3),
                    reason: Some("another".into()),
                    placement: Some(JobPlacement { provider: provider.clone(), reason: PlacementReason::Primary }),
                    output_bytes: 9,
                    output_tail: None,
                    sandbox_id: sandbox.map(str::to_owned),
                    sandbox_destroyed: destroyed,
                })
            };
            let ended = Output::Skipped { reason: "the job has ended".into() };
            assert_eq!(apply(&mut store, Actor::Hub, said(None, false)), ended, "keep {keep}: where alone says nothing");
            if !keep {
                assert_eq!(apply(&mut store, Actor::Hub, said(Some("sb-1"), false)), ended);
                assert_eq!(find(&store), stopped);
                continue;
            }
            assert_eq!(apply(&mut store, Actor::Hub, said(Some("sb-1"), false)), Output::Done);
            let row = find(&store);
            assert!(row.keeps_sandbox(&provider, "sb-1"), "{row:?}");
            assert_eq!(Job { sandbox_id: None, placement: None, rev: stopped.rev, ..row.clone() }, stopped, "nothing else of it");
            assert_eq!(apply(&mut store, Actor::Hub, said(Some("sb-2"), false)), ended, "never another");
            assert_eq!(find(&store), row);
            assert_eq!(apply(&mut store, Actor::Hub, said(None, true)), Output::Done);
            assert!(find(&store).kept_sandbox(&provider, "sb-1") && find(&store).sandbox_destroyed);
        }
    }

    /// A record with an open project (`web`) and a sealed one (`client`),
    /// each with its Hive, a worker its Hive started, and a thread of the
    /// project under the other's Hive: of the Hive's own project, but
    /// across the sealed wall from it. Two providers: `lab` for heavy jobs
    /// (the default) and `rack` for none.
    struct Walls {
        store: SqliteStore,
        member: Actor,
        n: u32,
        lab: SandboxProviderId,
        rack: SandboxProviderId,
        client: ProjectId,
        web_hive: ThreadId,
        web_worker: ThreadId,
        web_walled: ThreadId,
        client_hive: ThreadId,
        client_worker: ThreadId,
        client_walled: ThreadId,
        /// When what it sends is sent.
        now: Millis,
    }

    impl Walls {
        /// The walls up from the start.
        fn new() -> Walls {
            let mut w = Walls::unsealed();
            w.seal();
            w
        }

        /// As [`Walls::new`], before `client` is sealed: no wall yet.
        fn unsealed() -> Walls {
            let mut store = SqliteStore::in_memory().unwrap();
            let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
            let mut n = 0;
            let mut made = |store: &mut SqliteStore, actor: &Actor, name: &str, args: serde_json::Value| -> String {
                n += 1;
                let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
                match store.apply(&Envelope::new(format!("w{n}"), actor.clone(), command), 1_000).unwrap().output {
                    Output::Created { row } => row.id,
                    _ => String::new(),
                }
            };
            for (name, heavy) in [("Lab", true), ("Rack", false)] {
                made(&mut store, &member, "sandbox_provider.add", serde_json::json!({ "kind": "custom", "plugin": format!("/opt/pill-sandbox-{name}"), "name": name, "fields": {}, "use_for_heavy_jobs": heavy }));
            }
            let providers = store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers;
            let id_of = |name: &str| providers.iter().find(|p| p.name == name).unwrap().id.clone();
            let mut project = |store: &mut SqliteStore, name: &str| -> (ProjectId, ThreadId, ThreadId) {
                let project: ProjectId = made(store, &member, "project.create", serde_json::json!({ "name": name })).parse().unwrap();
                let hive: ThreadId = made(store, &member, "thread.create", serde_json::json!({ "project": project, "title": "Hive" })).parse().unwrap();
                let role = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && r.scope == Scope::Project { project: project.clone() }).unwrap().id;
                let worker = made(store, &Actor::Thread { thread: hive.clone() }, "thread.create", serde_json::json!({ "project": project, "title": "Worker", "role": role }));
                (project, hive, worker.parse().unwrap())
            };
            let (web, web_hive, web_worker) = project(&mut store, "Web");
            let (client, client_hive, client_worker) = project(&mut store, "Client A");
            let mut under = |store: &mut SqliteStore, project: &ProjectId, parent: &ThreadId| -> ThreadId {
                made(store, &member, "thread.create", serde_json::json!({ "project": project, "title": "Across", "parent": { "thread": parent, "as": "helper" } })).parse().unwrap()
            };
            let web_walled = under(&mut store, &web, &client_hive);
            let client_walled = under(&mut store, &client, &web_hive);
            let (lab, rack) = (id_of("Lab"), id_of("Rack"));
            Walls { store, member, n, lab, rack, client, web_hive, web_worker, web_walled, client_hive, client_worker, client_walled, now: 1_000 }
        }

        fn seal(&mut self) {
            let member = self.member.clone();
            let Output::Created { row } = self.apply(&member, "compartment.create", serde_json::json!({ "name": "Clients", "sealed": true })) else { panic!("no compartment") };
            let client = self.client.clone();
            self.apply(&member, "project.set_compartment", serde_json::json!({ "project": client, "compartment": row.id }));
        }

        fn tried(&mut self, actor: &Actor, name: &str, args: serde_json::Value) -> Result<Output, Rejected> {
            self.n += 1;
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            self.store.apply(&Envelope::new(format!("t{}", self.n), actor.clone(), command), self.now).map(|applied| applied.output)
        }

        fn apply(&mut self, actor: &Actor, name: &str, args: serde_json::Value) -> Output {
            self.tried(actor, name, args).unwrap_or_else(|why| panic!("{name}: {why:?}"))
        }

        /// A job of `of` that kept `sandbox` on `on` for `ttl_s`, ended.
        fn kept(&mut self, of: &ThreadId, on: &SandboxProviderId, sandbox: &str, ttl_s: u32) -> JobId {
            let member = self.member.clone();
            let Output::Created { row } = self.apply(&member, "job.start", serde_json::json!({ "thread": of, "command": "make", "sandbox": { "keep": true, "ttl_s": ttl_s } })) else { panic!("no job") };
            let placement = serde_json::json!({ "provider": on, "reason": "primary" });
            self.apply(&Actor::Hub, "hub.job_state", serde_json::json!({ "job": row.id, "state": "running", "placement": placement, "sandbox_id": sandbox }));
            self.apply(&Actor::Hub, "hub.job_state", serde_json::json!({ "job": row.id, "state": "done", "exit_code": 0 }));
            row.id.parse().unwrap()
        }

        /// How `by`'s own job in `sandbox` comes out: `ran on <provider>`,
        /// `asked: <what the member is asked>` or `refused: <why>`.
        fn runs(&mut self, by: &ThreadId, sandbox: &str, on: Option<&SandboxProviderId>, timeout_s: Option<u32>) -> String {
            let mut asked = serde_json::json!({ "sandbox": sandbox, "upload": false });
            if let Some(on) = on {
                asked["provider"] = serde_json::json!(on);
            }
            if let Some(timeout_s) = timeout_s {
                asked["timeout_s"] = serde_json::json!(timeout_s);
            }
            match self.tried(&Actor::Thread { thread: by.clone() }, "job.start", serde_json::json!({ "thread": by, "command": "make test", "sandbox": asked })) {
                Ok(Output::Created { row }) => {
                    let job = self.store.find::<Job>(&row.id).unwrap().unwrap();
                    format!("ran on {}", job.sandbox.and_then(|s| s.provider).expect("pinned"))
                }
                Ok(Output::Raised { ask }) => match &ask.parts[0].spec {
                    PartSpec::Change { after, .. } => format!("asked: {after}"),
                    other => panic!("{other:?}"),
                },
                Err(Rejected::Conflict { reason } | Rejected::Invalid { reason }) => format!("refused: {reason}"),
                other => panic!("{other:?}"),
            }
        }

        /// How `actor`'s job for `of` comes out with `from` as its warm base:
        /// `started`, `asked: <what the member is asked>` or why it is refused.
        fn boots(&mut self, actor: &Actor, of: &ThreadId, from: &str, on: Option<&SandboxProviderId>) -> String {
            let mut asked = serde_json::json!({ "from": from, "upload": false });
            if let Some(on) = on {
                asked["provider"] = serde_json::json!(on);
            }
            match self.tried(actor, "job.start", serde_json::json!({ "thread": of, "command": "make test", "sandbox": asked })) {
                Ok(Output::Created { .. }) => "started".into(),
                Ok(Output::Raised { ask }) => match &ask.parts[0].spec {
                    PartSpec::Change { after, .. } => format!("asked: {after}"),
                    other => panic!("{other:?}"),
                },
                Ok(other) => panic!("{other:?}"),
                Err(Rejected::Invalid { reason }) => format!("invalid: {reason}"),
                Err(other) => format!("refused: {other:?}"),
            }
        }

        /// `by`'s job booting `from` is refused, told it is a kept sandbox.
        fn told_kept(&mut self, by: &ThreadId, from: &str, on: Option<&SandboxProviderId>) {
            let said = self.boots(&Actor::Thread { thread: by.clone() }, by, from, on);
            assert_eq!(said, said_kept(from), "{by} {on:?}");
        }

        /// `by`'s job booting `from` comes out as one booting a base no
        /// sandbox was ever kept by the name of, on any provider.
        fn told_no_more(&mut self, by: &ThreadId, from: &str, on: Option<&SandboxProviderId>) {
            let actor = Actor::Thread { thread: by.clone() };
            let said = self.boots(&actor, by, from, on);
            assert!(!said.contains("is a kept sandbox"), "{by} {on:?}: {said}");
            assert_eq!(said, self.boots(&actor, by, "sb-none", on).replace("sb-none", from), "{by} {on:?}: as one that is not there");
        }

        /// What `by` is told of `sandbox` by each read of a kept one:
        /// whether it owns it (named on `on`, else resolved), the provider
        /// it resolves to (`Err(n)`: on `n`, ambiguous), and its time left.
        fn told(&mut self, by: Option<&ThreadId>, sandbox: &str, on: Option<&SandboxProviderId>) -> (Option<bool>, Result<Option<SandboxProviderId>, usize>, Option<Millis>) {
            let providers = self.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers;
            self.store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let me = by.map(|by| ctx.need::<Thread>(by.as_str())).transpose()?;
                    let asked = JobSandbox { sandbox: Some(sandbox.into()), provider: on.cloned(), upload: false, ..JobSandbox::default() };
                    let owns = me.as_ref().map(|me| super::owns_kept_sandbox(ctx, me, &asked, sandbox)).transpose()?;
                    let found = match super::resolve_kept_provider(ctx, me.as_ref(), &providers, sandbox)? {
                        super::KeptProvider::Found(provider) => Ok(Some(provider.id)),
                        super::KeptProvider::Ambiguous(n) => Err(n),
                        super::KeptProvider::None => Ok(None),
                    };
                    Ok((owns, found, super::kept_time_left(ctx, &providers, me.as_ref(), on, sandbox)?))
                })
                .unwrap()
        }

        /// As [`SqliteStore::in_test_ctx`], and kept: what no command of a
        /// test's sets (a thread's tag, its parent across a wall).
        fn keep<T>(&mut self, f: impl FnOnce(&mut Ctx) -> T) -> T {
            self.store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let out = f(ctx);
                    ctx.conn.execute_batch("COMMIT; BEGIN IMMEDIATE").unwrap();
                    Ok(out)
                })
                .unwrap()
        }

        /// Another Hive of `web`, straddling the wall: its parent is a
        /// thread of `client`'s.
        fn straddler(&mut self) -> ThreadId {
            let (of, parent) = (self.web_hive.clone(), self.client_worker.clone());
            let member = self.member.clone();
            let project = self.store.find::<Thread>(of.as_str()).unwrap().unwrap().project;
            let Output::Created { row } = self.apply(&member, "thread.create", serde_json::json!({ "project": project, "title": "Hive across" })) else { panic!("no thread") };
            let id: ThreadId = row.id.parse().unwrap();
            self.keep(|ctx| {
                let mut row: Thread = ctx.need(id.as_str()).unwrap();
                row.parent = Some(ThreadParent { thread: parent, parent_as: ParentAs::Helper });
                ctx.put(&mut row).unwrap();
                assert!(super::is_hive(ctx, &row).unwrap());
                assert!(super::super::setting::straddles(&super::super::reach::reaching(ctx, &row).unwrap()));
            });
            id
        }

        /// A job of `of` in a new sandbox, brought to `state`.
        fn job(&mut self, of: &ThreadId, state: JobState) -> JobId {
            let member = self.member.clone();
            let Output::Created { row } = self.apply(&member, "job.start", serde_json::json!({ "thread": of, "command": "make", "sandbox": { "upload": false } })) else { panic!("no job") };
            if state != JobState::Queued {
                let placement = serde_json::json!({ "provider": self.lab, "reason": "primary" });
                self.apply(&Actor::Hub, "hub.job_state", serde_json::json!({ "job": row.id, "state": "running", "placement": placement }));
            }
            if state.ended() {
                self.apply(&Actor::Hub, "hub.job_state", serde_json::json!({ "job": row.id, "state": state, "exit_code": 0 }));
            }
            row.id.parse().unwrap()
        }

        fn stop(&mut self, by: &ThreadId, job: &JobId) -> Result<Output, Rejected> {
            self.tried(&Actor::Thread { thread: by.clone() }, "job.stop", serde_json::json!({ "job": job }))
        }

        /// `by` answers for `of`, its project's Hive or over it, yet stops
        /// no job of its, queued, running or ended: each refused word for
        /// word as a job that is not there, and left as it was.
        fn stops_none(&mut self, by: &ThreadId, of: &ThreadId) {
            self.store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let row: Thread = ctx.need(of.as_str())?;
                    assert!(super::super::registry::thread_answers_for(ctx.conn, by, &row)?, "the premise: only the wall keeps it from it");
                    Ok(())
                })
                .unwrap();
            let missing: JobId = "job_01JD0000000000000000000009".parse().unwrap();
            let not_there = self.stop(by, &missing).unwrap_err();
            assert_eq!(not_there, Rejected::NotFound { row: RowRef::new(RowKind::Job, missing.as_str()) });
            for state in [JobState::Queued, JobState::Running, JobState::Done, JobState::Failed] {
                let job = self.job(of, state);
                let was = self.store.find::<Job>(job.as_str()).unwrap().unwrap();
                assert_eq!(was.state, state);
                let refused = self.stop(by, &job).unwrap_err();
                assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Job, job.as_str()) }, "{state:?}");
                assert_eq!(refused.to_string().replace(job.as_str(), missing.as_str()), not_there.to_string(), "{state:?}");
                assert_eq!(self.store.find::<Job>(job.as_str()).unwrap().unwrap(), was, "{state:?}: left as it was");
            }
        }

        /// `by` stops a queued and a running job of `of`'s.
        fn stops(&mut self, by: &Actor, of: &ThreadId) {
            for state in [JobState::Queued, JobState::Running] {
                let job = self.job(of, state);
                assert_eq!(self.tried(by, "job.stop", serde_json::json!({ "job": job })), Ok(Output::Done), "{by:?} {state:?}");
                let row = self.store.find::<Job>(job.as_str()).unwrap().unwrap();
                assert_eq!(row.stopped_by.as_ref(), Some(by), "{state:?}");
                assert_eq!(row.state, if state == JobState::Queued { JobState::Stopped } else { JobState::Running });
            }
        }

        /// What `by` asks the member of a job in `sandbox`, bringing files
        /// back where it may not write when `pull` (so it is asked even of
        /// a sandbox `by` owns).
        fn asks(&mut self, by: &ThreadId, sandbox: &str, on: Option<&SandboxProviderId>, pull: bool) -> Ask {
            let mut asked = serde_json::json!({ "sandbox": sandbox, "upload": false });
            if let Some(on) = on {
                asked["provider"] = serde_json::json!(on);
            }
            if pull {
                asked["pull"] = serde_json::json!({ "paths": ["out"], "to": "/srv/out" });
            }
            match self.apply(&Actor::Thread { thread: by.clone() }, "job.start", serde_json::json!({ "thread": by, "command": "make test", "sandbox": asked })) {
                Output::Raised { ask } => *ask,
                other => panic!("not asked: {other:?}"),
            }
        }

        fn says_yes(&mut self, ask: &Ask) {
            let member = self.member.clone();
            self.apply(&member, "ask.answer", serde_json::json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" }, "through": "the app" }));
        }

        /// The job of `ask` as the hub starts it on the member's yes.
        fn on_the_yes(&mut self, ask: &Ask) -> Result<Job, Rejected> {
            let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &ask.parts[0].spec else { panic!("no job asked") };
            let yes = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), self.member.clone(), (**command).clone());
            let Output::Created { row } = self.store.apply(&yes, self.now)?.output else { panic!("no job") };
            Ok(self.store.find::<Job>(&row.id).unwrap().unwrap())
        }

        fn row(&self, job: &JobId) -> Job {
            self.store.find::<Job>(job.as_str()).unwrap().unwrap()
        }

        /// `thread` runs a turn the member started, carrying his direct
        /// word (`direct::effective_direct_auth`) when `word`.
        fn on_the_members_turn(&mut self, thread: &ThreadId, word: bool) {
            let member = self.member.clone();
            self.keep(|ctx| {
                let mut row: Thread = ctx.need(thread.as_str()).unwrap();
                row.state = ThreadState::Running;
                row.turn = Some(ctx.id());
                row.directed_by = member.member().filter(|_| word).map(|m| DirectAuth::of(m.clone(), thread));
                row.turn_by = Some(member);
                ctx.put(&mut row).unwrap();
                assert_eq!(super::super::direct::effective_direct_auth(ctx, &row).unwrap().is_some(), word, "the premise");
            });
        }

        /// `by`'s own job in `sandbox`, applied as the member on the turn
        /// he started (`Ctx::in_turn`), as `setting::by_thread` applies a
        /// setting then: the provider it is pinned to and what its
        /// `job.asked` says of the turn. Rolled back.
        fn applied_in_turn(&mut self, by: &ThreadId, sandbox: &str) -> Result<(Job, serde_json::Value), Rejected> {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": "job.start", "args": { "thread": by, "command": "make test", "sandbox": { "sandbox": sandbox, "upload": false } } })).unwrap();
            let member = self.member.clone();
            self.store
                .in_test_ctx(member, |ctx| {
                    ctx.in_turn = Some(by.clone());
                    let Output::Created { row } = super::super::run(ctx, &command)? else { panic!("no job") };
                    let turn_of = ctx.events.iter().find(|e| e.kind == EventKind::JobAsked).unwrap().detail[super::TURN_OF].clone();
                    Ok((ctx.need::<Job>(&row.id)?, turn_of))
                })
                .map_err(Stop::into_rejected)
        }

        /// A thread of `hive`'s project that only reads: a job the Hive
        /// sends for it is asked ([`Walls::sends`]).
        fn reader_beside(&mut self, hive: &ThreadId) -> ThreadId {
            let member = self.member.clone();
            let project = self.store.find::<Thread>(hive.as_str()).unwrap().unwrap().project.unwrap();
            let Output::Created { row: role } = self.apply(&member, "role.create", serde_json::json!({ "scope": { "kind": "project", "project": project }, "name": "Reader", "reads_only": true })) else { panic!("no role") };
            let Output::Created { row } = self.apply(&Actor::Thread { thread: hive.clone() }, "thread.create", serde_json::json!({ "project": project, "title": "Reads", "role": role.id })) else { panic!("no thread") };
            row.id.parse().unwrap()
        }

        /// A job `by` sends for `of`, one of its project's that only reads,
        /// in `sandbox`: applied as the member on his direct word, and asked
        /// of him on any other turn.
        fn sends(&mut self, by: &ThreadId, of: &ThreadId, sandbox: &str, notify: Option<bool>) -> Result<Output, Rejected> {
            let asked = serde_json::json!({ "sandbox": sandbox, "upload": false });
            self.tried(&Actor::Thread { thread: by.clone() }, "job.start", serde_json::json!({ "thread": of, "command": "make test", "sandbox": asked, "notify_on_end": notify }))
        }

        /// The member's own job for `of` in `sandbox` on `lab`.
        fn members_own(&mut self, of: &ThreadId, sandbox: &str) -> Job {
            let (member, lab) = (self.member.clone(), self.lab.clone());
            let Output::Created { row } = self.apply(&member, "job.start", serde_json::json!({ "thread": of, "command": "make test", "sandbox": { "sandbox": sandbox, "provider": lab, "upload": false } })) else { panic!("no job") };
            self.row(&row.id.parse().unwrap())
        }

        /// Whether `job`'s turn in `sandbox` on `lab` is refused, always in
        /// the one neutral wording.
        fn turned_away(&self, job: &Job, sandbox: &str, bound: Option<&ThreadId>, noted: &[&str]) -> bool {
            let noted: Vec<String> = noted.iter().map(|id| (*id).to_owned()).collect();
            let said = self.store.taken_sandbox_refusal(job, &self.lab, sandbox, bound, &noted).unwrap();
            if let Some(said) = &said {
                assert_eq!(*said, format!("the sandbox `{sandbox}` cannot be used by this thread"));
            }
            said.is_some()
        }

        /// The member's yes to `ask` starts nothing: the ask closes as he
        /// answers it, its asker told no more than that it cannot use the
        /// sandbox; and the job sent on that yes all the same is refused in
        /// the same words.
        fn yes_is_refused(&mut self, by: &ThreadId, sandbox: &str, ask: &Ask) {
            let jobs = self.store.all::<Job>().unwrap().len();
            self.says_yes(ask);
            let row = self.store.find::<Ask>(ask.id.as_str()).unwrap().unwrap();
            assert!(row.state != AskState::Open && row.parts[0].answer.as_ref().is_some_and(|given| given.used.is_some()), "closed, its yes spent: {row:?}");
            let neutral = format!("the sandbox `{sandbox}` cannot be used by this thread");
            let told = self.store.find::<Thread>(by.as_str()).unwrap().unwrap().queued.last().unwrap().text.clone();
            assert!(told.contains("did not start") && told.contains(&neutral), "{told}");
            for leak in ["destroy", "Lab", "Rack", "Client", "Web", "time to live", "compartment"] {
                assert!(!told.contains(leak), "{leak}: {told}");
            }
            assert_eq!(self.on_the_yes(ask), Err(Rejected::Conflict { reason: neutral }));
            assert_eq!(self.store.all::<Job>().unwrap().len(), jobs, "nothing started");
        }
    }

    /// How a job is refused that names a kept sandbox as its warm base.
    fn said_kept(from: &str) -> String {
        format!("invalid: `{from}` is a kept sandbox, not a warm base: use `sandbox.sandbox` (and leave out `from`, `keep`, and `ttl_s`) to run in it")
    }

    /// itm_01MB9T472JPTTBWMXZY53CBVDF: a kept sandbox's id given as the warm
    /// base (`from`) is refused, naming `sandbox.sandbox`, to who may see it:
    /// the thread whose job kept it, its project's Hive and the member, its
    /// provider named or not, and kept on two as on one.
    #[test]
    fn a_kept_sandbox_named_as_a_warm_base_is_refused_naming_the_field_it_goes_in() {
        let mut w = Walls::new();
        let (member, lab, rack) = (w.member.clone(), w.lab.clone(), w.rack.clone());
        let sides = [(w.web_hive.clone(), w.web_worker.clone(), "sb-web"), (w.client_hive.clone(), w.client_worker.clone(), "sb-client")];
        for (hive, worker, sandbox) in sides {
            w.kept(&worker, &rack, sandbox, 7_200);
            for on in [None, Some(&rack)] {
                w.told_kept(&worker, sandbox, on);
                w.told_kept(&hive, sandbox, on);
                assert_eq!(w.boots(&member, &worker, sandbox, on), said_kept(sandbox), "{on:?}");
            }
            // Kept on another provider than the one named: not refused.
            for by in [&worker, &hive] {
                w.told_no_more(by, sandbox, Some(&lab));
            }
            // Spaces around it are no part of it.
            let spaced = format!(" {sandbox} ");
            assert_eq!(w.boots(&Actor::Thread { thread: worker.clone() }, &worker, &spaced, None), said_kept(sandbox));
            // Kept on both: ambiguous, and refused all the same.
            w.kept(&worker, &lab, sandbox, 7_200);
            for on in [None, Some(&lab), Some(&rack)] {
                w.told_kept(&worker, sandbox, on);
            }
        }
    }

    /// One whose caller may not see it is never said to be a kept sandbox:
    /// another project's thread, one across a sealed wall, a worker of its
    /// Hive's, and a contact's conversation, even on the thread whose job
    /// kept it, are told what they are of a base that is not there.
    #[test]
    fn a_kept_sandbox_named_as_a_warm_base_is_never_told_of_to_who_may_not_see_it() {
        for mut w in [Walls::unsealed(), Walls::new()] {
            let (lab, rack) = (w.lab.clone(), w.rack.clone());
            let (web_hive, web_worker, client_hive, client_worker) = (w.web_hive.clone(), w.web_worker.clone(), w.client_hive.clone(), w.client_worker.clone());
            w.kept(&web_worker, &rack, "sb-web", 7_200);
            w.kept(&client_worker, &rack, "sb-client", 7_200);
            w.kept(&web_hive, &rack, "sb-hive", 7_200);
            for on in [None, Some(&rack), Some(&lab)] {
                // Another project's.
                for by in [&client_worker, &client_hive] {
                    w.told_no_more(by, "sb-web", on);
                }
                for by in [&web_worker, &web_hive] {
                    w.told_no_more(by, "sb-client", on);
                }
                // Its Hive's own.
                w.told_no_more(&web_worker, "sb-hive", on);
            }
            // The thread whose job kept it, a contact's conversation since.
            w.told_kept(&web_worker, "sb-web", None);
            for tier in [Tier::Trusted, Tier::ReadOnly] {
                w.keep(|ctx| assert!(retag(ctx, &web_worker, Some(tier)).contact_conversation()));
                for on in [None, Some(&rack)] {
                    w.told_no_more(&web_worker, "sb-web", on);
                    // Nor is its project's Hive told of a contact's.
                    w.told_no_more(&web_hive, "sb-web", on);
                }
            }
        }
        // Of the Hive's own project, across the sealed wall from it.
        let mut w = Walls::new();
        let (lab, rack) = (w.lab.clone(), w.rack.clone());
        let sides = [(w.web_hive.clone(), w.web_walled.clone(), "sb-web"), (w.client_hive.clone(), w.client_walled.clone(), "sb-client")];
        for (hive, walled, sandbox) in sides {
            w.kept(&walled, &rack, sandbox, 7_200);
            for on in [None, Some(&rack), Some(&lab)] {
                w.told_no_more(&hive, sandbox, on);
            }
            w.told_kept(&walled, sandbox, None);
        }
    }

    /// The thread that took over the work of the one whose job kept it is
    /// told so too, until a sealed wall stands between the two.
    #[test]
    fn a_kept_sandbox_named_as_a_warm_base_is_told_of_to_the_thread_that_took_its_work_over() {
        let mut w = Walls::unsealed();
        let (member, rack) = (w.member.clone(), w.rack.clone());
        let (keeper, successor) = (w.web_walled.clone(), w.web_worker.clone());
        let web = w.store.find::<Thread>(successor.as_str()).unwrap().unwrap().project;
        let Output::Created { row: outcome } = w.apply(&member, "outcome.create", serde_json::json!({ "project": web, "title": "Sweep" })) else { panic!("no outcome") };
        let Output::Filed { item, .. } = w.apply(&member, "item.file", serde_json::json!({ "outcome": outcome.id, "title": "Sweep", "closes_on": { "kind": "manual" } })) else { panic!("no item") };
        w.apply(&member, "item.claim", serde_json::json!({ "item": item, "thread": keeper, "lease": 600_000 }));
        w.kept(&keeper, &rack, "sb-rack", 7_200);
        w.apply(&member, "item.release", serde_json::json!({ "item": item }));
        w.told_no_more(&successor, "sb-rack", None);
        w.apply(&member, "item.claim", serde_json::json!({ "item": item, "thread": successor, "lease": 600_000 }));
        for on in [None, Some(&rack)] {
            w.told_kept(&successor, "sb-rack", on);
        }
        w.seal();
        for on in [None, Some(&rack)] {
            w.told_no_more(&successor, "sb-rack", on);
        }
        w.told_kept(&keeper, "sb-rack", None);
    }

    /// One destroyed, or past its time to live, is no kept sandbox any more:
    /// even the thread whose job kept it is not told to run in it.
    #[test]
    fn a_kept_sandbox_gone_is_not_told_of_as_a_warm_base() {
        let mut w = Walls::new();
        let (worker, rack) = (w.web_worker.clone(), w.rack.clone());
        let destroyed = w.kept(&worker, &rack, "sb-gone", 7_200);
        w.kept(&worker, &rack, "sb-old", 7_200);
        for sandbox in ["sb-gone", "sb-old"] {
            w.told_kept(&worker, sandbox, None);
        }
        w.apply(&Actor::Hub, "hub.job_state", serde_json::json!({ "job": destroyed, "state": "done", "exit_code": 0, "sandbox_destroyed": true }));
        w.told_kept(&worker, "sb-old", None);
        for on in [None, Some(&rack)] {
            w.told_no_more(&worker, "sb-gone", on);
        }
        w.now += 7_200_001;
        for on in [None, Some(&rack)] {
            w.told_no_more(&worker, "sb-old", on);
        }
    }

    /// A job started on the member's yes is weighed as the thread that
    /// asked: his own sight of a sandbox kept across a sealed wall from it
    /// is never told to it in the refusal.
    #[test]
    fn a_warm_base_approved_is_weighed_as_the_thread_that_asked() {
        let mut w = Walls::new();
        let (hive, worker, walled, rack) = (w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone(), w.rack.clone());
        let asks = |w: &mut Walls, from: &str| -> Ask {
            let sandbox = serde_json::json!({ "from": from, "upload": false, "pull": { "paths": ["out"], "to": "/srv/out" } });
            match w.apply(&Actor::Thread { thread: hive.clone() }, "job.start", serde_json::json!({ "thread": hive, "command": "make test", "sandbox": sandbox })) {
                Output::Raised { ask } => *ask,
                other => panic!("not asked: {other:?}"),
            }
        };
        let (unseen, seen) = (asks(&mut w, "sb-walled"), asks(&mut w, "sb-web"));
        w.kept(&walled, &rack, "sb-walled", 7_200);
        w.kept(&worker, &rack, "sb-web", 7_200);
        let told = |w: &Walls| w.store.find::<Thread>(hive.as_str()).unwrap().unwrap().queued.iter().map(|q| q.text.clone()).collect::<Vec<_>>().join("\n");
        w.says_yes(&unseen);
        let started = w.on_the_yes(&unseen).unwrap();
        assert_eq!(started.sandbox.and_then(|s| s.from).as_deref(), Some("sb-walled"));
        assert!(!told(&w).contains("is a kept sandbox"), "{}", told(&w));
        w.says_yes(&seen);
        assert!(told(&w).contains("`sb-web` is a kept sandbox"), "{}", told(&w));
        let Err(Rejected::Invalid { reason }) = w.on_the_yes(&seen) else { panic!("its own side's is refused") };
        assert_eq!(format!("invalid: {reason}"), said_kept("sb-web"));
    }

    /// A sandbox kept by a thread of a Hive's own project across a sealed
    /// wall, either way round, is no sandbox of the Hive's: its job there is
    /// asked of the member, never run, in the very words of a sandbox no job
    /// kept, its provider named or not, one it would outlive and one already
    /// destroyed alike; and no read of a kept sandbox tells it anything.
    #[test]
    fn a_kept_sandbox_across_a_sealed_wall_is_not_its_projects_hives_to_run_in() {
        let mut w = Walls::new();
        let (lab, rack) = (w.lab.clone(), w.rack.clone());
        let sides = [(w.web_hive.clone(), w.web_walled.clone(), "sb-web"), (w.client_hive.clone(), w.client_walled.clone(), "sb-client")];
        for (hive, walled, sandbox) in sides {
            // The premise: its project's Hive, and a thread of that project.
            w.store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let (me, keeper): (Thread, Thread) = (ctx.need(hive.as_str())?, ctx.need(walled.as_str())?);
                    assert!(super::is_hive(ctx, &me)?);
                    assert_eq!(me.project, keeper.project);
                    Ok(())
                })
                .unwrap();
            // On the provider no job goes to by itself, so naming it to the
            // Hive would show.
            let kept = w.kept(&walled, &rack, sandbox, 7_200);
            // `timeout_s` past its time to live: refused to who may see it.
            for timeout_s in [None, Some(10_800)] {
                for on in [None, Some(&rack), Some(&lab)] {
                    let said = w.runs(&hive, sandbox, on, timeout_s);
                    assert!(said.starts_with("asked: "), "{sandbox} {on:?}: {said}");
                    assert_eq!(said, w.runs(&hive, "sb-none", on, timeout_s).replace("sb-none", sandbox), "{on:?}: as one that is not there");
                }
            }
            for on in [None, Some(&rack)] {
                assert_eq!(w.told(Some(&hive), sandbox, on), (Some(false), Ok(None), None), "{sandbox} {on:?}");
            }
            // Its keeper and the member (no caller): as before.
            assert_eq!(w.told(Some(&walled), sandbox, None), (Some(true), Ok(Some(rack.clone())), Some(7_200_000)));
            assert_eq!(w.told(None, sandbox, None), (None, Ok(Some(rack.clone())), Some(7_200_000)));
            assert!(w.runs(&walled, sandbox, None, Some(10_800)).starts_with("refused: "));
            assert_eq!(w.runs(&walled, sandbox, None, None), format!("ran on {rack}"));

            // Destroyed: its keeper is told so, the Hive still nothing.
            w.apply(&Actor::Hub, "hub.job_state", serde_json::json!({ "job": kept, "state": "done", "exit_code": 0, "sandbox_destroyed": true }));
            assert!(w.runs(&walled, sandbox, None, None).contains("already destroyed"));
            for on in [None, Some(&rack)] {
                let said = w.runs(&hive, sandbox, on, None);
                assert!(said.starts_with("asked: "), "{said}");
                assert_eq!(said, w.runs(&hive, "sb-none", on, None).replace("sb-none", sandbox));
            }
        }
    }

    /// A thread that took over the item a thread of its project held when
    /// its job kept a sandbox runs in it unasked while it sees that thread,
    /// its queued job held to the time the sandbox has left. Once a sealed
    /// wall stands between the two it is nothing of its: asked in the very
    /// words of one no job kept, told nothing by any read of it, and its
    /// job taken before the wall turned away at its turn.
    #[test]
    fn a_kept_sandbox_across_a_sealed_wall_is_not_the_threads_that_took_its_work_over() {
        let mut w = Walls::unsealed();
        let (member, lab, rack) = (w.member.clone(), w.lab.clone(), w.rack.clone());
        let (keeper, successor) = (w.web_walled.clone(), w.web_worker.clone());
        let web = w.store.find::<Thread>(successor.as_str()).unwrap().unwrap().project;
        let Output::Created { row: outcome } = w.apply(&member, "outcome.create", serde_json::json!({ "project": web, "title": "Sweep" })) else { panic!("no outcome") };
        let Output::Filed { item, .. } = w.apply(&member, "item.file", serde_json::json!({ "outcome": outcome.id, "title": "Sweep", "closes_on": { "kind": "manual" } })) else { panic!("no item") };
        w.apply(&member, "item.claim", serde_json::json!({ "item": item, "thread": keeper, "lease": 600_000 }));
        w.kept(&keeper, &lab, "sb-lab", 7_200);
        w.kept(&keeper, &rack, "sb-rack", 7_200);
        w.apply(&member, "item.release", serde_json::json!({ "item": item }));
        assert_eq!(w.told(Some(&successor), "sb-rack", None), (Some(false), Ok(None), None), "nothing taken over yet");
        w.apply(&member, "item.claim", serde_json::json!({ "item": item, "thread": successor, "lease": 600_000 }));

        // No wall: the keeper's sandbox is the successor's too.
        assert_eq!(w.told(Some(&successor), "sb-rack", None), (Some(true), Ok(Some(rack.clone())), Some(7_200_000)));
        assert_eq!(w.runs(&successor, "sb-rack", None, None), format!("ran on {rack}"));
        assert!(w.runs(&successor, "sb-rack", None, Some(10_800)).starts_with("refused: "), "it would outlive it");
        assert_eq!(w.runs(&successor, "sb-lab", None, None), format!("ran on {lab}"));
        let queued = w.store.all::<Job>().unwrap().into_iter().find(|j| j.thread == successor && j.sandbox.as_ref().and_then(|s| s.sandbox.as_deref()) == Some("sb-lab")).unwrap();
        assert!(!w.turned_away(&queued, "sb-lab", None, &[]));
        let left = w.store.taken_sandbox_time_left(&queued, &lab, "sb-lab", 1_000).unwrap();
        assert_eq!(left, Some(super::KeptTimeLeft { left: 7_200_000, told: true }), "its turn is held to the time left");

        // The wall goes up between them: nothing of it is the successor's.
        w.seal();
        let at = w.store.all::<Job>().unwrap().into_iter().find(|j| j.sandbox_id.as_deref() == Some("sb-rack")).unwrap().at;
        let me = w.store.find::<Thread>(successor.as_str()).unwrap().unwrap();
        assert!(w.store.kept_sandbox_succession(&me, 1_000).unwrap().takes_over(&keeper, at), "the premise: only the wall keeps it from it");
        for timeout_s in [None, Some(10_800)] {
            for on in [None, Some(&rack), Some(&lab)] {
                let said = w.runs(&successor, "sb-rack", on, timeout_s);
                assert!(said.starts_with("asked: "), "{on:?}: {said}");
                assert_eq!(said, w.runs(&successor, "sb-none", on, timeout_s).replace("sb-none", "sb-rack"), "{on:?}: as one that is not there");
            }
        }
        for on in [None, Some(&rack)] {
            assert_eq!(w.told(Some(&successor), "sb-rack", on), (Some(false), Ok(None), None), "{on:?}");
        }
        assert!(w.turned_away(&queued, "sb-lab", None, &[]), "taken before the wall, turned away after");
        assert_eq!(w.store.taken_sandbox_time_left(&queued, &lab, "sb-lab", 1_000).unwrap(), None);
        // Its keeper: as before.
        assert_eq!(w.told(Some(&keeper), "sb-rack", None), (Some(true), Ok(Some(rack.clone())), Some(7_200_000)));
    }

    /// One id kept on both sides of a sealed wall is, to the Hive, the one
    /// on its own side alone: never ambiguous, nor lasting as long as the
    /// other, nor reached by naming the other's provider. The member's own
    /// word still finds both.
    #[test]
    fn one_id_kept_on_both_sides_of_a_sealed_wall_is_the_hives_own_sides() {
        let mut w = Walls::new();
        let (lab, rack) = (w.lab.clone(), w.rack.clone());
        let sides = [(w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone(), "sb-web"), (w.client_hive.clone(), w.client_worker.clone(), w.client_walled.clone(), "sb-client")];
        for (hive, worker, walled, sandbox) in sides {
            w.kept(&worker, &lab, sandbox, 7_200);
            w.kept(&walled, &rack, sandbox, 14_400);
            assert_eq!(w.told(None, sandbox, None), (None, Err(2), Some(14_400_000)), "the premise");
            assert_eq!(w.told(Some(&hive), sandbox, None), (Some(true), Ok(Some(lab.clone())), Some(7_200_000)));
            assert_eq!(w.told(Some(&hive), sandbox, Some(&rack)), (Some(false), Ok(Some(lab.clone())), None));
            assert_eq!(w.runs(&hive, sandbox, None, None), format!("ran on {lab}"));
            let said = w.runs(&hive, sandbox, Some(&rack), None);
            assert!(said.starts_with("asked: "), "{said}");
        }
    }

    /// On its own side of the wall a Hive runs in its workers' kept
    /// sandboxes as before, in an open project and inside a sealed one; a
    /// worker of its never in another's, and a contact's conversation in its
    /// project is still kept from it.
    #[test]
    fn a_hive_still_runs_in_the_sandboxes_its_own_workers_kept() {
        let mut w = Walls::new();
        let (lab, rack) = (w.lab.clone(), w.rack.clone());
        let sides = [(w.web_hive.clone(), w.web_worker.clone(), "sb-web"), (w.client_hive.clone(), w.client_worker.clone(), "sb-client")];
        for (hive, worker, sandbox) in sides {
            w.kept(&worker, &rack, sandbox, 7_200);
            for on in [None, Some(&rack)] {
                assert_eq!(w.told(Some(&hive), sandbox, on), (Some(true), Ok(Some(rack.clone())), Some(7_200_000)), "{sandbox} {on:?}");
                assert_eq!(w.runs(&hive, sandbox, on, None), format!("ran on {rack}"), "{sandbox} {on:?}");
            }
            assert!(w.runs(&hive, sandbox, None, Some(10_800)).starts_with("refused: "), "it would outlive it");
            // A worker is told nothing of its Hive's.
            let hives = format!("{sandbox}-hive");
            w.kept(&hive, &lab, &hives, 7_200);
            assert_eq!(w.told(Some(&worker), &hives, None), (Some(false), Ok(None), None));

            // The worker's thread a contact's conversation: kept from Hive.
            w.store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let providers = ctx.need::<Workspace>(WORKSPACE_KEY)?.sandbox_providers;
                    assert!(retag(ctx, &worker, Some(Tier::Trusted)).contact_conversation());
                    let me: Thread = ctx.need(hive.as_str())?;
                    for on in [None, Some(rack.clone())] {
                        let asked = JobSandbox { sandbox: Some(sandbox.into()), provider: on, ..JobSandbox::default() };
                        assert!(!super::owns_kept_sandbox(ctx, &me, &asked, sandbox)?);
                    }
                    assert!(matches!(super::resolve_kept_provider(ctx, Some(&me), &providers, sandbox)?, super::KeptProvider::None));
                    assert_eq!(super::kept_time_left(ctx, &providers, Some(&me), None, sandbox)?, None);
                    Ok(())
                })
                .unwrap();
        }
    }

    /// A start the record took before the wall went up stays as it was: the
    /// same command sent again answers with its first result, reduced no
    /// more, and its job's row is untouched. A start sent anew is weighed by
    /// the wall, as is one asked before it and said yes to after: it is
    /// pinned to no provider the asker no longer sees.
    #[test]
    fn a_start_taken_before_the_wall_is_answered_as_it_was_and_a_new_one_by_the_wall() {
        let mut w = Walls::unsealed();
        let (hive, walled, rack) = (w.web_hive.clone(), w.web_walled.clone(), w.rack.clone());
        let member = w.member.clone();
        w.kept(&walled, &rack, "sb-1", 7_200);
        let start = |id: &str, pull: bool| {
            let mut sandbox = serde_json::json!({ "sandbox": "sb-1", "upload": false });
            if pull {
                sandbox["pull"] = serde_json::json!({ "paths": ["out"], "to": "/srv/out" });
            }
            let command: Command = serde_json::from_value(serde_json::json!({ "name": "job.start", "args": { "thread": hive, "command": "make test", "sandbox": sandbox } })).unwrap();
            Envelope::new(id.to_owned(), Actor::Thread { thread: hive.clone() }, command)
        };
        let first = w.store.apply(&start("before", false), 1_000).unwrap();
        let Output::Created { row } = &first.output else { panic!("ran with no wall: {:?}", first.output) };
        let job = w.store.find::<Job>(&row.id).unwrap().unwrap();
        assert_eq!(job.sandbox.as_ref().and_then(|s| s.provider.clone()), Some(rack));
        // Asked while there is no wall (it brings files back where the Hive
        // may not write), and left waiting.
        let Output::Raised { ask } = w.store.apply(&start("asked", true), 1_000).unwrap().output else { panic!("not asked") };

        w.seal();
        let again = w.store.apply(&start("before", false), 1_000).unwrap();
        assert!(again.replayed);
        assert_eq!((again.revision, &again.output), (first.revision, &first.output));
        assert_eq!(w.store.find::<Job>(&row.id).unwrap().unwrap(), job, "its job as it was");
        let Output::Raised { .. } = w.store.apply(&start("after", false), 1_000).unwrap().output else { panic!("a new one is asked") };

        // The yes to what was asked before the wall.
        let part = ask.parts[0].id.clone();
        w.apply(&member, "ask.answer", serde_json::json!({ "ask": ask.id, "part": part, "value": { "kind": "yes" }, "through": "the app" }));
        let PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } = &ask.parts[0].spec else { panic!("no job asked") };
        let done = w.store.apply(&Envelope::new(format!("setting-approved:{}:{part}", ask.id), member, (**command).clone()), 1_000).unwrap();
        let Output::Created { row } = done.output else { panic!("{:?}", done.output) };
        assert_eq!(w.store.find::<Job>(&row.id).unwrap().unwrap().sandbox.and_then(|s| s.provider), None, "never pinned across the wall");
    }

    /// A thread stops no job across a sealed wall, though it answers for the
    /// job's thread: its project's Hive, or a thread over it, either way
    /// round. To it that job is not there.
    #[test]
    fn no_thread_stops_a_job_across_a_sealed_wall() {
        let mut w = Walls::new();
        let (web, client) = (w.web_hive.clone(), w.client_hive.clone());
        let (web_walled, client_walled) = (w.web_walled.clone(), w.client_walled.clone());
        // Its project's Hive.
        w.stops_none(&web, &web_walled);
        w.stops_none(&client, &client_walled);
        // The thread over it, of the other project.
        w.stops_none(&web, &client_walled);
        w.stops_none(&client, &web_walled);
        // The member and the hub stop any.
        for walled in [&web_walled, &client_walled] {
            let member = w.member.clone();
            w.stops(&member, walled);
            w.stops(&Actor::Hub, walled);
        }
    }

    /// On its own side of the wall every stop goes as before: a Hive its
    /// workers' jobs, in an open project and inside a sealed one, a thread
    /// its own and its helper's.
    #[test]
    fn a_thread_still_stops_the_jobs_on_its_own_side_of_the_wall() {
        let mut w = Walls::new();
        let member = w.member.clone();
        let sides = [(w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone()), (w.client_hive.clone(), w.client_worker.clone(), w.client_walled.clone())];
        for (hive, worker, walled) in sides {
            let project = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().project;
            let Output::Created { row } = w.apply(&member, "thread.create", serde_json::json!({ "project": project, "title": "Helper", "parent": { "thread": worker, "as": "helper" } })) else { panic!("no thread") };
            let helper: ThreadId = row.id.parse().unwrap();
            for (by, of) in [(&hive, &worker), (&hive, &hive), (&worker, &worker), (&worker, &helper), (&hive, &helper), (&walled, &walled)] {
                w.stops(&Actor::Thread { thread: by.clone() }, of);
            }
            let ended = w.job(&worker, JobState::Done);
            assert_eq!(w.stop(&hive, &ended), Ok(Output::Skipped { reason: "the job has ended".into() }));
            // Nor one it neither started nor leads, as before.
            let hives = w.job(&hive, JobState::Queued);
            assert!(matches!(w.stop(&worker, &hives), Err(Rejected::NotFound { .. })));
        }
    }

    /// A Hive that straddles the wall stops its own jobs alone, none of the
    /// threads' of its project; nor does a Hive stop one of a thread of its
    /// project the assistant holds from it, which stops its own.
    #[test]
    fn a_straddling_hive_and_a_thread_the_assistant_holds_stop_their_own_jobs_alone() {
        let mut w = Walls::new();
        let (hive, worker, walled) = (w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone());
        let across = w.straddler();
        w.stops_none(&across, &worker);
        w.stops_none(&across, &walled);
        w.stops_none(&hive, &across);
        w.stops(&Actor::Thread { thread: across.clone() }, &across);

        w.stops(&Actor::Thread { thread: hive.clone() }, &worker);
        w.keep(|ctx| assert!(!retag(ctx, &worker, Some(Tier::Owner)).contact_conversation()));
        w.stops_none(&hive, &worker);
        w.stops(&Actor::Thread { thread: worker.clone() }, &worker);
    }

    /// A stop the record took before the wall went up is answered as it was
    /// when it is sent again, its job untouched; one sent anew finds no job.
    #[test]
    fn a_stop_taken_before_the_wall_is_answered_as_it_was_and_a_new_one_finds_no_job() {
        for state in [JobState::Queued, JobState::Running] {
            let mut w = Walls::unsealed();
            let (hive, walled) = (w.web_hive.clone(), w.web_walled.clone());
            let (job, other) = (w.job(&walled, state), w.job(&walled, state));
            let stop: Command = serde_json::from_value(serde_json::json!({ "name": "job.stop", "args": { "job": job } })).unwrap();
            let stop = Envelope::new(String::from("before"), Actor::Thread { thread: hive.clone() }, stop);
            let first = w.store.apply(&stop, 1_000).unwrap();
            assert_eq!((first.replayed, &first.output), (false, &Output::Done), "stopped with no wall");
            let was = w.store.find::<Job>(job.as_str()).unwrap().unwrap();

            w.seal();
            let again = w.store.apply(&stop, 1_000).unwrap();
            assert!(again.replayed);
            assert_eq!((again.revision, &again.output), (first.revision, &first.output));
            assert_eq!(w.store.find::<Job>(job.as_str()).unwrap().unwrap(), was, "its job as it was");
            for job in [&job, &other] {
                assert_eq!(w.stop(&hive, job), Err(Rejected::NotFound { row: RowRef::new(RowKind::Job, job.as_str()) }));
            }
        }
    }

    /// The member's yes puts no job in a sandbox kept across a sealed wall
    /// from the thread that asked, on the provider jobs go to by themselves,
    /// that one named, or another named; marked as being destroyed or not.
    /// The ask says nothing of it (its asker reads it): it is word for word
    /// the ask of a sandbox no job kept.
    #[test]
    fn a_yes_runs_no_job_in_a_sandbox_kept_across_a_sealed_wall() {
        let mut w = Walls::new();
        let (lab, rack) = (w.lab.clone(), w.rack.clone());
        let sides = [(w.web_hive.clone(), w.web_walled.clone(), "web"), (w.client_hive.clone(), w.client_walled.clone(), "client")];
        for (hive, walled, side) in sides {
            for (n, (at, on)) in [(&lab, None), (&lab, Some(&lab)), (&rack, Some(&rack))].into_iter().enumerate() {
                for (pull, destroying) in [(false, false), (true, false), (false, true)] {
                    let sandbox = format!("sb-{side}-{n}-{pull}-{destroying}");
                    let kept = w.kept(&walled, at, &sandbox, 7_200);
                    if destroying {
                        w.apply(&Actor::Hub, "hub.sandbox_destroying", serde_json::json!({ "job": kept, "destroying": true }));
                    }
                    let ask = w.asks(&hive, &sandbox, on, pull);
                    let nobodys = w.asks(&hive, "sb-none", on, pull);
                    let words = |ask: &Ask| serde_json::to_string(&(&ask.title, &ask.parts[0].spec, &ask.together)).unwrap();
                    let id_of = |ask: &Ask| match &ask.parts[0].spec {
                        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
                            Command::JobStart(job) => job.id.clone().map(|id| id.to_string()).unwrap_or_default(),
                            other => panic!("{other:?}"),
                        },
                        other => panic!("{other:?}"),
                    };
                    let mut as_nobodys = words(&nobodys).replace("sb-none", &sandbox);
                    if !id_of(&nobodys).is_empty() {
                        as_nobodys = as_nobodys.replace(&id_of(&nobodys), &id_of(&ask));
                    }
                    assert_eq!(words(&ask), as_nobodys, "{sandbox}");
                    w.yes_is_refused(&hive, &sandbox, &ask);
                    // One no job kept still runs on the yes.
                    w.says_yes(&nobodys);
                    assert_eq!(w.on_the_yes(&nobodys).unwrap().sandbox.unwrap().provider.as_ref(), on, "{sandbox}");
                }
            }
        }
    }

    /// A yes said before the wall went up starts nothing across it after:
    /// the record weighs the job again as the hub starts it, and refuses it
    /// before it would say the sandbox is being destroyed, or is too short
    /// of time.
    #[test]
    fn a_yes_said_before_the_wall_starts_nothing_across_it() {
        for destroying in [false, true] {
            let mut w = Walls::unsealed();
            let lab = w.lab.clone();
            let sides = [(w.web_hive.clone(), w.web_walled.clone(), "sb-web"), (w.client_hive.clone(), w.client_walled.clone(), "sb-client")];
            let mut asked = Vec::new();
            for (hive, walled, sandbox) in &sides {
                let kept = w.kept(walled, &lab, sandbox, 7_200);
                for on in [None, Some(&lab)] {
                    let ask = w.asks(hive, sandbox, on, true);
                    w.says_yes(&ask);
                    assert!(w.store.find::<Ask>(ask.id.as_str()).unwrap().unwrap().parts[0].answer.as_ref().unwrap().used.is_none(), "the premise: said yes to, not started");
                    asked.push((*sandbox, ask));
                }
                if destroying {
                    w.apply(&Actor::Hub, "hub.sandbox_destroying", serde_json::json!({ "job": kept, "destroying": true }));
                }
            }
            w.seal();
            for (sandbox, ask) in &asked {
                assert_eq!(w.on_the_yes(ask), Err(Rejected::Conflict { reason: format!("the sandbox `{sandbox}` cannot be used by this thread") }));
            }
        }
    }

    /// A sandbox across the wall on a provider the job does not run on is
    /// nothing to it: the yes runs as asked, and never says that sandbox is
    /// being destroyed.
    #[test]
    fn a_yes_is_told_nothing_of_a_walled_sandbox_on_a_provider_it_does_not_run_on() {
        let mut w = Walls::new();
        let (hive, walled, rack) = (w.web_hive.clone(), w.web_walled.clone(), w.rack.clone());
        let kept = w.kept(&walled, &rack, "sb-1", 7_200);
        w.apply(&Actor::Hub, "hub.sandbox_destroying", serde_json::json!({ "job": kept, "destroying": true }));
        let ask = w.asks(&hive, "sb-1", None, false);
        w.says_yes(&ask);
        assert_eq!(w.on_the_yes(&ask).unwrap().sandbox.unwrap().provider, None);
    }

    /// One id kept on both sides of the wall: the yes runs on the asker's
    /// own side's provider, and is refused on the other's, named.
    #[test]
    fn a_yes_runs_in_the_askers_own_sides_sandbox_and_never_the_others() {
        let mut w = Walls::new();
        let (hive, worker, walled) = (w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone());
        let (lab, rack) = (w.lab.clone(), w.rack.clone());
        w.kept(&worker, &lab, "sb-both", 7_200);
        w.kept(&walled, &rack, "sb-both", 7_200);
        for on in [None, Some(&lab)] {
            let ask = w.asks(&hive, "sb-both", on, true);
            w.says_yes(&ask);
            assert_eq!(w.on_the_yes(&ask).unwrap().sandbox.unwrap().provider, Some(lab.clone()), "{on:?}");
        }
        let ask = w.asks(&hive, "sb-both", Some(&rack), true);
        w.yes_is_refused(&hive, "sb-both", &ask);
    }

    /// Whom the member's yes may share a kept sandbox with, both the thread
    /// that asked and the one the job runs for: never a contact's
    /// conversation, whichever of them it is, nor a keeper that is gone;
    /// and with no thread that asked, no kept sandbox at all.
    #[test]
    fn a_yes_shares_no_kept_sandbox_with_a_contact_a_thread_gone_or_no_asker() {
        let mut w = Walls::new();
        let (hive, worker, lab, rack) = (w.web_hive.clone(), w.web_worker.clone(), w.lab.clone(), w.rack.clone());
        let member = w.member.clone();
        let of_hive = w.kept(&hive, &lab, "sb-hive", 7_200);
        w.kept(&worker, &lab, "sb-worker", 7_200);
        let on = vec![lab.clone()];
        w.store
            .in_test_ctx(member, |ctx| {
                let (me, other): (Thread, Thread) = (ctx.need(hive.as_str())?, ctx.need(worker.as_str())?);
                let across = |ctx: &Ctx, asker: &Thread, target: &Thread, id: &str| super::kept_across(ctx, Some(asker), target, &on, id).unwrap();
                for id in ["sb-hive", "sb-worker", "sb-none"] {
                    assert!(!across(ctx, &me, &me, id) && !across(ctx, &other, &other, id) && !across(ctx, &me, &other, id), "{id}");
                    // No asker: any kept there, and only there.
                    assert_eq!(super::kept_across(ctx, None, &me, &on, id)?, id != "sb-none");
                    assert!(!super::kept_across(ctx, None, &me, std::slice::from_ref(&rack), id)?);
                    let gone: AskId = "ask_01JD0000000000000000000009".parse().unwrap();
                    let start: Command = serde_json::from_value(serde_json::json!({ "name": "job.start", "args": { "thread": hive, "command": "make", "sandbox": { "sandbox": id, "upload": false } } })).unwrap();
                    let Command::JobStart(start) = start else { unreachable!() };
                    match super::check_as(ctx, &start, Some(&gone)) {
                        Ok(_) => assert_eq!(id, "sb-none"),
                        Err(Stop::No(Rejected::Conflict { reason })) => assert_eq!((id != "sb-none", reason), (true, format!("the sandbox `{id}` cannot be used by this thread"))),
                        Err(other) => panic!("{other:?}"),
                    }
                }
                let contact = retag(ctx, &worker, Some(Tier::Trusted));
                assert!(contact.contact_conversation());
                assert!(across(ctx, &contact, &contact, "sb-hive"), "a contact's asks");
                assert!(across(ctx, &me, &contact, "sb-hive"), "it runs for a contact's");
                assert!(across(ctx, &me, &me, "sb-worker"), "a contact's kept it");
                assert!(!across(ctx, &contact, &contact, "sb-worker"), "its own");
                let mut job: Job = ctx.need(of_hive.as_str())?;
                job.thread = "thr_01JD0000000000000000000009".parse().unwrap();
                ctx.put(&mut job)?;
                assert!(across(ctx, &me, &me, "sb-hive"), "its thread is gone");
                // Destroyed: no sandbox to share.
                job.sandbox_destroyed = true;
                ctx.put(&mut job)?;
                assert!(!across(ctx, &me, &me, "sb-hive"));
                Ok(())
            })
            .unwrap();
    }

    /// What sight keeps from a Hive with no wall between: a kept sandbox of
    /// a thread of its project the assistant holds from it; and from one
    /// that straddles the wall, those of its project's threads on either
    /// side. Each is, to every read, a sandbox no job kept, and no yes runs
    /// a job in it; each still runs in its own.
    #[test]
    fn a_hive_runs_in_no_sandbox_of_a_thread_held_from_it_nor_across_a_wall_it_straddles() {
        let mut w = Walls::new();
        let (hive, worker, walled, lab) = (w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone(), w.lab.clone());
        let across = w.straddler();
        let kept = w.kept(&worker, &lab, "sb-worker", 7_200);
        let walled_kept = w.kept(&walled, &lab, "sb-walled", 7_200);
        assert_eq!(w.told(Some(&hive), "sb-worker", None), (Some(true), Ok(Some(lab.clone())), Some(7_200_000)), "the premise: its worker's");
        w.keep(|ctx| assert!(!retag(ctx, &worker, Some(Tier::Owner)).contact_conversation()));
        for (by, keeper, sandbox, kept) in [(&hive, &worker, "sb-worker", &kept), (&across, &worker, "sb-worker", &kept), (&across, &walled, "sb-walled", &walled_kept)] {
            assert_eq!(w.store.find::<Thread>(by.as_str()).unwrap().unwrap().project, w.store.find::<Thread>(keeper.as_str()).unwrap().unwrap().project, "the premise: of one project");
            w.apply(&Actor::Hub, "hub.sandbox_destroying", serde_json::json!({ "job": kept, "destroying": true }));
            w.store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let providers = ctx.need::<Workspace>(WORKSPACE_KEY)?.sandbox_providers;
                    let (me, keeper): (Thread, Thread) = (ctx.need(by.as_str())?, ctx.need(keeper.as_str())?);
                    assert!(super::is_hive(ctx, &me)?);
                    for on in [None, Some(&lab)] {
                        assert!(!super::kept_destroying(ctx, &providers, Some(&me), on, sandbox)?);
                        assert!(super::kept_destroying(ctx, &providers, Some(&keeper), on, sandbox)?);
                    }
                    Ok(())
                })
                .unwrap();
            for on in [None, Some(&lab)] {
                assert_eq!(w.told(Some(by), sandbox, on), (Some(false), Ok(None), None), "{sandbox} {on:?}");
                for timeout_s in [None, Some(10_800)] {
                    let said = w.runs(by, sandbox, on, timeout_s);
                    assert!(said.starts_with("asked: "), "{said}");
                    assert_eq!(said, w.runs(by, "sb-none", on, timeout_s).replace("sb-none", sandbox));
                }
                let ask = w.asks(by, sandbox, on, false);
                w.yes_is_refused(by, sandbox, &ask);
            }
            w.apply(&Actor::Hub, "hub.sandbox_destroying", serde_json::json!({ "job": kept, "destroying": false }));
        }
        for (by, sandbox) in [(&across, "sb-across"), (&worker, "sb-held")] {
            w.kept(by, &lab, sandbox, 7_200);
            assert_eq!(w.told(Some(by), sandbox, None), (Some(true), Ok(Some(lab.clone())), Some(7_200_000)));
            assert_eq!(w.runs(by, sandbox, None, None), format!("ran on {lab}"));
        }
    }

    /// What is applied as the member on the turn he started still reads a
    /// kept sandbox by the eyes of the thread whose turn it is: one id it
    /// keeps on one provider, kept on another across the wall, is its own
    /// and never "kept on 2 providers", which would tell it of the other's.
    /// Kept twice where it sees both, it must name one, as ever; and the
    /// member's own word still finds every keeper. (No `job.start` is
    /// applied so today: it names no project, and is asked instead. The
    /// path holds should one ever be.)
    #[test]
    fn on_the_members_turn_a_thread_is_told_of_no_sandbox_kept_across_a_wall() {
        let mut w = Walls::new();
        let (lab, rack, member) = (w.lab.clone(), w.rack.clone(), w.member.clone());
        let sides = [(w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone(), "sb-web"), (w.client_hive.clone(), w.client_worker.clone(), w.client_walled.clone(), "sb-client")];
        for (hive, worker, walled, sandbox) in sides {
            w.kept(&worker, &lab, sandbox, 7_200);
            w.kept(&walled, &rack, sandbox, 14_400);
            let two = Rejected::Conflict { reason: format!("`{sandbox}` is kept on 2 providers: name its `provider`") };
            assert_eq!(w.tried(&member, "job.start", serde_json::json!({ "thread": hive, "command": "make", "sandbox": { "sandbox": sandbox, "upload": false } })), Err(two.clone()), "the premise: the member is told of both");

            let (job, turn_of) = w.applied_in_turn(&hive, sandbox).unwrap();
            assert_eq!((job.by.as_ref(), job.notify_thread.as_ref()), (Some(&member), None), "applied as him, waking nobody, as before");
            assert_eq!(job.sandbox.as_ref().and_then(|s| s.provider.clone()), Some(lab.clone()), "its own side's");
            assert_eq!(turn_of, serde_json::json!(hive), "whose turn it was is kept");
            // As it is sent: on his turn asked, on his direct word applied
            // (from sealed work, asked still), neither telling it of the
            // other's.
            let reader = w.reader_beside(&hive);
            w.on_the_members_turn(&hive, false);
            let Ok(Output::Raised { ask }) = w.sends(&hive, &reader, sandbox, None) else { panic!("not asked") };
            assert!(matches!(&ask.parts[0].spec, PartSpec::Change { after, .. } if after.contains(&format!("Runs in the Lab sandbox {sandbox}"))), "{:?}", ask.parts[0].spec);
            w.on_the_members_turn(&hive, true);
            match w.sends(&hive, &reader, sandbox, None) {
                Ok(Output::Created { row }) if sandbox == "sb-web" => assert_eq!(w.row(&row.id.parse().unwrap()).sandbox.and_then(|s| s.provider), Some(lab.clone())),
                Ok(Output::Raised { .. }) if sandbox == "sb-client" => {}
                other => panic!("{sandbox}: {other:?}"),
            }

            // Both its to see: ambiguous, as ever.
            w.kept(&hive, &rack, sandbox, 7_200);
            assert_eq!(w.applied_in_turn(&hive, sandbox).unwrap_err(), two);
        }
    }

    /// A job applied as the member on the turn he started is the thread's
    /// word for where its files go, out or in: the hub takes it for no
    /// folder he let them land in himself. His own says it.
    #[test]
    fn on_the_members_turn_a_jobs_folders_are_on_the_threads_word() {
        let mut w = Walls::new();
        let (worker, member) = (w.web_worker.clone(), w.member.clone());
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "job.start", "args": { "thread": worker, "command": "make test", "sandbox": { "folder": "/srv/work/app", "pull": { "paths": ["out"], "to": "/srv/out" } } } })).unwrap();
        let mut folders = |in_turn: Option<&ThreadId>| {
            w.store
                .in_test_ctx(member.clone(), |ctx| {
                    ctx.in_turn = in_turn.cloned();
                    let Output::Created { row } = super::super::run(ctx, &command)? else { panic!("no job") };
                    let job = ctx.need::<Job>(&row.id)?;
                    Ok((job.folder_in, job.folder_out.unwrap().asker, job.notify_thread))
                })
                .unwrap()
        };
        assert_eq!(folders(Some(&worker)), (None, Some(worker.clone()), None), "the thread's word, waking nobody as before");
        assert_eq!(folders(None), (Some("/srv/out".to_owned()), None, None), "his own");
    }

    /// A yes weighs the time left of a kept sandbox on the provider its job
    /// runs on alone: one whose time ran out on another provider since it
    /// was asked, never said destroyed, refuses nothing; named there, or on
    /// the one the job goes to by itself, it is refused still.
    #[test]
    fn a_yes_is_not_refused_for_a_sandbox_that_ran_out_on_another_provider() {
        let mut w = Walls::new();
        let (hive, worker, lab, rack) = (w.web_hive.clone(), w.web_worker.clone(), w.lab.clone(), w.rack.clone());
        w.kept(&worker, &rack, "sb-1", 7_200);
        w.kept(&worker, &lab, "sb-2", 7_200);
        // Asked while each lives (bringing files back, so it is asked).
        let elsewhere = w.asks(&hive, "sb-1", None, true);
        let ended = [w.asks(&hive, "sb-1", Some(&rack), true), w.asks(&hive, "sb-2", None, true)];
        w.now += 7_201_000;
        w.says_yes(&elsewhere);
        assert_eq!(w.on_the_yes(&elsewhere).unwrap().sandbox.unwrap().provider, None, "it goes to the heavy-job provider, not the one it ran out on");
        for ask in &ended {
            w.says_yes(ask);
            let Err(Rejected::Conflict { reason }) = w.on_the_yes(ask) else { panic!("it would outlive it") };
            assert!(reason.contains("reached the time to live"), "{reason}");
        }
    }

    /// A job taken while there was no wall is weighed again as its turn
    /// comes, whoever's word started it: a thread's own, one on the member's
    /// yes and one on his direct word, the last two told to wake nobody and
    /// so reading, by their rows, as the member's own. His own is held by no wall.
    #[test]
    fn a_job_taken_before_the_wall_is_turned_away_from_a_sandbox_across_it() {
        let mut w = Walls::unsealed();
        let (hive, walled, lab, member) = (w.web_hive.clone(), w.web_walled.clone(), w.lab.clone(), w.member.clone());
        w.kept(&walled, &lab, "sb-1", 7_200);
        let created = |w: &Walls, out: Output| match out {
            Output::Created { row } => w.row(&row.id.parse().unwrap()),
            other => panic!("{other:?}"),
        };
        let out = w.apply(&Actor::Thread { thread: hive.clone() }, "job.start", serde_json::json!({ "thread": hive, "command": "make test", "sandbox": { "sandbox": "sb-1", "upload": false } }));
        let own = created(&w, out);
        let reader = w.reader_beside(&hive);
        let Ok(Output::Raised { ask }) = w.sends(&hive, &reader, "sb-1", Some(false)) else { panic!("not asked") };
        w.says_yes(&ask);
        let on_a_yes = w.on_the_yes(&ask).unwrap();
        w.on_the_members_turn(&hive, true);
        let out = w.sends(&hive, &reader, "sb-1", Some(false)).unwrap();
        let on_his_word = created(&w, out);
        let members = w.members_own(&hive, "sb-1");
        for job in [&on_a_yes, &on_his_word, &members] {
            assert_eq!((job.by.as_ref(), job.notify_thread.as_ref()), (Some(&member), None), "the premise: their rows read alike");
        }
        for job in [&own, &on_a_yes, &on_his_word, &members] {
            assert!(!w.turned_away(job, "sb-1", None, &[]), "no wall yet");
        }
        w.seal();
        for (what, job) in [("its own", &own), ("on a yes", &on_a_yes), ("on his word", &on_his_word)] {
            assert!(w.turned_away(job, "sb-1", None, &[]), "{what}");
            assert!(!w.turned_away(job, "sb-none", None, &[]), "{what}: nobody's");
        }
        assert!(!w.turned_away(&members, "sb-1", Some(&walled), &["job_gone"]), "the member's own word");
        // With nothing to say how it was started, it is never taken for his.
        let unsaid = Job { id: "job_01JD0000000000000000000009".parse().unwrap(), ..members };
        assert!(w.turned_away(&unsaid, "sb-1", None, &[]));
        assert!(!w.turned_away(&unsaid, "sb-none", None, &[]));
    }

    /// A sandbox no job is said to have kept is still somebody's: a
    /// thread's own cloud sandbox, or one another job holds. Both who asked
    /// for a job there and the thread it runs for must be ones its owner
    /// shares it with; an owner that is gone, or a contact's conversation on
    /// either side, never does.
    #[test]
    fn a_sandbox_bound_to_a_thread_or_held_by_a_job_is_kept_to_who_may_share_it() {
        let mut w = Walls::new();
        let (hive, worker, walled) = (w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone());
        let at = w.members_own(&worker, "sb-1");
        let as_by = |by: &ThreadId, of: &ThreadId| Job { thread: of.clone(), by: Some(Actor::Thread { thread: by.clone() }), notify_thread: Some(by.clone()), ..at.clone() };
        let theirs = |w: &mut Walls, of: &ThreadId| w.job(of, JobState::Running).to_string();
        let (of_worker, of_walled) = (theirs(&mut w, &worker), theirs(&mut w, &walled));
        for (by, of, owner, held, away) in [
            (&worker, &worker, &worker, &of_worker, false),
            (&hive, &worker, &worker, &of_worker, false),
            (&walled, &walled, &walled, &of_walled, false),
            (&hive, &hive, &walled, &of_walled, true),
            (&walled, &walled, &worker, &of_worker, true),
            // Only one of the two sees it.
            (&walled, &worker, &worker, &of_worker, true),
            (&worker, &walled, &worker, &of_worker, true),
        ] {
            let job = as_by(by, of);
            assert_eq!(w.turned_away(&job, "sb-1", Some(owner), &[]), away, "bound: {by} for {of}, {owner}'s");
            assert_eq!(w.turned_away(&job, "sb-1", None, &[held.as_str()]), away, "held: {by} for {of}, {owner}'s");
            // The end of a job on a yes wakes the one that asked.
            let asked = Job { by: Some(w.member.clone()), ..job };
            assert_eq!(w.turned_away(&asked, "sb-1", Some(owner), &[]), away, "asked: {by} for {of}, {owner}'s");
        }
        let job = as_by(&worker, &worker);
        assert!(!w.turned_away(&job, "sb-1", None, &[job.id.as_str()]), "its own note");
        assert!(w.turned_away(&job, "sb-1", None, &["warm-base:lab"]), "no job's note");
        let gone: ThreadId = "thr_01JD0000000000000000000009".parse().unwrap();
        assert!(w.turned_away(&job, "sb-1", Some(&gone), &[]), "its owner is gone");
        assert!(w.turned_away(&as_by(&gone, &worker), "sb-1", Some(&worker), &[]), "its asker is gone");
        // A contact's conversation: its own alone, and nobody else's.
        w.keep(|ctx| assert!(retag(ctx, &worker, Some(Tier::Trusted)).contact_conversation()));
        assert!(!w.turned_away(&job, "sb-1", Some(&worker), &[]));
        assert!(w.turned_away(&job, "sb-1", Some(&hive), &[]));
        assert!(w.turned_away(&as_by(&hive, &hive), "sb-1", Some(&worker), &[]));
    }

    /// What is left of a kept sandbox bounds a job by the keepers its
    /// caller sees and every thread of it may share the sandbox with, each
    /// keeper weighed for all of them at once; it is told only where each
    /// of them sees the keeper too. One across a wall from any of them
    /// counts for nothing.
    #[test]
    fn a_jobs_time_left_is_by_the_keepers_its_caller_sees_and_told_where_all_of_its_threads_do() {
        let mut w = Walls::new();
        let (hive, worker, walled, lab, member) = (w.web_hive.clone(), w.web_worker.clone(), w.web_walled.clone(), w.lab.clone(), w.member.clone());
        let at = w.members_own(&worker, "sb-none");
        let as_by = |by: &ThreadId, of: &ThreadId| Job { thread: of.clone(), by: Some(Actor::Thread { thread: by.clone() }), ..at.clone() };
        w.kept(&hive, &lab, "sb-hive", 7_200);
        w.kept(&walled, &lab, "sb-walled", 7_200);
        // Its worker's for an hour, its Hive's for two.
        w.kept(&worker, &lab, "sb-two", 3_600);
        w.kept(&hive, &lab, "sb-two", 7_200);
        // Its worker's for an hour, its Hive's with no end.
        w.kept(&worker, &lab, "sb-both", 3_600);
        let Output::Created { row } = w.apply(&member, "job.start", serde_json::json!({ "thread": hive, "command": "make", "sandbox": { "keep": true } })) else { panic!("no job") };
        w.apply(&Actor::Hub, "hub.job_state", serde_json::json!({ "job": row.id, "state": "running", "placement": { "provider": lab, "reason": "primary" }, "sandbox_id": "sb-both" }));
        let left = |job: &Job, sandbox: &str| w.store.taken_sandbox_time_left(job, &lab, sandbox, 1_000).unwrap();
        let (told, held) = (|left| Some(KeptTimeLeft { left, told: true }), |left| Some(KeptTimeLeft { left, told: false }));
        assert_eq!(left(&as_by(&hive, &hive), "sb-hive"), told(7_200_000));
        assert_eq!(left(&as_by(&hive, &worker), "sb-hive"), held(7_200_000), "it bounds its Hive's job for it, untold");
        assert_eq!(left(&Job { notify_thread: Some(worker.clone()), ..as_by(&hive, &worker) }, "sb-hive"), held(7_200_000), "whoever its end wakes");
        assert_eq!(left(&as_by(&worker, &hive), "sb-hive"), None, "its caller does not see it");
        assert_eq!(left(&Job { notify_thread: Some(hive.clone()), ..as_by(&worker, &worker) }, "sb-hive"), None, "nor for whom its end wakes");
        assert_eq!(left(&as_by(&hive, &worker), "sb-two"), held(7_200_000), "the most left, by one it does not see");
        assert_eq!(left(&as_by(&worker, &hive), "sb-two"), told(3_600_000), "the one both see");
        assert_eq!(left(&as_by(&hive, &hive), "sb-both"), None, "one of the two it sees has no end");
        assert_eq!(left(&as_by(&hive, &worker), "sb-both"), None, "nor for its worker");
        assert_eq!(left(&as_by(&worker, &hive), "sb-both"), told(3_600_000), "its caller sees the bounded one alone");
        for (by, of) in [(&hive, &hive), (&hive, &worker), (&worker, &worker), (&hive, &walled), (&walled, &hive), (&walled, &worker)] {
            assert_eq!(left(&as_by(by, of), "sb-walled"), None, "{by} for {of}: across a wall from one of them");
        }
        for (by, of) in [(&hive, &walled), (&walled, &hive), (&walled, &walled)] {
            assert_eq!(left(&as_by(by, of), "sb-hive"), None, "{by} for {of}: across a wall from one of them");
        }
        assert_eq!(left(&Job { notify_thread: Some(walled.clone()), ..as_by(&hive, &hive) }, "sb-hive"), None, "nor told one across it");
        assert_eq!(left(&as_by(&walled, &walled), "sb-walled"), told(7_200_000));
        assert_eq!(left(&Job { thread: hive.clone(), ..at.clone() }, "sb-hive"), told(7_200_000), "the member's own, as its thread");
        assert_eq!(left(&at, "sb-hive"), None, "and no wider");
        let gone: ThreadId = "thr_01JD0000000000000000000009".parse().unwrap();
        for (by, of) in [(&gone, &hive), (&hive, &gone)] {
            assert_eq!(left(&as_by(by, of), "sb-hive"), None);
        }
    }

    /// A job its sandbox's time would cut short is refused either way:
    /// saying what is left where it may be told, else in words that hold no
    /// number, the same however little is left.
    #[test]
    fn a_job_out_of_time_is_told_how_long_is_left_only_where_it_may_be() {
        let asks = JobSandbox { sandbox: Some("sb-kept".into()), upload: false, timeout_s: Some(600), ..JobSandbox::default() };
        let said = |left, told| KeptTimeLeft { left, told }.refusal(&asks, "sb-kept");
        for left in [599_999, 250_000, 1, 0, -5_000] {
            assert_eq!(said(left, true), asks.kept_reuse_refusal("sb-kept", left), "{left}");
            assert!(said(left, true).is_some());
            assert_eq!(said(left, false).as_deref(), Some("the sandbox `sb-kept` does not have enough time left for this job: run the job in a new sandbox"), "{left}");
        }
        for told in [true, false] {
            assert_eq!(said(600_000, told), None, "time enough");
        }
    }

    /// A thread sees itself and those on its own side of a sealed wall, and
    /// nothing is seen of, or by, one that is gone (`op_wait`'s reads).
    #[test]
    fn a_thread_sees_its_own_side_of_a_wall_alone() {
        let w = Walls::new();
        let gone: ThreadId = "thr_01JD0000000000000000000009".parse().unwrap();
        for (viewer, other, sees) in [
            (&w.web_hive, &w.web_hive, true),
            (&w.web_hive, &w.web_worker, true),
            (&w.web_hive, &w.web_walled, false),
            (&w.web_walled, &w.web_hive, false),
            (&w.client_hive, &w.web_worker, false),
            (&w.web_hive, &gone, false),
            (&gone, &w.web_hive, false),
            (&gone, &gone, false),
        ] {
            assert_eq!(w.store.thread_sees(viewer, other).unwrap(), sees, "{viewer} sees {other}");
        }
    }

    /// A thread that only reads, at no folder, whose turn runs in a cloud
    /// sandbox of its own: its throwaway job runs unasked, but a pull never
    /// does, not even into that sandbox's workspace or its own folder in
    /// Pill's state, where a thread that writes pulls unasked.
    #[test]
    fn a_reader_pulls_nothing_unasked_even_into_its_own_sandbox_workspace() {
        use super::{pull_lands_unasked, sandbox_unasked};
        use pill_proto::command::{JobStart, RoleCreate};
        use pill_proto::sandbox_jobs::JobPull;

        let (mut store, thread) = store_with_thread("/srv/work/app", &[]);
        let reader: RoleCreate = serde_json::from_value(serde_json::json!({ "scope": Scope::Workspace, "name": "Reader", "reads_only": true, "text": "" })).unwrap();
        let applied = store.apply(&Envelope::new(String::from("r1"), Actor::Hub, Command::RoleCreate(reader)), 1_000).unwrap();
        let Output::Created { row } = applied.output else { panic!("{:?}", applied.output) };
        let reader = RoleId::parse(&row.id).unwrap();
        let pull_to = |to: Option<&str>| JobSandbox { pull: Some(JobPull { paths: vec!["dist".into()], to: to.map(str::to_owned) }), ..JobSandbox::default() };
        let job = |sandbox: &JobSandbox| JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: Some(sandbox.clone()), notify_on_end: None, node: None, folder: None, if_allowed: false };
        store
            .in_test_ctx(Actor::Thread { thread: thread.clone() }, |ctx| {
                let mut row: Thread = ctx.need(thread.as_str()).unwrap();
                row.folder = None;
                row.state = ThreadState::Running;
                row.running_since = Some(1_000);
                row.turn_in_sandbox = true;
                row.turn_sandbox_provider = Some(SandboxProviderId::parse("sbx_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap());
                row.turn_sandbox_workspace = Some("/srv/custom-sbx/workspace".into());
                ctx.put(&mut row).unwrap();
                let writer: Thread = ctx.need(thread.as_str()).unwrap();
                let own = format!("~/.pill/node/threads/{thread}/out");
                let pulls = [pull_to(Some("/srv/custom-sbx/workspace/out")), pull_to(Some(own.as_str())), pull_to(None)];
                for pull in &pulls {
                    assert!(pull_lands_unasked(ctx, &writer, pull).unwrap(), "the premise: {pull:?} lands where it may write");
                    assert!(sandbox_unasked(ctx, &writer, &job(pull), pull).unwrap(), "the premise: a writer's runs unasked: {pull:?}");
                }
                let mut row = writer.clone();
                row.role = Some(reader.clone());
                ctx.put(&mut row).unwrap();
                let reads: Thread = ctx.need(thread.as_str()).unwrap();
                assert!(crate::reduce::ask::reads_only(ctx, &reads.id).unwrap(), "the premise: it only reads");
                let throwaway = JobSandbox::default();
                assert!(sandbox_unasked(ctx, &reads, &job(&throwaway), &throwaway).unwrap(), "its throwaway job runs unasked");
                for pull in &pulls {
                    assert!(!sandbox_unasked(ctx, &reads, &job(pull), pull).unwrap(), "a reader's pull is asked: {pull:?}");
                }
                Ok(())
            })
            .unwrap();
    }
}
